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
#
# The Rust tests are chosen by what changed too (the library's own tests
# always run): the source tree's areas map to the test binaries that can
# break (see `plan_tests` below), the chosen binaries run side by side, and
# anything the map does not know runs them all. `GATE_PLAN=1` prints the
# plan and stops (`GATE_CHANGED="path path"` pretends those files changed).
#   scripts/gate.sh --spec   also the Agda spec check (nix, or Agda installed); it runs by
#                            itself with --all and when the spec or code it
#                            checks changed (scripts/gate_spec.py)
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
# The gate runs inside its own memory limit, so a runaway build or test run
# is killed alone and never takes the desktop with it (2026-11-11: a run of
# the test binaries side by side reached 49 GB and systemd-oomd ended the
# whole login session). GATE_MEMORY_HIGH / GATE_MEMORY_MAX set the limits
# (default 22G and 28G: the machine has 62 GB), GATE_JOBS the compiler jobs.
if [ -z "$GATE_IN_SCOPE" ] && command -v systemd-run >/dev/null 2>&1 \
   && systemd-run --user --scope --quiet true 2>/dev/null; then
  export GATE_IN_SCOPE=1
  export CARGO_BUILD_JOBS="${GATE_JOBS:-${CARGO_BUILD_JOBS:-8}}"
  exec systemd-run --user --scope --quiet --collect \
    -p MemoryHigh="${GATE_MEMORY_HIGH:-22G}" -p MemoryMax="${GATE_MEMORY_MAX:-28G}" \
    -p MemorySwapMax=2G bash "$0" "$@"
fi
# Each end-to-end test binary grew to 0.7 to 2 GB (see MALLOC_ARENA_MAX
# below), and cargo runs as many tests at once as there are cores: 24
# of them made 49 GB. So the test threads follow the memory that is free
# now, 6 GB for each (the binaries that start editors, e2e_app and l10n, run
# side by side), at most 6 (GATE_TEST_THREADS or RUST_TEST_THREADS decide).
if [ -z "$RUST_TEST_THREADS" ]; then
  if [ -n "$GATE_TEST_THREADS" ]; then
    RUST_TEST_THREADS="$GATE_TEST_THREADS"
  else
    avail_gb=$(awk '/MemAvailable/ {printf "%d", $2/1048576}' /proc/meminfo 2>/dev/null)
    t=$(( ${avail_gb:-36} / 6 ))
    [ "$t" -lt 1 ] && t=1
    [ "$t" -gt 6 ] && t=6
    RUST_TEST_THREADS=$t
  fi
  export RUST_TEST_THREADS
fi
# glibc keeps a pool of freed memory (an arena) for each thread that
# allocates, and the operations' rayon threads are many: editors opened and
# closed in turn with Blur's panel open kept 21 MB more each (0.5 GB after
# 12), flat with two arenas; e2e_app on 4 threads peaked at 7.3 GB instead
# of 8.4 and ran no slower (#663). Two for the tests.
export MALLOC_ARENA_MAX="${MALLOC_ARENA_MAX:-2}"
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
[ -n "$GATE_CHANGED" ] && changed=$(echo $GATE_CHANGED | tr " " "\n" | sort -u)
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
# Spec-assurance phase 2: the last long run of the properties, when there was one.
[ -f reports/spec-long-latest.txt ] && echo "spec long run: $(cat reports/spec-long-latest.txt)"
# The spec check runs by itself for --all and when the spec, its build or
# code the oracle checks changed (scripts/gate_spec.py); --spec asks for it
# whatever changed.
if [ $flag_all = 1 ] || echo "$changed" | python3 scripts/gate_spec.py; then flag_spec=1; fi
echo "gate: $(echo "$changed" | grep -c .) changed files; spec=$flag_spec rust=$rust wasm=$wasm tests=$([ $all_tests = 1 ] && echo all || echo "${only_tests:-none}") web=$([ $flag_web = 1 ] && echo $web || echo off)"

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
# Requirements checked: in the documents the spec covers, no more uncited
# requirements than before (scripts/req_coverage.py, spec-assurance phase 4).
python3 scripts/req_coverage.py --check >"$log/coverage" 2>&1 \
  || { echo "REQUIREMENT COVERAGE FELL"; cat "$log/coverage"; fail=1; }
# F-36: the PSD import against Photoshop's own pictures, when the import,
# the blend modes, the layers or the styles changed (the corpus is fetched
# into /mnt/large; a machine without it skips with a note).
if [ $flag_all = 1 ] || any '^(src/formats/psd[a-z_]*\.rs|src/engine/(blend|layers|styles|style_draw)\.rs)$'; then
  if [ -d "${PSD_CORPUS:-/mnt/large/psd-corpus}/files" ]; then
    step psd python3 scripts/psd_corpus.py check >"$log/psd" 2>&1 \
      || { echo "PSD FIDELITY WORSE"; tail -15 "$log/psd"; fail=1; }
  else
    echo "skip the PSD corpus (not fetched: python3 scripts/psd_corpus.py fetch)"
  fi
fi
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
# Under a memory cap where systemd can set one (a spec rule once written as
# a clause per character took 30 GB to check).
if [ $flag_spec = 1 ] && [ -z "$GATE_PLAN" ]; then
  cap=()
  systemd-run --user --scope -q true 2>/dev/null && cap=(systemd-run --user --scope -q -p MemoryMax=10G)
  # Without nix (a Mac), the Agda installed on the computer, with its
  # standard library registered in ~/.config/agda/libraries.
  run=(env -u LD_LIBRARY_PATH nix develop --command make spec-check)
  command -v nix >/dev/null || ! command -v agda >/dev/null || run=(make spec-check)
  step spec "${cap[@]}" "${run[@]}" >"$log/spec" 2>&1 \
    || { echo "SPEC CHECK FAILED"; tail -15 "$log/spec"; fail=1; }
fi
# The test binaries a change can break, by area ("full" when unsure). The
# slow ones: ai_models (the on-device models), l10n (the interface in
# every language), robustness (hostile inputs to every module), e2e_app
# (the window).
plan_tests() {
  full=0; targets=""
  add() { case " $targets " in *" $1 "*) ;; *) targets="$targets $1";; esac; }
  for f in $(echo "$changed" | grep -E '^(src/|assets/|locales/|vendor/|Cargo|build\.rs|\.cargo/|proptest-regressions/)'); do
    case "$f" in
      src/ai/*) add ai_models; add ai_device; add picture_model;;
      src/assistant/*) add e2e_app; add e2e_mcp; add picture_model;;
      src/mcp.rs) add e2e_mcp; add e2e_app; add robustness;;
      src/engine/blend.rs|src/engine/collage.rs|src/engine/layers.rs|src/engine/macros.rs|src/engine/on_light.rs|src/engine/work.rs|src/engine/workspace.rs|src/selection.rs|src/text.rs|src/watermark.rs)
        add golden_ops; add robustness; add e2e_mcp; add e2e_app;;
      src/engine/*) add golden_ops; add robustness; add e2e_mcp; add e2e_app; add l10n;;
      src/ops/*|src/formats/*) add golden_ops; add robustness; add e2e_mcp;;
      src/ui/*|src/cli.rs|src/connect.rs|src/storage.rs|src/web_start.rs) add e2e_app; add l10n;;
      src/i18n.rs|src/fonts.rs|src/arabic.rs) add l10n; add e2e_app;;
      locales/*) add l10n;;
      *) full=1;;
    esac
  done
  add network_hosts
}
if [ $all_tests = 1 ]; then
  plan_tests
  [ $flag_all = 1 ] && full=1
  if [ -n "$GATE_PLAN" ]; then
    [ $full = 1 ] && echo "plan: full cargo test" || echo "plan: lib$targets"
    exit 0
  fi
  if [ $full = 1 ]; then
    step tests cargo test >"$log/test" 2>&1 \
      || { echo "TESTS FAILED"; grep -E "FAILED|panicked" -A4 "$log/test" | head -30; fail=1; }
    grep -E "^test result" "$log/test" | sort | uniq -c
  else
    # Build them all once, then run them side by side (the serial ones, such
    # as l10n and ai_models, overlap the rest).
    # shellcheck disable=SC2046
    step build-tests cargo test --no-run --lib $(for t in $targets; do echo --test $t; done) >"$log/build" 2>&1 \
      || { echo "TEST BUILD FAILED"; grep -E "^(warning|error)" -A8 "$log/build" | head -20; fail=1; }
    echo "tests: lib$targets (the others skipped: nothing they test changed)"
    t0=$(date +%s)
    for t in lib $targets; do
      case $t in lib) args="--lib";; *) args="--test $t";; esac
      # shellcheck disable=SC2086
      ( cargo test $args >"$log/t_$t" 2>&1; echo $? >"$log/rc_$t" ) &
    done
    wait
    for t in lib $targets; do
      if [ "$(cat "$log/rc_$t" 2>/dev/null)" != 0 ]; then
        echo "TESTS FAILED ($t)"; grep -E "FAILED|panicked" -A4 "$log/t_$t" | head -30; fail=1
      fi
    done
    echo "time tests: $(( $(date +%s) - t0 )) s" >&3
    cat "$log"/t_* | grep -E "^test result" | sort | uniq -c
  fi
elif [ -n "$only_tests" ]; then
  # shellcheck disable=SC2086
  step tests cargo test $only_tests >"$log/test" 2>&1 \
    || { echo "TESTS FAILED"; grep -E "FAILED|panicked" -A4 "$log/test" | head -30; fail=1; }
  grep -E "^test result" "$log/test" | sort | uniq -c
elif [ $flag_quick = 1 ] && [ $rust = 1 ]; then
  echo "quick: cargo test not run (the nightly full gate runs it: scripts/nightly_gate.sh)"
else
  echo "skip cargo test (no Rust, assets or locales changed)"
fi
step python python3 -m unittest scripts/test_stats.py scripts/test_fit.py scripts/test_site.py scripts/test_single_file.py scripts/test_i18n.py scripts/test_fonts.py scripts/test_channels.py scripts/test_licenses.py scripts/test_trace_proxy.py scripts/test_slm_make_sft.py scripts/test_slm_make_tasks.py scripts/test_trace_runner.py scripts/test_slm_scripted.py scripts/test_slm_check_sft.py scripts/test_gate_spec.py scripts/test_req_coverage.py scripts/test_psd_corpus.py scripts/test_sign.py >"$log/stats" 2>&1 \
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
