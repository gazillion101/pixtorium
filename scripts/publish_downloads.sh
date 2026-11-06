#!/usr/bin/env bash
# D-8: builds the installers and puts them on pixtorium.com/download/.
#
#   scripts/publish_downloads.sh RUN_ID
#
# RUN_ID is a finished run of the release workflow (Actions › release ›
# Run workflow; `gh run list -w release`), which built Windows and macOS.
# Linux is built here in the manylinux 2.28 image (glibc 2.28, so it runs
# on the distributions still supported, D-2), the Windows installers made
# here with NSIS. Uploads dist/ to downloads/ and writes
# deploy/downloads.json; commit that and run scripts/deploy.sh to show the
# page.
set -euo pipefail
cd "$(dirname "$0")/.."
run=${1:?the release workflow run id (gh run list -w release)}
export AWS_DEFAULT_REGION="${AWS_DEFAULT_REGION:-us-east-2}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

# Linux, in the old-glibc image (D-2), with the glibc-2-28 feature; the
# image's Rust and the crates are kept in ~/.cache/pixtorium-docker.
cache="$HOME/.cache/pixtorium-docker"
mkdir -p "$cache/cargo" "$cache/rustup" target-compat
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -e RUSTUP_HOME=/cache/rustup \
  -e CARGO_HOME=/cache/cargo -e CARGO_TARGET_DIR=/src/target-compat \
  -v "$cache":/cache -v "$PWD":/src -w /src quay.io/pypa/manylinux_2_28_x86_64 bash -c '
    [ -x /cache/cargo/bin/cargo ] ||
      curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.94 --no-modify-path
    export PATH=/cache/cargo/bin:$PATH
    cargo build --release --bins --features glibc-2-28'
# Nothing newer than glibc 2.28 (D-2).
for b in pixtorium pixtorium-mcp; do
  newest=$(objdump -T "target-compat/release/$b" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)
  [ "$newest" = GLIBC_2.28 ] || { echo "$b needs $newest" >&2; exit 1; }
done
python3 scripts/package.py deb --bins target-compat/release
python3 scripts/package.py rpm --bins target-compat/release

# Windows and macOS, from the workflow run.
rm -rf dist/ci && mkdir -p dist/ci
gh run download "$run" --dir dist/ci
python3 scripts/package.py windows x64 --bins dist/ci/windows-x64
python3 scripts/package.py windows arm64 --bins dist/ci/windows-arm64
cp dist/ci/macos-*/pixtorium-*.dmg dist/
# D-22: signed and notarized here (scripts/sign.sh macos), unless PIXTORIUM_SIGN=0.
if [ "${PIXTORIUM_SIGN:-1}" != 0 ] && [ -f "$HOME/.config/pixtorium/sign.env" ]; then
  scripts/sign.sh macos "dist/pixtorium-$version-macos-arm64.dmg"
else
  echo "not signing the macOS image (PIXTORIUM_SIGN=0 or no sign.env)"
fi

files=(
  "dist/pixtorium-$version-windows-x64-setup.exe|windows|Windows x64"
  "dist/pixtorium-$version-windows-arm64-setup.exe|windows|Windows ARM64"
  "dist/pixtorium-$version-macos-arm64.dmg|macos|Apple Silicon"
  "dist/pixtorium_${version}_amd64.deb|linux|Ubuntu, Debian (.deb)"
  "dist/pixtorium-$version-1.x86_64.rpm|linux|Fedora, RHEL, openSUSE (.rpm)"
)
entries=()
for f in "${files[@]}"; do
  IFS='|' read -r path system label <<< "$f"
  [ -f "$path" ] || { echo "missing $path" >&2; exit 1; }
  name=$(basename "$path")
  aws s3 cp "$path" "s3://pixtorium-website/downloads/$name" \
    --cache-control "public, max-age=300" --content-disposition "attachment; filename=\"$name\""
  sha=$(sha256sum "$path" | cut -d' ' -f1)
  size=$(stat -c %s "$path")
  entries+=("{\"name\": \"$name\", \"system\": \"$system\", \"label\": \"$label\", \"size\": $size, \"sha256\": \"$sha\"}")
done
{
  echo "{\"version\": \"$version\", \"files\": ["
  (IFS=,; echo "${entries[*]}" | sed 's/},{/},\n{/g')
  echo "]}"
} > deploy/downloads.json
python3 -m json.tool deploy/downloads.json > /dev/null
echo "uploaded; commit deploy/downloads.json and run scripts/deploy.sh"
