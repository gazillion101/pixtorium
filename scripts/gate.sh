#!/usr/bin/env bash
# Every check, locally; exits non-zero (and says why) if any fails. Run it
# before every commit: CI minutes are limited, so this is the real gate.
#
#   scripts/gate.sh          format, clippy (native and wasm), all tests, stats tests
#   scripts/gate.sh --spec   also the Agda spec check (needs nix)
#   scripts/gate.sh --web    also build the web app and smoke-test it in headless
#                            Chrome (scripts/web_smoke.mjs; a few minutes more),
#                            and compare its screens with their baselines
#                            (scripts/pixel_check.mjs; --update after a change
#                            meant to alter one)
#
# Do not pipe it into tail/grep before `&&`: that hides the exit code.
cd "$(dirname "$0")/.." || exit 2
fail=0
log=$(mktemp -d)
cargo fmt || fail=1
# The repository is public: no names or recovery details (CLAUDE.md).
python3 scripts/check_clean.py >"$log/clean" 2>&1 \
  || { echo "CLEAN CHECK FAILED"; head -20 "$log/clean"; fail=1; }
cargo clippy --all-targets -- -D warnings -A clippy::needless_range_loop >"$log/clippy" 2>&1 \
  || { echo "CLIPPY FAILED"; grep -E "^(warning|error)" -A8 "$log/clippy" | head -20; fail=1; }
cargo clippy --target wasm32-unknown-unknown --lib -- -D warnings -A clippy::needless_range_loop >"$log/wasm" 2>&1 \
  || { echo "WASM CLIPPY FAILED"; grep -E "^(warning|error)" -A8 "$log/wasm" | head -20; fail=1; }
# --spec: the oracle is rebuilt (and checked) first, so the plain test run
# below never compares the code with an oracle of an older spec.
if [ "${1:-}" = "--spec" ] || [ "${2:-}" = "--spec" ]; then
  env -u LD_LIBRARY_PATH nix develop --command make spec-check >"$log/spec" 2>&1 \
    || { echo "SPEC CHECK FAILED"; tail -15 "$log/spec"; fail=1; }
fi
cargo test >"$log/test" 2>&1 \
  || { echo "TESTS FAILED"; grep -E "FAILED|panicked" -A4 "$log/test" | head -30; fail=1; }
grep -E "^test result" "$log/test" | sort | uniq -c
python3 -m unittest scripts/test_stats.py scripts/test_fit.py scripts/test_site.py scripts/test_single_file.py scripts/test_i18n.py scripts/test_fonts.py scripts/test_channels.py scripts/test_licenses.py >"$log/stats" 2>&1 \
  || { echo "STATS TESTS FAILED"; tail -5 "$log/stats"; fail=1; }
if [ "${1:-}" = "--web" ] || [ "${2:-}" = "--web" ]; then
  scripts/build-site.sh >"$log/site" 2>&1 \
    || { echo "SITE BUILD FAILED"; tail -15 "$log/site"; fail=1; }
  node scripts/web_smoke.mjs >"$log/web" 2>&1 \
    || { echo "WEB SMOKE TEST FAILED"; cat "$log/web"; fail=1; }
  node scripts/pixel_check.mjs >"$log/pixels" 2>&1 \
    || { echo "PIXEL CHECK FAILED (if the change was meant: node scripts/pixel_check.mjs --update NAME)"; cat "$log/pixels"; fail=1; }
fi
[ $fail = 0 ] && echo "ALL CHECKS PASSED"
exit $fail
