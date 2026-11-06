//! How an operation's result is put back into the image: a blend mode and
//! an opacity. Covers the classic "Insert result" choices (Always,
//! If darker, If lighter, Additive, Subtractive, H/S/V...), with the
//! common modern names and formulas (W3C Compositing and Blending).

use crate::core::{Image, Rgb};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    /// "Always".
    #[default]
    Normal,
    /// "If darker".
    Darken,
    /// "If lighter".
    Lighten,
    Multiply,
    Screen,
    /// "Additive".
    Add,
    /// "Subtractive".
    Subtract,
    /// Only the result's hue ("H").
    Hue,
    /// Only the result's saturation ("S").
    Saturation,
    /// The result's hue and saturation ("H+S").
    Color,
    /// Only the result's brightness ("V").
    Luminosity,
    /// L-100: a group's contents blend straight into what is below it
    /// (Photoshop's default for groups; not offered for layers).
    PassThrough,
    // Photoshop's contrast and inversion modes (W3C Compositing formulas).
    Overlay,
    SoftLight,
    HardLight,
    ColorDodge,
    ColorBurn,
    Difference,
    Exclusion,
    /// The backdrop darkened or lightened by twice the blend layer's
    /// distance from middle gray: with a blur and a layer of the detail
    /// around middle gray, the picture again (frequency separation).
    LinearLight,
    // Photoshop's other modes (#596).
    /// The two added, less white: darker than Multiply.
    LinearBurn,
    /// Whichever color, the layer's or the backdrop's, is darker in all.
    DarkerColor,
    /// Whichever color is lighter in all.
    LighterColor,
    /// Color burn below middle gray, color dodge above, by twice the distance.
    VividLight,
    /// The backdrop kept unless the layer is darker (below middle gray) or
    /// lighter (above) by twice its distance from it.
    PinLight,
    /// Each channel black or white: white where the two add up to white.
    HardMix,
    /// The backdrop divided by the layer.
    Divide,
}

impl BlendMode {
    /// In Photoshop's order: darkening, lightening, contrast, inversion,
    /// component modes.
    pub const ALL: [BlendMode; 26] = [
        BlendMode::Normal,
        BlendMode::Darken,
        BlendMode::Multiply,
        BlendMode::ColorBurn,
        BlendMode::LinearBurn,
        BlendMode::DarkerColor,
        BlendMode::Lighten,
        BlendMode::Screen,
        BlendMode::ColorDodge,
        BlendMode::Add,
        BlendMode::LighterColor,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::HardLight,
        BlendMode::VividLight,
        BlendMode::LinearLight,
        BlendMode::PinLight,
        BlendMode::HardMix,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Subtract,
        BlendMode::Divide,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];

    pub fn name(self) -> &'static str {
        match self {
            BlendMode::Normal => crate::i18n::n_("Normal"),
            BlendMode::Darken => crate::i18n::n_("Darken"),
            BlendMode::Lighten => crate::i18n::n_("Lighten"),
            BlendMode::Multiply => crate::i18n::n_("Multiply"),
            BlendMode::Screen => crate::i18n::n_("Screen"),
            BlendMode::Add => crate::i18n::n_("Add"),
            BlendMode::Subtract => crate::i18n::n_("Subtract"),
            BlendMode::Hue => crate::i18n::n_("Hue"),
            BlendMode::Saturation => crate::i18n::n_("Saturation"),
            BlendMode::Color => crate::i18n::n_("Color"),
            BlendMode::Luminosity => crate::i18n::n_("Luminosity"),
            BlendMode::Overlay => crate::i18n::n_("Overlay"),
            BlendMode::SoftLight => crate::i18n::n_("Soft light"),
            BlendMode::HardLight => crate::i18n::n_("Hard light"),
            BlendMode::ColorDodge => crate::i18n::n_("Color dodge"),
            BlendMode::ColorBurn => crate::i18n::n_("Color burn"),
            BlendMode::Difference => crate::i18n::n_("Difference"),
            BlendMode::Exclusion => crate::i18n::n_("Exclusion"),
            BlendMode::LinearLight => crate::i18n::n_("Linear light"),
            BlendMode::LinearBurn => crate::i18n::n_("Linear burn"),
            BlendMode::DarkerColor => crate::i18n::n_("Darker color"),
            BlendMode::LighterColor => crate::i18n::n_("Lighter color"),
            BlendMode::VividLight => crate::i18n::n_("Vivid light"),
            BlendMode::PinLight => crate::i18n::n_("Pin light"),
            BlendMode::HardMix => crate::i18n::n_("Hard mix"),
            BlendMode::Divide => crate::i18n::n_("Divide"),
            BlendMode::PassThrough => crate::i18n::n_("Pass through"),
        }
    }

    /// By name, ignoring case, spaces and underscores ("soft_light").
    pub fn from_name(s: &str) -> Option<BlendMode> {
        let key = |t: &str| t.replace([' ', '_', '-'], "").to_ascii_lowercase();
        BlendMode::ALL.into_iter().find(|m| key(m.name()) == key(s))
    }
}

/// A blend mode with an opacity (0..=100 %).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mix {
    pub mode: BlendMode,
    pub opacity: u8,
}

impl Default for Mix {
    fn default() -> Self {
        Mix {
            mode: BlendMode::Normal,
            opacity: 100,
        }
    }
}

impl Mix {
    pub fn is_plain(self) -> bool {
        self.mode == BlendMode::Normal && self.opacity >= 100
    }

    /// `result` put over `base` (same size; otherwise `result` unchanged).
    pub fn apply(self, base: &Image, result: Image) -> Image {
        if self.is_plain() || (base.w, base.h) != (result.w, result.h) {
            return result;
        }
        let a = self.opacity.min(100) as u32;
        let mut out = result;
        for (o, b) in out.px.iter_mut().zip(&base.px) {
            let s = blend_px(self.mode, *b, *o);
            for c in 0..3 {
                o[c] = ((b[c] as u32 * (100 - a) + s[c] as u32 * a + 50) / 100) as u8;
            }
        }
        out
    }
}

fn blend_px(mode: BlendMode, b: Rgb, s: Rgb) -> Rgb {
    let sep =
        |f: fn(u32, u32) -> u32| [0, 1, 2].map(|c| f(b[c] as u32, s[c] as u32).min(255) as u8);
    match mode {
        BlendMode::Normal => s,
        BlendMode::Darken => sep(|b, s| b.min(s)),
        BlendMode::Lighten => sep(|b, s| b.max(s)),
        BlendMode::Multiply => sep(|b, s| (b * s + 127) / 255),
        BlendMode::Screen => sep(|b, s| b + s - (b * s + 127) / 255),
        BlendMode::Add => sep(|b, s| b + s),
        BlendMode::Subtract => sep(|b, s| b.saturating_sub(s)),
        BlendMode::Hue => set_lum(set_sat(f(s), sat(f(b))), lum(f(b))),
        BlendMode::Saturation => set_lum(set_sat(f(b), sat(f(s))), lum(f(b))),
        BlendMode::Color => set_lum(f(s), lum(f(b))),
        BlendMode::Luminosity => set_lum(f(b), lum(f(s))),
        BlendMode::DarkerColor | BlendMode::LighterColor => {
            pick_color(mode == BlendMode::DarkerColor, b, s, lum(f(b)), lum(f(s)))
        }
        m => {
            let (b, s) = (f(b), f(s));
            [0, 1, 2].map(|c| (separable(m, b[c], s[c]) * 255.0).round() as u8)
        }
    }
}

/// Vivid light: color burn by twice the layer below middle gray, color
/// dodge above; a black layer gives black and a white one white, whatever
/// the backdrop (as in Photoshop's pictures).
fn vivid(b: f32, s: f32) -> f32 {
    if s < 0.5 {
        let x = 2.0 * s;
        if x <= 0.0 {
            0.0
        } else {
            (1.0 - (1.0 - b) / x).max(0.0)
        }
    } else {
        let x = 2.0 * s - 1.0;
        if x >= 1.0 {
            1.0
        } else {
            (b / (1.0 - x)).min(1.0)
        }
    }
}

/// Darker or lighter color: the layer's color or the backdrop's, whichever
/// is darker (lighter) by luminosity, as Photoshop picks it.
pub fn pick_color<T: Copy>(darker: bool, b: T, s: T, lum_b: f32, lum_s: f32) -> T {
    let s_wins = if darker { lum_s < lum_b } else { lum_s > lum_b };
    if s_wins { s } else { b }
}

/// The contrast and inversion modes, on 0..1 (W3C Compositing).
pub fn separable(mode: BlendMode, b: f32, s: f32) -> f32 {
    let hard = |b: f32, s: f32| {
        if s <= 0.5 {
            b * 2.0 * s
        } else {
            let s = 2.0 * s - 1.0;
            b + s - b * s
        }
    };
    let v = match mode {
        BlendMode::Overlay => hard(s, b),
        BlendMode::HardLight => hard(b, s),
        BlendMode::SoftLight => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 {
                    ((16.0 * b - 12.0) * b + 4.0) * b
                } else {
                    b.sqrt()
                };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        BlendMode::ColorDodge => {
            if b <= 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }
        BlendMode::ColorBurn => {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - b) / s).min(1.0)
            }
        }
        BlendMode::Difference => (b - s).abs(),
        BlendMode::Exclusion => b + s - 2.0 * b * s,
        BlendMode::LinearLight => b + 2.0 * s - 1.0,
        BlendMode::LinearBurn => b + s - 1.0,
        BlendMode::VividLight => vivid(b, s),
        BlendMode::PinLight => {
            if s < 0.5 {
                b.min(2.0 * s)
            } else {
                b.max(2.0 * s - 1.0)
            }
        }
        // Vivid light of the two the other way round, cut at half (fitted
        // on Photoshop's pictures: where one is black and the other white,
        // the backdrop wins).
        BlendMode::HardMix => {
            if vivid(s, b) >= 0.5 {
                1.0
            } else {
                0.0
            }
        }
        BlendMode::Divide => {
            if s <= 0.0 {
                if b <= 0.0 { 0.0 } else { 1.0 }
            } else {
                b / s
            }
        }
        _ => s,
    };
    v.clamp(0.0, 1.0)
}

// The W3C non-separable blend helpers, on 0..1 floats.
fn f(c: Rgb) -> [f32; 3] {
    c.map(|v| v as f32 / 255.0)
}

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn clip_color(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut c = c;
    if n < 0.0 && l - n > 1e-6 {
        c = c.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 && x - l > 1e-6 {
        c = c.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    c
}

fn set_lum(c: [f32; 3], l: f32) -> Rgb {
    let d = l - lum(c);
    clip_color(c.map(|v| v + d)).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    if mx - mn <= 1e-6 {
        return [0.0; 3];
    }
    c.map(|v| (v - mn) * s / (mx - mn))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photoshop_contrast_and_inversion_modes() {
        let at = |m, b: f32, s: f32| (separable(m, b, s) * 1000.0).round() / 1000.0;
        // Mid gray is neutral for overlay, soft and hard light.
        for m in [
            BlendMode::Overlay,
            BlendMode::SoftLight,
            BlendMode::HardLight,
            BlendMode::LinearLight,
        ] {
            assert_eq!(at(m, 0.3, 0.5), 0.3, "{m:?}");
        }
        // Linear light: the backdrop plus twice the layer's distance from
        // middle gray, cut at black and white.
        assert_eq!(at(BlendMode::LinearLight, 0.4, 0.6), 0.6);
        assert_eq!(at(BlendMode::LinearLight, 0.4, 0.3), 0.0);
        assert_eq!(at(BlendMode::LinearLight, 0.5, 1.0), 1.0);
        // #596, Photoshop's other modes.
        assert!((at(BlendMode::LinearBurn, 0.7, 0.6) - 0.3).abs() < 1e-6);
        assert_eq!(at(BlendMode::LinearBurn, 0.3, 0.4), 0.0);
        assert_eq!(at(BlendMode::PinLight, 0.6, 0.2), 0.4, "darker layer wins");
        assert_eq!(at(BlendMode::PinLight, 0.6, 0.7), 0.6, "else the backdrop");
        assert_eq!(at(BlendMode::HardMix, 0.6, 0.4), 1.0);
        assert_eq!(at(BlendMode::HardMix, 0.6, 0.3), 0.0);
        assert_eq!(at(BlendMode::Divide, 0.3, 0.6), 0.5);
        assert_eq!(at(BlendMode::Divide, 0.3, 0.0), 1.0);
        assert_eq!(at(BlendMode::VividLight, 0.5, 0.5), 0.5);
        assert_eq!(at(BlendMode::VividLight, 0.5, 0.25), 0.0, "burn by 0.5");
        assert_eq!(at(BlendMode::VividLight, 0.25, 0.75), 0.5, "dodge by 0.5");
        // Photoshop's edges: a black or white layer wins in Vivid light, the
        // backdrop in Hard mix.
        assert_eq!(at(BlendMode::VividLight, 1.0, 0.0), 0.0);
        assert_eq!(at(BlendMode::VividLight, 0.0, 1.0), 1.0);
        assert_eq!(at(BlendMode::HardMix, 1.0, 0.0), 1.0);
        assert_eq!(at(BlendMode::HardMix, 0.0, 1.0), 0.0);
        // Darker and lighter color pick a whole color, by its total.
        let pick = |m| crate::engine::layers::blend_f(m, [0.9, 0.1, 0.1], [0.3, 0.3, 0.3]);
        assert_eq!(
            pick(BlendMode::DarkerColor),
            [0.3, 0.3, 0.3],
            "luminosity 0.3 against 0.34"
        );
        assert_eq!(pick(BlendMode::LighterColor), [0.9, 0.1, 0.1]);
        // Overlay keeps the base's black and white; hard light the source's.
        assert_eq!(at(BlendMode::Overlay, 0.0, 0.9), 0.0);
        assert_eq!(at(BlendMode::HardLight, 0.5, 1.0), 1.0);
        assert_eq!(at(BlendMode::ColorDodge, 0.5, 0.5), 1.0);
        assert_eq!(at(BlendMode::ColorBurn, 0.5, 0.5), 0.0);
        assert_eq!(at(BlendMode::Difference, 0.2, 0.7), 0.5);
        assert_eq!(at(BlendMode::Exclusion, 1.0, 0.25), 0.75);
        assert_eq!(
            BlendMode::from_name("soft_light"),
            Some(BlendMode::SoftLight)
        );
        assert_eq!(
            BlendMode::from_name("Color Dodge"),
            Some(BlendMode::ColorDodge)
        );
    }

    fn one(c: Rgb) -> Image {
        Image::new(1, 1, c)
    }

    #[test]
    fn normal_full_opacity_is_the_result() {
        let r = Mix::default().apply(&one([10, 20, 30]), one([200, 100, 50]));
        assert_eq!(r.get(0, 0), [200, 100, 50]);
    }

    #[test]
    fn half_opacity_mixes() {
        let m = Mix {
            mode: BlendMode::Normal,
            opacity: 50,
        };
        assert_eq!(
            m.apply(&one([0, 0, 0]), one([200, 100, 50])).get(0, 0),
            [100, 50, 25]
        );
    }

    #[test]
    fn darken_and_lighten() {
        let base = one([100, 200, 50]);
        let res = one([150, 100, 50]);
        let m = |mode| Mix { mode, opacity: 100 };
        assert_eq!(
            m(BlendMode::Darken).apply(&base, res.clone()).get(0, 0),
            [100, 100, 50]
        );
        assert_eq!(
            m(BlendMode::Lighten).apply(&base, res).get(0, 0),
            [150, 200, 50]
        );
    }

    #[test]
    fn luminosity_keeps_gray_gray() {
        let m = Mix {
            mode: BlendMode::Luminosity,
            opacity: 100,
        };
        let r = m.apply(&one([128, 128, 128]), one([200, 50, 50])).get(0, 0);
        assert!(r[0] == r[1] && r[1] == r[2], "{r:?}");
    }

    #[test]
    fn color_on_gray_gives_the_color_at_its_brightness() {
        let m = Mix {
            mode: BlendMode::Color,
            opacity: 100,
        };
        let r = m.apply(&one([128, 128, 128]), one([255, 0, 0])).get(0, 0);
        assert!(r[0] > r[1] && r[1] == r[2], "{r:?}");
    }
}
