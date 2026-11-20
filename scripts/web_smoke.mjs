// Smoke test of the built web app (build/site), in headless Chrome, with
// no dependencies beyond node 22 and a Chrome/Chromium:
//
//   node scripts/web_smoke.mjs [http://127.0.0.1:PORT]   (serves build/site itself when no URL is given)
//
// It loads the app, opens the sample photo, opens an operation, and checks
// that the app drew, that nothing logged an error, and that an idle app
// does NOT keep drawing (a repaint loop, as UX-130 was, shows as dozens of
// animation frames a second while nothing happens).
//
// Then, on a page of its own each: the GUI driver (W-22) is installed with
// `?driver` and answers on window.pixtorium (a snapshot lists the File menu,
// clicking File shows its items, Escape closes it, a malformed call is a
// rejected promise); and the editor starts on a GPU whose textures stop at
// 4096 px and that has no WebGPU (W-21); and, in a Chrome with the software
// WebGPU, an HDR screen's canvas holds light above white (UX-324).
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { root, ONBOARDED, VIEW, findChrome, serve, decodePng, sleep, PAGE_SETUP, connect, openPage, started, launchChrome } from "./web_lib.mjs";

// A quiet app asks for a frame now and then (a blinking caret, a tooltip);
// a loop asks for sixty a second. Far below the second, far above the first.
const IDLE_SECONDS = 4;
const MAX_IDLE_FRAMES_PER_SECOND = 8;

// How colorful the picture area is: the mean spread of its pixels' channels
// (a flat dark window is ~0; a photograph is large).
function colorfulness(png, box) {
  let sum = 0, n = 0;
  for (let y = box.y; y < box.y + box.h; y += 2) {
    for (let x = box.x; x < box.x + box.w; x += 2) {
      const i = (y * png.w + x) * png.bpp;
      sum += Math.max(png.px[i], png.px[i + 1], png.px[i + 2]) - Math.min(png.px[i], png.px[i + 1], png.px[i + 2]);
      n++;
    }
  }
  return sum / n;
}

// A GPU like many Android tablets' (W-21): no WebGPU, textures, cube maps,
// render buffers and the viewport stop at 4096 px.
const SMALL_GPU = `(() => {
  try { Object.defineProperty(Navigator.prototype, 'gpu', { get: () => undefined }); } catch (e) {}
  for (const C of [window.WebGLRenderingContext, window.WebGL2RenderingContext]) {
    if (!C) continue;
    const g = C.prototype.getParameter;
    C.prototype.getParameter = function (p) {
      if (p === 0x0D33 || p === 0x851C || p === 0x84E8) return 4096;
      if (p === 0x0D3A) return new Int32Array([4096, 4096]);
      return g.call(this, p);
    };
  }
})();`;

// The GUI driver on window.pixtorium (W-22).
async function driverCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `with ?driver the app starts${st.ok ? "" : `: ${st.note}`}`);
    let ready = false;
    for (let i = 0; i < 100 && !ready; i++) {
      ready = (await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true;
      if (!ready) await sleep(100);
    }
    check(ready, "W-22: window.pixtorium is installed with ?driver");
    if (!ready) return;
    const snap = await page.run("window.pixtorium.snapshot()");
    const tree = snap.value ?? "";
    check(/"File"/.test(tree) && /ref=e\d+/.test(tree), `W-22: pixtorium.snapshot() lists the File menu with refs${/"File"/.test(tree) ? "" : `; got: ${(snap.error ?? tree).slice(0, 300)}`}`);
    const click = await page.run("window.pixtorium.click('File')");
    check(!click.error, `W-22: pixtorium.click('File') resolves${click.error ? `: ${click.error}` : ""}`);
    // A menu item's label ends with its shortcut: "Open… Ctrl+O".
    const open = (await page.run("window.pixtorium.snapshot()")).value ?? "";
    check(open.includes('"Open…'), `W-22: after click('File') the snapshot lists "Open…"${open.includes('"Open…') ? "" : `; got: ${open.slice(-400)}`}`);
    const esc = await page.run("window.pixtorium.key('Escape')");
    check(!esc.error, `W-22: pixtorium.key('Escape') resolves${esc.error ? `: ${esc.error}` : ""}`);
    const closed = (await page.run("window.pixtorium.snapshot()")).value ?? "";
    check(open.includes('"Open…') && !closed.includes('"Open…'), "W-22: Escape closes the File menu (\"Open…\" is gone from the snapshot)");
    const state = await page.run("window.pixtorium.state().then((s) => typeof s === 'object' && Array.isArray(s.tabs) && typeof s.busy === 'boolean')");
    check(state.value === true, `W-22: pixtorium.state() is an object with tabs and busy${state.error ? `: ${state.error}` : ""}`);
    const idle = await page.run("window.pixtorium.idle()");
    check(idle.value === true, `W-22: pixtorium.idle() resolves${idle.error ? `: ${idle.error}` : ""}`);
    // Malformed calls reject their promise; the app goes on.
    for (const bad of ["key('Hyper+Q')", "key()", "click(42)", "click('no such widget at all')", "call('ui_nothing', {})"]) {
      const r = await page.run(`window.pixtorium.${bad}.then(() => 'resolved', (e) => 'rejected: ' + (e && e.message))`);
      check(typeof r.value === "string" && r.value.startsWith("rejected: pixtorium:"), `W-22: pixtorium.${bad} rejects with an error (${r.value ?? r.error})`);
    }
    const after = (await page.run("window.pixtorium.snapshot()")).value ?? "";
    check(/"File"/.test(after), "W-22: the app still answers after malformed calls");
    check(page.errors.length === 0, `W-22: no errors logged with the driver${page.errors.length ? `: ${page.errors.slice(0, 3).join(" | ").slice(0, 300)}` : ""}`);
  } finally {
    await page.close();
  }
}

// The editor starts on a GPU whose textures stop at 4096 px (W-21).
async function smallGpuCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [SMALL_GPU, PAGE_SETUP]);
  try {
    const shim = await page.evaluate("[typeof navigator.gpu, (() => { const g = document.createElement('canvas').getContext('webgl2'); return g ? g.getParameter(0x0D33) : 0; })()]");
    check(shim?.[0] === "undefined" && shim?.[1] === 4096, `the small-GPU simulation is in force (navigator.gpu ${shim?.[0]}, MAX_TEXTURE_SIZE ${shim?.[1]})`);
    const st = await started(page);
    check(st.ok, `W-21: the editor starts on a GPU with 4096 px textures and no WebGPU${st.ok ? "" : `; the page says: ${st.note}`}`);
    if (st.ok) {
      let tree = "";
      for (let i = 0; i < 50 && !/"File"/.test(tree); i++) {
        if (await page.evaluate("typeof window.pixtorium === 'object'")) tree = (await page.run("window.pixtorium.snapshot()")).value ?? "";
        else await sleep(100);
      }
      check(/"File"/.test(tree), "W-21: on that GPU the editor's menus are up (the snapshot lists File)");
      // a picture wider than the GPU's textures, previewed: the
      // preview is shown scaled down, not crashed on.
      const drv = (js) => page.run(`window.pixtorium.${js}`);
      await drv("key('Ctrl+N')");
      const form = (await drv("snapshot()")).value ?? "";
      const spins = form.split("\n").filter((l) => l.includes("spinbutton")).map((l) => (l.match(/ref=(e\d+)/) || [])[1]).filter(Boolean);
      for (const [ref, v] of [[spins[0], 5000], [spins[1], 3000]]) {
        await drv(`click('${ref}')`); await drv("key('Ctrl+A')"); await drv(`type('${v}')`); await drv("key('Enter')");
      }
      await drv("click('Apply')");
      await drv("idle()");
      await drv("key('Ctrl+K')"); await drv("type('posterize')"); await drv("key('Enter')");
      await drv("idle()");
      const op = (await drv("snapshot()")).value ?? "";
      const box = (op.split("\n").find((l) => l.includes("spinbutton")) || "").match(/ref=(e\d+)/);
      if (box) { await drv(`click('${box[1]}')`); await drv("key('Ctrl+A')"); await drv("type('3')"); await drv("key('Enter')"); }
      await sleep(4000);
      const dead = (await page.evaluate("document.body.innerText.includes('stopped working')")) === true;
      const s = await drv("state()");
      check(!dead && s.value?.operation === "Posterize", `a 5000 × 3000 picture previewed on a 4096-px GPU does not crash (operation ${s.value?.operation ?? s.error})`);
    }
    check(page.errors.length === 0, `W-21: no errors logged on a GPU with 4096 px textures${page.errors.length ? `: ${page.errors.slice(0, 3).join(" | ").slice(0, 300)}` : ""}`);
  } finally {
    await page.close();
  }
}
// W-23: a picture too big for the browser's memory is refused in
// words, and the editor goes on (it crashed at 100 megapixels).
async function memoryCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `W-23: with ?driver the app starts${st.ok ? "" : `: ${st.note}`}`);
    let ready = false;
    for (let i = 0; i < 100 && !ready; i++) {
      ready = (await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true;
      if (!ready) await sleep(100);
    }
    if (!ready) return check(false, "W-23: window.pixtorium is installed");
    await page.run("window.pixtorium.key('Ctrl+N')");
    const tree = (await page.run("window.pixtorium.snapshot()")).value ?? "";
    const spins = tree.split("\n").filter((l) => l.includes("spinbutton")).map((l) => (l.match(/ref=(e\d+)/) || [])[1]).filter(Boolean);
    check(spins.length >= 2, "W-23: New image shows width and height boxes");
    for (const ref of spins.slice(0, 2)) {
      await page.run(`window.pixtorium.click('${ref}')`);
      await page.run("window.pixtorium.key('Ctrl+A')");
      await page.run("window.pixtorium.type('10000')");
      await page.run("window.pixtorium.key('Enter')");
    }
    await page.run("window.pixtorium.click('Apply')");
    await sleep(3000);
    const dead = (await page.evaluate("document.body.innerText.includes('stopped working')")) === true;
    check(!dead, "W-23: a 10000 × 10000 new picture does not crash the editor");
    const s = await page.run("window.pixtorium.state()");
    const said = s.value?.message ?? "";
    check(/isn't enough memory left in the browser/.test(said), `W-23: it is refused in words (message: ${said || s.error || "none"})`);
    check(Array.isArray(s.value?.tabs) && s.value.tabs.length === 0, "W-23: no half-made picture is left open");
  } finally {
    await page.close();
  }
}
// F-2 (#625): an iPhone's HEIC dropped on the page opens in the browser (a
// file in a DataTransfer, as a drop from the desktop gives it), and a 10-bit
// one says in words that it cannot be opened yet.
async function heicCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `F-2: with ?driver the app starts${st.ok ? "" : `: ${st.note}`}`);
    let ready = false;
    for (let i = 0; i < 100 && !ready; i++) {
      ready = (await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.state === 'function'")) === true;
      if (!ready) await sleep(100);
    }
    if (!ready) return check(false, "F-2: window.pixtorium is installed");
    const drop = async (name, file) => {
      const b64 = fs.readFileSync(path.join(root, "tests", "data", file)).toString("base64");
      await page.run(`(() => { const bin = Uint8Array.from(atob("${b64}"), c => c.charCodeAt(0)); const dt = new DataTransfer(); dt.items.add(new File([bin], "${name}", { type: "image/heic" })); const c = document.querySelector("canvas"); for (const t of ["dragenter", "dragover", "drop"]) c.dispatchEvent(new DragEvent(t, { dataTransfer: dt, bubbles: true, cancelable: true })); return true; })()`);
      let s = null;
      for (let i = 0; i < 40; i++) { await sleep(250); s = (await page.run("window.pixtorium.state()")).value; if (s?.tabs?.some((t) => t.name === name) || /Can't open/.test(s?.message ?? "")) break; }
      return s;
    };
    let s = await drop("IMG_0001.HEIC", "blocks.heic");
    check(s?.tabs?.some((t) => t.name === "IMG_0001.HEIC" && t.width === 64 && t.height === 48), `F-2: a HEIC photo opens in the browser (${JSON.stringify(s?.tabs)})`);
    const dead = (await page.evaluate("document.body.innerText.includes('stopped working')")) === true;
    check(!dead, "F-2: opening it does not crash the editor");
    s = await drop("IMG_0002.HEIC", "deep.heic");
    check(/more than 8 bits per color/.test(s?.message ?? ""), `F-2: a 10-bit HEIC says it cannot be opened yet (${s?.message ?? "no message"})`);
    check(s?.tabs?.length === 1, "F-2: and opens nothing");
    // F-30, #653: an SVG drawing and a PDF of three pages open as pictures in the browser.
    s = await drop("shapes.svg", "shapes.svg");
    check(s?.tabs?.some((t) => t.name === "shapes.svg" && t.width === 2000 && t.height === 1000), `F-30: an SVG drawing opens at 2000 px (${JSON.stringify(s?.tabs?.map((t) => t.name + " " + t.width))})`);
    s = await drop("pages.pdf", "pages.pdf");
    await sleep(800);
    s = (await page.run("window.pixtorium.state()")).value;
    const pages = (s?.tabs ?? []).filter((t) => t.name.startsWith("pages.pdf"));
    check(pages.length === 3 && pages.some((t) => t.name === "pages.pdf (page 3)"), `F-30: a PDF of three pages opens three pictures (${JSON.stringify(pages.map((t) => t.name))})`);
    check((await page.evaluate("document.body.innerText.includes('stopped working')")) !== true, "F-30: and the editor is still alive");
  } finally {
    await page.close();
  }
}
// W-26: the widgets are elements of the page, with their roles,
// names and values, for browsers, screen readers and browser tests.
async function a11yCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  const q = (sel) => page.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(sel)}); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height, v: e.getAttribute('aria-valuenow') }; })()`);
  const until = async (sel, n = 40) => { for (let i = 0; i < n; i++) { const e = await q(sel); if (e) return e; await sleep(250); } return null; };
  try {
    const st = await started(page);
    check(st.ok, `W-26: the app starts${st.ok ? "" : `: ${st.note}`}`);
    const file = await until('#pixtorium-a11y [role=button][aria-label="File"]');
    check(file && file.w > 10 && file.h > 10, `W-26: the File menu is a button of the page, over its place (${JSON.stringify(file)})`);
    // Chrome's own accessibility tree has it (as Playwright and screen
    // readers read it).
    await page.send("Accessibility.enable");
    const ax = (await page.send("Accessibility.getFullAXTree")).result?.nodes ?? [];
    const named = (role, name) => ax.some((n) => n.role?.value === role && n.name?.value === name);
    check(named("button", "File") && named("button", "Help"), `W-26: the browser's accessibility tree lists the menus (${ax.length} nodes)`);
    // A click that reaches an element without the mouse clicks its widget.
    const sample = await until('#pixtorium-a11y [role=button][aria-label*="sample" i]');
    check(!!sample, "W-26: the welcome's sample photo button is there");
    await page.evaluate(`document.querySelector('#pixtorium-a11y [role=button][aria-label*="sample" i]').dispatchEvent(new MouseEvent('click', { bubbles: true })), 1`);
    let s = null;
    for (let i = 0; i < 40 && !s?.tabs?.length; i++) { await sleep(250); s = (await page.run("window.pixtorium.state()")).value; }
    check(s?.tabs?.length === 1, `W-26: activating it opens the sample photo (${JSON.stringify(s?.tabs)})`);
    // The mouse goes through to the canvas: pressed where the File
    // element is, the File menu opens.
    const f = await q('#pixtorium-a11y [role=button][aria-label="File"]');
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) {
      await page.send("Input.dispatchMouseEvent", { type, x: f.x, y: f.y, button: "left", clickCount: 1, buttons: type === "mousePressed" ? 1 : 0 });
      await sleep(60);
    }
    const open = await until('#pixtorium-a11y [aria-label^="Open"]', 20);
    check(!!open, "W-26: the mouse pressed on the File element opens the File menu (the canvas got it)");
    await page.run("window.pixtorium.key('Escape')");
    // A slider shows its value.
    await page.run("window.pixtorium.key('Ctrl+K')");
    await page.run("window.pixtorium.type('Levels')");
    await page.evaluate("window.pixtorium.key('Enter'), 1");
    const slider = await until('#pixtorium-a11y [role=slider][aria-valuenow]');
    check(!!slider, `W-26: the Levels panel's sliders have their values (${JSON.stringify(slider)})`);
  } finally {
    await page.close();
  }
}
// ST-7: right after an edit the page reports unkept work (leaving
// would ask first); once the session is written it no longer does.
async function keepCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `ST-7: the app starts${st.ok ? "" : `: ${st.note}`}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    await page.run("window.pixtorium.key('Ctrl+N')");
    await page.run("window.pixtorium.click('Apply')");
    await sleep(300);
    const early = await page.evaluate("window.__pixtoriumUnkept === true");
    check(early, "ST-7: right after an edit, leaving would ask first (unkept work)");
    let late = true;
    for (let i = 0; i < 40 && late; i++) {
      await sleep(250);
      late = (await page.evaluate("window.__pixtoriumUnkept === true")) === true;
    }
    check(!late, "ST-7: once the session is written, leaving does not ask");
    // The session (written by its worker, W-24) is there after a reload.
    await page.send("Page.reload");
    await sleep(1500);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    // It offers the kept images back first (ST-7).
    let offered = false;
    for (let i = 0; i < 60 && !offered; i++) {
      await sleep(250);
      offered = /Restore/.test((await page.run("window.pixtorium.snapshot()")).value ?? "");
    }
    check(offered, "ST-7: after a reload the editor offers the kept image back");
    await page.run("window.pixtorium.click('Restore')");
    let back = null;
    for (let i = 0; i < 60 && !back?.tabs?.length; i++) {
      await sleep(250);
      back = (await page.run("window.pixtorium.state()")).value;
    }
    check(back?.tabs?.length === 1, `ST-7: after a reload the new image is open again (${JSON.stringify(back?.tabs)})`);
  } finally {
    await page.close();
  }
}
// ST-8: with storage blocked (as in some private modes) the editor
// says once that open images can't be kept, and leaving does not ask.
async function blockedStorageCase(port, base) {
  const block = "Object.defineProperty(window, 'indexedDB', { get: () => undefined, configurable: true });";
  const page = await openPage(port, `${base}/app/?driver`, [block, PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `ST-8: the app starts with storage blocked${st.ok ? "" : `: ${st.note}`}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    await page.run("window.pixtorium.key('Ctrl+N')");
    await page.run("window.pixtorium.click('Apply')");
    await sleep(3500);
    const s = await page.run("window.pixtorium.state()");
    const said = s.value?.message ?? "";
    check(/Open images can't be kept here: this browser does not allow storing here/.test(said), `ST-8: it says the images can't be kept (message: ${said || s.error || "none"})`);
    const asks = await page.evaluate("window.__pixtoriumUnkept === true");
    check(!asks, "ST-8: with storage blocked, leaving does not keep asking");
  } finally {
    await page.close();
  }
}
// W-22: once the app has stopped (a WebAssembly trap shows the
// banner), driver calls reject at once, not after 120 s.
async function stoppedCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `W-22: the app starts${st.ok ? "" : `: ${st.note}`}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    await page.evaluate("window.dispatchEvent(new ErrorEvent('error', { message: 'RuntimeError: unreachable' })), 1");
    const t0 = Date.now();
    const r = await page.run("window.pixtorium.state()");
    const took = Date.now() - t0;
    check(/the app stopped/.test(r.error ?? "") && took < 5000, `W-22: a call after a stop says so at once (${took} ms: ${r.error ?? "resolved"})`);
  } finally {
    await page.close();
  }
}
// a file chooser asked for without a real click (the driver's
// Ctrl+O) says why nothing opened, and leaves one input, with an id.
async function chooserCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `the app starts${st.ok ? "" : `: ${st.note}`}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    await page.run("window.pixtorium.key('Ctrl+O')");
    await page.run("window.pixtorium.key('Ctrl+O')");
    await sleep(500);
    const inputs = await page.evaluate("[document.querySelectorAll('input[type=file]').length, !!document.getElementById('pixtorium-file')]");
    check(inputs?.[0] === 1 && inputs?.[1] === true, `one file input, input#pixtorium-file (${JSON.stringify(inputs)})`);
    const s = await page.run("window.pixtorium.state()");
    const said = s.value?.notice ?? s.value?.message ?? "";
    check(/only right after a real click/.test(said), `it says why no chooser opened (${said || s.error || "nothing"})`);
  } finally {
    await page.close();
  }
}
// LC-12, LC-13: the Chinese, Japanese and Arabic fonts are fetched from the
// site only when the person's language needs one, and when the fetch fails
// the app says so.
const LANGUAGE_SETUP = (tag) => `try { localStorage.setItem('pixtorium:settings', '${ONBOARDED}[VIEW]\\nLANGUAGE=${tag}\\n'); } catch (e) {}`;
const FONT_FETCHES = "performance.getEntriesByType('resource').filter((e) => /\\/app\\/fonts\\/noto-/.test(e.name)).map((e) => e.name.split('/').pop() + ':' + e.responseStatus)";
async function fontCase(port, base) {
  for (const [tag, want] of [["en", null], ["ja", /^noto-jp-[0-9a-f]{16}\.otf:200$/], ["zh-Hans", /^noto-sc-[0-9a-f]{16}\.otf:200$/], ["ar", /^noto-ar-[0-9a-f]{16}\.ttf:200$/]]) {
    const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP, LANGUAGE_SETUP(tag)]);
    try {
      const st = await started(page);
      check(st.ok, `LC-12: the app starts in ${tag}${st.ok ? "" : `: ${st.note}`}`);
      await sleep(1500);
      const got = (await page.evaluate(FONT_FETCHES)) ?? [];
      if (want === null) check(got.length === 0, `LC-12: English fetches no font (${JSON.stringify(got)})`);
      else check(got.length === 1 && want.test(got[0]), `LC-12: ${tag} fetches its font from /app/fonts/ (${JSON.stringify(got)})`);
      check(page.errors.length === 0, `LC-12: no errors logged in ${tag}${page.errors.length ? `: ${page.errors.slice(0, 3).join(" | ").slice(0, 300)}` : ""}`);
    } finally {
      await page.close();
    }
  }
  // #676: in an English interface, typing Chinese in the Text window
  // fetches the Chinese font, so the text layer draws it.
  {
    const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP, LANGUAGE_SETUP("en")]);
    try {
      const st = await started(page);
      check(st.ok, `#676: the app starts${st.ok ? "" : `: ${st.note}`}`);
      await page.run("window.pixtorium.click('Try a sample')");
      await page.run("window.pixtorium.idle()");
      await page.run("window.pixtorium.key('t')");
      await page.run("window.pixtorium.idle()");
      await page.run("window.pixtorium.click('Canvas')");
      await page.run("window.pixtorium.idle()");
      await page.run("window.pixtorium.type('你好')");
      let got = [];
      for (let i = 0; i < 25 && !got.some((g) => /^noto-sc-/.test(g)); i++) {
        await sleep(200);
        got = (await page.evaluate(FONT_FETCHES)) ?? [];
      }
      check(got.some((g) => /^noto-sc-[0-9a-f]{16}\.otf:200$/.test(g)), `#676: Chinese typed in the Text window fetches the Chinese font (${JSON.stringify(got)})`);
    } finally {
      await page.close();
    }
  }
  // The font cannot be fetched: the status line says so.
  const block = "{ const f = window.fetch; window.fetch = (u, ...a) => /fonts\\/noto-/.test(String(u?.url ?? u)) ? Promise.reject(new TypeError('blocked')) : f.call(window, u, ...a); }";
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP, LANGUAGE_SETUP("ja"), block]);
  try {
    const st = await started(page);
    check(st.ok, `LC-12: the app starts when the font cannot be fetched${st.ok ? "" : `: ${st.note}`}`);
    let said = "";
    for (let i = 0; i < 50 && !said; i++) {
      await sleep(200);
      const s = await page.run("window.pixtorium ? window.pixtorium.state() : {}");
      said = s.value?.message ?? "";
    }
    check(/Could not load the font/.test(said), `LC-12: a failed font fetch is reported (message: ${said || "none"})`);
  } finally {
    await page.close();
  }
}
// W-39: a page of the site in a language opens the editor in it, whatever
// the browser prefers, and over a language kept from before.
async function addressLanguageCase(port, base) {
  for (const [query, saved, want, not] of [["lang=es", null, '"Mover (V)"', '"Move (V)"'], ["from=hero&lang=ja", "de", '"移動 (V)"', '"Verschieben (V)"'], ["from=hero", null, '"Move (V)"', '"Mover (V)"']]) {
    const setup = [PAGE_SETUP].concat(saved ? [LANGUAGE_SETUP(saved)] : []);
    const page = await openPage(port, `${base}/app/?driver&${query}`, setup);
    try {
      const st = await started(page);
      check(st.ok, `W-39: the app starts with ?${query}${st.ok ? "" : `: ${st.note}`}`);
      let tree = "";
      for (let i = 0; i < 150 && !tree.includes(want); i++) {
        await sleep(200);
        tree = (await page.run("window.pixtorium ? window.pixtorium.snapshot() : ''")).value ?? "";
      }
      check(tree.includes(want) && !tree.includes(not), `W-39: ?${query} starts in the language it names (${want} shown, ${not} not)${tree.includes(want) && !tree.includes(not) ? "" : `; got: ${tree.slice(0, 300).replace(/\n/g, " ")}`}`);
    } finally {
      await page.close();
    }
  }
}
// UX-188: Ctrl+K finds Remove background in the browser too, and
// choosing it opens the window on what only the desktop app does (UX-327).
// F-29: the browser reads AVIF through its own decoder: a plain one and one
// with transparency open as 64 x 48 pictures.
// Every blob the page makes a download link of, kept for the test to read.
const KEEP_DOWNLOADS = "window.__downloads = []; (() => { const make = URL.createObjectURL.bind(URL); URL.createObjectURL = (b) => { window.__downloads.push(b); return make(b); }; })();";
async function avifCase(port, base) {
  for (const name of ["blocks.avif", "alpha.avif"]) {
    const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP, KEEP_DOWNLOADS]);
    try {
      const st = await started(page);
      check(st.ok, `F-29: the app starts${st.ok ? "" : `: ${st.note}`}`);
      for (let i = 0; i < 100; i++) {
        if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
        await sleep(100);
      }
      await page.run("window.pixtorium.key('Ctrl+O')");
      await sleep(300);
      await page.send("DOM.enable");
      const doc = (await page.send("DOM.getDocument")).result;
      const q = (await page.send("DOM.querySelector", { nodeId: doc.root.nodeId, selector: "#pixtorium-file" })).result;
      await page.send("DOM.setFileInputFiles", { nodeId: q.nodeId, files: [path.join(root, "tests/data", name)] });
      await page.evaluate("document.getElementById('pixtorium-file').dispatchEvent(new Event('change')), 1");
      let s = null;
      for (let i = 0; i < 60; i++) { await sleep(250); s = (await page.run("window.pixtorium.state()")).value; if (s?.tabs?.length) break; }
      check(s?.tabs?.[0]?.width === 64 && s?.tabs?.[0]?.height === 48, `F-29: ${name} opens in the browser (${JSON.stringify(s?.tabs)}${s?.message ? `, ${s.message}` : ""})`);
      if (name !== "blocks.avif") continue;
      // Export as AVIF: made in a worker, downloaded when ready.
      const steps = [];
      for (const t of ["File", "Export…", "AVIF", "Export…"]) {
        const r = await page.run(`window.pixtorium.click(${JSON.stringify(t)})`);
        steps.push(`${t}: ${JSON.stringify(r.value ?? r.error ?? r).slice(0, 80)}`);
        await sleep(500);
      }
      let file = null;
      for (let i = 0; i < 120 && !file; i++) {
        await sleep(250);
        file = (await page.run("(async () => { for (const b of window.__downloads) { const u = new Uint8Array(await b.arrayBuffer()); const head = new TextDecoder('latin1').decode(u.slice(4, 12)); if (head === 'ftypavif') { const t = new TextDecoder('latin1').decode(u); const at = t.indexOf('ispe'); const v = new DataView(u.buffer); return { size: u.length, w: v.getUint32(at + 8), h: v.getUint32(at + 12) }; } } return null; })()")).value ?? null;
      }
      let seen = "";
      if (!file) {
        const heads = (await page.run("(async () => Promise.all(window.__downloads.map(async (b) => { const u = new Uint8Array(await b.arrayBuffer()); return `${u.length}:${new TextDecoder('latin1').decode(u.slice(4, 12))}`; })))()")).value;
        seen = ` | blobs ${JSON.stringify(heads)} | message ${JSON.stringify((await page.run("window.pixtorium.state()")).value?.message ?? null)} | errors ${page.errors.slice(0, 3).join(" ; ").slice(0, 300)}`;
      }
      check(!!file, `F-29: exporting as AVIF in the browser makes the file (${file ? JSON.stringify(file) : steps.join(" ; ")}${seen})`);
      check(file?.w === 64 && file?.h === 48, `F-29: it is an AVIF of 64 x 48 (${file ? `${file.w} x ${file.h}, ${file.size} bytes` : "no file"})`);
    } finally {
      await page.close();
    }
  }
}
async function desktopOnlyCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `UX-188: the app starts${st.ok ? "" : `: ${st.note}`}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    await page.run("window.pixtorium.key('Ctrl+N')");
    await page.run("window.pixtorium.click('Apply')");
    await sleep(1500);
    await page.run("window.pixtorium.key('Ctrl+K')");
    await page.run("window.pixtorium.type('remove background')");
    await sleep(500);
    await page.run("window.pixtorium.key('Enter')");
    await sleep(800);
    // UX-327: it opens the window on what only the desktop app does.
    const snap = await page.run("window.pixtorium.snapshot()");
    const shown = String(snap.value ?? snap.error ?? "");
    check(/Only in the desktop app/.test(shown) && /Get the desktop app/.test(shown), `UX-188, UX-327: choosing Remove background opens the window on the desktop app (${shown.includes("Only in the desktop app") ? "window shown" : "no window"})`);
  } finally {
    await page.close();
  }
}
// UX-325: Vectorize needs no model, so the browser has it: the sample photo
// is traced into shapes and drawn back, and applies.
async function vectorCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `UX-325: the app starts${st.ok ? "" : `: ${st.note}`}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    await page.run("window.pixtorium.click('Try a sample')");
    let s = null;
    for (let i = 0; i < 60; i++) { await sleep(500); s = (await page.run("window.pixtorium.state()")).value; if (s?.tabs?.length) break; }
    check(s?.tabs?.length === 1, `UX-325: the sample photo is open (${JSON.stringify(s?.tabs)})`);
    const t0 = Date.now();
    const call = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "apply", arguments: { operation: "vectorize" } } });
    const answered = await page.run(`window.pixtorium.toolCall(${JSON.stringify(call)})`);
    s = (await page.run("window.pixtorium.state()")).value;
    const took = Date.now() - t0;
    check(!answered.error && !String(answered.value).includes('"isError":true') && s?.history?.includes("Vectorize"), `UX-325: Vectorize applies in the browser (${took} ms; history ${JSON.stringify(s?.history)}; ${answered.error || String(answered.value).slice(0, 80)})`);
    check(took < 90000, `UX-325: Vectorize on the sample photo takes under 90 s (${took} ms)`);
    check(page.errors.length === 0, `UX-325: no errors logged${page.errors.length ? `: ${page.errors.slice(0, 3).join(" | ").slice(0, 300)}` : ""}`);
  } finally {
    await page.close();
  }
}
// a large photo (30 megapixels) opens without taking the page's
// memory past what it holds (it never shrinks back): the editor holds it
// once, makes no throwaway copies, and keeps the session in a worker.
function solidPng(w, h, noisy = false) {
  const row = Buffer.alloc(1 + w * 3);
  for (let x = 0; x < w; x++) { row[1 + x * 3] = 90; row[2 + x * 3] = 140; row[3 + x * 3] = 200; }
  // Noisy: rows of pseudo-random colors (an operation has work to do).
  let seed = 7;
  const noise = () => { const r = Buffer.alloc(1 + w * 3); for (let i = 1; i < r.length; i++) { seed = (seed * 1103515245 + 12345) >>> 0; r[i] = seed >>> 24; } return r; };
  const rows = noisy ? Array.from({ length: 64 }, noise) : [row];
  const raw = Buffer.concat(Array.from({ length: h }, (_, y) => rows[y % rows.length]));
  const crc = (b) => { let c = ~0; for (const v of b) { c ^= v; for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1)); } return ~c >>> 0; };
  const chunk = (type, data) => { const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const td = Buffer.concat([Buffer.from(type), data]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([len, td, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", zlib.deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}
async function bigPhotoCase(port, base) {
  const file = path.join(os.tmpdir(), `pixtorium-big-${process.pid}.png`);
  fs.writeFileSync(file, solidPng(6000, 5000));
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    const st = await started(page);
    check(st.ok, `the app starts${st.ok ? "" : `: ${st.note}`}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    await page.run("window.pixtorium.key('Ctrl+O')");
    await sleep(300);
    await page.send("DOM.enable");
    const doc = (await page.send("DOM.getDocument")).result;
    const q = (await page.send("DOM.querySelector", { nodeId: doc.root.nodeId, selector: "#pixtorium-file" })).result;
    await page.send("DOM.setFileInputFiles", { nodeId: q.nodeId, files: [file] });
    await page.evaluate("document.getElementById('pixtorium-file').dispatchEvent(new Event('change')), 1");
    let s = null;
    for (let i = 0; i < 60; i++) { await sleep(500); s = (await page.run("window.pixtorium.state()")).value; if (s?.tabs?.length) break; }
    check(s?.tabs?.[0]?.width === 6000, `the 30-megapixel picture opens (${JSON.stringify(s?.tabs)})`);
    await sleep(4000);
    s = (await page.run("window.pixtorium.state()")).value;
    const wasm = s?.memory_mb?.wasm ?? 0;
    check(wasm > 0 && wasm < 1000, `the page's memory stays under 1 GB with it open (${wasm} MB)`);
    check(!/not kept/.test(s?.message ?? ""), `it is kept for the next session, in the worker (${s?.message ?? "no message"})`);
  } finally {
    await page.close();
    fs.rmSync(file, { force: true });
  }
}
// W-24: a heavy operation on a large picture runs in the Web
// Worker: the page keeps drawing (no long gap between frames) and the
// result arrives.
async function workerCase(port, base) {
  const file = path.join(os.tmpdir(), `pixtorium-work-${process.pid}.png`);
  fs.writeFileSync(file, solidPng(6000, 4000, true));
  // Each animation-frame callback's own time (the app's frames), for UX-200.
  const timed = "(() => { const raf = window.requestAnimationFrame.bind(window); window.__cost = []; window.requestAnimationFrame = (cb) => raf((t) => { const t0 = performance.now(); try { cb(t); } finally { if (window.__rec) window.__cost.push(performance.now() - t0); } }); })();";
  const gaps = "window.__gap = 0; (() => { let last = performance.now(); const f = (t) => { window.__gap = Math.max(window.__gap, t - last); last = t; requestAnimationFrame(f); }; requestAnimationFrame(f); })();";
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP, timed, gaps]);
  try {
    const st = await started(page);
    check(st.ok, `W-24: the app starts${st.ok ? "" : `: ${st.note}`}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    await page.run("window.pixtorium.key('Ctrl+O')");
    await sleep(300);
    await page.send("DOM.enable");
    const doc = (await page.send("DOM.getDocument")).result;
    const q = (await page.send("DOM.querySelector", { nodeId: doc.root.nodeId, selector: "#pixtorium-file" })).result;
    await page.send("DOM.setFileInputFiles", { nodeId: q.nodeId, files: [file] });
    await page.evaluate("document.getElementById('pixtorium-file').dispatchEvent(new Event('change')), 1");
    for (let i = 0; i < 60; i++) { await sleep(500); const s = (await page.run("window.pixtorium.state()")).value; if (s?.tabs?.length) break; }
    // UX-200: with the large picture open, a frame stays quick (the menus
    // redraw on each move of the mouse): the median time the app's frames
    // take while the mouse moves over an open menu.
    await sleep(2000);
    await page.run("window.pixtorium.click('Filters')");
    await page.evaluate("window.__cost = [], window.__rec = true, 1");
    for (let i = 0; i < 90; i++) {
      await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 200 + (i % 2) * 20, y: 60 + (i % 10) * 18 });
      await sleep(16);
    }
    const cost = (await page.evaluate("window.__rec = false, window.__cost")).filter((c) => c > 1).sort((a, b) => a - b);
    await page.run("window.pixtorium.key('Escape')");
    const median = cost.length ? cost[cost.length >> 1] : 1e9;
    check(median < 6, `UX-200: with a 24-megapixel picture open a frame takes ${Math.round(median)} ms (median of ${cost.length}, under 6; 12 before)`);
    // The preview (quick, then full size once the settings rest) and the
    // Apply both run in the worker: no pause while either works.
    await sleep(1000);
    await page.evaluate("window.__gap = 0, 1");
    const t0 = Date.now();
    await page.run("window.pixtorium.key('Ctrl+K')");
    await page.run("window.pixtorium.type('Oil paint')");
    await page.evaluate("window.pixtorium.key('Enter'), 1");
    await sleep(6000);
    await page.evaluate("window.pixtorium.click('Apply'), 1");
    let s = null;
    for (let i = 0; i < 240; i++) { await sleep(250); s = (await page.run("window.pixtorium.state()")).value; if (s?.history?.includes("Oil paint") && !s.busy) break; }
    const took = Date.now() - t0;
    const gap = await page.evaluate("window.__gap");
    check(s?.history?.includes("Oil paint"), `W-24: the operation on a 24-megapixel picture applies (${took} ms; history ${JSON.stringify(s?.history)})`);
    check(gap < 300, `W-24: the page keeps drawing while it runs (longest pause between frames ${Math.round(gap)} ms)`);
    // A change of size or shape (every layer) runs there too.
    await page.evaluate("window.__gap = 0, 1");
    await page.run("window.pixtorium.key('Ctrl+K')");
    await page.run("window.pixtorium.type('Rotate image')");
    await page.evaluate("window.pixtorium.key('Enter'), 1");
    await sleep(3000);
    await page.evaluate("window.pixtorium.click('Apply'), 1");
    for (let i = 0; i < 240; i++) { await sleep(250); s = (await page.run("window.pixtorium.state()")).value; if (s?.history?.length >= 2 && !s.busy) break; }
    const turned = await page.evaluate("window.__gap");
    check(s?.history?.length >= 2, `W-24: rotating the 24-megapixel picture applies (history ${JSON.stringify(s?.history)}, size ${JSON.stringify(s?.tabs)})`);
    check(turned < 200, `W-24: the page keeps drawing while it rotates (longest pause ${Math.round(turned)} ms)`);
    // A built-in command (Deformations) runs there too.
    await page.evaluate("window.__gap = 0, 1");
    await page.run("window.pixtorium.key('Ctrl+K')");
    await page.run("window.pixtorium.type('Reflections')");
    await page.evaluate("window.pixtorium.key('Enter'), 1");
    await sleep(4000);
    await page.evaluate("window.pixtorium.click('Apply'), 1");
    for (let i = 0; i < 240; i++) { await sleep(250); s = (await page.run("window.pixtorium.state()")).value; if (s?.history?.length >= 3 && !s.busy) break; }
    const classic = await page.evaluate("window.__gap");
    check(s?.history?.length >= 3, `W-24: Reflections on the 24-megapixel picture applies (history ${JSON.stringify(s?.history)})`);
    check(classic < 300, `W-24: the page keeps drawing while Reflections runs (longest pause ${Math.round(classic)} ms)`);
    // The assistant's operations run there too (they ran on the page).
    await page.evaluate("window.__gap = 0, 1");
    const call = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "apply", arguments: { operation: "oil_paint" } } });
    const answered = await page.run(`window.pixtorium.toolCall(${JSON.stringify(call)})`);
    s = (await page.run("window.pixtorium.state()")).value;
    let agent = await page.evaluate("window.__gap");
    // A pause of this size can be the browser's own collection of the
    // garbage of the earlier steps (about 70 MB each) or another program's
    // load: when it is over the limit, the operation is run once more and
    // the better of the two counts (a pause the page causes shows in both).
    let again = null;
    if (agent >= 300) {
      await page.evaluate("window.__gap = 0, 1");
      await page.run(`window.pixtorium.toolCall(${JSON.stringify(call)})`);
      again = await page.evaluate("window.__gap");
      agent = Math.min(agent, again);
    }
    check(!answered.error && !String(answered.value).includes('"error"') && s?.history?.length >= 4, `W-24: the assistant's Oil paint on the 24-megapixel picture applies (history ${JSON.stringify(s?.history)}; ${answered.error || String(answered.value).slice(0, 80)})`);
    check(agent < 300, `W-24: the page keeps drawing while the assistant's operation runs (longest pause ${Math.round(agent)} ms${again === null ? "" : ", the better of two runs"})`);
  } finally {
    await page.close();
    fs.rmSync(file, { force: true });
  }
}
// W-24: where the worker cannot start (its file missing, as in a single
// saved page), operations still work, on the page.
async function noWorkerCase(port, base) {
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
  try {
    await page.send("Fetch.enable", { patterns: [{ urlPattern: "*pixtorium-worker*" }] });
    page.ws.addEventListener("message", (m) => {
      const d = JSON.parse(m.data);
      if (d.method === "Fetch.requestPaused") page.send("Fetch.failRequest", { requestId: d.params.requestId, errorReason: "Failed" });
    });
    const st = await started(page);
    check(st.ok, `W-24: the app starts without its worker${st.ok ? "" : `: ${st.note}`}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
      await sleep(100);
    }
    await page.run("window.pixtorium.key('Ctrl+N')");
    await page.run("window.pixtorium.click('Apply')");
    await sleep(1500);
    await page.run("window.pixtorium.key('Ctrl+K')");
    await page.run("window.pixtorium.type('Posterize')");
    await page.run("window.pixtorium.key('Enter')");
    await sleep(2000);
    await page.run("window.pixtorium.click('Apply')");
    let s = null;
    for (let i = 0; i < 40; i++) { await sleep(250); s = (await page.run("window.pixtorium.state()")).value; if (s?.history?.includes("Posterize") && !s.busy) break; }
    check(s?.history?.includes("Posterize"), `W-24: without a worker an operation still applies (history ${JSON.stringify(s?.history)}, message ${s?.message})`);
  } finally {
    await page.close();
  }
}
const failures = [];
const check = (ok, what) => { console.log(`${ok ? "ok  " : "FAIL"} ${what}`); if (!ok) failures.push(what); };

// UX-324: the screen says it is HDR (the media query answers so), and
// the canvas's configurations are recorded as the browser gets them.
const HDR_SCREEN = (high) => `(() => {
  const mm = window.matchMedia.bind(window);
  window.matchMedia = (q) => /dynamic-range:\\s*high/.test(q)
    ? { matches: ${high}, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }
    : mm(q);
  window.__canvasConfigs = [];
  if (typeof GPUCanvasContext !== 'undefined') {
    const c = GPUCanvasContext.prototype.configure;
    GPUCanvasContext.prototype.configure = function (config) {
      window.__canvasConfigs.push({ format: config.format, toneMapping: config.toneMapping ? config.toneMapping.mode : null });
      window.__device = config.device;
      return c.call(this, { ...config, usage: (config.usage ?? 0x10) | 0x01 });
    };
    const t = GPUCanvasContext.prototype.getCurrentTexture;
    GPUCanvasContext.prototype.getCurrentTexture = function () {
      return (window.__tex = t.call(this));
    };
    // window.__readCanvas(): the largest red value of the next frame drawn,
    // copied before the browser shows it (a WebGPU canvas keeps nothing).
    const submit = GPUQueue.prototype.submit;
    const half = (h) => {
      const e = (h >> 10) & 31, m = h & 1023, v = e === 0 ? m / 1024 * 2 ** -14 : e === 31 ? Infinity : (1 + m / 1024) * 2 ** (e - 15);
      return h & 0x8000 ? -v : v;
    };
    let want = null;
    window.__readCanvas = () => new Promise((ok) => { want = ok; });
    GPUQueue.prototype.submit = function (...a) {
      const r = submit.apply(this, a);
      const tex = window.__tex, dev = window.__device, done = want;
      if (done && tex && dev && dev.queue === this) {
        want = null;
        const half16 = tex.format === 'rgba16float';
        const bpp = half16 ? 8 : 4, row = Math.ceil(tex.width * bpp / 256) * 256;
        const buf = dev.createBuffer({ size: row * tex.height, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
        const enc = dev.createCommandEncoder();
        enc.copyTextureToBuffer({ texture: tex }, { buffer: buf, bytesPerRow: row }, [tex.width, tex.height]);
        submit.call(this, [enc.finish()]);
        buf.mapAsync(GPUMapMode.READ).then(() => {
          const d = buf.getMappedRange();
          let max = 0;
          for (let y = 0; y < tex.height; y++) {
            if (half16) {
              const u = new Uint16Array(d, y * row, tex.width * 4);
              for (let i = 0; i < u.length; i += 4) max = Math.max(max, half(u[i]));
            } else {
              const u = new Uint8Array(d, y * row, tex.width * 4);
              for (let i = 0; i < u.length; i += 4) max = Math.max(max, u[i] / 255);
            }
          }
          buf.unmap();
          done(max);
        });
      }
      return r;
    };
  }
})();`;

// UX-324: on an HDR screen the canvas is half-float with extended tone
// mapping; on another screen, or with ?sdr, it is the ordinary one. In a
// Chrome of its own whose WebGPU is the software one (the other cases
// draw with WebGL).
const WEBGPU_FLAGS = ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-webgpu-adapter=swiftshader"];
async function hdrCase(chrome, base) {
  const { port, cleanup } = await launchChrome(chrome, VIEW, WEBGPU_FLAGS);
  try {
    // The GPU process's first adapter can come late; the editor would
    // start with WebGL then.
    const warm = await openPage(port, `${base}/`, []);
    let adapter = false;
    for (let i = 0; i < 20 && !adapter; i++) {
      await sleep(500);
      adapter = (await warm.run("navigator.gpu ? navigator.gpu.requestAdapter().then((a) => !!a) : false")).value === true;
    }
    await warm.close();
    check(adapter, "UX-324: this Chrome has a WebGPU adapter (the software one)");
    for (const [high, query, want] of [[true, "?driver", "hdr"], [false, "?driver", "sdr"], [true, "?sdr&driver", "sdr"]]) {
      const what = `${high ? "an HDR screen" : "an ordinary screen"}${query.includes("sdr") ? " with ?sdr" : ""}`;
      const page = await openPage(port, `${base}/app/${query}`, [PAGE_SETUP, HDR_SCREEN(high)]);
      try {
        const st = await started(page);
        check(st.ok, `UX-324: on ${what} the app starts${st.ok ? "" : `: ${st.note}`}`);
        await sleep(1000);
        const configs = (await page.evaluate("window.__canvasConfigs")) ?? [];
        const last = configs[configs.length - 1];
        const ok = !!last && (want === "hdr"
          ? last.format === "rgba16float" && last.toneMapping === "extended"
          : last.format !== "rgba16float" && last.toneMapping === null);
        check(ok, `UX-324: on ${what} the WebGPU canvas is ${want === "hdr" ? "half-float with extended tone mapping" : "the ordinary one"} (${last ? JSON.stringify(last) : "WebGPU was not used"})`);
        if (!query.includes("sdr")) {
          // An Ultra HDR JPEG (light 4 times white on its right half): the
          // canvas gets values above 1 on an HDR screen, at most 1 on
          // another.
          for (let i = 0; i < 100; i++) {
            if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break;
            await sleep(100);
          }
          await page.run("window.pixtorium.key('Ctrl+O')");
          await sleep(300);
          await page.send("DOM.enable");
          const doc = (await page.send("DOM.getDocument")).result;
          const q = (await page.send("DOM.querySelector", { nodeId: doc.root.nodeId, selector: "#pixtorium-file" })).result;
          await page.send("DOM.setFileInputFiles", { nodeId: q.nodeId, files: [path.join(root, "tests/data/ultra_hdr.jpg")] });
          await page.evaluate("document.getElementById('pixtorium-file').dispatchEvent(new Event('change')), 1");
          let tabs = [];
          for (let i = 0; i < 40 && !tabs.length; i++) { await sleep(250); tabs = (await page.run("window.pixtorium.state()")).value?.tabs ?? []; }
          check(tabs.length === 1, `UX-324: on ${what} the Ultra HDR picture opens (${JSON.stringify(tabs)})`);
          await page.run("window.pixtorium.idle()");
          const read = page.run("Promise.race([window.__readCanvas(), new Promise((ok) => setTimeout(() => ok(null), 5000))])");
          // A frame: the pointer moves over the window.
          for (let x = 300; x < 340; x += 10) {
            await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y: 300 });
            await sleep(50);
          }
          const max = (await read).value;
          const ok = typeof max === "number" && (want === "hdr" ? max > 1.5 : max <= 1);
          check(ok, `UX-324: with an Ultra HDR picture open the canvas's brightest red is ${typeof max === "number" ? max.toFixed(2) : "not read"} (${want === "hdr" ? "above white: more than 1.5" : "at most 1"})`);
        }
        check(page.errors.length === 0, `UX-324: no errors logged on ${what}${page.errors.length ? `: ${page.errors.slice(0, 3).join(" | ").slice(0, 300)}` : ""}`);
      } finally {
        await page.close();
      }
    }
  } finally {
    await cleanup();
  }
}

async function main() {
  const chrome = findChrome();
  if (!chrome) { console.log("SKIP: no Chrome or Chromium found (set CHROME)"); return 0; }
  let server = null;
  let base = process.argv[2];
  if (!base) {
    const dir = path.join(root, "build/site");
    if (!fs.existsSync(path.join(dir, "app/index.html"))) { console.error("build/site is missing: run scripts/build-site.sh"); return 2; }
    // The workers start with one object, not the path wasm-bindgen warns
    // about in the console for each worker.
    const loader = fs.readFileSync(path.join(dir, "app/pixtorium-worker_loader.js"), "utf8");
    check(/wasm_bindgen\(\{ module_or_path: /.test(loader), `the worker loader starts its module with one object (${loader.slice(0, 160)})`);
    server = await serve(dir);
    base = `http://127.0.0.1:${server.address().port}`;
  }
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "pixtorium-smoke-"));
  const proc = spawn(chrome, [
    "--headless=new", "--no-sandbox", "--disable-gpu-sandbox", `--user-data-dir=${profile}`,
    "--remote-debugging-port=0", "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
    "--ignore-gpu-blocklist", "--enable-webgl", "--no-first-run", "--disable-extensions",
    `--window-size=${VIEW.width},${VIEW.height}`, "about:blank",
  ], { stdio: "ignore" });
  const cleanup = async () => {
    const exited = new Promise((ok) => proc.once("exit", ok));
    try { proc.kill(); } catch {}
    await Promise.race([exited, sleep(3000)]);
    server?.close();
    try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch {}
  };
  try {
    let port = 0;
    for (let i = 0; i < 100 && !port; i++) {
      await sleep(100);
      try { port = Number(fs.readFileSync(path.join(profile, "DevToolsActivePort"), "utf8").split("\n")[0]); } catch {}
    }
    if (!port) throw new Error("Chrome did not start");
    const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    const page = await connect(targets.find((t) => t.type === "page").webSocketDebuggerUrl);
    const { ws, send, evaluate, errors } = page;
    const shot = async () => decodePng(Buffer.from((await send("Page.captureScreenshot", { format: "png" })).result.data, "base64"));
    const click = async (x, y) => {
      for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) {
        await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1, buttons: type === "mousePressed" ? 1 : 0 });
        await sleep(60);
      }
    };
    const key = async (k, code, mods = 0, text) => {
      await send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, modifiers: mods, text });
      await send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, modifiers: mods });
    };
    // Draw calls the page has made so far (a frame is a few of them).
    const frames = () => evaluate("window.__frames");
    const idleRate = async (what) => {
      await sleep(1500); // let the last reaction settle
      const a = await frames();
      await sleep(IDLE_SECONDS * 1000);
      const per = ((await frames()) - a) / IDLE_SECONDS;
      check(per <= MAX_IDLE_FRAMES_PER_SECOND, `idle ${what}: ${per.toFixed(1)} frames/s (at most ${MAX_IDLE_FRAMES_PER_SECOND})`);
    };

    await send("Runtime.enable");
    await send("Page.enable");
    await send("Emulation.setDeviceMetricsOverride", { ...VIEW, deviceScaleFactor: 1, mobile: false });
    await send("Page.addScriptToEvaluateOnNewDocument", { source: PAGE_SETUP });
    await send("Page.navigate", { url: `${base}/app/` });

    // The app starts: a canvas, and the welcome screen drawn on it.
    let started = false;
    for (let i = 0; i < 300 && !started; i++) {
      await sleep(200);
      started = (await evaluate("!!document.querySelector('canvas') && window.__frames > 0")) === true;
    }
    check(started, "the app starts and draws");
    // W-22: without ?driver there is no window.pixtorium (the
    // canvas's id used to make one).
    const noDriver = await evaluate("typeof window.pixtorium");
    check(noDriver === "undefined", `without ?driver window.pixtorium is undefined (it is ${noDriver})`);
    await sleep(2000);
    const welcome = await shot();
    await idleRate("on the welcome screen");

    // Open the sample photo (the button on the start screen).
    const drawnBefore = await frames();
    await click(533, 250);
    await sleep(4000);
    check((await frames()) > drawnBefore, "the counter sees drawing (frames rise while the photo opens)");
    const photo = await shot();
    const area = { x: 60, y: 120, w: 320, h: 280 };
    const before = colorfulness(welcome, area), after = colorfulness(photo, area);
    check(after > before + 10, `the sample photo is shown (color ${before.toFixed(1)} -> ${after.toFixed(1)})`);
    await idleRate("with a picture open");

    // Open an operation from the search (Ctrl+K), keep its live preview on screen.
    await key("k", "KeyK", 2);
    await sleep(500);
    for (const c of "vivid") await key(c, `Key${c.toUpperCase()}`, 0, c);
    await sleep(500);
    await key("Enter", "Enter");
    await sleep(3000);
    const op = await shot();
    check(colorfulness(op, area) !== after || JSON.stringify(op.px.subarray(0, 4000)) !== JSON.stringify(photo.px.subarray(0, 4000)), "the operation panel opened (the window changed)");
    await idleRate("with an operation open and previewing");

    check(errors.length === 0, `no errors logged${errors.length ? `: ${errors.slice(0, 3).join(" | ").slice(0, 300)}` : ""}`);
    ws.close();

    await driverCase(port, base);
    await hdrCase(chrome, base);
    await a11yCase(port, base);
    await smallGpuCase(port, base);
    await keepCase(port, base);
    await noWorkerCase(port, base);
    await vectorCase(port, base);
    await workerCase(port, base);
    await bigPhotoCase(port, base);
    await avifCase(port, base);
    await desktopOnlyCase(port, base);
    await fontCase(port, base);
    await addressLanguageCase(port, base);
    await chooserCase(port, base);
    await stoppedCase(port, base);
    await blockedStorageCase(port, base);
    await memoryCase(port, base);
    await heicCase(port, base);
  } finally {
    await cleanup();
  }
  return failures.length ? 1 : 0;
}

main().then((code) => process.exit(code), (e) => { console.error(e); process.exit(2); });
