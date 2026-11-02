#!/usr/bin/env bash
# Every check this change needs, locally; exits non-zero (and says why) if
# any fails. Run it before every commit: CI minutes are limited, so this is
# the real gate.
#
# The gate looks at what the branch changed since main (committed, staged,
# unstaged and new files) and runs only the checks those files can break;
# it says which it runs and which it skips, and how long each took:
#   docs, tests and examples only   no site build, no browser smoke test
#   only desktop-only model code    no site build, no browser smoke test
#   no Rust, no assets, no locales  no clippy, no cargo test
#   only tests/*.rs                 only those test targets
# A change to src/ (outside src/ai/), site/, web/, assets/, locales/ or the
# build scripts keeps the web checks. The format, clean and python checks
# always run (the python ones include the stale-translation check).
#
#   scripts/gate.sh          the checks the change needs (native tests; web
#                            checks too with --web)
#   scripts/gate.sh --quick  for a commit on a branch: format, clean, clippy
#                            (native and wasm), the python checks and the
#                            changed test files only: no full test run and no
#                            browser checks; run the full gate once, before the
#                            branch is merged to main
#   scripts/gate.sh --all    every check whatever changed (releases)
#   scripts/gate.sh --spec   also the Agda spec check (needs nix)
#   scripts/gate.sh --web    also build the web app and smoke-test it in headless
#                            Chrome (scripts/web_smoke.mjs; a few minutes more),
#                            and compare its screens with their baselines
#                            (scripts/pixel_check.mjs; --update after a change
#                            meant to alter one)
#
# Do not pipe it into tail/grep before `&&`: that hides the exit code.
# One gate at a time per checkout: two at once share the machine and the
# browser timing checks (W-24) fail from the load.
cd "$(dirname "$0")/.." || exit 2
exec 3>&1  # the step times, whatever a step's own output is redirected to
fail=0
log=$(mktemp -d)
has() { case " $* " in *" $flag "*) return 0;; esac; return 1; }
flag_all=0; flag_spec=0; flag_web=0; flag_quick=0
for a in "$@"; do
  case "$a" in --all) flag_all=1;; --spec) flag_spec=1;; --web) flag_web=1;; --quick) flag_quick=1;; esac
done
[ $flag_all = 1 ] && flag_web=1

# What changed since main.
base=$(git merge-base HEAD main 2>/dev/null || echo HEAD)
changed=$( { git diff --name-only "$base"; git ls-files --others --exclude-standard; } | sort -u)
any() { echo "$changed" | grep -Eq "$1"; }
if [ $flag_all = 1 ] || [ -z "$changed" ]; then
  # Nothing to compare (or asked for everything): run everything.
  rust=1; wasm=1; all_tests=1; web=1; only_tests=""
else
  rust=0; wasm=0; all_tests=0; web=0; only_tests=""
  any '^(src/|tests/|examples/|vendor/|Cargo\.(toml|lock)$|build\.rs$|assets/|locales/|proptest-regressions/)' && rust=1
  any '^(src/|vendor/|Cargo\.(toml|lock)$|assets/|locales/)' && wasm=1 && all_tests=1
  if [ $rust = 1 ] && [ $all_tests = 0 ]; then
    # Only tests/ and examples/ changed: run the test files that changed.
    only_tests=$(echo "$changed" | sed -n 's#^tests/\([A-Za-z0-9_]*\)\.rs$#--test \1#p' | tr '\n' ' ')
    any '^tests/.*[^s]$|^tests/[^/]*/' && all_tests=1
  fi
  # The browser checks: anything the web build is made of, except the
  # desktop-only model code.
  any '^(src/|site/|web/|assets/|locales/|Cargo\.(toml|lock)$|vendor/|scripts/(build-site\.sh|web_lib\.mjs|web_smoke\.mjs|pixel_check\.mjs|screens\.mjs))' \
    && echo "$changed" | grep -Ev '^(src/ai/|src/mcp\.rs$|tests/|docs/|examples/)' | grep -Eq '^(src/|site/|web/|assets/|locales/|Cargo|vendor/|scripts/)' && web=1
fi
# --quick: for a commit on a branch: no full test run and no browser
# checks (the full gate runs once before the branch is merged).
if [ $flag_quick = 1 ]; then
  all_tests=0; flag_web=0
  # The test files that changed, and the tests whose names the commit
  # message or the changed test files hold, are run: only the changed files.
  if [ -z "$only_tests" ]; then only_tests=""; fi
fi
echo "gate: $(echo "$changed" | grep -c .) changed files; rust=$rust wasm=$wasm tests=$([ $all_tests = 1 ] && echo all || echo "${only_tests:-none}") web=$([ $flag_web = 1 ] && echo $web || echo off)"

step() { # step NAME COMMAND...: run, time, and report
  local name=$1; shift
  local t0=$(date +%s)
  "$@"; local rc=$?
  echo "time $name: $(( $(date +%s) - t0 )) s" >&3
  return $rc
}

cargo fmt || fail=1
# The repository is public: no names or recovery details (CLAUDE.md).
python3 scripts/check_clean.py >"$log/clean" 2>&1 \
  || { echo "CLEAN CHECK FAILED"; head -20 "$log/clean"; fail=1; }
if [ $rust = 1 ]; then
  step clippy cargo clippy --all-targets -- -D warnings -A clippy::needless_range_loop >"$log/clippy" 2>&1 \
    || { echo "CLIPPY FAILED"; grep -E "^(warning|error)" -A8 "$log/clippy" | head -20; fail=1; }
else
  echo "skip clippy (no Rust, assets or locales changed)"
fi
if [ $wasm = 1 ]; then
  step wasm-clippy cargo clippy --target wasm32-unknown-unknown --lib -- -D warnings -A clippy::needless_range_loop >"$log/wasm" 2>&1 \
    || { echo "WASM CLIPPY FAILED"; grep -E "^(warning|error)" -A8 "$log/wasm" | head -20; fail=1; }
else
  echo "skip wasm clippy (nothing the web build is made of changed)"
fi
# --spec: the oracle is rebuilt (and checked) first, so the plain test run
# below never compares the code with an oracle of an older spec.
if [ $flag_spec = 1 ]; then
  env -u LD_LIBRARY_PATH nix develop --command make spec-check >"$log/spec" 2>&1 \
    || { echo "SPEC CHECK FAILED"; tail -15 "$log/spec"; fail=1; }
fi
if [ $all_tests = 1 ]; then
  step tests cargo test >"$log/test" 2>&1 \
    || { echo "TESTS FAILED"; grep -E "FAILED|panicked" -A4 "$log/test" | head -30; fail=1; }
  grep -E "^test result" "$log/test" | sort | uniq -c
elif [ -n "$only_tests" ]; then
  # shellcheck disable=SC2086
  step tests cargo test $only_tests >"$log/test" 2>&1 \
    || { echo "TESTS FAILED"; grep -E "FAILED|panicked" -A4 "$log/test" | head -30; fail=1; }
  grep -E "^test result" "$log/test" | sort | uniq -c
elif [ $flag_quick = 1 ] && [ $rust = 1 ]; then
  echo "quick: cargo test not run (the full gate runs it before the merge)"
else
  echo "skip cargo test (no Rust, assets or locales changed)"
fi
step python python3 -m unittest scripts/test_stats.py scripts/test_fit.py scripts/test_site.py scripts/test_single_file.py scripts/test_i18n.py scripts/test_fonts.py scripts/test_channels.py scripts/test_licenses.py scripts/test_trace_proxy.py scripts/test_slm_make_sft.py >"$log/stats" 2>&1 \
  || { echo "STATS TESTS FAILED"; tail -5 "$log/stats"; fail=1; }
if [ $flag_web = 1 ] && [ $web = 1 ]; then
  step site scripts/build-site.sh >"$log/site" 2>&1 \
    || { echo "SITE BUILD FAILED"; tail -15 "$log/site"; fail=1; }
  step smoke node scripts/web_smoke.mjs >"$log/web" 2>&1 \
    || { echo "WEB SMOKE TEST FAILED"; cat "$log/web"; fail=1; }
  step pixels node scripts/pixel_check.mjs >"$log/pixels" 2>&1 \
    || { echo "PIXEL CHECK FAILED (if the change was meant: node scripts/pixel_check.mjs --update NAME)"; cat "$log/pixels"; fail=1; }
elif [ $flag_web = 1 ]; then
  echo "skip site build, smoke test and pixel check (the change does not reach the web build)"
fi
[ $fail = 0 ] && echo "ALL CHECKS PASSED"
exit $fail
