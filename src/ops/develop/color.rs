//! The float working space: linear-light RGB planes, and OKLab / OKLCh
//! (Björn Ottosson, 2020) for operations that should keep hue.

use crate::core::{Image, Rect};

/// sRGB-encoded 0..1 → linear light.
pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light → sRGB-encoded 0..1.
pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Decoding table: byte → linear.
pub fn decode_lut() -> [f32; 256] {
    std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0))
}

const ENC_N: usize = 1 << 14;

/// Encoding table: linear 0..1 in `ENC_N` steps → byte (steps of at most
/// a fifth of a level, where the sRGB curve is steepest).
pub struct Encoder(Vec<u8>);

impl Encoder {
    pub fn new() -> Encoder {
        Encoder(
            (0..=ENC_N)
                .map(|i| (linear_to_srgb(i as f32 / ENC_N as f32) * 255.0 + 0.5) as u8)
                .collect(),
        )
    }

    #[inline]
    pub fn encode(&self, v: f32) -> u8 {
        let i = (v.clamp(0.0, 1.0) * ENC_N as f32 + 0.5) as usize;
        self.0[i]
    }
}

impl Default for Encoder {
    fn default() -> Self {
        Encoder::new()
    }
}

/// Runs `f(index, item)` over `data` in parallel chunks where there are
/// threads.
pub fn par_each<T: Send>(data: &mut [T], f: impl Fn(usize, &mut T) + Sync + Send) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        const CHUNK: usize = 1 << 14;
        use rayon::prelude::*;
        data.par_chunks_mut(CHUNK).enumerate().for_each(|(k, c)| {
            c.iter_mut()
                .enumerate()
                .for_each(|(i, v)| f(k * CHUNK + i, v))
        });
    }
    #[cfg(target_arch = "wasm32")]
    data.iter_mut().enumerate().for_each(|(i, v)| f(i, v));
}

/// Runs `f(index, item)` over `data` with every item its own task, for a few
/// heavy items (the rows of a picture) rather than many light ones.
pub fn par_each_heavy<T: Send>(data: &mut [T], f: impl Fn(usize, &mut T) + Sync + Send) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        data.par_iter_mut().enumerate().for_each(|(i, v)| f(i, v));
    }
    #[cfg(target_arch = "wasm32")]
    data.iter_mut().enumerate().for_each(|(i, v)| f(i, v));
}

/// Fills the part `roi` of `out` row by row, in parallel where there are
/// threads: `f(x, y)` (relative to the region) gives a pixel, or `None` to
/// leave it as it is.
pub fn par_fill(
    out: &mut crate::core::Image,
    roi: crate::core::Rect,
    f: impl Fn(usize, usize) -> Option<[u8; 3]> + Sync + Send,
) {
    let w = out.w.max(1);
    let line = |y: usize, row: &mut [[u8; 3]]| {
        if y < roi.y || y >= roi.y + roi.h {
            return;
        }
        for x in 0..roi.w {
            if let Some(px) = f(x, y - roi.y) {
                row[roi.x + x] = px;
            }
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        out.px
            .par_chunks_mut(w)
            .enumerate()
            .for_each(|(y, row)| line(y, row));
    }
    #[cfg(target_arch = "wasm32")]
    out.px
        .chunks_mut(w)
        .enumerate()
        .for_each(|(y, row)| line(y, row));
}

/// Linear-light RGB of a region, one plane per channel.
pub struct Planes {
    pub w: usize,
    pub h: usize,
    pub c: [Vec<f32>; 3],
}

/// L-122: an operation run on a float layer's light: its planes are read
/// from the light, not the 8-bit picture, and what it writes is kept as
/// light, beyond white, as well as written to the picture.
struct LightIo {
    w: usize,
    h: usize,
    input: Vec<[f32; 3]>,
    output: Option<Vec<[f32; 3]>>,
}

thread_local! {
    static LIGHT: std::cell::RefCell<Option<LightIo>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` (an operation on a picture `w` x `h`) on `light` (linear,
/// one per pixel): the light it wrote, if it wrote any.
pub fn on_light<T>(
    w: usize,
    h: usize,
    light: Vec<[f32; 3]>,
    f: impl FnOnce() -> T,
) -> (T, Option<Vec<[f32; 3]>>) {
    LIGHT.with(|l| {
        *l.borrow_mut() = Some(LightIo {
            w,
            h,
            input: light,
            output: None,
        })
    });
    let out = f();
    let written = LIGHT
        .with(|l| l.borrow_mut().take())
        .and_then(|io| io.output);
    (out, written)
}

/// Whether an operation runs on light (values above white are kept).
pub fn light_mode() -> bool {
    LIGHT.with(|l| l.borrow().is_some())
}

impl Planes {
    pub fn from_image(img: &Image, roi: Rect) -> Planes {
        // L-122: on light, the light itself.
        let from_light = LIGHT.with(|l| {
            let l = l.borrow();
            let io = l.as_ref().filter(|io| (io.w, io.h) == (img.w, img.h))?;
            let n = roi.w * roi.h;
            let w = roi.w.max(1);
            let mut c = [vec![0f32; n], vec![0f32; n], vec![0f32; n]];
            for i in 0..n {
                let p = io.input[(roi.y + i / w) * io.w + roi.x + i % w];
                (c[0][i], c[1][i], c[2][i]) = (p[0], p[1], p[2]);
            }
            Some(c)
        });
        if let Some(c) = from_light {
            return Planes {
                w: roi.w,
                h: roi.h,
                c,
            };
        }
        let lut = decode_lut();
        let n = roi.w * roi.h;
        let w = roi.w.max(1);
        let px = |i: usize| img.px[(roi.y + i / w) * img.w + roi.x + i % w];
        let mut c = [vec![0f32; n], vec![0f32; n], vec![0f32; n]];
        const CHUNK: usize = 1 << 14;
        let fill = |k: usize, a: &mut [f32], b: &mut [f32], d: &mut [f32]| {
            for i in 0..a.len() {
                let p = px(k * CHUNK + i);
                (a[i], b[i], d[i]) = (lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize]);
            }
        };
        let [c0, c1, c2] = &mut c;
        #[cfg(not(target_arch = "wasm32"))]
        {
            use rayon::prelude::*;
            c0.par_chunks_mut(CHUNK)
                .zip(c1.par_chunks_mut(CHUNK))
                .zip(c2.par_chunks_mut(CHUNK))
                .enumerate()
                .for_each(|(k, ((a, b), d))| fill(k, a, b, d));
        }
        #[cfg(target_arch = "wasm32")]
        fill(0, c0, c1, c2);
        Planes {
            w: roi.w,
            h: roi.h,
            c,
        }
    }

    /// Writes the planes back into `img` at `roi` (sRGB-encoded, clipped);
    /// on light (L-122) they are kept as light too, beyond white.
    pub fn write(&self, img: &mut Image, roi: Rect) {
        LIGHT.with(|l| {
            let mut l = l.borrow_mut();
            if let Some(io) = l.as_mut().filter(|io| (io.w, io.h) == (img.w, img.h)) {
                let out = io.output.get_or_insert_with(|| io.input.clone());
                let w = roi.w.max(1);
                for i in 0..self.len() {
                    out[(roi.y + i / w) * io.w + roi.x + i % w] =
                        [0, 1, 2].map(|k| self.c[k][i].max(0.0));
                }
            }
        });
        let enc = Encoder::new();
        let mut px: Vec<crate::core::Rgb> = vec![[0; 3]; self.len()];
        par_each(&mut px, |i, p| {
            *p = [
                enc.encode(self.c[0][i]),
                enc.encode(self.c[1][i]),
                enc.encode(self.c[2][i]),
            ]
        });
        for y in 0..roi.h {
            img.row_mut(roi.y + y)[roi.x..roi.x + roi.w]
                .copy_from_slice(&px[y * self.w..(y + 1) * self.w]);
        }
    }

    /// Replaces every pixel by `f(index, rgb)`, in parallel.
    pub fn map(&mut self, f: impl Fn(usize, [f32; 3]) -> [f32; 3] + Sync + Send) {
        const CHUNK: usize = 1 << 14;
        let [c0, c1, c2] = &mut self.c;
        let each = |k: usize, a: &mut [f32], b: &mut [f32], c: &mut [f32]| {
            for i in 0..a.len() {
                let v = f(k * CHUNK + i, [a[i], b[i], c[i]]);
                (a[i], b[i], c[i]) = (v[0], v[1], v[2]);
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            use rayon::prelude::*;
            c0.par_chunks_mut(CHUNK)
                .zip(c1.par_chunks_mut(CHUNK))
                .zip(c2.par_chunks_mut(CHUNK))
                .enumerate()
                .for_each(|(k, ((a, b), c))| each(k, a, b, c));
        }
        #[cfg(target_arch = "wasm32")]
        for (k, ((a, b), c)) in c0
            .chunks_mut(CHUNK)
            .zip(c1.chunks_mut(CHUNK))
            .zip(c2.chunks_mut(CHUNK))
            .enumerate()
        {
            each(k, a, b, c);
        }
    }

    /// Relative luminance (Rec. 709 / sRGB primaries).
    pub fn luminance(&self) -> Vec<f32> {
        let mut y = vec![0f32; self.len()];
        par_each(&mut y, |i, v| {
            *v = 0.2126 * self.c[0][i] + 0.7152 * self.c[1][i] + 0.0722 * self.c[2][i]
        });
        y
    }

    pub fn len(&self) -> usize {
        self.w * self.h
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn get(&self, i: usize) -> [f32; 3] {
        [self.c[0][i], self.c[1][i], self.c[2][i]]
    }

    #[inline]
    pub fn set(&mut self, i: usize, v: [f32; 3]) {
        self.c[0][i] = v[0];
        self.c[1][i] = v[1];
        self.c[2][i] = v[2];
    }
}

/// Linear sRGB → OKLab.
#[inline]
pub fn oklab(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c;
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// OKLab → linear sRGB (may be outside 0..1).
#[inline]
pub fn oklab_to_linear(lab: [f32; 3]) -> [f32; 3] {
    let [ll, a, b] = lab;
    let l = ll + 0.396_337_78 * a + 0.215_803_76 * b;
    let m = ll - 0.105_561_346 * a - 0.063_854_17 * b;
    let s = ll - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

/// OKLab with a chroma reduced until the color fits linear sRGB (keeps
/// lightness and hue).
pub fn fit_gamut(lab: [f32; 3]) -> [f32; 3] {
    fit_gamut_open(lab, false)
}

/// [`fit_gamut`]; `open`: on light (L-122), with no ceiling at white.
pub fn fit_gamut_open(lab: [f32; 3], open: bool) -> [f32; 3] {
    let top = if open { f32::MAX } else { 1.0 + 1e-4 };
    let inside = |c: [f32; 3]| c.iter().all(|v| (-1e-4..=top).contains(v));
    let rgb = oklab_to_linear(lab);
    if inside(rgb) {
        return rgb;
    }
    let (mut lo, mut hi) = (0f32, 1f32);
    for _ in 0..12 {
        let k = (lo + hi) / 2.0;
        if inside(oklab_to_linear([lab[0], lab[1] * k, lab[2] * k])) {
            lo = k;
        } else {
            hi = k;
        }
    }
    let ceiling = if open { f32::MAX } else { 1.0 };
    oklab_to_linear([lab[0], lab[1] * lo, lab[2] * lo]).map(|v| v.clamp(0.0, ceiling))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_round_trips_every_byte() {
        let (lut, enc) = (decode_lut(), Encoder::new());
        for v in 0..=255u8 {
            assert_eq!(enc.encode(lut[v as usize]), v);
        }
    }

    #[test]
    fn oklab_round_trips_and_grays_have_no_chroma() {
        for c in [[0.2, 0.5, 0.9], [1.0, 0.0, 0.0], [0.01, 0.02, 0.0]] {
            let back = oklab_to_linear(oklab(c));
            for k in 0..3 {
                assert!((back[k] - c[k]).abs() < 1e-4, "{c:?} → {back:?}");
            }
        }
        let g = oklab([0.3, 0.3, 0.3]);
        assert!(g[1].abs() < 1e-4 && g[2].abs() < 1e-4);
        assert!((oklab([1.0, 1.0, 1.0])[0] - 1.0).abs() < 1e-3);
    }

    #[test]
    fn gamut_fitting_keeps_lightness() {
        let lab = [0.7, 0.4, 0.1];
        let rgb = fit_gamut(lab);
        assert!(rgb.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!((oklab(rgb)[0] - 0.7).abs() < 0.01);
    }
}
