#!/usr/bin/env bash
# D-8: builds the installers and puts them on pixtorium.com/download/.
#
#   scripts/publish_downloads.sh RUN_ID...
#
# RUN_ID is a finished run of the release workflow (Actions › release ›
# Run workflow; `gh run list -w release`), which built Windows and macOS;
# several when the builds come from more than one run (a platform run
# again after a runner failure).
# Linux is built here in the manylinux 2.28 image (glibc 2.28, so it runs
# on the distributions still supported, D-2), the Windows installers made
# here with NSIS. Uploads dist/ to downloads/ and writes
# deploy/downloads.json; commit that and run scripts/deploy.sh to show the
# page.
set -euo pipefail
cd "$(dirname "$0")/.."
[ $# -gt 0 ] || { echo "usage: scripts/publish_downloads.sh RUN_ID... (gh run list -w release)" >&2; exit 1; }
runs=("$@")
export AWS_DEFAULT_REGION="${AWS_DEFAULT_REGION:-us-east-2}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

# Linux, in the old-glibc image (D-2), with the glibc-2-28 feature; the
# image's Rust and the crates are kept in ~/.cache/pixtorium-docker. The
# microphone's library (ALSA) needs its headers and speech input clang,
# installed in the image
# first, so the container runs as root and hands what it wrote back after.
cache="$HOME/.cache/pixtorium-docker"
mkdir -p "$cache/cargo" "$cache/rustup" target-compat
docker run --rm --platform linux/amd64 -e HOME=/tmp -e RUSTUP_HOME=/cache/rustup \
  -e CARGO_HOME=/cache/cargo -e CARGO_TARGET_DIR=/src/target-compat \
  -v "$cache":/cache -v "$PWD":/src -w /src quay.io/pypa/manylinux_2_28_x86_64 bash -c '
    dnf -q -y install alsa-lib-devel clang-devel >/dev/null
    [ -x /cache/cargo/bin/cargo ] ||
      curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.94 --no-modify-path
    export PATH=/cache/cargo/bin:$PATH
    cargo build --release --bins --features glibc-2-28; s=$?
    chown -R '"$(id -u):$(id -g)"' /src/target-compat /cache
    exit $s'
# Nothing newer than glibc 2.28 (D-2).
for b in pixtorium pixtorium-mcp; do
  newest=$(objdump -T "target-compat/release/$b" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)
  [ "$newest" = GLIBC_2.28 ] || { echo "$b needs $newest" >&2; exit 1; }
done
python3 scripts/package.py deb --bins target-compat/release
python3 scripts/package.py rpm --bins target-compat/release

# D-22: each system is signed when its secrets and tools are in place
# (scripts/sign.sh ready), unless PIXTORIUM_SIGN=0; the other is left as
# the workflow made it, and the list below records which (D-5).
signed() {
  [ "${PIXTORIUM_SIGN:-1}" != 0 ] && scripts/sign.sh ready "$1"
}
windows_signed=false; macos_signed=false
signed windows && windows_signed=true || echo "the Windows installers stay unsigned"
signed macos && macos_signed=true || echo "the macOS image stays unsigned"

# Windows and macOS, from the workflow run.
rm -rf dist/ci && mkdir -p dist/ci
for run in "${runs[@]}"; do gh run download "$run" --dir dist/ci; done
python3 scripts/package.py windows x64 --bins dist/ci/windows-x64
python3 scripts/package.py windows arm64 --bins dist/ci/windows-arm64
cp dist/ci/macos-*/pixtorium-*.dmg dist/
if $macos_signed; then
  scripts/sign.sh macos "dist/pixtorium-$version-macos-arm64.dmg"
fi

files=(
  "dist/pixtorium-$version-windows-x64-setup.exe|windows|Windows x64|$windows_signed"
  "dist/pixtorium-$version-windows-arm64-setup.exe|windows|Windows ARM64|$windows_signed"
  "dist/pixtorium-$version-macos-arm64.dmg|macos|Apple Silicon|$macos_signed"
  "dist/pixtorium_${version}_amd64.deb|linux|Ubuntu, Debian (.deb)|"
  "dist/pixtorium-$version-1.x86_64.rpm|linux|Fedora, RHEL, openSUSE (.rpm)|"
)
entries=()
for f in "${files[@]}"; do
  IFS='|' read -r path system label is_signed <<< "$f"
  [ -f "$path" ] || { echo "missing $path" >&2; exit 1; }
  name=$(basename "$path")
  aws s3 cp "$path" "s3://pixtorium-website/downloads/$name" \
    --cache-control "public, max-age=300" --content-disposition "attachment; filename=\"$name\""
  sha=$(python3 -c 'import hashlib, sys; print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' "$path")
  size=$(($(wc -c < "$path")))
  entries+=("{\"name\": \"$name\", \"system\": \"$system\", \"label\": \"$label\", \"size\": $size, \"sha256\": \"$sha\"${is_signed:+, \"signed\": $is_signed}}")
done
{
  echo "{\"version\": \"$version\", \"files\": ["
  (IFS=,; echo "${entries[*]}" | python3 -c 'import sys; print(sys.stdin.read().strip().replace("},{", "},\n{"))')
  echo "]}"
} > deploy/downloads.json
python3 -m json.tool deploy/downloads.json > /dev/null
echo "uploaded; commit deploy/downloads.json and run scripts/deploy.sh"
