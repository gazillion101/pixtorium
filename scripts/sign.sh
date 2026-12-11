#!/usr/bin/env bash
# D-22: signs the installers from this computer, with Linux tools only.
#
#   scripts/sign.sh check                    the secrets and tools are in place
#   scripts/sign.sh ready macos|windows      the same for one system (exit 1 says why not)
#   scripts/sign.sh windows FILE...          Authenticode, Azure Trusted Signing (jsign)
#   scripts/sign.sh macos DMG                Developer ID, notarized and stapled (rcodesign)
#
# The secrets live outside the repository: ~/.config/pixtorium/sign.env
# (ids, the Azure client secret; mode 600) and ~/.config/pixtorium/sign/
# (the Developer ID key and certificate, the App Store Connect API key).
# PIXTORIUM_SIGN=0 skips signing (package.py and publish_downloads.sh ask);
# PIXTORIUM_SIGN_DRY=1 does everything but the signing and notarizing, for
# a check without secrets. The two systems are independent: package.py and
# publish_downloads.sh sign what `ready` says can be signed and leave the
# rest as the workflow made it, saying so.
#
# macOS: the workflow's disk image (ad-hoc signed, D-4) is opened with 7-Zip,
# every program and library in the app is signed with the hardened runtime,
# the app as a whole last, a new disk image is built (mkfs.hfsplus,
# hfsplus and dmg from libdmg-hfsplus), signed, sent to Apple's notary
# service and stapled.
# Windows: each file is signed with a timestamp (RFC 3161, Microsoft's
# authority); the token for the signing service comes from the app
# registration's client credentials.
set -euo pipefail

conf="${PIXTORIUM_SIGN_CONF:-$HOME/.config/pixtorium}"
env_file="$conf/sign.env"
dir="$conf/sign"
dry="${PIXTORIUM_SIGN_DRY:-0}"

say() { echo "sign: $*" >&2; }
die() { say "$*"; exit 1; }

load_env() {
  if [ -f "$env_file" ]; then
    # shellcheck disable=SC1090
    set -a; . "$env_file"; set +a
  elif [ "$dry" != 1 ]; then
    die "no $env_file (see the header of this script)"
  fi
}

# A tool from the user's nix profile runs outside the nix shell's library path.
tool() { env -u LD_LIBRARY_PATH "$@"; }

need() { command -v "$1" >/dev/null 2>&1 || die "$1 is not installed ($2)"; }

check_macos() {
  need rcodesign "nix profile install nixpkgs#rcodesign"
  need 7z "p7zip"
  need mkfs.hfsplus "nix profile install nixpkgs#hfsprogs"
  need hfsplus "libdmg-hfsplus, built from source"
  need dmg "libdmg-hfsplus, built from source"
  [ "$dry" = 1 ] && return 0
  [ -f "$dir/apple-dev-id-key.pem" ] || die "no $dir/apple-dev-id-key.pem"
  [ -f "$dir/developer-id-application.pem" ] || die "no $dir/developer-id-application.pem (the .cer from Apple, as PEM)"
  [ -f "$dir/app-store-connect-api-key.json" ] || die "no $dir/app-store-connect-api-key.json (rcodesign encode-app-store-connect-api-key)"
  [ -n "${APPLE_TEAM_ID:-}" ] || die "APPLE_TEAM_ID is not set in $env_file"
}

check_windows() {
  need jsign "nix profile install nixpkgs#jsign"
  need curl curl
  [ "$dry" = 1 ] && return 0
  for v in AZURE_TENANT_ID AZURE_CLIENT_ID AZURE_CLIENT_SECRET TRUSTED_SIGNING_ENDPOINT \
      TRUSTED_SIGNING_ACCOUNT TRUSTED_SIGNING_PROFILE; do
    [ -n "${!v:-}" ] || die "$v is not set in $env_file"
  done
}

# An access token for the signing service, from the client credentials.
azure_token() {
  curl -sS -f -X POST "https://login.microsoftonline.com/$AZURE_TENANT_ID/oauth2/v2.0/token" \
    --data-urlencode "client_id=$AZURE_CLIENT_ID" \
    --data-urlencode "client_secret=$AZURE_CLIENT_SECRET" \
    --data-urlencode "scope=https://codesigning.azure.net/.default" \
    --data-urlencode "grant_type=client_credentials" |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["access_token"])'
}

sign_windows() {
  check_windows
  [ $# -gt 0 ] || die "windows: give the files to sign"
  if [ "$dry" = 1 ]; then
    say "dry: would sign $* with Trusted Signing"
    return 0
  fi
  local token
  token=$(azure_token) || die "no token from Azure (the tenant, client id or secret)"
  for f in "$@"; do
    tool jsign --storetype TRUSTEDSIGNING --keystore "${TRUSTED_SIGNING_ENDPOINT#https://}" \
      --storepass "$token" --alias "$TRUSTED_SIGNING_ACCOUNT/$TRUSTED_SIGNING_PROFILE" \
      --tsaurl http://timestamp.acs.microsoft.com --tsmode RFC3161 --alg SHA-256 "$f"
    say "signed $f"
  done
}

# rcodesign's signing arguments: the key and certificate, hardened runtime.
apple_args() {
  echo --pem-file "$dir/apple-dev-id-key.pem" --pem-file "$dir/developer-id-application.pem" \
    --team-name "$APPLE_TEAM_ID" --code-signature-flags runtime --for-notarization
}

sign_macos() {
  check_macos
  local in=${1:?macos: give the disk image}
  [ -f "$in" ] || die "no $in"
  local work app vol out size
  work=$(mktemp -d)
  # The folder's name is expanded now: the function's variables are gone
  # when the trap runs.
  # shellcheck disable=SC2064
  trap "rm -rf '$work'" EXIT
  # The image's volume holds Pixtorium.app and the Applications link; the
  # link is not taken out (7-Zip refuses an absolute one), it is made anew.
  tool 7z x -xr'!Applications' -o"$work/in" "$in" >/dev/null
  app=$(find "$work/in" -maxdepth 3 -name Pixtorium.app -type d | head -1)
  [ -n "$app" ] || die "no Pixtorium.app in $in"
  vol=$(dirname "$app")
  rm -f "${vol:?}/Applications" "${vol:?}"/.??* 2>/dev/null || true
  if [ "$dry" != 1 ]; then
    # Every program and library inside, then the app as a whole (its
    # signature seals the rest).
    find "$app" -type f \( -perm -u+x -o -name '*.dylib' \) -not -path '*/MacOS/*' |
      while read -r f; do
        if file -b "$f" | grep -q Mach-O; then
          # shellcheck disable=SC2046
          tool rcodesign sign $(apple_args) "$f" >/dev/null
        fi
      done
    # shellcheck disable=SC2046
    # AS-112: the microphone's entitlement, on the app (its main program).
    tool rcodesign sign $(apple_args) \
      --entitlements-xml-file "$(dirname "$0")/../packaging/macos/pixtorium.entitlements" "$app" >/dev/null
    tool rcodesign verify "$app/Contents/MacOS/pixtorium" >/dev/null
    say "signed $app"
  else
    say "dry: would sign $app"
  fi
  # A new disk image: HFS+, with the Applications link, compressed. The
  # volume is twice the files (the filler needs the room, and the free
  # space packs to nothing); the app's symbolic links stay links, so the
  # bundle's seal still matches.
  size=$(du -sm "$vol" | cut -f1)
  dd if=/dev/zero of="$work/vol.hfs" bs=1M count=0 seek=$((size * 2 + 32)) status=none
  tool mkfs.hfsplus -v Pixtorium "$work/vol.hfs" >/dev/null
  tool hfsplus --symlinks clone_link "$work/vol.hfs" addall "$vol" >/dev/null
  tool hfsplus "$work/vol.hfs" symlink Applications /Applications >/dev/null
  out="${in%.dmg}.signed.dmg"
  tool dmg dmg "$work/vol.hfs" "$out" >/dev/null
  if [ "$dry" != 1 ]; then
    # shellcheck disable=SC2046
    tool rcodesign sign $(apple_args) "$out" >/dev/null
    # Apple's verdict usually comes within minutes, but a new identity's
    # first submissions took longer than rcodesign's ten-minute limit.
    tool rcodesign notary-submit --api-key-file "$dir/app-store-connect-api-key.json" \
      --max-wait-seconds 5400 --staple "$out"
    say "notarized and stapled $out"
  else
    say "dry: would sign and notarize $out"
  fi
  mv "$out" "$in"
  say "$in"
}

cmd=${1:-}
shift || true
# What was asked is checked before the secrets are read: a wrong command
# says how to use the script, wherever the secrets are.
case "$cmd" in
  check|windows|macos) ;;
  ready) case "${1:-}" in macos|windows) ;; *) die "ready: macos or windows" ;; esac ;;
  *) sed -n '2,20p' "$0" >&2; exit 2 ;;
esac
load_env
case "$cmd" in
  check) check_macos; check_windows; say "ready" ;;
  ready)
    case "$1" in
      macos) check_macos ;;
      windows) check_windows ;;
    esac
    say "$1: ready" ;;
  windows) sign_windows "$@" ;;
  macos) sign_macos "$@" ;;
esac
