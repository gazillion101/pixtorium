#!/usr/bin/env bash
# Builds pixtorium.com into build/site (docs/requirements/site.md): the
# landing page at the root, the web app under /app/.
set -euo pipefail
cd "$(dirname "$0")/.."
out=build/site
rm -rf "$out"
mkdir -p "$out"
cp -r site/. "$out/"
# The pages are made from the template and the messages (W-34): they are
# not part of what is published.
rm -rf "$out/_src" "$out/i18n" "$out/404.html"
cp assets/appicon/icon_32.png "$out/icon-32.png"
cp assets/appicon/icon_64.png "$out/icon-64.png"
# D-14: the texts of the licenses of the fonts and icons inside the web app.
mkdir -p "$out/licenses"
cp NOTICE "$out/licenses/NOTICE.txt"
cp assets/licenses/*.txt assets/fonts/OFL-*.txt "$out/licenses/"
python3 - <<'PY'
from PIL import Image
Image.open("assets/appicon/icon_256.png").resize((180, 180), Image.LANCZOS).save("build/site/icon-180.png")
PY
trunk build --release --public-url /app/ --dist "$out/app"
# W-8: no inline scripts. Trunk starts the app from an inline module; move
# it into a file of its own.
python3 - "$out/app/index.html" web/start.js <<'PY'
import re, sys, pathlib
p = pathlib.Path(sys.argv[1])
html = p.read_text()
scripts = re.findall(r'<script type="module"(?: nonce="[^"]*")?>(.*?)</script>', html, re.S)
assert len(scripts) == 1, f"expected one inline module, found {len(scripts)}"
# W-16: our own start script (download progress, a held-up network, a
# start that fails), with the names Trunk gave the files.
js = re.search(r"from '(/app/[^']+\.js)'", scripts[0]).group(1)
wasm = re.search(r"module_or_path: '(/app/[^']+_bg\.wasm)'", scripts[0]).group(1)
size = (p.parent / wasm.rsplit("/", 1)[1]).stat().st_size
start = pathlib.Path(sys.argv[2]).read_text()
start = start.replace("__JS__", js).replace("__WASM__", wasm).replace("__WASM_BYTES__", str(size))
assert not re.search(r"__(JS|WASM|WASM_BYTES)__", start), "start.js placeholder left"
(p.parent / "start.js").write_text(start)
html = re.sub(r'<script type="module"(?: nonce="[^"]*")?>.*?</script>',
              '<script type="module" src="/app/start.js"></script>', html, flags=re.S)
# The start script downloads the editor itself (with progress); a preload
# would fetch it a second time.
html = re.sub(r'<link[^>]*rel="preload"[^>]*_bg\.wasm[^>]*>\s*', "", html)
assert "_bg.wasm" not in html, "wasm preload left"
assert "<script>" not in html and "onload=" not in html, "inline script left"
p.write_text(html)
PY
# W-24: the Web Worker's files get a content hash in their names, as
# Trunk gives the editor's, so a new build's worker is never taken from a
# cache (hashed files are cached for a year, W-9); the loader, which the
# editor starts by name, is revalidated and names them.
python3 - "$out/app" <<'PY'
import hashlib, pathlib, sys
app = pathlib.Path(sys.argv[1])
js, wasm, loader = (app / "pixtorium-worker.js", app / "pixtorium-worker_bg.wasm",
                    app / "pixtorium-worker_loader.js")
h = hashlib.sha256(js.read_bytes() + wasm.read_bytes()).hexdigest()[:16]
js.rename(app / f"pixtorium-worker-{h}.js")
wasm.rename(app / f"pixtorium-worker-{h}_bg.wasm")
text = loader.read_text()
assert "./pixtorium-worker.js" in text and "./pixtorium-worker_bg.wasm" in text, text
text = (text.replace("./pixtorium-worker.js", f"./pixtorium-worker-{h}.js")
            .replace("./pixtorium-worker_bg.wasm", f"./pixtorium-worker-{h}_bg.wasm"))
# Trunk's shim starts the worker with the path alone, which wasm-bindgen
# warns about in the console each time a worker starts; it takes one object.
import re
text, n = re.subn(r'wasm_bindgen\("([^"]+_bg\.wasm)"\)',
                  r'wasm_bindgen({ module_or_path: "\1" })', text)
assert n == 1, text
loader.write_text(text)
PY
# LC-12, LC-13: the Chinese, Japanese and Arabic interface fonts, which the
# web app fetches when one of those languages is chosen. The names carry a
# hash of the content (the same 64-bit FNV-1a as build.rs), so they are
# cached for a year like the other hashed files (W-9).
python3 - "$out/app/fonts" <<'PY'
import pathlib, shutil, sys
dest = pathlib.Path(sys.argv[1])
dest.mkdir(parents=True)
for f in sorted(pathlib.Path("assets/fonts").glob("noto-*")):
    h = 0xcbf29ce484222325
    for b in f.read_bytes():
        h = ((h ^ b) * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    shutil.copy(f, dest / f"{f.stem}-{h:016x}{f.suffix}")
PY
# W-34: the landing page in every language, and the page for a missing address.
python3 scripts/landing_page.py
# D-7: the download page, from deploy/downloads.json (when there are
# installers).
python3 scripts/download_page.py
# W-32: pages for what people search for.
python3 scripts/topic_pages.py
# ML-3: the licenses and credits page (models, NOTICE, texts).
python3 scripts/licenses_page.py
# W-40: llms.txt, the site in plain text for language models.
python3 scripts/llms_txt.py
# W-30: the sitemap, from the pages just built.
python3 scripts/sitemap.py
echo "built $out"
