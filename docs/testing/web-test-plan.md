# Pixtorium web editor: test plan

Version: 2026-10-17, written against `main` (bd17e19) plus `feat/web-driver`
(ff13040, W-22). Scope: the WebAssembly editor at `/app/` (served site and the
single-file build), not the landing page beyond the editor's entry points.

## 0. How tests run

**Agent harness (automated).** `scripts/build-site.sh` → `build/site`, served
locally (as `scripts/web_smoke.mjs` does) or the live site. Headless Chromium
(`~/.cache/ms-playwright/chromium-1217`, SwiftShader:
`--use-angle=swiftshader --enable-unsafe-swiftshader`) driven over CDP or
Playwright, each case in a fresh browser context (clean storage), page opened
at `/app/?driver`. The editor is driven through `window.pixtorium`
(`snapshot`, `click`, `type`, `key`, `state`, `idle`, `waitFor`,
`call('ui_drag'|'ui_scroll')`); pictures are checked with
`Page.captureScreenshot` plus `state()` (sizes, History, layers, message).
Useful CDP levers, referred to below:

| Lever | CDP / technique | Simulates |
|---|---|---|
| L-FILE | `Page.setInterceptFileChooserDialog` + `Page.fileChooserOpened` → `DOM.setFileInputFiles` | the user picking files in the browser picker |
| L-DROP | `Input.dispatchDragEvent` with `data.files`, or a synthetic `DragEvent` with a `DataTransfer` of `File`s on the canvas | a file dropped on the page |
| L-CLIP | `Browser.grantPermissions(['clipboardReadWrite','clipboardSanitizedWrite'])`, seed with `navigator.clipboard.write([new ClipboardItem({'image/png': blob})])`, read back with `navigator.clipboard.read()` | clipboard contents and permission granted/denied |
| L-DL | `Browser.setDownloadBehavior({behavior:'allowAndName', downloadPath, eventsEnabled:true})` + `Browser.downloadProgress` | the browser's download |
| L-NET | `Network.emulateNetworkConditions`, `scripts/throttle-server.py` (cuts after 16 KB), `Fetch.enable` + `Fetch.fulfillRequest` | slow, stalled, offline, mocked provider APIs |
| L-GPU | injected script (`SMALL_GPU` in web_smoke.mjs): no `navigator.gpu`, `MAX_TEXTURE_SIZE` 4096; variants: `getContext('webgl2')` → null; `navigator.gpu.requestAdapter` never resolves | small/odd GPUs, WebGPU hang, no WebGL 2 |
| L-LOSE | `canvas.getContext('webgl2').getExtension('WEBGL_lose_context').loseContext()` | lost drawing context |
| L-STORE | injected script making `localStorage.*` and `indexedDB.open` throw, or a quota error on put | private mode, blocked or full storage |
| L-VIEW | `Emulation.setDeviceMetricsOverride` (size, `deviceScaleFactor`, `mobile`), `Emulation.setTouchEmulationEnabled`, `Input.dispatchTouchEvent` | phone/tablet sizes, fractional DPR, emulated touch |
| L-MEDIA | `Emulation.setEmulatedMedia({features:[{name:'prefers-color-scheme',value:'dark'}]})` | OS dark/light |
| L-DRAW | `PAGE_SETUP` draw-call counter (web_smoke.mjs) | W-19 idle rate |
| L-PERF | `PerformanceObserver('longtask')`, `performance.now()` around driver calls, `Memory`/`HeapProfiler`, `WebAssembly.Memory` byte length via the glue | jank, op time, memory |

**By role and name (W-26).** Every widget is also an invisible element of
the page with its ARIA role, name and value, so Playwright's
`getByRole('button', { name: 'Adjust' })`, a `browser_snapshot`, or
Chrome's accessibility tree see the UI; under `?driver` or `?test` a plain
`click()` on one goes through to the canvas at that place.

**Pixel checks.** `node scripts/pixel_check.mjs` reaches each screen
of `scripts/screens.mjs` (welcome, sample photo, Levels panel, Gradient map
preview, zoomed out, Adjust menu in the light theme, phone width) at a fixed
size and theme and compares it with `tests/screens/NAME.png`: one line per
screen, and for a failing one `build/screens/NAME.png` and `NAME-diff.png`
(differing pixels in red). Nothing is sent to a model. A missing baseline
fails; `--update [NAME…]` writes baselines (look at them before
committing). `scripts/gate.sh --web` runs it after the smoke test, so a
change that alters a screen updates its baseline in the same commit.

Playwright can also run Firefox and WebKit (`npx playwright install firefox
webkit`, not installed today); `window.pixtorium` is plain JS, so most Agent
cases can be re-run there for a first pass. WebKit on Linux is not Safari on
macOS/iOS, so those runs are only an early signal.

**Owner (manual).** Real browsers and devices, real OS pickers, real touch,
real networks, a real paid key, and judgments of look and feel.

## 1. Scope and environments

### Delivery

| Delivery | URL | Notes |
|---|---|---|
| Served site, production | `https://pixtorium.com/app/` | CloudFront, W-8 headers and CSP, W-9 caching |
| Served site, local | `build/site` via a static server | no W-8 headers unless the server adds them |
| Single file | `build/pixtorium-single.html` via `file://` | wasm inlined (gzip+base64), needs `DecompressionStream`; opaque/`file:` origin changes storage, clipboard and download behavior |
| Query variants | `?webgl`, `?driver`/`?test`, `?from=…`, `?ref=`, `utm_source=` | `?from` must change nothing visible (W-14) |

### Browsers (priority)

| Class | Browsers | Priority |
|---|---|---|
| Desktop Chromium | Chrome stable (Win 11, macOS, Linux), Edge stable (Win 11) | P1 |
| Desktop Firefox | Firefox stable (Win, Linux, macOS); Firefox ESR (WebGL only) | P1 |
| Desktop Safari | Safari 17/18 on macOS (WebGPU on/off by version) | P1 |
| iPadOS | Safari on iPad (Apple Pencil + touch) | P2 |
| iOS | Safari on iPhone (phone layout, tab memory limit) | P2 |
| Android | Chrome on a mid-range tablet (Mali/Adreno, 4096-px textures, the W-21 report), Chrome on a phone | P1 (tablet), P2 (phone) |
| Other | Samsung Internet, Yandex Browser (Russian audience), Brave (shields) | P3 |

### Screen sizes and scale

360×640 and 390×844 (phone), 768×1024 and 1180×820 (tablet), 832×545 (the
smoke-test size, small laptop window), 1366×768, 1920×1080, 2560×1440 at 1.0,
1.25, 1.5, 2.0 and 3.0 device pixel ratio; Linux with fractional scaling
(the `fit_canvas` fix).

### GPU classes

WebGPU-capable discrete/integrated (Chrome/Edge on Win/macOS), WebGL 2 only
(Firefox, older Safari, `?webgl`), software (SwiftShader, VMs, RDP),
small-texture mobile GPUs (4096 px), WebGL 1 only / no WebGL 2 (should fail
with W-16's named message).

### Network

Fast broadband; Slow 4G / 3G (CDP presets); stalled mid-download
(throttle-server); offline after load; a real network in Russia that cuts long
downloads from foreign servers (W-16's motivating case); corporate proxy /
CSP-stripping proxies.

## 2. Test matrix

Columns: **ID**, **P** (priority), **Steps**, **Expected** (requirement),
**Automation**.

### 2.1 Start-up, loading and recovery (START)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-START-01 | P1 | Open `/app/` cold (empty cache), watch the page until the editor draws. | Progress text "Downloading Pixtorium… X of Y MB" while loading; no black screen; editor drawn; no console errors; no splash (UX-28). (W-16) | **Agent**: poll `#loading` text during load, then `__frames > 0`, collect `Runtime.consoleAPICalled` errors. |
| WEB-START-02 | P1 | Load with the download stalled (`throttle-server.py`). | Within 20 s the note says the network may be blocking the download, suggests mobile data or a VPN, offers Reload. (W-16, W-11) | **Agent**: L-NET throttle-server; assert text by 22 s. |
| WEB-START-03 | P1 | Make WebGPU start hang (L-GPU: `requestAdapter` never resolves). | After 25 s the page reloads once with `?webgl` and starts on WebGL. (W-16) | **Agent**: L-GPU hang variant; assert URL gains `webgl` and `__frames > 0`. |
| WEB-START-04 | P1 | Make both WebGPU and WebGL 2 unavailable (L-GPU null contexts). | "Pixtorium could not start in this browser", naming the browser and its graphics (WebGPU, WebGL 2); no endless loading; error text in the page, not only console. (W-16) | **Agent**: L-GPU null variant; read `#loading`. |
| WEB-START-05 | P1 | Open `/app/?webgl` in Chrome with WebGPU available. | Starts on WebGL only; everything works. (W-16) | **Agent**: check `navigator.gpu` is not used (wrap `requestAdapter` and count calls). |
| WEB-START-06 | P1 | Start on a 4096-px, no-WebGPU GPU. | Editor starts; menus up; no "better than allowed" error. (W-21) | **Agent**: already in web_smoke.mjs (`smallGpuCase`). |
| WEB-START-07 | P1 | Start on a real Android tablet (Mali/Adreno, the friend's class of device). | Starts; no `max_texture_dimension_2d` failure. (W-21) | **Owner (manual)**: real mobile GPU driver behavior cannot be emulated; the shim only fakes limits. |
| WEB-START-08 | P1 | Lose the WebGL context (L-LOSE) once with a picture open. | Page reloads itself; "Welcome back" offers the picture back. (UX-23) | **Agent**: L-LOSE, then `waitFor('Restore')`. |
| WEB-START-09 | P2 | Lose the context four times within a minute. | No reload loop: after three reloads a banner "Pixtorium lost its drawing surface. Your images are kept." with Reload. (UX-23) | **Agent**: L-LOSE in a loop; check `#pixtorium-stopped`. |
| WEB-START-10 | P2 | Fire a fatal wasm error (dispatch `error` event with "RuntimeError: unreachable", or a driver path known to trap). | Banner "Pixtorium stopped working…" with Reload; images kept. (UX-23) | **Agent (partial)**: synthetic event checks the banner; a real trap needs a reproducible crash. |
| WEB-START-11 | P2 | Served with production headers (W-8 CSP), load and use open/export/assistant. | No CSP violations in the console; wasm runs (`wasm-unsafe-eval` present); start-up script is a file. (W-8, W-11) | **Agent**: against the live site, or a local server adding the CloudFront headers; listen for `securitypolicyviolation`. |
| WEB-START-12 | P2 | Check `/app` redirect, `.wasm` MIME, cache headers, compression. | `/app`→`/app/`; `application/wasm`; hashed files cached 1 year, HTML revalidated; wasm compressed. (W-2, W-9) | **Agent**: `curl -I` the live site. |
| WEB-START-13 | P2 | Second visit (warm cache). | Starts from cache with no wasm re-download; time to first draw under ~3 s on broadband. (W-9) | **Agent**: CDP `Network.responseReceived` `fromDiskCache`. |
| WEB-START-14 | P2 | Open the editor on a real slow or filtering network (Russia, mobile data, hotel Wi-Fi). | Download completes or W-16's stall message appears in 20 s; mobile-data/VPN advice is right. (W-16) | **Owner (manual)**: real carrier/DPI behavior and real latency cannot be simulated faithfully. |
| WEB-START-15 | P3 | Load with `?from=hero`, `?ref=x`, `utm_source=y`. | Nothing visible changes; the driver is not installed. (W-14, W-22) | **Agent**: `typeof window.pixtorium === 'undefined'`, screenshot equals plain `/app/`. |

### 2.2 The test driver itself (DRV)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-DRV-01 | P1 | `/app/?driver`: snapshot, click('File'), key('Escape'), state(), idle(). | Snapshot lists File with refs; "New…" appears and goes. (W-22) | **Agent**: in web_smoke.mjs. |
| WEB-DRV-02 | P1 | Malformed calls (`key('Hyper+Q')`, `click(42)`, unknown widget, `call('ui_nothing')`). | Each promise rejects with `pixtorium:`…; editor still answers. (W-22) | **Agent**: in web_smoke.mjs. |
| WEB-DRV-03 | P1 | `/app/` without the query. | No `window.pixtorium`; no driver cost (idle draw rate unchanged). (W-22) | **Agent**. |
| WEB-DRV-04 | P2 | `?test` alias; `waitFor` timeout; `call('ui_drag')`/`call('ui_scroll')` on a slider and the canvas. | Same as `?driver`; `waitFor` rejects after its timeout with the text named; drag moves a slider value seen in `state()`. (W-22) | **Agent**. |
| WEB-DRV-05 | P2 | Run a 30-s operation (large Enlarge-class op) and call `idle()`. | Resolves only after the op ends; no rejection before 120 s. (W-22) | **Agent**. |

### 2.3 Opening pictures (OPEN)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-OPEN-01 | P1 | Start screen › Try a sample. | Sample photo opens, fitted; tab named "Sample photo". (UX-25) | **Agent**. |
| WEB-OPEN-02 | P1 | File › Open… (and Ctrl+O), pick a JPEG through the picker. | Picture opens with the file's name and size. (UX-11) | **Agent**: L-FILE. |
| WEB-OPEN-03 | P1 | Open one file of each type: JPEG, PNG, WebP, TIFF, GIF, BMP, TGA, PCX, PSD, PSB, ORA, DNG, a camera RAW, HEIC. | Each opens; sizes match; PSD layers kept; HEIC per F-14 (or the release's "export a JPEG" message if HEIC is left out). (UX-165, F-14) | **Agent**: L-FILE with a fixture folder (raw.pixls.us CC0 RAWs). |
| WEB-OPEN-04 | P1 | Open the browser's real file picker and look at its file-type menu. | It offers the browser's "Images" choice (`image/*`) and still lists HEIC/PSD/DNG/ORA files. (UX-165) | **Owner (manual)**: the native OS picker is outside the page and CDP intercepts it before it is drawn. |
| WEB-OPEN-05 | P1 | Pick several files at once. | All open as tabs; failures listed together. (UX-18) | **Agent**: L-FILE with multiple paths. |
| WEB-OPEN-06 | P1 | Open a truncated JPEG, a zero-byte file, a `.txt` renamed `.jpg`. | Named, reason in plain words; truncated opens with "incomplete". (UX-18) | **Agent**. |
| WEB-OPEN-07 | P1 | Drop a picture file on the canvas (synthetic drop). | Opens as with File › Open. (UX-11) | **Agent**: L-DROP. |
| WEB-OPEN-08 | P1 | Drag a file from Finder/Explorer/Files (and from another browser tab, an image on a web page) onto the editor. | Opens; the browser does not navigate away to the file; drop hint shown while hovering. | **Owner (manual)**: real OS drag-and-drop sessions cannot be produced by CDP; dragging an `<img>` from another page carries a URL, not a file. |
| WEB-OPEN-09 | P2 | Drop a `.acv` on Curves, a `.grd` on Gradient map, a `.cube` LUT. | Loaded into the panel. (UX-167 and Curves .acv) | **Agent**: L-DROP / L-FILE. |
| WEB-OPEN-10 | P2 | Open a 6000×4000 JPEG and a 12000×8000 PNG on a 4096-px GPU. | Opens; shown through a reduced copy; edits run at full size. (W-21, UX-17) | **Agent**: L-GPU + L-FILE; check `state()` size and a full-size export. |
| WEB-OPEN-11 | P2 | Open from iOS Photos / Android gallery via the picker (HEIC from iPhone camera roll). | Picture opens; iOS's automatic HEIC→JPEG conversion does not break it. | **Owner (manual)**: iOS/Android photo pickers and their conversions exist only on devices. |
| WEB-OPEN-12 | P3 | File › Open recent on the web. | Absent or clearly empty (no folders on the web). | **Agent**. |
| WEB-OPEN-13 | P1 | Drop an SVG drawing, a one-page PDF and a PDF of eight pages (synthetic drop). | The SVG opens at 2000 px along its longer side with its clear areas, with the note that saving makes pixels; the PDF opens page 1 (150 dpi) and for eight pages eight tabs "name (page N)", page 1 in view, and the note "Opened the PDF's 8 pages". (F-30, #653) | **Agent**: L-DROP (QA 2026-11-11 did it by hand with a script). |
| WEB-OPEN-14 | P2 | Drop an SVG that names a file of the computer (`<image href="/tmp/x.png">`), a nested-use bomb, a damaged PDF. | Nothing of the file is drawn; the bomb and the damaged PDF say "can't be read" quickly; the page stays alive. (F-33) | **Agent**. |

### 2.4 Clipboard (CLIP)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-CLIP-01 | P1 | Open sample, select a rectangle, Ctrl+C. | PNG of the selection on the clipboard; status "Copied W × H to the clipboard". (UX-1, UX-2, UX-38) | **Agent**: L-CLIP grant; read back and decode size. |
| WEB-CLIP-02 | P1 | Put a PNG on the clipboard, Ctrl+V with a picture open. | Pasted as a movable layer; Apply/double-click accepts. (UX-3, UX-38) | **Agent**: L-CLIP seed, `key('Ctrl+V')`. |
| WEB-CLIP-03 | P1 | Paste with nothing open. | New image from the clipboard picture. (UX-3) | **Agent**. |
| WEB-CLIP-04 | P1 | Copy a layer with transparency and paste it. | Transparency kept. (UX-75) | **Agent**. |
| WEB-CLIP-05 | P1 | Clipboard permission denied / clipboard holds text only. | "The browser would not let Pixtorium read the clipboard…" / "The clipboard holds no picture." No crash. (UX-38) | **Agent**: L-CLIP without grant (`Browser.resetPermissions`) and with text. |
| WEB-CLIP-06 | P1 | Real Ctrl+V/⌘V in Firefox and Safari: copy an image from another app (screenshot tool, Photos, a web page's "Copy image"). | Firefox/Safari show their own "Paste" permission bubble; after accepting, the picture pastes; refusing gives the UX-38 message. | **Owner (manual)**: browser permission prompts and cross-app clipboards are native UI, unreachable from CDP and different per browser. |
| WEB-CLIP-07 | P2 | Copy from Pixtorium, paste into another app (Slack, Docs, Paint). | Pastes as an image with alpha where the target supports it. | **Owner (manual)**: requires another native app as the target. |
| WEB-CLIP-08 | P2 | Edit › Paste special › Paste with options… on the web. | Options panel (black/white transparent with tolerance) works. (UX-3) | **Agent**. |
| WEB-CLIP-09 | P2 | Ctrl+C/V while typing in the prompt bar or a dialog field. | Edits the text, does not copy/paste the picture. (UX-1) | **Agent**. |

### 2.5 Saving, export and download (SAVE)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-SAVE-01 | P1 | Save As on the sample. | Suggested name shows its extension ("Sample photo.png"); a valid PNG downloads with the picture's size. (UX-27) | **Agent**: L-DL; decode the file. |
| WEB-SAVE-02 | P1 | File › Export with each preset (default "Web (JPEG, 2048 px)", WebP transparent 85, PNG). | Correct format, quality, longest side; never enlarged. (UX-178 settings, F-*) | **Agent**: L-DL; check headers/dimensions. |
| WEB-SAVE-03 | P1 | Save a layered picture as PSD and as ORA, reopen each. | Layers, names, blend modes, masks round-trip. (L-*) | **Agent**: L-DL then L-FILE. |
| WEB-SAVE-04 | P1 | Save on Safari macOS, Firefox, iOS Safari, Android Chrome. | File lands in Downloads (iOS: the Downloads/Files sheet) with the right name and extension; no blank tab, no `blob:` page. | **Owner (manual)**: download UI and iOS "Save to Files" behavior differ per browser and are not exposed to automation. |
| WEB-SAVE-05 | P2 | Save then edit then Save again (same name). | Second file offered (browser adds " (1)"); the tab's * clears after each save. (UX-19) | **Agent**. |
| WEB-SAVE-06 | P2 | Close a changed image (menu File › Close). | "Save changes to NAME?" Save/Don't save/Cancel; Save downloads. (UX-4, UX-29) | **Agent**. |
| WEB-SAVE-07 | P3 | Batch convert on the web. | Not offered (no folders). (UX-178) | **Agent**: snapshot of File menu. |

### 2.6 Storage and session (STORE)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-STORE-01 | P1 | Open sample, edit, wait 5 s, reload. | "Welcome back / Restore 1 image?"; Restore brings the picture with layers, names, active layer (not undo history). (ST-2, ST-7) | **Agent**: same browser context, `Page.reload`, `waitFor('Restore')`, compare `state()`. |
| WEB-STORE-02 | P1 | Change theme, a tool option, a look; reload. | Settings and looks kept in `localStorage` (`pixtorium:settings`, `pixtorium:looks`). (ST-1, ST-4, ST-6) | **Agent**. |
| WEB-STORE-03 | P1 | Edit then close the tab immediately (page hidden). | Session saved at once on hide; restored next visit. (ST-7) | **Agent**: `Page.setWebLifecycleState({state:'frozen'})` or `Target.closeTarget`, reopen in the same context, check IndexedDB `pixtorium/session`. |
| WEB-STORE-04 | P1 | Storage blocked (L-STORE) or a private window. | Editor runs; one notice that settings/session cannot be kept; no repeated nags. (ST-8) | **Agent**: L-STORE; real private modes in Safari/Firefox are **Owner (manual)** (Safari private IndexedDB rules differ). |
| WEB-STORE-05 | P1 | Quota full on save (L-STORE quota error). | Says once the session cannot be kept; editing goes on. (ST-8) | **Agent**. |
| WEB-STORE-06 | P2 | Pictures above 400 MP of layers in the session. | Not kept; named once. (ST-7) | **Agent (partial)**: needs a large synthetic picture; memory may limit headless. |
| WEB-STORE-07 | P2 | Welcome back with Enter/Esc, and on first run with a kept session. | Restore is highlighted and answers Enter; the welcome comes first, then the offer, never overlapping. (UX-74, UX-115) | **Agent**. |
| WEB-STORE-08 | P2 | Two tabs of `/app/` open, edit in both, close both, reopen. | No corruption; the later session wins or both kept; no crash. | **Agent**. |
| WEB-STORE-09 | P2 | Safari's 7-day storage eviction / iOS "Clear history". | Next visit starts clean, no error. | **Owner (manual)**: ITP eviction depends on real elapsed time and Safari policy. |
| WEB-STORE-10 | P2 | Single file from `file://`: change a setting, open a picture, reload. | Either kept, or ST-8's one-time note; never a crash. | **Agent (partial)**: Chrome `file://` via CDP; Firefox/Safari `file://` storage rules need **Owner**. |

### 2.7 Assistant (ASSIST)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-ASSIST-01 | P1 | Welcome step 2: choose Anthropic, paste a key. | Key checked at once via the model list; "Connected: N models"; list filtered to tool-capable, newest first. (UX-44, UX-45) | **Agent**: L-NET `Fetch.fulfillRequest` mocks `api.anthropic.com/v1/models`. |
| WEB-ASSIST-02 | P1 | Ask "make it warmer" on the sample with a mocked provider (scripted tool calls). | Steps run in the editor; transcript matches the desktop's format; History names the steps. (AS-32, UX-111, UX-48) | **Agent**: mock chat completions/messages with canned tool-call replies. |
| WEB-ASSIST-03 | P1 | Real request with the owner's own paid key for Anthropic, OpenAI, Gemini, OpenRouter, DeepSeek (one each). | Works from the page (CORS preflight passes, CSP allows); costs as expected. (UX-40, UX-43, W-8) | **Owner (manual)**: needs real paid keys and real provider behavior/costs. Preflight-only part is **Agent** (OPTIONS without a key). |
| WEB-ASSIST-04 | P1 | Key refused (401), no credit (402/429), unknown model, network down. | Plain-words error with the provider's message after it; never raw JSON. (UX-48, UX-45) | **Agent**: mocked error responses. |
| WEB-ASSIST-05 | P1 | Switch provider A→B and send a request. | B's key never sent to A's host or vice versa. (ST-9) | **Agent**: inspect request headers with `Network.requestWillBeSent`. |
| WEB-ASSIST-06 | P1 | Forget key; reload. | Key gone from `localStorage`; no request carries it. (ST-9) | **Agent**. |
| WEB-ASSIST-07 | P2 | "Local server (this computer)" pointing to a fake OpenAI-compatible server on 127.0.0.1. | Connects without a key; when unreachable (or CORS refused) says how to allow requests from the page. (UX-43) | **Agent**: run a tiny local server in the harness. Real Ollama/LM Studio CORS setup is **Owner (manual)**. |
| WEB-ASSIST-08 | P2 | Picture model with Gemini/OpenAI key: "add a balloon in the sky". | Generated area placed as a masked layer; "Generated W × H". (AS-31…34) | **Agent (partial)**: mocked image API; real image quality and cost need **Owner** with a key. |
| WEB-ASSIST-09 | P2 | Ask for subject/object selection or remove background on the web. | Explains it is desktop-only; no silent no-op (search entry "Remove background" must not do nothing). | **Agent**: note `Entry::RemoveBackground => {}` on wasm; check it says why. |

### 2.8 Menus, operations, tools (OPS)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-OPS-01 | P1 | Walk every top-level menu and submenu (File, Edit, Image, Select, Layer, Enhance, Effects, View, Help, Agents) via snapshots. | Every item present as on desktop except the documented desktop-only ones (Object selection, Remove background, on-device AI, Agents/MCP, Batch convert); none does nothing silently. (W-3, commands-audit.md) | **Agent**: diff web snapshot vs desktop `ui_snapshot` lists. |
| WEB-OPS-02 | P1 | Apply each of the ~92 operations at default parameters on the sample, then Undo. | No error/trap; preview equals result; Undo restores. (UX-46, "Checked and fine") | **Agent**: loop over the catalog via Ctrl+K search + Apply; compare screenshot hashes before/after Undo. |
| WEB-OPS-03 | P1 | Each operation at min and max parameters on 1×1, 3×5, 1×200 pictures. | Polite errors only, no wasm trap (a trap kills the page in the browser, unlike a desktop panic). | **Agent**. |
| WEB-OPS-04 | P1 | Tools: brush (each brush mode), eraser, spot healing, clone, marquee, lasso, magic wand, move, crop, text, eyedropper, gradient, fill. | Each works with mouse drags; options bar fits; tool letters switch tools. (B-*, UX-7, UX-22, UX-29) | **Agent**: `call('ui_drag')` on the canvas, check History and pixels. |
| WEB-OPS-05 | P1 | Layers: add, duplicate, reorder by drag, opacity, 18 blend modes, mask paint, adjustment and filter layers, merge, flatten. | As desktop. (L-*, layers.md) | **Agent**. |
| WEB-OPS-06 | P1 | Looks gallery: apply each look, strength slider. | Each applies in the browser. (UX-41, UX-42) | **Agent**. |
| WEB-OPS-07 | P2 | Ctrl+K search: "download", "email", "outline", "circle". | Finds Save/Export, Stroke selection etc. (UX-110, UX-123) | **Agent**. |
| WEB-OPS-08 | P2 | Undo 60 steps on a 24 MP picture. | Oldest steps dropped within 384 MiB; at least ~4 steps kept; no OOM. (UX-129) | **Agent (partial)**: headless memory differs from phones. |
| WEB-OPS-09 | P2 | Help › Keyboard shortcuts, About, Welcome and setup. | Open, Esc closes, Esc doesn't also deselect. (UX-12, UX-50, UX-128) | **Agent**. |
| WEB-OPS-10 | P2 | View › Fit, zoom levels, second view, Grid spacing; resize window. | A fitted picture stays fitted on resize; zoom stops where it was set. (UX-26) | **Agent**: L-VIEW resize. |
| WEB-OPS-11 | P3 | Object selection tool and search entry on the web. | Tool not in the toolbox; key letter does nothing harmful. | **Agent**. |
| WEB-OPS-12 | P3 | Interface size 50–300 %. | UI scales; nothing cut off at 832×545. | **Agent**. |
| WEB-OPS-13 | P1 | File › New › New from a layout… (each of seven layouts, with and without a logo that has clear areas), then File › Prepare for › Check for a store… and Make a fixed copy. | Layouts are layers in the brand; a transparent logo keeps its clear areas (UX-407); the check says pass or fails with the numbers, the fixed copy is a 2000 × 2000 picture with a pure white edge. (UX-389, UX-397) | **Agent** (done by hand 2026-11-11). |
| WEB-OPS-14 | P2 | Edit › Snapshots › Take snapshot…, edit, Go back to snapshot, Undo; take nine. | One undoable step; at most eight kept; memory is asked for first. (UX-401, UX-409) | **Agent**. |
| WEB-OPS-15 | P2 | Open the landing page's pledge list and the questions page in each of the nine languages at 360 px, light and dark. | No sideways scroll; in Arabic the check marks are at the right, not over the text. (W-46, W-47) | **Agent**: scripts/test_site.py and a screenshot pass. |

### 2.9 Keyboard in a browser (KEY)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-KEY-01 | P1 | Driver keys: Ctrl+Z/Y/Shift+Z, Ctrl+A/D, Ctrl+J, Ctrl+E, Ctrl+0/1, Ctrl+K, Delete/Backspace, [ ], tool letters. | Each does its editor action. (UX-12, UX-122) | **Agent**: `key()`. |
| WEB-KEY-02 | P1 | Real keyboard in Chrome, Edge, Firefox, Safari: Ctrl/⌘ + S, O, D, J, E, K, plus/minus/0, A. | The editor's action happens and the browser's (save page, open file, bookmark, downloads, address bar, browser zoom) does not, or the conflict is documented. | **Owner (manual)**: CDP key events go to the page only; browser accelerators are processed by the real browser shell and can only be seen with a real keyboard. |
| WEB-KEY-03 | P1 | Real keyboard: Ctrl+N, Ctrl+W, Ctrl+T (browser-reserved, cannot be intercepted). | New window/close tab/new tab happen in the browser; File › New… and Close are reachable by menu; closing the tab keeps the session (ST-7). (UX-29) | **Owner (manual)**: reserved shortcuts never reach the page; only a person at a real browser sees the effect. |
| WEB-KEY-04 | P2 | Mac: ⌘ vs Ctrl, Option-click, ⌘+Z in Safari. | Ctrl means Cmd on a Mac. (W-22, UX-1) | **Owner (manual)**: needs a Mac keyboard and macOS Safari; Agent can only fake `metaKey` in Chromium. |
| WEB-KEY-05 | P2 | Keyboard focus at first load (before any click): Esc/Enter on the welcome. | Work at once. (UX-50) | **Agent**. |
| WEB-KEY-06 | P2 | Non-US layouts (German, Russian ЙЦУКЕН, French AZERTY) for shortcuts and typing text. | Shortcuts by physical key or by letter, consistently; Cyrillic text types into Text tool and prompt bar. | **Owner (manual)**: real IME/OS layouts; CDP can only send chosen `key`/`code` pairs. |
| WEB-KEY-07 | P3 | IME composition (Chinese/Japanese) in the prompt bar. | Composed text arrives once. | **Owner (manual)**: IME is OS-level. |

### 2.10 Layout, phones and touch (LAYOUT)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-LAYOUT-01 | P1 | 390×844 mobile viewport: start screen, open sample, open a panel. | "☰ Menu" holds every menu; panel is an overlay sheet; start buttons wrap two by two; tabs as icons; status bar fits. (UX-21, UX-39, UX-47, UX-112) | **Agent**: L-VIEW + snapshot + screenshot bounds. |
| WEB-LAYOUT-02 | P1 | Window smaller than the layout (emulated large screen in a small window). | Editor takes the window size; right panel and bottom bar reachable; page never scrolls. (W-18) | **Agent**: `scripts/test_fit.py`. |
| WEB-LAYOUT-03 | P1 | DPR 1.25/1.5/2/3; click widgets by label. | Pointer hits what it targets (no offset); UI not drawn small. (`fit_canvas`) | **Agent**: L-VIEW; `click(label)` then check `state()`; also `{x,y}` clicks on snapshot coordinates. |
| WEB-LAYOUT-04 | P1 | Real Linux desktop with fractional scaling (Chrome, Firefox). | Same as -03 on real hardware. | **Owner (manual)**: the device-pixel/devicePixelRatio mismatch comes from the real compositor, not from emulation. |
| WEB-LAYOUT-05 | P1 | Real touch on iPad and an Android tablet: tap menus, drag sliders, paint, pinch-zoom, two-finger pan, long-press. | Taps hit; painting follows the finger; pinch zooms the picture, not the page; no accidental browser zoom/scroll/pull-to-refresh. | **Owner (manual)**: real multi-touch, palm rejection and browser gesture handling cannot be reproduced by emulated touch. |
| WEB-LAYOUT-06 | P2 | Emulated touch (`Input.dispatchTouchEvent`): tap File, drag a slider, single-finger paint. | Same results as mouse. | **Agent (partial)**: single-pointer emulation only; no pinch fidelity. |
| WEB-LAYOUT-07 | P2 | Apple Pencil pressure on iPad. | Strokes work (pressure used if supported, else uniform). | **Owner (manual)**: real stylus. |
| WEB-LAYOUT-08 | P2 | Rotate phone/tablet portrait↔landscape with a picture open. | Relayout; picture refits; no lost state. (UX-26) | **Agent (partial)**: L-VIEW size swap; real rotation and iOS toolbar resize need **Owner**. |
| WEB-LAYOUT-09 | P2 | iOS Safari: on-screen keyboard for Text tool and prompt bar. | Keyboard appears on tap; the field stays visible above it; typing works. | **Owner (manual)**: iOS virtual keyboard and canvas text input are device-only (and a known weak spot of canvas apps). |
| WEB-LAYOUT-10 | P3 | 360 px phone: the landing page, then Open the editor. | No horizontal scroll; landing tells phone visitors a tablet or computer suits best. (W-6, UX-21) | **Agent**. |

### 2.11 Theme and look (THEME)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-THEME-01 | P1 | View › Appearance › Theme Light/Dark/System; with OS dark and light (L-MEDIA). | Follows the choice; System follows `prefers-color-scheme` live. | **Agent**. |
| WEB-THEME-02 | P2 | Measure body and secondary text contrast in both themes. | Body ≥7:1, secondary ≥4.5:1; placeholder ~3:1. (UX-49, UX-80, UX-116) | **Agent (partial)**: sample pixels from screenshots at known text widgets; overall legibility is **Owner**. |
| WEB-THEME-03 | P2 | Look at every main screen in both themes on a real monitor and a phone. | Nothing hard to read, misaligned or clipped; looks finished. | **Owner (manual)**: visual judgment. |
| WEB-THEME-04 | P3 | Loading/stall/could-not-start pages in dark OS mode. | Readable in both. (W-16) | **Agent**: L-MEDIA + screenshot. |

### 2.12 Performance and memory (PERF)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-PERF-01 | P1 | Idle on start screen, with a picture, with an operation previewing. | ≤8 draw calls/s at rest. (W-19, UX-130) | **Agent**: in web_smoke.mjs. |
| WEB-PERF-02 | P1 | Idle with the assistant panel open, a menu open, a tooltip shown, Welcome back shown, on `?webgl` and on WebGPU. | Same ≤8/s. (W-19) | **Agent**: extend L-DRAW (WebGPU needs a `GPUQueue.submit` counter too). |
| WEB-PERF-03 | P1 | Time common operations on 12 MP and 24 MP pictures (Light, Curves, Unsharp, a look, resize). | Within ~2× desktop timings; UI shows busy; no "page unresponsive" dialog. | **Agent**: L-PERF around driver calls; long tasks logged. |
| WEB-PERF-04 | P1 | Open a 50 MP picture, apply 10 operations, watch memory. | No tab crash; wasm memory stays below ~2 GB; undo budget enforced. (UX-129) | **Agent (partial)**: headless numbers; real phone limits need **Owner**. |
| WEB-PERF-05 | P1 | On an iPhone and a mid-range Android: open a 24 MP photo, apply looks and a few ops, use undo. | Tab not killed ("A problem repeatedly occurred"); session recoverable if killed. (UX-129, UX-23) | **Owner (manual)**: iOS/Android per-tab memory kill is device-specific. |
| WEB-PERF-06 | P2 | Brush strokes and slider drags on a real mid-range laptop and a tablet. | Feels smooth (no visible lag behind the pointer). | **Owner (manual)**: perceived smoothness. Agent can measure frame times but not perception. |
| WEB-PERF-07 | P2 | CPU at rest for 10 min (laptop on battery). | Near-zero CPU; fans quiet. (W-19) | **Agent (partial)**: CDP `Performance.getMetrics` TaskDuration; real battery/fan is Owner. |
| WEB-PERF-08 | P3 | Leave the tab in background 1 h, return. | Resumes; no reload loop; session intact. | **Agent (partial)**: `Emulation.setFocusEmulationEnabled`/lifecycle; real tab discarding is Owner. |

### 2.13 Single-file build (SINGLE)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-SINGLE-01 | P1 | Open `build/pixtorium-single.html` from `file://` in Chrome. | Starts, no fetch of `.wasm`, no console errors; sample opens. | **Agent**: CDP navigate to `file://…`. |
| WEB-SINGLE-02 | P1 | Same in Firefox, Safari, Edge (double-click the file from the OS). | Starts (Chrome/Edge 80+, Firefox 113+, Safari 16.4+). | **Owner (manual)** for Safari and double-click flows; Firefox **Agent (partial)** once installed in Playwright. |
| WEB-SINGLE-03 | P2 | Open, save, clipboard, assistant from `file://`. | Open/save work; clipboard works or says the browser refuses; assistant either works or the CSP/origin limits are explained. | **Agent (partial)**: Chrome only. |
| WEB-SINGLE-04 | P2 | Old browser without `DecompressionStream` (Safari 15). | A clear "this browser is too old" message, not a blank page. | **Agent (partial)**: inject `delete window.DecompressionStream`; real Safari 15 is **Owner**. |
| WEB-SINGLE-05 | P3 | `?driver` on the single file. | `window.pixtorium` installed (query works on `file://`). | **Agent**. |

### 2.14 WebGPU subject selection (when it lands) (GPU)

| ID | P | Steps | Expected | Automation |
|---|---|---|---|---|
| WEB-GPU-01 | P2 | Today: Select subject/object and Remove background on the web. | Hidden or clearly "desktop only", never a silent no-op. (W-3, site.md table) | **Agent**. |
| WEB-GPU-02 | P2 | After first use downloads the model with progress; cancel; resume. | Progress, size stated, cancel works; cached for next visit. | **Agent**: L-NET for slow/broken downloads. |
| WEB-GPU-03 | P2 | After select subject on the sample in Chrome (WebGPU) and in `?webgl` / Firefox (no WebGPU). | WebGPU: mask matches desktop within tolerance; without WebGPU: says why, offers alternatives. | **Agent (partial)**: SwiftShader WebGPU is slow/absent; real GPU quality on Mac/Windows/Android is **Owner**. |
| WEB-GPU-04 | P3 | After on a 4 GB-RAM Android tablet. | No crash; reasonable time or a clear refusal. | **Owner (manual)**: real mobile WebGPU drivers. |

## 3. For the owner to test by hand

Ordered by risk (most likely to hurt real visitors first). Allow ~2–3 hours for
the P1 block.

**P1**
- [ ] WEB-START-07: Android tablet (Mali/Adreno, ideally the friend's), Chrome: editor starts, open and edit a photo (W-21).
- [ ] WEB-KEY-03: Chrome/Edge/Firefox on Windows: press Ctrl+N, Ctrl+W, Ctrl+T in the editor; confirm the menu route works and closing the tab keeps the session.
- [ ] WEB-KEY-02: Chrome, Firefox, Safari (Mac), Edge: Ctrl/⌘ + S, O, D, J, E, K, +, −, 0, A — editor wins or conflict noted.
- [ ] WEB-START-14: a real filtering network (Russia, or mobile data): cold load; stall message appears and the advice works.
- [ ] WEB-CLIP-06: Firefox and Safari: paste an image copied from another app; accept and refuse the browser's Paste prompt.
- [ ] WEB-LAYOUT-05: iPad Safari and Android tablet Chrome: tap menus, sliders, paint, pinch-zoom, pan; no page zoom or pull-to-refresh.
- [ ] WEB-PERF-05: iPhone Safari and a mid-range Android phone: 24 MP photo, several ops and looks, undo; tab survives or recovers.
- [ ] WEB-SAVE-04: Save/Export on Safari macOS, Firefox, iOS Safari, Android Chrome: file lands with the right name and extension.
- [ ] WEB-OPEN-08: drag a file from Finder/Explorer/Linux Files and an image from another tab onto the editor (Chrome, Firefox, Safari).
- [ ] WEB-ASSIST-03: real keys (Anthropic, OpenAI, Gemini, OpenRouter, DeepSeek) on the live site in Chrome and Safari.
- [ ] WEB-OPEN-04: Chrome, Firefox, Safari on Windows/macOS: file-type menu offers "Images"; HEIC/PSD/DNG/ORA selectable.
- [ ] WEB-LAYOUT-04: Linux with fractional scaling (e.g. 125 %), Chrome and Firefox: clicks land on target, UI not small.

**P2**
- [ ] WEB-LAYOUT-09: iOS Safari: Text tool and prompt bar raise the keyboard and stay visible.
- [ ] WEB-OPEN-11: iPhone and Android: open from the photo library, including HEIC.
- [ ] WEB-SINGLE-02: double-click `pixtorium-single.html` in Safari, Firefox, Edge.
- [ ] WEB-STORE-04 (real private modes): Safari Private, Firefox Private, Chrome Incognito: editor runs, one notice.
- [ ] WEB-PERF-06: brush and slider smoothness on a mid-range laptop and a tablet.
- [ ] WEB-THEME-03: every main screen, light and dark, on a monitor and a phone.
- [ ] WEB-KEY-04: macOS Safari and Chrome: ⌘ shortcuts, Option-click.
- [ ] WEB-KEY-06: German, French and Russian layouts: shortcuts and typing Cyrillic.
- [ ] WEB-CLIP-07: copy from Pixtorium into Slack/Docs/Paint; alpha kept where supported.
- [ ] WEB-LAYOUT-07: Apple Pencil strokes on iPad.
- [ ] WEB-LAYOUT-08: rotate an iPhone/iPad with a picture open (Safari toolbar resize).
- [ ] WEB-ASSIST-07: real Ollama/LM Studio on localhost: the CORS hint is right.
- [ ] WEB-ASSIST-08: real picture model (Gemini/OpenAI) quality and cost.
- [ ] WEB-STORE-09: Safari after a week of no visits: clean start, no error.
- [ ] WEB-GPU-03/04: Mac, Windows, Android WebGPU subject selection quality and time.

**P3**
- [ ] WEB-KEY-07: IME (Chinese/Japanese) in the prompt bar.
- [ ] WEB-SINGLE-04: Safari 15 (too old) shows a clear message.
- [ ] Samsung Internet, Yandex Browser, Brave: cold start, open, edit, save.

## 4. Gaps and suggestions

**What the harness cannot reach yet**
- **No DOM accessibility tree.** Without AccessKit on the web, Playwright's
  role/label selectors and screen readers see one canvas. All widget access
  goes through `window.pixtorium`, so only pages opened with `?driver` are
  testable by widget; production `/app/` can only be tested by pixels.
  Screen-reader support is untested and currently absent.
- **No pixel baselines.** Visual regressions (a panel drawn wrong, a
  preview off by a filter) are caught only by eye. Most "expected look" checks
  above stop at `state()` plus crude color statistics.
- **No `ui_screenshot` in the web driver.** Screenshots come from CDP, which
  works in Chromium only; Firefox/WebKit via Playwright have their own
  screenshot API but not CDP's input/permission levers.
- **WebGPU path in headless.** SwiftShader exercises WebGL; the WebGPU renderer
  is mostly untested headless (Chrome's `--enable-unsafe-webgpu` with
  SwiftShader/Dawn is slow and partial). W-19's draw-call counter counts only
  WebGL calls, so idle-redraw on WebGPU is not measured.
- **Reserved browser shortcuts, OS drag-and-drop, native pickers, permission
  prompts, real touch and IMEs** are outside any CDP-driven page.
- **Only Chromium is installed** for Playwright; Firefox and WebKit are not.
- **Main-thread work.** `platform::spawn` runs work inline on the web, so long
  operations block the page; the harness can measure long tasks but there is
  no requirement yet bounding them (browsers show "Page unresponsive" past
  ~10–30 s on big pictures).
- **Remove background on the web** is a silent no-op in the command search
  (`Entry::RemoveBackground => {}` on wasm in `src/ui/shell.rs`); worth a
  check (WEB-ASSIST-09/WEB-GPU-01) and an issue if it is reachable.
- **Single-file build** has no gate step and no requirement; storage, clipboard
  and the assistant's CSP behave differently on `file://`.

**Suggestions**
1. Extend `scripts/web_smoke.mjs` (or a sibling `web_e2e.mjs`) into a suite
   covering every **Agent** P1 case above, run by `scripts/gate.sh --web`;
   keep each case in its own browser context, as now.
2. Add the levers as small reusable helpers: L-FILE, L-DROP, L-CLIP, L-DL,
   L-STORE, L-LOSE, provider mocks (`Fetch.fulfillRequest`), and a WebGPU
   `queue.submit` counter beside the WebGL one.
3. Add a `ui_screenshot`-equivalent to `window.pixtorium` (canvas
   `toDataURL` after a frame, optional crop by ref) so non-Chromium runs get
   pictures too.
4. Install Playwright Firefox and WebKit and run the P1 Agent suite there
   nightly; treat WebKit results as an early signal for Safari.
5. Give the single-file build a requirement (W-23?) and a smoke step in the
   gate (`file://` start, open, save).
6. Make "desktop-only" visible: a test that diffs the web menu/search entries
   against the desktop and fails on any entry that does nothing on the web.
7. Keep a one-page owner checklist (section 3) per release; record device,
   OS, browser version and pass/fail, and file failures as issues with the
   case id.
