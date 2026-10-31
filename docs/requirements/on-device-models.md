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
  same, so the next click or box answers in a tenth of a second. Of the
  model's three masks the one it rates best is taken; its low-resolution
  mask is enlarged smoothly before it is cut, so its edge is soft over about
  a pixel and has no speckles. A model folder may hold files in a folder of
  their own (SAM 2.1's weights sit beside its graph under their own names).
