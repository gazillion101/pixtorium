// Times operations in the built web app (headless Chrome, the app's Web
// Worker), on a synthetic photo, one line per operation: wall milliseconds
// of an `apply` call, as an agent sees it.
//
//   node scripts/bench_web.mjs [--dir build/site] [--mp 2] [--runs 2] [op ...]
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { root, findChrome, serve, encodePng, sleep, PAGE_SETUP, openPage, started, launchChrome } from "./web_lib.mjs";

const args = process.argv.slice(2);
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d; };
// --dir may name several builds (comma-separated): they are timed
// alternately in turn, so load on the computer hits them alike.
const dirs = opt("--dir", path.join(root, "build/site")).split(",").map((d) => path.resolve(d));
const mp = Number(opt("--mp", 2));
const runs = Number(opt("--runs", 2));
const skip = new Set(args.flatMap((a, i) => (["--dir", "--mp", "--runs"].includes(args[i - 1]) || a.startsWith("--") ? [] : [a])));
const OPS = [
  ["brightness_contrast", { brightness: 20, contrast: 30 }], ["levels", { in_black: 20, in_white: 230, gamma: 1.3 }],
  ["vibrance", { vibrance: 40 }], ["white_balance", { temperature: 20 }], ["color_balance", {}], ["clarity", { amount: 40 }],
  ["blur", {}], ["motion_blur", {}], ["unsharp_mask", {}], ["reduce_noise", {}], ["reduce_color_noise", {}],
  ["grain", { amount: 30 }], ["glow", {}], ["vignette", { amount: 40 }], ["emboss", {}],
  ["pastel", {}], ["crayons", {}], ["watercolor", {}], ["oil_paint", {}], ["gouache", {}], ["painting", {}], ["flat_color", {}],
  ["craquelure", {}], ["mosaic_tiles", {}], ["wash_out", {}], ["glass", {}], ["burst", {}], ["frost", {}],
  ["resize", { width: 1200 }], ["rotate", { degrees: 17 }],
];
const only = skip.size ? OPS.filter(([n]) => skip.has(n)) : OPS;

function photo(w, h) {
  const px = Buffer.alloc(w * h * 3);
  let s = 7;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const fx = x / w, fy = y / h;
    const disc = Math.hypot(fx - 0.5, fy - 0.5) < 0.25 ? 1 : 0;
    s = (s * 1103515245 + 12345) >>> 0;
    const n = ((s >>> 16) % 17) - 8;
    const i = (y * w + x) * 3;
    px[i] = Math.max(0, Math.min(255, 60 + 120 * fx + 50 * disc + n));
    px[i + 1] = Math.max(0, Math.min(255, 90 + 90 * fy - 40 * disc + n));
    px[i + 2] = Math.max(0, Math.min(255, 140 - 80 * fx * fy + 60 * disc + n));
  }
  return px;
}

const chrome = findChrome();
const w = Math.round(Math.sqrt(mp * 1e6 * 1.5)), h = Math.round(w / 1.5);
const file = path.join(os.tmpdir(), `pixtorium-bench-${process.pid}.png`);
fs.writeFileSync(file, encodePng({ w, h, px: photo(w, h), bpp: 3 }));
const servers = await Promise.all(dirs.map((d) => serve(d)));
const { port, cleanup } = await launchChrome(chrome);
const pages = [];
const call = (name, a) => JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: a } });
try {
  for (const server of servers) {
    const base = `http://127.0.0.1:${server.address().port}`;
    const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP]);
    pages.push(page);
    const st = await started(page);
    if (!st.ok) throw new Error(st.note);
    for (let i = 0; i < 100; i++) {
      if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.toolCall === 'function'")) === true) break;
      await sleep(100);
    }
    await page.run("window.pixtorium.key('Ctrl+O')");
    await sleep(300);
    await page.send("DOM.enable");
    const doc = (await page.send("DOM.getDocument")).result;
    const q = (await page.send("DOM.querySelector", { nodeId: doc.root.nodeId, selector: "#pixtorium-file" })).result;
    await page.send("DOM.setFileInputFiles", { nodeId: q.nodeId, files: [file] });
    await page.evaluate("document.getElementById('pixtorium-file').dispatchEvent(new Event('change')), 1");
    for (let i = 0; i < 120; i++) { await sleep(500); const s = (await page.run("window.pixtorium.state()")).value; if (s?.tabs?.length) break; }
    await sleep(1500);
  }
  console.log(`# ${w} x ${h} = ${(w * h / 1e6).toFixed(1)} MP, ${await pages[0].evaluate("navigator.hardwareConcurrency")} cores, builds: ${dirs.join(" | ")}`);
  for (const [op, parameters] of only) {
    const best = dirs.map(() => Infinity);
    let err = "";
    for (let r = 0; r < runs && !err; r++) {
      for (let k = 0; k < pages.length; k++) {
        const t = (await pages[k].run(`(async () => { const t0 = performance.now(); const r = await window.pixtorium.toolCall(${JSON.stringify(call("apply", { operation: op, parameters }))}); return [performance.now() - t0, String(r).includes('"isError":true') ? String(r).slice(0, 80) : '']; })()`)).value;
        if (t?.[1]) { err = t[1]; break; }
        best[k] = Math.min(best[k], t?.[0] ?? Infinity);
        await pages[k].run(`window.pixtorium.toolCall(${JSON.stringify(call("undo", {}))})`);
      }
    }
    console.log(err ? `${op}\tERR\t${err}` : `${op}\t${best.map((b) => b.toFixed(0)).join("\t")}`);
  }
} finally {
  for (const p of pages) await p.close().catch(() => {});
  await cleanup();
  servers.forEach((x) => x.close());
  fs.rmSync(file, { force: true });
}
