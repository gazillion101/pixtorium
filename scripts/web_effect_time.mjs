// How long an effect takes in the built web app (build/site), in headless
// Chrome: the live preview, and Apply on the whole picture.
//
//   node scripts/web_effect_time.mjs [search words] [sample number]
//
// The words go to the command search (default "stroke painting"); the
// sample (default 1: the first of the Try a sample list). Software GL and a
// busy machine make the drawing slow, not the effect: read the times as an
// upper bound.
import { VIEW, findChrome, serve, sleep, PAGE_SETUP, openPage, started, launchChrome } from "./web_lib.mjs";
import path from "node:path";
import { root } from "./web_lib.mjs";

const words = process.argv[2] ?? "stroke painting";
const chrome = findChrome();
if (!chrome) { console.error("no Chrome found (set CHROME)"); process.exit(2); }
const server = await serve(path.join(root, "build/site"));
const base = `http://127.0.0.1:${server.port ?? server.address().port}`;
const { port, cleanup } = await launchChrome(chrome, { width: 1100, height: 760 }, []);
const page = await openPage(port, `${base}/app/?driver`, [PAGE_SETUP], { width: 1100, height: 760 });
const run = async (js) => { const r = await page.run(js); if (r.error) throw new Error(r.error); return r.value; };
try {
  const st = await started(page);
  if (!st.ok) throw new Error(`did not start: ${st.note}`);
  for (let i = 0; i < 100; i++) {
    if ((await page.evaluate("typeof window.pixtorium === 'object'")) === true) break;
    await sleep(100);
  }
  await run("window.pixtorium.click('Try a sample')");
  await run("window.pixtorium.idle()");
  const tab = (await run("window.pixtorium.state()")).tabs?.[0];
  console.log(`picture: ${JSON.stringify(tab)}`);
  await run("window.pixtorium.key('Ctrl+K')");
  await run(`window.pixtorium.type(${JSON.stringify(words)})`);
  let t = Date.now();
  await run("window.pixtorium.key('Enter')");
  await run("window.pixtorium.idle()");
  const s = await run("window.pixtorium.state()");
  console.log(`opened "${s.operation}"; the live preview ready after ${((Date.now() - t) / 1000).toFixed(1)} s`);
  t = Date.now();
  await run("window.pixtorium.click('Apply')");
  await run("window.pixtorium.idle()");
  const e = await run("window.pixtorium.state()");
  console.log(`Apply on the whole picture: ${((Date.now() - t) / 1000).toFixed(1)} s (history: ${JSON.stringify(e.history)})`);
} finally {
  await page.close();
  await cleanup();
  server.close?.();
}
