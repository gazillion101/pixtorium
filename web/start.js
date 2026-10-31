// Starts the editor and says what is happening (docs/requirements/site.md,
// W-16): the download with its progress, a network that holds it up, and
// an editor that downloaded but did not start. scripts/build-site.sh fills
// in the file names and the size.
import init, * as bindings from '__JS__';

const WASM = '__WASM__';
const SIZE = __WASM_BYTES__;
const STALL_MS = 20000;
const START_MS = 25000;
const TRIED = 'pixtorium:tried-webgl';

// UX-324: a half-float canvas (the editor asks for one on an HDR screen)
// shows values above 1 brighter than white only with extended tone
// mapping, which the drawing library does not ask for; a browser that does
// not know it ignores it.
if (typeof GPUCanvasContext !== 'undefined') {
  const configure = GPUCanvasContext.prototype.configure;
  GPUCanvasContext.prototype.configure = function (config) {
    if (config && config.format === 'rgba16float' && !config.toneMapping) {
      config = { ...config, toneMapping: { mode: 'extended' } };
    }
    return configure.call(this, config);
  };
}

const status = document.getElementById('loading');
const mb = (n) => (n / 1e6).toFixed(1);

function say(text, buttons) {
  if (!status) return;
  status.textContent = '';
  const box = document.createElement('div');
  box.style.cssText = 'max-width:34em;padding:0 16px;text-align:center;line-height:1.5';
  for (const line of text.split('\n')) {
    const p = document.createElement('p');
    p.style.margin = '0 0 8px';
    p.textContent = line;
    box.appendChild(p);
  }
  if (buttons && buttons.length) {
    const row = document.createElement('div');
    row.style.cssText = 'pointer-events:auto;display:flex;gap:10px;justify-content:center;margin-top:6px';
    for (const [label, act] of buttons) {
      const b = document.createElement('button');
      b.textContent = label;
      b.style.cssText = 'font:inherit;padding:4px 14px;cursor:pointer';
      b.onclick = act;
      row.appendChild(b);
    }
    box.appendChild(row);
  }
  status.appendChild(box);
}

const reload = ['Reload', () => location.reload()];

function withWebgl() {
  const u = new URL(location.href);
  // `?webgl`, not `?webgl=`.
  const s = u.searchParams.toString();
  u.search = s ? `${s}&webgl` : 'webgl';
  return u.toString();
}

// The editor is up once it has taken the loading note away.
const started = () => !document.getElementById('loading');

function graphics() {
  let gl2 = false;
  try { gl2 = !!document.createElement('canvas').getContext('webgl2'); } catch (e) {}
  return `WebGPU: ${'gpu' in navigator ? 'yes' : 'no'}, WebGL 2: ${gl2 ? 'yes' : 'no'}`;
}

function notStarted(why) {
  if (started()) return;
  const params = new URLSearchParams(location.search);
  let tried = false;
  try { tried = sessionStorage.getItem(TRIED) === '1'; } catch (e) {}
  // Once, try again without WebGPU, whose start can hang or crash.
  if (!params.has('webgl') && !tried) {
    try { sessionStorage.setItem(TRIED, '1'); } catch (e) {}
    location.replace(withWebgl());
    return;
  }
  say(
    'Pixtorium could not start in this browser.\n' +
      `${navigator.userAgent}\n${graphics()}` +
      (why ? `\n${why}` : ''),
    [reload],
  );
}

class DownloadError extends Error {}

// Downloads the editor with progress; a long silence means the network
// is holding it up.
async function download() {
  const parts = [];
  let got = 0;
  let last = Date.now();
  let warned = false;
  say(`Downloading Pixtorium… 0.0 of ${mb(SIZE)} MB`);
  // Watched from the request on: a network may hold up even the reply.
  const watch = setInterval(() => {
    if (!warned && Date.now() - last > STALL_MS) {
      warned = true;
      say(
        `The download of the editor stopped at ${mb(got)} of ${mb(SIZE)} MB.\n` +
          'Your network may be blocking it: some networks cut long downloads from ' +
          'foreign servers. Try another connection (mobile data) or a VPN.',
        [reload],
      );
    }
  }, 1000);
  try {
    const res = await fetch(WASM).catch(() => {
      throw new DownloadError(
        'The editor could not be downloaded. Check the connection, or try another one (mobile data) or a VPN.',
      );
    });
    if (!res.ok) throw new DownloadError(`The editor could not be downloaded (HTTP ${res.status}).`);
    if (!res.body) return res;
    const reader = res.body.getReader();
    for (;;) {
      let chunk;
      try {
        chunk = await reader.read();
      } catch (e) {
        throw new DownloadError(
          `The download of the editor broke off at ${mb(got)} of ${mb(SIZE)} MB.\n` +
            'Your network may be blocking it: try another connection (mobile data) or a VPN.',
        );
      }
      const { done, value } = chunk;
      if (done) break;
      parts.push(value);
      got += value.length;
      last = Date.now();
      warned = false;
      say(`Downloading Pixtorium… ${mb(Math.min(got, SIZE))} of ${mb(SIZE)} MB`);
    }
  } finally {
    clearInterval(watch);
  }
  return new Response(new Blob(parts), { headers: { 'Content-Type': 'application/wasm' } });
}

let wasm;
try {
  const res = await download();
  say('Starting Pixtorium…');
  setTimeout(() => notStarted(''), START_MS);
  // The app says when its start failed: act on it at once, with its words.
  const failed = setInterval(() => {
    if (started()) {
      // Up: a later failed start may try WebGL again.
      try { sessionStorage.removeItem(TRIED); } catch (e) {}
      return clearInterval(failed);
    }
    const t = (status && status.textContent) || '';
    if (t.startsWith('Pixtorium could not start:')) {
      clearInterval(failed);
      notStarted(t);
    }
  }, 500);
  wasm = await init({ module_or_path: res });
  window.wasmBindings = bindings;
  dispatchEvent(new CustomEvent('TrunkApplicationStarted', { detail: { wasm } }));
} catch (e) {
  if (e instanceof DownloadError) say(e.message, [reload]);
  else notStarted(String((e && e.message) || e));
}
