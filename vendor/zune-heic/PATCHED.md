zune-heic 0.5.0 (MIT OR Apache-2.0 OR Zlib), vendored with one change.

`src/hevc_decoder/quadtree/wpp.rs`: a panic inside a wavefront worker
(damaged data) left the rows below spinning on `progress` forever, a hang
the caller cannot recover from. The worker now catches the panic and takes
the decoder's own error path (sets `abort`, records the error, publishes
the row as finished). To be reported upstream; drop this copy when a
release has the fix (remove the `[patch.crates-io]` entry in Cargo.toml).
