# Pixtorium

An approachable image editor for people who find Photoshop or GIMP too
much: layers, real photo adjustments, retouching and more than 150 effects,
with a modern docked interface, on Linux, macOS, Windows and in the
browser. It is **AI-native**: you can ask for an edit in your own words,
on-device models select subjects and remove objects, and any AI agent can
drive the editor through MCP.

## What it does

- **Layers**: pixel, text and adjustment layers, masks, opacity, blend modes,
  merge and flatten (Photoshop's rules, specified in Agda, see
  [`spec/`](spec/README.md)); saved as OpenRaster (`.ora`), which GIMP and
  Krita read. Photoshop files (PSD, PSB) open with their layers, masks,
  vector shapes, groups, clipping, adjustment layers, gradient and pattern
  fills, and layer styles (each effect as an editable layer); what is
  approximated is named when the file opens.
- **Looks**: one-click styles (Cinematic, Faded film, Noir, Golden hour …)
  shown on your picture in the Gallery, at any strength or as adjustment
  layers; save your own adjustment layers as a look.
- **Text**: the Text tool (T) places text as a layer that stays editable
  (click it again, or double-click it in Layers): font, size, color,
  alignment; painting on it turns it into pixels, as in Photoshop.
- **Move tool** (V): drag the active layer, or nudge it with the arrow
  keys (Shift: 10 pixels); text layers stay editable. Its handles scale
  (drag a corner) and turn (drag just outside a corner), Enter applies; with
  a selection it moves and scales the selected part.
- **Shape tool** (U): rectangles, rounded rectangles, ellipses, lines and
  arrows, with or without a fill.
- **A toolbox that fits**: related tools share a slot (selection, painting,
  drawing, picking); a slot shows the tool you used last, and the corner
  mark or a right click opens the rest. Pressing a tool's key again moves to
  the next tool of its group.
- **Eight languages**: the interface is in English, Spanish, Russian,
  French, German, Italian, Arabic (right to left), Simplified Chinese and
  Japanese. Choose one in the welcome or View › Language; the web editor
  opens in the language of the page you came from.
- **Photo adjustments** in a floating-point, linear-light pipeline: Light
  (exposure, contrast, highlights, shadows, whites, blacks, with guided
  filter tone mapping), Levels and Curves on the histogram, Clarity, Dehaze, White
  balance (auto, a neutral color, temperature/tint), Vibrance, Black &
  white with per-color filters, Color grading (split toning, fade),
  Color balance, Channel mixer, Selective color, Gradient map, Color
  lookup (.cube), Threshold, Vignette, Dodge and burn (also as a brush
  effect), Auto enhance, Invert. Photoshop curves files (`.acv`) load into
  the Curves panel, or as curves layers through an agent.
- **Fix and retouch**: Crop and straighten (C; Straighten can find the tilt
  from the horizon and straight edges itself), Spot healing (J), Red eye,
  Perspective (keystone sliders or four corners).
- **Effects**: filters, painterly effects (Pastel and Crayons among them,
  which you can also paint with the Brush), distortions (Rain, with
  streams running down a flooded pane, and Frosted window), textures,
  "accidents" and more, each with a live preview, a blend mode and
  opacity, through the selection's soft edge.
- **On this computer, no account**: models run on your own computer and
  are downloaded once, when first used.
  - *Select*: Select subject, the Object selection tool (O) with SAM 2.1,
    **By words** ("the person on the left", "all the windows": Florence-2
    finds, SAM 2.1 outlines), **Person** (hair, skin, clothes,
    accessories), **All text**, Select sky (by its smooth blue or bright
    look, no model).
  - *Retouch*: Remove background (as a layer mask), Remove object, **Remove
    text** (captions, dates, watermarks), **Beauty** and **Reshape face**,
    **Colorize (AI)** for black-and-white photos, **Scan document**
    (a photographed page flattened), Denoise (AI), Enlarge (AI), Lens blur
    (depth of field from the scene's depth; click to focus).
    **Line drawing (AI)** turns a photo into a pen drawing (Effects › Paper art).
  - *Vectors*: **Vectorize** traces a picture into smooth shapes (it runs in
    the browser too) and File › Export writes them as SVG.
  - The assistant and agents can find, read and describe what is in a
    picture (`find`, `read_text`, `describe`), so even a model that cannot
    see pictures edits "the man on the left".
- **Ask in words**: the prompt bar under the picture. The assistant edits
  with the same tools you have; every step is in History and can be
  undone. By default it is Ollama's Gemma when Ollama runs here, else
  Qwen3-VL 4B running on this computer (through a bundled llama.cpp); or any
  OpenAI-compatible server (Ollama, LM Studio, llama.cpp), or a hosted
  model with your own key: Anthropic (Claude), OpenAI, Google Gemini,
  OpenRouter, DeepSeek, Qwen, Kimi or GLM. Add or replace things with a
  picture model: the one built in (FLUX.2 klein, Apache-2.0, a download of
  about 5 GB that runs on this computer, on a graphics card of 4 GB and up
  or, slowly, on the processor), Google Gemini or OpenAI with your key, or a
  server on this computer. The welcome looks at your computer and offers
  what suits it, with sizes and what each part is for; the assistant and
  the picture model take turns on the graphics memory, and Settings lists
  the models on this computer and what they hold.
- **For agents**: Pixtorium is an MCP server. `pixtorium-mcp` edits files
  headless over stdio; the desktop app, with Agents › Let AI agents edit
  (MCP),
  serves the open images at `http://127.0.0.1:8737/mcp`, so an agent works
  on what you see.
- **Selections**: rectangle, ellipse, polygon, freehand, magic wand, Select
  subject, sky and object; Modify (expand, contract, smooth, border), Color
  Range, and saved selections you can load again.
- **Formats**: PNG, JPEG, WebP (lossy or lossless), AVIF, TIFF (compressed,
  palette files open), BMP, GIF (animated from layers), TARGA, PCX, OpenEXR,
  EPS (write), OpenRaster and Photoshop PSD/PSB, iPhone HEIC, SVG drawings
  and PDF pages (drawn as pictures; every page of a PDF opens), and camera
  RAW from Canon (CR2, CR3), Nikon, Sony, Panasonic, Olympus, Fujifilm (RAF)
  and Adobe DNG, as 16-bit pictures (read); transparency kept in PNG, WebP
  and TIFF; a photo's details (camera, copyright, and where it was taken,
  which can be left out apart from the rest) kept in JPEG, PNG and WebP;
  File › Export with presets for the web, email and print, Fit to size (the
  best quality under a number of KB), a preview of the copy, and Save all as
  PDF.
- **HDR photos**: Ultra HDR JPEG and HDR AVIF open with their light above
  white, can be graded there, merged from exposures, tone mapped, and saved
  again as Ultra HDR JPEG, gain-map AVIF, HDR AVIF or OpenEXR.
- **Jobs people ask for**: Passport photo (US, EU and others, with a print
  sheet of copies and a file size limit), Check for a store (Amazon, eBay,
  Etsy, Shopify main-image rules, with a fixed copy), layouts in your brand
  (sale banner, product card, social post, flyer, invitation, thumbnail,
  story), Resize design for another size, Export for platforms, Batch
  convert for whole folders (sizes, KB limits, numbering, macros), Redact for
  faces and text, Snapshots of the layers, and alt text suggested on this
  computer.

## Install it

Installers for Windows, macOS and Linux, and the commands for apt, dnf,
Arch (AUR) and Homebrew, are at https://pixtorium.com/download/. On macOS
with Homebrew: `brew install --cask gazillion101/tap/pixtorium`.

## Run it

Build with [Rust](https://rustup.rs) 1.94 or newer:

```
cargo run --release -- [image files…]
```

The web version builds with [trunk](https://trunkrs.dev)
(`rustup target add wasm32-unknown-unknown`, `cargo install trunk`, then
`trunk serve`). The browser runs the editor and the assistant (with your
own key, or a model server on this computer if the browser lets the page
reach it), Generative fill and the picture models; the on-device models
(Select subject, Remove background, Object selection, Remove object, Lens
blur, Enlarge (AI)), Select sky, Refine edge, batch processing and the MCP
server for agents are desktop-only.

### The assistant's model

The default is the built-in model: open the Assistant panel (the ✨ tab)
and download Qwen3-VL 4B (about 3 GB, once). It runs in llama.cpp's
`llama-server`, which release packages ship next to Pixtorium; for a
development build, unpack a [llama.cpp release](https://github.com/ggml-org/llama.cpp/releases)
into the data folder's `llama/` (`~/.local/share/pixtorium/llama`,
`~/Library/Application Support/Pixtorium/llama`,
`%LOCALAPPDATA%\Pixtorium\llama`) or put it on the PATH. Or choose Ollama,
any OpenAI-compatible server, or a hosted provider with your API key
(Anthropic, OpenAI, Google Gemini, OpenRouter, DeepSeek, Qwen, Kimi, GLM)
in the panel's settings.

### Agents (MCP)

Headless, for files:

```json
{"mcpServers": {"pixtorium": {"command": "pixtorium-mcp"}}}
```

Live, in the app (Agents › Let AI agents edit (MCP)): point the agent at
`http://127.0.0.1:8737/mcp` (Streamable HTTP; local connections only;
requests from web pages are refused).

Tools: list_operations, apply, select (shapes, color, sky, subject, object),
layers and layer, looks, lesson, macro, open/new/save/close images,
list_images, view_image, pick_color, image_info, undo/redo, split_channels,
generate_material and generate_place (for an agent with its own picture
model) and, in the app, show_panel (open an operation for the user to
fine-tune, or pick a tool for them).

## Develop

```
cargo test                      # unit, end-to-end and robustness tests
make spec-check                 # conformance to the Agda spec (needs Nix)
```

- **Unit tests** cover the algorithms, compositing, formats and the
  assistant's loop (with a scripted model).
- **End-to-end tests** (`tests/e2e_app.rs`, `tests/e2e_mcp.rs`) drive the
  real window headless with egui_kittest (keys, clicks, drags) and the real
  MCP servers, including the prompt bar against a mock model.
- **Robustness tests** run every operation at its parameter extremes on
  odd sizes, and feed hostile files and paths.
- **Model tests** (`tests/ai_models.rs`) run the vision models on synthetic
  scenes when they are downloaded (`PIXTORIUM_REQUIRE_MODELS=1` insists).
- **Spec conformance**: `spec/` holds the rules for selections, history,
  the operation panel and layers in Agda; a compiled oracle checks the
  editor against them with property tests (`PIXTORIUM_REQUIRE_ORACLE=1`).

### GUI testing with an AI agent

Like Playwright or Chrome DevTools for a web app: run

```
pixtorium --driver 8790 [image]
```

and the app serves, besides its editing tools, a GUI driver at
`http://127.0.0.1:8790/mcp`: `ui_snapshot` (the window's accessibility tree,
with a ref per widget), `ui_click`, `ui_type`, `ui_press`, `ui_drag`,
`ui_scroll`, `ui_screenshot` (the rendered frame), `ui_wait_for` and
`ui_state`. Input goes straight into the app, so it works the same on
Linux, macOS and Windows, and actions wait until the app is idle.
`ui_click`, `ui_press`, `ui_drag` and `ui_scroll` take `modifiers` (such as
`shift` or `ctrl+shift`), held down for the whole action. The
repo's `.mcp.json` connects Claude Code to it; ask it to try a flow, and
turn what it finds into an end-to-end test. The driver is off unless the
flag (or `PIXTORIUM_DRIVER=port`) is given.

Ad hoc checks: `scripts/adhoc.py` starts the app with the driver on a
scratch port and settings, and clicks, types, waits and takes screenshots
from the shell;
`examples/ask.rs` runs a prompt against a real model, headless;
`examples/develop_sheet.rs`, `try_ai.rs`, `try_upscale.rs` and the bench
examples render and time things.

## Translating

The interface text is in `locales/` (gettext `.po` files, one per language).
After adding or changing text in the code, run `python3
scripts/i18n_extract.py` to refresh them; `python3 scripts/i18n_batch.py
status` shows what is untranslated, and `locales/glossary/` holds each
language's terms. Set `PIXTORIUM_LANG=es` (a tag) to start the desktop app
in a language. The site's text is in `site/i18n/` (one JSON file per
language, checked by `python3 scripts/site_i18n.py check`).

## License

Apache-2.0: © 2026 Igor Plotnikov (see [LICENSE](LICENSE)). The name
"Pixtorium" and its logo are not licensed with the code.
Third-party notices are in [NOTICE](NOTICE).
Bug reports and ideas are welcome in the issues; individual help and the
signed installers are paid.
Models are downloaded from their publishers and keep their own licenses:
BiRefNet (MIT), SAM 2.1 tiny (Apache-2.0), Florence-2 (MIT), MediaPipe Selfie Multiclass (Apache-2.0), DDColor (Apache-2.0), PP-OCRv4 (Apache-2.0), UVDoc (MIT), LaMa
(Apache-2.0), MI-GAN (MIT), Depth Anything V2 small (Apache-2.0), Real-ESRGAN (BSD-3-Clause), Informative Drawings (MIT), the painting styles (our own networks, trained on public-domain pictures), FBCNN (Apache-2.0), NAFNet (MIT),
MediaPipe's BlazeFace and face landmarks (Apache-2.0), Qwen3-VL (Apache-2.0).

© 2026 Igor Plotnikov
