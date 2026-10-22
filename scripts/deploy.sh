#!/usr/bin/env bash
# Builds the site and uploads it to pixtorium.com from this computer
# (docs/requirements/site.md, W-10). Replaces the GitHub Actions deploy,
# which costs minutes: run it by hand after a change worth publishing.
#
#   scripts/deploy.sh            build and upload what is committed on main
#   scripts/deploy.sh --dry-run  build, and show what would change
#
# Needs the AWS CLI with credentials for the pixtorium account (the default
# profile here), trunk, and python3 with pillow.
set -euo pipefail
cd "$(dirname "$0")/.."
# The site's AWS details live outside the repository, in
# ~/.config/pixtorium/deploy.env (CLOUDFRONT_DISTRIBUTION_ID=…,
# AWS_DEFAULT_REGION=…); the environment wins.
if [ -f "$HOME/.config/pixtorium/deploy.env" ]; then
  set -a; . "$HOME/.config/pixtorium/deploy.env"; set +a
fi
: "${CLOUDFRONT_DISTRIBUTION_ID:?set it in ~/.config/pixtorium/deploy.env}"
export AWS_DEFAULT_REGION="${AWS_DEFAULT_REGION:-us-east-2}"

branch=$(git rev-parse --abbrev-ref HEAD)
if [ "$branch" != main ]; then echo "on $branch, not main: refusing to deploy" >&2; exit 1; fi
if [ -n "$(git status --porcelain)" ]; then
  echo "uncommitted changes: the site would not match what is committed" >&2; exit 1
fi
git fetch -q origin main
if [ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]; then
  echo "main differs from origin/main: push (or pull) first" >&2; exit 1
fi

aws sts get-caller-identity --query Arn --output text
scripts/build-site.sh

if [ "${1:-}" = "--dry-run" ]; then
  # The same selections as deploy/upload.sh (old hashed files stay a day).
  aws s3 sync build/site s3://pixtorium-website --dryrun \
    --exclude "*" --include "app/*-????????????????.*" --include "app/*-????????????????_bg.wasm"
  aws s3 sync build/site s3://pixtorium-website --delete --dryrun \
    --exclude "app/*-????????????????.*" --exclude "app/*-????????????????_bg.wasm" \
    --exclude "downloads/*"
  echo "dry run: nothing uploaded"
  exit 0
fi
# The security headers (CSP names the hosts the page may call, W-8) live in
# CloudFront, not the bucket: bring them in line with deploy/headers-policy.json.
policy=$(aws cloudfront list-response-headers-policies --type custom \
  --query "ResponseHeadersPolicyList.Items[?ResponseHeadersPolicy.ResponseHeadersPolicyConfig.Name=='pixtorium-security'].ResponseHeadersPolicy.Id" --output text)
etag=$(aws cloudfront get-response-headers-policy-config --id "$policy" --query ETag --output text)
aws cloudfront update-response-headers-policy --id "$policy" --if-match "$etag" \
  --response-headers-policy-config file://deploy/headers-policy.json >/dev/null
echo "security headers updated"
deploy/upload.sh
echo "deployed $(git rev-parse --short HEAD) to https://pixtorium.com"
