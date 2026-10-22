# Resampling: rotating, straightening and resizing

Status: **in progress** (quality review of 2026-10-13).
Unit tests in `src/ops/transform.rs` and `src/ops/develop/geometry.rs`.

- **G-1 Rotate and Straighten are bicubic.** Turning a picture by an
  angle that is not a multiple of 90 degrees samples the source
  bicubically (Catmull-Rom), as Photoshop's default does, so fine detail
  survives: on a detailed photo the turned picture keeps at least 85 % of
  the unturned picture's edge energy (mean absolute Laplacian) where bilinear kept
  about 65 %. Multiples of 90 degrees move pixels exactly, as now.
- **G-2 Shrinking averages.** Making a picture smaller (Resize,
  Image › Size, Export with a longest side, and every internal scale-down
  such as the models' inputs) gives each new pixel the mean of the source
  area it covers, so fine detail (foliage, fabric, text) becomes its average
  color instead of speckle and moiré: a one-pixel black-and-white
  checkerboard shrunk to half is an even gray (128), and to a third stays
  between 113 and 142 (blocks of four or five white pixels out of nine),
  where sampling gave black and white. Enlarging is unchanged.
