# Remove object on large areas

Status: **done**: agreed by the product owner (2026-10-09). The detail
pass is guided texture transfer (`ops::develop::detail`); I-3 is checked on
the test lawn and synthetic texture; on the real test photo the gain is
visible but modest.

The best model (LaMa) works at 512 x 512. Today the area around the hole
(the hole and as much context again) is scaled to 512, so a hole wider
than about 256 pixels is filled at lower resolution and looks soft.

- **I-1** Holes that fit in 256 x 256 pixels are filled at full resolution
  (as now).
- **I-2** Larger holes are filled in two passes: the whole area at 512 for
  the structure (what goes where), then at full resolution, detail added
  from the texture around the hole, so the fill is as sharp as its
  surroundings.
- **I-3** Acceptance: on the test lawn and on real photos, the fill's
  high-frequency energy (mean absolute Laplacian) is within 25 % of the
  ring of picture around the hole, with no visible seam at the hole's edge
  or between tiles; the mean color inside stays within 6 levels of the
  one-pass result.
- **I-4** Time: at most 3 times the one-pass time for a hole of 1000 x 1000
  pixels on the CPU.
- **I-5** Unchanged: only the hole changes; the fast model (MI-GAN) and the
  fallback rules stay as they are.
- **I-6** A hole at the edge of the area the model sees stays a hole in
  the padding. The area is made square for the model by repeating its last
  row and column; the hole's mask is padded the same way, so a hole that
  reaches the bottom or right edge is never shown to the model as known
  picture beside itself (2026-11-19: Straighten's filled corners came out
  as the color or the streaks that were in the hole, red, then gray, along
  the bottom edge of a wide photo).
