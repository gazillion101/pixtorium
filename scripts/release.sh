#!/usr/bin/env bash
# D-10: cuts a release (docs/requirements/distribution.md).
#
#   scripts/release.sh --draft     the commits since the last release, to
#                                  write CHANGELOG.md's entry from
#   scripts/release.sh X.Y.Z       release X.Y.Z
#
# Before releasing, CHANGELOG.md needs a "## X.Y.Z — DATE" entry written for
# people (it is shown on the download page). Then: the version in
# Cargo.toml, a commit and the tag vX.Y.Z (pushed: CI runs on it), the
# release workflow for Windows and macOS, scripts/publish_downloads.sh
# (Linux, the Windows installers, the upload), the downloads list
# committed, the site deployed, and the package channels (scripts/publish_repos.sh, D-20).
set -euo pipefail
cd "$(dirname "$0")/.."
last=$(git describe --tags --abbrev=0 --match 'v*' 2>/dev/null || true)
if [ "${1:-}" = "--draft" ]; then
  git log --no-merges --format='- %s' ${last:+"$last"..}HEAD
  exit 0
fi
new=${1:?"usage: scripts/release.sh X.Y.Z (or --draft)"}
[[ $new =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "not a version: $new" >&2; exit 1; }
# Everything the release needs on this computer (Linux or macOS), asked for
# before anything is changed: all that is missing is said in one go.
missing=0
need() { # need WHAT COMMAND...: WHAT is said when the command fails
  local what=$1; shift
  "$@" >/dev/null 2>&1 || { echo "missing: $what" >&2; missing=1; }
}
need "nix, for the Agda spec check (https://nixos.org/download)" command -v nix
need "a GitHub sign-in (gh auth login -h github.com)" gh auth status
need "Docker, running, for the Linux build" docker info
need "AWS credentials, for the upload (aws sts get-caller-identity)" aws sts get-caller-identity
need "dpkg-deb, for the .deb (on macOS: brew install dpkg)" command -v dpkg-deb
need "rpmbuild and rpmsign, for the .rpm (on macOS: brew install rpm)" command -v rpmbuild rpmsign
need "makensis, for the Windows installers (on macOS: brew install makensis)" command -v makensis
need "the site's settings in ~/.config/pixtorium/deploy.env (CLOUDFRONT_DISTRIBUTION_ID), for the deploy" \
  grep -q '^CLOUDFRONT_DISTRIBUTION_ID=' "$HOME/.config/pixtorium/deploy.env"
need "trunk, for the site (cargo install trunk)" command -v trunk
need "the repository key, for the package channels (PIXTORIUM_GNUPGHOME, or ~/.config/pixtorium/repo-gnupg)" \
  sh -c 'GNUPGHOME="${PIXTORIUM_GNUPGHOME:-$HOME/.config/pixtorium/repo-gnupg}" gpg --list-secret-keys --with-colons | grep -q "^sec"'
[ $missing = 0 ] || { echo "not released: nothing was changed" >&2; exit 1; }
[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || { echo "not on main" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "uncommitted changes" >&2; exit 1; }
git fetch -q origin main --tags
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "main differs from origin/main" >&2; exit 1; }
old=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
python3 - "$old" "$new" <<'PY'
import sys
o, n = (tuple(map(int, v.split('.'))) for v in sys.argv[1:])
# The same version is allowed: Cargo.toml may name the coming release
# before it is cut (the tag check below keeps it from being cut twice).
sys.exit(0 if n >= o else f"{sys.argv[2]} is older than {sys.argv[1]}")
PY
! git rev-parse -q --verify "v$new" >/dev/null || { echo "v$new exists" >&2; exit 1; }
# Every message translated in every language (CLAUDE.md rule).
python3 scripts/check_translated.py
# The Agda spec check passes on what is released: the oracle built from
# this commit's spec, and the code held to it (about two minutes).
mkdir -p target
env -u LD_LIBRARY_PATH nix develop --command make spec-check >target/release-spec.log 2>&1 \
  || { tail -15 target/release-spec.log; echo "the spec check fails: not released (target/release-spec.log)" >&2; exit 1; }
# The entry for people: there, with something in it, and naming no old
# engine or predecessor (W-5).
python3 - "$new" <<'PY'
import re, sys
v = sys.argv[1]
t = open('CHANGELOG.md').read()
m = re.search(rf'^## {re.escape(v)} — \d{{4}}-\d\d-\d\d\n(.*?)(?=^## |\Z)', t, re.M | re.S)
if not m or not re.search(r'^- ', m.group(1), re.M):
    sys.exit(f'CHANGELOG.md has no "## {v} — DATE" entry with items (scripts/release.sh --draft helps)')
bad = re.search(r'(?i)\bengine\b|1\.55|\b[35]\.0\b|picture ?man', m.group(1))
if bad:
    sys.exit(f'CHANGELOG.md {v}: "{bad.group(0)}" must not be shown')
PY

# The package's own version: the first one in Cargo.toml.
python3 - "$old" "$new" <<'PY'
import sys
old, new = sys.argv[1:]
t = open('Cargo.toml').read()
line = f'version = "{old}"'
assert line in t, line
open('Cargo.toml', 'w').write(t.replace(line, f'version = "{new}"', 1))
PY
cargo update -p pixtorium --offline -q
git diff --quiet || git commit -q -am "Pixtorium $new"
git tag -a "v$new" -m "Pixtorium $new"
git push -q origin main "v$new"
echo "tagged v$new"

# Windows and macOS.
gh workflow run release.yml --ref "v$new"
sleep 15
run=$(gh run list -w release -L 5 --json databaseId,headBranch \
  -q "[.[] | select(.headBranch == \"v$new\")][0].databaseId")
[ -n "$run" ] || { echo "the release run did not start" >&2; exit 1; }
gh run watch "$run" --exit-status
scripts/publish_downloads.sh "$run"
git add deploy/downloads.json
git commit -q -m "Downloads for $new"
git push -q origin main
scripts/deploy.sh
# D-20: the package channels, from what is now published. A channel that
# cannot be reached does not undo the release: run the script again.
scripts/publish_repos.sh || echo "some package channel was not updated: run scripts/publish_repos.sh" >&2
echo "released $new"
