# egui-wgpu 0.35.0, patched for Pixtorium

The crate as published, with these changes (each marked "Pixtorium" in the
code), so a picture's light brighter than white reaches an HDR screen
(usability.md UX-324):

- `lib.rs`: `PREFER_HDR`; when it is set on macOS or in the browser and the
  surface offers `Rgba16Float`, that is the framebuffer format (wgpu then
  asks the Metal layer for extended dynamic range; in the browser
  `web/start.js` adds extended tone mapping to the canvas's configuration).
- `winit.rs`: a half-float surface's Metal layer gets the extended sRGB color
  space, so the UI's sRGB-encoded values show as before and values above 1
  are brighter than white.
- `capture.rs`: screenshots of a half-float surface.

Drop the patch (`[patch.crates-io]` in the top Cargo.toml) when egui-wgpu
offers these itself.
