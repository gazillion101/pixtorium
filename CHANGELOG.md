# What's new in Pixtorium

Pixtorium is in open beta: expect rough edges, and keep copies of pictures
that matter. Each release's installers are at https://pixtorium.com/download/.

## 0.8.2 — 2026-12-28

- Pixtorium is open source, under the Apache-2.0 license: the code is at https://github.com/gazillion101/pixtorium, free to read, build and change. The name Pixtorium and its logo are not part of that license. The signed installers here stay what they were: free during the open beta.
- Help › Send feedback… opens a new issue on GitHub, with the version and system filled in, instead of a mail.
- Image › Frames has new textures under the same names: the 23 frames are new photographs (bark, moss, grass, snow, ice, marble, granite, banded stone, paper) and the 21 mats are redrawn. A frame added again to an older picture looks different from the one it had.
- Texture's canvas, cracks, mosaic and padding are redrawn at the same sizes, so the same settings give a similar strength with a different pattern.
- The About box and the installers name the author only, and the list of third-party components credits Whisper (speaking to the assistant) and DCT-Net (Cartoon portrait).

## 0.8.1 — 2026-12-12

- Both built-in assistants (4B and 2B) are retrained to add, replace or change a thing in a photo: "add a boat to the lake" selects where and makes it there, a named sky stays a sky replacement, and words become a text layer. On Pixtorium's benchmark the 4B does 560 of 600 requests right (was 544) and the 2B 561 (was 485). If you have the earlier version it keeps working, the Assistant tab offers the new one, and the old file is removed once the new one is downloaded.
- The built-in assistant is always sent the short instructions it was trained on, on every system, so it answers as well on a Mac as on Linux and Windows.
- A question asked before the built-in model is downloaded is kept: the download is offered right under it, and the question is answered when the model is here. A copy of Pixtorium missing the part that runs the model, or the picture model, says so in plain words, and the picture model's download is offered in the window that needs it.
- The welcome says that the assistant works best with a frontier model and your own key, and what the built-in model is: private, free and offline.
- With an Anthropic key, the instructions are read once and kept, so later requests in a conversation start sooner and cost less.
- Slow effects preview sooner: a photo of a few megapixels previews first on a smaller copy, then sharp; a slider on a slow effect previews when you let go. Deblur, the painting effects and Rotate image are several times faster with the same pixels, Straighten about a third faster, and Deblur, Radial blur and Tilt-shift preview on the graphics card.
- On a Mac with Apple silicon, Denoise, JPEG repair and the enlargements run on the graphics card (CoreML).
- A panel reopens with the values it was last applied with, and Reset returns to the defaults. Heal spots, Local control points, Perspective, Stroke selection and Remove object say what to do first when opened without their marks, and Perspective's corners are dragged on the picture. Mosaic, Faceted glass and Scatter open with a tile size that shows on a photograph.
- An effect chosen from a menu, the search or the Gallery applies to the picture even with a painting tool active ("Use for brush" sets the brush instead).
- A second, smaller built-in assistant (desktop): Pixtorium Assistant 2B, used by default on computers with less than 11 GB of memory. Settings has a Built-in model choice (Automatic, 4B, 2B); a model already downloaded keeps working until the chosen one is here.
- The welcome no longer says "No graphics card was found" when the graphics device simply has not answered yet, as could happen at the first start on a Mac: it says the device could not be read yet, asks again, and decides what to offer once it knows. The window no longer waits while it asks.
- The assistant copies a person or a thing from another open photo onto a new layer, sized like the people already there, matched to the picture below and given a shadow, and says what it cannot do.
- A folder job or a save that was asked politely and wrote its files is no longer repeated as if nothing had changed, and a folder path the assistant cut short is completed from your request.
- Everything new is translated in all eight languages.

## 0.8.0 — 2026-11-28

- A new built-in assistant, made for Pixtorium (desktop): Pixtorium Assistant 4B, a small model tuned on Pixtorium's own editing conversations in nine languages, about 3 GB, downloaded once and run on your computer with no account. On editing tasks it had never seen, it does as well as a leading cloud model. If you have the earlier built-in model it keeps working; the Assistant tab offers the new one and removes the old files once it is downloaded. The model is also on Hugging Face (pixtorium/pixtorium-assistant-4b).
- The assistant sees your picture, and the editor measures it: ask "is this photo too dark?" and it answers from what the editor finds, offering the fix and changing nothing; "fix what's wrong" makes the editor's own fixes; after every change it says what the change fixed or did not, and puts right a fix that missed.
- "More", "less" and "not that" adjust the last step rather than adding another on top, in most cases.
- Talk to the assistant (desktop): the microphone button beside the prompt, or hold F8. Speech is turned into words on your computer (Whisper), and you read them before sending.
- How-to questions are answered from Pixtorium itself (its menus, commands and help), in the language you wrote in; a polite request ("could you make it warmer?") is done, not explained.
- A whole folder of photos converted, resized or edited in one request, and files the assistant writes go next to your picture; it saves or closes only when asked.
- The built-in assistant starts answering sooner: it reads its instructions once and keeps the reading for the next start.
- Pictures on your computer (desktop): Pixtorium carries a picture generator (stable-diffusion.cpp) and downloads the FLUX.2 klein model (about 5 GB, Apache-2.0) when you ask, from the welcome or the Assistant tab (Picture model: Built in). Pictures are made on your computer, never sent anywhere. A 512-pixel picture takes seconds on a graphics card and about four minutes on a processor alone; the card's memory is shared with the assistant, which steps aside while a picture is made.
- The welcome now looks at your computer first (Your computer): the graphics card and its memory, what that means in plain words, and the parts to download with their sizes, what each is for, and the free disk space, in one button. Nothing downloads without a click. The old warning about 12 GB of memory no longer scares an 8 GB gaming card.
- Settings (the gear in the Assistant tab): Models on this computer lists the assistant, the finding models and the picture model, how much of the graphics memory is in use and what is loaded, with Download and Remove (it asks first).
- One owner of the graphics memory: the assistant, the picture model and the on-device models take turns, are squeezed or run on the processor when there is no room, and the Assistant tab says what happened in words ("Other programs are using the graphics memory, so the picture model runs on the processor").
- View › Monitor profile: for a wide-gamut screen the system does not manage (a P3 monitor under Linux), the picture on screen is shown in the monitor's own space (sRGB, Display P3, Adobe RGB, or a profile file). Only the screen changes, never your files.
- Photoshop files use the color profile saved in them (RGB and gray, Dot Gain included), as a JPEG does: a Display P3 or Adobe RGB file no longer looks flat, and a gray file with a Dot Gain profile matches Photoshop.
- Layer › Layer mask: Harden edge (for glass, jewelry and hard edges), and Refine edge and Harden edge work only inside the selection when there is one.
- Photos with light above white (HDR) keep it through a resize, a canvas change and a turn by an angle, so the saved JPEG still carries its gain map.
- Open and Batch offer Canon CR3 and Fujifilm RAF files; a PDF opens all its pages (the first twenty), even when the file is named something else; an SVG can no longer pull a file of your computer into the picture.
- Snapshots keep to a bounded amount of memory and ask for room; the passport photo of a big picture takes 23 s instead of 58 s and its window survives a model download; the store fix fills the share of the frame the store asks; a brand's transparent logo keeps its clear areas.
- Clearer answers for agents: what a size limit made, an empty list, a flag that is not true or false, and the copies Batch made smaller than their target.
- The pledge list no longer overlaps its text in Arabic, and the questions page names the right menu for Remove background.
- For people who build it: scripts/build_sd.sh builds the picture server (Linux in a container, macOS with Metal), the gate runs inside its own memory limit and sizes its test threads by the free memory, and the graphics-device tests run one at a time.
- The menus are regrouped so none is longer than about a dozen entries (File was 21, View 22): File › New › and Prepare for ›, Edit › Snapshots › and Paste special ›, Select › Find › and Saved selections ›, Image › Smart resize ›, Adjust › Local ›, Layer › Arrange ›, and View › Appearance ›, Show › and Panels ›. Nothing was removed, and Ctrl+K finds every command by name.
- Everything new is translated in all eight languages.

## 0.7.5 — 2026-11-11

- Passport photos in one step (desktop): File › Passport photo… finds the face, levels the eyes, sizes and places the head for the standard you pick (2 × 2 in, 35 × 45 mm, 50 × 70 mm or 33 × 48 mm), makes the exact size with the person on white, and opens Export to fit the file's size. The head size is estimated: check it against your country's rules.
- Canon CR3 files open from their sensor data, the lossless and the lossy kind, as 16-bit pictures you can develop. Before, they showed only the camera's own JPEG.
- Cutouts with fine edges: Select › Fine edges (hair) makes Select subject and Remove background keep hair and fur as soft strands, and find everyone in a group. It uses a larger model (about 1 GB, downloaded when you first use it), so it is slower.
- New picture effects on the desktop: Styles (AI) in Effects › Paint & ink, nine painting looks from public-domain works (Van Gogh, Hokusai, Kandinsky, Munch, Gauguin, Cezanne, Turner, Toulouse-Lautrec and an ink landscape); Cartoon portrait (AI) in anime, 3D, hand-drawn and sketch styles; Outline (AI), a clean edge drawing of a photo.
- Layouts and brands: File › New from a layout… has seven layouts (sale banner, product card, social post, flyer, invitation, YouTube thumbnail, story promo) as ordinary layers in your colors, font and logo, and keeps brands under a name. File › Resize design for… puts a design on another platform's canvas, and File › Export for platforms… writes one copy for each place you tick.
- For stores and shoots: Export and Batch can keep the whole picture inside a target with a margin (a cutout is centered on white), Batch's Look like gives every copy one picture's color and brightness, Export can show the copy as the file will look before you save, and two ready-made macros, Product shadow and Repair an old photo, join the others.
- For stores and sellers: File › Check for a store… measures a picture against Amazon's main-image rules (pure white edge, size, how much of the frame the product fills), or eBay's, Etsy's and Shopify's smallest sizes, says what fails, and makes a fixed copy: the product trimmed, scaled and centered on pure white. The rules are each store's published guidance and change: check yours.
- Passport photos: a print sheet of copies (4 × 6 in, 5 × 7 in, A6, A4) with cut lines, and the standards name the countries they serve.
- Photo details: Export and Batch can keep the camera and copyright but leave out where the picture was taken (the GPS directory and its values are removed, not just hidden).
- Text layers draw Arabic joined and in the right order, with the Arabic-Indic digits.
- Edit › Take snapshot… keeps the layers under a name, and Go back to snapshot returns to them as one step that Undo takes back. File › Save all as PDF… makes one PDF of the open pictures, a page each. File › Suggest alt text… describes the picture on your computer, to edit and copy. An animated GIF can be fitted to a size limit like any other copy.
- SVG drawings and PDF pages open as pictures (desktop and browser): an SVG is drawn 2000 pixels along its longer side, with its clear areas kept; a PDF opens its first page at 150 dpi, and the assistant can open any page or another size. Saving makes a picture of pixels, so keep your file.
- For agents and the assistant: a `passport_photo` tool makes the passport photo in one call, and `save_image` takes `max_kb` for a file that must fit a size limit. Export's rows scroll in a short window, so Export and Cancel stay on the screen.
- Everything new is translated in all eight languages.

## 0.7.4 — 2026-11-08

- Large pictures are safer. The desktop app checks the computer's free memory before an edit and says so, with the numbers, instead of being shut down by the system; closing a picture gives its memory back (after closing many pictures the app used to keep 15 GB). The web editor no longer stops with "the app stopped" when layers of a big picture fill the browser's memory: it asks you to save and reload first.
- Layer commands are lighter on big pictures: copies kept for Undo share unchanged layers, so the 15th Duplicate layer of a 100-megapixel picture takes 7 s and 0.4 GB more, not 20 s and 1.2 GB.
- The app no longer freezes for up to a minute when a very large RAW is open: the open pictures are kept for the next session in the background, with a faster setting.
- A picture or size past 100 megapixels says why ("A picture can have at most 100 megapixels; 20000 × 20000 would be 400.") when you create it, resize it or open a file.
- Arabic: the names of effects, settings and looks on the panels read correctly (they came out scrambled).
- The download page no longer scrolls sideways, and its file table reads on a phone.
- Photoshop files come out closer to Photoshop: a shape whose path crosses itself is filled by the rule its file names, a scaled pattern is sampled from the pixel's center, and a group keeps its own drop shadow or stroke.
- A whole folder in one go. File › Batch convert can now include the folders below, add to each name (`-web`, or `-{n}` to number them), fit each file to a size in KB, leave the photo's details out, cut every copy to a target's size, and fill what is clear with white. It works on several pictures at once. Select › Subject and Remove background are recorded in a macro, so a folder can be cut out. The assistant can do all of this from one request ("make a small JPEG of every picture in this folder, black and white"), and says plainly what it wrote; it used to say it had saved pictures when it had not.
- Output for places: Export has Fit to size (the best quality that fits a size in KB), Fit for (the same targets as Crop: posts, stories, thumbnails, link previews, product photo, and passport photos 2 × 2 in, 35 × 45, 50 × 70 and 33 × 48 mm), White background, and a Preview of the copy as the file will show it. File › Export for platforms… writes one copy for each place you tick into a folder.
- Redact (Edit › Fill) covers the selection for good, with a solid block or coarse tiles, unlike a blur. Select › All faces finds every face to cover, and Export warns when a redacted picture would still carry its camera and location details.
- Macros can be handed on: Edit › Macros has Export macro and Import a macro… (only the steps a recording makes are accepted from a file), and four ready-made macros come with the app.
- Photoshop files: a picture saved with Photoshop's older Brightness/Contrast now comes out as Photoshop shows it.
- Smaller fixes: a macro's steps are named as in the menus; the Paste panel's tolerance slider is labeled like the others; the preview note says "Use for brush" when that is the button.
- Everything new is translated in all eight languages.

## 0.7.3 — 2026-11-06

- The desktop installers catch up with the web editor: everything from 0.7.1 and 0.7.2 (Merge to HDR, Tone map and Panorama; Fujifilm RAF; touch gestures; Photoshop files closer to Photoshop; project files that keep a photo's details; Relight, Depth blur, Frequency separation, Path blur and Satin) is in them.
- The installers are signed: the macOS app with a Developer ID and notarized by Apple, the Windows programs and installers with a Microsoft-verified certificate, so they open like any other app.
- Fujifilm's compressed RAF files open, lossless and lossy, and so do the X-A5 and X-T100's; every Fujifilm RAW tried so far opens.
- Camera RAW files open as 16-bit layers, so the sensor's full range is there for Light, Curves and the other adjustments before anything is thrown away.
- Everything new is translated in all eight languages.

## 0.7.2 — 2026-11-06

- This release is for the web editor at pixtorium.com; the desktop installers are not part of it.
- Touch: a pinch zooms about the fingers and two fingers move the view; two fingers tapped undo and three redo; a finger takes a transform, crop or placement handle from twice as far. Ctrl + wheel zooms about the pointer, and View's zoom commands keep the middle of the view.
- Fujifilm RAF files open: uncompressed files from X-Trans and Bayer cameras (X-Pro1 to X-T3, X-H1, X-S10, X100 and X100S, X-A1, GFX 50S and GFX 100 checked), with the colors fitted to the camera's own JPEG; compressed RAF says so.
- Photoshop files come out closer to Photoshop: Pass Through groups, group opacity and clipping, Curves, Exposure, Colorize and Posterize drawn as Photoshop draws them, the seven remaining blend modes (Linear burn, Darker and Lighter color, Vivid, Pin and Hard mix, Divide), shadows and glows blurred as far, gradient fills over their masks, artboard backgrounds, outside strokes, and layer styles that stay editable. What is not read from a Photoshop file is listed on the site's Photoshop page.
- A project file (.ora) keeps a photo's EXIF and XMP details, and Save never flattens a layered picture without asking.
- Relight and Depth blur from the depth model, Frequency separation with the Linear light blend mode, Path blur, the Satin layer style, local control points that keep their own settings, the Gallery on an empty layer, and AVIF in the browser.
- Everything new is translated in all eight languages.

## 0.7.1 — 2026-11-05

- This release is for the web editor at pixtorium.com; the desktop installers are not part of it.
- Merge to HDR (Image › Combine): a bracket of shots of one scene, this one and one or two others of the same size, becomes one 32-bit picture that holds the scene's light, brighter than white where the scene is; the stops between the shots are found from the pictures. Tone map (Adjust › Tone) brings such light into the range a screen shows, squeezing the large differences of brightness and keeping the detail, so shadows and highlights both show. It is also a gentle local tone compression on an ordinary picture.
- Panorama (Image › Combine): shots that overlap by about a third, from a tripod or a scan in pieces, are placed where their edges match and joined into one picture, with their brightness matched in the overlap and the seams blended.
- The comparison table on the landing page at pixtorium.com drew its text on top of itself; it reads normally again.

## 0.7.0 — 2026-11-05

- Layer styles: the Layers panel has a Style menu with Drop shadow, Outer glow, Color overlay, Gradient overlay, Inner shadow, Inner glow, Bevel & emboss and Stroke. They follow the layer's shape, stay editable (each one's settings are under its name, and it can be switched off without losing them), copy to another layer with Copy and Paste layer style, are kept in OpenRaster files, and are drawn into the pixels by Merge down and Flatten. Agents have the same actions in the layer tool.
- Stroke painting (Effects): the picture painted with curved strokes, the broadest first and smaller ones only where the canvas still differs, following the edges, each stroke with its own width, taper and bristles and with real paint thickness. A Painted group in the Gallery has Van Gogh, Impressionist, Palette knife, Fine brush and Broad brush.
- A pen's pressure works on Linux (X11), and the brush's Pressure controls can drive the size, the opacity or both.
- Merge exposures and Focus stack (Image › Combine): shots of one scene merged into one picture, a bracket by the well-exposed parts of each and a focus series by the sharpest parts, with no HDR file.
- Replace sky (Filters › Light & atmosphere): the open sky replaced by a drawn one (clear, sunset, dusk, overcast, dramatic) or another picture, its brightness matched, the scene tinted a little and the horizon soft.
- Depth blur (Filters › Blur): a blur that grows with distance from the plane in focus, with soft bright discs, from a simple model of the scene or a depth map.
- Content-aware scale (Image): the picture made narrower, wider, shorter or taller by taking out or adding the paths with the least detail, so people and objects keep their size; a selection protects what must not change, and every layer gets the same change.
- Local control points and Graduated filter (Adjust): click a point to adjust brightness, contrast, color richness and structure around it, by distance and by color; or fade an adjustment across the picture along a line or from a point out (a darker sky, a warmer foreground, a vignette).
- New filters and effects: Tilt-shift and Radial blur, Deblur, High pass and Remove chromatic aberration (Filters); Lens flare, Sun rays, Light leaks and Fog (Filters › Light & atmosphere); Solarize, Kaleidoscope, Glitch, Pixel sort, Halftone, Dither and VHS (Effects › Retro & glitch).
- AVIF and OpenEXR: AVIF pictures open on the desktop (8, 10 and 12 bits, with transparency, rotation and wide color) and AVIF HDR photos open with their HDR light; a picture is saved as AVIF, also 10-bit and with its HDR light; OpenEXR pictures open and save with their light.
- Heal spots is painted on the picture, Red eye finds the pupil you click, Color lookup comes with tables of its own, and the on-device models can run on the graphics card (a choice in the Assistant panel, off by default).
- Many small fixes to dialogs and messages: Batch convert, Export, the shortcuts and Release notes windows, failed files named with their reason, and the split view starting where you are looking.
- Everything new is translated in all eight languages.

## 0.6.1 — 2026-11-02

- Adjust › Tone › Dehaze takes haze, fog and mist out of a picture: one Amount slider, gentle on skies, the same result in the live preview as on the whole picture. It works in 8, 16 and 32 bits, on a selection, and as an adjustment layer (Layer › New adjustment layer › Tone).
- iPhone HDR photos (HEIC with Apple's HDR gain map, and HEIC with an ISO 21496-1 gain map) open with their HDR light, like Ultra HDR JPEGs (Image › Mode › 32 Bits/Channel). A photo whose gain map cannot be read opens as before.
- Everything new in 0.6.0 (the on-device AI commands, their settings and notes, the paper-art and landscape effects) is now translated in all eight languages.

## 0.6.0 — 2026-11-01

- On-device AI, with nothing uploaded: Select › By words (type what to select), Select › Person (hair, skin, clothes and more), Select › All text, Remove text, Image › Scan document, Filters › Face & skin (Beauty and Reshape face), Filters › Restore › Colorize (AI), Effects › Paper art › Line drawing (AI), Filters › Noise & artifacts › Remove JPEG artifacts (AI), and Enlarge (AI) that draws sharper detail at 2 times. Each model downloads the first time you use it; pixtorium.com/licenses lists them all with their licenses.
- The AI effects behave like every other effect: a live preview with Hold to compare and Split, and the Brush paints with Denoise (AI), Colorize (AI) and Line drawing (AI), with a spinner while it makes the next part of the picture. Pictures never leave your computer.
- An assistant that runs on your computer, with no Ollama and no key: a built-in model (a 3 GB download the first time) sees your picture, calls the editor's tools and uses the finding models to select by words.
- HDR photos: Ultra HDR and Apple and Adobe gain-map JPEGs open with their HDR light (Image › Mode › 32 Bits/Channel), Light and other adjustments work above white, View › HDR view shows it on an ordinary screen, HDR screens show it bright (macOS, and browsers with WebGPU), and saving as JPEG keeps it as an Ultra HDR file. File › Open a sample has Shanghai at night in HDR.
- Wide-gamut photos (Display P3, Adobe RGB) keep their colors and profile.
- Faster: Gaussian blur, Smart sharpen, Relief, the channel adjustments, Crystallize, Hand drawing, Dust cleaner and many other effects use every core of your computer, and Grain is about four times faster.
- New effects: Vitrage (a stained-glass window), Hand drawing as a colored-pencil drawing, Engrave, Vectorize (the picture traced into flat-color shapes with smooth outlines; also in the browser), and Edit › Fill › Nature (Mountains, Water, Grass, Forest, Landscape, Sand dunes). The Clone stamp is a tool of its own (S).
- In the browser, what only the desktop app does is listed in the menus and the search, marked Desktop; choosing it opens a window that says what the desktop app adds and links the download.
- The page keeps drawing while an operation on a very large picture is handed to its worker, and the Remove JPEG artifacts, Denoise and Colorize panels show their effect as soon as they open.

## 0.5.6 — 2026-10-30

- This release is for the web editor at pixtorium.com; the desktop installers are not part of it.
- Previews on the graphics card: in a browser with WebGPU (recent Chrome and Edge), the live preview of Blur, Unsharp mask, Motion blur, Glow, Halation and the color adjustments (Light, Levels, Curves, Hue / saturation, Vibrance, Color mixer, White balance, Color balance, Black & white and more) is made on the graphics card from a copy of the picture kept there, so it follows a slider even on a large picture, through a selection and at any opacity. Apply makes the result as before. Elsewhere the previews are made as they were.
- Effects › Water & glass › Vitrage: the picture as a stained-glass window, pieces of bold, backlit glass held by rounded lead with soldered joints; Detail makes the pieces smaller and the lead thinner where the picture has small details.
- Hand drawing is a colored-pencil drawing: the picture's edges are drawn as wavering lines in the colors of what they bound, with light hatching in the dark parts, on paper tinted with the picture's colors. It is in Effects › Paper art.
- Frosted window: a large Size makes large ferns of ice instead of a few short, fat blobs.
- Slate: sizes above 100 % enlarge the stone's pattern as they should.
- The menus are tidier: all the glass effects are in Water & glass, Mosaic & glass is Mosaic & tiles, Pixelate is in Flat & graphic, and Layer › New adjustment layer (and the Layers panel's Adjustment button) is grouped as Adjust is, in Tone, Color and Creative.
- Problems are shown as a toast over the picture, with a button to dismiss it, instead of a red line in the status bar; good news stays in the status bar.
- Several effects are faster, Grain about four times.

## 0.5.5 — 2026-10-29

- The desktop installers for Windows, macOS and Linux are back (the last ones were 0.5.2), and the web editor has all of this too.
- Camera RAW files open, besides DNG: Canon CR2 (the 20D to the 5DS), Nikon NEF (D40 to D850, Z 6), Sony ARW, Panasonic RW2 (G1 to S1R) and Olympus ORF (E-3 to E-M1 II, XZ-1, TG-4). Each gives the sensor's mosaic, black level and color pattern, with a color rendering fitted to the file's own JPEG. Canon CR3, Fujifilm RAF and the newest compression modes are not read yet, and say so.
- 16 bits per channel: a 16-bit PNG or TIFF opens as a 16-bit layer (no longer reduced to 8), edits keep the bits (a strong levels stretch of a smooth sky has no bands), and saving as PNG or TIFF writes 16 bits; OpenRaster keeps each layer at its depth. Image › Mode › 8 Bits/Channel and 16 Bits/Channel convert every pixel layer; the MCP `layer` tool has `set_depth` (`bits` 8 or 16) and `layers` lists each layer's `bits`. Merge and Flatten carry the bits; resizing and free transforms work at 8-bit precision (the layer stays 16-bit).
- The menus are grouped by what things do: Fill is Edit › Fill, Enhance is part of Filters (Blur, Noise & artifacts, Outlines & edges, Retouch, Face & skin, Restore), Image has a Transform submenu, and Effects has eight submenus (Paper art, Paint & ink, Flat & graphic, Mosaic & glass, Warp & liquify, Water & glass, Texture, Explosions and collapses) instead of Artistic, Stylize and Distort. The command search finds everything by name as before, and Layer › New filter layer follows the same layout.
- Move the view by dragging: hold Space (or the middle mouse button) and drag the picture, with any tool; dragging a part of the canvas no tool takes also moves the view.
- Adjust › Color › Color mixer: hue, saturation and luminance for each of eight color ranges (reds to magentas): deepen a blue sky without touching the greens, turn foliage toward yellow, calm a red jacket.
- Filters › Reduce color noise: smooths the colored blotches of a high-ISO photo and leaves lightness, and so detail, alone; edges keep their color.
- The Light, White balance, Vibrance, Hue / saturation, Auto enhance, Look, Color mixer, Color balance and Clarity panels show a small histogram of the picture as the preview looks now, with the share of clipped shadows and highlights.
- Select › Gradient…: the area of a graduated or radial filter, soft (linear: angle, position, feather; radial: center, size, angle, feather, outside). Adjust through it, or add a layer mask from it, to darken a sky or lift a face; the assistant's tools have the same shapes.
- A GIF keeps its transparent areas.
- Saving a photo drops the EXIF thumbnail and the XMP thumbnails of the picture as it was shot, and writes the saved picture's size in the EXIF dimension tags.
- New collage keeps a picture's own transparency; text styles take their outline and plate color from the text color.
- View › Show clipping paints the clipped highlights red and the clipped shadows blue over the picture (as the preview shows it while an operation is open).
- File › Export has Sharpen (None, Low, Standard, High): output sharpening applied to the copy after it is scaled; save_image takes `sharpen`.
- Phone width: an operation panel shows the first sentence of its description with More / Less, so the histogram and controls are in view; the Blend row fits; File › Export, New, New collage, Color Range and Gradient hold in a 390-point window.
- Filters › Denoise (AI): removes the noise of high-ISO and night photos with an on-device model (NAFNet, a 117 MB download the first time, served from pixtorium.com), at a Strength you choose, on the selection alone; it runs when you press Apply. Desktop only.
- Edit › Generative fill: a large area (over about 1400 pixels) can match the photo's grain ("Match the photo's grain in a large area"), so the result is not softer than the rest; after filling a large area the status bar says if the result is softer than the photo. Pixels outside the selection are never changed.
- The MCP `save_image` takes `watermark` (text, corner, size, opacity, dark) and `fit_for` (portrait_post, square_post, story, thumbnail, link_preview, pin) for a copy ready to post; `generate_place` takes `match_grain`.
- pixtorium.com/licenses/ lists every model the app downloads with its license and maker; About links to it. The Privacy section now says pictures are never collected or used for training.
- Unsharp mask: Amount is linear (0 to 300 %), Radius in fractions of a pixel, and a Threshold that spares noise in flat areas. Blur's focus only blurs. On a phone, an open operation's panel starts taller.

## 0.5.4 — 2026-10-27

- This release is for the web editor at pixtorium.com; the desktop installers are not part of it.
- Text styles: a text layer can have an outline, a shadow and a plate behind it. The text window's Style offers Plain, Outlined, Shadow, Label and Sticker, and Style details sets each part by hand. The layer stays editable text.
- File › New collage…: open pictures laid out in one of ten templates on a new canvas (Square, Portrait, Story or Landscape, or any size), with the gap, margin, corner radius and background you choose. Each picture is a layer of its own.
- File › Export can save an animated GIF or WebP: with the format chosen and two or more layers, Animate the layers makes each layer a frame, with the time of each frame you choose. GIF is now in the Export formats.
- Enhance has two portrait retouches that work on the selection: Whiten teeth takes the yellow out and lifts the lightness, and Brighten eyes lightens the whites and adds contrast to the iris and lashes. Red lips and gums and dark pupils are spared.

## 0.5.3 — 2026-10-27

- This release is for the web editor at pixtorium.com; the desktop installers are not part of it.
- The Brush options strip is much narrower: the effect chooser, the Size slider, Shape (Round or Square), Softness and Pressure are compact, each combo carries its own name ("Pressure: Off"), and a window too small for the whole strip scrolls it sideways instead of cutting it off.
- A slider where 0 means "from the picture's size" (the size of ripples, crystals, strokes, drops and brushes) shows Auto at 0, not a bare 0.
- In the tool options, a slider's name comes before it everywhere: Tolerance, Straighten, Size, Width and Corners.
- Small text (hints, the welcome step counter, the note that your API key stays on your device) is larger and easier to read.
- The Assistant tab's introduction no longer runs under its settings and new-conversation buttons, in the desktop app and in the browser.
- File › New image: the last preset shows its size, 1000×1000, like the others.
- pixtorium.com, French: the example request uses vous like the rest of the page.
- Arch Linux: a signed pacman repository replaces the AUR line on the download page.
- Arabic: letters in menus, dialogs and messages are joined and in reading order again; they came out scrambled within words.
- Looks: thirteen more (Bright pop, Lo-fi, Pink dusk, Warm glow, Forest, Seventies, Cross process, Soft vintage, Hard film, Ink, Lunar, Grit, Cyanotype), and the gallery is in five groups (Color, Warm & cool, Film, Mood, Mono) behind one row of chips, with Yours for looks you saved.
- The command search (Ctrl+K) finds the Help windows (Welcome and setup, Send feedback, Keyboard shortcuts, Release notes, About) and the menu items that are no command: Close, Reload, Batch convert, Save selection, Add guide, Clear guides, Show rulers, Snap, Operation panel.
- The command search finds "black & white" and "dust & scratches" as typed, "deselect" for Select › None, "rotate left" for Rotate and "censor" for Pixelate, and Resize and Rotate by their names in German, Chinese and Japanese.
- The Keyboard shortcuts window no longer runs off a small screen: its two lists stack and it scrolls.
- The Keyboard shortcuts and Release notes windows have a close button named in your language.
- Crop has a Fit for choice: Portrait post, Square post, Story or Reel, Video thumbnail, Link preview and Pin. It sets the frame's proportions and the crop ends at exactly that size.
- A watermark: File › Export and Batch convert can put your text (a name, ©, an address) in a corner or the center of the copy, light or dark, at the size and strength you choose. The picture itself is not changed.
- Filters › Looks… opens the Looks, and the command search finds them by "looks", "filters" and "presets".

## 0.5.2 — 2026-10-26

- Brush pressure: Pressure in the Brush options (Off, Speed, or Pen or trackpad) makes each dab smaller with a lighter touch. Speed thins fast strokes and works with any mouse or finger; Pen or trackpad reads a Force Touch trackpad's click force on a Mac, a pen's force on Windows, and a pen's pressure in the browser. Least sets how small a dab gets.
- A new effect, Rippled glass (Effects › Distort): the picture seen through hammered, rippled glass, bent and smeared along the ripples with glints along the crests; Stretch draws the ripples into long streaks running down the glass.
- Frosted window has new ice: star-shaped crystals of ferns, each its own size and shape, growing in from beyond the edge, with clear glass between them so the picture shows through.
- On Linux, Pixtorium can be installed and updated with apt and dnf from pixtorium.com; the download page lists the commands (and Arch's and Homebrew's, which are being set up).

## 0.5.1 — 2026-10-26

- Random deformation's Erosion is 2.5 times stronger: at the top of the range thin branches dissolve, and the default is plainly visible.
- The assistant's history lines, the first layer's name and the last plain English error messages follow the interface language.
- Batch convert names the pictures that opened cut short.
- In Arabic, a number after Latin letters (an address, a version) keeps its order.
- The licenses of the bundled fonts and icons come with every download.
- pixtorium.com: the language menu closes on Escape or a click outside it.

## 0.5.0 — 2026-10-25

- Rain became a flooded pane when you want it: Streams run long rivulets down the glass, Flood adds a sheet of water that smears the picture downward, and Warp bends the picture's geometry around the streams. The more streams, the clearer the glass between them. Set all three to 0 for the old Rain.
- A new effect, Frosted window (Effects › Distort): frost grows in from the edges and corners with feathery crystals, the middle and strokes of a finger stay clear, and the frost can be anywhere from a light film to a deep freeze, in cold or neutral white.

## 0.4.0 — 2026-10-25

- The toolbox fits a short window: related tools share a slot (selection, painting, drawing, picking), the slot shows the one you used last, and a corner mark or a right click opens the rest. Pressing a tool's key again moves to the next tool of its group.
- Two new artistic effects you can paint with the Brush, Pastel (soft chalk on grainy paper) and Crayons (waxy hatching), in Effects › Artistic.
- The sample button on the start screen shows a different photo each time.
- The About box keeps OK in reach, in any window size.
- pixtorium.com is now in Spanish, Russian, French, German, Italian, Arabic, Simplified Chinese and Japanese, each page written for how people search in that language, and the editor opens in the language of the page you came from.

## 0.3.0 — 2026-10-25

- Pixtorium speaks Spanish, Russian, French, German, Italian, Arabic, Simplified Chinese and Japanese (beta: native speakers are still reviewing them). Choose the language on the first screen, or later in View › Language (the globe); it follows your system's language until you do. English stays the language of the assistant's tools and of saved files, so agents and macros are unaffected.
- The assistant answers in the language you chose.
- Tabs, buttons and menus adapt to longer words, so German and Russian fit; the prompt bar makes room for its buttons.
- Arabic is joined and ordered right to left; the layout itself is not mirrored yet.
- Clearer English in many places: operation names, descriptions and model download messages.

## 0.2.2 — 2026-10-24

- The Move tool's handles can be grabbed outside the picture, so a photo that fills the canvas can be turned by its corners; a big picture follows the drag smoothly.
- Contrast in Brightness / contrast and Hue / saturation spreads tones around the middle instead of darkening everything.
- On phones and tablets a pinch only zooms, and two fingers meeting no longer stop the editor; long messages wrap.
- The assistant's Stop ends a request at once; after "make it warmer" the next edit works; lessons open their first step.
- The built-in model leaves room for the window and closes with Pixtorium; models download from fixed, checked versions, and a missing one is offered wherever it is needed.
- Generative expand continues the photo without a visible frame.
- AI agents get plain answers for wrong input, and odd files, huge sizes and self-playing macros no longer stop the server.
- The second view stays sharp, previews show transparency, the Eyedropper skips transparent pixels, TGA files open everywhere, and Save As in the browser says which formats it can write.

## 0.2.1 — 2026-10-23

- The Move tool has handles: drag a corner to scale, just outside a corner to turn, Enter to apply. With a selection it moves and scales the selected part.
- A Shape tool (U): rectangles, rounded rectangles, ellipses, lines and arrows, with or without a fill.
- Generative fill (Edit), Generative expand (Image) and New from a description (File), with your own Google or OpenAI key or a picture server on your computer.

## 0.2.0 — 2026-10-22

Pixtorium is now in open beta.

- Frames are drawn, not tiled: new wood frames (Oak, Walnut, Cherry, Maple, Mahogany, Ebony, Driftwood), and the stone, paper and nature frames keep their colors in patterns that never repeat.
- Effects › Stylize › Triangulate, and File › Export as SVG.
- Effects › Distort › Rain, and Pond ripples.
- Effects › Artistic › Watercolor; the running-paint effects are one submenu.
- Black hole and Splash remade; Deformations is now Reflections.
- Enhance › Red eye removal.
- Help › Release notes.
- About says where Pixtorium comes from, and that you can paint with just about any effect.
- Previews that change the picture's shape no longer show dark stripes beside them; a command that runs at once, such as Equalization, no longer brings back the preview of an operation left open in the panel.

## 0.1.0 — 2026-10-21

The first release with desktop installers.

- Installers for Windows (x64 and ARM64), macOS (Apple Silicon) and Linux (.deb and .rpm).
- Artistic effects after painters: Impressionist, Pointillist, Van Gogh, Cézanne, Signac, Munch and Turner's watercolor, and flat-color styles after Matisse, Tarkay, Hokusai, Lichtenstein, Mondrian and Warhol.
- Oil paint and Gouache repaint the picture without running paint over its edges.
- Craquelure, Mosaic tiles, Slate and other textures are generated, never repeating.
- Cutout frames the picture in 3D when nothing is selected.
- Picture hose, Frames, Dust cleaner and Scratch removal.
- Lessons in the assistant panel; macros can run on a whole folder.
- Menus list each command once; File › Open a sample offers portraits, people and architecture.
