zune-heic 0.5.0 (MIT OR Apache-2.0 OR Zlib), vendored with one change.

`src/hevc_decoder/quadtree/wpp.rs`: a panic inside a wavefront worker
(damaged data) left the rows below spinning on `progress` forever, a hang
the caller cannot recover from. The worker now catches the panic and takes
the decoder's own error path (sets `abort`, records the error, publishes
the row as finished). To be reported upstream; drop this copy when a
release has the fix (remove the `[patch.crates-io]` entry in Cargo.toml).

`src/decoder.rs`, `src/lib.rs`: added `HeifDecoder::aux_plane` (the luma
plane of an auxiliary image chosen by its `auxC` URN, such as an HDR gain
map), `item_plane` (the luma plane of any image item), `derived_item` (the
payload and inputs of a derived item such as `tmap`) and the `AuxPlane`
type. `find_alpha` shares its lookup with them. Additive; nothing existing
changes.

`src/av1.rs`, `src/lib.rs`, `src/decoder.rs`: added `HeifDecoder::av1_image`
(the coded AV1 pictures of an AVIF file, their grid, rotation, mirroring and
crop, `nclx` color description and bit depth, for a caller that decodes AV1;
the alpha plane's too) and its types; `find_alpha` also takes an `av01`
alpha item. Additive; nothing existing changes.

`src/av1.rs`, `src/decoder.rs`: added `HeifDecoder::av1_item` (any image
item as AV1 pictures: an AVIF gain map) and made `read_layout` crate-visible.
Additive; nothing existing changes.

`src/av1.rs`: `Av1Tile` also holds the whole `av1C` payload (`config`).
Additive.
