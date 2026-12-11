#!/usr/bin/env bash
# The full gate, once a night, on main as it is (owner, 2026-11-20: changes
# land after `gate.sh --quick`; the full run, which seldom finds anything,
# is not paid per change). Every test, the spec check, the PSD corpus and
# the browser checks (`gate.sh --all --web`), in a worktree of its own with
# a build folder kept between nights. The result, with the commit, goes to
# reports/nightly-gate-latest.txt (kept out of git); nothing is pushed.
# Run by the systemd user timer pixtorium-nightly-gate (06:45, after the
# small-model night stops at 06:40) on the Linux machine, or by hand.
set -u
REPO=$HOME/work/pixtorium
# The worktree and build folder on the large disk where there is one (the
# Linux machine), else beside the repository (a Mac).
BIG=/mnt/large
[ -d "$BIG" ] || BIG=$HOME/work/.pixtorium-nightly
WT=$BIG/wt/nightly
OUT=$REPO/reports
mkdir -p "$OUT" "$BIG/wt"
export CARGO_TARGET_DIR=$BIG/cargo-target/nightly
if [ ! -d "$WT" ]; then
  git -C "$REPO" worktree add -q --detach "$WT" main || exit 1
fi
cd "$WT" || exit 1
git checkout -q --detach main || exit 1
sha=$(git rev-parse --short HEAD)
log=$OUT/nightly-gate-$(date +%Y%m%d).log
t0=$(date +%s)
scripts/gate.sh --all --web >"$log" 2>&1
rc=$?
mins=$(( ($(date +%s) - t0) / 60 ))
if [ $rc = 0 ]; then
  summary="passed"
else
  summary="FAILED: $(grep -E 'FAILED|WORSE|FELL|^FAIL ' "$log" | grep -v '^test result' | head -5 | tr '\n' ';')"
fi
echo "$(date '+%F %R') main $sha, $mins min, gate exit $rc: $summary ($log)" | tee "$OUT/nightly-gate-latest.txt"
exit $rc
