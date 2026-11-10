# Clean room for the Canon CR3 sensor data (CRX): provenance of the specification

Date: 2026-11-09. Authorized by the owner (Igor Plotnikov).

Two parties, kept apart:

- the **specification writer** (one Claude Code agent, this log) is the only
  party that read a copyleft implementation. It wrote `spec/Crx.agda`, the
  requirement F-6h in `docs/requirements/formats.md`, and this log;
- the **implementer** (a second agent) works from `spec/Crx.agda` and the
  requirement only, and never sees the sources below.

## What the specification writer read

LibRaw (LGPL 2.1 / CDDL), commit `a9a14b1970d188c25dade81f8326ff00a6e33649`
of https://github.com/LibRaw/LibRaw, fetched from raw.githubusercontent.com:

- `src/decoders/crx.cpp` (the CRX decoder);
- `src/metadata/cr3_parser.cpp` (the box walk, the track choice, the image
  header, the areas box);
- `src/metadata/canon.cpp` (where the black and white levels sit in the
  maker note's color data);
- `src/metadata/identify.cpp` (how the picture area is taken from the
  maker note).

No other write-up of the format was read.

## What else was used

- Public sample files from https://raw.pixls.us/data/Canon/ (CC0): EOS R
  (RAW and CRAW), R3, R5 (RAW, CRAW, dual pixel, full-size CRAW), R5 Mark II
  (CRAW), R6, R7, R8, R10, R50, R100, and the PowerShot G7 X Mark III, plus the
  EOS R file already in the scratch folder. Fifteen files in all.
- The Python package `rawpy` 0.28.0 (a binding of LibRaw), run only as a black
  box: it decoded each sample so that the output of the writer's own program
  could be compared sample by sample. Its source was not read beyond the
  files above.
- Throw-away Python scripts in the session's scratch folder (a box walker, a
  header dump and a reference decoder written by the specification writer from
  its own reading of the format). They are not in the repository and are not
  given to the implementer. The reference decoder reproduced every sample of
  the mosaic of the fifteen files exactly. The worked examples in
  `spec/Crx.agda` (line codes, quantization map, geometry, transform, two
  whole-sample examples) take their numbers from it.

## Rules followed

- The specification is written in the writer's own words and structure: it
  follows the data (boxes, tiles, subbands, symbols), not the source's
  organization. No code, comments, identifiers, file layout or control flow of
  the sources were copied or closely paraphrased; no identifier of the sources
  appears in the specification, the requirement or this log (other than the
  names of the files read, given above for provenance).
- Constant tables and numeric parameters are facts of the format and appear
  where needed, each labeled with what it is and how it is used (the run
  tables, the quantization bases, the tile overlap table; the rest are
  field offsets and sentinel values of the headers).
- No Rust or other implementation code was written into the repository; the
  Rust project was not built or run; nothing outside `spec/Crx.agda`,
  `docs/requirements/formats.md` and this file was touched; nothing was
  committed.
- `spec/Crx.agda` was type-checked alone under `--safe` (Agda 2.8.0 with the
  repository's standard library, from `nix develop`, under a memory cap), with
  no holes and no postulates.
- What no sample exercised is marked UNVERIFIED in the specification: coding
  types other than 0, one-plane 8-bit data, rounding bits, adaptive
  quantization indices and indices of 36 or more, wavelet levels 1 and 2,
  multi-tile files of version 0x200 with wavelets, color layouts 1 to 3 in the
  main track, black-level positions for some camera families, odd crop edges.

## The implementer

A second Claude Code agent (2026-11-09), in a separate worktree, was given
only: `spec/Crx.agda`, the requirement text F-6h, five public sample files
(EOS R lossless and lossy, R5 lossless and lossy, R6 lossless) and, for each,
the exact sensor mosaic that a black-box reference reader produced (a
numeric array: no code). It was told not to read or search for any other
implementation or description of the CR3 compression, and not to read the
specification writer's worktree or scratch files. Its decoder
(`src/formats/raw_crx.rs`, `src/formats/crx_codec.rs`) reproduces every
sample of all five reference mosaics exactly; the black levels it reads from
the file's own maker note agree with the reference except that one file's
reference says 510 for all four where the file says 511, 510, 511, 510 (the
decoder follows the file). The fixture `tests/data/crx_small.cr3` is built by
`scripts/make_crx_fixture.py`, an encoder written from the specification.

## Verified on more files (2026-11-10)

Besides the five samples above, the decoder reproduced every sample of the
reference mosaics of seven more public files from the same archive: EOS R7,
EOS R8 (lossless and lossy), EOS R10, EOS R3, EOS R50 (lossy) and PowerShot G7 X
Mark III. Their black levels agree with the reference within 1 level, except
the R50's, which differ by up to 4 of 16383 (the reference may read another
estimate in the maker note); the mosaics themselves are equal. Eight more
files then matched as well: EOS M50 (lossy), EOS M6 Mark II, EOS RP, EOS 850D,
EOS 90D (lossless and lossy), EOS-1D X Mark III (lossy) and PowerShot SX70 HS.
Twenty real files in all, every mosaic equal.

