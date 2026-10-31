# On-device models

Status: **approved** (owner, 2026-10-31: "all of it also makes sense to
integrate", "scratch the non-commercial stuff"; milestone "On-device
models", #526 to #551). Every model here allows commercial use of its code
and weights; its row is in `model-licenses.md` and its entry in
`assets/licenses/models.json`. Each runs on the computer with ONNX Runtime,
is downloaded once on first use (UX-73, UX-259) and is pinned by commit and
checksum. The web editor does not offer them unless a requirement says so.

## Selecting objects

- **OM-1 SAM 2.1 selects objects** (#526). Object selection, the
  assistant's `select {shape: object}` (AS-11) and agents' selections use
  SAM 2.1 tiny (Meta, Apache-2.0; the ONNX export of onnx-community, about
  155 MB) instead of MobileSAM, which it replaces: on the sample portrait a
  click on the hair with one on the face excluded selects the hair to its
  strands, where MobileSAM took in the headband and rounded the strands
  off, and a click on the face selects the skin, not the whole person. The
  picture is read once (about a second) and kept while its pixels stay the
  same (the last four pictures are kept), so the next click or box answers
  in a tenth of a second. Of the
  model's three masks the one it rates best is taken; its low-resolution
  mask is enlarged smoothly before it is cut, so its edge is soft over about
  a pixel and has no speckles. A model folder may hold files in a folder of
  their own (SAM 2.1's weights sit beside its graph under their own names).

## Selecting by words

- **OM-2 Select › By words…** (#527). A box takes a few words ("the sky",
  "earring", "the person on the left", "all the windows") and selects what
  they name, found by Florence-2 base-ft (Microsoft, MIT; onnx-community's
  ONNX export: the picture reader and the decoder at full precision, the
  two parts between them at 8 bits, about 840 MB, since at 8 bits the
  picture reader found the wrong window and the decoder's captions lost
  detail) and outlined by SAM 2.1 (OM-1) from each box Florence-2 draws.
  Words that name a place among several things (left, right, top, bottom,
  middle, largest, smallest, nearest) are resolved by the editor from the
  boxes, not trusted to the model: "the person on the left" takes the
  leftmost of the people found. Without a word of place ("window", "all
  the windows") every box found is taken.
  When nothing is found the selection stays as it was and the message says
  so: "Nothing found for “…”." The selection is one History step, as
  Select subject is, and combines with the selection as the menu's Shift
  and Alt do (add, subtract). The picture is read once and kept while its
  pixels stay the same; on a laptop the first answer takes a few seconds,
  the next about one. Agents and the assistant: `select {shape: words,
  words: "…"}`; `find {words}` answers with the boxes (labels and
  [x, y, width, height]) without selecting, and `describe {detail:
  brief|detailed|paragraph}` with a caption, so a model on this computer
  can see the picture (#539).

## Person parts

- **OM-3 Select › Person ›** (#540): **Person**, **Hair**, **Skin**, **Face
  skin**, **Body skin**, **Clothes** and **Accessories** (hats, glasses,
  jewelry), each in one click, from MediaPipe's Selfie Multiclass model
  (Google, Apache-2.0, trained on Google's own consented pictures; an ONNX
  conversion pinned by checksum, which on the sample photos gives Google's
  own file's answers within 0.0001; 16 MB). The model sees the picture at
  256 × 256; its answer is enlarged smoothly and its edges follow the
  picture (as Refine edge does, over a radius set by the picture's size),
  so hair keeps its outline. Every person in the picture counts (a group
  photo selects every person's hair); a part that is not there selects
  nothing and says so ("No hair found."). One History step; Shift and Alt
  add and subtract as for the other Select commands. Agents: `select
  {shape: person_part, part: person|hair|skin|face_skin|body_skin|clothes|
  accessories}`. The web editor does not offer it.

## Restoring photos

- **OM-4 Filters › Restore › Colorize (AI)** (#528, `colorize_ai`): puts
  natural color into a black-and-white photo with DDColor tiny (Alibaba
  DAMO, Apache-2.0, trained on ImageNet; Qualcomm AI Hub's ONNX export,
  pinned by version and checksum, 228 MB). The model sees the photo's
  lightness at 256 × 256 and answers with the two color channels of CIELAB;
  they are enlarged to the photo's size, their edges made to follow the
  photo's own (a guided filter with the lightness as the guide, over about
  one model pixel), and put on the photo's own lightness, so its detail and
  tones stay its own (the lightness moves by less than 2.5 of 100). On a
  gray copy of the sample portrait the face comes back warm and the top
  red; on the mountain lake the sky comes back blue. **Strength** (0 to
  100, default 100) is how far the colors go from the photo's own to the
  model's (0 leaves the photo alone without running the model; less keeps
  more of a color photo's colors); **Vividness** (0 to 200, default 100)
  scales the model's colors. A selection is colored alone, the model seeing
  the whole photo. No live preview (it runs on Apply, as Denoise does);
  about a second on a laptop. One History step. The web editor does not
  offer it. Found by search with "colorize", "black and white", "old
  photo".

