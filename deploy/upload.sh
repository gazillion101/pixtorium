#!/usr/bin/env bash
# Uploads build/site to pixtorium.com (W-9, W-10): content-hashed files
# cached for a year, everything else revalidated; then invalidates the HTML.
# Needs CLOUDFRONT_DISTRIBUTION_ID and AWS credentials.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${CLOUDFRONT_DISTRIBUTION_ID:?set CLOUDFRONT_DISTRIBUTION_ID}"
bucket=s3://pixtorium-website
src=build/site
# The app's hashed files (name-0123456789abcdef.ext) never change.
aws s3 sync "$src" "$bucket" --exclude "*" \
  --include "app/*-????????????????.*" --include "app/*-????????????????_bg.wasm" \
  --exclude "*.wasm" --cache-control "public, max-age=31536000, immutable"
# The app's WebAssembly, gzipped here: CloudFront compresses only files
# under 10 MB.
for w in "$src"/app/*_bg.wasm; do
  key="app/$(basename "$w")"
  if ! aws s3api head-object --bucket "${bucket#s3://}" --key "$key" >/dev/null 2>&1; then
    gzip -9 -c "$w" > "$w.gz"
    aws s3 cp "$w.gz" "$bucket/$key" --content-type application/wasm \
      --content-encoding gzip --cache-control "public, max-age=31536000, immutable"
    rm "$w.gz"
  fi
done
# Everything else: revalidate on each visit.
# D-8: downloads/ holds the installers (scripts/publish_downloads.sh),
# never deleted here.
aws s3 sync "$src" "$bucket" --delete \
  --exclude "app/*-????????????????.*" --exclude "app/*-????????????????_bg.wasm" \
  --exclude "downloads/*" \
  --cache-control "public, max-age=0, must-revalidate"
# Old builds' hashed files: kept a day (a page opened before this deploy may
# still be loading them), then removed.
cutoff=$(date -u -d '1 day ago' +%Y-%m-%dT%H:%M:%S 2>/dev/null || date -u -v-1d +%Y-%m-%dT%H:%M:%S)
aws s3api list-objects-v2 --bucket "${bucket#s3://}" --prefix app/ \
  --query "Contents[?LastModified<'${cutoff}'].Key" --output text | tr '\t' '\n' | while read -r key; do
  [ -z "$key" ] || [ "$key" = None ] && continue
  [ -e "$src/$key" ] && continue
  aws s3 rm "$bucket/$key" >/dev/null
done
aws cloudfront create-invalidation --distribution-id "$CLOUDFRONT_DISTRIBUTION_ID" \
  --paths "/" "/index.html" "/style.css" "/app/" "/app/index.html" "/app/start.js" \
  "/download/" "/download/index.html" "/release-notes/" "/release-notes/index.html" \
  "/404.html" >/dev/null
echo "uploaded"
