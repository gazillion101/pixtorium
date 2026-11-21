# Opening and saving files

Status: **in progress** (from the quality review of 2026-10-13, issues
). Unit tests in `src/formats`.

- **F-1 Orientation.** A JPEG, TIFF or WebP whose EXIF orientation
  tag says the camera was turned or flipped opens the right way up, as
  every photo viewer and Photoshop show it: rotated or mirrored by the tag
  on open, so its width and height are those of the upright picture.
  Saving writes the upright pixels (and no orientation tag), so the
  picture looks the same everywhere afterwards.
- **F-2 Formats we cannot open say so.** An AVIF or JPEG XL picture,
  a HEIF picture in a coding that is not read, a PDF or an SVG is
  recognized by its content and the message names it and says what to do,
  instead of "it isn't a picture Pixtorium can read, or it is damaged".
  (HEIC itself opens since F-14, and AVIF on the desktop since F-23.)
- **F-14 HEIC pictures open.** A HEIC or HEIF picture, what an iPhone and
  many phones take (recognized by the file's brands, whatever its name),
  opens as an ordinary picture: its size, its colors (a Display P3 or other
  profile is converted to sRGB as for other formats, F-4), its rotation and
  mirroring, a crop, its transparency if it has any (as the mask), and the
  tiled grids phones write for large photos. It is decoded by a pure-Rust
  decoder bundled in the program (no C library; permissive license), in the
  desktop program and in the browser. Saving writes the formats Pixtorium
  already writes. HEIC is an open-only format, listed in the Open dialog as
  "HEIC (iPhone)". A damaged file says it is a damaged HEIC picture, never
  crashes. Pictures with more than 8 bits per color (the 10-bit HDR HEIF
  modes of some cameras) are not read yet and say so ("HEIC pictures with
  more than 8 bits per color … can't be opened yet"); a 12-megapixel 8-bit
  photo opens in about a third of a second. HEVC, the coding inside, is
  covered by patent pools: the code is free, but a release that decodes
  it is a licensing decision for the owner. Decided by the owner
  (2026-10-19): HEIC stays on, in the desktop program and the
  browser, and a license is taken if sales grow enough to need one. A
  malformed HEIC that reaches one of the decoder's unfinished features
  can stop the browser's page (a panic there cannot be caught); accepted
  as a corner case.
- **F-6 Camera RAW files: DNG opens, the rest say so.** An
  Adobe DNG (a TIFF carrying the DNG version tag, which phones, many
  cameras and Adobe's free DNG Converter write for any camera's RAW) opens
  as a developed picture: the sensor's mosaic is unpacked (uncompressed 2 to
  16 bits, or lossless JPEG, in strips or tiles), a linearization table, if the file has one (Apple's ProRAW stores samples
  that way), expands the stored values, the black level comes off,
  the two missing colors at each pixel are interpolated by the
  Malvar-He-Cutler method (a 5 x 5 filter that uses the pixel's own color too:
  edges and fine detail come out without colored fringes, a smooth picture
  comes back exactly in each of the four Bayer layouts, and the picture's
  edge is mirrored), the file's own white balance and camera matrix (the forward
  matrix if given, else the color matrix; of the two calibrations a camera
  gives, tungsten and daylight, the second, daylight one) turn the camera's colors into sRGB, the
  a pixel with a clipped channel is held to what a white at that level would
  have (the white balance would otherwise make skies and lights magenta; a
  strongly colored pixel that clips loses some color; pixels with nothing
  clipped are untouched), baseline exposure is applied, the default crop (else the active area) is
  taken, and the orientation is turned upright; a linear-raw DNG (3 samples
  per pixel) skips the mosaic step. The result is an ordinary 8-bit sRGB
  picture to edit, as a 16-bit layer (L-110, #304: the sensor's 12 to 16
  bits reach the layer with the tone curve's stretch of the shadows, and
  the 8-bit picture shown is the same as before within a level); saving it
  does not write a DNG. No outside RAW library is used (the available ones
  are copyleft). Not read yet, each with a clear
  message: a DNG whose color filter is not 2 x 2 (X-Trans), one compressed
  as deflate, with lossy JPEG ("DNG files with lossy compression can't be
  opened yet", pointing to lossless compression in Adobe's DNG Converter) or
  with JPEG XL (newer phones), and Canon CR3 (Canon CR2, Nikon NEF, Sony ARW,
  Panasonic RW2, Olympus ORF and Fujifilm RAF open: F-6a to F-6f), which is recognized by content and answers: "Camera RAW
  files can't be opened yet, except DNG, Canon CR2, Nikon NEF, Sony ARW, Fujifilm RAF, Panasonic RW2 and Olympus ORF. Convert it to DNG with Adobe's free
  DNG Converter, or export a JPEG or TIFF from your camera's own software
  (…), then open that." Checked on real files (public-domain samples from raw.pixls.us): an
  Adobe DNG Converter file from a Canon 5D Mark III (lossless JPEG tiles), a
  Google Pixel 4a, and an iPhone 12 Pro ProRAW (big-endian, linear, with a
  linearization table); each opens as a correctly colored, upright photograph.
  A damaged DNG never crashes the program. 16-bit
  editing and a settings sidecar that makes reopening non-destructive come
  later.
- **F-6a Canon CR2 opens (issue #303).** A Canon CR2 file (a TIFF with
  "CR" at byte 8, version 2) opens as a developed picture, by the same steps as
  a DNG (F-6): the mosaic is unpacked from the lossless JPEG of its raw IFD,
  whose samples Canon spreads over vertical slices (the `CR2Slice` tag: slices
  of one width and a last one, each stored top to bottom, one after the other),
  put back in place; the camera's active area (the sensor-info borders of the
  maker note) is kept and the masked border around it gives the black level
  of each of the four mosaic positions; the saturation level is where the
  samples pile up at their top (else the format's top); the picture is
  demosaiced as in F-6 and turned upright by the orientation tag. A CR2 file
  carries no color matrix, and its white balance and calibration differ by
  camera and firmware, so the colors are fitted to the file's own full-size
  JPEG preview (the camera's rendering of the same shot): a 3 x 3 matrix from
  the camera's colors to linear sRGB is found by least squares over the mid-tone
  pixels of both pictures reduced to about 400 pixels across (so a few
  pixels of misregistration do not matter): first only the three white-balance
  gains that, with a typical Canon color matrix after them, come closest to the
  preview, then the matrix itself, held lightly toward that, so a picture with
  little color variety keeps the typical colors; the matrix includes the white
  balance, and the clipping rule of F-6 uses the camera's neutral it implies.
  Where red, green and blue sit in the mosaic is not in the file (it differs by
  camera, and the active area can start on an odd row): green is the diagonal of
  the 2 x 2 cell with the higher levels, red against blue is the one of the two
  that the fit above leaves less over. The result is
  an ordinary 8-bit sRGB picture whose color, brightness and white balance
  follow the camera's own JPEG, with the sensor's detail (no tone curve of
  the camera is applied beyond sRGB). Canon's reduced-size sRAW and mRAW
  files (three-component JPEG) and CR3 answer with a message of their own
  ("Canon sRAW and mRAW files can't be opened yet", "Canon CR3 files can't be
  opened yet"), and any other RAW file with the F-6 message. A damaged file
  never crashes the program. Checked on 19 public-domain samples from
  raw.pixls.us (Canon 1D Mark II, 1Ds Mark III, 5D, 5D Mark II to IV, 5DS,
  6D, 6D Mark II, 7D, 7D Mark II, 20D, 40D, 60D, 70D, 100D, 450D, 650D,
  1100D, EOS M; the reduced-size sRAW and mRAW files of the 5D Mark II and
  80D answer with the message above): the unpacked mosaic equals a reference
  decoder's bit for bit, the black levels agree with it to within a few
  levels, the pattern is found right in every file, and the pictures are close
  to the camera's own JPEG (mean difference 10.6 levels, the camera's tone
  curve being the rest).
- **F-6b Nikon NEF opens (issue #303).** A Nikon NEF file (a TIFF made by
  Nikon with a raw image in a SubIFD, the largest one that has a color filter
  pattern tag) opens by the same steps as F-6a. The mosaic is read as the
  file stores it: packed 12 or 14 bits, most significant bit first (strips
  joined), or, for the mirrorless cameras' files, packed with the low bits
  first and each row padded; or in Nikon's coding, a Huffman code of the
  difference from the sample two columns back (the first two of a row: from
  the row two up), lossless, or lossy through a curve from the maker note
  (with the table change at the row the note gives). The pattern is in the
  file; the black level is the maker note's (stored for 14 bits, scaled to the
  file's); masked columns and rows along the edges, which read the same all
  along, are left out; the colors are fitted to the file's largest JPEG as in
  F-6a, from a typical Nikon matrix. High Efficiency files say "Nikon High
  Efficiency RAW files can't be opened yet". Checked on 11 public-domain
  samples from raw.pixls.us (D3, D40, D90, D700, D800 in 12 and 14 bits,
  compressed, lossless and uncompressed, D850, Z 6): the unpacked mosaic equals
  a reference decoder's bit for bit in every file, and the pictures are close
  to the camera's own JPEG (mean difference 6.5 to 20 levels).
- **F-6c Sony ARW opens (issue #303).** A Sony ARW file (a TIFF made by Sony
  with a raw SubIFD) opens by the same steps. Uncompressed samples are two
  bytes each; the compressed ones are one byte each, in blocks of 16 (11-bit
  largest and smallest value, where they are, and 14 differences of 7 bits),
  through a tone curve. The black level and the curve's corners are in the
  file's SR2 block, which is scrambled with a key stored beside it (a
  missing block gives a 32nd of the range and the usual corners). Lossless
  compressed files and the oldest ARW files say "This kind of Sony RAW file
  can't be opened yet". Checked on 6 samples (A6000, A7 III compressed and
  uncompressed, A7R IV, A1, RX100 III): the mosaic equals a reference decoder's
  bit for bit, black levels included, and the pictures are close to the
  camera's own JPEG (mean difference 6.6 to 19 levels).
- **F-6d Panasonic RW2 opens (issue #303).** A Panasonic RW2 file (a TIFF-like
  file that starts with "IIU") opens by the same steps. Its first IFD gives the
  sensor's size, the borders of the active area, the pattern (1 to 4: RGGB,
  GRBG, GBRG, BGGR), the bit depth, the black level of each color (15 short
  of the real one in the first version) and the version of the mosaic's
  coding; the mosaic runs from the data offset to the end of the file in
  blocks of 16 bytes (read from the most significant bit of the block taken
  as one little-endian number), in pages of 16 KB. Version 4: 14 samples to a
  block, 12 bits, each the previous of its color plus an 8-bit delta scaled by
  a shift read every third sample, the first of each color whole; each page
  is stored with its last 0x2008 bytes first. Version 5: 10 samples of 12
  bits to a block as they are (same pages). Version 6, 14 bits: 11 samples
  to a block, as 14 fields with a scale field before every third sample, the
  sensor's offset of 15 taken off (no page change). The JPEG preview is the
  IFD's. Newer versions (7 and 8: S5, GH6, S5 II) and the 12-bit version 6
  say "This kind of Panasonic RW2 file can't be opened yet". Checked on 15
  public-domain samples from raw.pixls.us (G1, GF1, G3, G7, G9, G90, G95,
  G100, GH4, GH5, GX8, GX9, FZ1000, LX100, LX100 II, TZ200, S1, S1R): the
  mosaic equals a reference decoder's bit for bit in every file, black levels
  included, and the pictures are close to the camera's own JPEG (mean
  difference 4 to 19 levels; the lens corrections the camera applies are
  the rest).
- **F-6e Olympus ORF opens (issue #303).** An Olympus ORF file (starts with
  "IIRO", "IIRS" or "MMOR") opens by the same steps. The first IFD gives the
  size and the data; the samples are Olympus's coding (the data starts 7
  bytes in: each sample is a prediction from the sample two columns back,
  two rows up, or both, plus a difference of a sign and two low bits, a
  unary high part and as many low bits as the running size of the differences
  says), or plain 16-bit when the data is that long. The maker note's image
  processing block gives the black level (the oldest files: a tag of the
  note itself) and the active area; the pattern is found from the picture
  as in F-6a; the colors are fitted to the preview in the note. Other codings
  (some compact cameras, and the oldest files) say "This kind of Olympus ORF
  file can't be opened yet". Checked on 16 samples (E-3, E-30, E-420, E-510,
  E-620, E-M1, E-M5, E-M10, E-M10 III, E-M1 II, E-P5, E-PL1, E-PL5, E-PL7,
  TG-4, XZ-1): the mosaic equals a reference decoder's bit for bit, the
  pattern is right in all, and the pictures are close to the camera's own
  JPEG (mean difference 4 to 23 levels).
- **F-6f Fujifilm RAF opens (issue #303).** A Fujifilm RAF file (starts with
  "FUJIFILMCCD-RAW") opens by the same steps. Its directory (big-endian
  words from byte 84) says where the camera's JPEG, a block of tagged
  records and the sensor data lie; the records give the crop (its origin
  and size) and, for an X-Trans sensor, the 6 x 6 cell of colors (listed
  last position first); the sensor data is a little-endian TIFF whose
  sub-IFD gives the size, the bits, the black levels (their mean is taken)
  and where the samples are: plain 16-bit words, 12-bit samples packed
  two in three bytes, low bits first (the older cameras), 14-bit samples
  packed most significant bit first within little-endian 32-bit words (the
  X-A5 and X-T100), or Fujifilm's compressed data: strips of 768 columns
  coded six rows at a time, each sample as the difference from a
  prediction out of its own color's neighbors in an adaptive code whose
  width follows the running size of the differences; lossless files code
  every difference, lossy ones quantize it by a step set per line of a
  strip (the picture is within that step of the camera's). The white level
  is found from the picture under the bits' maximum; the colors are fitted
  to the camera's JPEG, whose EXIF orientation turns the picture upright.
  On an X-Trans sensor the two missing colors at each pixel are the means
  of their samples among the 8 neighbors (every 3 x 3 of the cell holds all
  three colors), and the color fit takes its blocks in whole cells. Sensor
  data in a form not listed above says "This Fujifilm RAF file stores its
  sensor data in a way that can't be read yet. Set the camera to
  uncompressed RAW, or convert the file to DNG with Adobe's free DNG
  Converter, then open that." Checked on 18 samples (uncompressed X-Trans:
  X-Pro1, X-E1, X-E2, X100S, X-T1, X-T2, X-T3, X-H1, X-S10; uncompressed
  Bayer: FinePix X100, X-A1, GFX 50S, GFX 100; word-packed: X-A5, X-T100;
  lossless compressed: X-H1, X-S10; lossy compressed: X-S10): the mosaic
  equals a reference decoder's bit for bit in all, and the pictures are
  close to the camera's own JPEG (mean difference 6 to 32 levels; the
  camera's own tone curve makes most of it). The compressed decoder's unit
  tests code a picture with an encoder written from the decoder's rules and
  read it back: exactly when lossless, within the step when lossy.
- **F-7 More than 8 bits are kept, up to 16.** Opening a PNG or TIFF with
  16 bits per channel, or a camera RAW file (F-6), gives a 16-bit layer (layers.md L-110): it says
  nothing, edits keep the bits (L-111), and saving as PNG or TIFF writes 16
  bits (L-113); saving as another format writes 8, as before. A file with
  more than 16 bits (floating point) says, in the status bar: "This file has
  32 bits per color channel; Pixtorium keeps 16, so saving reduces it."
  8-bit files say nothing.
- **F-19 An HDR photo with a gain map says what Pixtorium does with it.**
  A phone's HDR photo is an ordinary picture plus a gain map, a second
  small picture that tells an HDR screen how much brighter to show each
  part (Ultra HDR and Adobe gain-map JPEGs, Apple's HDR JPEGs and HEICs,
  ISO 21496-1 in JPEG, HEIC and AVIF). Pixtorium does not read the gain map
  yet (HDR milestone, #519). Opening one shows: "This JPEG (HEIC, AVIF) is
  an HDR photo (it has a gain map, which HDR screens use to show its
  highlights brighter). Pixtorium opens and edits its standard picture;
  saving writes that alone, without the HDR part." Saving writes no gain
  map, so the details kept with the photo (F-13) lose what described one:
  the XMP packet's `hdrgm` properties, its container directory listing a
  second picture, and Apple's `HDRGainMap` properties; the rest of the
  packet stays. A file must never claim a gain map it does not have.
  Checked on Apple's gain-map JPEGs and an ISO 21496-1 HEIC (Google's
  libultrahdr test data) and on synthetic Ultra HDR files.
- **F-20 A gain-map JPEG opens with its HDR light** (#519; owner,
  2026-10-30). An Ultra HDR or Adobe gain-map JPEG (`hdrgm` in the gain
  map's XMP: GainMapMin, GainMapMax, Gamma, OffsetSDR, OffsetHDR, as log2
  where the format says) and an Apple HDR JPEG (`HDRGainMap` headroom) open
  as a float layer (layers.md L-120): the base as it was, and its light the
  full HDR rendition, the gain map stretched over the base (bilinear) and
  applied as the format says (Ultra HDR: (SDR + OffsetSDR) × 2^boost −
  OffsetHDR, the boost between GainMapMin and GainMapMax by the map raised
  to 1/Gamma; Apple: SDR × (1 + (headroom − 1) × gain^2.2)), in the base's
  own color space. Apple's headroom is the one Apple's article on applying
  its gain map gives from the maker note's keys 33 and 48 (2 to the stops of
  its piecewise rule), which is also what Apple's decoder uses where the
  XMP's `HDRGainMapHeadroom` differs or is missing (8 against 4.53 on one
  sample); the XMP's is used only without the maker note. The gain curve
  2.2 is what Apple's decoder (Core Image) was measured to do on Apple's
  files, within 0.0005 stops; the article says Rec. 709, which is 0.1 to 0.2
  stops off those measurements, so Pixtorium matches what Apple's own
  software shows. Among several pictures after the first, the gain map is
  the one marked as such. It says: "This JPEG is an HDR photo: Pixtorium opened it with
  its HDR light, brighter than white where the photo is (Image › Mode › 32
  Bits/Channel), shown at white on this screen. Saving it as JPEG keeps the
  HDR (Ultra HDR)." A gain map that cannot be read (metadata missing or out
  of range, a base that is itself HDR, a damaged map) opens the base alone
  with F-19's note. A HEIC is read by F-22, an AVIF by F-24.
  Checked on Apple's gain-map JPEGs (light up to their headroom) and on
  Pixtorium's own Ultra HDR files.
- **F-22 An iPhone's HDR photo (HEIC with a gain map) opens with its HDR
  light** (#519). A HEIC whose gain map is an auxiliary image of Apple's
  type (`urn:com:apple:photo:2020:aux:hdrgainmap`, what iPhones write)
  opens as F-20 says a gain-map JPEG does: a float layer, the base as it
  was (its Display P3 or other profile handled as F-4 says), and its light
  the full HDR rendition by the same rule as Apple's HDR JPEG (SDR × (1 +
  (headroom − 1) × gain^2.2)), the headroom from the maker note's keys 33
  and 48 in the photo's EXIF block (a photo from an older iOS version has no
  key 48: it counts as 0), the gain map stretched over the base
  (bilinear). A HEIC whose gain map is an ISO 21496-1 `tmap` item (an item
  derived from the base and the gain map, holding the metadata) opens the
  same way by the Ultra HDR rule of F-20 with the metadata's gain minimum
  and maximum, gamma and offsets. Only a single-channel gain map on an SDR
  base is read. The note is F-20's, naming "HEIC". A file with no gain map
  opens as it did; one whose gain map cannot be used (missing headroom,
  more than 8 bits, several channels, another shape than the picture,
  damaged, cut short) opens the base alone with F-19's note, never an
  error. AVIF is F-24's. Checked on synthetic files
  (`scripts/make_hdr_heic.py`: an Apple-style and a `tmap` HEIC with a gain
  map of 0 on one half and 255 on the other) and on a real iPhone 13 Pro
  photo (`tests/data/hdr-iphone13pro.heic`, an MIT-licensed test sample: it
  opens in 32-bit mode with highlights above white). A second real iPhone 13 Pro photo with
  only key 33 in its note (an older iOS) opened as a plain picture until key 48
  counted as 0 when it is missing; it now opens with its light (not kept in
  the repository, 1.3 MB). Gain maps of other iPhones, and a portrait photo's
  rotation, are not checked.
- **F-21 A picture with light is saved as an Ultra HDR JPEG** (#521). Saving
  or exporting a picture that holds light as JPEG (not scaled, sharpened or
  watermarked) writes an Ultra HDR JPEG, which HDR screens and browsers show
  bright and every other reader shows as the picture as seen here: the first
  picture is the picture cut at white, followed by a single-channel gain
  map a quarter of its size each way (each block the average of its pixels'
  log2 gain, from the luminance of the light over that of the picture), its
  XMP giving GainMapMin and GainMapMax (the darkest and brightest gain),
  Gamma 1, offsets 1/64 and HDRCapacityMax, the first picture's XMP the
  container directory that names the gain map and its length, and an MPF
  index of both (checked with an independent reader). The EXIF block and
  the color profile go with the first picture; the rest of the photo's XMP
  packet does not (the packet describes the HDR). A picture whose light is
  nowhere above white is written as an ordinary JPEG. OpenEXR is F-25, AVIF F-26.
- **F-3 An animated GIF, PNG or WebP says so.** Opening a GIF, an
  animated PNG (APNG) or an animated WebP with more than one
  frame shows, in the status bar: "This GIF (or PNG, WebP) is an animation of N frames;
  Pixtorium opens the first one. Saving makes it a still picture, so save
  under another name to keep the animation." (Opening the frames as
  layers is a feature for later.)
- **F-3b A multi-page TIFF says so.** Opening a TIFF with more than one page
  shows: "This TIFF has N pages; Pixtorium opens the first one. Saving makes
  it a single-page file, so save under another name to keep the others."
  (It opened the first page without a word.)
- **F-4 A wide-gamut picture keeps its colors.** (It was: every embedded
  profile became sRGB on open, so an iPhone photo, in Display P3, lost its
  most saturated colors before any edit; #518, owner 2026-10-30: "go for
  it".) A JPEG, PNG, WebP, TIFF or HEIC (a TIFF's profile is read from the
  file itself, since the reader misses one typed UNDEFINED, as Photoshop
  writes it) tagged with an RGB profile built from a matrix and tone curves
  that is not sRGB (Display P3, Adobe RGB, ProPhoto and the like) opens with
  its pixels as stored, and the picture keeps the profile: it is the
  picture's color space.
  - **Editing** works on the numbers in that space, as Photoshop does when
    it keeps an embedded profile; every operation is as before.
  - **On screen** the picture is converted to sRGB for display (colors
    outside sRGB are shown at its edge; showing them on a wide-gamut or
    HDR screen is #522), so it looks as a color-managed viewer shows it:
    the issue's Adobe RGB green (40, 200, 60) is shown as about (0, 201,
    37), and the pixel under the pointer reads (40, 200, 60), its value.
  - **Saving** as JPEG, PNG, WebP or TIFF keeps the numbers and embeds the
    profile, so the file is as it was; OpenRaster keeps it too (in the
    archive, beside the layers, so an unsaved session keeps it). Saving
    as any other format (GIF, BMP, TARGA, Photoshop, Netpbm and the like),
    copying to the clipboard, and what the assistant and the models are
    shown convert to sRGB, as every reader of those takes it.
  - **Image › Color profile** shows the picture's profile (its name from
    the file, or "sRGB") and has **Convert to sRGB**, which converts the
    pixels (all layers, 8 or 16 bits) and drops the profile, as one step of
    History.
  - **Combining pictures:** a picture placed or pasted into another, or a
    layer brought from another, is converted into the receiving picture's
    space; a new picture is sRGB.
  - Colors chosen in the app (the brush's color, fills, text, gradients)
    are numbers in the picture's space, as the eyedropper reads them: in a
    wide-gamut picture the same numbers are a more saturated color (to be
    converted for the eye in a later step).
  - A picture without a profile, in sRGB, or with a profile of another kind
    (lookup tables, gray, CMYK) is sRGB, as before. The live preview on the
    graphics card (UX-319) is for sRGB pictures; a wide-gamut one is
    previewed by the processor.

- **F-5 A Photoshop file's merged image reads in every compression.** The
  merged image may be stored raw, run-length, zip, or zip with prediction,
  in gray, RGB, CMYK, indexed or bitmap, at 1, 8, 16 or 32 bits. With
  prediction, every channel's rows are undone, not only the first channel's
  (found by a test of coverage: green and blue came out as the differences).
  Lab, multichannel and other depths are named as unsupported.

- **F-8 Exporting a copy is not saving.** `save_image` with `quality` or
  `long_side` (File › Export's own settings) writes a copy and says so; the
  picture keeps its name and file, and stays unsaved if it was, so closing it
  still asks. (It used to tie the picture to the small, lossy copy and mark it
  saved: a later Save overwrote the copy, and unsaved edits were forgotten.)

- **F-9 Quality is for JPEG and WebP, and a copy says when it is not used.**
  PNG and TIFF are saved without loss, so `save_image` with `quality` for
  them says "quality applies to JPEG and WebP only" instead of letting a
  caller believe the file got smaller. File › Export shows the slider for
  JPEG and WebP only.
  PNG files are also written with the balanced compression and adaptive
  row filters, about a fifth smaller than before (the sample photo: 1.9 MB,
  not 2.4 MB).

- **F-18 A GIF keeps what is clear.** Saving a picture with transparent areas
  as a GIF keeps them: GIF has one transparent color, so coverage under half
  is clear and the rest is solid (no soft edges). File › Export says
  "transparency kept" for GIF as for PNG, WebP and TIFF. A picture with no
  transparency is saved as before. #509.

- **F-13 A photo's details survive a save.** The EXIF block (camera,
  exposure, date, author, copyright, GPS) and the XMP packet (keywords,
  ratings, edits made elsewhere) of a JPEG, PNG or WebP are read when the
  picture opens and written back when it is saved or exported as JPEG, PNG
  or WebP, as Photoshop does; before, every save silently dropped them.
  Rules: the orientation tag is written as 1, since the pixels are upright
  (F-1); the embedded color profile is not carried over, since the pixels
  are sRGB after F-4; the thumbnail of the picture as it was shot is left
  out (it is a small copy of it, and a crop or a retouch would still show
  in it: #507; the same for the thumbnails an editor stored in the XMP packet), and the dimension tags are the saved picture's size (a resized
  export says its own size); nothing else is added or changed in the details.
  An OpenRaster file, Pixtorium's own layered file, keeps them beside the
  layers as they came (`pixtorium/exif.bin`, `pixtorium/xmp.xml`, which
  other readers pass over), so a photo saved as a project and opened again
  still has them, and a later export writes them out; the session kept for
  a restart keeps them too. A save to TIFF, BMP, GIF, TARGA, PCX or EPS
  does not keep them, and the saved message or `save_image`'s
  result says so when there were any ("Photo details (camera, copyright)
  are not kept in a TIFF file"). File › Export has "Keep photo details"
  (on by default; off strips everything, for a picture shared in public),
  and `save_image` takes `strip_metadata: true` (an .ora file then keeps
  none). A Photoshop file carries none in.

- **F-12 WebP has a quality, and TIFF is compressed.** A WebP
  exported at a quality below 100 (File › Export's slider, `save_image`'s
  `quality`) is lossy: the sample photo at 80 is 0.29 MB where the lossless
  file is 1.5 MB (libwebp makes 0.26 MB at the same setting). At 100, and
  for a plain Save, the file is lossless as before. Transparency is kept
  either way, exactly, and compressed (a 200 × 150 cutout's lossy
  WebP was 31 KB against a 1 KB PNG, its alpha stored raw; it is now under
  1 KB). The "Web, transparent (WebP)" export preset is at 85. The
  encoder is pure Rust, so the browser build has it too. TIFF files are
  written with Deflate compression and the horizontal predictor, about 40 %
  smaller for a photo (they were uncompressed), with and without
  transparency, and read back exactly.

- **F-10 OpenRaster and Photoshop groups are kept (L-100).** A nested
  `<stack>` (a group in a file from Krita or GIMP, or saved by Pixtorium) is
  a group, with its opacity, visibility, blend mode, mask and Pass Through
  (`isolation="auto"`) or Normal (`isolation="isolate"`); its x and y move
  its layers; Pixtorium writes groups the same way (open or closed:
  `pixtorium:expanded`). A Photoshop file's layer groups (its folder
  records) are groups too, open or closed as saved, Pass Through as
  Photoshop's "pass" (in the divider block or the record:
  psd-adjustments.md, P-5). Before, groups were flattened into their layers.

- **F-11 A palette TIFF opens.** An indexed-color TIFF with 8-bit
  indices (a scanner's, a GIS export's, Pillow's `convert('P')`) opens as
  the RGB picture its color map describes, whatever the compression or byte
  order, since the reader decodes the indices as 8-bit gray and the color
  map (tag 320, 16-bit entries, the high byte kept) is applied by us. A
  palette TIFF with 1, 2 or 4-bit indices is still refused with
  "Indexed-color (palette) TIFF files with fewer than 8 bits per pixel
  can't be opened yet. Save the picture as an RGB TIFF or a PNG in the
  program that made it, then open that." instead of the reader's
  "RGBPalette with bits per sample [4] is unsupported".

- **F-15 Netpbm pictures open.** As in Photoshop, PBM, PGM, PPM and
  PNM files open (binary and text forms): color, gray, and black and white
  (1 is black). The Open dialog lists them as "Netpbm (PBM, PGM, PPM)"
  (UX-165). They are not written.

- **F-16 Only ordinary files of a bounded size are read.** Opening (File ›
  Open, a file dropped on the window, a panel's file, an agent's
  `open_image` and preset files) reads only an ordinary file: a folder, a
  device or a pipe is refused ("it is not an ordinary file") without
  reading it, and a file larger than 2 GB is refused by its size before it
  is read, saying how large it is; the reading itself stops at that size
  if the file grows. In the browser the file's size is checked before its
  contents are read. Finding (QA of 0.2.1): `/dev/zero` was read until
  memory ran out.
- **F-17 TARGA files every reader takes.** TARGA files are written
  run-length compressed, 24-bit, top row first, with each packet inside
  its scan line, as the format's specification advises (a packet running
  into the next line is refused by some readers).

- **F-23 AVIF pictures open on the desktop** (#519; owner, 2026-11-02:
  AVIF gain maps are wanted, so the format has to open first). A still AVIF
  (brand `avif`, or `mif1` with an AV1 picture) opens like any picture: its
  coded picture, or the grid of tiles that make one, in 8, 10 or 12 bits
  per color and in 4:4:4, 4:2:2, 4:2:0 or gray, with its transparency when
  it has an alpha plane (an auxiliary picture), turned and mirrored as its
  rotation and mirror properties say and cut as its clean-aperture crop
  says. The colors follow the file's own description (its ICC profile, or
  its color-information box, or when it has neither the AV1 stream's own
  header: the primaries, the transfer curve and the matrix with its range,
  each as the standard defines it, with BT.601 when none is given) and are converted to sRGB as F-4 says for other formats'
  profiles. More than 8 bits per color opens as 16 bits per color (Image ›
  Mode), not cut to 8. An AVIF that is HDR itself (the PQ or HLG transfer) opens as F-27 says; an animated one (brand `avis`) and
  a picture in a coding other than AV1 are not read yet and say so; a damaged file says it is damaged,
  never panics and never uses more memory than F-16 allows. The decoder is
  `rav1d` (BSD-2-Clause, a Rust port of dav1d) built without its assembly
  (no `nasm` needed; 12 megapixels decode in about 0.2 s on four threads);
  its license text ships with the builds. The web build keeps F-2's message
  until the decoder is checked there. Checked on AVIFs made by libaom,
  SVT-AV1 and rav1e through ffmpeg, and by libheif through ImageMagick: 8
  and 10 bits, 4:2:0 and 4:4:4, gray, with and without alpha, a grid, a
  rotated one, one with an ICC profile, and cut-short and damaged files.

- **F-24 An HDR photo in AVIF (a gain map) opens with its HDR light**
  (#519; owner, 2026-11-02). An AVIF whose gain map is an ISO 21496-1 `tmap`
  item (an item derived from the base picture and the gain map picture, the
  metadata as its data; what Android's Ultra HDR and Adobe's tools write)
  opens as F-22 says a HEIC with such an item does: a float layer, the base
  as F-23 opens it, and its light the full HDR rendition by the Ultra HDR
  rule of F-20 with the metadata's gain minimum and maximum, gamma and
  offsets, the gain map stretched over the base (bilinear). The gain map is
  an AV1 picture (one coded picture or a grid, as the base may be) read as
  its luma, 8 bits per sample at most; its own rotation, mirroring and crop
  are applied. Only a single-channel gain map on an 8-bit SDR base is
  read (a base of more than 8 bits opens alone with F-19's note). The
  note is F-20's, naming "AVIF". An AVIF with no gain map opens as it did;
  one whose gain map cannot be used (metadata missing or out of range,
  more than 8 bits, several channels, another shape than the picture,
  damaged, cut short) opens the base alone with F-19's note, never an
  error and never a panic. Desktop only, as F-23. Checked on a synthetic
  file (`scripts/make_hdr_avif.py`: a `tmap` AVIF with a gain map of 0 on
  one half and 255 on the other).

- **F-25 OpenEXR pictures open and save, with their light** (#521; owner,
  2026-11-03). An `.exr` file (RGB or RGBA, half or full floats, any of the
  lossless or lossy compressions the reader supports, the first picture
  layer; scene-linear light with sRGB primaries, as VFX and HDR tools write
  it) opens as a float layer (layers.md L-120): its light as stored, above
  white too, and the 8-bit picture cut at white and sRGB coded as the
  layer's look; a file with an alpha channel opens with its coverage (the
  file holds color multiplied by coverage, the layer color straight).
  Negative and not-a-number samples become 0, infinities the largest
  number. Saving a picture as `.exr` writes its visible result as light,
  half-float RGB (RGBA where anything is transparent, color stored
  multiplied by coverage), lossless (ZIP): a picture with light keeps its
  highlights, another picture is written as the light it shows (the sRGB
  curve undone), and a picture in a wide-gamut profile is converted to sRGB
  first (EXR carries no profile). The reader refuses a picture larger than
  F-16 allows and a damaged file says so; it never panics. Metadata is not
  kept. The same on the web build. Checked on files written by this
  program (a round trip keeps the light exactly), and on files from
  other programs where a license allows a sample in the repository.

- **F-26 A picture is saved as AVIF, with its HDR light as a gain map**
  (#521; owner, 2026-11-03). AVIF is a format to Save as and Export to like
  WebP: a lossy file at a quality (1 to 100, 80 offered; the export panel
  and the batch converter show the same quality control as for JPEG), with
  the picture's transparency where it has some, its EXIF block (camera,
  date, location, as F-13 says; the rest of the details are not kept) unless
  the export leaves the details out, 8 bits per color, sRGB (a picture in a
  wide-gamut profile is converted first, as F-4 says for formats that carry
  no profile). A picture that holds light above white (a 32-bit picture) and
  is not scaled, sharpened or watermarked is saved as an AVIF with a gain
  map, the counterpart of F-21's Ultra HDR JPEG and what F-24 opens: the
  primary picture is the picture as shown (cut at white), and a hidden
  ISO 21496-1 `tmap` item derived from it and a gain map (a single-channel
  AV1 picture a quarter of its size each way, each block the average of its
  pixels' log2 gain, as F-21 computes it) holds the metadata: gain minimum
  and maximum, gamma 1, offsets 1/64, the alternate headroom (the brightest
  gain). An HDR screen or reader that knows gain maps shows the light; every
  other reader shows the picture. A picture whose light is nowhere above
  white is written as an ordinary AVIF. The encoder is `rav1e`
  (BSD-2-Clause, a Rust AV1 encoder, with `ravif` and `avif-serialize`, both
  BSD-3-Clause), built without assembly; its license texts ship with the
  builds. The desktop only, as F-23: the web build neither reads nor writes
  AVIF (its Export offers no AVIF and the encoder is not part of it). The
  Open dialog lists `.avif` and `.exr` files (F-23, F-25). Not written: 12
  bits, an embedded profile, XMP, an animation (10 bits and HDR itself are
  F-28). Checked by reading the
  files back with F-23 and F-24 (a round trip keeps the picture within the
  encoder's tolerance and the highlights of a light picture within a
  stop), with an independent reader where one is at hand, and with damaged
  inputs.

- **F-27 An AVIF that is HDR itself opens with its light** (#562, #519;
  owner, 2026-11-03). An AVIF whose color description (its color-information
  box, or the AV1 stream's own header) gives the PQ (SMPTE ST 2084) or the
  HLG (ARIB STD-B67) transfer, in 10 or 12 bits, opens as a float layer
  (layers.md L-120) as F-25 opens an OpenEXR picture: its light, above white
  too, and the 8-bit picture cut at white and sRGB coded as the layer's look.
  The light is what the screen should show, relative to the HDR reference
  white of 203 nits (ITU-R BT.2408) as 1.0: a PQ signal is taken to nits by
  its curve (10,000 nits is 49 times white); an HLG signal goes through its
  scene curve and the system gamma of 1.2 for a 1000-nit screen. BT.2020 and
  Display P3 primaries become sRGB's; light outside sRGB's gamut becomes 0,
  and light beyond what a half float holds its largest value. The picture's
  matrix and range (BT.2020 non-constant luminance is what HDR AVIFs carry),
  4:2:0, 4:2:2, 4:4:4, a grid, rotation and mirroring, crop and an alpha
  plane are read as for any AVIF (F-23). The note is F-20's, naming "AVIF".
  A flat read (a thumbnail, the batch converter) is the picture cut at white.
  A damaged or cut-short file says so; it never panics. Desktop only, as F-23.
  Checked on synthetic files (`scripts/make_avif_hdr_samples.py`: PQ and HLG
  with 203 and 1000 nits, whose light must come out as 1.0 and 4.93) and on
  the curves at their known points; not yet on files from a camera or an
  editor (#562).

- **F-28 AVIF at 10 bits, and AVIF that is HDR itself** (#562; owner,
  2026-11-03: go ahead). Two more ways to write AVIF, on the desktop.
  **A 16-bit picture** with nothing transparent in it, saved or exported as
  AVIF, is written at 10 bits (not cut to 8): sRGB colors on the BT.709
  matrix, studio range, 4:2:0, the quality as F-26 says, the photo's EXIF
  block with it (a picture with transparency keeps F-26's 8 bits and its
  alpha plane). **A picture with light** can be exported as **AVIF, HDR (10
  bits)**, a choice of Export's format list that is offered only when the
  picture holds light (the Open and Save dialogs, which choose by the
  extension, still write F-26's AVIF with a gain map): its light (1.0 the
  reference white of 203 nits, in sRGB primaries) is taken to BT.2020
  primaries and to the PQ curve (10,000 nits at most, held there), written
  as 10 bits, studio range, 4:2:0 on the BT.2020 non-constant-luminance
  matrix, the color description in the file's color-information box and in
  the AV1 stream's header, so a reader that knows HDR shows it bright and
  F-27 opens it again with its light (a round trip keeps 1.0 and 4.9 within
  a tenth, and a saturated color keeps its hue within the encoder's
  tolerance). Transparent parts are over white (a picture's coverage is not
  written); an export that is scaled, sharpened or watermarked has no light
  to hold and is the ordinary AVIF of F-26. Every viewer that does not know
  HDR shows an HDR AVIF as the browsers tone map it, which F-26's gain-map
  file avoids: that is why the gain-map file stays the default. The encoder
  is `rav1e` used directly (BSD-2-Clause). The web build has neither.
  Checked by reading the files back with F-23 and F-27 (light, hue, 10 bits,
  16-bit values within 3 percent of the range), the export choice by an
  end-to-end test, and not yet with an independent reader or a browser
  (#562).

- **F-29 AVIF in the browser editor** (#562). The browser editor opens and
  saves AVIF. *Opening:* the desktop decoder (rav1d) does not build for
  WebAssembly (threads and C types), so the browser's own decoder reads the
  file (an `ImageBitmap` drawn on a canvas) and the picture goes on as a PNG
  with its transparency: 8-bit sRGB, so an HDR AVIF opens there as its ordinary
  picture, and a browser that cannot read AVIF leaves F-2's message. *Saving:*
  File › Export offers AVIF (and AVIF, HDR for a picture that holds light) as on
  the desktop, made by the same encoder (rav1e through ravif) on one thread, at
  a faster setting than the desktop's. It runs in the Web Worker, so the page
  keeps drawing, and the file is downloaded when it is ready; the file size is
  not worked out in advance for AVIF there (each estimate would be a full
  encode); a second export waits for the first. *Checked* on the browser
  (headless Chrome: an AVIF opens, with and without transparency, and an export
  is an AVIF of the picture's size) and on 15 AVIFs from libavif's own test set,
  made by other writers: an HDR rendition in each of the PQ, HLG, Rec.2020 and
  P3 forms, HDR bases with a gain map, a grid of five tiles, a rotated one with
  transparency, one at 12 bits, and one with an ICC profile, EXIF and XMP all
  open. *Not read, said so:* an animated AVIF, and a gain map of three channels
  on an SDR base (the photo opens as SDR with the note of F-19; reading it was
  tried and could not be checked against a reference, so it is left).

- **F-6g Canon CR3 opens from the camera's own JPEG (#303).** The fallback
  for a CR3 (an ISO file of brand `crx `) whose sensor data the reader of
  F-6h refuses. Every CR3 also holds the camera's JPEG of the shot: the
  full-size one on the newer bodies (6720 × 4480 on the EOS R), a
  1620 × 1080 preview and a thumbnail on all. The picture then opens from the
  biggest JPEG in the file, at 8 bits as the camera processed it (not
  developed from the sensor), and says so: "This Canon CR3 file is shown as
  the camera's own JPEG (6720 × 4480, 8 bits, as the camera processed it);
  its sensor data could not be read." A file that opens from the sensor data
  (F-6h) gets no such note. A CR3 with no JPEG in it and sensor data that is
  refused keeps the refusal (F-6).

- **F-6h Canon CR3 opens from the sensor data (#303).** A CR3 opens like the
  other RAW readers do: the picture is the sensor's own mosaic (the four
  color samples of every 2 × 2 cell, at the bit depth of the camera, 14 bits
  on the cameras seen), with the black level and the picture area the file
  gives, and the camera's JPEG is no longer the picture. Both kinds of CR3
  open: the lossless one ("RAW") and the smaller, lossy one ("CRAW"); a file
  with several tiles opens as one picture; a dual pixel file opens as its
  main image. The note of F-6g goes away for a file that opens this way. What
  the reader does not understand it refuses, saying so, and then F-6g applies
  (the camera's JPEG, with its note): a file of a kind not covered by the
  specification (spec/Crx.agda), a header or a bit stream that is not what
  that specification says, data that ends early. It never guesses a
  picture. The format is stated in spec/Crx.agda; the decoder is written from
  that specification alone (docs/clean-room-crx.md).

- **F-2a HEIC opens in the browser too (#625).** The web editor reads an
  iPhone's HEIC as the desktop does (the same decoder): an 8-bit photo opens
  at its size, an HDR one with its light (UX notes in F-4), and a 10-bit one
  says it cannot be opened yet and opens nothing. The browser smoke test
  drops a HEIC file on the page (a file in a DataTransfer) and checks both.

- **F-30 SVG drawings and PDF pages open as pictures (#651).** An SVG file
  and a PDF, recognized by their content (F-2 said they could not be opened),
  open as ordinary pictures of pixels, in the desktop program and in the
  browser. An SVG is drawn with its longer side 2000 pixels (a drawing has
  no pixels of its own), with its clear areas as coverage and the colors,
  gradients, paths and text it says (the program's own font where the
  computer has none); scripts and animation are left out. A PDF opens its first
  page on white at 150 dots per inch, at most 4000 pixels on the longer side;
  a PDF of several pages opens every page, each as its own picture (the first
  twenty, "name (page 2)" and so on, page 1 left in view, #653), in the window and
  in the browser; the tool `open_image` takes `page` and `long_side` (which also
  give an SVG another size) and opens one page; an encrypted or damaged PDF, and a damaged SVG, say what is
  wrong in words. A note on opening says the file became a picture and to
  keep the file, since saving writes pixels. Both are listed in the Open
  dialog ("SVG drawing", "PDF document (first page)"). The drawing is done by
  pure-Rust crates (resvg, hayro; permissive licenses, listed in NOTICE).
  Not done: choosing the size in the Open dialog, PDF forms and annotations, and saving as a drawing.
- **F-31 The ISO 21496-1 segments of the Ultra HDR JPEG: written once, then
  switched off (#639).** The writer can add to the JPEG F-21 makes the gain
  map's description in ISO 21496-1 form (APP2 segments with the namespace
  `urn:iso:std:iso:ts:21496:-1`: the versions in the first picture, the
  metadata in the gain map), which Apple's Photos reads; `WRITE_ISO_SEGMENTS`
  in `gainmap.rs` switches it, and it is off. Found on an iPhone (owner,
  2026-11-10): a gain-map JPEG with only Google's `hdrgm` XMP shows its HDR in
  Google Photos and in a browser or mail viewer but is shown as an ordinary
  picture once saved in Apple's Photos; with the ISO segments Photos shows it
  as HDR but the whole picture is flooded with light, the same with the boost
  capped at 3 and at 2 stops, with or without a Display P3 profile. Plain is
  better than flooded, so the segments stay off until the reading is found:
  open questions are the metadata's field order and units against what Apple
  expects, and the gamma and offsets. A reference file made by an iPhone or a
  Pixel 9 would settle it: `scripts/gainmap_dump.py FILE.jpg` lists a file's
  segments, MPF index, `hdrgm` values and ISO fields to compare it with ours.

- **F-32 Every kind of file the program opens is offered (QA 2026-11-11).**
  The Open dialog's "All images" and its per-type choices, the browser's file
  picker and the folder scan of Batch convert list every extension the program
  reads: besides the older ones, Canon CR3 and Fujifilm RAF (camera RAW),
  SVG and PDF. They were missing for CR3 and RAF, so those files could not be
  picked in the dialog and a batch skipped them without saying so. The camera
  RAW choice is named "Camera RAW (DNG, CR2, CR3, NEF, ARW, RW2, ORF, RAF)".

- **F-33 An SVG reads no file of this computer (QA 2026-11-11).** A drawing
  that names a picture by a file path (`<image href="/home/…/photo.png">`)
  gets nothing drawn for it: only pictures carried inside the drawing (`data:`
  links) are used, so a drawing from anywhere cannot pull a file of this
  computer into the picture it becomes, or into what an agent then exports. A
  drawing built to explode (nested copies of copies) is refused by the
  reader's limit with the usual "can't be read" message, quickly.
  A damaged or hostile file that makes the drawing library fail (even by a
  panic) is refused with "this … can't be drawn" and the program goes on; the
  test draws a hundred damaged copies of a PDF and an SVG without one.

- **F-34 A Photoshop file's own color profile is applied (#656, QA 2026-11-11).**
  A PSD that saves an RGB profile (Adobe RGB, Display P3, …) or a gray
  profile (Dot Gain 20%, Gray Gamma 2.2) is converted to sRGB on open, as a
  JPEG is, so it looks as it does in Photoshop: the layers' pixels (and the
  merged picture of a file with no layers) are converted and a note says so.
  Not converted: 32-bit files (kept in linear light), CMYK and other
  profiles that are not an RGB matrix/curve or a gray curve, and a file with
  adjustment layers, which act on the file's own numbers (Photoshop converts
  after composing them); that one says so in the notes. A file in sRGB, or
  with no profile, is unchanged. Gray curve profiles are read by the same
  conversion every picture uses (formats/icc.rs).

- **F-35 The monitor's space (#648).** Pixtorium's numbers are sRGB. On a
  wide-gamut monitor that the system does not manage (a P3 screen under
  Wayland or X11 without a profile loaded), sRGB colors look over-saturated.
  *View › Monitor profile* sets the space the screen shows: sRGB (no
  conversion, the default), Display P3, Adobe RGB, or a profile file of an
  RGB matrix/curve kind. The picture on the canvas and its live previews are
  converted for the screen only; the picture, its saved files, exports and
  the thumbnails do not change. A file that is not such a profile (or is
  sRGB itself) is refused with a message and the setting stays; a profile
  that cannot be read at the next start is dropped. The choice is kept
  between runs (`[VIEW] MONITOR`). Not done: finding the system's own
  profile automatically (colord, X11's `_ICC_PROFILE`), HDR pictures'
  display, and tagging the web canvas as display-p3 (the conversion here
  works on the web too, from the menu). Tests:
  `the_monitor_space_converts_for_the_screen`,
  `the_monitor_profile_is_chosen_in_the_view_menu`, the settings round trip.

- **F-36 The PSD import is measured against Photoshop's own pictures
  (spec-assurance phase 3; owner, 2026-11-20: fetched and pinned,
  psd-tools and ag-psd, "I don't see a problem here").** A Photoshop file
  keeps beside its layers the picture Photoshop drew from them.
  `scripts/psd_corpus.py` fetches the test files of psd-tools and ag-psd
  (both MIT), pinned to a commit with each file's SHA-256
  (`scripts/psd_corpus.json`, 495 files, 130 MB), into a folder outside
  the repository (`/mnt/large/psd-corpus`, or `$PSD_CORPUS`); they are
  never committed. `examples/psd_fidelity.rs` composites each file's
  layers over white and compares them with that picture: the share of
  pixels where a channel is off by more than 24 levels, the mean
  difference, and the features the layers use. A file saved without the
  picture (one blank color) is not compared. The gate runs `check` when
  the PSD import, the blend modes, the layers or the layer styles change:
  no file may be worse than `scripts/psd_corpus_baseline.tsv` (by more
  than half a point of pixels or half a level of mean); a change that
  makes files better writes a new baseline (`update`) in the same commit.
  Files that use what is not planned (knockout groups #609, CMYK
  adjustments #610) stay as they are. First run, 2026-11-20: 371 files
  compared, 117 saved with no picture, 7 not read (Lab and multichannel,
  one damaged file). Photoshop's picture is converted by the file's color
  profile as the layers are, and kept in the file's numbers where the
  layers are (adjustment layers, F-34); compared so, 82 files are off on
  more than 1% of pixels. Masks are not the cause (a quarter of the files
  with one are off, as of all files); layer styles are: drop shadow 11 of
  14 files, color overlay 8 of 11, stroke 12 of 18. A base's interior
  effects drawn over its clipped layers (S-6) brought it to 78, a soft
  shape's spread shadow (L-141) to 77. With
  `PSD_FIDELITY_PNG=DIR` the comparer writes both pictures of each file.
