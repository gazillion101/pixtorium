//! Convert ▸ Split and Convert ▸ Combine:
//! a truecolor image to one gray image per component and back.
//!
//! Models ("Split To" / "Combine From"): 0 RGB, 1 HSV, 2 CMY, 3 "CMYK
//! positive" (separation output as is), 4 "CMYK negative" (255 - output).
//! RGB, HSV and CMY are implemented here; CMYK needs a printer separation
//! model (ink colors, black-generation tables, an iterative solver) and is
//! not implemented here — see the spec.
//!
//! Split component names: "red green blue", "h s v", "cyan magenta
//! yellow", "Cyan Magenta Yellow blacK"; each becomes a
//! new gray image window.

use crate::core::{Image, Rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ChannelModel {
    #[default]
    Rgb,
    Hsv,
    Cmy,
}

/// Integer HSV used by Split: V = max, S = (max-min)*255/max,
/// H in 0..240 (40 per 60°): with rc = (max-R)*40/Δ etc.,
/// R max: bc-gc; G max: 80+rc-bc; B max: 160+gc-rc; +240 if negative.
pub fn rgb_to_hsv240(c: Rgb) -> [u8; 3] {
    let (r, g, b) = (c[0] as u32, c[1] as u32, c[2] as u32);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let s = if max == 0 { 0 } else { (max - min) * 255 / max };
    if s == 0 {
        return [0, 0, max as u8];
    }
    let delta = max - min;
    let rc = ((max - r) * 40 / delta) as i32;
    let gc = ((max - g) * 40 / delta) as i32;
    let bc = ((max - b) * 40 / delta) as i32;
    let mut h = if r == max {
        bc - gc
    } else if g == max {
        rc - bc + 80
    } else {
        gc - rc + 160
    };
    if h < 0 {
        h += 240;
    }
    [h as u8, s as u8, max as u8]
}

/// Integer HSV -> RGB used by Combine: hue byte wraps 240..255 to
/// 0..15, sector = h/40, f = h%40, v4 = V/4,
/// p = (255-S)·v4 >> 8, q = (255 - S·f/40)·v4 >> 8,
/// t = (255 - S·(39-f)/40)·v4 >> 8; non-max channels are ×4.
pub fn hsv240_to_rgb(h: u8, s: u8, v: u8) -> Rgb {
    if s == 0 {
        return [v, v, v];
    }
    let h = if h >= 240 { h.wrapping_add(16) } else { h } as u32;
    let sector = h / 40;
    let f = h - sector * 40;
    let (s, v4) = (s as u32, (v >> 2) as u32);
    let p = ((255 - s) * v4) >> 8;
    let q = ((255 - s * f / 40) * v4) >> 8;
    let t = ((255 - (39 - f) * s / 40) * v4) >> 8;
    let (p, q, t) = ((p * 4) as u8, (q * 4) as u8, (t * 4) as u8);
    match sector {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// Convert ▸ Split.  Returns the component images (gray, R=G=B) in the
/// order of the model's name table.
pub fn split(src: &Image, model: ChannelModel) -> Vec<Image> {
    let mut out = vec![Image::new(src.w, src.h, [0; 3]); 3];
    for (i, &c) in src.px.iter().enumerate() {
        let v = match model {
            ChannelModel::Rgb => c,
            ChannelModel::Hsv => rgb_to_hsv240(c),
            ChannelModel::Cmy => [255 - c[0], 255 - c[1], 255 - c[2]],
        };
        for k in 0..3 {
            out[k].px[i] = [v[k]; 3];
        }
    }
    out
}

/// Convert ▸ Combine.  The components must be three images of the same
/// size (the red channel of each is used).  `None` on a wrong count or
/// size mismatch.
pub fn combine(channels: &[&Image], model: ChannelModel) -> Option<Image> {
    if channels.len() != 3 {
        return None;
    }
    let (w, h) = (channels[0].w, channels[0].h);
    if channels
        .iter()
        .any(|c| c.w != w || c.h != h || c.px.len() != w * h)
    {
        return None;
    }
    let mut out = Image::new(w, h, [0; 3]);
    for i in 0..w * h {
        let a = channels[0].px[i][0];
        let b = channels[1].px[i][0];
        let c = channels[2].px[i][0];
        out.px[i] = match model {
            ChannelModel::Rgb => [a, b, c],
            ChannelModel::Hsv => hsv240_to_rgb(a, b, c),
            ChannelModel::Cmy => [255 - a, 255 - b, 255 - c],
        };
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for (i, p) in im.px.iter_mut().enumerate() {
            *p = [
                (i * 37 % 256) as u8,
                (i * 91 % 256) as u8,
                (i * 13 % 256) as u8,
            ];
        }
        im
    }

    #[test]
    fn hsv_known_values() {
        assert_eq!(rgb_to_hsv240([255, 0, 0]), [0, 255, 255]);
        assert_eq!(rgb_to_hsv240([0, 255, 0]), [80, 255, 255]);
        assert_eq!(rgb_to_hsv240([0, 0, 255]), [160, 255, 255]);
        assert_eq!(rgb_to_hsv240([255, 0, 255]), [200, 255, 255]);
        assert_eq!(rgb_to_hsv240([128, 128, 128]), [0, 0, 128]);
        assert_eq!(rgb_to_hsv240([0, 0, 0]), [0, 0, 0]);
        // back: v4 = 63; t at f=0 = (255 - 39*255/40)*63 >> 8 = 1 -> 4
        assert_eq!(hsv240_to_rgb(0, 255, 255), [255, 4, 0]);
        assert_eq!(hsv240_to_rgb(80, 255, 255), [0, 255, 4]);
        assert_eq!(hsv240_to_rgb(7, 0, 99), [99, 99, 99]);
        // hue 250 wraps to 10
        assert_eq!(hsv240_to_rgb(250, 255, 255), hsv240_to_rgb(10, 255, 255));
    }

    #[test]
    fn rgb_and_cmy_round_trip() {
        let src = ramp(7, 5);
        for m in [ChannelModel::Rgb, ChannelModel::Cmy] {
            let parts = split(&src, m);
            assert_eq!(parts.len(), 3);
            let refs: Vec<&Image> = parts.iter().collect();
            assert_eq!(combine(&refs, m).unwrap(), src);
        }
        let parts = split(&src, ChannelModel::Cmy);
        assert_eq!(parts[0].px[1], [255 - 37; 3]);
    }

    #[test]
    fn hsv_round_trip_is_close() {
        let src = ramp(16, 16);
        let parts = split(&src, ChannelModel::Hsv);
        let refs: Vec<&Image> = parts.iter().collect();
        let back = combine(&refs, ChannelModel::Hsv).unwrap();
        for (a, b) in src.px.iter().zip(back.px.iter()) {
            let mx = a.iter().max().copied().unwrap();
            assert_eq!(
                b.iter().max().copied().unwrap(),
                mx,
                "value channel is exact"
            );
        }
    }

    #[test]
    fn robust() {
        for (w, h) in [(1, 1), (1, 9), (9, 1)] {
            let s = ramp(w, h);
            for m in [ChannelModel::Rgb, ChannelModel::Hsv, ChannelModel::Cmy] {
                let p = split(&s, m);
                let r: Vec<&Image> = p.iter().collect();
                assert!(combine(&r, m).is_some());
            }
        }
        let a = ramp(2, 2);
        let b = ramp(3, 2);
        assert!(combine(&[&a, &a], ChannelModel::Rgb).is_none());
        assert!(combine(&[&a, &b, &a], ChannelModel::Rgb).is_none());
    }
}
