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
