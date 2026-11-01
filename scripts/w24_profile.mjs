// Profiles the assistant's apply on a 24-megapixel picture in the built
// site (W-24, #552): a CPU profile of the page's main thread over the
// call, the longest stretches of one function, and the frame gaps.
//   node scripts/w24_profile.mjs [steps-before]
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { root, findChrome, serve, sleep, PAGE_SETUP, openPage, started, launchChrome } from "./web_lib.mjs";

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


const before = Number(process.argv[2] ?? 3);
const file = path.join(os.tmpdir(), `pixtorium-prof-${process.pid}.png`);
fs.writeFileSync(file, solidPng(6000, 4000, true));
const server = await serve(path.join(root, "build/site"));
const base = `http://127.0.0.1:${server.address().port}`;
const { port, cleanup } = await launchChrome(findChrome());
try {
  const gaps = "window.__gap = 0; window.__gaps = []; (() => { let last = performance.now(); const f = (t) => { const g = t - last; window.__gap = Math.max(window.__gap, g); if (g > 100) window.__gaps.push([Math.round(t), Math.round(g)]); last = t; requestAnimationFrame(f); }; requestAnimationFrame(f); })();";
  const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP, gaps]);
  await started(page);
  for (let i = 0; i < 100; i++) { if ((await page.evaluate("typeof window.pixtorium === 'object' && typeof window.pixtorium.snapshot === 'function'")) === true) break; await sleep(100); }
  await page.run("window.pixtorium.key('Ctrl+O')");
  await sleep(300);
  await page.send("DOM.enable");
  const doc = (await page.send("DOM.getDocument")).result;
  const q = (await page.send("DOM.querySelector", { nodeId: doc.root.nodeId, selector: "#pixtorium-file" })).result;
  await page.send("DOM.setFileInputFiles", { nodeId: q.nodeId, files: [file] });
  await page.evaluate("document.getElementById('pixtorium-file').dispatchEvent(new Event('change')), 1");
  for (let i = 0; i < 60; i++) { await sleep(500); const s = (await page.run("window.pixtorium.state()")).value; if (s?.tabs?.length) break; }
  await sleep(2000);
  const tool = async (op) => {
    const call = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "apply", arguments: { operation: op } } });
    return page.run(`window.pixtorium.toolCall(${JSON.stringify(call)})`);
  };
  if (process.env.W24_UI) {
    // The smoke test's own steps through the panels (Oil paint, Rotate image, Reflections), as the page is left after them.
    const step = async (name, wait, n) => {
      await page.run("window.pixtorium.key('Ctrl+K')");
      await page.run(`window.pixtorium.type(${JSON.stringify(name)})`);
      await page.evaluate("window.pixtorium.key('Enter'), 1");
      await sleep(wait);
      await page.evaluate("window.pixtorium.click('Apply'), 1");
      for (let i = 0; i < 240; i++) { await sleep(250); const s = (await page.run("window.pixtorium.state()")).value; if (s?.history?.length >= n && !s.busy) break; }
    };
    await step("Oil paint", 6000, 1);
    await step("Rotate image", 3000, 2);
    await step("Reflections", 4000, 3);
    await sleep(1000);
  } else {
    for (let i = 0; i < before; i++) { await tool(["oil_paint", "invert", "light"][i % 3]); await sleep(500); }
  }
  await page.send("Profiler.enable");
  await page.send("Profiler.setSamplingInterval", { interval: 200 });
  await page.evaluate("window.__gap = 0, window.__gaps = [], 1");
  await page.send("Profiler.start");
  const t0 = Date.now();
  const r = await tool("oil_paint");
  const took = Date.now() - t0;
  const prof = (await page.send("Profiler.stop")).result.profile;
  const gap = await page.evaluate("window.__gap");
  const longGaps = await page.evaluate("window.__gaps");
  console.log(`call took ${took} ms, longest frame gap ${Math.round(gap)} ms, gaps over 100 ms: ${JSON.stringify(longGaps)}; ${String(r.value).slice(0, 60)}`);
  // Runs of samples in one top-level callee.
  const nodes = new Map(prof.nodes.map((n) => [n.id, n]));
  const parent = new Map();
  for (const n of prof.nodes) for (const c of n.children ?? []) parent.set(c, n.id);
  const name = (id) => { const f = nodes.get(id).callFrame; return `${f.functionName || "(anon)"} ${path.basename(f.url || "")}:${f.lineNumber}`; };
  const stack = (id) => { const out = []; for (let k = id; k; k = parent.get(k)) out.push(name(k)); return out; };
  const busy = (id) => !/^\((idle|program|garbage collector)\)/.test(nodes.get(id).callFrame.functionName);
  let t = prof.startTime, runStart = null, runSelf = new Map(), runs = [];
  prof.samples.forEach((id, i) => {
    const dt = prof.timeDeltas[i] / 1000;
    if (busy(id)) { if (runStart === null) { runStart = t; runSelf = new Map(); } runSelf.set(name(id), (runSelf.get(name(id)) ?? 0) + dt); }
    else if (runStart !== null) { runs.push({ ms: (t - runStart) / 1000, at: runStart, top: [...runSelf].sort((a, b) => b[1] - a[1]).slice(0, 4) }); runStart = null; }
    t += prof.timeDeltas[i];
  });
  runs.sort((a, b) => b.ms - a.ms);
  for (const r of runs.slice(0, 5)) console.log(`${r.ms.toFixed(0)} ms busy: ${r.top.map(([n, ms]) => `${n} ${ms.toFixed(0)}`).join("; ")}`);
  const total = new Map();
  prof.samples.forEach((id, i) => { if (busy(id)) total.set(name(id), (total.get(name(id)) ?? 0) + prof.timeDeltas[i] / 1000); });
  console.log("self time overall:", [...total].sort((a, b) => b[1] - a[1]).slice(0, 12).map(([n, ms]) => `${n} ${ms.toFixed(0)}`).join("\n  "));
} finally {
  await cleanup();
  server.close();
  fs.rmSync(file, { force: true });
}
