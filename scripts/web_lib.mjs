// Shared by the browser checks (web_smoke.mjs, pixel_check.mjs): finding
// and starting Chrome, serving the site, driving one page over DevTools,
// and reading and writing PNG files.

import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

export const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
// The settings of someone past the welcome.
export const ONBOARDED = `[ONBOARDING]\\nDONE=1\\n`;
export const VIEW = { width: 832, height: 545 };

export function findChrome() {
  const fromEnv = process.env.CHROME;
  if (fromEnv) return fromEnv;
  const home = os.homedir();
  const playwright = path.join(home, ".cache/ms-playwright");
  const found = fs.existsSync(playwright)
    ? fs
        .readdirSync(playwright)
        .filter((d) => d.startsWith("chromium-"))
        .map((d) => path.join(playwright, d, "chrome-linux64/chrome"))
        .filter((p) => fs.existsSync(p))
    : [];
  for (const c of [
    ...found,
    "/usr/bin/google-chrome",
    "/usr/bin/chromium-browser",
    "/usr/bin/chromium",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  ]) {
    if (fs.existsSync(c)) return c;
  }
  return null;
}

export const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".css": "text/css", ".png": "image/png" };
export function serve(dir) {
  const server = http.createServer((req, res) => {
    let p = decodeURIComponent(new URL(req.url, "http://x").pathname);
    if (p.endsWith("/")) p += "index.html";
    const file = path.join(dir, p);
    if (!file.startsWith(dir) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
      res.writeHead(404).end("not found");
      return;
    }
    res.writeHead(200, {
      "Content-Type": types[path.extname(file)] || "application/octet-stream",
      "Content-Length": fs.statSync(file).size,
    });
    fs.createReadStream(file).pipe(res);
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

export // A PNG (8-bit RGB or RGBA, not interlaced) to {w, h, px: RGBA bytes}.
function decodePng(buf) {
  let at = 8, w = 0, h = 0, depth = 0, type = 0;
  const data = [];
  while (at < buf.length) {
    const len = buf.readUInt32BE(at);
    const kind = buf.toString("latin1", at + 4, at + 8);
    const body = buf.subarray(at + 8, at + 8 + len);
    if (kind === "IHDR") { w = body.readUInt32BE(0); h = body.readUInt32BE(4); depth = body[8]; type = body[9]; }
    if (kind === "IDAT") data.push(body);
    at += 12 + len;
  }
  if (depth !== 8 || (type !== 2 && type !== 6)) throw new Error(`unsupported PNG ${depth}/${type}`);
  const bpp = type === 6 ? 4 : 3;
  const raw = zlib.inflateSync(Buffer.concat(data));
  const stride = w * bpp;
  const out = Buffer.alloc(h * stride);
  for (let y = 0; y < h; y++) {
    const f = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x++) {
      const v = raw[y * (stride + 1) + 1 + x];
      const a = x >= bpp ? out[y * stride + x - bpp] : 0;
      const b = y > 0 ? out[(y - 1) * stride + x] : 0;
      const c = x >= bpp && y > 0 ? out[(y - 1) * stride + x - bpp] : 0;
      let p = 0;
      if (f === 1) p = a; else if (f === 2) p = b; else if (f === 3) p = (a + b) >> 1;
      else if (f === 4) { const q = a + b - c, pa = Math.abs(q - a), pb = Math.abs(q - b), pc = Math.abs(q - c); p = pa <= pb && pa <= pc ? a : pb <= pc ? b : c; }
      out[y * stride + x] = (v + p) & 255;
    }
  }
  return { w, h, bpp, px: out };
}

// RGBA bytes {w, h, px} (or RGB with bpp 3) as a PNG file's bytes.
export function encodePng({ w, h, px, bpp = 4 }) {
  const stride = w * bpp;
  const raw = Buffer.alloc(h * (stride + 1));
  for (let y = 0; y < h; y++) px.copy ? px.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride) : raw.set(px.subarray(y * stride, (y + 1) * stride), y * (stride + 1) + 1);
  const crc = (b) => { let c = ~0; for (const v of b) { c ^= v; for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1)); } return ~c >>> 0; };
  const chunk = (type, data) => { const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const td = Buffer.concat([Buffer.from(type), data]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([len, td, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = bpp === 4 ? 6 : 2;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", zlib.deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// The page's start, for every page: count draw calls (W-19), and skip the
// welcome (onboarding done).
export const PAGE_SETUP = `window.__frames = 0;
  // A drawn frame is a draw call to the canvas; asking for animation
  // frames is not drawing (the browser's loop runs even when idle).
  for (const C of [window.WebGL2RenderingContext, window.WebGLRenderingContext]) {
    if (!C) continue;
    for (const name of ["drawElements", "drawArrays", "drawElementsInstanced", "drawArraysInstanced", "drawRangeElements"]) {
      const real = C.prototype[name];
      C.prototype[name] = function (...a) { window.__frames++; return real.apply(this, a); };
    }
  }
  // With WebGPU a frame is a submit to the queue.
  if (window.GPUQueue) {
    const submit = GPUQueue.prototype.submit;
    GPUQueue.prototype.submit = function (...a) { window.__frames++; return submit.apply(this, a); };
  }
  try { localStorage.setItem('pixtorium:settings', '${ONBOARDED}'); } catch (e) {}`;

// A DevTools connection to one page: send(method, params), evaluate(js)
// (awaiting a promise; {value} or {error}), and the errors it logged.
export async function connect(wsUrl) {
  const ws = new WebSocket(wsUrl);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
  let id = 0;
  const waiting = new Map();
  const errors = [];
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && waiting.has(msg.id)) { waiting.get(msg.id)(msg); waiting.delete(msg.id); }
    if (msg.method === "Runtime.exceptionThrown") errors.push(msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text);
    if (msg.method === "Runtime.consoleAPICalled" && msg.params.type === "error") errors.push(msg.params.args.map((a) => a.value ?? a.description).join(" "));
  };
  const send = (method, params = {}) => new Promise((ok) => { const n = ++id; waiting.set(n, ok); ws.send(JSON.stringify({ id: n, method, params })); });
  const evaluate = async (expression) => (await send("Runtime.evaluate", { expression, returnByValue: true })).result?.result?.value;
  const run = async (expression) => {
    const r = (await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result;
    if (r?.exceptionDetails) return { error: r.exceptionDetails.exception?.description ?? r.exceptionDetails.text };
    return { value: r?.result?.value };
  };
  return { ws, send, evaluate, run, errors };
}

// A new page with storage of its own (no session left by an earlier case
// to restore), set up and navigated to `url`.
export async function openPage(port, url, scripts, view = VIEW) {
  const version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
  const browser = await connect(version.webSocketDebuggerUrl);
  const { browserContextId } = (await browser.send("Target.createBrowserContext")).result;
  const { targetId } = (await browser.send("Target.createTarget", { url: "about:blank", browserContextId })).result;
  const page = await connect(`ws://127.0.0.1:${port}/devtools/page/${targetId}`);
  await page.send("Runtime.enable");
  await page.send("Page.enable");
  await page.send("Emulation.setDeviceMetricsOverride", { ...view, deviceScaleFactor: 1, mobile: false });
  for (const source of scripts) await page.send("Page.addScriptToEvaluateOnNewDocument", { source });
  await page.send("Page.navigate", { url });
  page.close = async () => {
    page.ws.close();
    await browser.send("Target.disposeBrowserContext", { browserContextId });
    browser.ws.close();
  };
  return page;
}

// Waits until the editor started (its loading note is gone) and drew;
// the note's last text when it did not.
export async function started(page, seconds = 60) {
  for (let i = 0; i < seconds * 5; i++) {
    const s = await page.evaluate("[!!document.querySelector('canvas') && !document.getElementById('loading') && window.__frames > 0, (document.getElementById('loading') || {}).textContent || '']");
    if (s?.[0]) return { ok: true };
    if (/could not start/i.test(s?.[1] ?? "")) return { ok: false, note: s[1] };
    await sleep(200);
  }
  const note = await page.evaluate("(document.getElementById('loading') || {}).textContent || '(no loading note)'");
  return { ok: false, note };
}

// Starts headless Chrome (software GL, a profile of its own) at `view`'s
// size, with `extra` flags; its DevTools port, and a cleanup that stops it.
export async function launchChrome(chrome, view = VIEW, extra = []) {
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "pixtorium-chrome-"));
  const proc = spawn(chrome, [
    "--headless=new", "--no-sandbox", "--disable-gpu-sandbox", `--user-data-dir=${profile}`,
    "--remote-debugging-port=0", "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
    "--ignore-gpu-blocklist", "--enable-webgl", "--no-first-run", "--disable-extensions",
    `--window-size=${view.width},${view.height}`, ...extra, "about:blank",
  ], { stdio: "ignore" });
  const cleanup = async () => {
    const exited = new Promise((ok) => proc.once("exit", ok));
    try { proc.kill(); } catch {}
    await Promise.race([exited, sleep(3000)]);
    try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch {}
  };
  let port = 0;
  for (let i = 0; i < 100 && !port; i++) {
    await sleep(100);
    try { port = Number(fs.readFileSync(path.join(profile, "DevToolsActivePort"), "utf8").split("\n")[0]); } catch {}
  }
  if (!port) { await cleanup(); throw new Error("Chrome did not start"); }
  return { port, cleanup };
}
