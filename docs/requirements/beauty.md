# Beauty: portrait retouch that finds the face

Status: **approved** (issue #525; owner, 2026-10-31: "start on #525", in
Filters › Face & skin). Skin makeup, Whiten teeth and Brighten eyes stay as
they are; the two operations here find each face themselves.

## Finding faces

- **BE-1 Faces are found on the device.** Two small models, downloaded once
  together like the other models (UX-73, UX-259) as **Face finder** (about
  5 MB), both Google's MediaPipe Face Landmarker (Apache-2.0, trained on
  Google's own pictures; ONNX conversions of its two parts, pinned by
  commit and checksum, whose answers match Google's own files within
  0.0003): BlazeFace (the short-range detector) finds each face and its
  eyes, and the face landmark model places 478 points on it: the face's
  outline, brows, eyes and irises, nose and lips. BlazeFace sees 128 × 128
  squares, so it looks at the whole picture and at tiles of it, half the
  side each time down to 160 pixels, overlapping by half, and a face seen
  twice counts once: the campfire sample's three faces of 40 pixels or
  more are found (YuNet, used until 2026-10-31 and dropped because its
  training set WIDER FACE is non-commercial, ML-5, found two). The
  landmark model sees a square crop around the face, turned so the eyes
  are level, and is run three times, each crop made from the last points,
  so a tilted or turned head is fitted closely. Faces narrower than 40
  pixels are left alone, and so is what both models are not sure is a
  face: the landmark model's presence under 0.95, or BlazeFace, looking
  again at a square around the points, under 0.65 (a hand on the sample
  portrait and a shirt on the campfire were taken for faces on small
  tiles). The web editor does not offer it (as Denoise
  (AI), UX-188).
- **BE-2 No face, no change.** When no face is found in the picture, or none
  in the selection, the operation changes nothing, adds no History step and
  says so: "No face found (faces narrower than 40 pixels are not
  retouched)." With several faces, each is retouched alike.
- **BE-3 Found once.** The faces of a picture are found once and kept while
  its pixels stay the same, so moving a slider previews at once.

## Beauty

- **BE-4 Filters › Face & skin › Beauty… (`beauty`).** A portrait retouch in
  one step, each part confined to its region of the face, the regions
  drawn from the points and feathered over a few pixels, so no border
  shows:
  - **Smooth skin** (0 to 100, 50): the skin (inside the face's outline,
    without the brows, eyes and lips, and only where the color is close to
    the face's own skin, so hair over the forehead and glasses stay) is
    split into its broad tones and its texture at a scale set by the
    face's size; blemishes (small spots darker or redder than the skin
    around them) are taken out of the texture, and the rest of the texture
    is softened, never removed (at 100 a fifth of the finest texture
    stays), so skin keeps its pores and does not look like plastic.
  - **Even tone** (0 to 100, 30): blotches of redness and shadowed patches
    in the broad tones are drawn toward the face's average skin color and
    lightness; the face's shape (its light and shadow at the scale of the
    cheeks and nose) stays.
  - **Brighten eyes** (0 to 100, 30): Brighten eyes (UX-301) inside each
    eye's outline.
  - **Whiten teeth** (0 to 100, 30): Whiten teeth (UX-301) inside the inner
    outline of the lips, so it does nothing when the mouth is closed.
  - **Strength** (0 to 100, 70) scales all four; 0 changes nothing.
- **BE-5 As other operations.** Beauty works on the selection (only the
  part of each face inside it changes), previews live, is one History step
  (not a filter layer, as no operation that runs a model is), and is found by the command search ("beauty",
  "portrait", "skin", "retouch", "face", "smooth", "blemish"). Agents:
  `beauty {strength, smooth_skin, even_tone, brighten_eyes, whiten_teeth}`.

## Reshape face

- **BE-6 Filters › Face & skin › Reshape face… (`reshape_face`).** Moves
  the face's features by small amounts, each slider −50 to 50, 0 to start:
  - **Face width**: the cheeks and jaw move toward (less than 0) or away
    from the line through the nose and chin; at −50 the face is about 8 %
    narrower at the cheeks.
  - **Chin**: the chin moves down (more than 0) or up, by up to 6 % of the
    face's height.
  - **Eye size**: each eye grows or shrinks about its center, by up to 25 %
    at 50.
  - **Nose width**: the nose's sides move in or out, by up to 20 %.
  - **Mouth width**: the corners of the mouth move out or in, by up to 15 %.
  The picture is warped smoothly: each move falls off with distance from
  the feature over about the feature's own size, so the background, hair
  and the edges of the picture stay where they were, and straight lines
  more than a face's width away stay straight. All sliders at 0 change
  nothing.
- **BE-7 As other operations.** As BE-5; found by "reshape", "slim", "face",
  "jaw", "chin", "eyes", "nose", "mouth", "liquify". Agents: `reshape_face
  {face_width, chin, eye_size, nose_width, mouth_width}`.

## Tests

- Unit: on a drawn face (a skin-colored oval with darker eyes, red lips,
  spots and texture, with its points given), Smooth skin takes the spots
  out and lowers the texture's variation by at least half at 100 while
  keeping at least a fifth of it, the background and the eyes stay within
  1 level, Strength 0 or all parts 0 changes nothing; Even tone lowers the
  spread of the skin's hue; Reshape moves the drawn eye's edge by the
  amount asked within a pixel and leaves pixels two face widths away
  unchanged; no faces is the BE-2 message.
- With the models downloaded (`tests/ai_models.rs`): the sample portraits
  each have one face, its eye centers within 3 % of the face's width of
  where they are, and Beauty and Reshape change the face and not the
  background.
- E2E: Filters › Face & skin lists Beauty… and Reshape face…, and each opens
  its panel.
