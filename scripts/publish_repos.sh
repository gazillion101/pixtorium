#!/usr/bin/env bash
# D-16 to D-18: puts the current release (dist/ and deploy/downloads.json,
# after scripts/publish_downloads.sh) into the package channels:
#
#   - the apt, rpm and pacman repositories on pixtorium.com/downloads/ (signed)
#   - the AUR package pixtorium-bin (if ~/.config/pixtorium/aur is a clone
#     of ssh://aur@aur.archlinux.org/pixtorium-bin.git)
#   - the Homebrew tap gazillion101/homebrew-tap
#
# A channel that cannot be reached is reported, not fatal: run this again.
set -uo pipefail
cd "$(dirname "$0")/.."
if [ -f "$HOME/.config/pixtorium/deploy.env" ]; then
  set -a; . "$HOME/.config/pixtorium/deploy.env"; set +a
fi
export AWS_DEFAULT_REGION="${AWS_DEFAULT_REGION:-us-east-2}"
bucket=s3://pixtorium-website
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
listed=$(python3 -c "import json; print(json.load(open('deploy/downloads.json'))['version'])")
[ "$version" = "$listed" ] || { echo "downloads.json is $listed, Cargo.toml $version" >&2; exit 1; }
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
failed=0

# The repositories: made, then uploaded with short caches (their metadata
# changes at each release); the packages themselves never change.
python3 scripts/repos.py apt "$stage/apt" >/dev/null || exit 1
python3 scripts/repos.py rpm "$stage/rpm" >/dev/null || exit 1
for r in apt rpm; do
  aws s3 sync "$stage/$r" "$bucket/downloads/$r" --delete \
    --cache-control "public, max-age=300" || { echo "$r repository: upload failed" >&2; failed=1; }
done
# pacman (built in an Arch container).
if python3 scripts/repos.py arch "$stage/arch" >/dev/null; then
  aws s3 sync "$stage/arch" "$bucket/downloads/arch" --delete \
    --cache-control "public, max-age=300" || { echo "pacman repository: upload failed" >&2; failed=1; }
else
  echo "pacman repository: not built" >&2; failed=1
fi
if [ -n "${CLOUDFRONT_DISTRIBUTION_ID:-}" ]; then
  aws cloudfront create-invalidation --distribution-id "$CLOUDFRONT_DISTRIBUTION_ID" \
    --paths "/downloads/apt/*" "/downloads/rpm/*" "/downloads/arch/*" >/dev/null
fi
echo "apt, rpm and pacman repositories: $version"

# Arch User Repository.
aur="$HOME/.config/pixtorium/aur"
if [ -d "$aur/.git" ]; then
  python3 scripts/repos.py aur "$aur" >/dev/null &&
    git -C "$aur" add PKGBUILD .SRCINFO &&
    git -C "$aur" commit -q -m "pixtorium-bin $version" &&
    git -C "$aur" push -q origin HEAD:master &&
    echo "AUR: $version" || { echo "AUR: not updated" >&2; failed=1; }
else
  echo "AUR: skipped ($aur is not a clone of the AUR repository)"
fi

# Homebrew tap.
tap="$HOME/.config/pixtorium/homebrew-tap"
[ -d "$tap/.git" ] || gh repo clone gazillion101/homebrew-tap "$tap" -- -q 2>/dev/null
if [ -d "$tap/.git" ]; then
  git -C "$tap" pull -q --ff-only 2>/dev/null
  python3 scripts/repos.py cask "$tap" >/dev/null &&
    git -C "$tap" add Casks/pixtorium.rb &&
    { git -C "$tap" diff --cached --quiet || git -C "$tap" commit -q -m "pixtorium $version"; } &&
    git -C "$tap" push -q origin HEAD &&
    echo "Homebrew tap: $version" || { echo "Homebrew tap: not updated" >&2; failed=1; }
else
  echo "Homebrew tap: skipped (gazillion101/homebrew-tap not found)"
fi
exit $failed
