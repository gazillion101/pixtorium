#!/usr/bin/env bash
# Spec-assurance phase 2: the conformance properties with 100 times their
# cases and command sequences three times as long, against the oracle of
# this checkout's spec. Run on this machine (never CI), for example at
# night; the last result goes to reports/spec-long-latest.txt (kept out of
# git), and scripts/gate.sh shows it. A failure's shrunk case is kept in
# proptest-regressions/ and belongs in spec/README.md's "What the oracle
# has caught" once fixed.
#   scripts/spec_long.sh [SCALE]
set -u
cd "$(dirname "$0")/.."
scale=${1:-100}
mkdir -p reports
log=reports/spec-long-$(date +%Y%m%d-%H%M).log
cap=()
systemd-run --user --scope -q true 2>/dev/null && cap=(systemd-run --user --scope -q -p MemoryMax=10G)
t0=$(date +%s)
"${cap[@]}" env -u LD_LIBRARY_PATH nix develop --command bash -c \
  "make oracle && PIXTORIUM_SPEC_SCALE=$scale PIXTORIUM_REQUIRE_ORACLE=1 cargo test --release --lib spec_conformance" \
  >"$log" 2>&1
rc=$?
result=$(grep -E "^test result" "$log" | tail -1)
echo "$(date '+%F %R') scale $scale, $(( ($(date +%s) - t0) / 60 )) min, exit $rc: ${result:-no test result} ($log)" \
  | tee reports/spec-long-latest.txt
exit $rc
