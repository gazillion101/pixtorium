#!/usr/bin/env python3
"""One HTML file that runs the web editor from disk, with no server.

Input: the site build (scripts/build-site.sh) under build/site/app. Output:
build/pixtorium-single.html, which holds the page, its scripts and the
WebAssembly module (gzip-compressed, then base64). Browsers block a page
opened from file:// from fetching a .wasm file, so nothing is fetched here:
the module is decoded in the page. Needs a browser with DecompressionStream
(Chrome 80+, Edge 80+, Firefox 113+, Safari 16.4+).
"""
import base64, gzip, pathlib, re, sys

# W-25: what a browser too old for the editor sees, in words (it lacked
# DecompressionStream and said "DecompressionStream is not defined").
TOO_OLD = ("This browser is too old for Pixtorium. Use a current Chrome, Edge, "
           "Firefox or Safari (Chrome or Edge 80 or later, Firefox 113 or "
           "later, Safari 16.4 or later).")


def start_script(b64):
    """The page's start: unpack the module and run the editor; a browser
    without what that needs is told so before anything is tried."""
    return f"""const status = document.getElementById('loading');
const fail = (e) => {{
  if (status) status.textContent = 'Pixtorium could not start: ' + ((e && e.message) || e);
}};
(async () => {{
  if (typeof DecompressionStream === 'undefined' || typeof WebAssembly === 'undefined') {{
    if (status) status.textContent = {TOO_OLD!r};
    return;
  }}
  try {{
    const packed = Uint8Array.from(atob("{b64}"), (c) => c.charCodeAt(0));
    const stream = new Blob([packed]).stream().pipeThrough(new DecompressionStream('gzip'));
    const bytes = await new Response(stream).arrayBuffer();
    const wasm = await window.__pixGlue.default({{ module_or_path: bytes }});
    window.wasmBindings = window.__pixGlue;
    dispatchEvent(new CustomEvent('TrunkApplicationStarted', {{ detail: {{ wasm }} }}));
  }} catch (e) {{
    fail(e);
  }}
}})();
"""


root = pathlib.Path(__file__).resolve().parent.parent
app = root / "build" / "site" / "app"
out = root / "build" / "pixtorium-single.html"

def main():
    # The editor's files, not the Web Worker's (a single file has no worker;
    # the editor then runs operations on the page, W-24).
    glue_path = next(p for p in app.glob("pixtorium-*.js") if "worker" not in p.name)
    wasm_path = next(p for p in app.glob("pixtorium-*_bg.wasm") if "worker" not in p.name)
    glue = glue_path.read_text()
    wasm = wasm_path.read_bytes()

    # The glue ends with one export line; keep its functions in a global object.
    tail = re.search(r"^export \{ initSync, __wbg_init as default \};\s*$", glue, re.M)
    if not tail:
        sys.exit("glue export line not found: the wasm-bindgen output changed")
    glue = glue[: tail.start()] + "window.__pixGlue = { initSync, default: __wbg_init };\n"
    # The default URL for the .wasm file is never used: the bytes are passed in.
    glue, n = re.subn(r"new URL\('[^']*', import\.meta\.url\)", "null", glue)
    assert n == 1, f"expected one import.meta URL, found {n}"
    assert "import.meta" not in glue and "export " not in glue

    def read(name):
        return (app / name).read_text()

    page = read("index.html")
    css = re.search(r"<style>(.*?)</style>", page, re.S).group(1)
    recover = read("recover.js")
    fit = read("fit.js")
    b64 = base64.b64encode(gzip.compress(wasm, 9)).decode()

    html = f"""<!DOCTYPE html>
    <html lang="en">
    <head>
      <meta charset="utf-8">
      <meta name="viewport" content="width=device-width, initial-scale=1">
      <title>Pixtorium</title>
      <style>{css}</style>
    </head>
    <body>
      <canvas id="pixtorium-canvas"></canvas>
      <div id="loading">Loading Pixtorium…</div>
      <script>{recover}</script>
      <script>{fit}</script>
      <script type="module">
    {glue}
      </script>
      <script type="module">
    {start_script(b64)}  </script>
    </body>
    </html>
    """
    out.write_text(html)
    print(f"wrote {out} ({out.stat().st_size / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
