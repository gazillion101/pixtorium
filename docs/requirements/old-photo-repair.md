# Repair an old photo: the damage only

Status: **PROPOSED** (owner, 2026-11-29: "I could see a detector and then a
generative fill", "yes please"). Nothing here is built; issue #531.

## Why

People restoring old family photos ask, often in these words, for the
damage to be removed and the faces left alone: "fix the damage ... don't
change face", "No AI face editing". The AI restorers they use regenerate the
whole picture, so faces come out as "different people", and the damage
that annoys most is often left (the owner's own experience, 2026-11-29, and
the demand check of the same date: the "Pixtorium gap research" document,
scenario 9). No consumer tool found shows the damage it will fix or keeps
everything outside it untouched. Pixtorium does exactly that: it finds the
damage, shows it, and changes nothing else.

## The rules

- **OP-1 Only the damage changes (PROPOSED).** Restore › Repair old photo
  (and the assistant's `repair_old_photo`, OP-8) changes pixels only inside
  the damage mask (OP-2, as the person left it in OP-3). Every pixel outside
  it stays as the photo had it, bit for bit, at every strength and on every route
  (OP-4). Faces, the grain and the tone of the undamaged photo are not
  touched: no face restoration, no sharpening, no color change, no
  enlarging. Colorize, denoise and the rest stay separate commands.
- **OP-2 The editor finds the damage (PROPOSED).** An on-device detector
  marks scratches, dust and spots, cracks and creases, stains and water
  marks, tears, and missing corners and edges, each as a kind, on the
  photo at its full size (tiled when it is large). The mask is widened a
  little so a fill blends into sound picture. A photo with no damage
  found says so and changes nothing. The detector is chosen by OP-9.
- **OP-3 The person sees the mask and corrects it before anything changes
  (PROPOSED).** The found damage is shown over the photo, colored by kind,
  with its count and share of the picture ("214 spots and scratches, 2
  tears: 3 % of the photo"). Brushes add to it and take from it (the
  selection brush, with the mask as a selection), and a kind can be left
  out ("not the stains"). Repair runs on the mask as it stands. A missed
  artifact is fixed by one stroke, not by a new attempt.
- **OP-4 Small damage is filled by the inpainting model; large damage by
  the picture generator (PROPOSED).** Each connected part of the mask is
  filled by its size: thin scratches, dust and spots (up to about 24
  pixels across at the photo's size, a constant tuned on the test set) by
  the inpainting model already shipped (LaMa, as Remove object, I-1 to
  I-6); tears, missing corners and large stains by the picture generator
  (FLUX.2 klein through #660, AS-30's masked placing), told it is filling
  part of an old photograph, matching the paper, tone and grain around
  it. The generator makes three versions of each large part, and the
  person picks one (the first is kept when nobody picks, as in the
  assistant's route). Without the generator (not downloaded, or not
  wanted), large parts are filled by the inpainting model too, and the
  reply says they may look smooth. Each part's fill is placed through its
  own mask, so OP-1 holds whichever model filled it.
- **OP-5 The fill matches the photo (PROPOSED).** The filled pixels take on
  the photo's own grain (measured on the sound picture around them: its
  size and amount, in the film grain operation's terms) and its softness,
  so a patch is not cleaner or sharper than the print around it; and, on a
  monochrome or toned print, its hue. This runs only inside the mask.
- **OP-6 A fill over a face is marked (PROPOSED).** Where the mask crosses a
  face (found by the face finder), the fill makes up what was there. Those
  parts are outlined after the repair, and the reply says "the damage
  covered part of a face (left eye): that part is a fill, not what
  was there". It is never sharpened into a face of the model's own.
- **OP-7 One step, layered (PROPOSED).** The repair is one history step and
  lands as a new pixel layer above the photo, holding only the filled
  pixels (transparent elsewhere), named "Repair". The photo stays
  underneath, unchanged; hiding the layer shows it, and a mask on it takes
  any fill back.
- **OP-8 The assistant does it the same way (PROPOSED).** "Repair this old
  photo", "remove the scratches", "fix the tear" call `repair_old_photo`
  (detect, then fill by OP-4, then OP-5 and OP-6); `kinds` limits the
  kinds, and `detect_only: true` returns the mask and its counts for the
  person to correct first. The assistant shows the mask before a repair
  whose mask covers more than a tenth of the picture or crosses a face.
  The reply says what was found and filled (counts by kind, how many parts
  went to the generator) and what it did not do (faces not restored).
  Training dialogs come with the next corpus, in all nine languages.
- **OP-9 The detector (PROPOSED).** First choice: the scratch detector of
  Microsoft's Bringing Old Photos Back to Life (MIT code and weights)
  exported to ONNX, if its training data passes ML-7 (to be read and
  recorded in `model-licenses.md`). Measured on the test set (OP-10); if it
  misses tears, stains or creases there, Pixtorium trains its own
  segmenter (a U-Net, `training-data.md` item 7: clean public-domain
  photos with procedural scratches, dust, folds, stains and torn edges,
  under a day a run on the card, at night) and ships that instead, or
  both, one per kind.
- **OP-10 Tests (PROPOSED).** A test set of real damaged scans with hand-
  painted masks (public-domain archive scans; the owner's own family
  photos stay on this computer and are counted, never shipped or named);
  the detector's recall and precision by kind on it, with a floor the gate
  checks; a unit test that no pixel outside the mask changes (OP-1) on
  each route (inpainting only, generator, no generator); the grain match
  measured (OP-5); the face outline (OP-6); the one step and the layer
  (OP-7); an e2e test of the mask view and its brushes (OP-3).
- **OP-11 Desktop, and where it runs (PROPOSED).** Desktop only (the models
  run on the computer). Without a graphics card, small damage still takes
  seconds; a large part through the generator takes a minute or more, and
  the progress says so. Every text is translated in the same change into
  the eight languages.
