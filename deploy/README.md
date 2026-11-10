# Deploying pixtorium.com

The site is static: an S3 bucket behind CloudFront, with a CloudFront
function for routing ([router.js](router.js)) and a response headers policy
for the security headers ([headers-policy.json](headers-policy.json),
brought in line on every deploy). docs/requirements/site.md (W-7 to W-10)
says what each piece must do.

## Each deploy

From a developer's computer, with the AWS CLI signed in to the site's
account and its details in `~/.config/pixtorium/deploy.env` (not in the
repository):

```sh
CLOUDFRONT_DISTRIBUTION_ID=…
AWS_DEFAULT_REGION=us-east-2
```

```sh
scripts/deploy.sh --dry-run   # build, and show what would change
scripts/deploy.sh             # build and upload what is committed on main
```

[upload.sh](upload.sh) uploads `build/site` (content-hashed files cached for a
year, the rest revalidated) and leaves `downloads/` alone: the installers
are uploaded by `scripts/publish_downloads.sh` (docs/requirements/distribution.md).

## One-time setup: the page for missing addresses (W-33)

The bucket is private (W-7), so S3 answers **403 AccessDenied** (XML) for a
key it does not have. The distribution maps that, and 404, to the site's own
page. In the CloudFront console, distribution `$CLOUDFRONT_DISTRIBUTION_ID`
› **Error pages** › **Create custom error response**, twice:

| HTTP error code | Customize error response | Response page path | HTTP response code | Error caching minimum TTL |
|---|---|---|---|---|
| 403: Forbidden | Yes | `/404.html` | 404: Not Found | 60 |
| 404: Not Found | Yes | `/404.html` | 404: Not Found | 60 |

Or with the CLI (the same change):

```sh
aws cloudfront get-distribution-config --id "$CLOUDFRONT_DISTRIBUTION_ID" > dist.json
etag=$(python3 -c 'import json; print(json.load(open("dist.json"))["ETag"])')
python3 - <<'PY'
import json
d = json.load(open("dist.json"))["DistributionConfig"]
page = lambda code: {"ErrorCode": code, "ResponsePagePath": "/404.html",
                     "ResponseCode": "404", "ErrorCachingMinTTL": 60}
d["CustomErrorResponses"] = {"Quantity": 2, "Items": [page(403), page(404)]}
json.dump(d, open("dist-config.json", "w"))
PY
aws cloudfront update-distribution --id "$CLOUDFRONT_DISTRIBUTION_ID" \
  --if-match "$etag" --distribution-config file://dist-config.json
```

Check: `curl -sI https://pixtorium.com/nope/` answers `404` and
`curl -s https://pixtorium.com/img/nope.png` is the "Page not found" page.

## Models the app downloads from the site

The denoise model is served from `downloads/models/` (deploys leave
`downloads/` alone, and the router passes it through as a file). The app pins
its SHA-256 (`src/ai/mod.rs`), so a changed file is refused:

```sh
aws s3 cp nafnet-sidd-width32.onnx s3://pixtorium-website/downloads/models/ \
  --cache-control "public, max-age=86400" --content-type application/octet-stream
sha256sum nafnet-sidd-width32.onnx   # must equal the pin in src/ai/mod.rs
```

### TEED (Outline (AI))

`teed.onnx` (0.25 MB) is our own export of the authors' BIPED checkpoint
(`checkpoints/BIPED/7/7_model.pth` in https://github.com/xavysp/TEED, MIT):
the network with a sigmoid on its fused output, dynamic height and width,
opset 17, one file. Upload it the same way, to the same folder:

```sh
aws s3 cp teed.onnx s3://pixtorium-website/downloads/models/ \
  --cache-control "public, max-age=86400" --content-type application/octet-stream
sha256sum teed.onnx   # 0680d0f778148f89fb91a103c106f2a6e2be7ab8110f5e2ab587e88b907a53dd
The four cartoon portrait models (OM-22) are served the same way, from
`downloads/models/cartoon-anime.onnx`, `cartoon-3d.onnx`,
`cartoon-handdrawn.onnx` and
`cartoon-sketch.onnx` (3 to 6 MB each; `scripts/export_cartoon_models.py`
makes them from the authors' graphs). Upload each as above and check each
SHA-256 against the pin in `src/ai/mod.rs` (`CARTOON_ANIME` and the others):

```sh
for s in anime 3d handdrawn sketch; do
  aws s3 cp cartoon-$s.onnx s3://pixtorium-website/downloads/models/ \
    --cache-control "public, max-age=86400" --content-type application/octet-stream
  sha256sum cartoon-$s.onnx
### The painting styles (Styles (AI), OM-23)

Each style is its own network, trained by us (docs/requirements/styles-provenance.md),
about 7 MB, in one file `style-<name>.onnx`. Upload them the same way as the
denoise model, then check each file's SHA-256 against the pin in
`src/ai/mod.rs` (`STYLE_*`); the app refuses a file that differs. Nothing is
downloaded from a third party for them.

```sh
for f in style-*.onnx; do
  aws s3 cp "$f" s3://pixtorium-website/downloads/models/ \
    --cache-control "public, max-age=86400" --content-type application/octet-stream
  sha256sum "$f"   # must equal the pin of that style in src/ai/mod.rs
done
```
