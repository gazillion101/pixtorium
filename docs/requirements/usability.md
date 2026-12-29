# Usability pass (ad hoc testing, 2026-10-09 to 10)

Status: **done for this pass** (UX-1 to UX-29 done). Each item below came from using the editor as a
newcomer would; the finding, the requirement it gives, and how it is
checked (e2e test unless said).

## Keyboard

- **UX-1 Clipboard shortcuts work.** Ctrl+C (⌘C) copies the selection (or
  the whole image) as a picture, Ctrl+V (⌘V) opens Paste, on every platform
  and with a real keyboard. Finding: egui turns Ctrl+C/X/V into `Copy`,
  `Cut` and `Paste(text)` events and drops the key press, so shortcuts
  written as key presses never fire; only the Edit menu worked. An
  image-only clipboard produces no `Paste` event at all, so the release of
  V with the command key still held also counts. While a text field has the
  keyboard (the prompt bar, a dialog's text) the keys edit that text
  instead. Tests inject the events egui really produces. Checked with real
  keystrokes sent to a scratch window: Ctrl+C puts a PNG on the clipboard,
  Ctrl+V opens Paste.
  The press of V is swallowed, so a V release with no press before it is
  the sign of Ctrl+V (Ctrl may already be up at that moment).
- **UX-2 Copy says so.** After a copy, the status bar says "Copied W × H to
  the clipboard" for a few seconds, in the normal text color (messages in
  red are for problems only).

## Pasting

- **UX-3 Paste pastes.** Ctrl+V and Edit › Paste put the clipboard's picture
  on the image at once, ready to drag into place (Apply or double-click to
  accept), instead of first showing an options panel about transparent
  colors, which newcomers don't expect. The transparency choices (make black
  or white transparent, with a tolerance) are in Edit › Paste with
  options…. With no image open, Paste makes a new image of the picture.
  Applied, the pasted picture goes on a new layer above the active one,
  as in Photoshop (L-10), not into the active layer; Paste from file
  too. (The owner, 2026-10-18: paste makes a new layer.)
  Finding: Ctrl+V opened a panel headed "Paste: how the pasted picture is
  combined with the image".

## Not losing work

- **UX-4 Closing asks first.** Closing an image that has unsaved changes
  (the × on its tab) asks "Save changes to NAME?" with Save, Don't save
  and Cancel; Save saves (when that needs a file name the image stays open
  until saved), Don't save closes it, Cancel and Esc keep it. An image
  without changes closes at once. Finding: × discarded a modified image
  immediately, with no prompt and no way back.

## Accessibility

- **UX-5 Icon-only controls have names.** Every control that is only an
  icon (the tools, Deselect, the layer buttons and eye, the panel's close
  and pin) has an accessible name that says what it does, with the shortcut
  for tools ("Rectangle (M)"), so screen readers and assistive tools can
  use it. Finding: the accessibility tree listed them as nameless buttons.
  Also: the Assistant tab's "New conversation" and "Model settings",
  and the second view's "Zoom in", "Zoom out" and "Close the second view".

## Wording

- **UX-6 Descriptions read as words.** The text under an operation's title
  is for people: names meant for agents (`golden_hour`, `from_x`) show as
  words ("golden hour", "from x"). Finding: the Look panel listed
  "vivid, golden_hour, cool_morning, faded_film".

## The brush

- **UX-7 The brush has a usable size.** The Brush's size is a slider from 1
  to 500 pixels (logarithmic), not a list that stops at 11 pixels (right for
  a 640 × 480 picture, nothing on a 12-megapixel photo). Until the user
  picks one, the size suits the image (about a thirtieth of its shorter
  side) and follows it from one image to the next; a chosen size is kept in
  the settings. `[` and `]` step it: by one below 8 pixels, by a quarter
  above. The brush outline on the canvas shows the size. Finding: on a
  3840 × 2560 photo the largest brush was 11 pixels, about 2 pixels on
  screen at the fitted zoom.

## Menus that seem to do nothing

- **UX-8 An operation shows itself.** Choosing an operation (from a menu,
  the search, the gallery or the assistant) brings the Operation tab to
  the front and shows the panel, whichever tab was up (History, Layers,
  Gallery, Assistant). Finding: with the Assistant tab showing, Image ›
  Size… opened the operation in the background and nothing visible
  happened.

## Apply

- **UX-9 Apply visibly applies.** The operation panel closes after Apply
  (the pin, off by default, keeps it open for applying again), the status
  bar says "Applied NAME" for a few seconds, and History has the step.
  Finding: with the pin on by default the panel stayed open after Apply,
  its banner still said "Preview … Apply or Cancel", and the preview was
  drawn again on top of the applied result (looking double-strength), so
  people pressed Apply twice. spec/Panel.agda takes the pin as a parameter,
  so only the default changes.

## Menus

- **UX-10 The best starting points come first.** In Adjust, Auto enhance,
  Light, White balance, Vibrance / saturation, Black & white and Look come
  first, then Levels, Curves and Hue / saturation, then the rest in groups
  (UX-198). In Filters,
  Blur, Unsharp mask and Reduce noise come before the other filters.
  "Brightness / contrast (TV)" is "(basic)": TV means nothing to
  newcomers. Finding: Adjust was 23 items in no useful order, with Auto
  enhance last. **UX-78:** the two brightness commands say how they
  differ: Light keeps its UX-66 opening and adds that, unlike
  Brightness / contrast, it works like a camera and keeps highlights and
  shadows; Brightness / contrast is "three
  simple sliders … the same over the whole picture", and points to Light
  for photos. Neither says "like a TV set".

## First run

- **UX-11 Nothing open says where to begin.** With no image open the
  window shows "Open a picture to start" with buttons Open a picture…,
  New image… and (desktop) Paste, the five most recent files, and the note
  that files can be dropped on the window. Finding: the empty window was
  one line of gray text; on the web, where Ctrl+O and dropping are less
  familiar, there was nothing to click.
- **UX-12 The shortcuts are listed.** Help › Keyboard shortcuts… shows the
  tool letters and the commands' shortcuts in one window (Esc closes it):
  every tool's letter (the list follows the toolbox), Ctrl+\\ for the
  second view, and combinations written one way, "Ctrl+Shift+…".
  Finding: Help held only About; the shortcuts could be learned only from
  tooltips and menus.

## Robustness

- **UX-13 A full graphics card does not freeze the editor.** When the GPU
  has no memory left for drawing (egui-wgpu panics, leaving a window that
  is on screen but dead), Pixtorium restarts itself drawing in software
  (a CPU adapter), says so in the status bar, and offers the open images
  back (they are kept every couple of seconds), each once and marked as
  changed only if it was (ST-2). `PIXTORIUM_SOFTWARE=1`
  starts in software on purpose. Finding: on a machine whose GPU was
  22 of 24 GiB used by local AI models, the window froze (no clicks) with
  "Failed to create staging buffer for index data".

## Text

- **UX-14 New text is a readable size.** Until the user picks a size, new
  text is about a twentieth of the image's shorter side (a 3840 × 2560
  photo gets 128 px, not a 48 px speck); a chosen size is remembered and
  kept in the settings.
- **UX-15 The Text window is ready to type.** It opens with the words
  selected and the keyboard in the field, so typing replaces them.

## View

- **UX-16 Undoing a crop refits the picture.** Undo and Redo that change
  the picture's size (a crop, a resize) fit it to the window again.
  Finding: after undoing a crop the picture overflowed the window at the
  cropped picture's zoom, with a scrollbar.
  Undo brings the picture back exactly as it was before the change of
  size, also on a single layer that was moved (so has transparent areas):
  a change of size on one layer is kept and undone like one on several,
  the whole layer with its transparency (Move, Crop, Undo left the
  layer as garbage streaks; the crop also dropped the moved layer's
  transparency).
- **UX-17 A big picture does not crash the display.** A picture with a
  side beyond what the graphics card (or the browser's WebGL) can hold as
  a texture is shown through a reduced copy of itself instead of making
  egui panic. Finding: a 3000 × 2000 picture panicked ("Texture has size
  3000x2000, but the maximum texture side is 2048") where the limit was
  2048; phones and older browsers have such limits.

## Files

- **UX-18 Bad files are explained.** A file that cannot be opened is named
  (not its whole path) with a reason in plain words, and when several fail
  together (several dropped, or given on the command line) all are listed,
  not just the last. A JPEG or PNG that stops before its end (an
  interrupted download) opens with what could be read and says it is
  incomplete, instead of showing a partly gray picture with no word.
  Finding: opening three bad files kept only the last error, with a raw
  path and decoder text; a truncated JPEG opened silently as a gray block.
  One file is said in the singular ("Can't open zero.jpg: the file is
  empty."), never with the decoder's own text, and a picture's note
  (incomplete) stays in front of a failure that follows it in the same
  batch.
- **UX-19 Back where it was saved means unchanged.** The image counts as
  changed (the * on its tab, the Save changes? question on closing) only
  while it differs from what was last loaded or saved: undoing every step
  clears it, redoing sets it again, and a new step taken after undoing past
  the saved state keeps it changed for good. Finding: after undoing
  everything the tab still said "photo.jpg *". Choosing which layer is
  active is not a change (as in Photoshop; it is no History step either),
  so it leaves the image unchanged; showing or hiding a layer changes what
  is saved, so it counts (clicking another layer put a * on the tab
  with History empty).
- **UX-20 One name, one thing.** Image › Move (copy the selected area and
  drag the copy into place, which leaves the original) is \"Duplicate area\",
  not \"Move\", which is the Move tool's name (V). Finding: two different
  things were called Move.

## Phones

- **UX-21 The menus are reachable on a phone.** When the window is narrower
  than 700 points the menus fold into one \"☰ Menu\" with the same menus
  inside, and the landing page tells phone visitors the editor suits a
  tablet or computer best. Finding: at 390 points wide the menu bar was cut
  off after Enhance, so Effects, View and Help could not be reached.
- **UX-22 The healing tool suits the image too.** As the brush (UX-7): until
  the user picks a size, the Spot healing tool's size is about a sixtieth of
  the image's shorter side (43 px on a 3840 × 2560 photo, where it was 24).

## The web page stopping

- **UX-23 A web page that stops starts again.** When the browser drops the
  page's WebGL drawing context (graphics memory pressure), the page
  reloads itself (at most three times a minute) and the open images come
  back through the Welcome back offer; when the app hits a fatal error, a
  banner says so with a Reload button. Finding: in a long test session the
  console showed \"WebGL: CONTEXT_LOST_WEBGL\" and later \"RuntimeError:
  unreachable\", leaving a dead page. Served from the site's own origin
  (no inline script, so the Content-Security-Policy stays strict).

## Footguns

- **UX-24 Undo cannot be switched off.** The Edit › Undo
  history checkbox, which turned undo off to save memory, is gone, and a
  settings file that holds it is ignored (undo stays on; the amount kept is
  bounded by memory as before). Finding: an unexplained checkbox in Edit
  that silently disabled the safety net.

## Trying it

- **UX-25 There is something to try.** The welcome screen has a Try a sample
  button that opens a bundled public-domain photo (a mountain lake by
  Jevonin1, CC0), so a visitor with no picture at hand can see the editor
  work. Finding: on the web a first-time visitor with no file ready could
  only make a blank white image.

- **UX-230 Each command once, in its own group.** The menus
  keep Pixtorium's own grouping and names (the audit's groups in
  commands-audit.md), not Photoshop's; within File, Edit, Select, Image,
  Adjust, Fill, Filters, Enhance and Effects no command name appears
  twice. The effects Hand drawing, Pixelate, Faceted glass and
  Scatter are in Effects › Stylize, Filters keeps Minimum, Maximum,
  Cleaning background, Contour outlining and Emboss; Dust & scratches is
  in Enhance with the other dust and scratch tools; Posterize is in
  Effects › Artistic › Flat color, after the artists' styles. Fill ›
  Fluctuated color is the textured fill's Fluctuated, so the textured
  fill lists only its other patterns; Adjust › Tone › Auto levels is the
  one-click Auto levels, Smart tune's own stays in its dialog. Equalize
  is "Equalization" everywhere. Layer › New filter layer
  groups the effects as the menus do (Reflections in Distort, Emboss
  and Cleaning background in Filters). The texture's eroded stone is
  Slate (UX-234), so Fill's Eroded is the only one.

- **UX-237 Red eye removal.** Enhance's red-eye command is called "Red
  eye removal" (it was "Red eye": the name of the problem, not of what the
  command does); the search still finds it by "red eye".

- **UX-236 Triangulate, and SVG.** Effects › Stylize › Triangulate (next
  to Crystallize, which stays) turns the picture into triangles whose sides
  follow its edges, as the owner's img2swg does: Canny edges traced,
  smoothed and resampled, with a collar of points on both sides so no
  triangle straddles an edge; the rest placed by Poisson-disk sampling,
  dense where the gradient is strong and sparse where the picture is
  plain; a border ring; Delaunay. Each triangle is its mean color (Shading:
  Flat) or blended between its corners' colors (Smooth). Detail (1 to 100,
  50: img2swg's sizes on a 1200-pixel picture, scaled to the picture's
  size) and Edges (0 to 100, 50: its Canny thresholds) set how fine and how
  many edges; a seed. File › Export offers "SVG, as triangles": the
  triangles as vectors (each grown half a pixel, so no seams show; Smooth
  as gradients), Triangulate's first settings; written only, not read.

- **UX-235 Cutout frames the picture.** With nothing selected, Cutout
  (UX-205) makes a 3D frame, not a hole the size of the picture: a rim
  Frame % of the picture's short side wide (1 to 30, 7 to start) in the
  frame's color (paper, 246 243 236, to start) surrounds the picture, which
  shows through the cut-out with the rim's shadow falling into it as
  UX-205 says; a picture too small for a rim is all hole. In a frame,
  Shift and Blur are for a picture 400 pixels on its short side and grow
  in proportion on a larger one, so the frame looks the same at any size. Interior starts
  as Keep (the picture stays), so Cutout never blanks the picture. With a
  selection, nothing changes.

- **UX-234 Slate.** Effects › Texture's eroded-stone surface is called
  Slate; the old option name `eroded` still works for macros and agents.
  Fill's Eroded pattern keeps its name. Slate's Size (25 to 400 %) makes the grain finer or
  coarser all the way: from 100 % up the texture is enlarged, so it never turns
  into fine noise.

- **UX-233 Gouache.** Effects › Artistic › Gouache (formerly
  Automatic brush; `automatic_brush` still resolves to it) repaints the picture in gouache without running paint over its
  edges: the edge-respecting paint of UX-232, its tones gathered into flat
  areas that meet softly, opaque and matte (no relief, no gloss), a little
  chalky (gouache's white body: slightly lighter, slightly less
  saturated), strokes along the shapes showing in the color, and a faint
  paper grain. Settings: size (brush radius in pixels, 0 from the
  picture's size), strokes and flatness (0..100 %), seed. The older
  dab settings are left out with a note, so old macros still run.
- **UX-417 Soft paint.** Effects › Paint & ink › Soft paint, after
  Gouache (owner, 2026-11-18, from a friend's examples; Gouache stays as it
  is: opaque matte gouache is its own look, and macros, looks and the
  assistant name it): the picture repainted as a soft digital painting.
  The edge-respecting paint of UX-232 in larger patches; inside a patch
  the paint blended smoothly (no flat bands, no poster steps), while the
  picture's edges stay crisp (Smoothness); faint strokes along the shapes,
  soft, with no relief, no gloss, no chalk and no paper grain (Strokes); a
  light haze over it, the darkest tones lifted a little and the colors a
  little quieter, the lights softly glowing (Haze). Settings: Size (brush
  radius in pixels, 0 from the picture's size), Smoothness, Strokes and
  Haze (0 to 100; 70, 35 and 40, chosen over six varied photos), a seed. The search finds it by "soft
  paint", "digital painting" and "painterly". Not in the spec: an effect's
  look, not a rule of the editor.

- **UX-232 Oil paint respects the edges.** Effects › Artistic › Oil paint
  repaints the picture in oil without running paint over its edges: the
  paint is flattened into patches that stretch along the picture's local
  direction and stop at edges (an anisotropic Kuwahara filter), bristle
  streaks follow the same direction, and the paint is raised and lit from
  the upper left. Settings: size (brush radius in pixels, 0 from the
  picture's size), bristles and relief (0..100 %), seed. The older
  dab settings (step, random, angle, aspect, edge, brush, auto angle) are
  left out with a note, so old macros still run.

- **UX-231 Fractured, not Factured.** Fill › Fill with textured color's
  random-grain pattern is called Fractured ("Factured"
  was a typo); the old option name still works for macros and agents.

- **UX-229 Sample pictures.** File › Open a sample offers seven photos to
  try the editor on: the mountain lake of UX-25 (still opened at once by
  "Try a sample", as "Sample photo"), two studio portraits, a group of
  people around a fire, a painted Bavarian house, Notre-Dame at night, and
  Shanghai at night (HDR) (owner, 2026-10-31: "we want something
  stunning"): the Bund's skyline from Poly Haven's CC0 HDR panorama made of
  bracketed exposures, a 1620 × 1080 view cut out by
  `scripts/hdr_view.py` and saved as an Ultra HDR JPEG by
  `examples/hdr_sample.rs`, so on an HDR screen its lights shine up to
  32 times brighter than white (UX-324, desktop and browser), and on an
  ordinary screen it is a night photo with soft highlights.
  Each item's tooltip says where the photo is from (CC0 from Wikimedia
  Commons, or the author's own); a sample opens unmodified under its
  title.
- **UX-269 The sample button takes turns (owner, 2026-10-25: "can we
  rotate samples for the welcome screen button?").** The start screen's
  "Try a sample" (and the welcome's "Open the sample photo") opens the
  samples of UX-229 one after another, round to the first, so a person who
  tries it again sees a different photo; the first time is the mountain
  lake, still named "Sample photo". Which comes next is kept between runs
  (`[ONBOARDING] SAMPLE`), so a new launch goes on from where it was. The
  button's tooltip says which photo is next. File › Open a sample still
  opens the one picked, and does not move the turn.

- **UX-26 A fitted picture stays fitted.** Until the user zooms, the picture
  is fitted to the room it has: when that changes (the second view or the
  panel opens or closes, the window is resized) it is fitted again. View ›
  Fit in window fits it and resumes. Finding: opening the second view left
  the main picture cut off at the edge.
- **UX-27 The saved name shows its format.** In the browser's Save As the
  suggested name carries its extension (\"Sample photo.png\") so the format
  is visible before downloading. Finding: the field said \"Sample photo\"
  and the download came out as PNG without saying so. The browser saves a
  layered picture as the desktop does: a name Pixtorium cannot write
  (a Photoshop file) is suggested as OpenRaster (.ora, layers kept) when
  there are several layers, else PNG; Save (Ctrl+S) with such a name asks
  for one rather than adding .png; and a layered picture saved to a flat
  format says \"Saved the visible result, flattened; save as .ora to keep
  the layers.\" Finding: a PSD downloaded as name.psd.png, flattened, with
  no word.
- **UX-372 Save never flattens a picture without asking.** Save (Ctrl+S)
  writes a picture back to the JPEG, PNG or other flat file it came from
  only when that file keeps all of it: one layer of pixels, with no mask,
  editable text or styles (a retouched photo is saved where it was, as
  before). When there is more (layers, adjustment layers, a mask, text,
  styles), Save opens Save As with the name as OpenRaster (`trip.jpg` →
  `trip.ora`), Pixtorium's own file, which keeps all of it; an .ora file
  is saved in place. A flat copy is File › Export, which leaves the picture
  as it is; choosing a flat name in Save As still flattens, and says so
  (UX-27). The browser does the same. Finding: a photo with an added layer,
  saved with Ctrl+S, was overwritten flattened, and its layers were gone
  when it was opened again; the message saying so came after.

## Waiting

- **UX-28 No time wasted on a splash.** The logo window at start-up lasts
  1.2 seconds on the desktop (it was 2.5) and is not shown on the web, where
  the page already said what is loading. Finding: a click in the first
  2.5 seconds only closed the splash, so people clicked twice.

## Closing and the eyedropper

- **UX-29 File › Close.** File has Close (Ctrl+W on the desktop), which
  closes the active picture and asks first when it has changes (UX-4); on
  the web Ctrl+W is the browser's, so there is the menu item only. The
  eyedropper's readout reads \"R 4  G 8  B 0\", not \"4 8 0\".

## Second round (tracked as GitHub issues)

Open findings now live in GitHub issues (gazillion101/pixtorium); each is
closed by the commit that fixes it. UX-30..UX-40 are done (all eleven
issues closed).

- **UX-30 Feedback.** Help › Send feedback… opens a new issue on the
  public repository (github.com/gazillion101/pixtorium/issues) with the
  version and system in the body; the site links the same page (owner,
  2026-12-28; before that a mail address).
- **UX-31 Menus.** Sharpening is in one place: Enhance › Smartsharp
  is gone from the menus (the Unsharp mask panel has presets; Smartsharp
  stays in the palette and for agents); Demoire, Custom filter and Heal
  spots have a one-line hint on hover; Magic wand options is not in Select
  (the tool's bar shows them).
- **UX-32 Steady layout.** The options bar has the same height for
  every tool, so the picture does not move when the tool changes.
- **UX-33 Look.** The Look panel shows one strength (the Look's own);
  the Blend row is hidden for it.
- **UX-34 Eyedropper.** The options bar has Sample: 1 pixel, 3 × 3
  average, 5 × 5 average; the picked color is the average, each pixel
  counted by how opaque it is. On a fully transparent spot the color stays
  and the status bar says "That spot is transparent: it has no color to
  pick." The status bar's pixel readout says "transparent" for such a
  pixel, and adds its opacity (A50%) for a partly transparent one.
- **UX-35 Cancel.** A long job shows Cancel beside its spinner; the
  result is thrown away and nothing is recorded in History.
- **UX-36 Text.** The text shows on the picture while its window is
  open, at the position, size, color and alignment chosen; a new text's
  color is black or white, whichever contrasts with the picture around the
  click, until a color is chosen.
- **UX-37 Masks.** A layer's mask shows as a thumbnail beside its
  picture's; clicking either chooses what painting, filling and filters
  change; painting black hides and white reveals; the mask can be viewed
  alone (Alt-click its thumbnail). The icon is explained on hover.
- **UX-38 Web pictures.** In the browser, Copy puts the picture on the
  clipboard (async Clipboard API) and pasting a picture (Ctrl+V or Edit ›
  Paste) places it; where the browser forbids it the message says so.
- **UX-39 Phones.** Below 700 points the panel is an overlay sheet
  over the picture, opened by a button, not a column. Its Apply and Cancel
  are always within the screen, left-aligned after Reset, and the preview
  row wraps instead of widening the sheet (on a 390-point phone Apply
  sat past the screen's edge and was reachable only by scrolling sideways).
- **UX-40 Web assistant.** The assistant works in the browser with the
  user's own Anthropic or OpenAI key (kept in localStorage, sent only to
  the chosen provider; storage.md ST-9).
- **UX-41 Modern looks.** The Looks gallery has one-click styles of the
  kind people expect from photo apps, with a strength slider each: film
  (Portra, Polaroid, Chrome, Bleach bypass), mood (Moody, Blue hour,
  Sunset glow, Neon night), clean (Bright & airy, Pastel, Fresh, Summer,
  Rose gold) and phone-style tones (Dramatic, Dramatic cool, Mono). Each
  is made only of develop adjustments, so it is editable as layers and
  works in the browser. Done.
- **UX-42 Grain, glow, halation, done.** Three develop adjustments (so they
  work as adjustment layers, inside looks, with a selection, and in the
  browser), then looks that use them.
  - *Film grain* (`grain`): amount, size, roughness (soft clumps to fine
    speckle), color (0 = monochrome), seed. Strongest in the midtones, least
    in deep shadows and highlights; added in perceptual (sRGB) values so it
    looks like film, not sensor noise. Deterministic: the same picture,
    settings and seed give the same grain, and it depends on the pixel's
    place in the whole picture (not on the selection or preview), so
    previews match the result. Its size scales with the picture, so a
    phone photo and a scan look alike at one setting.
  - *Glow* (`glow`): the bright parts bleed soft light into their
    surroundings, like a diffusion filter or a bloom. Amount, spread
    (relative to the picture), threshold (how bright is "bright").
  - *Halation* (`halation`): the same, but the light is tinted (default
    red-orange) and spreads wider, like light scattering back through film.
    Amount, spread, threshold, color.
  - All three: amount 0 changes nothing; only the selection changes; a
    uniformly dark picture gets no glow or halation.
  - New looks: Cinestill (halation and grain), Disposable (flash, grain,
    warm cast), Y2K flash, Dream glow; grain and glow also go into Portra,
    Polaroid, Dreamy and Neon night.
- **UX-43 Providers, done.** The assistant offers, besides Anthropic and
  OpenAI: Google Gemini, OpenRouter (one key, many inexpensive models),
  and the Chinese DeepSeek, Qwen (Alibaba), Kimi (Moonshot) and GLM
  (Z.ai). All but Anthropic speak the OpenAI protocol, so a provider is a
  table row: name, API root, where to get a key. Each provider keeps its
  own key and model: switching never sends one provider's key to another
  (ST-9). On the desktop, "Custom endpoint" takes any OpenAI-compatible API
  root (with an optional key) and Ollama and the built-in model stay. In
  the browser the list is fixed to the presets, because the page's
  security policy names the hosts it may call; custom endpoints are
  desktop only. The browser also offers "Local server (this computer)":
  an OpenAI-compatible server on 127.0.0.1 at a chosen port (quick picks:
  Ollama, LM Studio, llama.cpp), which the policy already allows; it needs
  no key and says how to allow requests from the page when it can't be
  reached. Every preset answers a browser's cross-origin request
  (checked by preflight, 2026-10-10).
- **UX-44 Onboarding, done.** On first run a three-step welcome opens:
  what Pixtorium is with five tips (Ctrl+K, Looks, ask in words, undo and
  History, bringing pictures in); setting up the assistant (desktop: says
  Automatic is already on and what it does, or pick a provider; browser:
  pick a provider and paste a key, or a local server), with the key checked
  at once through the model list and "Connected: N models" shown (UX-45);
  and a last step that says what the assistant will use and offers the
  sample photo. Skip is on every step, Esc closes it, and it is not shown
  again once closed. Help › Welcome and setup reopens it.
- **UX-45 Model discovery, done.** The model is chosen from a list the
  provider returns for the key (never typed): newest first, only models
  that can chat with tools (embedding, image, audio and moderation models
  left out; OpenRouter's tool-capable only), with a filter box for long
  lists. The list is fetched when a key is entered or the provider
  changes, with a refresh button; while it loads the picker says so; a
  failure says why (key refused, no network, provider unreachable) and
  keeps what was chosen. The saved model stays if the list has it, else
  the provider's default, else the first. A key that fetches the list is
  a key that works; this is the "Check key" of UX-44.

### Third round

- **UX-46 Previews match.** What a preview shows is what Apply
  produces, pixel for pixel, at any zoom: the preview is drawn with the
  same filtering as the picture (smoothed when zoomed out), and
  transparent parts over the same checkerboard.
- **UX-47 Phones, continued.** At 390 points wide nothing is cut off
  or overlapping: the start buttons (Open, New, Try a sample, Paste) wrap
  two by two; the options bar leaves out the "Whole image" words; the
  panel's five tabs show as icons (named on hover), chosen by the window's
  width, never by the panel's own; panel text wraps at the sheet's width.
- **UX-48 Plain words.** People read operation descriptions
  (sentences start in capitals; the Look panel says one line, not a list
  of every look); the canvas banner names what is previewed and where to
  accept it (Text: OK or Cancel in the window); History names the look
  ("Look: Matte"), also when an agent applied it, and an agent's step is
  named without its parameters (Selective color, not a list); an assistant error says what is wrong in words (key
  refused, no credit, too many requests, unknown model, cannot reach),
  with the provider's own message after it, never raw JSON.
- **UX-49 Dark-mode legibility.** Body text in the dark theme is
  light gray 214 and secondary text 172 (of 255) on the dark panels, so
  dialogs read comfortably. **UX-80:** the light theme likewise:
  body text gray 40 and secondary text (panel descriptions, notes) gray
  96, so both themes meet 4.5:1 for secondary text and 7:1 for body text
  against the panels and windows.
- **UX-50 Welcome focus, done.** The welcome (first run, and Help ›
  Welcome and setup) is modal: the rest of the window is dimmed and takes
  no clicks. Esc closes it (as Skip setup does) and Enter goes to the next
  step (Start editing on the last), unless a text field in it has the
  keyboard. A click outside it does nothing, so it is not lost by
  accident. In the browser the page has the keyboard from the start, so
  Esc and Enter work before anything is clicked. Next and Start editing
  are the accent button, like Apply; the last step has no Skip setup.
- **UX-51 Panels speak to people.** An operation panel's
  description is written for people: no list formats (`[[x, y], …]`), no
  parameter names in code style or with underscores, no "name = meaning";
  "e.g." and "i.e." do not start a sentence. The full agent description
  stays in the agent interface. A list field's hint shows what that list
  holds (Gradient map: `[[position, red, green, blue], …]`), taken from
  the parameter's own help.
- **UX-52 No secret zeros.** A slider's value means what it shows:
  0 is none or least, never "the default". Texture, as Photoshop's
  Texturizer, has Strength and Scale in percent of the chosen texture's
  own relief and size, both 100% to start (the look it had before);
  Strength 0% leaves the picture unchanged.
  Resize image opens at the picture's size with Keep proportions
  on, as Image › Size… does: changing one side changes the other; no
  side is ever 0 in the panel (agents may still leave one out).
- **UX-53 Lists get controls.** No panel asks a person to type a
  list. Selective color, as in Photoshop: a Colors menu (Reds, Yellows,
  Greens, Cyans, Blues, Magentas, Whites, Neutrals, Blacks) and Cyan,
  Magenta, Yellow and Black sliders (−100 to 100%) for the chosen color;
  each color keeps its own settings. Gradient map: the gradient drawn as a
  bar, and a row per color stop (its color and position, removable), Add
  color, black to white to start. Color lookup: Load .cube… picks a
  lookup table file (desktop and browser) and the panel says which is
  loaded and its size; without one it says nothing is loaded. The agent
  interface keeps the lists.

- **UX-54 Geometry previews.** Operations that change the picture's
  size or shape (Straighten, Rotate image, Resize image, Perspective
  corners, Crop, Stitch) preview live like the others, with Preview and
  Hold to compare: the result is drawn in the picture's place at its own
  proportions, fitted to the view. Enlarge (AI) does not (a model run).
  Apply works on every layer as before.

- **UX-55 Compare by key.** While a preview shows, holding \\ (as in
  Lightroom) shows the original, like holding Hold to compare; the
  button's tooltip and Help › Keyboard shortcuts say so. Not while a
  text field has the keyboard.

- **UX-56 Quick previews.** A picture over 4 megapixels, seen
  smaller than 2048 pixels across, previews an operation that looks the
  same at any size (adjustments; effects sized relative to the picture)
  first on a copy about that size, then at full size once the settings
  rest for a quarter second; a change meanwhile drops the full-size work
  for a new quick one. Apply always uses the full-size result. Filters
  with sizes in pixels, layered pictures and selections preview at full
  size only.
  - A slow preview acts on release (owner, 2026-12-08: "make sure that the
    parameter sliders act on release not on motion for them"): when the
    last preview of the open panel took more than 0.3 seconds, settings
    changed while the pointer is down (a slider or a handle on the canvas
    being dragged) are not previewed on their way past; the preview is made
    when the pointer is let go. What counts is the time the preview really
    took here (the quick one of a smaller copy where that is what would be
    made, the full-size one otherwise), so the same operation follows the
    drag on a small picture or a fast computer and waits for release on a
    large one. Typed values and keys are previewed at once, and so are
    previews made on the graphics card (UX-319).

- **UX-57 Settings mean a panel.** A menu item for an operation
  with settings ends in "…" and opens its panel with a preview; only
  items with nothing to set apply at once (Contour outlining, Auto
  levels). Filters › Emboss… opens Emboss (angle and color). Menu
  tooltips use the panel's words (UX-51). History names each step by
  what it did: Fill › Color is "Fill with color".
  Every menu command says what it does in its tooltip (Revert area:
  "Puts the selected area back as it was before the last step").

- **UX-58 The palette knows people's words.** Ctrl+K also finds
  the tools (Crop, Text, …) and Layer › Remove background, and common
  words for commands: resize and scale (Image › Size…), denoise (Reduce
  noise), grayscale and monochrome (Black & white), sharpen (Unsharp
  mask, Smartsharp), cutout (Remove background), exposure (Light), warm
  and cool (White balance), level and horizon (Straighten). A match in a
  title ("&" read as "and") or one of these words ranks above a match in
  a description. Everyday words find the same commands: brighter, lighter
  and darker (Light, Brightness / contrast), sharper and blurry (Unsharp
  mask, Smartsharp), vintage and old photo (Look, Monochrome), smaller
  (Image › Size…). A title that has every word typed ("black white" for
  Black & white) ranks first. A command whose whole name is what was
  typed ranks above every other match: "Levels" and Enter opens Levels,
  not the one-click Auto levels, which also has the word. What is typed right after Ctrl+K, before the field has
  the keyboard, goes into the search, not to the tools (V would pick the
  Move tool and Enter run the first command).

- **UX-59 Export shows what you get.** File › Export is modal like the
  welcome (UX-50): Esc cancels, Enter exports unless a field has the
  keyboard, and clicks outside do nothing. Under Result it says the file
  size to expect ("about 412 KB"), worked out in the background once
  the settings rest, so quality and size can be weighed before saving.

- **UX-60 A preview never hangs.** Every operation previews through the
  same path as Apply (Remove object's preview used to crash and spin
  forever). If a preview fails, the panel stops waiting, the status bar
  says so once, and it is not tried again until a setting changes.

- **UX-61 Split before/after.** Next to Hold to compare, a Split
  toggle shows the original left of a divider and the preview right of
  it, labeled Before and After; the divider drags across the picture so
  any area (a selection, a face) can be swept, and stays where it was
  left. Split is off to start and is remembered while Pixtorium runs.
  It does not apply to previews that change the picture's shape (UX-54);
  holding \\ or Hold to compare still shows the whole original. The Before
  half is part of the picture: the grid, guides and rulers show over it as
  over the After half.
  An adjustment layer's panel has Preview, Hold to compare and \\ too:
  they show the picture without that layer (no split: one picture). Its
  description uses the panel's words (UX-51).

- **UX-62 A slow preview says so.** When a preview takes more than
  a moment (filters sized in pixels on a large picture, models), the
  banner over the picture says "Preview: Oil paint — updating…" with an
  hourglass from the start, and goes back to "Apply or Cancel in the
  panel" when the preview is shown.

- **UX-63 The panel keeps its width.** What a tab shows never widens the
  docked panel: its scroll bar always keeps its room, and the Gallery's
  tiles are exactly their column (the Gallery grew the panel frame by
  frame to its widest, cutting off its left edge). Gallery tooltips use
  the panel's words (UX-51).

- **UX-64 Patterns from open pictures.** Fill › Pattern offers the
  other open pictures as the pattern ("Or use an open picture: …") next
  to Choose image…; the canvas announces a preview only once there is a
  pattern to preview.

- **UX-65 A step is named for what the user did.** Layer › Remove
  background makes a layer mask, and History names that step "Remove
  background", not "Add layer mask": the name is what the user chose.
  The mask, its undo and the layer rules (spec/Layers.agda) are unchanged.

- **UX-66 Light in plain words.** The Light panel opens with a
  sentence a novice can use: "Make the whole picture lighter or darker,
  and recover very bright or dark areas. Drag Exposure right to brighten."
  The photo-editing detail (stops, linear light, halos, end points)
  follows it for those who want it. "All 0 changes nothing" stays.

- **UX-67 A chip says what it did.** A suggestion chip ("Make it better",
  "Fix color cast") applies its operation at once and then says so in the
  status bar, as Apply does: "Applied Auto enhance". History names the
  same step.
- **UX-68 Enter in a number box commits, not applies.** Typing a
  value into a panel's number box and pressing Enter sets the value and
  keeps the panel open, so the preview shows it; Enter applies only when
  no box is being typed in (as in Photoshop's dialogs, where Enter in a
  field commits it and a second Enter presses OK).
- **UX-69 A flip on a selection is done at once.** Image › Flip
  horizontal or vertical with an area selected mirrors the area in place
  and applies, as on the whole picture and as in Photoshop; History names
  it "Flip horizontal" (or vertical). Moving, turning and bending an area
  still float the piece for placing by hand.
- **UX-70 A failed model download says why in words.** The download
  dialog explains the cause first and gives the system's text after it,
  in brackets: no connection or a blocked one ("Could not reach the
  download server. Check your internet connection (and any firewall,
  proxy or VPN), then try again."), a server that cannot be found, an
  HTTP error, a failed secure connection, a download that broke off, a
  full disk. It never shows an internal file name alone.
- **UX-71 A model that gets stuck is said so.** When the language
  model itself gives up (it repeats itself until the server stops it, or
  the conversation outgrows its context), the assistant says: "The
  assistant got stuck. Try asking for one thing at a time, or start a new
  conversation", with the model's own words after in brackets, never the
  raw message alone (UX-48).
- **UX-72 The assistant's steps read as words.** Each step in the
  transcript says what is being done ("Applying White balance", "Finding
  the object", "Looking at the picture", "Checking the result"), not the
  tool call; the call itself shows on hover, for those who want it.

- **UX-73 The model download offer is modal.** The window that
  offers to download a model (the first time Remove background, Object
  selection, Remove object, Lens blur or Enlarge needs one) is modal, as
  the welcome and Export are: clicks behind it do nothing, Esc closes it
  (and stops a download under way), and it is only as tall as its text
  and buttons.
- **UX-263 A hosted provider without a key says so.** Under the
  Assistant's model choice, a hosted provider with no key entered reads
  "Paste an Anthropic (Claude) key below to use it; nothing is sent until
  then. With a key, your words and a small preview of the picture go to
  them." instead of "Uses Anthropic (Claude) with your key…" (the web
  app starts on Anthropic with no key, and said it used one).
- **UX-259 A missing model is offered wherever it is needed, and the
  command then runs.** When a command needs an on-device model that is not
  downloaded, from a menu, a tool, an operation's panel, the assistant or
  an outside agent, the window offers the download (UX-73). Nothing is
  said to be applied while only the download is offered ("Applied" shows
  only once the command ran), and the panel stays open. Once the download
  finishes, the command that needed it runs by itself (the panel's Apply
  is pressed again), instead of asking to try again. An agent's call
  answers that the model is not downloaded yet and that Pixtorium is now
  offering the download in its window, to ask again once it is downloaded;
  without a window (pixtorium-mcp) the answer says the window offers the
  download the first time a command needs it. Both buttons, Download and
  Not now, are named for assistive tools. Finding (QA): agents were sent to
  "the Assistant panel's models", which does not exist, and Enlarge (AI)
  said "Applied" with nothing applied.
- **UX-76 An operation leaves the Text tool.** Opening an operation
  (from the Gallery, a menu, the search or the assistant) while the Text
  tool is chosen switches to the Rectangle selection tool, which
  operations work with, so the status bar no longer says "Click where the
  text starts" next to an open panel. Other tools stay as they are.
- **UX-74 "Welcome back" answers to the keyboard.** The offer to
  restore the last session's images takes Enter and Esc as Restore, the
  choice that loses nothing (Discard throws the images away, so it needs a
  click), and shows Restore as the highlighted button. On a phone, where
  it covers the start buttons, one key or tap clears it.
- **UX-75 Copy and paste keep transparency.** Copy takes the active
  layer's pixels with their coverage: the layer's own transparency times
  the selection (so a soft or elliptic selection, or a cut-out, copies
  with its shape). Pasting a picture that has transparency, from Pixtorium
  or another program, into a picture keeps it: the transparent parts show
  what is underneath. The Paste dialog's color options (black or white as
  transparent) still add to it. (A paste with nothing open opens as a new
  picture, flat, as now.)
- **UX-77 A panel shows the settings its method uses.** Where an
  operation has a method choice and settings that belong to one method
  (Blur: Radius for Gaussian, Size for Box, Focus for Focus), the panel
  shows only the chosen method's settings, and the others appear when
  their method is chosen. Their values are kept.  
- **UX-79 The color picker in plain words.** The color swatch opens
  Pixtorium's own picker: a square for saturation and brightness, a hue
  strip, a **Hex** code field (#00A6A6) that takes a typed or pasted code,
  and the Red, Green and Blue values (0 to 255). It has no "U8" or other
  number-format switch, and clicks inside it keep it open.
- **UX-81 Many pictures fit.** When the open pictures' tabs
  are wider than the picture's column, the tab strip scrolls sideways
  (mouse wheel, or dragging its scroll bar) instead of widening the
  column, so Fit to window keeps the picture beside the panel, not under
  it, however many are open. The current picture's tab is scrolled into
  view whenever it changes.


- **UX-82 Edge and Softness say what they do.** Hovering the
  selection tools' **Edge** setting (its label or its menu) says: "How the
  selection's edge blends in: Sharp changes exactly the selected pixels;
  Soft, Softer and Softest fade the change out across a wider band around
  the edge, so it blends into the picture." The brush's **Softness** says
  the same of the brush's edge.
- **UX-83 The magic wand's options say what they do.** Hovering
  Tolerance, RGB, HSV and Contiguous (in the tool bar and in Magic wand
  options) explains each in words: how different a color may be, whether
  light and shade count, and whether only the connected area is taken.
  The old name "Unifold" is gone.
- **UX-84 A text-shaped selection is explained.** Under "Make a
  text-shaped selection instead" in the Text window, a short line says
  what it does: "Selects the letters' shape instead of adding text: then
  fill it, paint inside it, or copy the photo through it." It stays
  unticked by default.
- **UX-88 More of people's words find their command.** Ctrl+K
  also finds: mirror (Flip horizontal), upside down (Flip vertical),
  rotate 90 (Rotate), pixelate (Mosaic), sketch and cartoon (Hand
  drawing, Graphic pen, Posterize), erase (Remove object). Words that only
  make a sentence (make, add, it, the, a, my, please, this, picture,
  photo) need not match, so "make it smaller" finds Size and "add text"
  finds the Text tool.
- **UX-89 Smartsharp sharpens at its defaults.** Enhance ›
  Smartsharp starts at strength 70 and noise threshold 2 (40
  and 8 left a soft photo unchanged). On a softened test pattern its
  defaults raise the edge energy by more than a quarter while flat areas
  with light noise keep their noise level (within 10 %), which is what
  sets it apart from Unsharp mask.
- **UX-85 The assistant says where it runs, in words.** The
  Assistant tab's first line says where its model runs and what leaves
  the computer, before any engine name: "Runs on this computer: your
  words and pictures stay here." (Automatic, the built-in model, Ollama,
  a server on this computer), or "Uses DeepSeek with your key: your words
  and a small preview of the picture go to them." The engine's name
  ("gemma4:26b via Ollama") follows, small.
- **UX-86 Clone is explained where it is used.** The brush's status
  line no longer says "Shift-click sets the clone source" with every
  effect. With Clone it explains cloning and how to start; with the other
  effects it says Clone is one of the choices (brush.md, B-7). A tester
  asked whether Pixtorium has a clone tool at all.
  
- **UX-87 Guide me says when it is on.** The button reads "Guide
  me: on" while the mode is on; its tip says what it does ("each step
  opens in its panel with a preview, for you to adjust and apply …
  Nothing is applied for you"), and the prompt bar's hint says so too
  ("Guide me is on: ask, and each step opens for you to adjust and
  apply").
- **UX-90 Letters a font cannot draw are named.** When the typed
  text has letters the chosen font does not contain (Japanese, Arabic,
  Hebrew or Hindi in a Latin font), the Text window says so above the
  field, naming them: "This font has no letters for 日本: they would show
  as empty boxes. Choose another font for them." (Drawing those scripts,
  with right-to-left and joined letters, is later work.)
  An agent's add_text or set_text says it too: "NOTE: this font has no
  letters for …: they show as empty boxes." (The assistant had drawn a
  Japanese line as boxes and said it added the text.)
  A letter the chosen font lacks is drawn from the fonts the program
  carries for its interface (#676): Chinese and Japanese (the interface
  language's own first; on the web the Text window fetches the font of a
  script as soon as the text has its letters, as the Assistant panel does
  for a reply), then the
  symbol fonts (LC-18), as Arabic letters already come from the Arabic
  font (#645); only a letter none of them has is named. (In the default
  font, a text layer of "你好" in the Chinese interface was four boxes.)
  Hebrew and Hindi have no font in the program yet.
- **UX-91 Remove object clears thin edges.** Remove object grows
  the selection by 18 pixels by default (6 before), so the soft edges of
  thin things (branches, wires, hair) go with them. Measured on the dead
  tree of the sample photo against the sky between its branches, the
  structure left behind is 7.4 at 6 pixels, 2.2 at 12, 1.0 at 18 and 0.96
  at 25 (a clean sky): 18 gets the gain without taking more context than
  needed. The setting stays 0 to 50.
- **UX-92 New image shows no selection.** The operation panel says
  where an operation applies ("Selection 896 × 933" or "Whole image") only
  for commands that work on a picture; File › New, which makes a blank
  one and never looks at the selection, shows no such line.
- **UX-93 Remove background says when it found no clear subject.**
  When the mask keeps under 10 % of the picture (a photo with no single
  subject, such as the sample landscape: 5 %), the status says so, with
  the way back: "Only 5% of the picture looks like a subject, so most of
  it is now hidden … Undo (Ctrl+Z) … or Invert mask in the Layers tab".
  When it keeps over 92 %, it says almost nothing was hidden. A plausible
  subject (10 % to 92 %) gets no note. (Finding the subject better is the
  model's work, not ours.)
- **UX-94 Red eye spares the iris.** Red eye corrects only strongly
  red pixels (red at least 85 levels above the other two and 1.8 times
  them): a red pupil (215, 25, 25) is corrected, a brown iris such as
  (120, 70, 40) is not, so eye color is never changed. (Tested on
  synthetic eyes; a real red-eye photo with permission would confirm.
  UX-332 replaces the fixed thresholds: what is red is judged against the
  pupil itself.)

- **UX-95 The suggestion chips stay put while the assistant works.**
  The chips above the assistant's box (Make it better, …) were removed while
  it worked and worked out again after every step, so they blinked in and
  out and the bar jumped. They now stay as they were, shown disabled, and
  are looked at again only when the assistant is idle and the picture has
  changed.

- **UX-96 Gradients dither.** Fill › Gradient (vertical, horizontal,
  radial) is worked out exactly and dithered with a fixed 8×8 pattern, so a
  gentle ramp (a sky from #7a9ad0 to #8aa8dc) no longer shows flat bands;
  copy Photoshop, whose Dither option is on by default. The ends stay
  exactly the two colors, equal colors stay flat, and no pixel strays more
  than one level from the exact value. Both Fill › Gradient items (the vertical, horizontal and radial commands, and the Gradient operation with direction vertical, horizontal, radial or elliptic, which agents use) dither; the angled and fractal gradients are not dithered. No tick box to turn it off yet.

- **UX-97 Look tiles fill their columns.** In the Gallery's Looks
  grid a tile is as wide as its column for a landscape picture (it was
  about 70 % of it, because its height was capped at 80 points), and a tall
  picture is limited to 0.8 of the column in height. The previews are
  worked out a third larger (176 px) so they stay sharp.

- **UX-98 The Agents menu says what it is for.** Its first line reads
  "Connect outside AI tools, such as Claude Code or Codex, so they can edit
  your pictures here. The Assistant tab works without this." (it does: the
  Assistant talks to the open pictures directly, not through the switch).
  The switch, the endpoint and the connect buttons follow.

- **UX-99 The second view says what it is.** Under its title the pane
  reads "The same picture at its own zoom. Applied edits show in both."
  It opens on the middle of what the main view is showing, not at the
  picture's top-left corner. It is drawn for its own zoom (UX-161), as
  sharp as the main view would be at that zoom, whatever the main view's.

- **UX-100 "Accidents" is "Explosions and collapses".** The Effects
  submenu holding Burst, Blot, Splash, Earthquake, Quicksands and Black hole
  is named for what they do, in the Effects menu, the filters list and the operation
  panel's path. The commands keep their names.

- **UX-101 "Make it better" goes further on a bad photo.** At its
  default strength (70) one click brings a very dark photo (brightness ×0.35)
  back to within about 10% of its true mean color (it came back at half:
  the exposure step was at most a third of a stop; now up to two and a half
  stops brighter, only up to a stop darker) and takes out more than half of
  a strong yellow cast (the issue measured about 40% before): the cast is corrected 70%
  of the way at strength 70 (was 49%), never fully, since auto white balance
  is fooled by blue skies and sunsets. Measured on the sample photo.

- **UX-102 Reduce noise works on grain by default.** The default
  method is Edge preserving with a gap of 48 (it was Median, which gained
  0.5 dB on the sample photo with σ 18 noise: 23.4 → 23.9 dB; the new
  default gains 3.4 dB: 26.8 dB). The panel's words and the operation's
  description say which method suits which job (grain: Edge preserving;
  specks, dust and scratches: Median or Specks).

- **UX-103 History says which settings.** A History row names the
  operation and up to two settings that differ from the default: "Light
  (exposure 0.5)", "Posterize (levels 3)", so thirty steps of Light can be
  told apart. A step at the defaults keeps the plain name, Look steps keep
  "Look: Matte". Colors, point lists, images and long words are left out.
  Applied from the panel or by the assistant and agents alike.

- **UX-104 Lens blur: near things are soft and see-through.** What is
  nearer than the focus is blurred over what lies behind it: a thin branch
  against a sharp sky or valley becomes a soft, translucent shape that
  spreads past its own outline, where it was a flat, opaque cut-out with a
  hard edge. Seen on the sample photo focused on the lake: the dead tree's
  branches fade into the valley (a thick trunk and the very tips of twigs
  are still partly sharp-edged). About 40% more time than before.

- **UX-105 Enlarge (AI) has no halos or over-dark strokes.** The
  model's result is kept within the range of a plain enlargement of the
  same picture around each pixel (plus a fifth of that range and 6 levels): the bright
  fringe along thin branches against the sky, and strokes darker than the
  picture had, go; its extra sharpness inside that range stays. Skipped
  for results over 40 megapixels (memory). The flat, cartoon-like bark
  texture is the model's own and is not changed.

- **UX-106 Quick previews of operations with sizes in pixels.** On a
  large picture the live preview first runs on a screen-sized copy and is
  refined to full size when the hand rests (UX-56). That now also holds for
  Blur, Lens blur, Oil paint, Patches, Gouache, Mosaic, Faceted
  glass and Scatter: the quick copy runs with their sizes in pixels scaled
  down with it (never below the setting's minimum), so it looks like the
  full result at that size (a gaussian blur of radius 12 on a quarter-size
  copy differs from the full result by under 2.5 levels on average). Apply
  is unchanged and always full size. The selection is scaled to the copy
  too (a quick preview on a large picture with a selection used to index
  past the small copy's pixels).

- **UX-107 Lens blur's panel says what to do on the picture.** Under its
  settings Lens blur said "Drag on the picture from a point to where it
  should go" (Rubber's words) though a click sets its focus. It now says
  "Click on the picture where it should stay sharp." (Found in the web
  editor.)

- **UX-108 A failed assistant step is said in words.** In the Assistant tab a
  tool call that failed reads "That didn't work; trying another way."
  (the editor's message, such as `tech_support: unknown tool` or `unknown
  parameter`, is on hover). The model sees the message and tries again; a
  novice who read it raw saw orange lines of internal names.

- **UX-109 Add border, and Export in the search.** A novice who wants a
  frame found nothing: there was no Add border (Photoshop reaches it with
  Canvas Size). Image › Add border (`border`) grows every side by `size`
  pixels in a color (white by default); every layer grows with it, the
  frame is the color on the bottom layer and transparent above (L-80).
  The search (Ctrl+K) also finds File › Export… by "export", "save jpg",
  "download", "email" (it only found Save and Save As), and "frame", "edge",
  "margin" find Add border.

- **UX-110 In Guide me the assistant's words show above the panel it opened.**
  Guide me opens the operation on the Operation tab and explains in the
  Assistant tab, so the explanation was out of sight. The Operation panel now
  starts with a "From the assistant" note holding that answer, while it is
  the last thing in the transcript (a new request, or any step, replaces it);
  it shows over an empty panel too, when the answer opened no operation.

- **UX-111 The web transcript matches the desktop's.** A successful step adds
  no result line (the step line says what was done); the web assistant had
  printed the editor's text with tool names ("apply: Applied Invert … Use
  view_image to check it"). A failed step reads as in UX-108.

- **UX-112 The status bar fits a phone.** At 390 px the pixel readout
  ("388, 159 R168 G…") was drawn over the tool hint and the size and zoom
  were cut. Below 700 px wide the bar shows the hint (cut with an ellipsis)
  and the zoom only.

- **UX-113 Remove object's panel speaks to a person.** Its description told
  the reader "select shape object or subject works well", an agent's call.
  It now says to select the object first (the Object selection tool works
  well), and the panel-text test refuses "select shape" anywhere.

- **UX-114 A crop given only a size is cut from the middle.** `crop` with a
  width and height and no x or y takes the middle of the picture ("crop to a
  square" took the left part; a novice's crop around a balloon missed it).
  A given position, even 0, is kept. The Lens blur refusal (AS-47) now says
  the center of a selection will do and not to ask the person for
  coordinates (the model had passed the job back to the person).

- **UX-115 The welcome comes before the offer to restore.** On a first run
  with a kept session (a cleared profile that kept its stored pictures) the
  welcome and "Welcome back / Restore 1 image?" were drawn over each other.
  The welcome shows alone; the offer follows when it closes, also when a
  key closed it: the Esc (or the last step's Enter) that closes the welcome
  is not taken as an answer to the offer, which only hears keys once it has
  been seen (it was restored unseen).

- **UX-116 The prompt bar's placeholder is dimmer.** The hint in the AI input
  ("Ask Pixtorium: …") used the secondary-text color (UX-49: 4.5:1) and read
  like a label; it is now a dimmer gray (about 3:1 against the panel, dark
  and light), so it reads as a suggestion, and typed words stand out.
  (Owner, 2026-10-14.) The dim gray is what is painted, in the desktop and
  the browser (egui repainted a hint in the secondary-text color,
  8.7:1 dark and 6.3:1 light, whatever color it was given).

- **UX-117 Ask has a tooltip.** Guide me explained itself; Ask did not, and
  "Ask" next to it did not say what it does. Hovering it now says: "Send what
  you typed (or press Enter) to the assistant. It makes the edit for you,
  with the same tools you have; every step is in History and can be undone.
  To be shown how instead, turn on Guide me." (Owner, 2026-10-14.)

- **UX-118 A run of arrow-key nudges is one History step.** See M-3
  in move-tool.md.

- **UX-119 Wind out fades into the picture by default.** Its fill color
  defaulted to black, so any photo got a black wedge and black streaks. It has
  a new choice, Fade: "picture" (default: the average color of what it works
  on) or "color" (the one you choose, shown only then). A saved call that
  names a color and no Fade keeps its color. Posterize's per-channel cut is
  Photoshop's own behavior and is left as it is (the issue says so too).

- **UX-121 Vivid, Punchy, Chrome and Fresh look different.** At their
  default strength the four "color boost" looks were within 4 levels of each
  other. Now: Vivid is color (vibrance and saturation up, contrast kept
  natural), Punchy is contrast and texture with the color left alone, Chrome
  is a visible split tone (cool blue shadows, warm cream highlights, a touch
  less saturation) and Fresh is cooler and greener with lifted whites. A unit
  test holds each pair at least 6 levels apart (mean per channel, on a chart
  of many colors) and each at least 6 from the unedited chart. Autumn and Summer, which looked alike side by side, were retuned (Autumn a deep
  amber and orange cast, Summer bright, clean blue and green; at least 8 levels
  apart in a unit test). Polaroid/Portra differ by grain and Dreamy/Dream glow
  by glow; those were left.

## Checked and fine

- All 92 operations at their minimum and maximum parameter values, on a
  640 × 427 photo and on 1 × 1, 2 × 2, 3 × 5, 1 × 200, 200 × 1 and 7 × 7
  pictures: no panic, none slower than 3 s (errors are all the polite kind:
  needs a selection, another image, too large).
- 10-megapixel operations take 0.2 to 1.2 s through the engine; 81
  megapixels 5 to 10 s.
- The live site: HTTPS, security headers, redirects, `.wasm` compressed;
  Save As downloads a valid PNG; opening a file through the browser's
  chooser; the session comes back after a reload.

- **UX-120 A Sharp round brush has a soft rim.** See B-10 in
  brush.md.

- **UX-122 Cut and Clear.** Ctrl+X and Delete did nothing, with no
  message. Edit now has Cut (Ctrl+X) and Clear (Delete; Backspace too); see
  L-72 in layers.md. Help › Keyboard shortcuts lists them.

- **UX-123 Stroke selection.** There was no way to draw an outline or a
  circle: Fill fills the inside, Strokes is a painterly effect. Fill ›
  Stroke selection draws a line along the edge of the selection: width
  (1-200 px), color (red by default) and position (center, inside or
  outside), anti-aliased, on the active layer (a transparent layer gains the
  line and its coverage, as with fills). The line is not masked by the
  selection, so "outside" works. With no selection it says "make a selection
  first". The search finds it by "outline", "circle", "underline". The
  assistant gets the same operation: a circle around the lake is an ellipse
  selection and `apply stroke` (AS-67 prompt example).

- **UX-124 Enlarge (AI) says what a big factor costs.** From 3 times
  up the panel adds: "From 3 times up the model invents much of the detail,
  so bark and leaves can look painted and thin branches can get a light
  edge. 2 times looks most natural; check the preview before applying." (The
  painted look is the model's own; this tells the person before they wait.)

- **UX-125 Lens blur follows the picture's edges.** The depth map from
  the model is a coarse segmentation, so a thick trunk and the tips of thin
  twigs had hard, ragged gray patches of the wrong blur. The out-of-focus map
  is now refined by a guided filter on the picture's own colors, so what is
  one thing in the picture is blurred as one thing. Checked live on the
  sample (focus on the mountains, amount 40): the dead tree is a soft,
  consistent defocus, without the cut-out look.

- **UX-126 The status bar's hint never runs under the pixel readout.** At
  832 points wide the hint ("Drag to select · … commands apply to the
  selection") was drawn over the readout "1052, 253  R255 G255 B255". The
  hint, and a status message too, is cut with an ellipsis to the room the
  right side leaves, measured as it is drawn (a fixed 400 points was too
  little once the agents' light said what an agent was doing).

- **UX-127 The preview pill fits a narrow picture pane.** "Preview: Stroke
  selection — Apply or Cancel in the panel" was wider than the picture pane
  at 832 points and ran over the toolbar. Below 520 points of pane the pill
  reads "Preview: <name>" (the panel beside it already has the buttons), and
  it wraps rather than overflow.

- **UX-128 Esc and Delete belong to the window over the picture.** With the
  welcome, the offer to restore, the keyboard-shortcuts list, About or the
  command search open, Esc only closes it (it also deselected the picture
  under it) and Delete does not clear what is under it.

- **UX-129 A smaller undo budget in the browser.** Undo keeps 50 steps
  (spec/History.agda) within a memory budget, the oldest going first for very
  large pictures. The budget is 1 GiB on the desktop and 384 MiB in the
  browser (a phone ends a tab near 1.5 GB, and an edit holds a few copies of
  the picture besides), still four steps of a 24 MP photo.

- **UX-130 The app goes idle when nothing is happening.** The window title
  was sent as a window command on every frame, and a window command asks for
  a repaint, so every frame asked for the next one: the app never rested. With
  software drawing (no GPU, or after a graphics-memory recovery) that was
  650% of the CPU for hours, an idle window; with a GPU, a busy GPU and a
  warm laptop. The title is now sent only when it changes.

- **UX-131 Panel controls have names for assistive tools.** In the Operation
  panel a slider, a choice or a checkbox was a bare control ("slider value
  0") next to a separate text label. Each is now named by its parameter
  ("Exposure", "Method") for a screen reader and the GUI driver. The small
  number box inside a slider is egui's own part of it, with no name: in
  the accessibility tree it is named after its slider, "Exposure value"
  (it was read as a bare "spin button 30": one to nine in each panel; a
  name of its own, so the slider is still found by its name alone). A
  slider named through the label beside it (Heal's, Red eye's Size;
  Selective color's inks) passes that name on too, and Resize's Width and
  Height boxes are named by their labels.

- **UX-132 More controls named for assistive tools.** The selection's Edge,
  the blend mode and amount in a panel, and a layer's blend mode and opacity
  were unnamed in the accessibility tree; each now has its name (UX-131 did
  the panel's parameters). Text fields keep egui's own node: the prompt bar
  and a layer's name stay unnamed in the driver's tree.
  The points field of Heal, Perspective, Warp, Custom deform and Gradient
  line, the sliders of Selective color (by ink) and Gradient map ("Color 1
  position", …) and the Brush's Size are named too.

  the panel's parameters). Text fields keep egui's own node, so they are
  named through the label beside them: the prompt bar "Ask the assistant"
  (its icon), a layer's name "Layer name".
  The ready-made settings of File › Export ("Export preset") and Batch
  convert ("Batch setting", with "Batch format") are named too. So are their
  Quality sliders and Export's Longest side.

  The simple dialogs' sliders (Brightness / contrast (basic), Add grain)
  are named by the label beside them.

  The assistant's API key field is named by the label beside it (its value
  is never told).

- **UX-133 The agent label stops asking for frames when it has faded.** After
  the first action of an agent the app asked for a frame every half second for
  as long as it ran (24% of the CPU with software drawing, a waking GPU
  otherwise). The "Agent: …" label shows for 4 seconds; the app now asks for
  frames only until it has faded.

- **UX-134 No panic at any window size.** The command search (Ctrl+K) set a
  negative width when the window was narrower than 32 points, and the Gallery
  could for a very narrow panel (an egui assertion, so a crash). Both now keep
  a floor; a test draws the editor with a picture, a selection, a layer, the
  search and every dock tab at sizes from 1 x 1 to 3000 x 2000.

- **UX-135 Select sky.** Select › Select sky, and `select {shape: sky}` for
  the assistant and other agents, selects the open sky: the smooth, blue or
  bright (overcast, hazy, sunset) region that reaches the top of the
  picture. It grows from the top edge across gentle changes, so a sky that
  lightens toward the horizon is one piece. A sunset's steep gradient (dark
  blue through purple to orange) is one piece too: a big step is let through
  when the step before it down the picture was the same, never sideways. It
  stops at branches, skylines and the haze over far mountains; small holes (a bird, a cloud's
  rim) are filled, and so is a bright white or gray cloud (or the sun)
  wholly surrounded by sky, up to an eighth of the picture, but not a colored
  object such as a balloon; the edge follows the picture. It needs no model. A
  picture with no such sky (a wall, a forest, sky only at the bottom) gives
  "No open sky found" and what to do instead. (Asked to make the sky bluer
  or darker, the default model drew a rectangle across the top, selected
  the subject, or selected nothing; the sample photo's sky now comes out
  36% of the picture, mountains and trees outside it.)

- **UX-136 Straighten finds the tilt.** Straighten has an Auto setting (and
  `straighten {auto: true}` for agents): the picture's long straight edges (a
  horizon, a shoreline, a building's sides) each vote for how far they are
  from level, the clearest angle within 15 degrees wins, and the picture is
  turned by it, cropped as before. Without a clear winner (no straight edges)
  it says so and to set the angle by hand. (Asked to "straighten the horizon",
  the default model guessed 10 degrees without measuring anything.)

- **UX-137 Fonts are found by name, and a missing one is said.** A font name
  matches an installed font without regard to case, spaces and dashes
  ("DejaVu Sans" finds `DejaVuSans`), and "sans", "serif" and "monospace"
  mean the bundled fonts. A text layer whose font is not installed says so
  (and names some that are) instead of quietly using the default. (Only
  "Arial" and the bundled names worked on a test machine; "DejaVu Sans",
  "Times New Roman" and "Noto Sans" all came out in the default font.)

- **UX-138 A shape far outside the picture selects nothing.** A rectangle or
  ellipse whose coordinates are huge no longer wraps around into the picture
  (a rectangle at x=2147483647 selected the strip at the left edge). An
  agent's edit of an adjustment layer is pointed at `layer {action:
  set_adjustment}`, not at a tool that does not exist.

- **UX-139 Every installed font is listed, and none is read until used.** The
  font list holds names and file paths; a font file is read when text in it
  is first drawn (a damaged one falls back to the default font). Before, the
  first 400 files, in path order, were read into memory at once (and again
  for the Text tool's list: about 200 MB on a machine with 480 fonts), and
  the rest could not be chosen.

- **UX-140 `--help` and `--version` work; an unknown option is an error.**
  `pixtorium --help` (or `-h`) prints the usage and `--version` (`-V`) the
  version, then both exit; neither opens a window. An unknown `--option` prints
  the usage to stderr and exits with status 2 (it was taken for a file name and
  a window opened saying it could not open "--help"). `--` ends the options.

- **UX-141 Picture ids keep their letters.** The id an agent uses for a picture
  is its file name in lowercase with letters and digits of any script kept and
  anything else between them one dash, cut at 40 characters: "日本語.png" is
  `日本語-4` and "émoji 🎉.png" is `émoji-5` (they were `untitled-4` and
  `-moji---5`).

- **UX-142 Your looks.** Saving a look under a built-in look's name (Vivid,
  "Golden hour", golden-hour) is refused with the reason: the built-in is the
  one found by that name, so yours could never be applied. Saving under the
  name of a look of yours (case aside) replaces it, and the result says so.

- **UX-143 A picture's id survives saving it.** Saving a picture names it
  after its file, which changed the id an agent uses for it ("sample-photo-1"
  became "q50-1") and the next call with the old id failed with "no open
  image". The number at the end of an id is the picture's own, so the old id
  keeps working; the new one is listed.

- **UX-144 A soft selection edge costs the same at any radius.** Feathering
  uses running sums, so a 24-megapixel picture takes about a second whether
  the edge is 10 or 1000 pixels (a radius of 200 took 5.5 s, 1000 took 13 s);
  the result is exactly what summing every window gave.

- **UX-145 An agent's apply does not copy the picture to read its size.**
  `apply` asked for the flattened picture four times only to read its width
  and height (and copied the layer's picture and transparency again for
  nothing), so each call on a 24-megapixel picture spent about 0.7 s of 0.9 s
  on that (2.4 s in the window); it now takes 0.2 s headless and about 0.6 s
  in the window, the operation itself being 0.15 s.
  Filling a layer also stopped copying it twice over to find out whether the
  fill changed anything: Fill with color on a 24-megapixel picture went from
  1.65 s to 0.33 s.

- **UX-146 A gradient runs the way its name says and reaches both colors
 .** Fill › Gradient › Vertical, and the Gradient operation with
  direction vertical, put color #1 (`from`) at the top row and color #2
  (`to`) at the bottom; copy Photoshop (and CSS "to bottom"). They ran bottom
  to top. The first and last row or column are
  exactly the two colors, and so are a radial gradient's center and farthest
  corner (the far end stopped one step short: red to blue over 11 columns
  ended at #1800e8, black to white over 101 at #fdfdfd). The elliptic kind
  touches the sides of the area with color #2 and clamps beyond; the circular
  kind (brush) reaches it at the larger half side. Between the ends every
  pixel is the exact mix, dithered as UX-96 says.

- **UX-147 Hue / saturation keeps lightness.** The Saturation slider
  (and `hue_saturation {saturation}`, −255..255) works on the color's HSL,
  keeping hue and lightness `(max + min) / 2`, as Photoshop's does: at −255
  every color is the gray of its own lightness (pure red is #808080; it was
  #ffffff, since it scaled HSV saturation and kept the brightest
  channel, so taking color out always lightened), at −128 red is #c04040,
  and +255 is full saturation reached gradually (a muted orange #8c7864
  becomes #f07800; +64 and +128 differ, where they used to give the same
  result). Grays stay gray. Hue rotation, contrast and brightness are
  unchanged. Vibrance / saturation keeps its own, gentler, OKLab scale.

- **UX-148 Select › Modify: Expand, Contract, Smooth, Border.** The
  first things a Photoshop user reaches for after a selection, as Photoshop
  has them, each asking for an amount in pixels (1 to 100; the last amount
  is remembered): **Expand** selects every pixel within that distance of the
  selection (a wand or subject selection grows over its fringe); **Contract**
  keeps only the pixels farther than that from anything unselected (a halo
  shrinks off); **Smooth** rounds the jaggies: a pixel is selected when more
  than half of the pixels within that radius were (a lone pixel goes, a
  small hole fills); **Border** selects the band of that width centered on
  the selection's edge. Distances are Euclidean (exact, not a square), so a
  circle expands into a bigger circle. The result is a hard selection: the
  selection's soft edge, if it had one, is decided first at half coverage
  (as Photoshop's Modify works on the selection, not on its feather); the
  usual Edge setting still softens commands afterward. One that leaves
  nothing selected deselects (spec/Selection.agda: `selected`). Unavailable
  with no selection. Agents: `select {shape: expand | contract | smooth |
  border, amount}`, which needs a selection and says how much is selected
  afterward. Each is one History step ("Expand selection by 8 px"). Like
  feathering, these are geometry, outside the Agda module (ours); the
  combine and invert rules there are untouched. Color Range and saved
  selections come later.

- **UX-149 An export that scales the picture down says so.** File ›
  Export opens on "Web (JPEG, 2048 px)", which scales a larger picture down
  to 2048 pixels on its longest side; a tester compared such a copy with
  the editor at 100 % and found the effects weaker (a per-pixel effect,
  grain or sharpening, does not survive a 2× downscale, while JPEG at 85
  keeps it). The dialog's Result line reads "2048 × 1365, scaled down from
  4200 × 2799" in the warning color when the copy is smaller, the message
  after exporting says "Exported photo.jpg (263 KB) at 2048 × 1365 px,
  scaled down from 4200 × 2799.", and `save_image`'s result for an export
  with `long_side` says the same. Nothing is said when the copy is the
  picture's size. Whether the dialog should open on a preset that does not
  scale is the owner's call (still open).
- **UX-150 Select › Color Range.** As Photoshop's: every pixel of
  the visible picture is selected by how close its color is to a chosen
  color, all over the picture (not contiguous, unlike the wand), as a soft
  selection: a pixel of that color fully, one farther than the fuzziness in
  any channel (the largest of the red, green and blue differences) not at
  all, the ones between by the ramp, so the marching ants follow the
  half-way line and commands blend through the closeness. The dialog starts
  from the Eyedropper's color (pick it on the picture first, or choose one
  in the dialog) with a fuzziness of 1 to 255 (40 to start; the last one is
  remembered), OK and Cancel (Enter, Esc). Nothing close enough deselects
  and says so, as Photoshop warns: "No pixels are close to that color. Pick
  a color from the picture with the Eyedropper, or raise Fuzziness.".
  One History step, "Select color range". Agents: `select {shape:
  color_range, color: "#rrggbb" or x, y to sample, fuzziness}`, with the
  usual mode and feather. Saved selections come later.

- **UX-151 Save and load a selection.** Select › Save selection…
  keeps the current selection under a name (offered as "Selection 1", "2",
  …; one already kept under that name is replaced), as it is, soft edge and
  all; Select › Load selection › lists the names and brings one back as a
  history step ("Load selection Mask 1"). Saving is not a history step and
  does not change the picture; the kept selections live with the open
  picture and are not written to files yet (Photoshop keeps them as alpha
  channels in PSD and TIFF; ours). Save is unavailable with no selection;
  Load is unavailable with none kept. Agents: `select {shape: save, name}`
  (an error without a selection; the result lists what is kept) and
  `select {shape: load, name}` with the usual mode and feather (an error
  names the kept ones); `image_info` lists `saved_selections`. Together with UX-148 and UX-150 this
  completes the selection tools.

- **UX-152 Dodge and burn.** Adjust › Dodge and burn lightens
  (amount above 0, dodge) or darkens (below 0, burn) one range of tones by
  up to about two stops, as Photoshop's Dodge and Burn do: **shadows**,
  **midtones** (the default) or **highlights**, changing the pixels of that
  range most (a smooth bell around its center of lightness) and leaving the
  others alone; amount 0 changes nothing. Because the brush can use any
  operation as its effect (brush.md), picking Dodge and burn as the brush's
  effect is the painted tool: dodging with a soft brush along a face's
  highlights, burning the corners. Previews quickly on a smaller copy, as
  the other tonal adjustments do (UX-56). A clone stamp is not done yet.

- **UX-153 Photoshop curves files open as curves layers.** An agent
  can apply a Photoshop curves preset (`.acv`, version 1 or 4): `layer
  {action: add_curves_file, path}` adds one non-destructive Curves layer
  for each of the file's curves that changes something, for the composite
  and the red, green and blue channels (named "<file> (all)", "(red)" and
  so on), with the smooth curve through the file's points (the file stores
  output then input; they are read as input then output); identity curves
  add nothing and the result says so; a file that is not a curves file, or
  is cut short, says why and changes nothing. Alpha and spot curves are
  ignored. Levels (`.alv`), gradients, patterns, styles, brushes and
  Lightroom presets are not done yet, and a button in the Curves panel for
  people is the next step.

- **UX-154 A Load .acv… button in the Curves panel.** The Curves
  panel has **Load .acv…** beside its curve, which opens a Photoshop curves
  file and puts its first curve that changes something (the composite one
  first, else red, green or blue, switching the channel to match) into the
  panel's curve, to preview and Apply like any other; when the file holds
  more curves the message names the others and says an agent's
  `add_curves_file` adds them all as layers. An identity-only file, or one
  that is not a curves file, says so and leaves the curve alone. Works in
  the browser too (its file input takes .acv), and a .acv file dropped on
  the open Curves panel loads the same way.
  The same holds for each panel's own file: .alv on Levels, .grd on
  Gradient map and .cube on Color lookup, dropped in the browser or from
  disk on the desktop (a dropped .cube was opened as a picture and
  failed).

- **UX-155 A grid and snapping (first slice).** View › **Show grid**
  draws a grid over the picture, a line every 32 pixels by default
  (View › Grid spacing: 8, 16, 32, 64, 128 or 256), in dark and light so
  it shows on any picture; it is not part of the picture and never saved
  or exported. Cells under 6 screen pixels (zoomed far out) are not drawn.
  View › **Snap to grid and guides** puts the corners of a rectangle,
  ellipse or polygon selection drawn by hand on the nearest grid crossing
  (halfway rounds up); freehand, the wand and agents' selections are not
  snapped. The three settings are kept between sessions (`GRID`,
  `GRIDSIZE`, `SNAP` in the settings file). Rulers, draggable guides and
  snapping for Move and Crop followed; layer locks (L-18), clipping masks
  (L-19) and groups (L-100) came after.

- **UX-156 Photoshop levels files.** Like the curves files (UX-153,
  UX-154): an agent's `layer {action: add_levels_file, path}` reads a
  Photoshop levels preset (`.alv`, version 2: 29 records of input floor,
  input ceiling, output floor, output ceiling and gamma in hundredths,
  big-endian) and adds one non-destructive Levels layer for each of the
  master, red, green and blue sets that changes something, named
  "<file> (rgb)" and so on; defaults add nothing and the result says so;
  a file that is not a levels file, is cut short or has values outside
  Photoshop's ranges says why and changes nothing (a gamma beyond 0.1 to
  9.99 is clamped). The Levels panel has **Load .alv…**, which fills the
  panel from the first set that changes something (the master first,
  switching the channel to match) and names the others; a .alv dropped on
  the open Levels panel loads the same way. Sets 5 to 29 and the CS
  extension are ignored. Gradients, patterns, styles, brushes and Lightroom
  presets are not done yet.

- **UX-157 Lightroom presets.** An agent's `layer {action:
  add_lightroom_file, path}` reads a Lightroom preset (`.xmp`, Camera Raw
  settings as `crs:` attributes) and adds non-destructive layers from its
  2012-process settings, named "<preset name> (<operation>)": **Light**
  (exposure in stops, contrast, highlights, shadows, whites, blacks),
  **Clarity**, **Vibrance** (vibrance and saturation), **Vignette** (amount
  and midpoint) and **Grain** (amount, size and roughness, the size scaled
  from Lightroom's 0 to 100 to our 1 to 10). Settings of zero add nothing.
  What the preset holds beyond (tone curve, HSL colors, white balance, color
  grading, sharpening, noise reduction, camera profile or look table) is
  named in the result as not applied, since our controls differ. A preset
  from the older 2010 process, whose settings mean something else, or a
  file with no Camera Raw settings, is refused with the reason. This is an
  approximation of Lightroom's rendering, not a copy: the same numbers give
  a similar, not an identical, look. A way for people to import presets into
  Looks is the next step; gradients, patterns, styles and brushes are not
  done yet.

- **UX-158 Import a Lightroom preset as a look.** The Gallery's
  Looks header has **Import**, which opens a Lightroom preset (`.xmp`); an
  `.xmp` dropped on the window does the same. Its 2012-process settings
  (UX-157: Light, Clarity, Vibrance, Vignette, Grain) are saved as a look of
  your own, named after the preset (its own name, else the file's), which
  then shows in the Looks grid among yours and is applied like any look. The
  message names the look and what the preset held that is not applied (tone
  curve, HSL, white balance, color grading, sharpening, noise reduction,
  profile); a preset that changes nothing Pixtorium applies, an older-process
  one or a file that is not a preset says why and makes no look; a name that
  is a built-in look's is refused (UX-142). The look is an approximation of
  Lightroom's rendering.

- **UX-159 Rulers and guides.** View › **Show rulers** draws rulers
  along the top and left of what is in view, in image pixels, labeled
  every 1, 2, 5, 10, 20, 50 … pixels so that labels are at least 50 screen
  pixels apart. View › **Add guide…** asks for a vertical or horizontal guide
  and its position in pixels (an empty or non-numeric position keeps the
  dialog open); guides are drawn in cyan across the picture, kept with the
  open picture (not written to files) and not history steps; View › **Clear
  guides** removes them all. With **Snap to grid and guides** on, the corners
  of a hand-drawn rectangle, ellipse or polygon land on a guide when one is
  within 8 screen pixels in that direction, else on the grid (UX-155).
  Dragging guides out of the rulers and snapping for Move and Crop
  followed; layer locks, clipping masks and groups came after.

- **UX-160 A Photoshop Hue/Saturation layer imports as Hue / saturation.**
  A PSD's Hue/Saturation adjustment layer used to become
  a Hue / saturation layer for the hue plus a Vibrance layer for the
  saturation, an approximation that also lost "taking color out keeps
  lightness". Since UX-147 the Hue / saturation panel's saturation is
  Photoshop's, so the hue and the saturation (-100..100, as -255..255) come
  in as one Hue / saturation layer, and the lightness as before. The open
  note says "approximated" only for a saturation boost; taking color out is
  exact (a saturation of -100 turns pure red into mid gray).

- **UX-161 A zoomed-out picture is shown as a correct downscale.**
  The canvas drew a picture zoomed out to a half or less by sampling its
  texture with bilinear filtering and no mipmaps (the wgpu backend has
  none), which skips source pixels: thin lines and fine texture came out
  harsher than any correct downscale of the same pixels (a tester compared
  the editor at 36 % with a file and found the effects weaker in the file;
  simulated on their picture, edge contrast read 24 to 31–37 against a proper
  reduction's 24, 41 in the screenshot). From a zoom under 1/2 the texture
  is now the picture averaged in k × k blocks, k the largest whole number
  with zoom × k ≤ 1 (so the screen shows it at a half to whole size and the
  sampler never skips pixels); it is rebuilt when k changes, and painting
  while zoomed out updates only the blocks that changed. At 1/2 and up it
  is the picture as before; a picture beyond the GPU's size limit keeps its
  own reduction (UX-17). Nothing about the picture's pixels, selections or
  files changes.

- **UX-162 A guide is pulled out of a ruler.** With the rulers
  shown, pressing on the top ruler and dragging onto the picture makes a
  horizontal guide, and the left ruler a vertical one, as in Photoshop. A
  cyan line follows the pointer; the guide stays where it is let go, at a
  whole picture pixel. Letting go on the ruler or outside the picture makes
  none. The rulers take the press, so no tool starts a stroke from them.
  With Snap on, a guide pulled within a pixel of another lands on it. View
  › Add guide… still places one by number; Clear guides removes them all.

- **UX-163 Snap holds the crop frame.** With Snap on (View), dragging
  an edge or corner of a level crop frame lands the edge that follows the
  pointer on a guide (within 8 screen pixels) or a grid line, and moving the
  frame lands whichever of its two edges on each axis is nearer a line. A
  frame turned by the Turn grip is left alone. Snap off, or no grid and no
  guide in reach, leaves the drag as before.

- **UX-164 Picture zoom keys leave the interface size alone; the size is in
  View.** egui's own keyboard zoom scales the whole interface (fonts,
  buttons, spacing) on Ctrl and plus, minus and 0, the keys this program
  uses to zoom the picture, so every picture zoom also made the interface
  bigger, and the scale was saved between runs (a tester's window came back
  at 190 %, with huge fonts and the side panel at the bottom of what had
  become a narrow window). The built-in keys are off, the scale starts at
  100 %, and View › Interface size has Larger and Smaller (a tenth each,
  between 50 % and 300 %) and Normal interface size, for the session.
  The interface never grows past what the window can hold (at 190 %
  in an 832 × 545 window the menus ran off it and could not be opened): it
  stops where the window would be smaller than 640 × 480 points at that
  size (never below 100 %), and comes down to that when the window shrinks.
  Ctrl+K finds Larger interface, Smaller interface and Normal interface
  size.

- **UX-165 The Open dialog offers each file type (also shows what is
  read).** Besides "All images" (shown first), the Open dialog has a choice
  for each type Pixtorium reads: JPEG, PNG, WebP, TIFF, GIF, BMP, Targa,
  PCX, Photoshop (PSD, PSB), OpenRaster, Camera RAW (DNG) and Netpbm, so the list
  itself says what opens. WebP files were missing from "All images" (the
  dialog hid them); they are in. One list feeds the dialog and the
  browser's file picker, and a test keeps it equal to the formats the
  program reads. In the browser, the picker for pictures also accepts
  `image/*`, so its file-type menu offers the browser's usual "Images"
  choice rather than only "Custom files"; the extensions stay for
  the types with no standard media type (HEIC, PSD, DNG, OpenRaster). In
  Chrome and Edge the picker is the browser's own file picker with types
  (`showOpenFilePicker`), so its menu lists "All images" and each type by
  name, as the desktop dialog does; Firefox and Safari have no such picker
  and keep the single combined choice (their file chooser takes only one
  list of types).

- **UX-167 Photoshop gradients (.grd) load into Gradient map.** The
  Gradient map panel has a **Load .grd…** button (and a .grd file dropped on
  the open panel does the same): the file's gradients with custom color stops
  (a Photoshop gradients file of version 5, Photoshop 6 and later) are read,
  the first fills the panel's stops at once, and when the file holds more a
  list beside the button chooses another. Color stops in RGB, gray, HSB and
  CMYK (the plain conversion) are kept at their positions; foreground and
  background color stops are black and white; transparency stops, noise
  gradients and Lab or book colors are not kept, and the message names what
  was left. A wrong, old or damaged file says so; nothing panics. Parsed from
  the format's published description (tonton-pixel's file format pages), not
  yet checked against a Photoshop-made file: sample files would be welcome.

- **UX-168 An open panel hides the crop frame.** With the Crop tool
  chosen, opening an operation's panel (from a menu or Ctrl+K) shows its
  preview without the crop frame: the frame and its handles are not drawn,
  Crop's controls leave the top bar, a drag on the picture does not move or
  apply a crop, and the top bar and the status line say "Crop waits until
  the open panel is applied or cancelled". When the panel closes (Apply or
  Cancel) the Crop tool is as it was.

- **UX-169 Image › Canvas size.** As Photoshop's Canvas Size: the
  canvas gets a new width and height without resampling the picture, each
  side on its own (0 keeps it). An anchor (one of 9: the corners, the middle
  of each side, the center; center to start) says where the picture stays,
  so the canvas grows or is trimmed on the other sides. With Relative, width
  and height are pixels added to the current size, negative ones trim. New
  area takes a color (white to start) on the bottom layer and is transparent
  on the layers above; every layer and mask changes together (L-80). Nothing
  larger than 30000 pixels a side, and never empty. One History step,
  "Canvas size". Agents: `canvas_size {width, height, anchor, relative,
  background}`. The search finds it by "canvas", "extend", "expand" and
  "trim".

- **UX-170 Filters › Motion blur.** As Photoshop's Motion Blur: every
  pixel becomes the average of the picture along a straight line through it,
  `distance` pixels long (1 to 999, 10 to start), at `angle` degrees (−90 to
  90, counter-clockwise from horizontal, 0 to start), so the picture looks
  moved or panned. A single dot becomes an even line of that length and
  angle; a flat picture stays flat; distance 1 changes nothing. It works on
  the selection (the picture around it is read), stays fast on large
  pictures at any distance, and is one History step. Agents: `motion_blur
  {angle, distance}`. The search finds it by "motion", "movement", "panning"
  and "speed".

- **UX-171 Effects › Crystallize.** As Photoshop's Crystallize: the
  picture becomes irregular flat-colored cells about `cell` pixels across (3
  to 300, 10 to start), each the average color of the pixels in it, the
  cell outlines following a jittered grid (not squares, unlike Mosaic). The
  same picture and size always give the same cells, so undo, redo and an
  agent's replay match. It works on the selection (cells cut by its edge
  keep their color from the whole cell), and is one History step. Agents:
  `crystallize {cell}`. The search finds it by "crystal", "cells",
  "stained glass" and "polygons".

- **UX-172 Image › Lens distortion.** As Photoshop's Lens Correction
  › Remove Distortion: `amount` −100 to 100 (0 to start) straightens lines
  that a wide or tele lens bent: above 0 removes barrel distortion (lines
  bulging outward, as from a wide-angle or phone lens), below 0 removes
  pincushion (lines pinched inward). The middle of the picture stays put;
  the change grows toward the edges. `scale` (50 to 150 %, 100 to start)
  enlarges or shrinks the result, as Photoshop's Scale, to fill the frame or
  keep all of the picture; uncovered edges take the background color. The
  frame keeps its size; it works on the selection and is one History step.
  Perspective (keystone) stays its own command. Agents: `lens_distortion
  {amount, scale, background}`. The search finds it by "lens", "barrel",
  "pincushion", "fisheye" and "distortion".

- **UX-173 Filters › Dust & scratches.** As Photoshop's Dust &
  Scratches: each color channel of a pixel is replaced by the median of the
  square around it, `radius` pixels each way (1 to 100, 1 to start), but only
  where it differs from that median by more than `threshold` (0 to 255, 0
  to start), so dust, specks and thin scratches on a scan go while texture
  that differs less than the threshold stays. Raise the radius until the
  dust is gone, then the threshold until the texture comes back. Edges
  repeat the border pixels. Large radii take longer (the median slides, so
  the time grows with the radius, not its square). Works on the selection,
  one History step. Agents: `dust_and_scratches {radius, threshold}`. The
  search finds it by "dust", "scratches", "specks" and "scan".

- **UX-174 Filters › Remove JPEG artifacts.** As Photoshop's Reduce
  Noise › Remove JPEG Artifact: the square blocks a heavily compressed JPEG
  shows in skies and skin are smoothed away. The 8 × 8 block grid is found
  from the picture itself (where the steps between neighbors are strongest),
  so a cropped JPEG, whose grid no longer starts at the corner, works too; a
  picture with no block grid is left as it is and says so. Across each block
  edge a step smaller than `strength` allows (0 to 100, 50 to start) is
  spread over three pixels each side; larger steps are real edges and stay.
  Ringing around edges is not treated. Works on the selection, one History
  step. Agents: `jpeg_artifacts {strength}`. The search finds it by "jpeg",
  "blocks", "blocky", "compression" and "artifacts".

- **UX-175 An operation that cannot run says why and records nothing.** When
  an operation's panel cannot make its preview (the picture does not suit
  it, such as Remove JPEG artifacts on a picture with no block grid), the
  preview is not the unchanged picture: the status line says the preview
  could not be made, and Apply runs the operation, which says why, records no
  History step and does not say "Applied". Before, the unchanged picture
  stood in for the preview, and Apply recorded a step that changed nothing
  under "Applied …". A failed Apply leaves the panel open, pinned or not,
  with the same settings, so they can be changed and tried again, and shows
  the reason as an error in the panel itself, under its buttons, in the
  error color, until the settings change or the panel closes (product
  owner, 2026-10-17: "Don't close the panel, throw a visible error";
  spec/Panel.agda, apply-failed).

- **UX-176 The brush has a blend mode.** As Photoshop's brush Mode:
  beside the brush's shape and softness, a Mode list with the blend modes of
  layers (Normal to start). The brush's effect is blended onto the picture
  by that mode before it is painted, so Color recolors while keeping each
  pixel's light and shade, Darken never brightens, Lighten never darkens,
  Luminosity changes only the light. It is kept for the session. Effects
  that are worked out along the stroke itself (gradients, deformations,
  flips, Move) paint as Normal.

- **UX-177 The Ruler tool measures.** As Photoshop's Ruler tool: drag
  on the picture to lay a line; it stays drawn, and the status line gives its
  length in pixels, its angle (degrees, counter-clockwise from horizontal,
  −180 to 180) and its width and height (ΔX, ΔY), while dragging and after.
  A new drag replaces the line; Clear removes it. Straighten (as
  Photoshop's Straighten Layer) turns the picture so the line becomes level
  or upright, whichever is nearer, cropping the empty corners, one History
  step through Image › Straighten. The Ruler's key is R.
  Measuring changes nothing in the picture and is no History step. The
  search finds it by "ruler", "measure", "distance" and "angle". (Area,
  perimeter and calibration to centimeters are not offered yet.)

- **UX-178 File › Batch convert (desktop).** As Photoshop's Image
  Processor: a folder of pictures in, converted copies out. The dialog takes
  a source folder and a destination folder (Choose… or typed), and the
  export settings of File › Export (a ready-made setting such as "Web (JPEG,
  2048 px)", the format, the quality and the longest side; a picture is
  never enlarged). Every picture Pixtorium reads in the source folder (not
  its subfolders) is opened, scaled and written to the destination as
  <name>.<format's extension>; the originals are never touched, and an
  existing file is never overwritten (the copy gets " (1)", " (2)" …). A
  progress bar shows how far it is and Stop ends it after the current file;
  at the end it says how many were converted and names each that failed,
  with why, while the rest still convert. A macro (UX-202) can be chosen,
  as the Image Processor's Run Action: it plays on each picture before the
  copy is written, and a picture it cannot do fails with the step and why.
  Agents: `macro {action: "batch", name, from, to, format, quality,
  long_side}`. Not in the browser (it has no folders).
  A cutout is a macro (#616): while recording, Select > Subject records
  the agent's `select` with the subject, and Remove background records that
  and a mask from the selection, so a folder of product photos can be cut
  out by playing the macro in Batch convert. Each copy keeps the name of
  its original.

  A picture that opens with a note (cut short, a TIFF of many pages, an
  animation) is converted all the same, and the summary names it with the
  note opening it gives ("…; 1 picture opened with a note:\nbroken.jpg: This
  JPEG file is incomplete…"), so a partial copy is never silent; the agents'
  `macro batch` reply is the same text.
- **UX-179 Saved brushes.** As Photoshop's tool presets: with the
  Brush tool, Save brush… keeps the brush as it is under a name: its effect
  (Color, Clone, Push, or any operation with its settings), size, shape,
  softness, mode and color. The Saved list in the brush's bar brings one
  back in one click and has a delete (×) beside each. A name used again
  replaces that brush. Saved brushes are kept in the settings, so they are
  there after a restart.

- **UX-180 The Gradient tool.** As Photoshop's Gradient tool (key G):
  drag on the picture from where the gradient starts to where it ends; it
  goes from the start color (the brush color) to the end color (white to
  start, its own swatch beside; ⇄ swaps them). Linear runs along the drag,
  Radial outward from its start, Reflected both ways from it. Before the
  start the start color, past the end the end color. It fills the selection
  (through its soft edge), or the whole layer, one History step "Gradient
  between points". Agents: `gradient_line {points: [[x0, y0], [x1, y1]],
  shape, from, to}`. The
  search finds it by "gradient", "fade" and "ramp".

- **UX-181 Color variation for the brush.** As Photoshop's Color
  Dynamics: with the Color brush, Variation in the brush's bar sets how much
  each dab's color may differ from the brush color: Hue, Saturation and
  Brightness, 0 to 100 % each (0 to start, which paints the color exactly).
  Each dab takes its own random amount within them, so a stroke looks
  painted rather than printed. Kept for the session. Turning the square
  brush's dabs is UX-203.

- **UX-203 The square brush's angle.** As Photoshop's brush tip
  Angle and Shape Dynamics: with the square brush, Angle in the brush's
  bar turns its dab (0 to 90°, 0 to start); Jitter turns each dab at random
  by up to that share of a full turn (0 to 100 %, 0 to start); Along the
  stroke turns each dab to the stroke's direction instead of the set
  angle. A round dab looks the same at any angle, so the button shows for
  the square only. Kept for the session.

- **UX-183 The tool bar never lays one control over another.** The
  selection buttons at the right of the tool bar (the selection's size,
  All, None, Invert) show only when the tool's own controls leave room for
  them; otherwise they are left out (Select has them too). Drawn into too
  little room they lay over the Brush's Save and Cancel and took their
  clicks. Short of room the selection's size goes first, the buttons
  after; at the usual window width (about 1060 points) every tool's
  options leave the buttons their room (the Shape tool's sliders are
  short; the rounded rectangle's corners pushed them out).

- **UX-182 Effects › Distort › Liquify.** As Photoshop's Liquify
  Forward Warp: with Liquify open, each drag on the picture pushes what is
  under the brush where the drag starts to where it ends; the push is
  strongest at the brush's middle and fades to nothing at its edge (`size`,
  5 to 500 pixels across, 100 to start), and `pressure` (1 to 100 %, 100 to
  start) sets how far of the way it goes. Drags add up, shown as arrows;
  Undo last takes back the last, Clear starts over (Photoshop's Reconstruct
  and Restore All); Apply makes it one History step. The other tools are
  UX-204. Agents: `liquify {pushes: [[x, y, dx, dy], …], size, pressure}`.
  The search finds it by "liquify", "push", "warp" and "reshape".

- **UX-204 Liquify's other tools.** Liquify's Tool, as Photoshop's
  tool bar there: Forward Warp (as UX-182); Pucker draws what is under the
  brush toward its middle and Bloat away from it, a little with each dab
  (a tenth of the way at full pressure); Twirl clockwise and
  counterclockwise turn it around the middle (10° a dab); Reconstruct
  paints the picture back toward the original; Freeze paints an area that
  no later stroke moves (full over the brush's inner half, soft at its
  edge) and Thaw clears it. Every tool but the warp dabs along a drag
  every half brush, and once for a click. Strokes add up in order, shown as
  arrows (a click as a dot); Undo last takes back the last. Agents:
  `liquify {strokes: [[tool, x, y, dx, dy], …]}`, tool 0 to 7 in that
  order (older `pushes` still work). The search also finds it by
  "pucker", "bloat", "twirl" and "freeze".

- **UX-184 Effects › Artistic › Hot wax.** Each pixel is mixed with the wax color by
  `coating` percent (0 to 100, 50 to start; the color black to start), then darkened by the picture's
  edges, found by a Sobel operator whose taps are 2 pixels apart on the
  grey copy: o = ((c·(100 − k) + F·k) / 100) · (255 − e) / 255, every
  division truncating. Pixels
  beyond the picture's border repeat its edge rather than count as black,
  so a whole-picture run has no dark frame. Works on the selection, one
  History step. Agents: `hot_wax {coating, color}`.

- **UX-201 Adjust › Tone › Smart tune.** One step that corrects a picture by its
  kind, chosen from a list (Auto levels to start):
  Auto levels (each channel stretched so that 0.5 % of the area's pixels
  fall beyond each end), Auto colors (each channel's mean and spread
  brought to the three channels' common ones, then stretched), Auto
  contrast (one stretch for all channels from the averaged ends, keeping
  the hue), and seven scenes with a fixed tone curve through five points:
  Light shadow, Inside flash, Inside room, Heavy shadow, Daylight bright,
  Faded and Daylight cloudy. The statistics come from the selection's area
  (the whole picture without one); the arithmetic is integer, with
  the floating-point steps in a fixed order. A
  channel with one value only is left as it is (a uniform picture stays
  as it is), and Auto colors leaves a channel with no spread alone and
  balances the others. The panel shows the result live; Apply is one History
  step. Agents: `smart_tune {type}`.

- **UX-202 Recorded macros.** Edit › Macros › Record a macro keeps
  what is done next as steps, as Photoshop's Actions do (the status bar
  says "Recording a macro (n)"): an operation with its parameters and the
  panel's Blend, one of the built-in commands with its settings, Select
  all / none / invert, and the layer commands (new, duplicate, delete,
  order, merge, flatten, select, show/hide, rename, opacity, blend,
  adjustments, masks, text, move, locks, clipping, groups). A brush
  stroke, a paste, a generated picture or a drag in Layers is not kept
  (counted when the macro is named). Stop recording asks for a name and
  keeps the macro (in macros.json beside the settings; the browser's
  storage on the web); the name box, the Play items' tips and a stopped
  macro's message list the steps by the titles the menus and History use
  ("Brightness / contrast (basic), Vibrance / saturation"), never by the
  internal names (`a_step_is_listed_by_its_title`; QA of 0.7.3 saw "RgbTv,
  vibrance"); Play runs its steps one after another on the active
  picture, each as the step it was (heavy ones away from the page), and
  stops at the first that fails, saying which; Delete removes one. Each
  step is kept as what an agent would ask for (the `apply`, `select`,
  `layer` and `looks` tools), so agents and the assistant list, play and
  keep macros with the `macro` tool (a built-in command's step plays only in the
  app); `apply` takes the Blend as `blend` and `opacity`. A macro plays
  over a folder in File › Batch convert (UX-178). Ready-made
  macros come with it (UX-206); they are listed after the
  person's own and cannot be deleted.

- **UX-206 Enhance › Dust cleaner.** A tool for
  dust on scans. Dust: Dark (specks darker than around them, as on a print
  or slide) or Light (lighter, as on a negative; to start); Gap (1 to 50,
  17): how much darker or lighter a speck must be; Strength (1 to 10, 4):
  how far around it the repair looks. The picture's gray
  is halved by 2 x 2 averages; a half pixel is dust when it is more than Gap
  away from the median of the 7 x 7 around it; dust with more than 25 other
  dust half pixels in the 29 x 29 around it is a dark or light area, not
  dust, and is left alone; the dust found is grown by a pixel and each of
  its pixels is replaced, channel by channel, by the median of the
  (2 Strength + 3) square around it. It needs an area at least 30 pixels
  each way and says so. An odd last row or column is cleaned too,
  and the growth reaches the area's edge. Edit › Macros has the
  ready-made "Heavy black dust" and "Heavy white dust": the whole
  picture through the cleaner twice (Gap 20, Strength 5, then Gap 12,
  Strength 2). Agents: `apply {operation: dust_cleaner, parameters: {dust,
  gap, strength}}`, and the macros by name. The search finds it by "dust",
  "specks" and "spots".

- **UX-205 Effects › Stylize › Cutout.** The selection becomes a hole in the picture, and the picture's edge casts
  a shadow into it. Light from (0 to 360 degrees: 0 the top, 90 the left,
  45 to start, the upper left), Shift (0 to 100 pixels, 10), Blur (1 to
  50 pixels, 3), Opacity (0 to 100 %, 50), and Interior: Fill (a color,
  white to start), Keep (the picture as it is) or Transparent (only the
  shadow stays, as opaque as it is strong). The shadow's color is black to
  start. The selection is taken hard (half covered and
  more is in), blurred so it fades to nothing at Blur + 1 pixels, and moved
  Shift pixels toward the light; with nothing selected the whole picture is
  the hole. Transparent is refused on the bottom layer and on one with its
  transparency locked, with what to do instead ("choose Fill or Keep, or
  work on a layer above it"). The shadow's offset is exact and rounded
  (Angle 60, Shift 10 moves it by 5 pixels), values stay in the dialog's
  ranges, and the fill and shadow colors are the operation's own rather than the foreground and
  background colors. Agents: `apply {operation: cutout, parameters:
  {angle, shift, blur, opacity, interior, fill_color, shadow_color}}`. The
  search finds it by "cutout" (first, as its name), "hole" and
  "inner shadow"; "cut out subject" still finds Layer › Remove background.

- **UX-207 Enhance › Scratch removal.** A tool for
  scratches on scanned prints, slides and negatives. Scanned from: a
  Negative (to start; its scratches are light) or a positive print or slide
  (dark). Scratches: Brightness (to start), Color, or Both. Brightness
  scratches are thin lines in any direction found by eight 5 x 5 line
  patterns, kept when they are line-like at 9 x 9 to 17 x 17 and not lone
  specks, and grown by a pixel; color scratches are bluish lines on a
  positive (yellowish on a negative), found at half size by eight 7 x 7
  line patterns on the blue-yellow difference above its 7 x 7 median, and
  widened three times. Each scratch pixel takes the nearest clean pixel
  within two (not the corners), else the median of the 15 x 15 around it.
  It needs an area at least 30 pixels each way and says so. Detection
  and repair reach the area's edges, the color mask's
  edge ring and odd last row and column are treated as the rest, and a
  correlation of exactly half counts. Agents: `apply {operation:
  scratch_removal, parameters: {scanned_from, scratches}}`. The search
  finds it by "scratch removal" and "scratches".

- **UX-208 Image › Frames.** Frames and mats. The
  canvas grows by the frame and the mat on every side, and they go on a new
  layer "Frame" above the active one, with a hole over the picture (the
  picture is never covered). Frame: a texture of wood and nature (Bark 1,
  Bark 2, Frost, Grains, Grass, Ice, Pine, Winter), paper (Bonedry, Crinkle,
  Crumple, Green, Mirage, Mohave, Rainform) or stone (Agate, Amethyst,
  Anthracite, Clay, Granite, Malachite, Marble, Stone), or none; Shape
  Flat, Notched or Round; Size Small, Medium or Large (1/32, 1/16, 1/8 of
  the picture's long side). Mat: None (to start), Small, Medium or Large
  (the same fractions); one of 21 textures (Plain to start) times the mat
  color (white to start). Light from the top left (to start), top right,
  bottom right, bottom left or the center. Each side of
  the frame is its own turned copy of the texture, shaded across the member
  by the shape's profile so the moulding looks lit from the light's side,
  stretched across the member and repeated along it in whole copies that
  fill the side exactly, with the corners mitred; the mat is tiled, with a
  4-pixel beveled cut edge lighter on the sides facing the light. A
  picture narrower than the frame is wide works, and the row above and the
  column right of the picture are mat like the others. With
  neither a frame nor a mat it says to choose one. The panel's preview
  shows the true proportions. Agents: `apply {operation: frame,
  parameters: {frame, shape, frame_size, mat_size, mat, mat_color,
  light_from}}`. The search finds it by "frame", "frames" and "mat".

- **UX-209 Fill › Picture hose.** A stamp brush.
  With its panel open, each drag on the picture is a stroke (its path
  drawn as it goes; a click is a stroke of one point), and the preview
  shows the stamps; Undo last takes back the last stroke; Apply makes them
  one History step. Set: Flowers (to start), Leaves 1 and 3, Grass, Trees
  1 and 3, Fruits, Vegetables, Coffee, Cookies, Sport, Chairs and sofas
  (12 sets, 106 stamps with soft edges and shadows).
  Style: Incremental (to start: the chosen stamp, then the next, round the
  set, anew each stroke), Constant, Random, or Angular (the stamp by the
  stroke's direction; the first point lays none). Stamp (the one to start
  from), Spacing (1 to 250 pixels, 100), Size (5 to 300 %, 100), Opacity
  (1 to 100 %, 100). The first stamp lands where the
  stroke starts, then every pixel of the traced path is tried and a stamp
  lands where the straight distance from the last one reaches Spacing;
  stamps of a stroke cover one another, and the strokes are laid on at
  Opacity. From Photoshop's Shape Dynamics: Size jitter (each stamp up to that much smaller) and Angle
  jitter (turned at random, up to that share of a half turn), both 0 to
  start. On a transparent layer the stamps are what the layer gains; with a
  selection they land only in it. Agents: `apply {operation: picture_hose,
  parameters: {strokes: [[x, y, stroke], …], set, stamp, style, spacing,
  size, size_jitter, angle_jitter, opacity}}`. The search finds it by
  "picture hose", "stamp" and the sets' subjects.

- **UX-213 Explosions and collapses look natural.** Burst, Blot,
  Earthquake and Quicksands keep their radial remapping and their
  settings (Maximum, Dispersion, Number of peaks), but the reach in each
  direction is fractal noise around the circle instead of a row of evenly
  spaced, equal spikes: sharp, ridged spikes of many sizes for Burst and
  Earthquake, rounded lobes for Blot and Quicksands, the rays bending a
  little with the distance. Number of peaks sets how many large lobes,
  Dispersion how deep the valleys between them. A sample from beyond the
  area is reflected back into it, so no box of untouched picture shows
  around a collapse.

- **UX-214 Water paint drips, not waves.** Gravity, Wind and Wash out keep
  their settings and their scale (Density, Strength and their
  variations, Wash out's Angle), but the drips are fractal noise instead of
  a lattice of random vectors (which showed as a row of equal waves): each
  drip's length varies smoothly across the flow and slowly along it, long
  drips rarer than short ones, with a sideways wander; nothing repeats. A
  fetch beyond the area is reflected back into it.

- **UX-215 Deformations' waves shift rows and columns.** As Photoshop's
  Wave: the horizontal wave shifts each row sideways by a sine of its
  height, the vertical wave each column up or down by a sine of its place
  across, so lines turn wavy; the amplitude (Distortion) and the number of
  waves keep their settings, and the picture does not fold into jagged
  repeated copies as the amplitude grows. A sample beyond the edge is reflected back into
  the area.

- **UX-254 Contrast spreads tones around the middle.** In Brightness /
  contrast (basic) (`brightness_contrast {contrast}`, −50..50, 0 unchanged)
  and in Hue / saturation (`hue_saturation {contrast}`, 0..100, 50
  unchanged), contrast pivots on mid-gray (128), as Photoshop's does: more
  contrast makes tones above the middle lighter and tones below it darker,
  less pulls them all toward mid-gray, and mid-gray itself never moves. At
  the lowest setting the picture is flat mid-gray (before brightness); at
  the highest the slope is 2. It acts on the color's brightness (HSV
  value), keeping hue and saturation. Before, contrast multiplied
  brightness: lowering it darkened everything to black and raising it only
  brightened (issue #465).
- **UX-255 A press that closes a menu only closes it.** With a menu, a
  list or a popup open, pressing on the picture closes it and the tools
  ignore that press and the drag that follows: nothing is drawn, selected
  or moved (a drag that closed the Kind list also drew a shape).

- **UX-260 A pinch only zooms.** On a touch screen two fingers on the
  picture zoom (and the view pans); they never also run the tool. When a
  second finger comes down during a drag the first one began, that drag
  is dropped with nothing recorded: no selection, no "Move layer", no
  shape, and a transform handle's change is taken back (a transform open
  before that drag stays as it was). The tools listen again once every
  finger is lifted. Fingers that meet at one point leave the zoom as it
  was (a pinch's ratio of no distance is not a zoom).
- **UX-373 The view zooms about the pointer and follows two fingers.**
  Ctrl + wheel and a pinch keep the picture point under the pointer (the
  fingers' midpoint) where it is on the screen; View › Zoom in, Zoom out,
  the zoom presets and their keys keep the point in the middle of the
  view. Two fingers on the picture or around it move the view with them
  (the first finger's drag does not move it a second time); one finger
  moves it only around the picture (UX-302). Finding (#561): a zoom kept
  the view's scroll position, so the corner of the picture stayed put and
  the spot being looked at slid away; two fingers zoomed but could not pan.
- **UX-374 Two fingers tapped undo, three redo.** Fingers that land on the
  view together (within 0.4 s of the first), hold still (none moves more
  than 10 points) and lift within 0.4 s of the first landing are a tap:
  two fingers undo and three redo, as Edit › Undo and Redo do, with the
  same guards (an open transform is closed first, as for the commands). The
  tools record nothing from the tap (UX-260). A finger that lands late,
  moves, or lifts late is a pinch or a drag, not a tap. A brush stroke a
  single finger began before the others landed stays as drawn (UX-260: the
  pinch ends it), and the tap then takes it back.
- **UX-375 Handles are finger-sized.** When the press on the picture is a
  finger's, a transform handle (M-8), a placed fragment's handle and a crop
  grip are taken from within 16 screen points (17 for the crop) rather than
  7 (8), and the Move tool's turn zone reaches 32 points outside a corner
  rather than 24; a short frame's inside still wins (M-8). With a pointer
  nothing changes. Finding (#561): on a tablet a 7-point handle under a
  finger was a matter of luck.
- **UX-376 A size the editor cannot hold is refused with the limit.** File ›
  New and Image › Size with a width and height past 100 megapixels say "A
  picture can have at most 100 megapixels; 20000 × 20000 would be 400."
  (the size's own megapixels rounded up, so one just over never reads as
  the 100 allowed); a zero side says "Width and height must be at least 1
  pixel." (`a_size_past_the_limit_is_refused_with_the_limit`,
  `a_new_picture_past_the_limit_says_the_limit`). Finding (QA of 0.7.3):
  both said "Incorrect parameters.", nothing of what was wrong. Opening a
  file past the limit says the same (every reader's size check, #606: it
  said "Unsupported sub format: 10001x10001 image is too large"; test
  `a_file_past_the_limit_says_the_limit`).
- **UX-377 The preview pill names the panel's button.** With the Brush tool
  and an operation that can paint, the panel's button reads "Use for brush"
  (B-3); the pill over the picture says "Preview: Blur — Use for brush or
  Cancel in the panel", not "Apply or Cancel". Finding (#602). Tested in
  `any_operation_can_be_the_brush_effect`.
- **UX-261 A macro never plays itself.** Keeping a macro that would play
  itself (a `macro play` or `macro batch` step naming it, directly or
  through other macros) is refused, naming the chain ("A → B → A"); one
  kept before this check is not played, from Edit › Macros, by an agent
  or in a batch, and says why. Macros playing other macros stop at 8 deep,
  in words. Finding (QA of 0.2.1): such a macro overflowed the stack and
  ended the program, and stayed in macros.json as a trap.
- **UX-258 Long status messages are whole on a phone.** In a window
  narrower than 700 points the status bar's message, notice or tool hint
  wraps onto as many lines as it needs, beside the zoom; wider, a long hint
  is cut with "…" and shown whole on hover. Finding (web QA, 390 points):
  "To add or change things in the picture, enter a Google key under
  Pictures…" and the tool hints were cut off, with no hover on touch.

- **UX-257 Swiping the options bar on a phone.** On a touch screen a
  finger swiping the options bar sideways scrolls it (UX-193), wherever it
  lands, a slider included: past a few points sideways it is a swipe, the
  slider gets back the value it had, and the bar's controls take nothing
  until the finger lifts. A tap still works the control under it. A
  finger's moves are not cancelled on the page (the browser listens to
  them passively), so the console stays quiet; the canvas keeps the
  browser from panning or zooming the page itself. Finding (web QA, Shape
  tool at 390 points): Width, color and Fill stayed off-screen, each swipe
  moved the Width slider, only the 4-point scroll bar scrolled, and each
  swipe logged "Unable to preventDefault inside passive event listener"
  ten times.

- **UX-256 Save As in the browser says what it cannot write.** A typed
  name whose extension Pixtorium cannot write (x.psd, x.heic) is not
  downloaded as "x.psd.png": the Save As window stays open and says
  "Pixtorium can't write .psd files. Use .png, .jpg, .webp, .tif, .bmp,
  .gif, .tga, .pcx, .eps, .svg, or .ora to keep the layers." A name with
  no extension gets .png; a "/" or "\\" in the name becomes "_", in the
  downloaded file and in the tab alike (it was "a_b.png" on disk and
  "a/b.png" on the tab).

- **UX-264 No keys the browser keeps.** On the web, menus, the command
  search and Help › Keyboard shortcuts show no key for New (Ctrl+N), New
  layer (Ctrl+Shift+N) or Close (Ctrl+W): the browser opens a window, a
  private window or closes the tab before the page sees them (as UX-29
  says for Ctrl+W). The commands stay in their menus.

- **UX-265 A longer language still fits.** Text is never cut off by the
  window's edge or by its panel, and never runs into its neighbor, however
  long the language makes it (German, Russian and French run 20 to 40%
  longer than English, and the pseudo-language 40%; LC-9). The layout
  gives way, not the words: the menu bar folds into one menu when its
  names no longer fit (not only under 700 points); the dock's tabs show
  only the open tab's name, the others as icons with their names on hover
  and for screen readers, when the names do not all fit, and the dock is
  then as wide as it can be (520 points), so its rows have room; the footer's Reset, Cancel and Apply wrap, Apply first, when they
  do not fit in one row, and Preview, Hold to compare and Split wrap as
  before; long descriptions and hints wrap; the tool options bars scroll
  sideways (UX-257), as does the phone's sheet (UX-39). Where English
  already fits, nothing moves. An e2e test (tests/l10n.rs) runs the menu
  bar, the status line, the dock with an open operation (sliders, choices,
  a histogram, a table), Layers, Gallery, History, Assistant and its
  settings, and the dialogs, in the pseudo-language at 640, 760, 900,
  1058, 1400 and 1920 points, and fails on any text outside the window
  (or, for the dock, within its frame's 8-point margin of the edge), on
  words of the menu bar or the status line that overlap, and on an Apply
  button out of reach. Finding (the migration): at 1400 points the
  Operation panel's Apply and the Assistant tab ran past the window.

- **UX-262 The command search finds the Layer menu.** Ctrl+K finds every
  Layer menu command by its name (New layer, Duplicate layer, Delete
  layer, Layer mask › Add from selection, Invert, Delete, Refine edge,
  Bring forward, Send backward, Group layer, Ungroup, Merge down, Flatten
  image, Create or release clipping mask, Match colors to layers below)
  and by people's words ("merge layers", "flatten", "add mask"), and runs
  it as the menu does; "transform", "rotate layer" and "scale layer" find
  the Move tool, whose frame does that (UX-253). Finding (web QA): "New
  layer" found Frames and Canvas size; "Merge down", "Duplicate layer",
  "Layer mask", "Group" found nothing; "Flatten" found only Oil paint.

- **UX-253 Transform handles on the Move tool (move-tool.md M-7 to
  M-14).** With the Move tool the active layer's content sits in a frame
  with eight handles; corners scale (Shift: freely), sides stretch, just
  outside a corner turns (Shift: 15° steps; a small turning arrow beside
  the pointer says so, as no turn cursor exists), inside moves. The first
  handle drag opens a transform shown live from the content as it was,
  resampled once however many drags follow; it closes as one History step
  on Enter, another tool, layer or image, or any command that touches the
  picture (zooming and the Help windows do not close it), and Escape or
  Undo cancels it **(ours: Photoshop waits for Enter or a click outside;
  ours commits by itself, the owner's rule of 2026-10-23)**. A text layer
  keeps its text through moves and proportional scales and the status line
  says when a drag would make it pixels; the position and image-pixels
  locks are said there too. With a selection on a pixel layer the frame
  encloses the selection and a drag inside moves the selected pixels
  (Photoshop's Move tool), leaving the hole clear, white on the bottom
  layer. A group has no handles (its outline moves as before). Agents:
  `layer` action `transform`.

- **UX-252 The Shape tool.** Rectangles, rounded rectangles, ellipses,
  lines and arrows drawn antialiased on the active layer, for marking up a
  screenshot: [shapes.md](shapes.md) (S-1 to S-5). Key U, after Gradient
  in the toolbox; the options bar has the kind, the stroke's width and
  color, Fill with its own color, and the corner radius; a drag draws one
  History step named after the kind ("Rectangle", "Arrow"); Shift keeps a
  rectangle square, an ellipse round and a line at a multiple of 45°. A
  pixel edit as the Brush's (L-70): a text layer becomes pixels, on an
  adjustment layer nothing is drawn and the user is told to choose a pixel
  layer, inside the selection only. Agents: `shape {kind, points: [[x0,
  y0], [x1, y1]], width, color, fill, fill_color, radius}`; the search
  finds the tool by "arrow", "line", "box", "rectangle", "ellipse",
  "circle", "annotate" and "mark up".

- **UX-251 The generative panels (AS-88).** Generative fill, Generative
  expand and New from a description open a small window over the
  picture, titled with the command, with their fields, Generate (also
  Enter in the words field) and Cancel (also Esc). While the model
  works, the fields are disabled and a spinner says "Generating with
  <model>…"; Cancel stops waiting at once. A failure is said in the
  window, in words, under the fields. The command palette finds them by
  people's words: "generative fill", "fill with AI", "replace",
  "inpaint"; "generative expand", "outpaint",
  "uncrop" ("canvas", "border", "extend" and "widen" stay Canvas size's and
  Add border's); "text to image", "describe", "imagine",
  "generate a picture".

- **UX-250 Where the generative commands are.** Generative fill is in
  the Edit menu after Revert area (Photoshop keeps it in Edit);
  Generative expand in the Image menu beside Add border and Canvas size,
  which also grow the canvas; New from a description in the File menu
  after New from clipboard, with the other ways to start an image.

- **UX-249 A command with nothing to set closes the open operation.**
  Equalization, Auto levels, Flip and the other commands that run at once
  close the operation open in the panel unapplied first, as choosing any
  other operation does (spec/Panel.agda, open-op): Frames previewed, then
  Equalization, gives the picture equalized and no frame.

- **UX-248 Wood frames (owner, 2026-10-22).** Frames lists wood first:
  Oak (the default), Walnut, Cherry, Maple, Mahogany, Ebony and
  Driftwood, each in its wood's colors with grain running along each side
  and mitered corners (UX-247).

- **UX-247 Frames are drawn, not tiled (owner, 2026-10-22).** Each frame
  keeps its colors (Bark, Pine, Frost, Agate, Malachite, Marble…: the
  colors of its texture, in the same proportions) and gets a pattern
  drawn for the frame's size, so nothing repeats: wood grain and bark
  along each side, frost crystals, fibers, mottled or crumpled paper,
  agate bands, malachite rings, marble veins, speckled granite, worn
  stone. Each side is its own piece, meeting the next at a mitered
  corner. The frame's shape and the pattern's relief are shaded from
  Light from. Mats are unchanged.

- **UX-246 A preview of another shape fills its place.** When an
  operation changes the picture's proportions (Add border, Frames,
  Rotate, Canvas size…), the preview is drawn in its own proportions,
  fitted where the picture was, and nothing is drawn beside it (no dark
  backdrop as stripes on two sides).

- **UX-245 About says what sets Pixtorium apart, and where it comes
  from.** The About box (and the start-up splash, the same box) says that it
  paints with just about any effect, filter or transformation ("choose the
  Brush, then any command"), and gives its lineage in one sentence with a
  link to the predecessor's GitHub repository (W-5). The landing page leads
  its features with painting with any effect (the first card, twice as wide
  on a wide screen) and says it in the opening paragraph.

- **UX-243 Running paint.** The three wet-paint effects are one submenu,
  Effects › Artistic › Running paint: Drips (it was Water paint: gravity),
  Wind and Wash out; their titles are "Running paint: drips", "…: wind",
  "…: wash out", and "water paint" still finds them.
- **UX-244 Effects › Artistic › Watercolor.** The picture painted in
  watercolor, in its own colors (Painting › Turner is a watercolor in
  Turner's light): washes that keep to the picture's edges (Oil paint's
  edge-aware paint, UX-232) whose colors bleed into each other wet-in-wet
  (taken through a slowly wandering field) while their lightness, which
  carries the drawing, stays in place, so lines stay straight however wet; blooms in wide, even washes (a
  ragged patch, paler inside, darker at its edge); darker where a wash dried
  at its edge; pigment settling into the paper's grain, more in deep washes;
  transparent pigment over white paper (paper color × transmission ^
  amount), the lightest areas the paper itself, its tooth showing. Settings:
  Size (0 from the picture's size), Wetness, Edges, Granulation and Paper
  (0 to 100, 50 each), a seed. The search finds it first by "watercolor".
- **UX-416 Effects › Paper art › Loose watercolor.** The picture washed in
  quickly with a big brush (owner, 2026-11-18, from a friend's example):
  Watercolor's washes (UX-244), but large, the detail dissolved so only the
  big shapes and their edges remain (Looseness); broad straight drags of
  the brush, up and down or across, each smearing the washes along it in a
  band a few washes wide (Strokes); the pigment pooled unevenly over wide
  areas, deeper here and paler there, even where the picture is one color;
  and pale: much of the paper shows, the lights the paper itself
  (Lightness). Transparent pigment over white paper as in Watercolor, its
  dried edges and paper. Settings: Size (0 from the picture's size),
  Looseness, Strokes and Lightness (0 to 100; 50, 45 and 35, chosen
  over six varied photos), a seed. Next
  to Watercolor in the menu; the search finds it by "watercolor" and by
  "loose". Not in the spec: an effect's look, not a rule of the editor. The drags fade in and out across their
  width (owner, 2026-11-19, on the painted house at Size 15, Looseness 85,
  Strokes 25: straight, hard-sided stripes down the façade and the roof;
  the bands had switched on over a few pixels). Tested:
  `the_drags_have_soft_sides`.
  On a picture over 4 megapixels the washes and the drags across them, and
  the washes under the paper, edges and grain, are made on a copy half the
  size and enlarged (they are tens of pixels wide); the paper, dried
  edges, blooms, grain and pooling stay full size. 30 megapixels in 6.5 s
  instead of 15.6 (owner, 2026-11-20: "can it be accelerated?"); forced on
  three 1.6-megapixel samples, the worst case, the mean difference is 0.4
  to 3 levels.

- **UX-267 Effects › Artistic › Pastel.** The picture drawn in soft chalk:
  strokes that follow its shapes (their direction from where its edges run,
  a slowly wandering field where it has none), each averaging the colors
  along it without crossing the picture's edges, so the chalk blends softly
  and the edges hold; the chalk lighter and softer than the picture, each
  stroke a little lighter or darker than the next; how much of it sticks
  varies along the stroke and with the paper's tooth, so the paper shows
  through in broken grains, over a soft smudge of the same colors. The grain
  is a seeded hash of the pixel's place: the same picture and settings give
  the same pixels. Settings: Size (stroke width, pixels, 0 from the
  picture's size; scaled in a quick preview like Oil paint's), Detail (how
  much of the picture's detail the chalk keeps), Paper (how much the tooth
  shows through), Strength (how much of the result replaces the picture; 0
  leaves it as it was), each 0 to 100 (50, 50, 100), a seed. Selections and
  the Brush work as with any effect. The search finds it by "pastel" and
  "chalk".
- **UX-268 Effects › Artistic › Crayons.** The picture drawn with wax
  crayons on paper: parallel strokes in one direction (Angle, -90 to 90
  degrees from horizontal, 45), gently wandering, each one flat color across
  its width (the picture's color at the stroke's middle, made more
  saturated), in broken lengths with tapering ends; the more ink there is
  (dark or colorful), the more strokes, and dark colorful areas are gone
  over again at other angles (cross-hatching); how much wax sticks follows
  Pressure and the paper's tooth, which breaks the wax into grains, and the
  white paper shows between the strokes and through light areas. Settings:
  Size (stroke width, pixels, 0 from the picture's size), Length (1 to 100,
  40), Pressure (0 to 100, 60), Paper (0 to 100, 50), Angle, Strength (0 to
  100, 100), a seed; the same picture and settings give the same pixels. The
  search finds it by "crayons" and "wax".
  The description the panel shows and agents read says what it does:
  blended diagonal strokes that keep the edges, lighter softer color, the
  paper's grain showing through.

- **UX-271 Effects › Distort › Frosted window.** The picture seen through a
  window with frost on it (owner, 2026-10-25: "frosted window"; not the
  Glass effect's Frosted texture, which is the same everywhere). Frost
  grows from the edges and corners of the picture (or of the selection)
  and thins toward the middle; where it is thick the picture is blurred
  and bent a little by the crystals, whitened and tinted cold, with ice
  growing inward as ferns and catching the light (a highlight from the
  upper left); where it is thin or wiped the picture is sharp. The glass
  between the ice is clear (owner, 2026-10-26: "we wanted to have some
  see-through"): the picture is blurred and bent only where the ice is
  dense. The ice is fractal (owner, 2026-10-26: "real icing looks
  fractal", with photographs of frosted windows): crystals are stars of
  three to six arms, each arm a fern whose branches sweep forward at about
  25 to 45 degrees and carry twigs and finer twigs; they start scattered
  over the frosted glass and beyond its edge ("perhaps you should start
  outside the window"), so nothing lines the border and there are no rows
  of stems, most where the frost is thickest and smaller where it is thin,
  growing into a dense carpet where it is thick and standing apart where it
  thins. A branch that runs into another crystal's ice stops. Between the
  ferns a mottled, mealy film with holes, more of it where the frost is
  thick. The ice is blue in its body and white where it catches the light.
  Settings: Frost (how much frost, 0 to 100, 64; 0 leaves the picture as
  it was), Clear (how far the middle is clear of frost, 0 to 100, 30; 0 is
  frost all over), Wipes (how many strokes of a finger have wiped the
  glass clear, with frost heaped along their edges, 0 to 100, 30), Size
  (how big the crystals are, in pixels, 0 from the picture's size; above
  the picture's own size a crystal grows as a whole, owner, 2026-10-30:
  "at high the effect is not interesting": longer stems and wider spacing
  of the branches, the lines only a little thicker and the glass bent no
  more than before, so large crystals are large ferns, not a few fat
  blobs), Chill (how
  cold, blue-white the frost is, 0 to 100, 60), a seed; the same picture
  and settings give the same pixels. The search finds it by "frost",
  "frosted", "ice", "icy", "winter" and "cold window".

- **UX-273 Effects › Distort › Rippled glass.** The picture seen through
  hammered, rippled glass (owner, 2026-10-26, with two photographs of still
  lifes shot through textured glass: "I like the effect"). The glass is a
  field of height, rippled at a size of its own and warped so the ripples
  flow and fold; it acts as a field of lenses, so each pixel is taken from
  where the slope points, which bends and smears the picture along the
  ripples (liquid-looking edges, the picture still readable), and the
  surface catches the light from the upper left: slopes facing it lighter,
  slopes away darker, white glints along the crests. Settings: Size (the
  ripples' size in pixels, 0 from the picture's size), Strength (how far
  the glass bends the picture, 0 to 100, 50; 0 does not move it), Stretch
  (how much the ripples are drawn out into streaks running down the glass, 0
  to 100, 30; 0 is round, hammered glass), Shine (how much the surface
  catches the light, 0 to 100, 40), a seed; the same picture and settings
  give the same pixels. A new effect, not a change of Glass. The search
  finds it by "rippled", "hammered", "textured glass", "cathedral",
  "refraction", "shower" and "bathroom".

- **UX-274 Brush pressure.** The brush can be pressed harder or lighter
  (owner, 2026-10-26: "how difficult for us to support pressure pen?", then
  "do both, sequentially" and "I can try the trackpad first"). Where the
  pressure comes from is a setting in the Brush options row, **Pressure**:
  *Off* (the default: every dab is as big as the brush), *Speed* (the
  stroke's speed: slower than 3 brush widths a second is full pressure,
  faster than 40 none, followed smoothly; for a mouse or a finger, on every
  platform) or *Pen or trackpad* (the hardware's: a pen's force, a
  trackpad's click force, a browser's pointer pressure; full pressure when
  there is none). **Least** (0 to 100 percent, 20; shown when Pressure is
  on) is how small a dab gets at no pressure, as a share of the brush; the
  pressure sets each dab's size and runs smoothly along the stroke between
  the dabs, never under one pixel. It works for the Brush tool (every
  effect it paints with) and mask painting. A click is a stroke too. The
  setting is kept. Every hardware source reports into one place
  (`ui/pressure.rs`), so the brush does not care which it is. Sources:
  pen force from the system's touch events (Windows pens), the click force
  of a Force Touch trackpad (macOS), pointer pressure in the browser.

- **UX-275 Zero that means automatic reads "Auto".** A whole-number setting
  whose zero means "taken from the picture's size" (the size of ripples,
  crystals, strokes, drops, brushes) shows **Auto** in its slider at zero,
  not a bare 0 that reads as "none" (found in QA, Rippled glass). Typing
  "auto" (in the interface language) or 0 sets it. The hover help keeps
  the explanation.

- **UX-276 The Brush options strip is compact.** The strip must not run
  wider than a laptop window (owner, 2026-10-27: "this is way too wide. We
  need to figure out how to compact the strip"). The Size slider is short
  (110 points) and the Pressure setting is one combo that carries its own
  name ("Pressure: Off") instead of a label beside it, as do Shape (Round or Square) and Softness, and the effect
  chooser is narrower. In a window still narrower than the strip, the strip
  scrolls sideways instead of being cut off, and keeps its height (UX-32).

- **UX-277 Small text stays readable.** Small text (hints, the welcome
  step counter, the provider note, the note that the API key stays on the
  device) is 11.5 points, at least 85 percent of body text, not the toolkit's
  9 (found in QA: the key's privacy sentence was hard to read).

- **UX-278 A slider's name comes first in a tool strip.** In the options
  strip every control is named before it (Edge, Size, Pressure…); the
  sliders of Magic wand (Tolerance), Crop (Straighten), Spot healing (Size)
  and the shape tools (Width, Corners) had their names after the value box
  (found in QA). All now read name, then slider.

- **UX-279 The Assistant tab's intro does not run under its buttons.** The
  line saying where the assistant runs wraps in the room left of the
  Model settings and New conversation buttons, never beneath them, in the desktop and the web editor (found in
  QA: "…go to th" was covered by the gear).

- **UX-280 New image presets all show their size.** The presets of File ›
  New image are 640×480, 1024×768, 1920×1080 and 1000×1000, each named by
  its size (the last was called "Square", which said nothing of its size;
  found in QA).

- **UX-281 Menu items end with an ellipsis exactly when they ask.** A menu
  item that opens a panel for settings ends with "…", and one that acts at
  once does not; a test walks the Image and Effects menus (found while
  auditing for consistency; Paste, Paste with options and the generative
  commands, which open windows of their own, are the listed exceptions).

- **UX-282 Every control is named.** Every catalog operation's panel and
  every tool's options strip has only named controls (buttons, sliders,
  combos, check boxes), so assistive tools and the driver can find them; two
  tests walk them all (the prompt bar's field is the one known exception).
  A slider's name is a Title-case label to its left, as in every panel
  (the Paste panel's "tolerance" was lowercase and after the box;
  `paste_with_options_keeps_the_transparency_choices`).

- **UX-283 No two controls overlap.** In every catalog operation's panel
  no two controls (buttons, sliders, combos, check boxes, fields) overlap
  partly; a test walks them all (a marker on a button or a value box in a
  slider is nested, not an overlap).

- **UX-285 A long file name keeps its tab tidy.** A picture with a very
  long name has a tab that stays inside the window and does not overlap the
  next tab (a test opens one with a 200-character name).

- **UX-287 The command search finds the Help windows.** Ctrl+K lists
  Help › Welcome and setup, Send feedback, Keyboard shortcuts, Release notes
  and About, as it lists every other command (found in QA: searching
  "keyboard shortcuts" said "Nothing matches.").

- **UX-288 The shortcuts window fits a small window.** Help › Keyboard
  shortcuts is never wider or taller than the window: below 1000 points
  its two lists (Tools, Commands) stack, and what still does not fit
  scrolls (found when the command search began to open it: in a 640-point
  window with long words it ran 250 points off the screen).

- **UX-289 The command search finds the menu items that are no command.**
  Ctrl+K also lists File › Close, Reload and Batch convert (desktop),
  Select › Save selection, and View › Add guide, Clear guides, Show rulers,
  Snap to grid and guides and Operation panel, and does what the menu does
  (Save selection without a selection says "Select an area first."). The
  language sweep fails when a search it makes matches nothing. Themes, the
  language and the MCP switch are settings, left to the settings.

- **UX-290 The command search finds an operation by its title as typed.**
  Every operation is found by its own title, with the ampersand as the menu
  spells it: "black & white" and "dust & scratches" found nothing (the
  entries hold "and"). A test types every operation's title; the Gradient
  tool's operation and Pure deformation are found through their parents.

- **UX-291 People's words find Deselect.** Typing "deselect" (or "clear
  selection", "select nothing") in the command search finds Select › None
  (Ctrl+D) and does it; the words are translated like the other search
  words (found by trying everyday words in the search).

- **UX-292 Everyday phrasings find Rotate and Pixelate.** "Rotate left",
  "rotate clockwise" find Rotate; "censor", "redact", "hide" find Pixelate
  (found by trying about two hundred everyday words in the command search;
  the words are translated like the other search words).

- **UX-293 The search finds an operation by its title in every language.**
  In each language except Arabic (whose shaped text a test cannot type), every
  operation is found by its title as the language writes it, including
  Resize and Rotate, which are menu commands too (a test searches all of them).

- **UX-294 Looks in groups; more of the classics.** The Looks gallery has 45
  built-in looks in five groups, each shown by a chip in one row above the
  tiles: Color (vivid, punchy, bright pop, lo-fi, pink dusk …), Warm & cool
  (golden hour, sunset, warm glow, forest …), Film (portra, polaroid,
  seventies, cross process, soft vintage, hard film …), Mood (cinematic,
  moody, matte, dreamy …) and Mono (noir, ink, lunar, grit, cyanotype, sepia
  …), with All, and Yours when you have looks of your own. The thirteen added
  to UX-41's are the styles photo apps made familiar, under names of our own
  (no one else's product names): Bright pop, Lo-fi, Pink dusk, Warm glow,
  Forest, Seventies, Cross process, Soft vintage, Hard film, Ink, Lunar, Grit
  and Cyanotype. Each is made of develop adjustments only (UX-41), has the
  strength slider, shows in the Look operation's list in the same order, and
  is translated. No menu or toolbar gains an item: the gallery is the Gallery
  tab (and Ctrl+K "gallery"). Tests: every look is in a group and every group
  has looks; each look changes a picture visibly and no two look alike; the
  chips show and hide the tiles.

- **UX-295 Crop to a target: "Fit for".** The Crop tool's options have a
  "Fit for" choice next to Proportions, with Any size and eleven targets: Portrait
  post (1080 × 1350, 4 : 5), Square post (1080 × 1080), Story or Reel
  (1080 × 1920, 9 : 16), Video thumbnail (1280 × 720), Link preview
  (1200 × 630), Pin (1000 × 1500, 2 : 3) and (#614) Product photo
  (2000 × 2000), Passport photo 2 × 2 in (600 × 600) and Passport photo
  35 × 45 mm (600 × 771) and, for other countries, Passport photo 50 × 70 mm
  (600 × 840: Canada, Brazil) and 33 × 48 mm (390 × 567: China); the hover text says which services use each.
  A portal's own pixel and file-size rules win: Export's Fit to size (UX-378)
  brings the file under its limit. Choosing one sets the frame's proportions and the crop
  ends at exactly that size (scaled up or down, one History step "Crop"); the
  portrait / landscape button turns the target; choosing other proportions by
  hand clears it. A whole-picture frame with a target still crops (to fit).
  The `crop` operation gains `out_width` and `out_height` (0: as cropped; one
  of them keeps the proportions), so the assistant and agents can do the same.
  No menu gains an item.

- **UX-296 Watermark.** File › Export and Batch convert have a "Watermark"
  row: tick "Add a watermark" and give its text (a name, ©, an address), its
  place (a corner or the center), light or dark letters, size (percent of the
  picture's shorter side, so it looks alike on any picture) and strength. It
  is put on the exported copy after the scaling, with a soft shade so it reads
  on any picture; the picture itself and its file are not changed, and a
  transparent picture shows the letters. The text and settings are kept in the
  settings file (`[WATERMARK]`) and shared by Export and Batch convert; the
  tick is per export. Letters the font cannot draw are named. No menu gains an
  item. Tests: the letters land in their corner and nowhere else, scale with
  the picture and stay on it, an export carries it only when asked, a batch
  does, the settings round-trip, and the dialog's controls are named.

- **UX-297 The Looks are in a menu and found by their everyday names.**
  People call the one-tap styles filters, and a feature that is in no menu
  is not found. Filters › Looks… (the first item of the Filters menu) opens
  the Gallery tab at the Looks; it is the one menu item the Looks have (UX-294
  keeps the rest in the gallery). The command search finds the gallery by
  "looks", "filters", "presets", "photo filters" and "gallery" (not "vintage" or "black and white": those find their operations first),
  and calls it "Panel › Looks and effects gallery". Tests: the menu item
  opens the Looks; each of those words finds the gallery.

- **UX-298 Text styles.** A text layer can be dressed: an outline (its width a
  percent of the size, with its color), a soft shadow (strength) and a rounded
  plate behind it (strength and color), for a meme's caption, a label or a
  badge. The text dialog's Style choice sets ready-made ones (Plain, Outlined,
  Shadow, Label, Sticker; Custom when changed by hand); "Style details" opens
  the three parts with their sliders and colors (a ready-made style takes its
  outline and plate color from the text's: the opposite of it, black around
  light letters and white around dark ones, so it shows whatever the text color
  is; #505), closed until wanted so the
  dialog fits a short window, and OK and Cancel stay in sight below what
  scrolls. The layer stays editable text (the style is kept in the session and
  by `set_text`), the assistant's `add_text` and `set_text` take `outline`,
  `outline_color`, `shadow`, `plate` and `plate_color`, and a text-shaped
  selection is of the letters alone. Tests: the three parts add what they
  name, the style round-trips through JSON and sessions, and the dialog's
  controls are named and change the layer.

- **UX-299 New collage.** File › New collage… (one item, after New from a
  description) lays several of the open pictures out in a template on a new
  canvas: ten templates (two or three across or stacked, four, six across or
  down, nine, one large with two small, one wide with two below), drawn as
  small buttons named by what they are; a canvas size (Square 1080 × 1080,
  Portrait 1080 × 1350, Story 1080 × 1920, Landscape 1920 × 1080, or any
  size); the gap between pictures, the margin, the corners' radius and the
  background color. The open pictures are listed in tab order with a tick each
  (all up to nine are ticked); the first go in the first places, extras are
  left out (said in the window) and places with no picture stay empty. The
  result is a new picture with the background and one layer per picture, each
  covering its place (scaled to cover, centered, the extra cut away, with the
  rounded corners), so each can be moved or edited afterwards; the pictures
  that went in are unchanged; a picture's own transparency is kept (a
  transparent PNG stays transparent in its cell, #506). The command search finds it by "collage",
  "montage" and "grid". Tests: the cells are inside the canvas and do not
  overlap at any gap and margin, the gap and margin are what was asked, each
  picture covers its cell and only it, rounded corners are transparent, extras
  and empty places, and the window makes the layers.

- **UX-300 Animated GIF and WebP from layers.** File › Export has GIF (next to
  JPEG, PNG, WebP and SVG). With GIF or WebP chosen and at least two visible
  pixel layers, an "Animation" row offers "Animate the layers" with the time
  of each frame (10 to 10000 ms, 200 to start) and the number of frames: each
  visible pixel layer is a frame, bottom first, shown alone, scaled to the
  longest side and watermarked as a still export is, looping forever. WebP
  frames are lossless with transparency; GIF frames have 256 colors and
  all-or-nothing transparency. With one layer, or the tick off, the export is
  one picture as before. The same works for Batch convert's pictures that have
  layers only through File › Export. Tests: a stack of three layers exports
  as a GIF and a WebP of three frames in order, with the delay; a hidden layer
  is not a frame; one layer is still; the dialog offers the row only for GIF
  and WebP with layers.

- **UX-301 Whiten teeth, Brighten eyes.** Enhance has two small portrait
  retouches that work on the selection (select the teeth or the eyes first).
  Whiten teeth pulls the yellow out (0 to 100, 60 to start) and lifts the
  lightness (0 to 100, 30), in OKLab, sparing red lips and gums and the dark
  between teeth. Brighten eyes lightens the whites and takes a little color
  out of them (0 to 100, 50) and adds local contrast to the iris and lashes
  (0 to 100, 30), leaving the dark pupil alone. The command search finds them
  by "teeth", "smile", "whitening", "eyes", "iris". Tests: a yellow tooth
  color loses its yellow and gains lightness while a lip color stays,
  nothing asked changes nothing, the whites lighten and a pupil stays, an
  edge gains contrast.

- **UX-303 Color mixer: hue, saturation and luminance per color.** Adjust ›
  Color › Color mixer (`color_mixer`) has, for each of eight color ranges
  (reds, oranges, yellows, greens, aquas, blues, purples, magentas), a hue, a
  saturation and a luminance slider, −100..100 (24 sliders; every step 0 is
  the picture as it was). The ranges are bands of the perceptual hue (OKLCh)
  whose weights add up to one and ease into each other, so no seam shows
  between two ranges. Hue turns a range up to 30° either way; saturation
  scales its chroma (−100 is gray); luminance lightens or darkens by up to a
  quarter of the lightness scale. Grays and near-grays stay as they are. It
  is an adjustment like the others (selection, adjustment layer, the
  assistant and `apply`). Found by the review: the most used color tool for
  landscapes and portraits was missing (#503). Not done: a targeted tool that
  drags on the picture. Tests: the weights add up to one at every hue; a
  range changes and the others and the grays do not.

- **UX-310 Export fits a narrow window.** File › Export holds in a window as
  narrow as a phone's (390 points): the dialog is at most the window's width
  less a margin, its Format choices wrap onto more lines, and every control
  (the Export button too) lies inside the window. Finding: at 390 points the
  dialog was wider than the window, centered, so its left labels and the
  Export button were cut off. The same holds for New collage (its templates wrap), New
  (its sizes wrap), Color Range and Gradient. Batch convert, which is the
  desktop's, is not held to it. Test: at 390 points wide no control of these
  dialogs lies outside the window.

- **UX-309 A short description in a narrow window.** When the window is
  narrower than 600 points (a phone), an operation panel's description is
  its first sentence (or its first 110 characters), with a More button that
  shows all of it and a Less button that folds it again, so the controls
  and the histogram are in view without scrolling past a paragraph. A wide
  window shows the whole description as before. The Blend row's slider takes
  the room that is left, so it ends inside the window (no sideways
  scrolling). Not done (rest of #511): giving the panel more of the height.
  Tests: the first sentence is cut cleanly; at 390 points wide the long text
  is hidden and More shows it, and the Blend slider ends inside the window
  (#511).

- **UX-308 Output sharpening in Export.** File › Export has a Sharpen
  choice, None (the start), Low, Standard or High, applied to the copy after
  it is scaled and before the watermark: an unsharp mask at the copy's own
  scale (a gaussian of 0.7 pixel, amount 0.3, 0.6 or 1.0) that leaves
  differences under 2 levels alone, so flat areas and fine noise stay as
  they are. The original is not touched, and nothing changes unless it is
  chosen. `save_image` takes `sharpen` (none, low, standard, high) with the
  other export options, and names the choices when given another. Batch
  convert has the same choice. Tests: edges lift by level and flat areas and
  noise do not; the tool's option changes the copy and refuses a wrong
  value; the dialog offers the choice (#510).

- **UX-307 Show clipping.** View › Show clipping (also in the command search)
  paints the clipped highlights red and the clipped shadows blue over the
  picture, as the preview shows it while an operation is open (the picture
  itself otherwise): a pixel whose luminance is 253 or more, or 2 or less,
  the same count as the histogram's "Highlights clipped" and "Shadows
  clipped" (UX-305). Drawn at most 2048 pixels a side, a block marked if any
  pixel in it is, so a lone clipped pixel shows when zoomed out. It is a view
  setting, not saved with the picture or exported. A key like Lightroom's J
  is not given: J is the Heal tool. Test: the overlay marks near white red
  and near black blue, keeps a lone pixel when reduced; the menu and the
  command search toggle it (#500).

- **UX-314 Blur's focus only blurs.** The focus method of Blur has a
  slider from 0 (no blur) to 255 and starts at 64, a blur. It used to run from
  -255 (sharpening) to 255 and start at -64, so choosing Blur › focus
  sharpened the picture; sharpening is Unsharp mask's and Smartsharp's. A
  macro or an agent that gives the old `focus` operation a negative value
  still runs it as before, with a note that says so; Blur refuses a negative
  value.
- **UX-313 Phone width: an open operation gets more of the height** (issue
  #511, the part left after UX-309). Below 700 points the panel is a sheet
  under the picture; with an operation open it starts at 62 % of the window's
  height (45 % otherwise), so the histogram and the first control are in view
  without scrolling in a 390 x 800 window, and the picture above still shows
  the preview. The sheet can be dragged to another height as before; a height
  chosen with an operation open is kept apart from the one chosen without.

- **UX-312 Unsharp mask: Amount in step with the sharpening, Radius in
  fractions of a pixel, Threshold** (issue #502, found measuring a 60-level
  edge). The custom Unsharp mask adds back `gain x (pixel - blurred copy)`:
  **Amount** 0 to 300 % (default 80; 100 doubles an edge's contrast), so twice
  the Amount is twice the change and the top of the slider does not drive an
  ordinary edge to pure black and white; **Radius** 0.3 to 10 pixels,
  decimals (default 1; the blur is gaussian); **Threshold** 0 to 255 levels
  of lightness (default 0): a pixel whose lightness differs from the blurred
  copy by less is left as it is, so noise in flat areas is not sharpened.
  The window `size` of the old control is gone (an old macro that names it
  runs with the new defaults for the rest). The mild and strong presets stay
  exactly as C-2 says. The Sharpen brush uses amount 150, radius 0.8.

- **UX-306 Graduated and radial selections.** Select › Gradient… selects the
  area of a graduated or radial filter, soft, in one History step ("Select
  gradient", "Select radial gradient"), so that the adjustment that follows,
  or Add layer mask from the selection on an adjustment layer, changes only
  there and fades with it. Linear: Angle (degrees; 0 selects the top and
  fades downward, 90 the left; any angle follows a tilted horizon), Position
  (0..100%, where the middle of the fall-off lies along that direction, 50 the
  center) and Feather (0..100%: the width of the fall-off). Radial: Center x
  and y, Width and Height (percent of the picture's), Angle, Feather (how far
  in from the oval's edge the fade starts) and "Outside the oval". The last
  settings are offered again. The `select` tool has the shapes
  `linear_gradient` and `radial_gradient` with the same settings and the usual
  mode and feather. Not done: dragging the line or the oval on the picture
  (the dialog is numeric), and live handles after the fact; the mask is
  editable afterwards by painting, as any mask (#504). Tests: a linear
  gradient falls one way only, at the position, at any angle; a radial one is
  full inside, zero outside, and invert complements it; the dialog and the
  shapes through the tool.

- **UX-305 A histogram in the tone and color panels.** The panels of Light,
  White balance, Vibrance, Hue / saturation, Auto enhance, Look, Color mixer,
  Color balance and Clarity show a small luminance histogram of the picture
  as the preview shows it now (it follows the sliders; before a preview
  exists, the picture's own), and under it "Shadows clipped N%" and
  "Highlights clipped N%": the share of pixels at 0..2 and 253..255, in
  warning color from 1%. Levels and Curves keep their own, larger one. Not
  done: a per-channel option, and a key that paints the clipped areas on the
  picture (#500). Tests: the clipped shares at the ends of the histogram;
  Light shows both shares and they change when Exposure is raised.

- **UX-304 Reduce color noise.** Filters › Reduce color noise
  (`reduce_color_noise`) smooths the colored blotches of a high-ISO photo
  without touching lightness (so no detail is lost): Amount (0..100, default
  70: how much of the smoothed color replaces the original), Radius (1..30
  pixels, default 8) and Edge protection (0..100, default 50: how strictly
  only neighbors of a similar lightness and color count, so edges keep their
  color). The work is in OKLab, on its two color axes only. Measured on a
  photo with blotchy Cb/Cr noise (RMS 7.4 levels): 3.6 with the defaults,
  2.4 at full amount and radius 12, lightness unchanged (#501). Not done:
  a luminance/detail split in Reduce noise, and a strength that follows the
  picture's own noise. Tests: color noise falls on a flat field with
  blotches, nothing asked changes nothing, a red/blue edge stays red and blue.

- **UX-302 Move the view by dragging.** With the Space bar held (and the
  keyboard not taken by a text field), or the middle mouse button down, a drag
  on the picture moves the view over it, whatever the tool: the picture senses
  no drag then, so no selection, brush or crop is started, and the cursor is a
  hand (an open one, a closed one while dragging). Dragging a part of the
  canvas no tool takes also moves the view. "Space (hold)" is in the Keyboard
  shortcuts. (Not done: a Hand tool on H; the keyboard and the middle button
  cover it.) The observed state (`ui_state`) gives the view's middle in
  picture pixels (`view_center`). Test: at actual size on a picture larger
  than the window, a drag with Space held moves the view and selects nothing,
  and the same drag without it selects and leaves the view. #508.

- **UX-272 Effects › Distort › Random deformation: erosion.** Erosion eats
  the picture's detail away: each pixel is taken from a few pixels away in
  a random direction that changes slowly along rows and columns (Grain, the
  size of the ragged pieces, 1 to 64, 7), so edges and fine detail break up
  into ragged pieces. Strength (1 to 100, 50) sets the distance: below 4 it
  is none, about 3 pixels on average at 50 and about 6 at 100, where thin
  branches dissolve into dust (owner, 2026-10-25: "the effect is quite weak
  even on maximum"; before, the distance at 100 was under 3 pixels). A flat
  area has nothing to erode. Excitation and Ripples are unchanged.

- **UX-240 Effects › Distort › Pond ripples.** Rings spreading on still
  water from the middle of the picture (or of the selection), the picture
  seen as its reflection on them. The water's height is a sine of the
  distance from the middle (Rings: how many fit to a corner, 2 to 60, 14),
  rising over the first ring (calm at the very middle) and fading outward
  (Spread, 0 to 100, 60), its height set by Height (0 to 100, 50; 0 leaves
  the picture as it was). Seen at a slant, the rings are ellipses (Tilt, 0
  to 100, 55; 0 is from straight above, round). Each pixel shows the picture
  moved across its ring by the water's slope; slopes facing the light
  (above) are lighter, those facing away darker, and the crests glint
  (Shine, 0 to 100, 50). Reflections' Circular wave stays the plain
  geometric wave.
- **UX-241 Deformations is called Reflections.** Effects › Distort ›
  Reflections… (curved mirrors, waves, whirlpools: the picture reflected),
  the same in the filter layers and the search; "deformations" still finds
  it, and agents still call it `deform`.

- **UX-242 Pure deformation is not offered.** Its four styles (whirl,
  wave, concave and convex mirror; horizontal, vertical or radial) are
  Reflections' kinds again, so it is not in the menus, the search or the
  filter layers; `pure_deform` still runs, for macros and agents that use
  it.

- **UX-239 Black hole and Splash do what their names say.** They scattered
  single pixels (specks like dust). Now, in Effects › Explosions and
  collapses:
  - **Black hole**: a black disc in the area's middle (Size, 1 to 100 % of
    its shorter side, 15 to start) with a soft edge; around it the picture
    is bent as gravity bends light (a thin lens: at distance θ the picture
    comes from θ − θE²/θ along the same ray, θE growing with Pull, 0 to
    100, 60), so it appears turned over in a ring hugging the hole and is
    barely moved far out; Swirl (0 to 100, 50) turns it around the hole,
    more the closer it is; Ring (0 to 100, 40) is a warm ring of light just
    outside it.
  - **Splash**: the picture bursts outward from its middle: blown out and
    smeared along uneven rays (Size, 1 to 200 % of the area, 60, the
    reach; Streaks, 0 to 100, 60, how uneven), with liquid droplets flung
    past the burst (Droplets, 0 to 100, 40): teardrops with their tails
    toward the middle, each the color of the picture where its ray starts,
    shaded as a little dome lit from the upper left; a seed.
  The old Involve setting is left out with a note, so old macros still run.

- **UX-238 Effects › Distort › Rain.** The picture as seen through a window
  with rain on it. The water on the glass is a height field: fine beads of
  mist, then drops of many sizes (many small, a few large; the outlines a
  little irregular, large ones a little taller than wide). Some large drops
  have trickled down: a wavy trail above them of cleared glass with a thin
  film of water and small beads left along it, narrower toward its top.
  Between the drops the picture is blurred and a little hazy (Mist); along
  a trail it is clear. Through the water each pixel shows the sharp
  picture bent by the water's slope, by an amount that grows with the
  drop's size, so a drop is a small lens showing what is behind it turned
  over; darker toward a drop's rim, with a highlight from the upper left.
  Settings: Drops, Trickles and Mist (0 to 100: 50, 40, 50), Size (the
  large drops' radius in pixels, 0 from the picture's size), a seed.
  **Flooded (UX-270, owner, 2026-10-25: "even more flooded, so the rivulets
  distort the image geometry a bit"):** Streams, Flood and Warp (0 to 100:
  55, 50, 50) make it a flooded pane. Streams are long rivulets running
  most of the picture's height, wavy, narrow where they start, swelling
  and thinning as they go (heavier where water has gathered), many ending
  in a heavier head of water; each is a channel of clear glass whose
  rounded section is a long thin lens (the sharp picture bent sideways and
  turned over, darker at its sides, a highlight from the upper left).
  Flood is the sheet of water over the whole glass: the picture between
  the drops and streams is smeared downward as well as misted, a little
  hazy, with slow streaks of light and dark. Where water runs the glass is
  washed clear (owner, 2026-10-25: "when you have rivulets, you have less
  fog; the picture is visible, just distorted by the rivulets"): the more
  streams, the less Mist and the less smear, down to a fifth of the Mist at
  100 streams. Warp bends the picture's
  geometry around the streams (straight lines near a stream bow toward or
  away from it, by an amount that fades with distance), from the water's
  height smoothed over several stream widths; 0 leaves the geometry
  alone. No drops, no mist, no streams, no flood and no warp leave the
  picture as it was. The search finds it by "rain", "raindrops", "wet
  window", "rivulets", "streams", "flooded" and "downpour".

- **UX-216 Effects › Distort › Glass.** As Photoshop's Filter › Distort ›
  Glass: Distortion (0 to 20, 5), Smoothness (1 to 15, 3), Surface (the
  texture: Frosted, Blocks, Canvas, Tiny lens), Scaling (50 to 200 %, 100),
  Invert surface, and a seed. The glass is a generated height map
  (frosted: fractal noise; blocks: irregular beveled cells; canvas: a weave
  of uneven threads; tiny lens: a hexagonal array of round lenses), blurred
  by Smoothness; the picture is displaced along its slope, normalized so a
  Distortion bends every surface alike (about 1.6 pixels a step). A flat
  picture stays as it is (glass bends, it does not tint). Faceted glass
  (glass bricks) is unchanged. The search finds it by
  "glass", "frosted" and "lens".

- **UX-217 Filters › Pixelate.** The square-block filter is
  named Pixelate (Photoshop's Filter › Pixelate › Mosaic), so it is not
  taken for Mosaic tiles (UX-212); the search finds it by "pixelate" and
  "mosaic". Agents still call it `mosaic`, and macros replay it as before.

- **UX-220 Deformations and Rubber are in Effects › Distort.**
  Deformations… and Rubber come first in Effects › Distort (they
  were in Image, which keeps size, crop, rotation and flips); Rubber is
  listed once. The search finds them there.

- **UX-224 Flat color › Warhol.** A pop-art silkscreen, as his Marilyns:
  the smoothed picture in four tones at its own quantiles (22, 50 and 76 %),
  each part colored apart (warm, cool, neutral) in one of his palettes light
  to dark (Marilyn's pink, yellow and turquoise; orange and violet; lime
  and red; blue and gold; the seed picks one), the darkest tone printed in
  black ink slightly off register (Outline sets how far; 0 prints it in
  register). The search finds it by "warhol", "pop art" and "silkscreen".

- **UX-223 Flat color › Mondrian.** The picture as his rectangles: split
  again and again (7 times to start; Colors sets it) along the line whose
  two sides' colors differ most, weighted toward balance, down to a smallest
  cell (Simplify sets it), stopping where a rectangle is uniform; each
  rectangle in his palette by its mean (the darkest black, sparingly; a
  strongly saturated one the nearest of red, yellow and blue; the rest
  white or light grey), then one red, one yellow and one blue placed where
  the picture leans most that way among mid-sized rectangles, as he always
  placed them; black bars along every split (Outline sets their width; 0
  draws no bars). Scaled back without blurring the bars. The search finds
  it by "mondrian" and "de stijl".

- **UX-222 Flat color › Lichtenstein.** Pop art, as his comic-panel
  paintings: 7 areas to start, printed in his primaries (red, yellow,
  blue) and black and white only; a strong area is solid, a lighter or
  softer one Ben-Day dots of the nearest primary on white (a 45-degree
  grid, the dots covering 30 to 80 % by its tone), a grey one black dots,
  the darkest solid black; thick black outlines (the Outline setting, at
  least two pixels once it is above 0; 0 draws none). The search finds it
  by "lichtenstein", "pop art" and "ben-day".

- **UX-221 Flat color › Hokusai.** An ukiyo-e woodblock print, as Hokusai
  and Hiroshige: 9 areas to start, in the woodblock pigments muted as
  printed (Prussian blue, indigo, pale blue, ochre, vermilion, sage and
  deep green, brown; olive foliage counts as green), near-whites the warm
  paper; a thin blue-black key-block line around each area (half the
  Outline setting once it is above 0, at least one pixel; 0 draws no
  line); blue areas graded darker toward their top (bokashi, as the
  printer wiped the block); washi grain of long faint fibers over all. The
  search finds it by "hokusai", "ukiyo-e" and "woodblock".

- **UX-219 Effects › Artistic › Flat color.** The picture as areas of flat
  color, in two ways, each its own item: Matisse (his Fauvist paintings
  and cut-outs: few areas, 7 to start, in bold, nearly pure colors, the
  hues pulled toward a strong palette, olive to green, greys to warm pink
  and orange, shadows to violet and blue, all luminous, no outlines) and
  Tarkay (more areas, 12 to start, in rich jewel tones, the hues pulled
  toward ruby, amber, emerald, teal, sapphire, purple and magenta, each
  area held by a dark contour). The picture is smoothed keeping its edges,
  its colors gathered into a few (k-means), the areas' edges smoothed by a
  majority filter and small specks merged into their neighbors; the work is
  done at a reduced size and scaled back. Settings: Colors (0 to 24, 0 the
  style's own), Simplify (1 to 10, 4), Outline (0 to 10, 3; 0 draws no
  outline, and each style sets its width from it), Vivid (0 to 100, 60),
  and a seed. The search finds each by the painter's name.

- **UX-228 Painting › Turner.** Watercolor, as Turner's: soft washes (the
  picture softened, its values gathered toward a few) whose edges wander
  wet-in-wet; darker rims where a wash dried; pigment settling in the
  paper's grain, more in the deeper washes; transparent pigment over white
  paper, so the lights are the paper; the brightest lights his golden
  haze, the mid lights paler, the darks soft. No brush relief. The search
  finds it by "turner" and "watercolor".

- **UX-227 Painting › Munch.** Expressionist, as his Scream: long, wide,
  smooth bands (four to twelve brush widths long) rolling along a wave field
  laid over the picture's shapes, in two layers; thin paint; colors
  intensified, the lights in rolling bands of orange and blue (his skies),
  the shadows toward deep blue; dark contours on strong edges. The search
  finds it by "munch" and "expressionism".

- **UX-226 Painting › Signac.** Seurat's way made bolder, as Signac's
  divisionism: larger oblong dabs (a brush of the picture's long side over
  230) laid along the picture's flow, close together like a mosaic, in the
  Pointillist's pure pigments, more vivid, tinted toward white in light
  places and darkened in dark ones. The search finds it by "signac" and
  "divisionism".

- **UX-225 Painting › Cézanne.** His constructive strokes: short, broad,
  flat strokes (about twice as long as wide) laid parallel in patches,
  each patch one direction (mostly the diagonal, some nearly upright), in
  two layers coarse to fine, the finer only where the painting still
  differs; each stroke's color modelled warm in the lights and cool in the
  shadows, in an earthy key; a thin underpainting with the light ground
  glowing through. The search finds it by "cezanne" and "Cézanne".

- **UX-218 Effects › Artistic › Painting.** The picture painted with brush
  strokes, in three ways, each its own item: Impressionist (as Monet: short
  broken dabs in layers from coarse to fine, a finer layer only where the
  painting still differs from the picture, each dab's hue, saturation and
  lightness shifted a little, in a lighter key); Pointillist (as Seurat:
  dense round dots of a dozen pure pigments on a light ground, each one of
  the two pigments nearest the color there, chosen at random in
  proportion so the eye mixes them, tinted toward white in light places
  and darkened in dark ones); Van Gogh (long curved strokes along the
  picture's shapes, swirling along a slow vortex field where there is
  little structure such as the sky, in stronger color and contrast, dark
  contours on strong edges, thick impasto). Strokes follow the picture's
  structure (the smoothed structure tensor), the brush has bristles, gaps
  show an underpainting, and the paint's thickness is lit from the upper
  left over a canvas weave. Settings: Brush (0 to 64 pixels, 0 from the
  picture's size), Detail, Relief and Color (0 to 100, 50), and a seed.
  The search finds it by "painting", the styles, and the painters' names.

- **UX-212 Mosaic tiles, generated (Texture › Mosaic too).** As
  Photoshop's Filter › Texture › Mosaic Tiles: Tile Size (2 to 100 pixels,
  18), Grout Width (1 to 15, 2), Lighten Grout (0 to 10, 9), and a seed.
  Laid as a mosaicist lays tesserae (Hausner's decorative mosaics): the
  courses run along the picture's edges and echo them outward (the
  direction of the distance to the nearest edge; level courses where there
  are none); squarish tiles, each a little larger or smaller, are the cells
  of jittered centers under a square distance turned to the courses,
  relaxed four times so they settle into rows; each tile is the picture's
  mean color under it, varied a little as glass is, gently beveled under
  light from the upper left, in grout from dark (0) to white (10). Nothing
  repeats. Texture's Mosaic uses it (tiles of 12 times Size) instead of
  a repeated 8 x 8 tile. Pixelate's square Mosaic is unchanged.
  The search finds it by "mosaic tiles", "tesserae" and "tile".

- **UX-210 Craquelure, generated (Texture › Cracks too).** As Photoshop's
  Filter › Texture › Craquelure: Crack Spacing (2 to 100 pixels, 15),
  Crack Depth (0 to 10, 6), Crack Brightness (0 to 10, 9), and a seed. The
  crack network of old paint is generated, never a repeated tile: the
  borders of irregular cells in a space warped by fractal noise (broadly,
  so the islands vary in size and lean; finely, so the cracks are jagged at
  every scale while the islands stay polygons), with a finer network
  splitting some of the islands but not all; cracks vary in width, the
  paint lifts slightly at the islands' edges, and the relief is lit from
  the upper left. Nothing repeats at any shift. Texture's Cracks uses it
  (spacing 15 times Size, its relief by Strength) instead of a
  repeated 27 x 33 tile, which showed as a grid. The search finds it by
  "craquelure", "cracks" and "old paint".

- **UX-211 Effects are menu items, not a drop-down.** As Photoshop's menus
  (Filter › Blur › Gaussian Blur, Box Blur …): an operation whose choice is
  the effect itself is a submenu of its effects, and choosing one opens
  the panel set to it, titled with it ("Blur: Box"), with no drop-down for
  it. These are Texture (its effects straight in Effects › Texture, beside
  Craquelure), Deformations, Blur, Reduce noise, Random deformation, Pure
  deformation, Distort, Fill with textured color and Smart tune. A choice
  that is a setting of one effect (a gradient's shape, Levels' channel, a
  preset, Dust's dark or light) stays in the panel. The search lists each
  effect by name ("Effects › Texture › Cracks"); an operation's own default
  comes first, and a command named exactly as typed still comes before an
  effect ("canvas" is Canvas size). An effect with an operation of its own is listed once: Texture's
  Cracks and Mosaic are Craquelure and Mosaic tiles (UX-210, UX-212), and
  still run when asked for by name. Agents name the effect as before.

- **UX-187 Effects › Stylize › Buttonize.** Raises the selection
  like a button: a soft bevel follows the selection's own outline (not its
  box), lighter on the edges that face the light and darker on the edges
  opposite; the rest of the selection, away from its edge, is left exactly
  as it was. With nothing selected the whole picture becomes the button, so
  its own border gets the bevel. Light from (0 to 360 degrees,
  counter-clockwise from the right, 45 to start: the upper-right edges are
  lit), Border size (1 to 50 pixels, 10 to start: how wide the bevel is) and
  Contrast (0 to 100 %, 50 to start; 0 changes nothing). A soft-edged
  selection makes the bevel's shape from its more-than-half-selected part
  and blends the result through its soft edge. Agents:
  `buttonize {angle, border, contrast}`. The search finds it by "button",
  "bevel", "3d", "raised" and "emboss".

- **UX-185 Enhance › Remove reel scratches.** Removes the long,
  thin scratches that run across a scanned film frame. It looks along the whole selection (or the whole picture) for lines
  one or two pixels thick that stand out from the rows on either side,
  in strips 64 pixels wide; a line counts only when the strip beside it
  sees it too, so ordinary detail is left alone. Each line found, and one
  row on either side of it, is filled in smoothly from the clean rows above
  and below; nothing else changes. Negative (on to start) looks for light
  scratches, as on a scanned negative; off looks for dark ones, as on a
  print. Direction is Horizontal to start, or Vertical. The area must be
  at least 64 pixels each way; a smaller one is refused with a message
  saying so. Agents: `reel_scratches {negative, direction}`. The search
  finds it by "scratch", "film", "reel" and "lines".

- **UX-186 Enhance › Skin makeup.** Smooths and tones skin in a
  portrait, as a retoucher's skin softening: pixels are weighted by how
  close their hue, saturation and brightness are to the skin color, picked
  with the panel's color control (a light skin tone to start), so skin is
  worked on fully, colors near it partly and the rest of the picture hardly
  at all; grey pixels count by brightness and saturation, not hue. The
  skin is smoothed by averaging each pixel with its neighbors within 3
  pixels that differ from it by little, so blemishes and grain go while
  edges (eyes, lips, hair) stay; `smoothing` (1 to 10, 8 to start) sets how
  much difference still counts as little. Then `luminance` brightens or
  darkens the skin, `saturation` makes it more or less colorful (in %) and
  `redness` makes it redder or less red (each −50 to 50, 0 to start). The
  weights are feathered, so there is no visible border between skin and the
  rest. Works on the selection (the picture around it is read), one History
  step. Agents: `skin_makeup {skin, smoothing, luminance, saturation,
  redness}`. The search finds it by "skin", "portrait", "face", "smooth",
  "retouch", "blemish" and "complexion".

- **UX-188 The web build offers only what it can do.** What
  runs a model on this computer (Enlarge (AI), Lens blur, Remove object, the
  Object selection tool) is left out of the browser's menus, Ctrl+K search
  and toolbox, and its key (O) does nothing there; asked for by name (an
  agent, an old preset), it still says it needs the desktop app.
  Ctrl+K still finds Layer › Remove background in the browser, marked
  "(needs the desktop app)", and choosing it says so. Since UX-327 the
  commands are listed after all, marked, as a teaser: what is left out
  here is what cannot work, the Object selection tool's key and the panels.

- **UX-189 An operation never widens the side panel for good.** The
  side panel keeps the width it has (or the person gives it by dragging its
  edge); an operation laid out wider than that stacks its parts instead.
  Finding: the Deformations dialog put its list of kinds beside its
  sliders, about 500 points wide, which pushed the panel to its widest and
  kept it there, cutting its text on the left.

- **UX-191 Undo brings back the selection a step took away.** A
  step that changes the picture's size (Rotate, Add border) drops a
  selection that no longer fits; undoing it brings the selection back with
  the picture, and redoing takes it away again, since a history state
  holds the selection (spec/History.agda, "copy Photoshop"). Finding:
  after Select all, Rotate and Undo the picture was back but not its
  selection.

- **UX-192 A crop drag draws the area to keep.** With the Crop tool,
  while the frame is still the whole picture, a drag across the picture
  draws a new frame from where it starts (in any direction, kept on the
  picture and to the chosen proportions), and Enter crops to it, as in
  Photoshop ("draw a new cropping area, or drag the handles"). A frame
  already drawn moves when dragged inside, as before. Finding: the drag
  "moved" the whole-picture frame, which cannot move, so nothing changed.

- **UX-193 The tool options bar scrolls when it does not fit.** The
  bar under the menus keeps one row (UX-32); where it is wider than the
  window (a phone in landscape, 844 points across, with the Brush's
  settings) it scrolls sideways, so its last controls (Brush mode,
  Variation, Save brush…) can be reached. Finding: they ran past the
  screen's edge, out of reach.

- **UX-194 A failed save says why in words.** As opening does
  (UX-18), a save that fails names the file and says why in plain words,
  with the way out: a read-only file or folder ("Use File › Save As… to
  save it elsewhere"), a full disk, a folder no longer there; anything else
  in the system's words without its error number. Finding: "Can't save
  file: Permission denied (os error 13)".

- **UX-195 An operation that needs another picture waits for it.**
  Calculations, Stitch, Combine channels and Match colors need another
  open picture: until it is chosen the panel shows the picture as it is,
  Apply waits, and nothing says a preview failed; the picture choice is
  named by its parameter for assistive tools (UX-132). Finding: "The
  preview could not be made; Apply may say why." appeared at once, and the
  "Choose an open image…" box had no name.

- **UX-190 A panel that cannot preview says why.** When an operation
  cannot run on the picture as it is (too small, no JPEG grid, no selection
  to stroke), its panel says the operation's own reason at once, gone when
  the panel closes or a preview succeeds ("Remove reel scratches needs an
  area at least 64 pixels each way."), instead of "The preview could not be
  made; Apply may say why", which made the person press Apply to learn it. A
  reason not written for people keeps that plain fallback.

- **UX-196 A panel's Apply is always in sight.** The side panel's
  footer (Preview, Hold to compare, Split, Reset, Apply, Cancel) is pinned
  under its settings; when they are taller than the panel, only the
  settings scroll. As Photoshop's dialogs keep OK and Cancel visible.
  Finding (a tester, Chrome): in a short window the Curves editor filled
  the panel and Apply was far below it, so "the Curves button is
  inactive".

- **UX-197 A new image from the clipboard.** File › New from clipboard
  (also in Ctrl+K) makes a new image of the picture on the clipboard (a
  screenshot, an image copied in a browser or another program), whatever
  is open, keeping its transparency; it is not yet saved ("Pasted N").
  With no picture on the clipboard it says so. (Edit › Paste does the same
  when nothing is open, UX-3; with a picture open it places the paste on
  it.) The owner: "we don't have a way to create an image from clipboard.
  That's like table stakes."

- **UX-198 The Adjust menu fits on the screen.** As Photoshop's Image ›
  Adjustments groups its commands, Adjust shows its starting points (UX-10)
  and Levels, Curves and Hue / saturation, then three submenus: **Tone**
  (Brightness / contrast (basic), Auto levels, Equalization, Clarity, Dodge
  and burn, Threshold, Invert), **Color** (Color balance, Color mixer, Selective color,
  Channel mixer, Color grading, Monochrome, Gradient map, Match colors, Color
  lookup) and **Creative** (Vignette, Film grain, Glow, Halation). An
  adjustment not yet in a group follows at the end. The owner: "adjust
  opens a menu which is too long" (32 rows ran past a short screen); it is
  12 now.

- **UX-199 The tool buttons are whole.** The toolbox is wide enough for
  its buttons with the same margin on both sides, and its scroll bar shows
  only when a short window makes it scroll. Finding (the owner, web): the
  buttons' right edges were cut off (the toolbox was 48 points; the
  buttons need 36 plus 8 on each side).

- **UX-200 A large picture does not slow every frame.** With a large
  picture open, the menus and panels respond as quickly as with none: a
  frame does no work that grows with the picture unless the picture's
  view changed. Finding (the owner, web): the menus were slow with a
  picture open; each frame read every pixel's transparency (24 million
  for a 24-megapixel photo) to decide how to redraw, though nothing was
  redrawn.

- **UX-266 The toolbox groups its tools.** The toolbox has one slot per
  group of related tools, so it fits a window 545 points tall (down to the
  color swatch) without scrolling. The groups: Move; **Selection tools**
  (Rectangle, Ellipse, Polygon, Lasso, Magic wand, Object selection);
  Text; **Painting tools** (Brush, Spot healing); **Drawing tools**
  (Shape, Gradient); **Picking tools** (Eyedropper, Ruler); Crop. A slot
  shows the group's last used tool (the first until one is used, whichever
  way the tool was chosen: a click, a key, search). A group with more than
  one tool has a small corner marker on its slot; clicking the marker, a
  right click on the slot or a long touch opens a flyout beside it naming
  the group and listing its tools by name and key, and picking one uses it,
  shows it in the slot and shuts the flyout (so does Esc or a click
  elsewhere). The marker is named "More tools: {group}" for assistive
  tools. Every tool keeps its own key; pressing the key of the tool in use
  goes on to the next tool of its group (round to the first), so a repeated
  key cycles the group (Object selection is skipped on the web). Every tool
  stays in the command search and the Tools menu. The owner: "sidebar is
  way too tall. You need to start grouping" (the web build at 832 x 545
  cut the column after about 13 tools).

  Help › Keyboard shortcuts says it ("Press the key of the tool in use again
  to try the next tool in its group."), and so does the tip of a slot's corner
  mark, whose accessible name stays "More tools: …".
- **UX-315 The menus are grouped by what things do.** No menu is a long flat
  list: a top-level menu has at most 14 entries and a submenu at most 12.
  Eleven menus (File, Edit, Select, Image, Adjust, Filters, Layer, Effects,
  View, Agents, Help); Fill is Edit › Fill and Enhance is part of Filters.
  - **Edit › Fill**: Color, Fluctuated color, Gradient, Pattern, Fill with
    textured color, Rainbow, then Stroke selection and Picture hose.
  - **Image**: Size, Crop to selection, Canvas size, Enlarge (AI); Transform
    (Rotate, Flip horizontal and vertical, Straighten, the two Perspectives,
    Lens distortion); Add border, Frames; Duplicate area, Generative expand;
    Mode; Combine with another image.
  - **Filters**: Looks…, Blur (Blur, Motion blur, Lens blur, Soft focus),
    Unsharp mask, Noise & artifacts, Outlines & edges, then the retouching
    that was in Enhance: Retouch (Heal spots, Remove object, Red eye
    removal), Face & skin (Beauty, Reshape face, then Skin makeup, Whiten
    teeth, Brighten eyes; beauty.md), Restore
    (Dust & scratches, Dust cleaner, Scratch removal, Remove reel scratches,
    Demoire), and Custom filter.
  - **Effects**: Paper art (Watercolor, Loose watercolor, Pastel, Crayons,
    Hand drawing, Note paper, Page curl, Running paint), Paint & ink (Oil
    paint, Gouache, Soft paint, Painting, Graphic pen, Strokes, Engrave, Hot
    wax), Flat & graphic
    (Flat color with Posterize in it, Patches, Pixel storm, Cutout, Pixelate,
    Relief, Color relief), Mosaic & tiles (Mosaic 3D, Crystallize,
    Triangulate, Scatter, Buttonize), Warp & liquify, Water & glass
    (Reflections, Pond ripples, Faceted glass, Vitrage, Frosted window,
    Rippled glass, Rain, Glass), Texture, Explosions and collapses. (It had Artistic with 17 effects in a row,
    Stylize and Distort with 16.)
  - The command search shows the same paths, and finds every effect by name
    wherever it is. Layer › New filter layer is laid out as Filters and
    Effects are, and Layer › New adjustment layer (and the Adjustment button
    of the Layers panel) as Adjust is: the best starting points, the three
    most used, then Tone, Color and Creative (owner, 2026-10-30: "new
    adjustment layer menu is too long. Needs structuring"). Every operation the app offers is in some menu, and in only
    one (a test checks), so a new operation has to be given a place.
  The owner, on the menus: "Some of them are long and kind of
  disorganized... perhaps we can combine watercolor, pastel and crayons -
  they are all for on paper art." Owner, 2026-10-30: "mosaic & glass and
  water & glass are overlapping. pixellate can go to Flat": all the glass
  is in one submenu, Mosaic & glass became Mosaic & tiles, Pixelate is in
  Flat & graphic.

- **UX-316 Hand drawing is a drawing.** Effects › Paper art › Hand drawing
  draws the picture as a colored-pencil drawing: its edges are found and
  drawn as slightly wavering lines, heavier where the edge is sharper, each
  in the color of what it bounds (deepened to the darkness of a pencil), over
  paper that carries a faint wash of the picture's colors; the dark parts can
  be shaded with light hatching. It replaces the old filter of the same name
  (a local contrast stretch over a small window), which gave a rough sketch of
  noise and texture rather than of the subject.
  - Settings: Size (2 to 15, as before: the old macros that set `size` keep
    working), Lines (how many edges are drawn), Color (0 graphite gray, 100
    the picture's own colors), Wash, Shading, Wobble, Seed.
  - The scale follows the picture's size (a phone photo and a scan look
    alike), and the lines are judged against the picture's own strongest
    edges, so a soft scan and a crisp photo both get their drawing.
  - Only the selected area changes. The same settings and seed give the same
    drawing.
  - Checked by unit tests (a flat picture is paper, an edge becomes a dark
    line, the line takes the color it bounds, more Lines draws more, the
    selection and the seed are respected) and the golden fingerprint of every
    operation.
  The owner: "a cute one in the 90s, but it can be much improved: detecting
  the edges and drawing them with a correct color".

- **UX-317 Effects › Water & glass › Vitrage.** The picture as a stained-glass
  window (owner, 2026-10-30: "should we add something like Vitrage?"). The
  picture is cut into pieces of glass, the cells of scattered points; each
  piece takes the picture's average color there, made bolder and a little
  lighter or darker than its neighbors, brighter toward its middle as if lit
  from behind, and streaked like real glass; the pieces are held by a
  skeleton of metal (owner, 2026-10-30: "make sure Vitrage has the metal
  skeleton between the glass pieces"): dark lead bars, rounded across, lit
  from the upper left so each has a shaded side and a bright highlight,
  soldered into small domes where three pieces meet, with a shadow on the
  glass beside them. The lead's width follows the pieces' size (never less
  than 1.6 pixels), so a window of large pieces has thick bars.
  - Pieces are smaller where the picture has small details (owner,
    2026-10-30: "a variant of vitrage where small details would get a finer
    treatment"): the points are scattered closer together there, down to
    about a sixth of Size, so a thin branch or a face gets small pieces and
    thin lead while a sky keeps large ones.
  - Settings: Size (the pieces in plain areas, in pixels, 4 to 150, 32),
    Detail (how much smaller they get where there is detail, 0 to 100, 50;
    0 has all the same size), Lead (how thick the lines are, 0 to 100, 35; 0
    has none), Color (how bold, 0 to 100, 60), Light (0 to 100, 50), Texture
    (the streaks, 0 to 100, 40), a seed; the same picture and settings give
    the same pixels, and nothing outside the selection changes. The search
    finds it by "stained glass", "window", "church", "leaded", "panes".

- **UX-318 Problems are toasts, not a line of the status bar.** A problem
  (a file that does not open, a setting that is missing, an operation that
  cannot run) is shown as a toast: a card with a warning icon and the words,
  over the lower right corner of the canvas (never over a panel, so it
  hides no button), above the status bar, as wide
  as the words need up to about 460 points (the window's width less a margin
  on a phone, the words wrapping). It stays for ten seconds, longer while the
  pointer is on it, or until its dismiss button is pressed; a new problem
  replaces it. The status bar keeps what belongs there: the hint, a running
  job with Stop, the zoom, the size and the pixel under the pointer, and
  short good news (owner, 2026-10-30: "I don't like errors displaying in the
  status bar. This is very unconventional... The modern way is to use
  toasts").

- **UX-319 Previews on the graphics card.** Where the computer has a graphics
  card that can compute (desktop builds; the browser does not have one that
  can), the live preview of an operation that the card does is made on the
  card from a copy of the picture kept there, and drawn from a texture the card
  writes: dragging a slider moves no pixels through the processor, so the
  preview follows at the speed of the drag even on a large picture (owner,
  2026-10-30: "let's do GPU work in a branch").
  - The operations the card takes, on one plain 8-bit layer, through a
    selection if there is one, with the blend at Normal and any opacity (the
    card mixes in whole numbers as the processor does, so the mix agrees
    with it exactly); everything else (other blend modes, layers with masks
    or transparency, 16-bit pictures) is made by the processor as before:
    - Blur (Gaussian): the card computes as the processor does (an exact
      kernel up to a radius of 6, three boxes beyond), so the two agree
      within three levels.
    - Unsharp mask (custom amount, radius and threshold; the presets are
      the processor's), Motion blur, Glow and Halation: the card follows
      the processor's own steps (Glow and Halation in linear light, with
      the same three box blurs), so they agree within a level or two.
    - The operations that change each color alone (Brightness / contrast,
      Curves, Hue / saturation, Monochrome, Levels, Light without Highlights and
      Shadows, White balance but not its automatic method, Vibrance, Color
      mixer, Black & white, Color grade, Dodge & burn, Color balance, Channel
      mixer, Selective color, Gradient map, Threshold): the processor runs
      the operation on a small table of colors (every color whose channels
      are multiples of 5), and the card looks each pixel's color up in it,
      interpolating, so any of them gives the same preview as the processor
      within a level or two nearly everywhere. A test checks that each
      really changes each color alone (not its neighbors, its place or the
      picture's statistics).
    - Deblur, Radial blur and Tilt-shift (owner, 2026-12-08: "previews
      only, go ahead"), on a whole picture: the card follows the
      processor's own steps from the same settings (Deblur's rounds on the
      lightness alone; Radial blur's smaller copies of the picture, kept one
      after another in one buffer, and its samples along each smear;
      Tilt-shift's four blurred copies, the wide ones made smaller and
      scaled back up, mixed by each pixel's own blur), so they agree within
      a level or two (Radial blur nearly everywhere: a pixel whose smear is
      at the length where the number of samples or the copy changes may
      take the other). With a selection the processor makes these previews:
      they are laid out by the area they work on, which is then the
      selection's bounds. On a 24-megapixel picture the card makes Radial
      blur and Tilt-shift in about 0.15 s and Deblur in 0.5 s (a streak) to
      2.3 s (a soft blur), on a busy Apple M5.
  - The picture that is applied is always the processor's: Apply makes the
    result as it always did and the history is the same on any computer. The
    card only draws the preview.
  - The copy of the picture on the card is dropped when the panel closes or the
    picture changes; a picture whose planes do not fit in one buffer (about 64
    megapixels on a card that allows 1 GiB) is previewed by the processor.
  - Where there is no such card the processor makes the preview; nothing
    shows a difference but the speed. The driver's state says whether the
    preview is on the card (`preview_on_card`).

- **UX-320 Edit › Fill › Nature.** Fills the selection (or the picture) with a
  generated natural surface, seen from above, in its own colors (owner,
  2026-10-30: "ideas for more textures: forest, grass, water ... mountains";
  they are made, not laid over the picture as Effects › Texture's relief is).
  Each is random by its seed, the same seed gives the same pixels, the size
  of its features follows the picture's size (a phone photo and a scan look
  alike), and nothing outside the selection changes.
  - **Mountains:** terrain as a relief map: ridged peaks and valleys,
    shaded as hills lit from the upper left, colored by height and slope
    (green valleys, brown slopes, grey rock where steep, snow above the
    snow line, less of it where it is steep). Settings: Size (of the
    ranges), Roughness (how broken the ridges are), Snow (how much of the
    land is above the snow line, 0 none), Sea (how much of it is under
    water, 0 none: shallow water turquoise, deep water dark blue), Relief
    (how strong the shading is), Colors (Natural, Desert or Map: the
    tints of a printed relief map), and a seed.
  - **Water:** three looks. Waves: open water under the wind, trains of
    waves across it and near its direction with chop on them, the slopes
    facing the sun lighter, some of the sky reflected where the surface
    tilts, and glints of the sun. Ripples: rings spreading from a few drops
    on calm water, fading as they spread. Pool: the floor of a pool seen
    through the moving surface, under bright wavy lines where the surface
    focuses the sunlight. Settings: Look, Size (of the waves), Roughness,
    Wind (where it blows from, for waves), Color (the water's own, where it
    is deep), Sky (how much of it is reflected), Glints, and a seed.
  - **Grass:** thousands of blades seen from above, laid by the wind (each
    its own way about its direction, longer to the eye the more it leans),
    slightly curved, darker at the base and lighter at the tip, each a
    little different in shade and hue, over the shadowed ground between
    them; with Flowers, round flower heads (white, yellow, purple, pink)
    among them. Settings: Length, Density, Wind (where it lays them), Lean,
    Dryness (fresh green to dry straw), Flowers (0: a lawn), and a seed.
  - **Forest:** a canopy seen from above: tree crowns of varied size on a
    loose grid (clearings where it is open), each shaded as a dome lit from
    the upper left and darker toward its rim; broadleaf crowns lumpy, in
    clumps of leaves; conifers smaller, with branches radiating from their
    tops; taller crowns over shorter ones, casting shadows down and to the
    right. Summer is green; autumn turns the broadleaf trees red, orange,
    yellow and brown (conifers stay green); winter leaves them bare (twigs
    radiating from the trunk, snow below showing between them) and puts
    snow on the ground and on the conifers. Settings: Size (of the crowns),
    Density (how closed the canopy is), Conifers (their share), Season, and
    a seed.
  - **Sand dunes** (owner, 2026-10-30: "sand dunes"): seen from above, long
    gentle windward slopes up to sharp crests across the wind and steep
    slip faces beyond them, the crests bending, splitting and joining, some
    dunes high and some fading out, over broad swells; small wind ripples on
    the slopes, gone by the crest; under a low sun from the wind's side, so
    the slip faces are in shade. Settings: Size (how far apart), Wind,
    Wander (how much the crests bend and break), Ripples, Sand (golden,
    pale or red), and a seed.
  - **Landscape** (after a separator: it is seen from the side, the others
    from above; owner, 2026-10-30: "let's try sideview", "we can also add
    night sky, like milky way-ish", "and clouds"): ridges one behind another,
    the far ones jagged peaks and the near ones rolling hills, each farther
    one paler and closer to the sky's color at the horizon; mist lying level
    in the valleys; pines along the near ridges, in tiers. The sky goes from
    its top to the horizon in the colors of the time of day: Day (blue, the
    sun high), Sunset (deep blue to orange, the sun's glow on the ridges),
    Dusk (violet), Night (dark, the moon); clouds, flatter toward the
    horizon, lit from above by day and from below at sunset; at night (and
    fainter at dusk) stars and the Milky Way across the sky at a slant, a
    soft band with darker dust in it and more stars. A lake at the bottom
    mirrors the scene, rippled and darker. Settings: Time, Ridges (2 to 8),
    Height, Ruggedness, Trees, Mist, Clouds, Stars, Lake, and a seed.
- **UX-321 The Clone stamp is a tool.** The brush's Clone effect is also a
  tool of its own, Clone stamp (key S; in the toolbox's painting slot with
  Brush and Spot healing; the search finds it as "clone stamp") (owner,
  2026-10-30: "do we have a copy tool? Ability to paint copying pixels from
  a different part of the picture?" ... "yes!"). It is the brush painting
  with the Clone effect: Shift-click sets the spot to copy from, painting
  copies from there at the same offset, right-drag restores the original,
  and size, softness, pressure and the options bar are the brush's. Taking
  up the Brush again (B, the toolbox, the search) gives it back the effect
  it had before; choosing another effect in the options bar while the Clone
  stamp is the tool makes the tool the Brush.

- **UX-322 Engrave is a line engraving.** Effects › Paint & ink › Engrave
  makes the picture a line engraving, as on a banknote or an old book plate
  (owner, 2026-10-30: "engrave is too much of 90ies. Needs a brush up"; it
  was a threshold on a running brightness, black and white pixels that read
  as noise). Parallel lines run across it at an angle, bending with its
  broad forms as a burin follows a shape; each line swells where the
  picture is dark and thins to nothing where it is light, so the tone is
  made by the lines alone, never quite solid; in the deepest shadows a
  second set crosses the first at 60 degrees. The line spacing follows the
  picture's size (at least 3 pixels). Printed in an ink on its paper: black,
  sepia, banknote green or security blue. Settings: Spacing, Angle, Bend,
  Hatching, Lightness (kept from before: it lightens the picture first, so
  older macros that set it still work), Ink.

- **UX-323 View › HDR view** (#522, first step; owner, 2026-10-30). A picture
  that holds light (layers.md L-120) is shown on an ordinary screen at
  white where it is brighter; View › HDR view shows it 1 to 4 stops darker
  (As it is, 1, 2, 3, 4 stops darker), so its highlights can be seen and
  judged, as Photoshop's 32-bit preview exposure does. It is a way of
  looking only: the picture, its light, History and saving are unchanged,
  and it is per picture. The menu is off for a picture without light. On
  an HDR screen (UX-324) it darkens the light shown there.
- **UX-324 HDR screens show light above white** (#522; owner, 2026-10-30:
  "this is a must"). On macOS the window draws into a half-float surface in
  extended sRGB with extended dynamic range (EDR), on every Mac that offers
  it (the interface looks as before: its colors are the same values), and a
  picture that holds light shows it there: brighter than white where it is,
  as far as the screen's current headroom goes (beyond that the system
  clips it), in sRGB's primaries with colors outside sRGB kept (a Display P3
  photo's), darker by View › HDR view's stops, reduced as the ordinary view
  is. While the picture changes under the pointer (a stroke, a drag) the
  ordinary view shows it, and the light comes back when the pointer is
  released. Live previews, the mask view and a layer hidden for comparison
  show the ordinary view. `PIXTORIUM_SDR=1` keeps the ordinary surface.
  Screenshots of an HDR window are cut at white. In the browser (owner,
  2026-10-31) the same holds where the page draws with WebGPU and the screen
  says it is HDR (the `(dynamic-range: high)` media query): the canvas is
  half-float with extended tone mapping (Chrome and Edge show it; a browser
  without it shows the light at white), and `?sdr` in the address keeps the
  ordinary canvas, as WebGL (`?webgl`) always does. Windows (scRGB) and
  Linux are later: their surfaces need linear values or are not offered by
  the drawing library yet.
- **UX-325 Vectorize, and SVG as traced shapes (#536).** Effects › Mosaic
  & tiles › Vectorize (next to Triangulate) traces the picture into shapes
  of flat color whose outlines are smooth curves, as a vector drawing is
  made (visioncortex's color clustering and curve fitting, MIT or
  Apache-2.0, the library of vtracer; no model, so the web editor has it
  too), and draws them back onto the picture so the look is seen before
  export. **Detail** (1 to 100, 60): how small a shape and how small a step
  of color is kept (100: shapes of 3 × 3 pixels, steps of 12 levels; 1:
  12 × 12 and 48). **Smoothness** (0 to 100, 70): how round the outlines
  are (0 keeps every corner). Colors are told apart to the last level (with
  fewer levels a warm portrait merged into one tan shape). A picture larger
  than 1000 pixels on its long side is traced from a copy of that size and
  the shapes are scaled up, so a picture takes about 2 seconds on a laptop
  (1.7 megapixels traced whole took 12 to 16). A selection is drawn alone.
  File › Export offers "SVG, as traced shapes" before "SVG, as triangles"
  (UX-236), with a line saying what it is; a file named .svg (an agent's
  `save_image`, a typed name) is written as traced shapes, the triangles
  only when chosen. The SVG has the picture's size and a view box of the
  traced copy's, one path per shape with holes, coordinates to two
  decimals; it is written only, not read.

- **UX-327 The browser teases what only the desktop app does** (owner,
  2026-11-01: "make it clear for the user what is available only in the
  native version, this has to be a teaser"). In the browser, the commands
  that run a model on this computer (Enlarge (AI), Denoise (AI), Remove JPEG
  artifacts (AI), Colorize (AI), Line drawing (AI), Lens blur, Remove object,
  Remove text, Scan document, Beauty, Reshape face) are listed in the menus
  and found by the search, dimmed and marked "Desktop" (a tooltip says what
  each does, "Desktop app only: …"); the search shows "(desktop app)" after
  their path. Choosing one opens no panel: it opens a window, **Only in the
  desktop app**, at that feature, which says what the desktop app adds (AI
  that runs on the computer with no upload, no account and no per-picture
  cost; heavy effects 5 to 25 times faster; no browser memory limit), lists
  every such feature with one line on what it does (the commands above, the
  Object selection tool, Layer › Remove background, Select › By words,
  Select › Person and All text, File › Batch convert), and has **Get the
  desktop app**, which opens the download page, and Close (Escape).
  Help has **What the desktop app adds…** (the browser only), the search
  finds it by "desktop", "native", "download", "faster" and "AI", and the
  welcome screen, with nothing open, says "On-device AI and much faster
  effects are in the desktop app." with a link to the same window. The
  desktop app shows none of this. The gallery and the adjustment layers do
  not list the commands (they could not run them). Tested by showing the
  desktop app as the browser shows it (`PIXTORIUM_WEB_VIEW=1`, or a test's
  switch).

- **UX-328 The one-color tint is Monochrome** (owner, 2026-11-01: "Old
  Colorize should be changed to Monochrome"). Adjust › Monochrome (the
  operation `colorize`, whose name stays for agents, presets and imported
  adjustments) tints the picture with one color, a duotone or a sepia print;
  its description does not mention Colorize (AI), so that a search for
  Colorize finds the AI's first. The search
  finds it by "sepia", "tint", "duotone", "vintage" and "old photo", not by
  "colorize", which is Colorize (AI)'s word, and a History step is called
  Monochrome.


- **UX-329 Dehaze** (owner, 2026-11-01: a classic Dehaze now, since it works
  in the browser too; a neural one may come later as its AI sibling, so this
  one keeps the plain name and the id `dehaze` and leaves `dehaze_ai` free).
  Adjust › Tone › Dehaze (next to Clarity; an adjustment layer too, found
  by "haze", "fog", "mist", "smog", "defog", "atmosphere" and "distance")
  takes haze, fog and mist out of the picture: distant areas get their
  contrast and color back. One slider, **Amount**, 0 to 100 % (default 40):
  the share of the haze taken away; 0 changes nothing. It is the dark
  channel prior with the transmission refined by a guided filter, in linear
  light, with these rules: the haze is measured on a copy of at most 512
  pixels with patches a fixed fraction of its size, so the live preview on
  a smaller copy looks like the full picture; the atmosphere's light is the
  mean color of the brighter half of the haziest 0.1 % of the dark channel
  (a tiny bright point does not set it); the transmission never falls
  under 0.4, so a sky or a white wall are only mildly changed and noise is
  not blown up in the distance; the guided filter follows the picture's
  edges, so there is no halo. A picture with no haze is nearly unchanged.
  It works in 8, 16 and 32 bits (on a float layer on its light, above
  white as well, as in L-122), through a selection, with a live preview, in
  the browser and as an adjustment layer. Tested on synthetic haze
  (`I = J t + A (1 - t)` over a clear photo: closer to the original in
  PSNR), a haze-free picture, a sky and a white wall, edges, 1 x 1 and
  3 x 3 pictures, a smaller copy, light above white and in the menu.

- **UX-330 Heal spots is painted on the picture** (owner, 2026-11-02, on
  seeing its panel: a text box for `[[x, y, radius], …]`; the older program
  let you paint the spots away, with the result shown). Enhance › Heal spots
  opens a panel like Lens blur's: under the hint "Click each spot, or paint
  over it: the preview shows it healed." there is a **Size** slider (the
  Spot healing tool's size, one setting for both), the count "N spots
  marked", **Undo last** and **Clear**. There is no list to type. A click
  lays one spot, a stroke lays spots along its path, each of radius half the
  size and no two closer than that radius, up to the operation's limit of
  200; the spots show as dots on the picture. The live preview shows the
  picture healed at once (as every panel's does, UX-54), nothing is added to
  the history until Apply, and Apply heals all the spots as one step.
  **Undo last** takes back the last stroke (a click is a stroke); a list
  that an agent set is taken back one spot at a time. The operation itself
  is unchanged: an agent passes `spots` as before (the Spot healing tool
  and the assistant are not affected). Tested: strokes become spaced spots
  and are taken back by stroke, the limit holds, and in the window a stroke
  and a click lay spots, the panel counts them, the preview shows the
  blemish healed before Apply, Undo last removes the click, and Apply makes
  one "Heal spots" history step.

- **UX-331 Color lookup comes with tables (owner, 2026-11-03: "should have
  some built in tables").** Adjust › Color lookup has a **Preset** choice
  beside Load .cube…: None (the loaded .cube table, or nothing) and twelve
  tables that come with Pixtorium: Teal and orange, Warm film, Cool film,
  Faded, Bleach bypass, Cross process, Moody blue, Golden hour, Black and
  white, High contrast black and white, Sepia and Vivid. They are made in
  the program (`src/ops/develop/luts.rs`) from simple color rules on the
  sRGB-coded values (a curve, a lift of the blacks, a tint of the shadows
  and highlights, saturation), as 33³ tables, so none of them is anyone's
  film data or grade (the licenses stay clean); each does what its name says
  (a test: the black and whites are gray, sepia is warm, teal and orange
  tints the shadows teal and the highlights orange, Faded lifts the blacks,
  Vivid is more colorful), none reverses the order of lightness, and none is
  the identity. A preset other than None wins over a loaded table; loading a
  .cube sets the Preset back to None; the status line under Load .cube… says
  nothing about "no table loaded" while a preset is chosen. The preview, the
  selection, the brush, the opacity and blend of an adjustment layer work as
  for any Color lookup. The agent interface has the same choice (`preset`),
  so an agent can ask for a look without sending a table. The names are
  translated in all eight languages.

- **UX-333 Progress shows where the panel was (owner, 2026-11-03, on
  Enlarge (AI): "the progress indicator is in the footer. I was totally
  confused by the grayed out menu. In all other operations the progress is
  in the operation panel").** Enlarge (AI) and Scan document have no live
  preview, so Apply closes their panel (spec/Panel.agda: an unpinned panel
  closes on Apply, and comes back with the reason if the run fails) and the
  work runs as a job that leaves the menus unavailable; the only sign was a
  small spinner in the status bar, while the Operation tab said "No
  operation open: choose one from the menus". Now, while any job runs and
  no panel is open, the Operation tab shows its progress where the panel
  was: a spinner, the operation's name and an ellipsis, the line "The menus
  are unavailable until it is done." and a Stop button that cancels it
  (UX-35, as the status bar's Stop does); when it ends the tab is idle
  again ("No operation open"). The status bar keeps its spinner and Stop.
  The panel's own note for these two operations says that the progress
  shows here and in the status bar. (The panel's state machine is
  unchanged: the card is not the panel.)

- **UX-332 Red eye finds the pupil you click (owner, 2026-11-03: "how good
  is our red eye removal?", then "yes, this makes sense").** A test on a
  real flash photo (a rabbit's red eyeshine, public domain) showed the
  old fixed thresholds missing a dull red pupil, turning a red date stamp
  dark green, and changing 14 % of the picture's pixels, scattered over
  reddish sand. Now Enhance › Red eye removal is clicked on the picture
  like Heal spots (UX-330): a click on, or near, a red pupil finds it, the
  Size slider says how far from the click to look (a circle, 40 pixels to
  start), the panel counts "Eyes marked: n" (Undo last, Clear), and the
  preview shows the result before Apply. The pupil is the reddest pixel
  near the click (nearer clicks win) and every connected pixel at least
  six tenths as red as it (never fewer than 35 levels of red over the
  larger of green and blue), so a dull red pupil is found as well as a
  vivid one and the brown iris around it is not taken along; a click where
  nothing is red enough (60 levels and a red of 90) does nothing. Its red
  becomes a dark neutral, as dark as the Pupil darkness setting (0 to 100,
  60 to start) says; pixels that are not red (the catchlight) stay, the
  red falls away toward the edge, and one more pixel is touched only where
  it is nearly as red. With no click it looks for pupils itself in the
  selection (or the whole picture), now only for round red areas of pupil
  size that have clearly less red around them than in them, so red
  letters, red objects and orange specks on sand are left alone; it finds
  vivid red eyes and may miss a dull one, which a click fixes. The agent
  interface has the same `spots` and `darkness`. Tested on synthetic eyes
  (vivid and dull pupils, a stray click, the darkness setting, a stamp and
  sand specks that must not change) and by an end-to-end test of the
  click, the preview and Apply; to be checked on real photos of people
  (the owner's own, #562-style: not yet).

- **UX-334 A model effect's preview offers its model (owner, 2026-11-03: a
  screenshot of "FBCNN (JPEG artifacts) is not downloaded yet … ask again"
  with "no link to download").** Apply (UX-259), the agent interface and the
  menu commands offer the download of a model that is not here, in the
  window, and run once it is. The live preview of Remove JPEG artifacts
  (AI), Denoise (AI), Colorize (AI), Line drawing (AI) and the other model
  effects did not: it ran, failed, and left a message that said the window
  offers the download, though it had not. Now a panel opened with its model
  missing offers the download at once (the same Download and Not now
  window, the model's name and size) and does not try the preview; once the
  model is downloaded the preview is made. After Not now the panel shows the
  picture as it is, without a message about the preview.

- **UX-335 The split starts where you are looking (owner, 2026-11-03: "a
  split on a zoomed image is created in the middle of the original picture
  and can be outside the viewport").** Split (UX-61) put its divider at the
  middle of the picture; zoomed in, or with the view moved, that can be off
  screen, so nothing showed and nothing could be dragged. Now turning Split
  on puts the divider in the middle of what the view shows (the picture's
  middle when the whole picture is in view, as before), and a divider that a
  later zoom or move takes out of view is drawn, and can be grabbed, at the
  edge of the view nearest to where it is.

- **UX-336 Invert selection needs a selection (QA, 2026-11-03, #563).**
  With nothing selected, Select › Invert (and Ctrl+Shift+I) made a
  whole-picture selection and a History step, while the toolbar's Invert is
  disabled. Nothing selected means the whole picture is the target, and the
  inverse of that is nothing, so now Invert is disabled in the menu too and
  the shortcut does nothing, with no History step.

- **UX-337 Red eye's row says Eyes (QA, 2026-11-03, #566).** The row of
  Red eye's marked points was labeled Spots, the name of the parameter it
  shares with Heal and the agents, beside "Eyes marked: 1". The row is now
  labeled Eyes (all eight languages); the parameter stays `spots`.

- **UX-338 Split labels clear the preview banner (QA, 2026-11-03, #567).**
  Before and After were drawn at the top of the view, where the preview
  banner covers them. They now sit below the banner (and below the ruler
  when it shows).

- **UX-339 Open failures keep their reason and their place (QA, 2026-11-03,
  #564, #565).** (a) When several files are opened and a later one opens
  with a note (a JPEG cut short), the files that failed before it are still
  said, after the note, as when the order is the other way. (b) A file that
  is not there (any more), or that may not be read, says so ("the file is not
  there (any more)", "you don't have permission to read it") instead of "it
  isn't a picture … or is damaged", which stays for files that were read and
  are not pictures.

- **UX-340 "Transparency kept" only where there is some (QA, 2026-11-04,
  #570).** The Export dialog's Result line said ", transparency kept" for
  every picture exported to a format that can hold it, an opaque photo
  included. It now says it only for a picture that can have transparent
  areas: one with more than a single plain, opaque layer.

- **UX-341 The Export Format row wraps cleanly (QA, 2026-11-04, #569).** When
  the format buttons wrap to a second line, the next row (Quality) begins
  below it; the second line was drawn on top of the Quality row.

- **UX-342 The Connect buttons are named for their agent (QA, 2026-11-04,
  #571).** Agents › Connect has a "Copy command" button for Claude Code and
  one for Codex. Their visible text stays, and each is named "Copy command
  for Claude Code" / "… for Codex" for screen readers and the GUI driver.

- **UX-343 Batch convert says failures plainly (QA, 2026-11-04, #573).** The
  report of Batch convert gave the decoder's own text for a file that could
  not be converted ("Format error decoding Png: Invalid PNG signature.",
  "unexpected end of file"). Each such file now reads as when it is opened
  (UX-18): "Can't open empty.png: the file is empty." One line per file; the
  pictures that opened with a note have their own heading line, no longer
  run on after a semicolon.

- **UX-344 Batch convert's Quality is Export's, and Convert says why it waits
  (QA, 2026-11-04, #574).** The Quality slider of Batch convert had another
  range (1–100) and no "%" and no "100 = lossless" for WebP, unlike File ›
  Export's. It is now the same slider. While a source or destination folder
  is missing, Convert is disabled and the dialog says "Choose a source and a
  destination folder to start."

- **UX-345 The shortcuts window holds both columns (QA, 2026-11-04).** In a
  window of the default size (wider than 1000 points) Help › Keyboard
  shortcuts was drawn as narrow as a stacked list: the Commands column ran
  past the window's edge, its descriptions cut ("Op", "Sav") behind a
  sideways scroll. The window now starts wide enough (660 points, or the
  screen less a margin) for the two columns.

- **UX-346 The Release notes window is a Help window like the others (QA,
  2026-11-04, #575).** It opened at the top-left corner over the menu bar and
  did not close with Esc. It is now centered, kept inside the screen, and
  closed by Esc or its close button.

- **UX-347 The setup step says what is true (QA, 2026-11-04, #576).** The
  assistant step of Welcome and setup said "Automatic is on" whatever the
  provider. It says so only when the provider is Automatic; with another it
  says Automatic is off and the chosen provider is used.

- **UX-349 Stroke painting (owner, 2026-11-04: "iteratively apply first very
  broad brush strokes in the direction of least variance and progressively
  apply smaller strokes where details are, sort of following the edges").**
  Effects › Paint & ink › Stroke painting paints the picture with curved
  strokes of several brush sizes, broadest first, each size half the one
  before, down to the smallest. At each size the picture is blurred to that
  brush's scale and compared with the canvas; where the canvas is off by more
  than the detail threshold a stroke is laid, from the worst point of each
  cell of the brush's size (the broadest layer covers all). A stroke takes
  the blurred picture's color and runs both ways along the picture's local
  direction of least variation (along the edges), bending as it does, and
  stops where the canvas already matches the picture better than its color
  would, so it never runs across an edge. Strokes go in a random order set by
  the seed; the paint gets Oil paint's bristle streaks and lit relief. A stroke
  shorter than four brush radii is not laid (after the broadest layer): such
  strokes show as flecks and round blobs, not strokes (QA of the first
  version on the campfire photo, 2026-11-04); the detail threshold is lower
  (0.02 to 0.32) so smooth gradients are refined too.
  **Paint thickness (owner, 2026-11-04: "only the bristles have relief; in
  oil painting the edges of the stroke and especially the beginning and
  perhaps end are thick").** Each stroke lays its own thickness over what was
  under it: a ridge along both its edges, the most paint where it starts, a
  smaller bulge where it ends, a little thinner as the brush runs dry; broad
  strokes thicker, in proportion to the root of the radius, with an edge
  sloping over a fifth of the brush. Relief lights this surface (and the
  bristle streaks) from the upper left; its default is 60.
  Settings: Largest (0: from the picture's size) and Smallest brush radius,
  Detail, Length (in brush radii), Curvature, Jitter of each stroke's color,
  Bristles, Relief, Seed. It is a whole-picture effect with a live preview,
  Hold to compare and Split, like Oil paint; the filter-based Oil paint stays
  as it is, being quicker and smoother. Tests: the radii, determinism by seed,
  only the area painted, a flat picture staying flat, strokes keeping to an
  edge and following stripes, small brushes keeping a thin line that a broad
  one loses; the panel in the window. A broad stroke's rows are painted on
  several threads, and the blurs each brush size needs (shared with Oil
  paint, Gouache, Soft paint and the other painted looks) work on the three
  colors at once: the picture comes out the same, bit for bit (the golden
  tests), and 24 megapixels take about 44 s instead of 53.

- **UX-351 A pen's pressure under X11 (owner, 2026-11-04: a Huion tablet on
  Linux gave no pressure).** winit passes no tablet pressure on, so on
  Linux under X11 a thread of the editor's own reads the XInput2 raw
  events of every device that has an "Abs Pressure" axis and reports the
  pen's pressure (0..1 over the axis's range; none while the pen is above
  the tablet or lifted) to the hardware pressure of UX-274; mice have no such
  axis and are not affected. `PIXTORIUM_PEN_DEBUG=1` prints what the pen
  reports. Not covered: Wayland (without XWayland's tablets), devices
  plugged in after the start. The tablet's mapping to the screen is the
  system's: with several monitors it spans them all unless mapped to one
  (`xinput map-to-output`). Tests: the pressure read from its place among
  the valuators present (several words of mask, clamped, a flat range).

- **UX-352 Pressure can drive the opacity (owner, 2026-11-04: "don't we want
  transparency to be pressure sensitive?").** As in Photoshop (Shape
  Dynamics and Transfer, each controlled by pen pressure), Krita (a curve per
  parameter) and Procreate, the pressure of UX-274 can drive the size of the
  brush, how strongly it paints, or both: the brush's *Pressure controls*
  (shown with a pressure source on): Size (as before, the default), Opacity,
  Size and opacity; kept in the settings (PRESSURETARGET). *Least* is the
  smallest size and the faintest paint, as a share of the full brush or
  paint. A dab is blended toward what is under it by the pressure's opacity
  (and its coverage on a transparent layer scaled the same); dabs that paint
  over the last (fills) take a smaller share each, so a stroke of steady
  pressure reaches the opacity as a whole. The eraser is not affected.
  Not yet: pressure curves. Tests: the opacity and the share, the target;
  the setting kept; in the window, a light touch with Opacity still makes
  the full-size dab, but a fainter one.

- **UX-350 Painted looks (owner, 2026-11-04: "do them all": presets for
  Stroke painting).** The Gallery has a group, Painted, of five looks made of
  Stroke painting (UX-349): Van Gogh (long curving strokes, thick paint,
  vivid color), Impressionist (short dabs, varied color), Palette knife (flat
  straight smears, sharp ridges), Fine brush (small strokes that keep the
  details) and Broad brush (a few big bold strokes). A look's brush sizes are
  made for a picture 1600 pixels across and scale with the picture, kept
  inside each setting's range, so a look is the same on a thumbnail and on a
  photo; the `look` operation runs a look's effect steps as well as its
  develop steps (the first version panicked on them, which also stopped the
  Gallery's thumbnails). Tests: every look applies by name through the `look`
  operation and changes the picture; the sizes scale and stay in range; in
  the window the five previews show and one applies as one History step.

- **UX-349, revised (owner, 2026-11-04: "the strokes look like rectangles with
  round corners"; "Relief should be common for bristles and edges"; "figure
  out how to randomize this, all aspects").** A stroke is no longer a
  capsule of one width. Each is drawn at random (by the seed; Variation, 0 to
  100, default 60, says how much they differ): its width, length, how it
  grows from a blunt start and narrows to a tail, the waver of its path, the
  separate wander of its two edges, its color's lightness and tilt (Jitter),
  and each of its bristles: where it starts and stops (ragged ends), its
  tint, how much paint it carries, whether it runs dry near the end. The
  canvas starts as a soft underpainting. Relief is the one control of the
  paint's thickness, from the bristles and the edges alike; the separate
  Bristles setting is gone (a saved one is dropped). Tests: strokes differ
  with Variation and alike without; a stroke narrows toward its end.

- **UX-353 Blur gallery: Tilt-shift and Radial blur (#577; the competitor
  gaps of docs/requirements/competitor-gaps.md).** Filters › Blur has, besides
  Blur, Motion blur and Lens blur: *Tilt-shift*, which keeps a band across the
  picture sharp (angle, a point on it, width) and blurs more and more away
  from it (transition, strongest blur in pixels) with some saturation and
  contrast added (Pop) for the miniature look; and *Radial blur*, spin (around
  a center) or zoom (along the lines to it), with a strength, the center
  (percent of the area) and a sharp circle around it. Both work on the
  selection's area and have a live preview; the blur of Tilt-shift scales
  with a preview copy. Not yet: Path blur (#577 stays open for it), and
  dragging the band and the center on the picture. Tests: the band sharp
  and the blur growing with the distance and following the angle, the
  area and flat pictures untouched, Pop adding color, spin smearing along
  the circle and zoom along the ray, the center circle sharp; both found by
  name and applied in the window.
  Radial blur takes at most 32 samples a pixel: a longer smear samples a
  copy of the picture made smaller until its pixel is about as wide as the
  step between samples, so it is not stepped and looks as it does with a
  sample for each pixel covered (on 24 megapixels it took 14 s with up to
  160; tested against that).

- **UX-354 Deblur and High pass (#578; docs/requirements/competitor-gaps.md).**
  Filters has, next to Unsharp mask, *Deblur* and *High pass*. Deblur undoes a
  streak (a camera that moved: its length and direction) or a soft blur (its
  size) by Richardson-Lucy deconvolution of the lightness (the colors follow
  it, their balance kept), with a Strength (how many rounds) and a Noise
  setting that holds the corrections back so noise and rings do not grow.
  High pass keeps what changes faster than its radius: Sharpen lays it over
  the picture as an overlay blend (on the lightness only by default, so colors
  do not shift; shadows and highlights are not clipped), Detail gives it alone
  around mid-gray (a layer to blend), Low gives the blur (the other half of a
  frequency separation). Both work on the selection's area and have a live
  preview; their pixel sizes scale with a preview copy. Not yet: a
  one-step frequency separation into two layers, a deblur from a measured
  kernel (#578 stays open for them). Tests: a motion streak and a soft blur
  taken out of a picture are mostly put back, the direction matters, flat
  areas, the area and colors are respected; high pass modes, edges sharpened
  without clipping, lightness-only keeping the hue; both found by name and
  applied in the window.

- **UX-355 Light & atmosphere: Lens flare, Sun rays, Light leaks, Fog (#579,
  #580; docs/requirements/competitor-gaps.md).** Filters › Light &
  atmosphere has four effects, each with a live preview, on the selection's
  area. *Lens flare* lays the glare of a bright light over the picture (a hot
  glow, rays, ghosts along the line through the middle), round, hexagon or
  anamorphic, at a place, a brightness and a size. *Sun rays* streams the
  picture's bright areas (above a threshold) away from a point, with a
  length, a strength and a warmth. *Light leaks* lays warm, sunset, cool or
  rainbow light in blotches along a side or all around, drawn by the seed.
  *Fog* mixes a haze (white, cool, warm, gray) in, thickest at the bottom, the
  middle, the top or all over, with a density, a reach and banks drawn by the
  seed. The first three only add light (a screen blend); positions and sizes
  are percentages, so they follow the picture's size. Not yet: dragging the
  light on the picture, a fog that follows a depth model, an atmosphere that
  also grades color (#580). Tests: the flare brightest at its light and
  adding light only, ghosts across the picture, the area respected; rays from
  bright areas away from the light and only from them, warmth; leaks from
  their side and by the seed; fog at its place, thickening with density,
  banks by the seed; all four found by name and applied in the window.

- **UX-356 Retro & glitch: Solarize, Kaleidoscope, Glitch, Pixel sort (#582;
  docs/requirements/competitor-gaps.md).** Effects › Retro & glitch has four
  effects, each with a live preview, on the selection's area. *Solarize*
  folds the tones above a threshold back down (strength 0 to 100).
  *Kaleidoscope* mirrors one wedge of the picture round a center (2 to 48
  wedges, a turn, a center, a zoom). *Glitch* pulls the red and blue channels
  apart along an angle (RGB split) and, in glitch mode, shoves bands of the
  picture sideways, drawn by the seed. *Pixel sort* sorts runs of pixels
  whose brightness is between Low and High by brightness, along rows or
  down columns, dark or light first. Glitch's pixel distance scales with a
  preview copy. Not yet (#582 stays open): halftone and comic dots, dither,
  ASCII, VHS and scanlines; a double exposure is done with a layer's blend
  mode. Tests: tones folded and the rest kept; the kaleidoscope mirror
  symmetric and the area respected; the channels pulled apart and no shift
  no change; bands by the seed and repeatable; runs sorted in range only,
  both ways, along columns; all found by name and applied in the window.

- **UX-357 Remove chromatic aberration (#581).** Filters has *Remove chromatic
  aberration*: the red and the blue channel are rescaled about the center to
  line up with the green, the size error found by itself (the scale, within
  half a percent, at which the channel's edges lie best on the green's, on a
  reduced copy; a gain that is not clear leaves the channel alone) or set by
  hand (hundredths of a percent), and the purple and green fringes at strong
  edges are pulled toward gray (Defringe). Not yet: lens profiles by EXIF
  (#581 stays open for them). Tests: the error of a made-up aberration
  found and taken out down to what two resamplings leave; a clean picture
  left alone; by hand; purple taken out at an edge only, flat purple and gray
  edges untouched; found by name and applied in the window.

- **UX-358 Halftone, Dither and VHS (#582).** Effects › Retro & glitch also
  has three more, each with a live preview, on the selection's area.
  *Halftone* turns the picture into the dots (or thickening lines) of a
  printing screen: Mono, one black screen, or CMYK, four inks each on its
  own angle (15, 75, 0 and 45 degrees from the screen's angle), with a pitch
  in pixels. *Dither* reduces the picture to a palette (black and white, four
  or sixteen grays, the eight corners of the color cube, a Game Boy's greens,
  CGA's four colors) and makes the missing tones by Floyd-Steinberg or
  Atkinson error diffusion or an ordered 8 by 8 pattern, optionally in big
  pixels. *VHS* gives the look of a worn tape: colors smeared sideways and
  lagging, scanlines, noise, lines that waver and torn tracking bands, drawn
  by the seed. Halftone's pitch and Dither's pixel scale with a preview copy.
  Not yet (#582 stays open for them): ASCII art. Tests: halftone ink growing
  with darkness, white staying white, CMYK keeping the hue, lines, pitch;
  dither using only the palette (all palettes and methods), keeping the
  average tone, big pixels as blocks; VHS clean when nothing is asked, scanlines,
  color smeared and lightness not, wavering by the seed; found by name and
  applied in the window.

- **UX-359 Merge exposures and Focus stack (#583).** Image › Combine has
  two operations that merge shots of one scene into one picture, each with a
  live preview and each on the selection's area. The current picture is the
  first shot; *Second shot* is another open picture of the same size, and
  *Third shot* is another, which may be left at None. *Merge exposures* (a
  bracket of darker and brighter shots, in any order) takes from each shot the
  parts that are well exposed, contrasty and colorful, in weights (contrast,
  color richness, exposure, each 0 to 100 percent) that can be changed; it
  needs no HDR file, shadows open up and highlights hold. *Focus stack*
  (shots focused at different distances) takes each place from the shot that
  is sharpest there, by a strength of 1 to 8. The shots are blended level by
  level of a pyramid, so the seams between them do not show. Pictures of
  different sizes are refused in words ("the shots must have the same size…,
  resize one first"); a missing second shot waits, saying nothing failed
  (UX-195). An image setting whose help says "Optional" may be left out: its
  choice offers None and the tool schema does not require it. Panorama
  blending and a 32-bit HDR merge are not part of this (#583 stays open for
  them).

- **UX-360 Replace sky (#585).** Filters › Light & atmosphere has *Replace
  sky*, with a live preview, on the selection's area. It finds the open sky
  as Select sky does (UX-135) and replaces it by a sky drawn here (clear,
  sunset, dusk, overcast or dramatic, with clouds of a chosen amount drawn by
  a seed) or, when one is chosen, by another open picture (an optional
  choice, UX-359) scaled to cover the picture and aligned at its top. The new
  sky's brightness is moved toward the old sky's by a share (default 60
  percent), the scene is tinted by the new sky's color by a share (25
  percent, strongest at the top), and the horizon is softened by a share. A
  picture with no open sky is refused in the words Select sky uses, never
  guessed. A relight from a depth or normal estimate is not part of this
  (#585 stays open for it).

- **UX-361 Depth blur (#586).** Filters › Blur has *Depth blur*, with a live
  preview, on the selection's area: a blur that grows with the distance from
  the plane in focus, as a phone's portrait mode makes, with bright points
  blooming into soft discs (bokeh). The depth comes from a simple model, not
  a depth network: *center* (a subject in the middle, the rest farther the
  farther from it) or *ground* (a ground that recedes up the picture, far at
  the top), or from a depth map, a grayscale picture chosen among the open
  images (an optional choice, UX-359) in which white is near or far as set.
  The focus (the depth that stays sharp, near 0 to far 100), the range around
  it that stays sharp, the biggest blur and the bokeh are settings. The depth
  map source without a map is refused in words. A fourth source, *model*, takes the depth from the on-device depth model
  (Depth Anything V2 small, the one Lens blur uses, with the same download
  offer; desktop only): near stays sharp, far blurs.

- **UX-362 Content-aware scale (#587).** Image › Content-aware scale, with a
  live preview, changes the picture's width and height, each as a percent of
  the present (20 to 200), by seams: in each row (or column) of the picture a
  path of pixels with the least detail is taken out to narrow it or grown by a
  pixel to widen it, so that people and objects keep their size while plain
  background gives or grows. *Amount* (0 to 100, default 100) is the share of
  the change made by seams, the rest by plain scaling (0 is plain scaling).
  A selection protects what is inside it, unless *Keep the selection
  unchanged* is turned off. The seams are found once, on the whole picture
  as it looks, and applied to every layer, its transparency and its mask, so
  that the layers stay together, as every other change of the picture's size
  does (L-80). It is one History step.

- **UX-363 Local control points (#588).** Adjust has *Local control points*,
  with a live preview, on the selection's area. The panel is the Red eye
  panel's way: a click on the picture places a point (a drag places one where
  it starts), its area's radius is the panel's Size, the panel counts the
  points placed, Undo last and Clear take them back. Around each point the
  picture's brightness, contrast (about the point's own lightness), color
  richness and structure (fine detail, sharper or smoother) change by the
  step's settings (each -100 to 100), strongest at the point and fading to
  nothing at the radius, and, by *Color match* (0 to 100, default 60), only
  where a pixel's color is like the color around the point, so that a point on
  a face changes the face and not the wall behind it. Each point has settings of its own, the sliders' values when it was clicked,
  kept with it: the panel lists the points, each with its four values to
  change and a button that takes it off, and the sliders are the settings of the
  next point (and of a point an agent placed without any). Applying again is
  not needed for different settings.
  Without a point it says to click on the picture. The points are
  `[x, y, radius]` each for agents, and `adjustments` holds each point's own
  `[brightness, contrast, color richness, structure]` in the same order (a
  point without an entry takes the step's settings).

- **UX-364 Graduated filter (#589).** Adjust has *Graduated filter*, with a
  live preview, on the selection's area: an adjustment that fades across the
  picture in one step. *Linear* fades along a line, strongest at the edge the
  angle points to (degrees clockwise from up, so 0 is the top: a darker sky,
  and 180 the bottom: a warmer foreground); *radial* fades from a point out
  (the center is set as percents across and down), or, inverted, from the
  edge in (a vignette). The fade is half done at *Position* (percent of the
  way from the strong edge, or of the radius) and as wide as *Feather*. What
  it carries is exposure (in hundredths of a stop), contrast, color richness,
  warmth (cooler to warmer) and a color tint of a chosen color and amount, each
  strongest where the fade is full and nothing where it is gone. The default
  darkens the top by one stop.

- **UX-365 Merge to HDR and Tone map (#583).** Image › Combine has *Merge to
  HDR*, and Adjust › Tone has *Tone map*, each with a live preview where it
  can have one, on the selection's area. *Merge to HDR* takes this picture as
  the reference and a second (and an optional third) open picture of the same
  size as other exposures of the scene, and makes of them one picture that
  holds the scene's light: the layer becomes 32-bit (Image › Mode, L-120) and
  has light brighter than white where the scene is. The shadows come from the
  brighter shots and the highlights from the darker, each sample trusted by
  how well it is exposed. The stops between the shots are found from the
  pictures (the median ratio of the light both show well) unless a setting
  gives them (hundredths of a stop; 0 is to find them). It is one History
  step; Undo gives back the 8-bit layer, and a refused merge (a shot of
  another size or a missing one) changes nothing, not even the layer's depth.
  *Tone map* brings light beyond white into the range a screen shows: the
  large-scale differences of brightness are squeezed (by *Compress*, 0 to
  100) and the fine detail kept (by *Detail*, 0 to 200), the color kept by
  *Saturation*, the brightest parts ending just under white and *Exposure*
  moving them from there. On a 32-bit layer it reads and writes the light
  (L-122) and the layer stays 32-bit; on an ordinary picture it is a gentle
  local tone compression.

- **UX-366 Panorama (#583).** Image › Combine has *Panorama*, which joins
  shots of one scene that overlap by about a third (a panorama turned on a
  tripod, a scan in pieces). This picture comes first; *The next shot* is
  another open picture and two more may follow (each optional after the
  first). Each shot is placed where its edges match the picture so far in the
  overlap (the match is found on reduced copies and refined at full size, so
  no place is asked for), with *Match exposure* (on by default) bringing its
  brightness to the picture's in the overlap, and the seams are blended by
  each pixel's distance from its own shot's edge. A shot that does not
  overlap the others enough is refused in words, naming it. The layers of
  the document are merged into one, as Stitch does. It is one History step.

- **UX-367 Relight (#585).** Filters › Light & atmosphere has *Relight*, with
  a live preview, on the selection's area: the picture lit again from another
  direction. The scene's shape comes from a depth estimate, the on-device
  depth model's (the Lens blur model, with its download offer, desktop only)
  or a depth map chosen among the open images (an optional choice, UX-359,
  in which white is near or far as set). The estimate is snapped to the
  picture's own edges and smoothed, its slopes (limited, and faded where the
  depth jumps from an object to what is behind it, so that outlines do not
  light up) give each pixel a surface direction, and the surfaces that face
  the light, which comes from an *angle* (degrees clockwise from the top) at a
  *height* (grazing to straight on) in a chosen *color*, are brightened and
  those that turn away darkened, by *strength*, the surfaces made steeper by
  *relief*. A single photograph's depth is approximate, so it changes the
  shading and the light's color and casts no shadows; surfaces that are flat
  in the estimate change little.

- **UX-368 The Gallery with an empty layer (#572).** When the active layer is
  a pixel layer with nothing in it (and there is more than one layer), the
  Looks in the Gallery are shown on the whole picture as it looks, not on the
  empty layer (which gave a grid of white boxes), and a line under the header
  says so: the looks are shown on the whole picture and are added over it as
  adjustment layers. Choosing a built-in look then adds it as adjustment layers
  over the picture (as your own looks do), named by its title, and shows the
  Layers tab. With a layer that has pixels, or a single layer, a built-in look
  opens in the Operation panel as before.

- **UX-369 Frequency separation and Linear light (#578).** Adjust has
  *Frequency separation*, one History step: the active pixel layer becomes its
  blur ("low frequency": the colors and tones), named "NAME: low frequency",
  and a layer above it, "NAME: high frequency", holds the detail around middle
  gray with the blend mode *Linear light*, so that together they look as the
  layer did (to a level). *Radius* (pixels, default 6) is how fine the detail
  is: what is smaller goes to the high layer. Retouching the low layer
  changes the colors and tones without the texture, and the high layer the
  texture without the colors. It is refused in words for a layer that is not
  a pixel layer, one whose pixels are locked, and a 16-bit or 32-bit layer;
  the document is unchanged then. *Linear light* is a blend mode of its own
  (L-22, Photoshop's, in its place after Hard light): the backdrop plus twice
  the layer's distance from middle gray, cut at black and white; it is read from
  and written to Photoshop files, and kept in OpenRaster files by a name of
  ours. The spec numbers it 19, after Pass Through, so that the others keep
  theirs.

- **UX-370 Path blur (#577).** Filters › Blur has *Path blur*, with a live
  preview, on the selection's area. A drag on the picture draws a path (each
  drag its own, as Picture hose's strokes are; the panel says to drag along
  the way things move), shown as arrows from point to point; Undo last takes
  back the last path and Clear all of them. Near a path the picture is blurred
  along the path's direction, the blur as long as *Length* (percent of a tenth
  of the picture's short side) where it is strongest and fading with the
  distance from the path until it is gone at *Reach* (percent of half the short
  side). A path drawn from either end gives the same blur, and separate paths
  keep their own directions. With no path it changes nothing. Agents pass the
  paths as `strokes`, `[x, y, stroke number]` each.

- **UX-371 Satin layer style (#584).** The Style menu of the Layers panel has
  a ninth kind, *Satin* (docs/requirements/layer-styles.md): soft, wavy shading
  inside the layer's shape, made of two copies of it shifted opposite ways and
  blurred, drawn above the layer in a color, blend mode and opacity of its
  own, with an angle, a distance, a size and *Invert*. A layer has up to nine
  styles, one of each kind (L-130, L-131; the spec's most is nine).

- **UX-378 Export fits a size (#615).** File › Export has *Fit to size*: a
  largest file in KB (200 to start) and a *Fit* button. It sets the highest
  quality (JPEG, WebP, AVIF) whose file is at most that size, and says
  "Quality 72%". If even the lowest quality is too big, or the format has no
  quality, the longest side is also lowered in steps of about 15 percent and
  the line says it ("Quality 40%, 1300 px"). When no size down to 32 pixels
  fits it says "No picture that small can be made." and changes nothing. The
  settings stay editable afterwards. The size is a limit, not a promise about
  a portal's rules.

- **UX-379 Redact (#617).** The command search finds *Redact* (Fill group;
  the operation `redact` for agents). It covers the selection, or the whole
  picture when nothing is selected, so that what was there cannot be brought
  back: *Block* (a solid color, black to start) or *Tiles* (flat tiles of
  8 to 64 pixels, 16 to start, each holding one color). It is not a blur,
  which software can sometimes undo. The result is ordinary pixels, so any
  export keeps it covered; layers below a pixel layer are not touched, so
  flatten or redact the picture the person is sending. The description says
  to use it for faces, plates and text.

- **UX-380 Batch convert does the usual jobs of a folder (#620, #619).**
  Besides the folders, the macro, the format, the quality, the longest side,
  the sharpening and the watermark (UX-178), the dialog has *Fit to size*
  (KB, 0 = as it is: each file is the best quality that fits, as File >
  Export's, and a picture that cannot be made that small fails alone, saying
  so), *Photo details* (kept, as in Export), *Include subfolders* (the
  folders below the source are done too and the copies keep that layout; a
  destination inside the source is not entered again) and *Add to the name*
  (`-web` makes `photo-web.jpg`). Nothing is overwritten. The `macro` tool's
  `batch` has the same as `max_kb`, `strip_metadata`, `subfolders` and
  `suffix`, with `sharpen`; it takes a saved macro's `name`, steps given in
  the call (`steps`, nothing is kept), or neither, and its reply names the
  copies written. A run that writes nothing says so: "There are no pictures
  in the source folder." (an error to an agent, never a success).

- **UX-381 Batch convert uses the cores (#622).** The pictures of a run are
  worked on several at once (the cores but one, at most four). Their names
  are settled first, in the folder's order, so two results never take one
  name, whatever finishes first; the report lists them in that order; Stop
  ends the run after the pictures being worked on, and the rest are not
  started.

- **UX-382 Macros are handed on, and some come ready (#621).** Edit >
  Macros has *Export macro* (a submenu naming each macro; the desktop asks
  where to put `name.json`) and *Import a macro…* (a file of macros from
  another person or machine; the browser has no files). An imported macro is
  the person's own: a name already taken gets " (2)", " (3)", and nothing is
  replaced. A file is refused whole, saying why, when it is not a macros
  file, has a macro without steps, or has a step that is not one a recording
  makes: only `apply`, `select`, `layer` and `looks` (and the built-in
  commands) may be in a shared macro, so a file cannot save over a picture,
  run a batch over folders or generate on the person's account. Ready-made
  macros besides the two dust cleaners: *Make it black and white*,
  *Sharpen gently*, *Enhance in one click* and *Cut out the subject* (select the subject and
  mask from it; it needs the subject model). They play from the menu, in Batch
  convert's Macro box and by name for agents, and cannot be deleted. There
  are no conditions or variables in a macro.

- **UX-383 Targets in Export and Batch, a white background, and a warning
  after Redact (#614, #617).** File > Export and File > Batch convert have
  *Fit for*, the same eleven targets as Crop's (UX-295): each copy is cut from
  the middle to the target's proportions and scaled to exactly its size, up
  or down, and the Longest side is not used (choosing a target clears it;
  Fit to size may still lower it to reach a file size). *White background*
  fills what is clear with white, in any format (a JPEG is over white
  already; a PNG or WebP of a cutout keeps its transparency otherwise), for
  store and passport photos; Export offers it when the picture has
  transparency. The Result line says the target's size; the file-size
  estimate, Fit to size and the written file all use the cut copy. The
  `macro` tool's `batch` has `fit_for` (the names of `save_image`'s) and
  `white_background`; `fit_for` with `long_side` is refused. The cut copy
  is one flat layer that keeps the photo's details. After *Redact* (UX-379),
  Export warns, beside the Photo details box, that the file still carries
  the camera, copyright and location details while the box is ticked, and
  says to untick it; no warning for a picture that was not redacted or
  has no details.

- **UX-384 Select › All faces, more passport sizes, numbered copies (#617,
  #614, #616).** *Select › All faces* (the command search finds it; `select
  {shape: faces}` for agents) selects the face of every person, each
  outline (the hairline to the chin) grown by a tenth, found by the face
  finder (the Beauty model; offered for download when missing); no face is
  "No faces found." and selects nothing. It is for covering faces with
  Redact (UX-379). Crop's Fit for, Export, Batch convert and the agents'
  `fit_for` also have *Passport photo, 50 × 70 mm* (600 × 840: Canada,
  Brazil) and *33 × 48 mm* (390 × 567: China). In Batch convert's *Add to the
  name* (and `suffix` for agents), `{n}` is the picture's number in the run,
  padded to the count's width (`-{n}` on ten pictures gives `-01` to `-10`).

- **UX-385 Export previews the copy (#615).** Under the file size, File >
  Export has *Preview*: *None* (to start, so the dialog stays short),
  *Copy* or *Original*. Copy shows a small picture (in a 360 × 240 box that
  is kept free while it is made, so the buttons do not move) of the copy as
  the file will show it: the file is made, read again and shown, so a low
  quality, a size limit or a target's crop can be seen, not guessed.
  Original shows the picture it is made from (cut to the target when one is
  chosen), the same size. It is made in the background with the size
  estimate and only while it is asked for, and the last one stays until the
  next is ready; a format that cannot be read back (the vector one) shows
  none. The e2e harness refuses native file dialogs for every test.

- **UX-386 File › Export for platforms… (#618).** One picture, a copy for
  every place it will be shown (desktop). The dialog lists Crop's targets
  (UX-295) with their sizes, to tick; the six social ones (the posts, the
  story, the thumbnail, the link preview, the pin) are ticked to start. A
  folder (typed or chosen) and *Export* write one JPEG per target, quality
  90, a light output sharpening and a white background, each cut from the
  middle to exactly the target's size, named `picture-target.jpg`
  (`trip-story-or-reel.jpg`); nothing is overwritten (" (1)" is added). The
  originals are not changed and the open picture stays as it was. The end
  says how many copies were written. Agents do the same with `save_image`'s
  `fit_for` for each target, or `macro batch` with `fit_for` for a folder.

- **UX-387 Keep the whole picture, with a margin (#624).** With a target
  chosen (UX-383), File > Export and File > Batch convert offer *Keep the
  whole picture* and a *Margin* (0 to 40 %, 10 to start): the picture is not
  cropped to the target's proportions but fitted inside it, centered, with
  that room on each side, on white (*White background*) or on clear. A
  cutout is trimmed to what is not clear first, so the product, not the
  empty page around it, is what is centered and sized. Agents: `macro batch`
  with `fit_for`, `keep_whole` and `margin_percent`; `keep_whole` without
  `fit_for` is refused.

- **UX-388 Product shadow (#623).** A ready-made macro (UX-382): the active
  layer gets a soft drop shadow (45 % opacity, 18 px down and a little
  right, 28 px soft) that follows its shape, so a cutout stands on its page.
  The layer's own pixels are not touched, and the shadow stays an editable
  layer style. It plays on every picture of a batch, after a cutout.

- **UX-389 Starting layouts and a Brand (#618).** File › New from a layout…
  (and the command search) makes a new picture from one of four layouts:
  Sale banner (1200 × 628), Product card (1080 × 1080), Social post
  (1080 × 1350) and Flyer (1240 × 1754). Each is ordinary layers, nothing
  locked: the background (with the main color in its big area: all of it, a
  band under a card, a flyer's header), one editable text layer for each line
  of words ("SALE", "Up to 50% off", "Product name", "Your headline here",
  "Event title" and so on, in the interface's language) and, when the brand
  has a logo, a layer of its own in the top left corner, at most a fifth of
  the canvas. The window has *Your brand*: a *Main color*, a *Text color*
  (the color of words on the main color; words on the page itself are
  dark), a *Font* and a *Logo file*, kept in the settings ([BRAND]) so the
  next layout starts from them; a logo that cannot be opened says so and
  nothing is made. No cloud templates, nothing to subscribe to. What is not
  done: reflowing a design to another size (File › Export for platforms…
  and Fit for cut copies from it) and a library of brand sets.

- **UX-390 Look like one picture; Repair an old photo (#627, #626).** File ›
  Batch convert has *Look like*: a picture (typed or chosen) and a
  *Strength* (80 % to start), and every copy takes on its color and
  brightness (Match colors' statistics) before anything else is done to
  it, so a whole shoot comes out alike. Agents: `macro batch` with
  `match_to` (a file path) and `match_strength`. A reference that cannot
  be read stops the run in words. The ready-made macro *Repair an old
  photo* (UX-382) removes dust and scratches (the Dust cleaner for dark
  specks), puts the levels back and enhances, in one step and in a batch.

- **UX-391 Resize design for… (#618).** File › Resize design for… (and the
  command search) lists Crop's targets (UX-295); *Create* makes the open
  design on a canvas of that size as a new picture named "name (target)",
  the open one untouched. A layer that fills the canvas (what is not clear
  spans 90 % of both sides) is a background: it is scaled to cover the new
  canvas and kept where it is positioned, the middle to start; the window
  shows the new canvas with the picture in it, dragging the picture (or,
  once it is clicked, the arrow keys) moves the part the canvas keeps, and
  *Reset* brings the middle back. Every other layer keeps its shape (one
  scale for all of them, the smaller of the two that fit the new canvas) and
  its place in proportion (its center, kept inside the canvas); its mask
  moves with it. Text stays a text layer, its size scaled by the same, and
  made smaller if it would be wider than the canvas. Layer styles are not
  scaled, adjustment layers keep their settings, and a layer's extra light
  (HDR) is not carried. Used on a layout (UX-389) it gives the banner as a
  story, the post as a thumbnail.

- **UX-392 Passport photo in one step (#614, desktop).** File › Passport
  photo… (and the command search) makes a passport photo of the open picture:
  the largest face the face finder sees; the picture turned so the eyes are
  level; the head scaled and placed for the chosen standard, on its exact
  pixel size (the four of Crop's Fit for: 2 × 2 in 600 × 600, 35 × 45 mm
  600 × 771, 50 × 70 mm 600 × 840, 33 × 48 mm 390 × 567); with *White
  background* (on to start) the person on white (the subject model's mask),
  and white where the picture has nothing. The head (chin to crown, the
  crown estimated 22 % above the forehead point's distance from the chin) is
  60 % of the height for the 2 × 2 in, 74 % for 35 × 45 mm, 48 % for
  50 × 70 mm and 62 % for 33 × 48 mm (the middles of what the authorities ask),
  centered across with its middle at 46 % of the height, which puts the eyes
  about 57 % up from the bottom. *File size up to* (200 KB to start) is used
  when the new picture is made: it opens as a new picture and File ›
  Export opens at once, as a JPEG without the photo's details, with that size
  for Fit to size. The window says the head size is estimated and to check
  it against the country's rules. A picture with no face says so and makes
  nothing; the models (face finder, and the subject model for white) are
  offered for download when missing.

- **UX-393 Three more layouts, and brands kept by name (#618).** File › New
  from a layout… (UX-389) has three more layouts: *Invitation* (1080 × 1528:
  a frame of the main color around a light page; "You are invited", the
  event's title, date and place, details), *YouTube thumbnail* (1280 × 720:
  the main color, the title large and left, a light tag with "Episode 1") and
  *Story promo* (1080 × 1920: the main color in the top three fifths with
  "NEW" and a line, the product's name and "Swipe up" on the light part).
  Like the first four they are ordinary layers, the words text layers. Under
  *Your brand* the window keeps brands under a name: *Saved brands* lists them
  (choosing one fills the colors, font and logo), *Save brand* keeps the
  present one under the name typed (the same name replaces it), *Delete*
  removes the one named. They are in the settings ([BRANDS]) in their order.

- **UX-394 A dialog stays reachable on a short window (QA, 2026-11-10).**
  File › Batch convert has many rows (about 770 px tall with its newer
  options). In a window shorter than that its rows scroll (the window's
  height less 230 px, at least 160) and *Convert* and *Close* stay on the
  screen, with the title not pushed off the top. The same for Export is #629.
  Layouts (UX-389, UX-393): an invitation's logo sits inside its frame, and a
  product card's name and description keep clear of the price band.

- **UX-395 Agents: a passport photo and a size limit (#614, #615).** The
  tool `passport_photo {image, standard, white_background}` makes the
  passport photo of UX-392 as a new image (the standard is passport_2x2,
  passport_35x45 by default, passport_50x70 or passport_33x48; the person on
  white unless `white_background: false`); it says the head size is
  estimated, and, without the face finder (or the subject model for white)
  downloaded, says which is missing; with no face it says so. It is desktop
  only. `save_image` takes `max_kb` (5 to 50000): the copy is the highest
  quality that makes a file of at most that many KB (the picture scaled down
  only when even the lowest quality is too big), after the cut of `fit_for`
  when there is one; with a `fit_for` the target's size is exact, so a limit
  that only fits a smaller picture is refused, saying so; with `long_side`
  it is refused. The assistant's prompt tells it that a passport, visa or ID
  photo is one call to `passport_photo`, then `save_image` with `max_kb` when
  a file size was asked.


- **UX-396 Export in a short window (#629).** When the window is under 760 px high, the rows of File > Export scroll inside the dialog, so Export and Cancel stay on the screen; in a taller window they are laid out as before.

- **UX-397 Check for a store (#631, #642).** File › Check for a store…
  measures the open picture against a store's main-image rules and says, for
  each rule, whether it passes and what was measured: the smallest size (the
  longest side), a pure white background (RGB 255, 255, 255 on the picture's
  edge, saying how much is only nearly white, which a store may suppress) and
  the product's share of the frame (Amazon main image: 85 percent). The
  stores are Amazon main image, eBay, Etsy and Shopify; the rules are each
  store's published guidance as of 2026-11, the dialog says they change, and
  nothing says a store will accept the picture. Make a fixed copy opens a new
  picture: the product (what is neither clear nor nearly white) trimmed,
  scaled to fill the store's share (the rule plus 2 percent, else 90
  percent) of a square and centered on pure white; with no product it says
  so. The same is the tool `marketplace_check {image, store, fix}`. Padding a
  whole catalog to square without cropping is Batch with Fit for a square
  target, Keep whole and White background (UX-382).

- **UX-398 Passport photo: a sheet of copies, and the countries named (#632).**
  The Passport photo window has Print sheet (None, 4 × 6 in, 5 × 7 in, A6,
  A4). Asked, it makes a second picture of the paper at 300 dpi, portrait or
  turned (whichever holds more), with as many copies as fit at the standard's
  printed size (2 × 2 in, 35 × 45, 50 × 70, 33 × 48 mm), a 2 mm gap, a 3 mm
  margin, the grid centered, and a thin gray line round each copy to cut
  along; it says how many copies and to print at 100 percent. The photo is
  still made and still opens Export. A photo bigger than the paper makes no
  sheet. The standards' descriptions name the countries they serve: 2 × 2 in
  for the US and India; 35 × 45 mm for the UK, the EU, Australia, Japan,
  Korea, Russia and many others; 50 × 70 mm for Canada and Brazil; 33 × 48 mm
  for China. (Other sizes are added as a standard when its head share is known.)

- **UX-399 Export: the place apart from the rest (#636).** Export and Batch
  have *Keep camera and copyright* (on: the photo's details stay; off: none
  do) and, while it is on, *Keep where it was taken (GPS)*. Unticked, the
  place is taken out of the EXIF block (the GPS directory and the bytes of
  its values, so no coordinate stays in the file) and of the XMP packet
  (`exif:GPS` values), and everything else is kept. Saving through JPEG, PNG
  and WebP keeps the place when asked to (tested for each). The agent tools
  take `strip_location` (save_image and the macro tool's batch). Not done
  here: editing IPTC fields and a metadata template for Batch.

- **UX-400 Arabic in a text layer (#645).** A text layer's Arabic is drawn
  joined (initial, medial, final and isolated forms, lam-alef) and in visual
  order for a right-to-left line, by the same rules and the same font as the
  interface (`src/arabic.rs`, Noto Sans Arabic): an Arabic word is one
  connected stroke, a Latin word or a number inside an Arabic sentence keeps
  its own left-to-right order, the Arabic-Indic digits are drawn, and the
  "letters this font cannot draw" warning does not list Arabic letters. The
  rest of the line is in the font the layer has. On the desktop the Arabic
  font is part of the program; on the web it is the one fetched for an
  Arabic interface, so a text layer made in another language shows the
  letters apart until it has arrived (a gap to close with a fetch on first
  Arabic text). Not done: vowel marks (the shaper leaves them out), Persian
  and Hebrew corpora, colour emoji (#645 stays open for them).

- **UX-401 Snapshots (#637).** Edit › Take snapshot… keeps the picture's
  layers under a name (the default is "Snapshot N"; a name already used is
  replaced; at most 8 are kept, the oldest going first, each being a copy of
  the layers). Edit › Go back to snapshot › name brings those layers back as
  one History step, "Go back to snapshot name", that Undo takes back like any
  step; Delete snapshot › name forgets one. Snapshots belong to the open
  picture: they are not written to files and not History steps themselves.
  Named in the command palette as Edit › Take snapshot….

- **UX-402 Pictures to one PDF (#644).** File › Save all as PDF… (desktop)
  writes every open picture into one PDF, a page each in the order of the
  tabs, each page the picture's visible result as a JPEG at quality 85 and as
  big as the picture at 200 dpi, so it prints at its size. The tool
  `save_pdf {path, images, dpi, quality, overwrite}` does the same for the
  images named (default: all open), refusing a path that does not end in
  .pdf and one that exists. Not done: whitening the page and removing the
  shadow of a phone photo, a text layer from OCR, a page size apart from the
  picture's.

- **UX-403 What a merge costs on a big file (#638, measured 2026-11-10).**
  Exposure fusion and Focus stack of three 45-megapixel pictures (8000 x 5600)
  take about 27 and 29 seconds on this development machine (release build,
  other work running) and peak at about 4 GB of memory, 395 MB of it the
  pictures themselves: about 4 bytes a pixel for each shot beyond the inputs,
  so five 100-megapixel shots would want about 15 GB, which W-35 refuses in
  words when the computer lacks it. Nothing hangs or takes hours. The
  measurement is `cargo test --release --lib -- --ignored --nocapture
  merge_cost_on_big_files`. Not yet measured: Panorama (needs real overlapping
  pictures) and a tiled, memory-bounded fusion, which would be the next step if
  a set does not fit.

- **UX-404 Alt text (#640).** File › Suggest alt text… (desktop) reads the
  open picture with the on-device picture reader (Florence-2, the model the
  assistant uses) and shows a one-sentence description in a window to edit
  and copy, saying the reader can be wrong. Without the model it offers to
  download it, then runs. Nothing leaves the computer. Not done: writing it
  into the file's description on export, and a Decorative choice.

- **UX-405 An animated GIF under a size limit (#643).** Export's Fit to size
  (and `save_image`'s `max_kb`, Batch's size limit) works for an animated GIF
  as for a still: the frames, all of them, are scaled down in steps until the
  file is at most that many KB (a GIF has no quality to give up first). Tested
  with four noisy frames cut to a third of their size. Not done: presets for
  chat services' limits (the numbers quoted for Discord, Slack and email
  disagree: they need a source and a verified date before they are shipped),
  fewer colors and a lower frame rate as further ways to fit, and animated
  WebP's own check.

- **UX-406 Every control has a name (#649, first step).** Every button,
  combo box, slider, check box, text field, radio button, tab and menu item in
  the main window and in the dialogs of the File and Edit menus (Export, New
  from a layout, Passport photo, Check for a store, Export for platforms,
  Batch convert, Take snapshot, New collage, About, the Layer menu and the
  second view) has an accessible name, so a screen reader can say what it is;
  `every_control_has_a_name` holds it. The audit also found and fixed the one
  field that had none (the snapshot name). Not done: reading order and focus
  order, a keyboard path to every tool and panel, high contrast, and a trial
  with a real screen reader; #649 stays open for them.

- **UX-407 A brand's logo keeps its clear areas (QA 2026-11-11).** The logo
  of New from a layout is read with its coverage (a transparent PNG or WebP,
  an SVG drawing), and its clear areas stay clear on the logo's layer, so the
  layout shows through; it was read as plain colors, which made a black box of
  every clear area. Test: `a_logo_keeps_its_clear_areas`.

- **UX-408 The answers say what was done (#654).** `save_image` with
  `max_kb` says the limit, the size written and the quality chosen, and the
  size it came out at when the picture was scaled down to fit; `save_pdf` with
  an empty list of images says the list is empty (not that nothing is open);
  `open_image` refuses `page` for a file that has no pages, and `save_image`
  refuses a `strip_location` that is not true or false. Batch convert says,
  for each copy that came out smaller than its target (Fit for) because the
  size limit could not be met at the target's size, what size it is and why.

- **UX-409 Snapshots hold a bounded amount of memory (QA 2026-11-11).** Taking
  a snapshot (UX-401) first asks for room as any copy of the picture does
  (W-23, W-35) and says why when there is none; the snapshots of one picture
  hold at most 1.5 GB between them: when a new one would take them past it
  the oldest go (the newest stays), as they do past the eighth.

- **UX-410 The passport photo of a big picture is quick (QA 2026-11-11).** A
  picture of more than 4096 pixels along its longer side is worked on at that
  size (the photo itself is a few hundred pixels): a 54-megapixel portrait
  took a minute, now seconds.

- **UX-411 The store fix tries again until the product fills the share (QA
  2026-11-11).** The fixed copy of Check for a store is drawn at the share
  asked plus a little; if what is measured on it (a soft edge counts as the
  white it is nearly) is under the share, it is drawn a little bigger, up to
  95 percent (past that the product would touch the edge, which stays pure
  white). Ten random pictures of any size go through check and fix in a test.

- **UX-412 The Passport photo window survives the model offers (QA
  2026-11-11).** When Create needs a model that is not here (the face finder,
  then the subject model for the white background), the window stays open
  under the offer: declining leaves it as it was (untick White background to
  go on without the subject model), and when the download arrives Create is
  pressed again with the same choices. The window used to close, and open
  again with its defaults after a download.

- **UX-413 The new copy-making tools ask for room (QA 2026-11-11).**
  `passport_photo` and `marketplace_check` with `fix` are held to the same
  memory as an edit (W-35): a picture the computer has no room to work on is
  refused in words rather than the system ending the program.

- **UX-414 The menus are regrouped so none is longer than about twelve
  entries (2026-11-12).** The File, View, Select and Layer menus had grown to
  21, 22, 16 and 16 entries. Now: **File** (12): *New ›* (New…, from clipboard,
  from a description, collage, from a layout), Open…, Open a sample ›, Open
  recent ›, Close, Reload, Export…, Batch convert…, *Prepare for ›* (Export for
  platforms, Save all as PDF, Suggest alt text, Check for a store, Passport
  photo, Resize design for), Save, Save As…, Exit. **Edit** (11): *Paste
  special ›* (Paste with options, Paste from), *Snapshots ›* (Take, Go back to,
  Delete), Generative fill inside *Fill ›*. **Select** (12): All, None, Invert,
  Select subject, Fine edges, Select sky, *Find ›* (Person ›, All faces, All
  text, By words…), Color Range…, Gradient…, Modify ›, Refine edge, *Saved
  selections ›* (Save selection…, Load selection ›). **Image** (12): Size…,
  Canvas size…, Crop to selection, Scan document…, Transform ›, *Smart resize ›*
  (Content-aware scale, Enlarge (AI), Generative expand), Add border…, Frames…,
  Duplicate area, Mode ›, Color profile ›, Combine with another image ›.
  **Adjust** (13): the three local tools (Graduated filter, Local control
  points, Frequency separation) are in *Local ›*. **Layer** (14): Bring forward
  and Send backward are in *Arrange ›*; Layers panel is in View › Panels.
  **View** (10): Zoom in, out, fit, 1:1, Zoom ›, HDR view ›, *Appearance ›*
  (Theme, Monitor profile, Language, Interface size), *Show ›* (Animate
  selection, rulers, clipping, guides, grid, snap, grid spacing), *Panels ›*
  (Toolbox, Operation panel, Second view, Layers panel), Command palette….
  Nothing is removed and no command changes; the command search (Ctrl+K)
  finds everything by name and shows the new path. Tests: the end-to-end tests
  click the new paths; `every_menu_has_at_most_fourteen_entries` keeps the
  count.

- **UX-415 Test windows stay off the owner's screen (owner, 2026-11-13).** Runs
  that drive scratch windows by the hundreds (the assistant benchmark, the
  small-model runs) must not cover the owner's screen. `scripts/adhoc.py`
  starts each window on the X display `ADHOC_DISPLAY` names (a nested
  display such as Xephyr's, or Xvfb's) when it is set; there the window
  draws as usual and the GUI driver works. A minimized window does not do:
  on X11 it stops drawing after its first frame and the driver finds
  nothing to click (tried and dropped).

- **UX-418 A text layer's line reads in the direction of its first letter
  (#645, 2026-11-20).** In a text layer each line is a paragraph whose
  direction is that of its first strong letter (UAX #9, P2 and P3): "Hello
  مرحبا" reads left to right, "Hello" at the left and the Arabic word,
  joined and right to left, after it; "مرحبا Hello" is a right-to-left line
  as before (UX-400); a line with no letter is left to right. Inside a
  left-to-right line a number after an Arabic word goes with the Arabic run
  (W2 and N1: "Total: مرحبا 12" is drawn "Total: 12" then the word), its
  digits in their order. The interface's own texts in Arabic stay
  right-to-left paragraphs. (Before, every line with an Arabic letter was
  drawn as a right-to-left paragraph, "Hello" ending up at the right.)

- **UX-419 Persian in a text layer (#645, 2026-11-20).** Persian's own
  letters (pe, tcheh, jeh, keheh, gaf, farsi yeh) are drawn from the
  program's Arabic font and joined as Arabic is. The zero-width non-joiner
  that Persian writes inside words ("می‌خواهم") ends the join there and
  draws nothing, and the other characters with no glyph of their own (the
  joiner, the direction marks, the word joiner, the byte-order mark) draw
  nothing and are not reported as letters the font cannot draw. (Before,
  the non-joiner was listed among the missing letters.)

- **UX-420 Hebrew in a text layer (#645, 2026-11-20).** Hebrew letters,
  points and presentation forms are drawn from the program's Hebrew font
  (Noto Sans Hebrew, cut down to the Hebrew block and its presentation
  forms by `scripts/make_fonts.py`, about 10 KB, in the program on the
  desktop and the web alike), taken when the layer's own font lacks them,
  as the Chinese and Japanese ones are (#676). A line with Hebrew is put in
  visual order by UX-418's rule: a Hebrew line runs right to left with a
  Latin word inside it in its own order; a line that starts in Latin stays
  left to right. The letters are not reported as ones the font cannot draw.
  Colour emoji in text layers are not planned (owner, 2026-11-20: "drop
  color emoji"); an emoji draws in one colour where a font has it.

- **UX-421 A tile effect opens with a tile that shows (owner, 2026-12-09:
  "water and glass/faceted glass does nothing").** Mosaic, Faceted glass
  and Scatter open with a tile of a hundredth of the picture's longer side
  (15 pixels on a picture 1500 wide, 60 on one 6000 wide), not less than 3
  pixels and not more than their sliders allow. They opened with 3 pixels
  whatever the picture, which cannot be seen on a photograph fitted to the
  window, so the effect looked as if it did nothing. The filters with a
  window (Smoothing, Spot removing, Minimum, Maximum, Clean background)
  still open with 3.

- **UX-422 An operation from a menu is for the picture, whatever the tool
  (owner, 2026-12-09: "use for brush must be clicked otherwise it is
  globally applied").** With a painting tool chosen, an operation opened
  from a menu, the search or the Gallery opens as with any other tool: with
  its preview and Apply, which applies it to the picture or the selection;
  one with nothing to set runs at once. Beside Apply and Cancel the panel
  has "Use for brush" for an operation that can paint: pressing it makes
  the operation the brush's effect and closes the panel, nothing applied.
  An operation chosen in the brush's own selector (Any operation…,
  Settings…; B-3, B-5) is for the brush as before: the one button reads
  "Use for brush" and there is no preview (UX-377). This replaces B-6 and
  the first sentence of C-6: before, any paintable operation chosen while
  the Brush tool was active only set the brush's effect, with no way to
  apply it, so the picture did not change. Tested in
  `any_operation_can_be_the_brush_effect` and
  `any_operation_lists_only_what_can_paint`.

- **UX-423 A panel asks for its marks in a person's words.** Heal spots,
  Local control points, Perspective (corners), Stroke selection and Remove
  object need something marked on the picture or selected first. Opened
  without it, and on Apply, each says what to do first ("Click each spot on
  the picture first, or paint over it.", "Select what to remove first."),
  translated; the operation's own error names its parameters ("spots: give
  1 to 200 points, each [x, y, dx]"), which is for an agent, and stays what
  an agent is told. Finding (ad hoc sweep of every operation's panel,
  2026-12-09): Apply showed the agent's sentence, and the panel said "The
  preview could not be made; Apply may say why." as it opened. Tested in
  `a_panel_asks_for_its_marks_in_a_persons_words` and
  `a_missing_mark_is_asked_for_in_a_persons_words`.

- **UX-424 A panel reopens with the values last applied (owner,
  2026-12-10: "a panel reopens with the values last applied in this
  session, and Reset returns to defaults it is").** An operation's panel
  opens with the settings it was last applied with from its panel in this
  session; before that, and in a new session, with its defaults. A value
  changed and cancelled is not kept. Reset returns the panel to the
  defaults. Not kept, because they belong to one picture: marks on the
  picture and other pictures named in the settings, and the settings of
  the operations measured on one picture: Canvas size, Size, Crop,
  Perspective (corners), Straighten and Scan document. The older panels follow the same rule: their
  values were kept already, but the window or tile size, Gamma, the
  brightness curves and Rotate's angle went back to the start each time;
  now each of the window and tile panels keeps the size it was applied
  with, apart from the others' (they shared one), and a tile panel's Reset
  returns to the tile for the picture (UX-421). What an agent or the
  assistant applies does not change what a panel opens with. Tested in
  `a_panel_reopens_with_the_values_last_applied` and
  `a_panel_measured_on_one_picture_opens_at_its_defaults`.

- **UX-425 Perspective's corners are dragged on the picture (owner,
  2026-12-10: "Perspective - fix the UX").** Perspective (corners) opens
  with a frame on the picture a tenth in from each side, its corners drawn
  as handles; a drag moves the corner nearest where it starts, and Apply
  makes what is inside the frame flat. The panel says "Drag each corner of
  the frame onto a corner of what should come out flat: a page, a
  painting, a screen."; Clear puts the frame back where it started. The
  panel shows the frame on the picture rather than a preview of the
  result, which is a different shape. The coordinates are no longer typed:
  the list stays for agents; an outside agent's call without it is still asked for the corners (UX-423), and the built-in assistant's opens the panel (UX-429). Finding (ad hoc sweep, 2026-12-09): the panel
  asked for the corners as text. Tested in
  `perspective_opens_with_a_frame_to_drag_onto_the_corners` and
  `a_perspective_corner_is_dragged_into_place`.

- **UX-426 Each operation is found once in the search (owner,
  2026-12-10).** Rubber was listed twice, as Effects › Rubber and Effects ›
  Warp & liquify › Rubber, the same operation; only the second is left.
  Tested in `rubber_is_found_once`.

- **UX-427 Specks works at the speed of the other noise methods
  (2026-12-10).** Reduce noise's Specks looked at every pixel of each
  pixel's window, which took about 40 s on a 24-megapixel photo with a
  large window. It now keeps a running count of the window's values row by
  row, on every processor core, with the same result to the pixel. Tested
  in `specks_match_the_window_scan`.

- **UX-428 The first preview comes at the size the picture is seen at
  (2026-12-10).** A panel's first preview of a picture under 4 megapixels
  was made at full size, so an effect like Stroke paint or Line drawing
  showed nothing for many seconds after the panel opened. A picture over
  1 megapixel that is seen at three quarters of its size or less now
  previews first on a copy the size it is seen at (512 to 2048 pixels
  across), then at full size once the settings rest, as larger pictures
  did (UX-56). Apply always uses the full-size result. Tested in
  `a_quick_preview_is_the_size_the_picture_is_seen_at` and
  `a_photo_seen_small_previews_quickly_then_in_full`.

- **UX-429 The assistant opens the panel of an edit that needs marks it
  did not give (2026-12-10).** Asked to flatten a page or heal spots, the
  built-in assistant could call Perspective, Heal spots or Local control
  points without their corners or spots, and the call failed with a
  sentence written for an agent. Such a call now opens the operation's
  panel for the person, as Guide me does (Perspective with its frame to
  drag onto the corners), and nothing fails. An outside agent's call is
  still told what is missing. Tested in
  `an_edit_without_its_marks_opens_its_panel`.

- **UX-430 A slow effect seen at full size previews at half size first
  (2026-12-10).** With a photo seen at its own size or larger, UX-428's
  copy the size it is seen at saves nothing, so an effect that takes
  seconds (the model effects, Lens blur, Deblur, Oil paint, Stroke paint
  and the other paint media) still showed nothing until its full preview
  was done. Over 1 megapixel, those now preview first on a copy half the
  picture's size, softer for a moment, then sharp. Quick effects
  (adjustments) go straight to full size as before. Tested in
  `a_quick_preview_is_the_size_the_picture_is_seen_at`,
  `slow_previews_are_of_operations_that_can_use_a_copy` and
  `a_slow_effect_at_full_size_previews_at_half_size_first`.

- **UX-431 The words typed to the assistant are larger than the text
  around them (2026-12-29, a first-time user: "the prompt box in small
  type is very hard to look at").** The prompt under the picture is where
  a person writes whole sentences, and it was set in the interface's
  ordinary size. It is set at 15 points, on the desktop and in the
  browser, its placeholder too
  (`the_prompt_is_larger_than_the_text_around_it`).
