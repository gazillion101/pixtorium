// Pixel regression checks of the web build: drives the built
// site (build/site) in headless Chrome to each screen of screens.mjs at a
// fixed size and theme, and compares the window with its baseline,
// tests/screens/NAME.png. One line per screen; a failing screen also gets
// build/screens/NAME.png (what it looks like now) and NAME-diff.png
// (differing pixels in red over the baseline, dimmed). Nothing leaves this
// computer.
//
//   node scripts/pixel_check.mjs [NAME…]            compare (all, or those named)
//   node scripts/pixel_check.mjs --update [NAME…]   write the baselines
//
// A missing baseline fails (it is not made by a passing run); baselines
// change only with --update.

import fs from "node:fs";
import path from "node:path";
import { root, VIEW, findChrome, serve, decodePng, encodePng, sleep, PAGE_SETUP, openPage, started, launchChrome, ONBOARDED } from "./web_lib.mjs";
import { screens } from "./screens.mjs";

const BASE = path.join(root, "tests/screens");
const OUT = path.join(root, "build/screens");
// A pixel differs when a channel is off by more than this (text
// antialiasing wobbles by a few levels).
const CHANNEL = 24;
// By default a screen fails when more than this share of its pixels differ.
const SHARE = 0.002;

// Reaches `screen` in a new page; the window's pixels.
async function capture(port, base, screen) {
  const view = screen.view ?? VIEW;
  // The editor's own theme setting ([VIEW] THEME: 0 dark, 1 light), and
  // the welcome done unless the screen is a first start.
  const theme = screen.theme === "light" ? 1 : 0;
  const settings = `${screen.fresh ? "" : ONBOARDED}[VIEW]\\nTHEME=${theme}\\n`;
  const scripts = [PAGE_SETUP, `try { localStorage.setItem('pixtorium:settings', '${settings}'); } catch (e) {}`];
  const page = await openPage(port, `${base}/app/?driver`, scripts, view);
  try {
    await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: screen.theme ?? "dark" }] });
    const st = await started(page);
    if (!st.ok) throw new Error(`the app did not start: ${st.note}`);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.idle === 'function'")) === true) break;
      await sleep(100);
    }
    const d = async (call) => {
      const r = await page.run(`window.pixtorium.${call}`);
      if (r.error) throw new Error(`${call}: ${r.error}`);
      return r.value;
    };
    await screen.steps(d);
    // Nothing under the pointer (no hover, tooltip or readout), then still.
    await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: view.width - 1, y: view.height - 1 });
    await d("idle()");
    await sleep(800);
    await d("idle()");
    const png = (await page.send("Page.captureScreenshot", { format: "png" })).result.data;
    return decodePng(Buffer.from(png, "base64"));
  } finally {
    await page.close();
  }
}

// How many pixels differ, and an image of where.
function compare(now, was) {
  if (now.w !== was.w || now.h !== was.h) return { size: true };
  let differ = 0;
  const diff = Buffer.alloc(was.w * was.h * 4);
  for (let i = 0, j = 0, k = 0; k < was.w * was.h; k++, i += now.bpp, j += was.bpp) {
    const off = Math.max(Math.abs(now.px[i] - was.px[j]), Math.abs(now.px[i + 1] - was.px[j + 1]), Math.abs(now.px[i + 2] - was.px[j + 2]));
    if (off > CHANNEL) {
      differ++;
      diff.set([255, 0, 0, 255], k * 4);
    } else {
      const g = (was.px[j] + was.px[j + 1] + was.px[j + 2]) / 9;
      diff.set([g, g, g, 255], k * 4);
    }
  }
  return { differ, diff: { w: was.w, h: was.h, px: diff, bpp: 4 } };
}

async function main() {
  const args = process.argv.slice(2);
  const update = args.includes("--update");
  const named = args.filter((a) => !a.startsWith("--"));
  const unknown = named.filter((n) => !screens.some((s) => s.name === n));
  if (unknown.length) { console.error(`no such screen: ${unknown.join(", ")}`); return 2; }
  const chosen = screens.filter((s) => !named.length || named.includes(s.name));
  const chrome = findChrome();
  if (!chrome) { console.log("SKIP: no Chrome or Chromium found (set CHROME)"); return 0; }
  const dir = path.join(root, "build/site");
  if (!fs.existsSync(path.join(dir, "app/index.html"))) { console.error("build/site is missing: run scripts/build-site.sh"); return 2; }
  const server = await serve(dir);
  const base = `http://127.0.0.1:${server.address().port}`;
  fs.mkdirSync(BASE, { recursive: true });
  fs.mkdirSync(OUT, { recursive: true });
  let failed = 0;
  try {
    for (const screen of chosen) {
      // Each at its own size: a browser of that size.
      const { port, cleanup } = await launchChrome(chrome, screen.view ?? VIEW);
      try {
        const now = await capture(port, base, screen);
        const file = path.join(BASE, `${screen.name}.png`);
        if (update) {
          fs.writeFileSync(file, encodePng(now));
          console.log(`saved ${screen.name} (${now.w} × ${now.h})`);
          continue;
        }
        if (!fs.existsSync(file)) {
          failed++;
          console.log(`FAIL ${screen.name}: no baseline (run with --update ${screen.name})`);
          continue;
        }
        const r = compare(now, decodePng(fs.readFileSync(file)));
        const allowed = screen.tolerance ?? Math.round(now.w * now.h * SHARE);
        if (r.size) {
          failed++;
          fs.writeFileSync(path.join(OUT, `${screen.name}.png`), encodePng(now));
          console.log(`FAIL ${screen.name}: the window is ${now.w} × ${now.h}, the baseline another size`);
        } else if (r.differ > allowed) {
          failed++;
          fs.writeFileSync(path.join(OUT, `${screen.name}.png`), encodePng(now));
          fs.writeFileSync(path.join(OUT, `${screen.name}-diff.png`), encodePng(r.diff));
          console.log(`FAIL ${screen.name}: ${r.differ} pixels differ (at most ${allowed}); see build/screens/${screen.name}-diff.png`);
        } else {
          console.log(`ok   ${screen.name}: ${r.differ} pixels differ (at most ${allowed})`);
        }
      } catch (e) {
        failed++;
        console.log(`FAIL ${screen.name}: ${e.message}`);
      } finally {
        await cleanup();
      }
    }
  } finally {
    server.close();
  }
  if (!update) console.log(failed ? `${failed} of ${chosen.length} screens differ` : `all ${chosen.length} screens match`);
  return failed ? 1 : 0;
}

main().then((code) => process.exit(code), (e) => { console.error(e); process.exit(1); });
