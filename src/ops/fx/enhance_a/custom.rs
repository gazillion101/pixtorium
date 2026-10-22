//! Custom filter: user-defined 5×5 linear filter.

use crate::core::{Image, Rect};
use crate::ops::fx::enhance_a::common::{clamp_u8, clip_roi};

/// Enhancement → Custom filter.
///
/// `kernel[r][c]` is the dialog grid as shown (row 0 = top). It weights the
/// source pixel at `(x + c - 2, y + r - 2)`.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomFilterParams {
    /// 25 weights, each -255..=255 (default: 1 in the center, 0 elsewhere).
    pub kernel: [[i32; 5]; 5],
    /// "Norm": divisor, -255..=255, default 1. 0 is treated as 1 (no
    /// division by zero).
    pub norm: i32,
    /// "Shift": added after the division, -255..=255, default 0.
    pub shift: i32,
}

impl Default for CustomFilterParams {
    /// The dialog initializes to "No filter" (identity, Norm 1, Shift 0) on
    /// every opening; the parameters are not stored in the settings.
    fn default() -> Self {
        CustomFilterPreset::NoFilter.params()
    }
}

/// The "Predefined" combo box entries, in dialog order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomFilterPreset {
    NoFilter,
    Smooth1,
    Smooth2,
    Smooth3,
    Sharp1,
    Sharp2,
    Sharp3,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
    Laplas1,
    Laplas2,
    Laplas3,
}

impl CustomFilterPreset {
    pub const ALL: [CustomFilterPreset; 18] = [
        Self::NoFilter,
        Self::Smooth1,
        Self::Smooth2,
        Self::Smooth3,
        Self::Sharp1,
        Self::Sharp2,
        Self::Sharp3,
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
        Self::NorthWest,
        Self::Laplas1,
        Self::Laplas2,
        Self::Laplas3,
    ];

    /// Name as shown in the combo box.
    pub fn name(self) -> &'static str {
        match self {
            Self::NoFilter => "No filter",
            Self::Smooth1 => "Smooth 1",
            Self::Smooth2 => "Smooth 2",
            Self::Smooth3 => "Smooth 3",
            Self::Sharp1 => "Sharp 1",
            Self::Sharp2 => "Sharp 2",
            Self::Sharp3 => "Sharp 3",
            Self::North => "North",
            Self::NorthEast => "North-East",
            Self::East => "East",
            Self::SouthEast => "South-East",
            Self::South => "South",
            Self::SouthWest => "South-West",
            Self::West => "West",
            Self::NorthWest => "North-West",
            Self::Laplas1 => "Laplas 1",
            Self::Laplas2 => "Laplas 2",
            Self::Laplas3 => "Laplas 3",
        }
    }

    /// Kernel, Norm and Shift loaded by the preset. Only the
    /// inner 3×3 is ever used.
    pub fn params(self) -> CustomFilterParams {
        let (k3, norm, shift): ([[i32; 3]; 3], i32, i32) = match self {
            Self::NoFilter => ([[0, 0, 0], [0, 1, 0], [0, 0, 0]], 1, 0),
            Self::Smooth1 => ([[1, 1, 1], [1, 2, 1], [1, 1, 1]], 10, 0),
            Self::Smooth2 => ([[1, 2, 1], [2, 4, 2], [1, 2, 1]], 16, 0),
            Self::Smooth3 => ([[2, 1, 2], [1, 4, 1], [2, 1, 2]], 16, 0),
            Self::Sharp1 => ([[0, -1, 0], [-1, 5, -1], [0, -1, 0]], 1, 0),
            Self::Sharp2 => ([[-1, -1, -1], [-1, 9, -1], [-1, -1, -1]], 1, 0),
            Self::Sharp3 => ([[1, -2, 1], [-2, 5, -2], [1, -2, 1]], 1, 0),
            Self::North => ([[1, 1, 1], [1, -2, 1], [-1, -1, -1]], 1, 128),
            Self::NorthEast => ([[1, 1, 1], [-1, -2, 1], [-1, -1, 1]], 1, 128),
            Self::East => ([[-1, 1, 1], [-1, -2, 1], [-1, 1, 1]], 1, 128),
            Self::SouthEast => ([[-1, -1, 1], [-1, -2, 1], [1, 1, 1]], 1, 128),
            Self::South => ([[-1, -1, -1], [1, -2, 1], [1, 1, 1]], 1, 128),
            Self::SouthWest => ([[1, -1, -1], [1, -2, -1], [1, 1, 1]], 1, 128),
            Self::West => ([[1, 1, -1], [1, -2, -1], [1, 1, -1]], 1, 128),
            Self::NorthWest => ([[1, 1, 1], [1, -2, -1], [1, -1, -1]], 1, 128),
            Self::Laplas1 => ([[0, -1, 0], [-1, 4, -1], [0, -1, 0]], 1, 128),
            Self::Laplas2 => ([[-1, -1, -1], [-1, 8, -1], [-1, -1, -1]], 1, 128),
            Self::Laplas3 => ([[1, -2, 1], [-2, 4, -2], [1, -2, 1]], 1, 128),
        };
        let mut kernel = [[0i32; 5]; 5];
        for r in 0..3 {
            for c in 0..3 {
                kernel[r + 1][c + 1] = k3[r][c];
            }
        }
        CustomFilterParams {
            kernel,
            norm,
            shift,
        }
    }
}

/// 5×5 integer convolution:
/// `v' = clamp(Σ k[r][c]·src(x+c-2, y+r-2) / norm + shift, 0, 255)` per
/// channel, with C (truncating) division.
///
/// Edges: taps are clamped to the image (edge replication), so a smoothing
/// filter does not darken the borders or the left/right edges of a
/// selection, as zero padding would. Values are clamped to the dialog ranges
/// (-255..=255) before use.
pub fn custom_filter(src: &Image, roi: Rect, params: &CustomFilterParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let mut k = [[0i64; 5]; 5];
    for r in 0..5 {
        for c in 0..5 {
            k[r][c] = params.kernel[r][c].clamp(-255, 255) as i64;
        }
    }
    let mut norm = params.norm.clamp(-255, 255) as i64;
    if norm == 0 {
        norm = 1;
    }
    let shift = params.shift.clamp(-255, 255) as i64;
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let mut s = [0i64; 3];
            for (r, krow) in k.iter().enumerate() {
                for (c, &kv) in krow.iter().enumerate() {
                    if kv == 0 {
                        continue;
                    }
                    let p =
                        src.get_clamped(x as isize + c as isize - 2, y as isize + r as isize - 2);
                    for ch in 0..3 {
                        s[ch] += kv * p[ch] as i64;
                    }
                }
            }
            let mut o = [0u8; 3];
            for ch in 0..3 {
                o[ch] = clamp_u8(s[ch] / norm + shift);
            }
            out.set(x, y, o);
        }
    }
    out
}

/// Magic at the start of a `.fil` file (12 bytes, no terminator).
pub const FIL_MAGIC: &[u8; 12] = b"PMFilterFile";

/// Parses a `.fil` filter file: the 12-byte [`FIL_MAGIC`], then 25
/// little-endian `i32` weights row by row, then `i32` Shift, then `i32` Norm
/// (120 bytes). The values are clamped to -255..=255. Returns `None` on a
/// bad magic or short file.
pub fn parse_fil(data: &[u8]) -> Option<CustomFilterParams> {
    if data.len() < 12 + 27 * 4 || &data[..12] != FIL_MAGIC {
        return None;
    }
    let rd = |i: usize| {
        let o = 12 + 4 * i;
        i32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]).clamp(-255, 255)
    };
    let mut kernel = [[0i32; 5]; 5];
    for r in 0..5 {
        for c in 0..5 {
            kernel[r][c] = rd(r * 5 + c);
        }
    }
    Some(CustomFilterParams {
        kernel,
        shift: rd(25),
        norm: rd(26),
    })
}

/// Serializes parameters in the `.fil` format (see [`parse_fil`]).
pub fn write_fil(params: &CustomFilterParams) -> Vec<u8> {
    let mut v = Vec::with_capacity(12 + 27 * 4);
    v.extend_from_slice(FIL_MAGIC);
    for row in &params.kernel {
        for &k in row {
            v.extend_from_slice(&k.to_le_bytes());
        }
    }
    v.extend_from_slice(&params.shift.to_le_bytes());
    v.extend_from_slice(&params.norm.to_le_bytes());
    v
}
