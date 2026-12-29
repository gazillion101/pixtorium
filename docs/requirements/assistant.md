# The assistant edits: tools, on-device models, and pictures it makes

Status: **done** (2026-10-13): asked by the product owner (2026-10-13): "people
will expect an active participation of LLM in editing. For example, remove
or insert something in the picture. The assistant should be smart enough
to decide whether to call tools or to call multimodal LLM, perhaps with a
mask." The loop's rules (AS-6, AS-20) are in `spec/Assistant.agda`; the
layer a generated picture becomes is in `spec/Layers.agda` (L-90).

## Findings

The QA run of 2026-10-13 found the
assistant translating requests into tool calls from a list of recipes and
never looking at what it had done:

- it claimed effects it had not applied and substituted another
  effect when a word matched no recipe;
- it looped on `select` for a request with no recipe;
- it left ghosts after Remove object and a hard line in a sky edit
 , because nothing checked the result;
- it could not add or replace anything: there was no model that makes
  pictures, only models that select (BiRefNet, SAM 2.1), fill (LaMa,
  MI-GAN), see depth and enlarge.

## The policy: what the assistant does with a request

- **AS-1 An adjustment** (brighter, warmer, sharper, more contrast, a
  style, black and white, a vignette, a caption): one tool call, then the
  answer. It does not look at the picture first.
- **AS-2 A request that depends on what is in the picture** (where
  something is, what is wrong with it, "the sky", "the man on the left"):
  the assistant looks first (`view_image`), with the ruler (AS-10) when
  it will have to point.
- **AS-3 Remove something**: find it (AS-11), `remove_object`, then the
  check (AS-20).
- **AS-4 Add, replace or change content** ("put a hat on the dog",
  "replace the sky with a sunset", "add a boat on the lake", "make the
  wall brick"): find where (AS-11), or take the user's own selection, then
  `generate` (AS-30), then the check (AS-20).
- **AS-5 What it cannot do, it says**: in one sentence, naming the nearest
  thing it can do. It never substitutes another effect for the one asked
 , and never says it did something it did not do.
- **AS-6 The answer carries the record**: the editor, not the model,
  appends to the answer the History steps the request made, by name
  ("Done: Select object, Remove object."), or "Nothing was changed." when
  it made none. A false claim in the model's words is then visible next
  to the truth. `spec/Assistant.agda`: the record lists exactly the
  successful edits, in order.
  The record's own words ("Done: …", "Nothing was changed.", the notes
  about a selection left or a failed last step) are in the interface's
  language, the steps named as History shows them (LC-1); the model is
  still told in English (LC-2).
- **AS-7 Guide me** is unchanged: edits are opened for the user instead
  of applied; generating is not offered in Guide me.

## Finding things in the picture

- **AS-10 The ruler.** `view_image` takes `ruler: true`: lines across the
  preview every 50, 100, 200, 500, 1000, 2000, 5000 or 10000 image pixels
  (the smallest spacing that gives at most 12 lines across the longer
  side), each labeled with its image coordinate along the top and the
  left edge, so a model that sees the preview can give points in image
  pixels; each cell is named at its center (A1 at the top left, columns
  are letters, rows are numbers), and `select {shape: object, cells:
  ["F2", "F3"]}` takes the names of the cells a thing covers, as a box
  grown by a quarter cell, because a model reads a label more reliably
  than it reads positions. With the ruler the preview is 1:1 where the picture fits in
  2048 pixels, so preview positions are image coordinates; the note says
  the spacing and that coordinates are image pixels. Agents outside get
  it too.
- **AS-11 Pointing and checking the selection.** The assistant selects an
  object with `select {shape: object, box: [x, y, width, height]}` drawn
  generously around it (SAM 2.1's box prompt, OM-1; points on it and
  `exclude` points off it refine), or the subject with `shape: subject`
  (BiRefNet). A selection a model found shows itself: the result carries
  a picture of the selection's area with the outside dimmed, so the
  assistant sees what it got before removing or generating, and corrects
  it when it covers the wrong thing.

- **AS-12 A removal that would wreck the picture is refused.** When the
  selection covers more than a third of the picture, `remove_object` is
  not run for the model; it is told why (one thing is rarely that much;
  the points were off) and to select again with points only on the thing.
  The user can still select such an area and remove it by hand.
- **AS-14 Nothing is done blind.** When a call returns a picture (a
  look, a found selection showing itself), the other calls the model
  asked for in the same reply are not run; each gets the answer that it
  was decided before the picture was seen. The model looks, then asks
  again.
- **AS-13 The record names steps, not parameters:** "Remove object", not
  the engine's "Remove object {expand: 12}".

## Checking the result

- **AS-20 Every content edit is checked before the answer.** A content
  edit is `remove_object` or `generate`. After one succeeds, the editor
  shows the assistant the changed area (the selection's bounds grown by
  half their size on every side, within the picture, at most 768 pixels
  across) with a caption asking it to judge the result, before the model
  may answer. The area is reported as it is inside the picture (it once
  read 1890×946 on a 1400×933 picture).
  `spec/Assistant.agda`: an answer while a check is pending is not
  accepted; the loop makes the check and asks again.
- **AS-21 One more try.** When the check shows remains (parts of the
  object, a seam, a smear, content that does not fit), the assistant redoes
  the edit once: Remove object with `expand: 25` (the default of 6 leaves
  twigs and streaks), or generate with a corrected prompt. Then it
  reports what it sees, good or not. Once only: a content edit made again
  after it was undone and already redone once is refused, with words to
  answer instead (a hosted model ran four generate-and-undo rounds for one
  boat). Content edits of different things, without undoing, are not
  redos.
- **AS-22 Cost.** A check is one preview of at most 768 pixels across.
  Adjustments (AS-1) are not checked: the user sees them live.

## Generating

- **AS-30 `generate {prompt}`** makes new content inside the selection:
  - it needs a selection; without one the error says to select where
    first (subject, object, a rectangle, or all);
  - the area around the selection (its bounds plus half their size of
    context on every side, at least 16 pixels, within the picture) and
    the selection as a black-and-white mask go to the picture model with
    the prompt, scaled so the longer side is between 512 and 1024 pixels
    (a small area is scaled up, so the model has room for detail, and
    scaled back on placing);
  - what comes back is scaled to that area and placed as a new pixel
    layer directly above the active one, active, named "Generated:
    <prompt>", with a mask from the selection, in one History step
    ("Generate: <prompt>"). `spec/Layers.agda` L-90.
  - outside the selection nothing changes: the mask hides whatever else
    the model touched, and the user can refine the mask, lower the
    opacity, or delete the layer.
- **AS-31 The picture model** is chosen under **Pictures** in the
  Assistant panel's model settings: **Google Gemini**
  (`gemini-2.5-flash-image`, its own protocol), **OpenAI** (`gpt-image-1`,
  the `images/edits` protocol, the mask as transparency), or **a server
  on this computer** (AS-36). A hosted one takes the person's own key
  (filled in from the chat key of the same provider when there is one),
  with a "Get an API key" link and the note that the key stays on this
  device, is sent only to that provider and is billed there, a few cents
  a picture (pay as you go; no subscription, which keeps the business
  rule). Each picture provider keeps its own key, as the chat providers
  do (UX-43). Without a key, `generate` is not offered to the model, and
  the assistant answers requests to add or change content with: "To add
  or change things in the picture, set up a picture model under Pictures
  in the Assistant panel: Google Gemini or OpenAI with your key, or a
  server on this computer." (It named only Google, though OpenAI and a
  server on this computer work too.)
- **AS-36 A picture model on this computer.** The choice "A server on
  this computer" sends `images/edits` (multipart: the area, the mask with
  white where to generate, the words) to an address (default
  `http://127.0.0.1:1234`) and takes the picture back as base64. That is
  what stable-diffusion.cpp's `sd-server` speaks, with an editing model
  such as **FLUX.2 klein 4B** (Apache-2.0): at 4 bits the model is 2.5 GB,
  its Qwen3-4B text encoder 2.5 GB and the VAE 0.2 GB, about 5–6 GB of
  GPU memory, so it fits beside a chat model (product owner, 2026-10-13:
  "4 bit quantized is the target"; Ollama runs no picture model on Linux).
  Nothing leaves the machine and a picture costs nothing. The recipe:
  ```
  curl -L -o flux-2-klein-4b-Q4_0.gguf https://huggingface.co/leejet/FLUX.2-klein-4B-GGUF/resolve/main/flux-2-klein-4b-Q4_0.gguf
  curl -L -o qwen3-4b-Q4_K_M.gguf https://huggingface.co/unsloth/Qwen3-4B-GGUF/resolve/main/Qwen3-4B-Q4_K_M.gguf
  curl -L -o flux2-vae.safetensors https://huggingface.co/black-forest-labs/FLUX.2-klein-4B/resolve/main/vae/diffusion_pytorch_model.safetensors
  sd-server --diffusion-model flux-2-klein-4b-Q4_0.gguf --llm qwen3-4b-Q4_K_M.gguf --vae flux2-vae.safetensors --cfg-scale 1.0 --offload-to-cpu
  ```
  (stable-diffusion.cpp built with `-DSD_CUDA=ON`.) Later, the library
  can be linked into Pixtorium as the chat model's is, so the Assistant
  panel downloads it like the other models.
- **AS-32 The web editor** does the same from the page, with the key the
  person entered there.
- **AS-33 Agents** that bring their own picture model get the two halves:
  `generate_material {prompt}` returns the area (PNG), the mask (PNG) and
  the rectangle; `generate_place {png, x, y, width, height, prompt}` puts
  a result back as the layer of AS-30. The assistant uses the same two.
- **AS-34 The transcript** shows "generate: <prompt>", then "Generated W
  × H" or the model's refusal in words.
- **AS-35 Acceptance**: unit tests for the policy (`spec/Assistant.agda`
  conformance), for the request and reply builders (no network), for the
  placement (outside the selection unchanged, the layer masked and
  active, the History label), for the ruler; an assistant run with a
  scripted model and a fake picture model: the check is shown before the
  answer, the answer ends with the record, a prompt that needs generating
  without a key gets the AS-31 sentence; a live test against Gemini when
  `PIXTORIUM_GEMINI_KEY` is set, and one against a local server when
  `PIXTORIUM_PICTURES_URL` is set, skipped otherwise.

### Generative commands (owner, 2026-10-22)

- **AS-88 Three menu commands run the picture model directly.**
  Generative fill (AS-89), Generative expand (AS-90) and New from a
  description (AS-91) send their material straight to the picture model
  chosen under Pictures (AS-31, AS-36); no chat model is asked. They take
  the material and place the result as AS-30 does, through the editor's
  own `generate_material` and `generate_place` (AS-33), so the result is
  the same masked layer, named "Generated: <words>", in the History step
  "Generate: <words>". On the desktop the picture model is called off the
  window's thread; in the web editor through the page's own requests
  (AS-32). While it works the panel shows a spinner, "Generating with
  <model>…" and Cancel. Cancel, or a model that fails or refuses, leaves
  the picture as it was before the command (the steps the command made
  are undone; a new image it made is closed), and the panel stays open
  with the model's words, so the person can change them and try again.
  Its failures are in plain words: a server that does not answer is named
  by its address ("The picture server at http://127.0.0.1:1234 isn't
  answering. Is it running?"), never with the network library's message.
  Without a picture model none of the three opens its panel: the status
  bar says the AS-31 sentence ("To add or change things in the picture,
  set up a picture model under Pictures in the Assistant panel: Google
  Gemini or OpenAI with your key, or a server on this computer.").
- **AS-89 Generative fill** (Edit › Generative fill…). With a selection,
  a panel with one field, "What should be there?", and Generate. Empty
  words mean "fill the area in naturally, matching its surroundings,
  adding nothing new", and the layer and step are named "fill"; any words
  are sent as they are. The area, the mask and the scaling are AS-30's.
  When the area the model sees is longer than 1024 pixels (RE-3), the
  status bar says after placing that the model works at about 1024 pixels
  and the area is softer than the rest of the photo, unless the person asked
  to match the photo's grain and the area is long enough for that to do
  anything (above about 1365 pixels).
  One History step. With nothing selected no panel opens and the status
  bar says "Select the area to fill first (a rectangle, the lasso, Select
  subject…), then choose Generative fill."
- **AS-90 Generative expand** (Image › Generative expand…). One amount in
  pixels (default a quarter of the shorter side, 1 to 5000) and which
  sides it goes on (Left, Top, Right, Bottom; all four to start), and
  optional words for the new area. One amount with sides reads simplest:
  the usual wish is the same margin on the chosen sides (wider for a
  banner: left and right; taller: top and bottom), which is Add border's
  single width with sides to leave out, and four number fields would be
  four things to fill for that. It grows the canvas as Canvas size does
  (relative, anchored opposite the sides chosen; UX-169), so the new area
  is white on the bottom layer and transparent above, as Add border's
  (UX-109); selects the new area, with a soft edge reaching into the
  picture so the join blends (below: a tenth of its short side, at least 8
  pixels; nothing beyond it changes); and runs the picture model on the whole picture (not only the
  area around the selection, which for one side would carry too little
  of the picture to continue: `generate_material {whole: true}`), scaled
  as AS-30. Two History steps: "Canvas size" (the new selection is part
  of it) and "Generate: <words>" ("expand" when there are none); two
  Undos give back the picture as it was.
  What the model is shown (tried on a local FLUX.2 klein, 2026-10-22 and
  2026-10-23): the new border as plain middle gray, with the instruction to
  zoom out ("Zoom out the camera to show the wider scene around this
  photo: replace the plain gray border with the scene that continues
  beyond each edge, at the same scale, … as one seamless photograph with
  no frame, border or seam. Keep the photo in the middle unchanged"). A
  white border came back as a pale haze; asked instead to "replace the
  gray border with a natural continuation of the scene", the model drew a
  separate, zoomed-in picture around the photo, a visible frame with a
  step in the sky where two of its pieces met; a blurred copy of the
  photo's edges in the border came back blurred. The zoom-out words gave
  one continuous photograph. `expand_live` (an ignored test) runs this
  against a server on this computer. The picture is sent whole, at sides in
  multiples of 16 (models round to them; a mismatch stretched the result
  into a ghosted band). The selection fades into the picture over a tenth
  of its short side (at least 8 pixels), so the model's slightly different
  colors join without a visible frame. A model may still draw its own
  artifacts in a large sky; the result is a layer, so it can be erased or
  undone.
- **AS-91 New from a description** (File › New from a description…). A
  size: Square 1024 × 1024 (the default), Landscape 1536 × 1024, Portrait
  1024 × 1536, Wide 1920 × 1080, or Custom (1 to 8192 each side); and
  the description (Generate waits until there is one). It makes a new
  white image of that size ("Untitled N"), selects all of it (a new image
  starts with no History, so the selection is not a step), and runs the
  picture model with the description over the whole frame. The picture
  comes back as the generated layer above the white Background, one
  History step "Generate: <description>": the same placement as the
  other two (one path, one set of tests), Undo shows the empty canvas,
  and Flatten makes it one layer. The model is sent at most 1024 pixels
  across (AS-30), so a larger image is generated at that size and scaled
  up.
- **AS-92 Acceptance**: unit tests for the words sent to the model, the
  sides as a Canvas size, the new area's selection, the sizes, and the
  direct path with a fake picture model against the editor (no chat
  model); end-to-end tests for each command: its menu item, the message
  without a picture model, Generative fill's message with nothing
  selected, and a successful run against a stand-in picture server on
  this computer.

## Agents

- **AS-37 Agents get the same guidance.** The MCP server's `instructions`
  (what Claude Code, Codex or Claude Desktop read when they connect)
  describe the workflow the assistant follows: the ruler and its cells,
  `select object` by cells, box or points, checking the selection the
  result shows, `remove_object` with `expand`, looking at the result, the
  sign of a selection gone wrong, and the two halves of generating for an
  agent with its own picture model. Tool descriptions say what a result
  carries (how much is selected; a found selection's picture).

- **AS-38 It does not go round in circles.** Two kinds of call are not
  run again, and the model is told so: the very same call twice in a row
  (it cannot answer differently), and one tool called more than six times
  in a row with no edit in between (select nineteen times with new
  arguments, nothing applied); the model is told to apply the operation
  asked for or say what it cannot do. Looking at the picture (view_image,
  image_info, list_images, list_operations, pick_color) is exempt from the
  second. Three refusals end the run with a plain message ("kept repeating
  the same step"; it adds that what was already done stays, and can be
  undone in History), instead of using up all the steps. An edit starts afresh,
  and a call that merely alternates (select all, select none, select all) is
  fine.

- **AS-39 An edit to one area has a soft edge.** The assistant's
  policy and the MCP instructions tell a model to select the area (sky,
  background, a person) with a feather of about 2% of the picture's width,
  to prefer a subject selection to a polygon it draws, and to check that
  no line shows where the edit stops. (Before, "make the sky more
  dramatic" came back with a hard, ruler-straight line across the valley.)

- **AS-40 An unknown tool lists the real ones.** Calling a tool that does
  not exist (a model made up `set_adjustment`) answers with the list of
  tools, and says that an operation's name also works as a tool and that
  adjustment layers are actions of `layer`, instead of only "unknown tool".

- **AS-41 A rectangle may be given as `box`.** `select` with a rectangle or
  ellipse takes `box: [x, y, width, height]` as well as x, y, width and
  height (a local Gemma kept giving a box, as `select object` takes it,
  and kept being refused: "give x, y, width and height"). A box that is not
  four numbers says so.

- **AS-42 A size without a position is at the corner.** Where a tool takes a
  rectangle (`view_image`, `select`, `crop`…), `width` and `height` without
  `x` and `y` mean x = 0, y = 0 (a local Gemma sent the picture's whole size
  to `view_image` and got "missing or non-numeric `x`"). A position without
  a size is still refused.

- **AS-43 A record of selections alone says the picture is unchanged.** When
  the only steps made are selections ("Select subject, Select similar
  color"), the line under the answer says "Nothing was changed in the
  picture, only selected: …" instead of "Done: …" (a local Gemma answered
  "I adjusted the color balance" after its apply failed; the record then
  read like a success).

- **AS-44 An unknown parameter says what is near and what is allowed.** The
  error lists every parameter with its range and default, and puts the ones
  whose names share a word with the wrong one first ("Did you mean
  midtones_yellow_blue?"). A small model asked color_balance for
  `blue_level`, saw only a bare list of ten names, and gave up twice.
  A generic word (`name`, `style`, `type`, `preset`, `mode`…) points to the
  operation's choice parameters (the model sent `look {name: "sunset"}`).

- **AS-45 A model that answers right after a failed call is sent back to it
  once.** When the last tool call failed and the model answers in words
  instead of fixing it, the editor says "your last call failed: …; fix the
  arguments or say plainly that you could not", once per request (the
  default local model gave up after one wrong parameter name and claimed
  the sky was bluer). A second answer is taken as it is.

- **AS-46 A selection the assistant leaves is said.** When the assistant's
  last selection step is a selection (not Select all or Deselect), the line
  under its answer adds "The selection is still active, so the next edit
  applies only inside it. Select › None clears it." (after "make the sky
  bluer" the sky stayed selected, and the next "make it warmer" would have
  touched only the sky, with nothing to say why).

- **AS-47 Lens blur needs a point to keep sharp.** The assistant's Lens blur
  without `focus: [[x, y]]` is not run; the model is told to read the
  subject's position from the ruler and call again. Without it the focus is
  the middle of the picture: "blur the background but keep the dead tree
  sharp" kept the mountains sharp and blurred the tree (the opposite). The
  panel and other agents are unchanged (the middle is still the default).

- **AS-48 "All but a thing" is selected by inverting.** The assistant's prompt
  says: select the thing, then `select {shape: invert}`, then apply. A model
  that picks "all" with mode subtract (everything minus anything) gets
  "Nothing is selected … Subtracting all leaves nothing. To select everything
  but an area: select the area, then select shape invert." (the 26B QAT model
  looped on this for "blur the background but keep the dead tree sharp").

- **AS-49 A model that only selected is sent back once.** When the model
  answers having made nothing but selections, and the request did not ask
  to select, the editor says "you only made a selection; nothing in the
  picture has changed: apply the operation now, or say plainly what you could
  not do". Once per request, with AS-45's nudge (the default model selected
  35% of the picture for "make the lake a deeper blue" and answered).

- **AS-50 An operation's own tool takes apply's arguments.** Calling an
  operation by its name (`light`, `white_balance`) with `{operation: "light",
  parameters: {...}}` works: the wrapper is unwrapped. The default model
  (gemma4:e4b) sent that shape every time and got "unknown parameter
  `operation`" six times in a row, then said the tools were broken.

- **AS-51 Adding text says where it went.** The result of `layer` add_text and
  set_text ends with "The text starts at x=…, y=… of W x H: top left" (thirds),
  so a model that meant the bottom sees it put the text at the top (the
  default model wrote "added a title at the bottom of the image" over a text
  placed at y=100 of 933).
  A text that starts outside the picture says so ("OUTSIDE the … picture: it
  cannot be seen") instead of "bottom".

- **AS-52 The assistant saves and closes only when asked.** `save_image` is
  refused unless the request says save, export, download, write or names a
  file type; `close_image` unless it says close. The refusal tells the model
  to leave the file alone and say File › Export… makes a copy for email, the
  web or print. (For "make it smaller for email" the default model wrote
  `for_email.jpg` into the working folder, renamed the open picture, and
  answered that it had rotated it.)

- **AS-53 An apply that changed nothing says so.** When `apply` (or an
  operation's own tool) makes no History step (L-3: the picture is the same),
  its result no longer reads "Applied …" alone: it adds "It changed nothing:
  the picture is the same as before … Try other settings, or tell the person
  so." (a model answered "I applied a mild unsharp mask" over a result that
  changed nothing).

- **AS-54 An unknown look lists the real ones.** `looks` apply with a name
  that is not a look answers with every built-in name, and for "vintage",
  "retro" or "old" says faded_film or sepia (the default model asked for
  "Vintage", was told only "see looks list", and gave up).

- **AS-62 Prompt example: crop around a thing.** Select it (subject or
  object), then crop with no parameters (the selection's bounds); a crop
  given only a size is cut from the middle (UX-114). ("Crop tightly around
  the balloon" had been an 800 x 400 crop of the wrong place.)

- **AS-63 An agent's crop beyond the picture is refused.** `apply` crop with a
  width or height larger than the picture (and no turn angle) is an error:
  "crop: 1080 x 1080 does not fit inside the 477 x 567 picture, so it would
  only add empty canvas. Choose a size inside it (the biggest square is …)".
  The panel still grows the canvas on purpose, and so does Add border. (A
  1080 x 1080 "square for Instagram" of a 477 x 567 picture had been reported
  as a crop to a square.) The prompt adds "undo everything → undo {steps:
  50}" and "a crop must stay inside the picture" (the model undid one step).

- **AS-64 Prompt example: a frame is the border operation.** "A frame or
  border around the photo" → `apply border {size: 30, background: '#ffffff'}`
  (the default model did not know Add border existed and stacked layers until
  the loop guard stopped it).

- **AS-65 The reply is in the person's language.** The prompt says to reply
  in the language the request was written in (the default model answered a
  Russian and a German request in English). The editor's own lines under the
  answer ("Done: …") stay English, as the interface is.

- **AS-66 Prompt example: redder.** The color_balance example covers red
  too: a thing redder → `midtones_cyan_red: 30` (for "make the balloon
  redder" the default model pushed magenta/green, which is the opposite).

- **AS-55 A question is answered, not edited.** A request that begins like a
  question for information ("is my photo sharp enough to print?", "what is
  vibrance?", "how do I crop a picture?") may not change the picture: apply,
  layer, looks, generate and an operation's own tool are refused with "the
  person asked a question; answer in words and offer the edit". Looking is
  allowed, and so is opening a panel. "Can you make it brighter?" is a
  request and is not refused. (The default model applied an unsharp mask to
  "is my photo sharp enough to print?".)
  The same holds for questions that begin with the usual question words in
  Russian, German, French and Spanish ("Как обрезать картинку?").

- **AS-56 No words, nothing done: ask for words once.** A model that answers
  with no text and made no step is told, once, to say in a sentence what it
  did or what the person should do (for "how do I crop a picture?" the
  default model opened the Crop panel and the answer was only "Nothing was
  changed.").

- **AS-57 A run that ends on a failed step, after something was done, says
  so.** When the last call failed (nothing succeeded after it) and the record
  has a step besides selections, the line under the answer adds "The last
  step it tried failed, so what is said above may not have happened." With
  nothing done, or only a selection, the record line already says so (the
  default model answered "I applied the sunset look" over three failed calls;
  the record said "only selected"). With nothing done, the same note is added when the answer
  claims something anyway (a change made, "I have opened the panel") after a
  failed last call, but not to a plain "I could not".

- **AS-58 A selection in force is told to the model.** With each request the
  model is told when a selection is active (its bounds) and that operations
  apply only inside it, and to clear it first (`select {shape: none}`) if the
  request is about the whole picture. (After "make the sky a sunset" the sky
  stayed selected; "turn the photo into a black and white drawing" then
  turned only the sky black and white, and the answer said the image.)

- **AS-59 A claimed change with nothing done is sent back once.** When the
  model answers that it made a change in the first person ("I applied the
  black and white effect", no question mark) and no step was made, and the
  request was not a question, it is told once that no call changed the
  picture: make it with a tool, or say plainly it could not. (The default
  model answered that without calling anything.) A call that wrote files
  (`save_image`, `macro batch`) is a change made, though the open picture
  is the same: its reply is believed (AS-106), and the answer is not sent
  back (#671: "I made 3 JPG copies" after a batch that wrote them was).

- **AS-60 Apply says which layer it changed.** With more than one layer, the
  apply result reads "…to the whole image, on the active layer "Hello" only",
  and the prompt says edits change the active layer only (after add_text the
  text layer is active: select layer 0 or use add_adjustment). (After "write
  Hello…", "make it brighter" brightened the white text, changed nothing,
  and the model said it brightened the whole image.)

- **AS-61 Prompt examples for "too saturated" and "cartoon".** The assistant's
  examples say too saturated → `vibrance {saturation: -30}` (vibrance alone
  spares vivid colors) and a cartoon or drawing look → hand_drawing or
  posterize (no look is called cartoon).

## Out of scope, for now

- A picture model that runs on this computer (a diffusion model is
  2 GB or more and slow without a GPU); a second hosted picture model.
- Grounding by words alone ("the car" → a mask without the model
  pointing): needs an open-vocabulary detector that is not here yet.

- **AS-67 Prompt example: a circle around a thing is select + stroke.** An
  ellipse or rectangle selection slightly larger than the thing, then
  `apply stroke {width, color, position}` (UX-123, "put a red
  circle around the lake" had no tool).

- **AS-68 Ordinary edits use apply, not an adjustment layer each.** The
  prompt says to use `apply` for an ordinary edit (it can be undone) and to
  make an adjustment layer only when the person asks for one or for
  non-destructive editing, since each is a new layer in their Layers panel
  and a failed attempt leaves it behind (the default model left five layers
  after five plain requests, and the 26B model left stray ones when it
  "kept repeating").

- **AS-69 A stroke is checked like a removal.** `apply` stroke counts as a
  content edit (AS-20): the changed area is shown to the model before it may
  answer, and the prompt says to undo and redo it when the line is not on the
  thing. (The default model put a red ring in the sky beside the balloon and
  answered that it had circled the balloon.)

- **AS-70 Prompt examples: flip, rotate, keep part.** "Upside down" is `flip
  {axis: vertical}`, "mirrored" `flip {axis: horizontal}`, "turn it" `rotate
  {degrees: 90}`, and "delete the left half" is a crop of the right half
  with x, y, width and height (the default model tried a layer "rotate"
  action and gave up on "flip it upside down", and cropped 700 pixels from
  the middle for "delete the left half").

- **AS-71 The assistant is measured, not guessed at.** Prompt wording can
  only be judged by sampling a real model, and a single try proves nothing
  (the default model picked a different operation for "make it warmer" on
  four tries in a row, then the right one four times after one example was
  reworded). `scripts/assistant_bench.py` runs a fixed list of plain
  requests (warmer, cooler, brighter, darker, contrast, black and white,
  sharpen, rotate, flip, square crop, border, old film, colors pop, and a
  question that must change nothing; and, for the finding models of
  AS-99, darker hair and a brighter face on the portrait and removing the
  person on the left of the campfire) on a fresh scratch app each, a chosen
  number of times, checks what was called and what the picture became,
  keeps the result per model, and says what got better or worse since the
  last run. On demand only (it needs Ollama and minutes), never in the gate.
  `BENCH_PROVIDER=custom BENCH_URL=…` measures a llama-server started by
  hand, so a model can be compared without installing it in Ollama, and
  `PIXTORIUM_DATA` names where the finding models are.

- **AS-72 A misplaced parameter says whose it is.** When a call gives an
  operation a parameter it does not have, the error also says if that name
  is another operation (the parameters were nested under it:
  `color_balance {white_balance: {...}}`) or a parameter another operation
  has (`temperature` belongs to white_balance), so the next try can be
  right. (Measured with the benchmark, AS-71: "make it warmer" and "make it
  cooler" each failed one try in three that way.)

- **AS-73 Parameters nested under the operation's own name are used.** `light
  {light: {exposure: -0.3}}` is `light {exposure: -0.3}`: the call runs, and
  the result says where parameters go. (The default model wrote it for "make
  it darker" about half the time, and spent a step on the error each time;
  found by the benchmark, AS-71.) Another operation's name nested inside is
  still an error that names that operation (AS-72).

- **AS-74 A call written out as text is sent back once.** An answer that
  contains a line like `light {exposure: -0.5}` or `apply(...)` (a tool or
  operation with its arguments) while nothing was done is a call that was
  typed, not made; the model is told so, once, and asked to make it. (The
  default model did this about one try in six for "make it darker" and then
  said "Nothing was changed.")

- **AS-75 Parameters that belong to one other operation run that
  operation.** When none of a call's parameters are the named operation's
  and exactly one other operation has all of them, that one is run and the
  result says so: `color_balance {method: manual, temperature: -30}` is
  `white_balance`. (Asking for "make it cooler", the default model did this
  four tries in six; AS-72's error naming the owner was not enough for it.)

- **AS-76 The assistant replaces a file only when told to.** A `save_image`
  with `overwrite: true` is refused unless the request says overwrite,
  replace, same name or again; the model is told to save without it and to
  choose another name if the file exists. (For "save it as a jpeg on my
  desktop" the default model sent `overwrite: true` unasked, to a path it had
  made up.) Also, "remove the background" is told apart from Remove object
  in the system prompt: select the subject and add a layer mask, nothing
  else (the default model, one try in two, ran Remove object on the
  selected subject and said the background was gone; with the sentence, one
  try in six). The benchmark (AS-71) has the case.

- **AS-77 One point needs no list around it, and a background blur is a
  point.** A parameter that is a list of points accepts a single point
  written as `[340, 620]` for `[[340, 620]]` (the default model wrote
  `focus: [340, 620]`, and was refused, in two tries of three for "blur the
  background"). The system prompt now says: blur the background is
  `lens_blur {focus: [[x, y]]}` on the thing to keep sharp, with no
  selection (a selection plus Blur blurred the thing itself). It also
  says "never switch" language: its examples "Russian for Russian, German
  for German" were copied into answers to English requests, in about one try
  in twenty.

- **AS-78 A call with an argument the tool does not take is refused
  (2026-11-21, was: noted after it ran).** Before any tool runs, with a
  picture open or not, its arguments are checked against what the tool
  lists: a name it does not have (`widht`, `max_width`), a value of the
  wrong kind (`long_side: "800"`, a text where a number goes;
  `white_background: "yes"`) refuses the call: nothing is done, and the
  error says
  what was wrong, the nearest argument it does have (a size word such as
  `width`, `max_width` or `size` points to the tool's size argument), and
  what the tool takes with each one's kind. Before, such an argument was
  ignored and the call ran with the defaults: a folder converted at full
  size and in the default format answered "Converted 3 pictures", which
  the caller took as done (the small tuned model's batch benchmark,
  2026-11-21). A whole number written as 800.0 counts as a number. A
  value outside an argument's choices, and null, are refused by the tool
  in its own words, as before (they were never silent).
  (Operations already refuse unknown parameters, AS-72.)

- **AS-79 Sky edits have recipes.** The system prompt says: select the sky
  with `select {shape: sky, feather: 20}`, then darken it with `light
  {exposure: -0.5}`, make it more dramatic with `light {exposure: -0.4,
  contrast: 40}` and `vibrance {vibrance: 30}`, bluer with `white_balance
  {method: manual, temperature: -30}`. (Without them "make the sky more
  dramatic" got a color balance nudge on whatever was selected.)

- **AS-80 "Everything except one thing" has its recipe.** The system prompt
  gives "black and white but keep the lake blue" as: select the lake, invert
  the selection, `black_and_white`. (Before, the default model answered that it
  could not keep one color; with the sentence it did it once in three tries and
  flailed in the others.)

- **AS-82 The newer selection tools and dodge and burn have recipes
  .** The system prompt says: grow, shrink, smooth or put a border on
  the selection with `select {shape: expand | contract | smooth | border,
  amount}`; select every pixel of a color with `select {shape: color_range,
  x, y}` (or `color`), fuzziness 40 by default; keep a selection with `select
  {shape: save, name}` and bring it back with `load`; lighten or darken part
  of a picture by hand with a soft selection and `dodge_burn {amount: 30,
  range: midtones}` (negative to darken; range shadows or highlights). The
  benchmark has not been rerun for the added lines (the window was not
  usable for it this session).

- **AS-83 The built-in model says its state.** Under the Assistant's
  model choice, the built-in model always shows one line: not downloaded (the
  download offer, as before), downloaded but llama-server missing (the
  warning, as before), "Ready on this computer; it starts when you ask
  (a few seconds the first time)", "Starting the model…" while it loads, and
  "Running on this computer" once it answers. The line changes by itself as
  the state does, after a download too, without reopening the panel.

- **AS-93 The built-in model's server is small and ends with Pixtorium.**
  llama-server runs one conversation (one slot) with a 16k-token
  context, and fits the model's layers to the GPU leaving 1.5 GB free, so
  the window keeps the memory it needs to draw. It ends when Pixtorium
  ends, however it ends: File › Exit, a SIGTERM, SIGINT or SIGHUP, a crash
  or a kill (on Linux it is told to end with Pixtorium; on Windows it runs
  in a job object that closes with Pixtorium). Each Pixtorium keeps the
  record of its own server, named by its own process id; at start, only
  the servers of a Pixtorium that is gone are stopped, never another
  running Pixtorium's.

- **AS-81 The built-in model's hardware is checked before the download, and
  the benchmark has a floor.** The Assistant panel, where it offers
  the 3 GB download of the built-in model, first looks at this computer:
  with less than 11 GB of memory it says so ("This computer has 8 GB of
  memory; the built-in model needs about 6 GB free to run well, so it will
  be slow here. Use Ollama on a stronger computer, or your own key with a
  hosted model, under Settings."), and with fewer than 4 processor cores
  that replies will take minutes. The download stays available: the choice
  is the person's. Where the memory cannot be read nothing is said. The
  threshold (11 GB) is ours: the model's weights and context take about 4 GB and the
  rest of the editor a few more, and an 8 GB laptop swaps; a computer sold
  with 12 GB reads as about 11.5 GB and runs it (12 GB until 2026-12-03,
  AS-138). The release
  checklist runs `scripts/assistant_bench.py` with `BENCH_FLOOR=38` (the
  floor is below the full runs of the 22 cases of AS-71, AS-99 and OM-13
  with all the finding models downloaded (40 to 42 of 44 in two runs; each
  case is a coin the model flips again every run), by the built-in model of
  AS-103 after AS-105; run with `PIXTORIUM_DATA` naming a folder that
  holds the models) on a
  machine whose window is not throttled, and the script exits non-zero
  below the floor, so a prompt change that lost ground does not ship.

- **AS-84 A web request can be stopped, gives up in time, and errors read
  as words.** In the browser, Stop ends the request in flight at
  once (it used to wait for the provider, which might never answer), and a
  provider that has not answered in 3 minutes is given up with "the
  provider did not answer in 3 minutes", leaving the assistant free. A
  failed reply that is a web page (a gateway or proxy error such as 502)
  is said as "502: the server answered with a web page instead of data
  (often a gateway or proxy error); try again in a moment", never shown as
  raw HTML.

  On the desktop too, Stop ends the request at once: the transcript says
  "Stopped. What it already did stays: undo it in the History tab if you do
  not want it.", the assistant is free for the next request, and a reply
  that arrives later is dropped (no step runs after Stop). A hosted model
  that has not answered in 90 seconds is given up with "The model did not
  answer in 90 seconds, so the assistant gave up waiting…"; a model on this
  computer (Ollama, the built-in model), which may be slow on a CPU, is
  given 10 minutes. While the assistant works, Stop and the prompt field
  (disabled) stay in the accessibility tree.

- **AS-85 In the browser, an unreachable local server says how to allow
  this page.** When the browser's assistant cannot reach a server on
  this computer (Ollama, LM Studio), the chat says so with the hint the
  settings give: is it running, and does it allow requests from this page
  (Ollama: set OLLAMA_ORIGINS to this site's address; LM Studio: turn on
  CORS), and that the browser must allow the page to reach this
  computer's local network: in Chrome or Edge, Allow when it asks to let
  the site access devices on the local network, or "Local network access"
  turned on in the site's settings (Chrome's Local Network Access check
  blocked the request in QA, and the hint only named CORS). An unreachable
  provider elsewhere says to check the connection.
  The browser has no custom endpoint, so its messages never name one.

- **AS-86 new_image refuses a size too large as asked.** An agent's
  `new_image` larger than 30000 pixels a side, or than the most Pixtorium
  edits, is refused with the size it asked for and the limits ("50000 x 10
  is too large: at most 30000 pixels a side and 100 megapixels"). Finding:
  each side was cut to 30000 first, so 50000 x 10 made a 30000 x 10
  picture, and 100000 x 100000 said "30000 x 30000 is too large".
  `generate_place` keeps to the same limits for its rectangle (a 100000 x
  100000 one ended the program trying to allocate it).

- **AS-87 Lessons the assistant teaches.** Not scripted lesson
  files: a lesson is a short goal the assistant teaches from. Each is the
  sample photo with one problem put in on purpose (Fix a dark photo, Fix a
  color cast, Bring back a hazy photo, Straighten a crooked horizon, Clean
  up dust spots), what is wrong, and which tools fix it. The empty
  Assistant panel lists them under "Learn"; choosing one turns Guide me on
  and asks "Teach me: <title>". Asking in words ("teach me to fix a dark
  photo") does the same. The assistant opens the practice picture as its
  own tab ("Lesson: <title>"), opens one step at a time for the person to
  apply, and explains it. When the person says they are done, it checks
  the result from the picture: average brightness, the red-to-blue
  balance, the spread of brightness, how many dust spots are left. It
  tells them what was measured against the photo as taken. A tilt is
  judged by looking. Agents: `lesson {action: list | start | check,
  lesson}`; a lesson is named by its id or its title (case and punctuation
  aside, or a request that contains the title). Starting a lesson opens
  its first step itself (Light for a dark photo, White balance for a color
  cast, Levels for haze, Straighten for a tilt, the Spot healing tool for
  dust), so the step panel opens even when the model forgets to; the
  model then explains it. The start's instructions write no tool call out
  in the tool's own syntax, which the default model copied into its
  answer.

- **AS-94 After an adjustment layer, the photo is active again.** When
  the assistant adds an adjustment layer (`layer add_adjustment`), it makes
  the layer below it (the one that was active) active again and tells the
  model so, with how to change the adjustment later (select it, then
  `set_adjustment`). A pixel edit that follows then changes the photo
  instead of failing with "the active layer is an adjustment layer" (the
  default model made a White balance layer for "make it warmer", and the
  vignette after it failed). The editor itself keeps Photoshop's rule: a
  new adjustment layer is active, and a pixel edit on an adjustment layer
  is refused; for agents, the refusal names the pixel layer below to
  select (`layer {action: select, index: N}`).

- **AS-95 The vignette's sign is said plainly.** The vignette's amount
  says "Negative darkens the corners (a usual vignette is -30); positive
  lightens them", and the assistant's examples give a vignette as
  `vignette {amount: -30}` (a hosted model used +45 and said it darkened
  the edges).

- **AS-96 Model downloads are pinned and checked.** Every on-device model
  file (the built-in chat model and its vision part, BiRefNet, SAM 2.1,
  MI-GAN, LaMa, Depth Anything, Real-ESRGAN) is downloaded from one fixed
  revision of where it is published (a commit, or a versioned release),
  never from a branch that can move, and its SHA-256 is checked before the
  file is put in place (for a zip, each file taken out of it). A file that
  does not match is not kept, and the download says so in words: "The
  downloaded X is not the file Pixtorium expects (it may have been changed
  where it is published), so it was not kept. Try again later." A change
  upstream, or a repository taken over, cannot change what runs.
  lesson}`.

- **AS-97 Edge cases an agent can reach say what happened.** Found by the
  headless stress test of 0.2.1:
  - `perspective` takes corners that go round a four-sided shape whose
    sides don't cross (top-left, top-right, bottom-right, bottom-left); a
    twisted "bow-tie" is refused, as collapsed corners are (it made a
    5000 x 5000 picture of a 5000 x 7 one).
  - `layer transform` or `move` that carries the selected pixels wholly
    off the picture says the selection went with them (M-11), so nothing
    is selected and operations would apply to the whole image.
  - A `select` whose result has no pixel selected deselects
    (spec/Selection.agda), and the reply says so first: "No pixels are
    selected, so there is no selection now: operations would apply to the
    whole image. Select an area again before an operation meant for one."
  - A `select` rectangle or ellipse partly outside the picture, on any
    side, is cut to it; one wholly outside is refused, saying so (one at
    negative x was refused while one wholly beyond the right edge was
    accepted).
  - `select object` with a cell the ruler does not have (`ZZ99`) or a box
    wholly outside the picture is refused, naming the picture's cells or
    size (it selected a patch in the corner).
  - Calculate and the other operations that use another open image are
    not adjustment layers (L-30).

- **AS-98 Arguments are checked, and errors read plainly.** An agent's
  argument of the wrong kind or outside its range is refused, naming the
  argument and what it takes, instead of being cut to the range, rounded,
  or ignored: `layer transform` numbers (scales 0.01 to 100, negative to
  mirror; degrees -360 to 360; a move within a million pixels), `move`,
  `apply`'s `opacity` (0 to 100) and `parameters` (an object), an
  operation's whole-number
  parameter given a fraction (`tile: 4.5`; 4.0 is fine), `undo`/`redo`
  `steps` (at least 1; at most 100 are done at a time), `save_image`
  `quality` (1 to 100) and `long_side` (at least 1), a `select` `feather`
  outside 0 to 500,
  an `image` that is not an id string, a text size outside 4 to 2000
  points, and an empty or over-long layer name (at most 255 characters).
  Errors say what is wrong in plain words: a model
  that ran out of memory says so (not the runtime's text); a file that is
  not a Levels or Curves preset says that (not "its version is 35152");
  `lesson` without a lesson asks which; points missing say how many and
  of what form; a selection of a few pixels gives their number (not
  "0.0% of the image"). Found by the headless stress test of 0.2.1.

## Eyes on this computer (#539, owner, 2026-10-31)

The assistant finds and sees things the same way whichever model answers:
built in, Ollama, a server, or a hosted model with the person's key. The
finding is done on this computer by Florence-2 and SAM 2.1 (OM-1, OM-2) and
the person parts model (OM-3), together "the finding models" (about 1 GB);
the model that answers only decides what to do with what they found. No
choice of model turns them off, and none needs them.

- **AS-99 Things named in words are found by the finding models.** When
  Florence-2 and SAM 2.1 are downloaded, the system prompt tells every
  model to select a thing the person names with `select {shape: words,
  words}` in the person's own words, translated to English when they wrote
  in another language ("the man on the left", "the red car"); words of
  place are resolved by the editor (OM-2), never by the model. Hair, skin,
  clothes and accessories of people are `select {shape: person_part,
  part}` when the person parts model is downloaded too. `find {words}`
  answers with the boxes without selecting, and `describe` with a caption.
  When the words find nothing, or the selection shows the wrong thing,
  the model falls back to the ruler (AS-10, AS-11). Without the finding
  models, `find` and `describe` are not offered and the prompt keeps the
  ruler's recipe alone, as before. The steps in the transcript and the
  record in History are the same either way.
- **AS-100 The finding models are offered in the Assistant panel.** On the
  desktop, while Florence-2 or SAM 2.1 is missing, the panel shows, for
  every model choice, one line under the model's own: "Find things by name
  on this computer: about 1 GB, once." with a Download button; the download
  takes all three finding models, with the progress and Cancel of the
  built-in model's download, and errors in words (AS-96). Once they are
  there the line is gone. The browser does not show it (it has no
  on-device models).
- **AS-101 A model that does not take pictures gets them in words.** A
  picture a tool returns (view_image, a selection showing itself, the check
  of AS-20) goes to a model as a picture. When the provider refuses a
  request because it carries a picture (its error names images, vision or
  multimodal input: a text-only model in Ollama, on a server or a hosted
  one), the model is taken to be one that does not see for the rest of the
  conversation: the request is sent again with every picture replaced by
  words, and the transcript says once "This model does not take pictures:
  the finding models describe them to it." The words are Florence-2's:
  for view_image, a detailed caption of the picture and the things in it
  with their boxes in image pixels (describe with objects); for a
  selection, a detailed caption of what lies inside its bounds (not
  dimmed), with the bounds; for a check, a detailed caption of the area
  shown. Without the finding models the picture is replaced by "[This
  model cannot see the picture, and the finding models are not
  downloaded.]", so the model can say so instead of guessing. The browser
  has no finding models: there the transcript says "This model does not
  take pictures, so it works without seeing them."
- **AS-102 A removal is checked by finding the thing again.** When the
  thing removed (AS-3) was selected by words, the check of AS-20 also asks
  Florence-2 for those words again and says what it found inside the
  changed area ("Still found there: person [x, y, w, h]" or "Not found
  there any more."), for every model, so a model that sees and one that
  does not judge the removal by the same measure.
- **AS-103 The built-in model is Qwen3-VL 4B.** Measured with the
  benchmark (AS-71, two runs of its 21 cases, each model in the same
  llama-server, with the finding models there, 2026-10-31): Qwen3-VL 4B
  Instruct (Alibaba, Apache-2.0, Qwen's own GGUF at 4 bits with its
  picture part at 8, about 3 GB) passed 36 of 42, Qwen3-4B Instruct 2507
  (text only, so it had the pictures in words, AS-101) 33, and Gemma 4 E4B,
  the built-in model until now (5 GB), 30, with stray `open_image` calls.
  Qwen3-VL sees pictures, so it needs no words for them, and passed all
  six cases of things named in words. A computer where Gemma 4 E4B was
  downloaded and Qwen3-VL is not keeps running Gemma (nothing is taken
  away without a word), and the panel says under its state "Qwen3-VL 4B
  is the built-in model now: it answers better and is smaller (3 GB).
  Once it is downloaded, Gemma 4 E4B is removed." with the Download
  button; when the download is done Gemma's files are deleted. Automatic
  still prefers Ollama's Gemma when Ollama runs here: that is a model the
  person installed themselves.
- **AS-104 The finding models are offered in the welcome.** On the
  desktop, the welcome's assistant step (UX-44) says, whichever model is
  chosen, "Florence-2 and SAM 2.1 find what you name in a picture, on this
  computer: for Select › By words, and for the assistant, whichever model it
  uses." with one button, "Download the finding models (about 1 GB)" (the
  size is what is left to fetch). They need nothing but the download: no
  server, key or account. They do not make an assistant alone, since they
  find and describe but do not choose the edits; the built-in model's own
  download stays in the Assistant panel (AS-83). The download goes on after
  the welcome closes; its progress, Cancel and any error are in the
  Assistant panel, as when it is started there (AS-100). Once they are there
  the step says "Finding things by name is set up on this computer." The
  browser's welcome and its Assistant settings say instead, in one line,
  "Finding things in a picture by name runs on your computer in the
  desktop app, for any model; in the browser the model itself has to see
  the picture."
- **AS-105 A flip is not a half turn; "remove the background" is the mask
  alone.** Measured with the benchmark (AS-71) on the built-in Qwen3-VL
  (AS-103): asked to flip a picture "upside down" the model turned the
  layer 180 degrees with `layer transform` every time, or mirrored both
  axes with `scale: -1`, the same (a half turn also
  swaps left and right; the prompt's `flip {axis: vertical}` was ignored,
  and so was a refusal that named the right call, ten times in one
  conversation), so a `layer transform` that only turns by 180 degrees (or
  scales by -1) is
  made as the flip instead, when the person asked for a flip, a mirror or
  "upside down" and not for a turn: `apply flip {axis: vertical}`, or
  horizontal when they said mirror, horizontal or left to right without
  "upside down"; the transcript and History say Flip. A half turn that was
  asked for ("rotate it 180 degrees"), a mirroring scale, and every other
  call are untouched. The same holds for a quarter turn: a `layer transform`
  that only turns by 90 or 270 degrees, for words that name a turn of the
  picture ("rotate it a quarter turn": no "layer", no direction, no flip's
  words), is made as `apply rotate` with the same degrees, since the layer
  would turn inside the same canvas with its corners cut off. The prompt's removal recipe now says it is not for the
  background, which is select subject and add_mask and nothing else (the
  model went on to remove_object after the mask in one try of one, and in
  one of three after the change).
  Measured again on 2026-10-31 after AS-105 (two runs of all 21 cases, the
  built-in model started by the app itself): 37 of 42. What it still gets
  wrong: "sharpen it" and "rotate it a quarter turn" in one try each (an
  adjustment layer, and `layer transform` where `apply rotate` was meant),
  "make the colors pop" and "straighten the horizon" in one try each, and
  "remove the background" in one (it removes the object after the mask).
  The flip's rewrite reads the model's habits too: the picture's center
  written in `x` and `y` (not a move: they are not the transform's) and the
  scale written on both axes beside `scale` (all -1) are the same half turn;
  "flip it upside down" went from 2 of 6 to 6 of 6.
  The same holds for a model's work asked for as an adjustment layer
  (`layer add_adjustment` of `denoise`, `line_drawing`, `remove_object` and
  the others that are never adjustment layers, AE-11, the Layer menu not
  listing them): the model made one for "turn it into a pen drawing" four
  times in four, so the call is made as `apply` of the same operation unless
  the person said "adjustment layer" or "non-destructive"; and the tool
  itself now refuses such a layer, saying "Use apply … instead", where it
  had made a layer that ran the model again at every change below it.
  Measured on 2026-11-01 (three runs of the 21 cases, a server started by
  hand with the app's arguments): 54 of 63; rotate, sharpen, straighten and
  flip 3 of 3. "Crop it to a square" was 1 of 3 (the model selected a
  subject, then flailed): the prompt now says how a square is cropped (a
  `crop` with both sides the shorter side, centered, no selection), and it
  is 4 of 4. "Make her hair darker" and "remove the person on the left" are
  0 of 3 where the person-parts and by-words models are not downloaded (the
  assistant says so and stops: right) and 3 of 3 where they are, so a run
  that counts them needs the models (`PIXTORIUM_DATA` names the folder that
  holds them): with them, about 40 of 42.

- **AS-106 A folder is one call, and the reply is believed (#619).** Asked
  (2026-11-08, the built-in path with gemma4:e4b) to "make a copy of every
  picture in a folder as a JPEG no wider than 800 px" the assistant called
  `macro batch` and was refused for want of a macro name, then said
  nothing was done; asked to "turn every picture in a folder black and white
  and save them as PNG" it called the same, failed twice and answered "I
  saved the black and white versions", with the folder empty. Now `macro
  batch` takes a saved macro by `name`, one `operation` with its `parameters`
  (the flat form: the built-in model broke its own tool call on a nested
  list of steps and wrote nothing), several `steps` (as `save` takes them),
  or neither (the pictures are only converted); nothing is kept; it has `long_side`, `max_kb`, `sharpen`, `strip_metadata`,
  `subfolders` and `suffix` besides; its reply names how many copies were
  written and which; and a run that writes nothing (no pictures, every one
  failing) is an error, never a success. The prompt (desktop only: the
  browser has no folders) tells the assistant to use it for a whole folder
  in one call, to ask for a destination when the person named none, and to
  say plainly when the call failed. The benchmark (AS-71) has the two requests
  as cases (`batch resize`, `batch gray`) that check the folder.


- **AS-107 A short prompt (owner, 2026-11-13: "fine tuning replaces the
  prompt, and this increases the speed"; "we might reduce prompt size for a
  frontier model as well without losing").** With `PROMPT=short` under
  `[ASSISTANT]` in the settings, a request carries the short prompt instead
  of the full one (about 13,900 tokens with Qwen's chat template): a few
  lines of policy (who the assistant is, the reply's language and length, do
  only what was asked, never guess coordinates, say what it cannot do; the
  finding and generating lines only when they apply); a recipe card of the
  requests that take several steps or are easy to get wrong (a part of the
  picture is selected first, then edited; blur the background, cut out,
  remove, hide, the common adjustments, passport, store check, a folder);
  an index of every operation, its name and the first words of what it does;
  and the tools cut to their first sentence (their first clause when that is
  long) and the names of their parameters (`list_operations` still gives
  every parameter, and the editor checks every call as before, AS-98). A
  model tuned on the editor's calls is trained with exactly this text:
  `pixtorium --assistant-prompt` prints it as JSON. A general model is moved
  to it only after the benchmark and the held-out tasks show it loses
  nothing there. Without the setting nothing changes. Tests: the short
  prompt and tools are well under half the full ones, keep every tool and
  parameter name and name every operation
  (`the_short_prompt_keeps_every_name`); a run with the setting sends them
  (`a_short_run_sends_the_short_prompt`); the setting is saved and read back
  (`the_short_prompt_setting_comes_back`).

- **AS-109 The built-in model reads the prompt once, not once a start
  (owner, 2026-11-17: "do the prefix cache").** The system prompt and the
  tools are the same for every request of a conversation and between
  conversations while the settings stay (they change with the picture
  model and the finding models, AS-30, AS-100); only the person's words
  and the editor's notes come after them. On a computer without a graphics
  card the model reads about 50 words a second, so the short prompt (AS-107,
  about 5,600 tokens) took 115 seconds before the first answer of every
  start, and the full one longer. llama.cpp keeps what it read while the
  server runs; across starts the editor keeps it on disk:
  1. Before the first request to a server it started, the editor works out
     the prompt's fixed part (the text the server's own chat template makes
     of the system prompt and the tools, up to where a person's words
     begin) and looks in `prompt-cache/` in the data folder for a saved
     reading of exactly that text, by that model, with that server build and
     context. If there is one, the server loads it (a fraction of a
     second) and the request reads only what comes after.
  2. If there is none, or it does not load, the server reads the fixed part
     alone and saves it, then the request goes on; the first answer comes
     as late as before, once. The saved reading holds the editor's prompt
     only, never the person's words.
  3. One reading is kept: saving a new one removes the others (each is a
     few hundred megabytes, more with the full prompt). Removing the
     built-in model removes them too.
  4. Anything that goes wrong (no data folder, a server that refuses, a full
     disk) leaves the request as it was: it is sent, read in full.
  Measured 2026-11-17, Qwen3.5-4B tuned, short prompt, llama.cpp build
  11515: four CPU threads, first answer 115 s before, 4.5 s after loading
  the saved reading (load 0.14 s, file 341 MB); on the graphics card 1.0 s
  before, 0.4 s after. With the picture part (`--mmproj`) loaded the server
  saves and loads as well. Tests: a saved reading is loaded, not read again
  (`a_saved_prefix_is_loaded_not_read`); a new prompt is read alone, saved,
  and the old reading removed (`a_new_prefix_is_read_saved_and_the_old_removed`);
  one that will not load is read again (`a_prefix_that_will_not_load_is_read_again`);
  a server prepares once (`a_server_prepares_its_prefix_once`); the fixed
  part stops before the person's words (`the_fixed_part_holds_no_words_of_the_request`);
  the server is given the folder (`the_server_saves_readings_in_the_prompt_cache`).
- **AS-110 The assistant knows what the person did by hand since its last
  reply (owner, 2026-11-17: corrections "can be critical. If human in the
  loop works the whole thing starts shining"; the proposal "sounds
  reasonable").** A person who asked for "warmer" often nudges the Light
  panel or undoes a step themselves, then says "a bit more" or "no, less";
  the request carried the open pictures and an active selection (AS-58),
  not the History, so the model took "more" to mean its own last edit and
  could redo what the person undid.
  1. *The steps since the last reply are said with the request.* When the
     assistant answers, the editor keeps the current picture's History as
     it is then (on the reply, never sent to the model). With the next
     request on the same picture it adds one line when the History differs
     from that: the steps added since ("[Since your last reply the person
     did: Light {exposure: 0.3}; Crop 1200x800]"), and those taken back
     ("... and undid: White balance"), the newest ten of each at most;
     nothing when nothing changed, or when the request is about another
     picture.
  2. *A correction is about the last change, whoever made it.* The prompt
     (the full one and the short one, AS-107) says that "more", "less" and
     "undo that" are about the newest of those steps when the line is
     there.
  3. *Tuned models learn it* (the corrections corpus and test of the
     small-model spike get dialogs with a step made by hand between the
     turns).
  A hosted model gets the same line. Tests: the line names the steps made
  by hand (`hand_steps_are_said_with_the_request`) and the steps undone
  (`an_undone_step_is_said`); nothing is said when nothing changed or for
  another picture (`no_line_when_the_history_is_as_left`); a run keeps the
  History it left on its reply (`a_reply_keeps_the_history_it_left`).
- **AS-111 A file the assistant writes goes where the person can find it
  (#672, owner 2026-11-18: "do work on them to completion").** `save_image`,
  `save_pdf` and a folder batch's `to` took a relative path as given, so it
  was written against the app's working folder, which the person never
  sees: in testing a model's `portrait_1_passport.pdf` landed in a source
  checkout and a batch's `to` missing its leading home folder made a stray
  folder tree. Now a path to write must be full; `~/` is the home folder. A
  relative one is refused and nothing is written, and the refusal names
  the full path to use: the name in the open picture's folder (for a batch,
  beside the `from` folder), else in the home folder's Pictures, else in
  the home folder (AS-108: a refusal says what to do instead). The tools'
  `path` and `to` say "the full path". Paths that are read (`open_image`,
  presets) are unchanged. On the web nothing changes. Tested:
  `a_relative_path_to_write_is_refused_with_the_full_path_to_use`.
- **AS-112 Speaking to the assistant (owner, 2026-11-18: "how about we look
  at running a speech to text in the assistant?", "let's try whisper",
  "let's stick with the desktop for now"; "let's build it and try
  locally", then "it seems to work").** Desktop only; the web editor does
  not offer it until its on-device model path exists (#307). Windows on ARM
  does not offer it yet either: whisper.cpp does not build with Microsoft's
  compiler for ARM (2026-11-28), so that build has no microphone button and
  F8 does nothing until it is built with clang. Built so far
  (2026-11-18): the button, listening until a pause, Whisper small on the
  processor with the cut window and the rerun, the words into the box, the
  model's download offered at the first click, and F8 held to talk
  (2026-11-20, owner: yes to F8: pressed, listening starts, or the model
  is offered; let go, it stops as a pause does; with the Assistant panel
  shown; F2 and Space were taken, and F5 is the dictation key of Apple
  keyboards); turbo on a graphics card is still to come. In the request loop hearing
  is an event that changes nothing (spec/Assistant.agda,
  `heard-changes-nothing`). Tested: `voice::tests` (resampling, the pause,
  the window, repeats, the language, a FLEURS recording read back),
  `the_assistant_loop_follows_the_spec`, and in the window
  `speaking_offers_the_speech_model_first`.
  1. *A microphone button* beside the Assistant panel's input, and a key
     held to talk. Speaking ends at a pause (or when the button or key is
     let go); the words are written into the input box, not sent: the
     person reads them, fixes a misheard word and presses Enter. A
     correction ("a bit less", "undo that") is as quick to say as to type.
  2. *On the device.* Speech is turned into words by Whisper (whisper.cpp,
     MIT; the weights MIT) on the computer; the audio never leaves it and
     is not kept. The model downloads once like the other on-device models,
     with the same consent and progress. The microphone is opened only
     while the person speaks; the operating system's permission prompt is
     asked the first time.
  3. *Which model.* Without a usable graphics card: Whisper small (190 MB),
     its window cut to the recording's length and 2 seconds more, and run
     again with the full window when the words come out repeated. With a
     card or Apple Silicon: Whisper large-v3 turbo (574 MB), more accurate.
     Measured 2026-11-18 on four CPU threads (FLEURS, 20 read sentences in
     each of the nine languages): small with the cut window and the rerun
     gets 12.1 % of the words wrong overall (English 5.0, Spanish 6.4,
     Russian 11.3, French 10.3, German 9.7, Italian 10.7, Arabic 25.9,
     Chinese 19.3, Japanese 10.5), as good as with the full window, and a
     3-second command takes about 0.4 s; turbo gets 3.3 to 6.6 % wrong
     (Arabic 12.4) but takes about 17 s for a 10-second sentence on the
     CPU. Turbo on a card is to be measured.
  4. *The language* is the app's language, and Whisper's own detection when
     the words do not fit it (a person who speaks English in a Russian app).
  5. *Not built by this:* dictating text onto the picture, a spoken reply,
     and commands without the assistant.

- **AS-113 A person's part named as the shape is understood (2026-11-20).**
  The small tuned model wrote a person's part where `select` takes its
  shape: `{"shape": "clothes"}`, `{"shape": "hair"}`, or the whole call
  squeezed into it, `{"shape": "person_part, part: hair, feather: 4"}`
  (131 such calls in 585 held-out runs, in 21 of the 113 that failed; the
  model's server does not hold a call to the tool's schema). A shape that
  is not one of `select`'s but is a part (person, hair, skin, face_skin,
  body_skin, clothes, accessories), or that writes out `person_part` with
  `part:` and `feather:`, is read as `person_part` with that part (and that
  feather, unless `feather` is given too), and the result says so: "(Read
  shape "clothes" as person_part, part clothes.)" Any other unknown shape
  is refused as before.
- **AS-114 An edit says where it went, and the answer is held to it
  (2026-11-20).** `apply`'s result names the selection it went to and how
  much of the picture that is, "Applied Light to the selection (Select
  clothes, 18.0% of the image) of …", or "the whole image". An answer, in
  any of the nine languages, that speaks of a part of the picture (hair,
  clothes, skin, face, sky, background, the person) that no step of the
  request touched, after something was done, is sent back once, as AS-59
  does: "your answer speaks of "clothes", but no call of this request
  selected it: the last edit went to the whole image. Say plainly what was
  done, or select that part and make the change there." A question back is
  not. (The small tuned model brightened the whole picture and answered "I
  brightened the clothes"; in another dialog it undid the sharpening and
  said it had kept it.) The word lists are kept to words that name the part
  alone (the German "Haut" is left out: it is also a common French word).
  Not sent back (2026-11-26): a part named in a sentence that offers or
  sets a condition ("if you want only the background, tell me"), or one an
  earlier request of the conversation worked on ("I undid the change on the
  clothes and softened the hair"): replayed against today's editor, 93 of
  1,083 honest answers had been sent back.

- **AS-115 Undo to a step by its name (2026-11-20; owner: "undo-to and
  redo", no new History rule).** `undo` takes `to`, a step's name as the
  History lists it ("White balance", any case, part of the name will do):
  the newest step of that name and every step after it are undone, the
  editor counting them. "Take the warmth back but keep the sharpening" is
  then `undo {to: "White balance"}` and the sharpening again, with no
  count for the model to get wrong (the small tuned model undid the
  sharpening instead). A name the History does not have is refused,
  listing its steps.

- **AS-116 An edit can be for the whole picture (2026-11-20).** `apply`
  takes `target`: `whole` clears a selection left from before (a Deselect
  step of its own, said in the result) and edits the whole picture;
  `selection`, the default, edits inside the selection if there is one, as
  before. (The small tuned model left the person selected and its Lens blur
  for "blur the background" went inside the person.)

- **AS-117 The assistant clears a selection it made to edit inside
  (2026-11-20; owner: "clear it").** When the steps of a request end with a
  selection the assistant made and then an edit inside it, the selection
  is cleared at the end (a Deselect step, in the History and the answer's
  record; one Undo brings it back). A request whose last step is the
  selection ("select the sky") keeps it, and a selection the person made is
  never touched: only the assistant's own steps count.

- **AS-118 Every request carries the picture's state (2026-11-20).** With
  each request the assistant is told, in one line, the History of the
  current picture numbered oldest first (its newest 12 steps by name,
  without parameters, and how many came before), the selection in force
  (the step that made it and how much of the picture it covers, with the
  advice of AS-58, now also naming `apply {target: whole}`) or that nothing
  is selected, and the active layer when there are several: "[State of
  "a": History, oldest first: 1. Light; 2. Select clothes; 3. White balance.
  Selection in force: Select clothes, 18.0% of the image; …]". It replaces
  AS-58's note, and the AS-110 line on the person's own steps stays.
  `image_info` gives the selection's share and what made it. Both prompts
  say what the line is and point to `undo {to}` (AS-115). (The small tuned
  model answered "undo the warmth but keep the sharpening" from memory of
  the conversation and undid the wrong step.)

- **AS-108 The editor's tools hold every caller to their contract, and a
  refused call says how to mend it (owner, 2026-11-15: "can we fail early
  and use this in a righteous self healing loop?"; 2026-11-21: "the
  Pixtorium API itself should behave like this").** For every caller of the
  tools (MCP agents, hosted models, the built-in assistant, scripts) alike:
  1. *The contract is complete and published.* Every tool's schema types
     every argument (with its choices, its range and whether it is needed)
     and allows no others (`additionalProperties: false`), so a caller that
     holds its own output to a schema writes only calls the editor takes.
  2. *All of it is enforced before anything runs.* Besides AS-78 (a name the
     tool does not have, a value of the wrong kind), a value outside an
     argument's choices or range refuses the call; nothing is done.
  3. *A refusal says what to do instead,* in words and as data: the result
     carries `structuredContent.refused` with the `argument`, the value
     `given`, what is `allowed`, and, where a mistake is known, `instead`:
     a size or a made-up target in `fit_for` says "to give the copies a
     size, use `long_side`; to keep each picture's shape, leave `fit_for`
     out"; `grayscale` (or a similar name) for a folder says
     `operation: black_and_white`; an unknown operation names the closest
     ones (a retired one, its successor).
  4. *The second refusal of one argument ends the guessing.* When a session
     has had one argument of one tool refused before (another value), the
     refusal adds that it was refused twice, not to try a third value, and
     to tell the person what could not be done; the session goes on.
  Seen in the tuned small models (design doc, section 18) and the benchmark
  (2026-11-21): a folder batch with a made-up `fit_for` (`resize_to`,
  `aspect_ratio_800`, 1000), sent again with other made-up values until the
  steps ran out, never the one fix. The built-in model writing only calls
  the contract allows (a grammar made from these schemas) is the client's
  part, built on this one. The training corpus teaches the mend (refused
  calls as context, never learned).
  The built-in model's calls are read as its chat template writes them:
  the template writes a yes or no as `True` or `False` and the short tools
  carry no kinds, so the server passed them on as text, which the tools
  ignored before AS-78 and refuse since; the assistant's OpenAI-style
  client (the built-in model, Ollama, a local server) turns `True` and
  `False` into true and false where the editor's schema says the argument
  is one, before the call is made. A number in quotes stays the model's
  slip, refused in words. Other callers are held to the contract as they
  write.

- **AS-120 The built-in model writes only calls the contract allows
  (2026-11-21, on AS-108).** A local model reached through llama-server (the
  built-in model; any local server when `PIXTORIUM_GRAMMAR=1`, which is how
  a tuned model is evaluated) is asked for its answer with a grammar made
  from the tools' contract (AS-108): plain text, or tool calls as its chat
  template writes them (`<tool_call><function=NAME><parameter=ARG>VALUE`),
  each call naming one of the tools and only arguments that tool takes, each
  value of the kind and among the choices its schema gives (a whole number,
  true or false, one of a list of names, JSON for an object or a list). The
  grammar starts at `<tool_call>`, so plain answers stay free. The prompt is
  the server's own rendering of the turns and the tools (`/apply-template`),
  the text the model was tuned on; the reply is read back into calls, with
  numbers, yes and no, and JSON as the kinds the schema gives. What the
  grammar cannot do is choose the right argument: a made-up `fit_for` becomes
  a real one and the call is refused or wrong in a different way (AS-108's
  refusals and the training corpus deal with that). If the server does not
  take the request (an older build, no grammar), or its chat template
  writes a call another way than the grammar does, the call goes the
  ordinary way, as before. `PIXTORIUM_NO_GRAMMAR=1` turns it off.

- **AS-121 A refusal for a missing folder names the paths the person
  wrote (2026-11-21, on AS-108).** When `macro batch` is refused because
  `from` or `to` is missing (a small model drops them, or the start of a
  long path), the assistant adds to the refusal the paths found in the
  person's request, in the order written: a path that is a folder on this
  computer ("an existing folder": a path may contain spaces, found as the
  longest run of words that is one) and one that is not there yet (the
  output folder, one word). It says the folder to convert is `from` and
  where the copies go is `to`, and leaves the choice to the caller. It
  finds nothing it cannot read from the request: no paths, no hint. Only
  the assistant has the request, so the API itself (AS-108) does not.

- **AS-122 A folder has a tool of its own, and what a tool needs is
  enforced (2026-11-21, on AS-108).** Two changes to the contract:
  1. *`required` is enforced for every tool.* A call without an argument
     its schema lists as required is refused before anything runs, with
     `structuredContent.refused` (`argument`, `missing: true`) and "`from`
     is needed, so nothing was done", what the argument is, and what the
     tool takes. (The schemas already listed what is needed; only names,
     kinds, choices and ranges were held.)
  2. *`convert_folder`* writes a converted copy of each picture in the
     folder `from` to the folder `to` (both needed; desktop), with
     `format`, `quality`, `long_side`, `max_kb`, `sharpen`,
     `strip_metadata`, `strip_location`, `subfolders`, `suffix`,
     `white_background`, `match_to`, `match_strength`, `keep_whole`,
     `margin_percent`, one of a saved `macro`'s name, an `operation` with
     its `parameters` or several `steps` to do to each picture, and
     `preset` (a target: a post, a story, a store photo, a passport
     photo; it gives the copies' size, so not with `long_side`). It is
     `macro {action: batch}` with the folder arguments needed and its own
     name: a small model that wrote one tool for five jobs left out the
     folders, and wrote a size into `fit_for` (the name suggests "fit to a
     size"; `preset` does not). Its reply is AS-119's; its refusals are
     AS-108's and, for a lost folder, AS-121's. `macro {action: batch}`
     still works, as before; the prompts name `convert_folder` for a
     folder.

- **AS-124 Help comes from the app, not from memory (2026-11-22).** The
  assistant answers two kinds of help (the owner: "I also wanted it to
  provide help"; both):
  1. *How to use Pixtorium* (where a command or effect is, its keyboard
     shortcut, what it does and what its settings do): the tool `help
     {question, lang}` looks the question up in the app's own words (every
     menu with its commands and shortcuts, every operation with its menu
     path, description and the help of its settings) in all nine
     languages, and gives back up to five matches in the language asked
     (`lang`; the interface's language when none): the title, the menu
     path as the menus show it, the shortcut, what it does, and the
     operation's name (to offer the edit or open its panel). Nothing
     matching is said so, never guessed. The assistant answers from these
     matches, never from memory, in the person's language, and offers to
     do it or to open the panel.
  2. *Photo advice* ("my photo looks flat, what should I do?"): answered
     from the model's own knowledge in a few sentences, naming the
     operations to use, and offering to do it; AS-55 holds (a question
     changes nothing until the person asks).
  A small model invents menu paths and shortcuts; with the lookup, the
  knowledge stays in the app and the prompt can be short (the next
  training round tunes the model on a short prompt, context distillation).

- **AS-127 One prompt for the built-in model (2026-11-22).** The built-in
  model's prompt (the short prompt, AS-107) and its tools are the same on
  every computer in a release, whatever else is installed, so one reading
  of it (AS-109) fits every computer (owner: "we can initiate the first
  prompt on startup before user interaction"; "this works for me"):
  `find`, `describe` and `read_text`, the line on selecting a thing by
  words, and `generate` are always there; the line that generating is not
  set up is not. A tool whose model is not here refuses as before ("… is
  not downloaded yet …", and the window offers the download; `generate`
  says to set up a picture model, and in a lesson that a lesson does not
  generate pictures), and the assistant says so. The full prompt for
  hosted models is unchanged.

- **AS-128 The reading is ready before the first request (2026-11-22,
  owner: "a").** When Pixtorium starts with the built-in model as the
  assistant on the short prompt, and the prompt or the model is not the
  one last read (a new release, a new model: told by a fingerprint of the
  prompt, its tools and the model's file, no server needed), the model is
  started in the background and reads and saves the prompt (AS-109) before
  the person asks: about two minutes for the 4B on four processor threads,
  a second on a graphics card, once a release. Otherwise nothing starts:
  the first request loads the saved reading in a fraction of a second, as
  before. A request sent while the reading is made waits for it rather
  than reading the prompt a second time. A reading is not shipped with the
  model: it would be a download of about 340 MB at each release whose
  prompt changes, to save that one read. (Measured 2026-11-22, Qwen3.5-2B,
  llama.cpp build 11515: a reading made on the graphics card loads on the
  processor alone in 69 ms, the next request then 3.7 s instead of 51.7 s.)

- **AS-135 The built-in model is Pixtorium Assistant 4B (2026-11-28).**
  Qwen3.5-4B (Alibaba, Apache-2.0) tuned for Pixtorium on about 15,000 of
  its own editing dialogs in nine languages, replayed through today's
  editor, then a short round of realistic photo questions and fixes; Q4_K_M
  with the base model's picture part, about 3 GB, published by Pixtorium on
  Hugging Face (`pixtorium/pixtorium-assistant-4b`, Apache-2.0) and pinned
  to one revision. It is run with the short prompt, the picture with every
  request (AS-132, released with it: owner, 2026-11-28) and the editor's
  findings (AS-133, AS-134). Measured on 327 held-out tasks, each run three
  times (2026-11-28): 90.7 % passed, a frontier hosted model with
  reasoning 90.6 %; every advice question answered without a change, the
  hosted model 93.2 %. A computer where an earlier built-in model (Qwen3-VL
  4B, or Gemma 4 E4B before it) was downloaded and this one is not keeps
  running the earlier one, and the panel says under its state "{new} is the
  built-in model now: it was made for Pixtorium and answers better. Once
  it is downloaded, {old} is removed." with the Download button; when the
  download is done the earlier model's files are deleted. The provider is
  named "Built in" (the model's name is in the panel). Supersedes AS-103's
  choice of model; its rules for the earlier model stand.

- **AS-136 A person or thing copied from another photo (2026-11-29,
  owner: "yes, write a requirement").** PROPOSED: to build. Requests like
  "put my dad from this photo into the beach one" or "add grandma to the
  family photo" are done by copying pixels, not by generating anyone: the
  person in the result is the person in the source photo.
  - **The tool.** `layer` action `paste_from` with `from` (the id of
    another open image): what is selected in `from` (its active layer,
    as Edit › Copy takes it, soft selection edges kept soft) becomes a new
    layer above the active layer of `image`, as Edit › Paste makes it
    (L-10), one "Paste" history step in `image`. `from` does not change:
    not its pixels, selection or history. Where it goes: `box` [x, y,
    width, height] in `image`'s pixels (the copy fits inside it, its
    proportions kept, standing on the box's bottom edge, centered across);
    without `box`, centered at its own size, made smaller to fit when it is
    larger than `image`. `size: "people"`: when `image` has people in it
    (found as `find` "person" finds them), the copy is scaled so the
    person is as tall as the median of them and stands on the line where
    their feet are; the editor measures this, since a small model gets the
    arithmetic wrong. `mirror: true` flips it left to right. Errors, in the
    words the reply can use: `from` has no selection ("select what to copy
    in {name} first"), `from` is not an open image (open it with
    `open_image` first), `from` is `image` (use `layer duplicate`).
    The reply says where the layer was put, how large it is, and that it
    can be moved or scaled with the Move tool or `layer transform`.
  - **Making it belong.** The order the prompt teaches and the training
    dialogs show: in the source, `select` `person_part` person (or `words`
    "the man on the left" for one of several), then `select refine` for
    hair; `layer paste_from`; `layer match_below` so the copy takes on the
    color and brightness around it; a `drop_shadow` style only when the
    person stands on a floor or ground and the request or the view calls
    for it. The result is checked like a content edit (AS-20): the model
    sees the changed area before it answers, and moves or scales the layer
    when the person floats, is cut by the frame, or is far larger or
    smaller than the people around.
  - **What it does not do, said in the reply when it matters.** It does
    not relight the person, change the direction of their light or their
    perspective, or paint what should hide part of them (a person
    "behind" a table needs a layer mask, offered, not guessed). A request
    to make the person up ("add a woman in a red dress") is generating
    (AS-30), not this.
  - **Training and tests.** The next corpus has dialogs of it in all nine
    languages, including the two errors above and two persons where only
    one is wanted; the held-out tasks get cases the training does not have
    (two open photos named by their file names; "the same size as the
    others"). Unit tests: the pasted layer's pixels and soft edge, the fit
    to `box`, `size: "people"` on a picture with known people, one history
    step in `image` and none in `from`, each error. In the spec it is
    L-10's Paste on `image`; `from` is another image and is not touched.

- **AS-137 A folder call with a cut path or an argument in the wrong place
  is put right or refused at once (2026-11-30, owner: "1 and 2 worth
  trying").** A 2B model at four bits wrote the person's folder
  `/mnt/large/…/batch/in` as `/target/…/batch/in` or `batch/in` (the
  untuned model in most tries; a tuned one now and then), put a format in
  `preset` (`png`), and named a preset or a tool as the `operation`
  (`product_photo`, `marketplace_check`). The answers it got did not help
  it: "No such file or directory", or a job that started and failed on
  every picture under a list of every operation. Three changes:
  1. *A cut path is taken from the request.* When `convert_folder` (or
     `macro batch`) gives a `from` or a `to` that the request does not
     have as written, and exactly one path in the person's request
     (AS-121's paths) ends with it, part for part (`batch/in`,
     `/target/…/batch/in` and `target/…/batch/in` all end
     `/mnt/large/wt/x/target/…/batch/in`; `in` alone does not end
     `…/main`), the assistant uses that path and says so in the result
     ("`batch/in` was taken as `…`, the path in the request"). A path
     that matches none or more than one is left as written, and the
     call's own answer stands (AS-121 adds the paths when one is
     missing). A path the request has as written is never changed. Only
     the assistant has the request; the API is unchanged.
  2. *A format in `preset`* (`png`, `jpg`, `jpeg`, `webp`, `tif`,
     `tiff`, `heic`, `avif`, `gif`, `bmp`) is refused as before, and the
     refusal says "`png` is a file format: give `format: png`".
  3. *An `operation` that is not an operation* is refused by
     `convert_folder` and `macro batch` before any picture is read,
     nothing written: a preset's name says "`product_photo` is a
     `preset`: give `preset: product_photo`"; a tool's name
     (`marketplace_check`, `passport_photo`, …) says it is a tool of its
     own for one open picture, not something done to each picture in a
     folder; any other name gets AS-108's closest operations. A folder
     job no longer fails picture by picture for a wrong operation name.
  Tests: unit tests for the path match (cut at the start, relative, two
  candidates, none, a path with spaces, a request path left as written),
  and for the refusals of 2 and 3 through the MCP tool (nothing written
  to `to`).

- **AS-138 Two built-in models: Pixtorium Assistant 4B and 2B (2026-12-03,
  owner).** Beside the 4B (AS-135) Pixtorium has Pixtorium Assistant 2B:
  Qwen3.5-2B (Alibaba, Apache-2.0) tuned the same way for Pixtorium's
  tools, prompt and editor findings, Q4_K_M with the base model's picture
  part, published by Pixtorium on Hugging Face
  (`pixtorium/pixtorium-assistant-2b`, Apache-2.0) and pinned to one
  revision; a download of 1.64 GB, said "about 2 GB" (sizes are said in
  whole gigabytes, as the 4B's "about 3 GB").
  - **Which one.** A setting beside the assistant's provider, shown when
    the provider is Automatic or Built in: "Built-in model", with
    Automatic (the default), Pixtorium Assistant 4B and Pixtorium
    Assistant 2B; Automatic names the model it means here, "Automatic
    (Pixtorium Assistant 2B)". Automatic wants the 2B on a computer with
    less than 11 GB of memory (AS-81's comfortable memory) and the 4B on
    others (owner, 2026-12-03: 8 GB computers get the 2B, 12 GB ones the
    4B; the 2B's server peaks at 2.5 GB on the processor with a 16k
    context), and when the memory cannot be read. The choice is kept in
    the settings file (`[ASSISTANT] BUILTIN=4b` or `2b`; Automatic is not
    written). Model names are not translated.
  - **What runs.** The wanted model when it is downloaded; else the other
    built-in model when it is; else an earlier model (AS-103), the newest
    first; else none, and the panel offers the wanted model's download,
    naming it and its size. While the other built-in model runs in place
    of the wanted one, the panel says "{old} runs until {new} is
    downloaded (about {gb} GB). Both stay on this computer, so you can
    switch back in the settings." with the Download button for the wanted
    one. A server started for one model is replaced by the other's when
    the choice changes or the wanted model arrives; the next request
    starts it.
  - **Downloads and removal.** Downloading one built-in model does not
    delete the other (the person may switch back); it deletes the earlier
    models' files, as AS-103. Removing the built-in assistant (OM-30)
    removes both built-in models and the earlier ones, and the models list
    says how much of the disk the built-in models take together.
  - **The memory advice** (AS-81, about the 4B) is shown only where the 4B
    is wanted: on a computer with less than 11 GB, only when the person
    chose the 4B.
  - **Tests.** Unit tests: Automatic under 11 GB, at 11.5 GB (a 12 GB computer) and with the
    memory unknown; each explicit choice; the other downloaded built-in
    model running in place of the chosen one, then an earlier one; the
    advice only for a chosen 4B on a small computer; removal of all the
    built-in models' files; the setting written and read back. End to end:
    the "Built-in model" control in the model settings, its choice kept
    across a start, and the panel's download offer naming the chosen
    model.

- **AS-139 A question asked without the built-in model is kept (owner,
  2026-12-09, of "Pixtorium Assistant 4B is not downloaded yet: download it
  in the Assistant panel.": "this is horrible UX").** Asking while the
  built-in model is the one to answer and is not downloaded does not end in
  a message that sends the person elsewhere. The question stays in the
  conversation, and under it the panel says what the model is and how large
  its download is, with "Download {model}" and "Not now". While it
  downloads the progress is there, with "Your question is asked as soon as
  the download finishes."; when the model is here the question is asked,
  without another press. "Not now" drops the question's wait and leaves the
  panel's own offer in its place; a failed download says why and offers it
  again. The conversation the model is sent is as it was before the
  question. An agent that calls the assistant still gets the sentence, as
  it cannot press a button (`a_question_waits_for_the_model_instead_of_failing`,
  `asking_without_the_built_in_model_offers_its_download`).

- **AS-140 A missing part is said in a person's words (owner, 2026-12-09,
  of "llama-server was not found: it ships with Pixtorium; for a
  development build, put it in the data folder's llama/ or on PATH":
  "Respect the user's ignorance!").** Every package carries the program
  that runs the built-in model, so a copy without it is damaged. A request
  then ends, and the panel's status reads, "The assistant cannot start: the
  part of Pixtorium that runs it is missing. Install Pixtorium again to put
  it back.", translated; the program's name, folders and the search path
  are not said to a person. Where it was looked for goes to the error
  output, for whoever builds Pixtorium, and `scripts/package.py dev` puts
  the program beside a development build (`target/release/llama`,
  `target/debug/llama`), so `cargo run` has the assistant a package has
  (`a_missing_server_is_said_in_a_persons_words`).

- **AS-141 The built-in model is sent the prompt it was tuned on, read
  ahead (owner, 2026-12-09, of a first answer after 23 s: "very slow").**
  The built-in models were tuned on the short prompt (AS-107, AS-135), yet
  were sent it only with `PROMPT=short` in the settings: without it the 4B
  read the full prompt, 15,164 tokens of its 16,384, 19 s on an Apple M5's
  graphics card before the first answer, leaving 1,200 tokens for the
  conversation, without the view of the picture it was tuned to get
  (AS-132), on every system. Now a request the built-in model answers is
  what the model was tuned on and judged with, whatever the setting, also
  where Automatic chose it: the short prompt and its tools as
  `--assistant-prompt` prints them (6,315 tokens) and the view of the
  picture. It is decided in the one place every request passes, from the
  model that answers, so no caller and no system differs; an earlier
  built-in model (AS-103) and every other provider follow the setting as
  before. The reading of AS-128 is made ahead on the same
  terms: at the start where the built-in model is chosen, or Automatic
  finds no Ollama model for it, and when the model's download finishes, so
  the first question does not wait for it
  (`a_tuned_model_gets_what_it_was_tuned_on_without_a_setting`,
  `a_tuned_model_is_sent_the_short_prompt`,
  `the_reading_is_made_ahead_for_the_built_in_model`).

- **AS-142 The welcome says which model does the most (owner, 2026-12-09,
  after "add a boat to the lake" given to the built-in model applied Water
  instead: "When onboarding, we should be very precise that having a key
  to a frontier model works the best").** The welcome's assistant page
  says, before anything is chosen: "The assistant works best with a
  frontier model and your own key (Anthropic, OpenAI or Google): it
  understands the most requests, including adding or changing things in a
  picture, and makes the fewest mistakes." On a computer it adds what the
  built-in model is: "The built-in model is private, free and works
  offline. It does everyday edits well, but can misunderstand less common
  requests, such as adding something to a picture." (the welcome's test,
  step 2).

- **AS-144 The picture model's problems in a person's words (owner,
  2026-12-10: "Fix picture generator message").** When the built-in
  picture model cannot make a picture, the person reads what happened and
  what to do, never a program's name, a folder or a file: "The built-in
  picture model is not downloaded yet: download it under Pictures in the
  Assistant panel."; "Pictures cannot be made on this computer: the part of
  Pixtorium that makes them is missing. Install Pixtorium again to put it
  back."; "Pictures cannot be made on this computer: this system cannot run
  the part of Pixtorium that makes them. Google Gemini or OpenAI with your
  key (Pictures in the Assistant panel) work on any computer."; and, when
  it fails to start, "The picture model could not be started. Try again; if
  it happens again, restart Pixtorium." What a developer needs (the
  program's path, its exit, its log) goes to the error output. With the
  built-in model chosen and not downloaded, Generative fill, Generative
  expand and New from a description open their window with the model's
  download in it (its size, a Download button, then its progress), and
  Generate waits for it, instead of a status line sending the person to the
  Assistant panel. On the desktop, the sentence for no picture model names
  the built-in one first. Tested in
  `the_picture_models_problems_are_said_in_a_persons_words` and
  `generative_fill_offers_the_built_in_models_download`.

- **AS-143 A hosted model reads the full prompt once (owner, 2026-12-09:
  "for the frontier model we should send a long prompt, I suppose, and
  ensure caching").** A hosted model is sent the full prompt (about 15,000
  tokens with its tools) unless `PROMPT=short` is set (AS-107, AS-141), and
  the prompt holds nothing that changes between requests: the picture's
  state and the person's words come after it. Anthropic keeps what it read
  only up to a marked block, so a request to it marks two: the end of the
  tools and the system prompt, the same for every request while the
  settings stay, and the end of the conversation so far, which each later
  request of the conversation starts with (five minutes, renewed at each
  use). The providers reached by OpenAI's protocol (OpenAI, Google Gemini,
  DeepSeek and the others) keep the start of a prompt on their own, with
  nothing to send; a model of Anthropic's reached through OpenRouter is
  not marked (`anthropic_groups_blocks_by_role`).
- **AS-146 Adding, replacing or changing a thing, with the built-in
  model (2026-12-09, owner).** "Add a boat to the lake" and "use
  generative AI to add a boat to the lake" were answered by the built-in
  model with apply {operation: water} and "Nothing was changed": the short
  prompt (AS-107) had no recipe for adding a thing and no training dialog
  called `generate`. The short prompt gets one recipe line: add, replace
  or change a thing by selecting where (by words in English, or a
  rectangle) and then generate {prompt} in English, saying what should be
  there and how it fits the light, colors and perspective, never an effect
  in its place; a sky in a named style (sunset, dusk, overcast, dramatic)
  stays apply replace_sky; words on the picture stay layer {action:
  add_text}; when generate refuses, the answer says what it said. Both
  built-in models are tuned again on dialogs that do this in the nine
  languages (the request's language in the reply), on the same requests
  with no picture model (generate refuses with how to set one up, AS-31),
  and on requests that only sound alike and stay ordinary edits (a white
  border, a soft glow, film grain, a vignette, a line of text, removing a
  thing, a sunset sky). The prompt and the models change together.
  - **A refused generate is shown.** With no picture model (or in a
    lesson) a generate call is listed in the transcript as made, with its
    refusal as the result, like any other refused call.
  - **Benchmark.** `scripts/assistant_bench.py` has three adding cases
    (generate called, no effect applied in its place; with no picture
    model the refused call counts) and five that must stay ordinary edits
    (glow, grain, vignette, a text layer, replace_sky) with no generate.
  - **Tests.** Unit: the short prompt has the recipe line; a refused
    generate is in the transcript and its result is how to set up a
    picture model.
  - **Measured (2026-12-11).** On the benchmark, 15 runs a case, the 4B
    went from 544 to 560 of 600 (words as a text layer 4 to 15) and the 2B
    from 485 to 561 (each adding case 0 to 15, words 0 to 14), with no
    case worse beyond chance; on the held-out tasks the 4B passed 1,920 of
    2,097 (1,940 before, not a significant change) and the 2B 1,815
    (1,811).

- **AS-147 A newer version of a built-in model reaches those who have the
  earlier one (2026-12-11, owner).** A model was taken as downloaded when
  a file of its name was there, so a new version under the same name
  never reached a computer that had the first. Each version's own file has
  its own name (with its date); the picture part, unchanged between
  versions, keeps its name and is shared. An earlier version is an earlier
  model (AS-103) that keeps the model's name and, tuned on the short
  prompt, is sent it (AS-141). Where it is the one here, it runs (an
  earlier version of the model wanted before any other earlier model), and
  the panel says under its state "A newer {name} is ready (about {gb}
  GB): it answers better. Until it is downloaded, the one you have runs;
  then the earlier one is removed." with the Download button. When a
  built-in model's download ends, the earlier files go, but not a file a
  built-in model uses; the space the models take counts a shared file once
  (`an_earlier_version_runs_until_the_new_one_is_here`,
  `a_tuned_model_is_sent_the_short_prompt`,
  `removing_removes_every_built_in_model`,
  `an_earlier_built_in_model_is_offered_its_replacement`).

- **AS-148 The browser tells someone with no key about the desktop app
  (2026-12-29, owner: "we need to add that", after a visitor from the
  home page met only "paste a key").** The built-in model is the desktop
  app's; the browser's Assistant panel asked for a key and did not say
  there is a way without one. While a provider that needs a key is chosen
  and no key is entered, the panel says under the line on where it runs
  "No key? The desktop app has a built-in assistant that needs none: it
  downloads once, then works offline." with the link "Get the desktop
  app" to the download page. With a key, or a server on the person's own
  computer chosen, the line is gone
  (`the_browser_tells_someone_with_no_key_about_the_desktop_app`).

- **AS-149 The first download is one offer, with its whole size, and says
  it then works without internet (2026-12-29, owner: "we need to fix the
  assistant model download UX", after a first-time user downloaded 1 GB
  and was then asked for 1.6 GB more, and had to ask whether it would work
  without a connection).** On a computer with neither, the built-in model
  and the finding models (AS-100) were two offers with two buttons and two
  sizes. Where the built-in model is offered (in the panel, and under a
  question that waits for it, AS-139) and finding models are missing, the
  offer is one: "{model} runs on this computer: private, free, no account,
  and without internet once it is here. It needs a one-time download of
  about {gb} GB in all: the assistant, and the models that find things in
  a picture." with the sum of both, to one decimal. Its Download fetches
  both under one progress bar, and the finding models' own offer is not
  shown beside it. With the finding models here already, the offer says
  the model's size alone. Before the download, the disk the models are
  kept on is asked what is free: short of the download and 0.3 GB to
  spare, the panel says "This needs about {need} GB of disk space, and
  {free} GB is free here. Free some space, then download." and Download
  waits; it is looked at again every few seconds. Where the system does
  not say what is free, the download is not held back
  (`the_offer_says_the_whole_download_and_that_it_works_offline`,
  `a_full_disk_is_said_before_the_download`,
  `the_disk_says_what_is_free`,
  `asking_without_the_built_in_model_offers_its_download`).

- **AS-133 The editor measures the picture for questions about it
  (2026-11-24, owner: "I like your suggestion", on the condition that it
  does not get in the way of commands).** Seeing a small view, the tuned
  model learned what is in a picture (a cat, sky, black and white: 58 to 80
  % of the fine pictures left alone) but not its quality (too dark, too
  bright, a cast, grain, a tilt: 0 to 4 %, c4v). So the editor measures and
  says it, in the notes of every request, after the state: the average
  brightness and where the brightest tenth begins (a darkened photo has
  nothing bright), the share blown out and black, the color of the
  brightest parts (a cast shows in what should be near white), how much
  color there is, the noise (on a full-resolution square at the center) and
  the tilt of the long straight lines (as Straighten finds it), each with
  what is usual for a photograph beside it. They are measurements, not
  verdicts: the line and both prompts say that a request to change
  something is done as asked, whatever it says, and that the line answers
  questions (is it too dark, whether it is tilted). `image_info` returns
  the numbers as `measured`. Calibrated on the sight pictures (2026-11-24):
  the brightest tenth begins at 36 to 55 % on pictures darkened 1.7 stops,
  61 to 93 % on the originals; 8 to 38 % blown out at 1.5 stops brighter, 0
  to 4 % on the originals; noise 15 to 18 with grain added, 1 to 7 without;
  the brightest parts' warmth -63 to -26 with a blue cast, 13 to 46 with a
  yellow one, -29 to 7 on the originals (a large blue sky reads cool).
  Verdicts, not numbers (2026-11-25, owner: "go ahead"): on questions
  people ask ("is this photo too dark?", "fix what's wrong") the built-in
  model read the numbers wrongly ("28 % average, not too dark" on a
  picture darkened 1.7 stops; 59 % of questions right, c4v), while the same
  numbers with fixed limits were right on every picture for exposure and
  noise and on 21 of 24 for a cast. So the line gives the editor's
  verdict, one phrase each: exposure fine, underexposed (the brightest
  tenth begins under 60 %) or overexposed (over 5 % blown out); color
  natural, black and white (colorfulness under 4), or a blue,
  yellow-orange, green or magenta cast (the brightest parts beyond 20
  either way); noise clean, a little grain (over 8) or noisy (over 12).
  The model answers questions from it and, asked to fix what is wrong,
  fixes what it names. A question is answered in words with an offer to fix,
  and nothing is changed until the person asks (with the verdicts alone, 50
  of 468 questions were answered by making the fix, 2026-11-25).
  One judge (2026-11-25, owner: "we do have some adaptive tools
  already"): the line is the editor's own suggestions, the ones its
  suggestion buttons show, so the buttons and the model never disagree. It
  names each problem found with the call that fixes it (too dark: light
  with its exposure; a color cast: white_balance auto; overexposed: light
  highlights; grain: reduce_noise edge_preserving), says which problems
  were not found, and lists the other improvements (contrast, more color,
  Make it better). The suggestions judge a cast by the color of the
  brightest tenth below blown out (beyond 20 % either way), not by the
  estimated light, which a large blue sky or skin moves: 10 of 12 fine
  sight pictures left alone, against 6 of 12. They brighten also when the
  brightest tenth begins under 60 %, and suggest Reduce noise over 12
  levels of noise, measured on a full-resolution square at the center. The tilt is not in the line: the detector finds
  leaning lines in level pictures too. `image_info` keeps the numbers.

- **AS-134 Each change's reply says what the editor finds in the result
  (2026-11-26, owner: "we should generate the returns in the API, this
  will let a model self correct").** The editor looks at the picture
  before and after every `apply`, with the same suggestions as AS-133, and
  the reply adds "The editor looked at the result:" with the problems the
  operation fixed, the ones still found and the ones it made (each left one
  with the call that fixes it), or "nothing wrong found". The model reports
  what it changed from this rather than from what it meant to do, fixes
  what its own fix left or made, and keeps a change the person asked for
  even when the result is listed (a picture darkened on request is then
  "too dark"). Before, the model learned of the result only with the next
  request, and said "I reduced the noise" with no call. Following the call
  it names ends the problem: Brighten's amount brings both the average to
  mid gray and the brightest tenth past 60 % in one step (up to 1.5
  stops), without pulling the highlights down when nothing is bright;
  sized by the average alone it stayed at 0.3 and the picture stayed too
  dark step after step.

- **AS-132 The built-in model sees the picture with the request
  (2026-11-23, owner: "a must have change").** With the short prompt (the
  built-in model), every request comes with a small view of the current
  picture, 384 pixels on its longest side, after the request's words and
  the editor's notes. The model decides from it whether the picture needs
  what was asked ("if it is too dark, fix it; if not, leave it"), and the
  short prompt says so; it is not to call `view_image` first for a plain
  adjustment. Without it the built-in model never looked: on the sight
  tasks (pictures made too dark, too bright, tilted, with a color cast or
  grain, black-and-white photos, skies, cats) it opened the picture in 3
  of 564 runs and made the change whatever the picture was (2026-11-23,
  c4p: 259 of 312 changes made, 9 of 252 pictures left alone, with eyes as
  without). A model served without eyes refuses the picture and is told it
  in words (AS-101). A hosted model (the full prompt) is not sent the
  picture with every request; it looks when it needs to, as before.
  Seeing the problem is no reason to fix it unasked: a question or a
  request for advice is still answered in words, with the offer (AS-55,
  AS-124); the prompt says so. (2026-11-23: with the view, c4p edited 69 of
  162 held-out advice questions, "why do the buildings lean?" straightened.)

- **AS-131 Help looks up the person's words too (2026-11-23).** A small
  model often looks up a vague word ("mask", "light", "paste") for what
  the person named ("a clipping mask", "dodge and burn", "a new image from
  the clipboard"), and the help finds that word, not the thing (c4p: 36
  of its 261 how-to answers missed the thing, every one after a `help`
  call; deepseek-flash looked up the exact name and missed 11). So `help`
  takes the person's own words as `request`, which the assistant fills
  in (the model is not shown it), and gives the matches of both in turn:
  the first of the model's, the first of the person's, the second of
  each, every entry once, up to five. A menu command that is a choice of
  an operation (Smart tune's "Inside flash") is shown in the person's
  language as the choice is ("Flash en intérieur"), not in English.

- **AS-130 The editor tells a polite request from a how-to question
  (2026-11-22).** The prompt's rule (AS-129) did not change what a tuned
  model does, nor did 520 training dialogs of polite requests made (c4p:
  it still looked up 17 of 191 held-out requests, c4h 11, c4d 6). So the
  editor says it, as it does for an unknown argument (AS-108): a request
  with a polite form in any of the nine languages ("could you", "is it
  possible", "would you mind", "please"; "podría", "pourriez-vous",
  "könnten Sie", "potrebbe", "можно ли", "هل يمكنك", "能否", "していただけ"…)
  and no word asking how ("how", "where", "what does"; "cómo", "comment",
  "wie", "как", "كيف", "怎么", "どうやって"…) is a polite request. Then:
  1. A `help` call for it is answered as usual, with a line added: the
     person asked for the change; make it now with that operation and say
     what was done.
  2. It is not a question (AS-55): an edit for it is not refused. ("Is it
     possible to make it warmer?" began like a question, "is it", and its
     edit was refused.)
  3. An answer to it that changed nothing ("yes, that is possible: raise
     the warmth") is sent back once, as AS-114 sends back a wrong claim:
     the person asked for the change; make it now. A folder job or a save that wrote
     its files did the work and is not sent back, though no open picture
     changed (2026-11-29: "…に保存してください" after a convert_folder that
     wrote three copies was told nothing had changed). (2026-11-23, c4p with
     1 and 2: 24 of the held-out polite requests still ended in words,
     most without calling anything.)

- **AS-129 A polite request is a request (2026-11-22).** "Could you
  straighten the horizon?", "is it possible to make it warmer?", "can you
  add a white border?", in any language, ask for the change: the assistant
  makes it, as AS-55 already lets it ("can you make it brighter?" is a
  request). Only a question about using Pixtorium ("how do I…", "where
  is…", "what does … do") goes to `help` (AS-124). Both prompts say so. A
  model tuned with the help dialogs answered such polite requests with
  the menu path instead (2026-11-22, c4h: 32 of its 90 failures on the
  held-out requests, nearly all the polite variant).

- **AS-126 Help answers in the language the person wrote in (2026-11-22).**
  When the assistant calls `help` without `lang`, the app gives it the
  language of the person's request, found from the request's own words:
  its script (Arabic; Cyrillic for Russian; kana for Japanese; Chinese
  characters without kana for Chinese) and, in Latin script, the common
  short words and accents of English, Spanish, French, German and
  Italian. When the request's language cannot be told, the interface's
  language is used, as before. A small model often leaves `lang` out
  (2026-11-22: about half of the how-to answers to questions in other
  languages gave the English menu path); the answer is then in the
  wrong language although the person's language is in the request.
  A `lang` the caller gives is kept.

- **AS-125 (withdrawn 2026-11-22).** A shorter prompt without the
  operations' descriptions, for a tuned model, lost 14 points on the
  held-out requests (73.5 % against 87.8 %); its one gain, a shorter wait
  before the first answer on a computer without a graphics card, is had
  by reading the prompt ahead of time instead (AS-127).

- **AS-119 A folder's reply says what was made (2026-11-21).** `macro
  batch` answers with the settings the copies were made with, not only
  their number: the format, the size (the long side in pixels, the target
  it was fitted to, or the size kept), the white background, what was done
  to each picture (the operation, macro or steps) and the metadata left
  out: "Converted 3 pictures. Made as: JPG, long side 800 px, black and
  white. Written to …". A setting the caller did not mean is then in the reply
  it reads, as AS-53 does for an edit that changed nothing.
