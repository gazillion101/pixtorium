//! UX-153: Photoshop's curves presets (`.acv`), read into the
//! points Pixtorium's Curves operation takes.
//!
//! The file is big-endian: a version (u16, 1 or 4), the number of curves
//! (u16), then per curve its point count (u16) and that many pairs of
//! (output, input) as u16 each, 0..=255. Version 4 appends more data
//! after the curves (curve names), which is ignored.

/// One curve of a preset: which channel it is for and its points as
/// `[input, output]`, 0..=255, as the Curves operation takes them.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetCurve {
    /// "all" (the composite), "red", "green" or "blue".
    pub channel: &'static str,
    pub points: Vec<[u8; 2]>,
}

/// The curves of an `.acv` file that change something: the composite and
/// the red, green and blue ones (the file's first four), without the
/// identity ones. Extra curves (alpha, spot) are ignored.
pub fn parse_acv(bytes: &[u8]) -> Result<Vec<PresetCurve>, String> {
    let u16_at = |o: usize| -> Result<u16, String> {
        let b: [u8; 2] = bytes
            .get(o..o + 2)
            .ok_or("this file is cut short")?
            .try_into()
            .unwrap();
        Ok(u16::from_be_bytes(b))
    };
    let version = u16_at(0).map_err(|_| "this isn't a Curves file (.acv)".to_string())?;
    if version != 1 && version != 4 {
        return Err("this isn't a Curves file (.acv)".into());
    }
    let count = u16_at(2)? as usize;
    if count == 0 || count > 64 {
        return Err("this curves file has no usable curves".into());
    }
    let mut at = 4;
    let mut out = Vec::new();
    for k in 0..count {
        let n = u16_at(at)? as usize;
        at += 2;
        if !(2..=19).contains(&n) {
            return Err(format!(
                "curve {} has {n} points (2 to 19 are allowed)",
                k + 1
            ));
        }
        let mut pts = Vec::with_capacity(n);
        for _ in 0..n {
            let (output, input) = (u16_at(at)?, u16_at(at + 2)?);
            at += 4;
            if input > 255 || output > 255 {
                return Err(format!("curve {} has a point outside 0 to 255", k + 1));
            }
            pts.push([input as u8, output as u8]);
        }
        let channel = match k {
            0 => "all",
            1 => "red",
            2 => "green",
            3 => "blue",
            _ => continue,
        };
        pts.sort_by_key(|p| p[0]);
        pts.dedup_by_key(|p| p[0]);
        let identity = pts.iter().all(|p| p[0] == p[1]);
        if !identity && pts.len() >= 2 {
            out.push(PresetCurve {
                channel,
                points: pts,
            });
        }
    }
    Ok(out)
}

/// UX-156: one set of a Photoshop levels preset (`.alv`), in the
/// values the Levels operation takes.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetLevels {
    /// "rgb" (the master set), "red", "green" or "blue".
    pub channel: &'static str,
    pub in_black: u8,
    pub in_white: u8,
    pub gamma: f64,
    pub out_black: u8,
    pub out_white: u8,
}

/// The sets of an `.alv` file that change something: the master set and the
/// red, green and blue ones (Photoshop's sets 1 to 4). The file is
/// big-endian: a version (u16, 2) and 29 records of five u16: input floor,
/// input ceiling, output floor, output ceiling, gamma times 100. Sets 5 to
/// 29 (more channels, reserved ones) and a trailing CS extension are ignored.
pub fn parse_alv(bytes: &[u8]) -> Result<Vec<PresetLevels>, String> {
    let u16_at = |o: usize| -> Option<u16> {
        Some(u16::from_be_bytes(bytes.get(o..o + 2)?.try_into().ok()?))
    };
    let version = u16_at(0).ok_or("this isn't a Levels file (.alv)")?;
    if version != 2 {
        return Err("this isn't a Levels file (.alv)".into());
    }
    if bytes.len() < 2 + 29 * 10 {
        return Err("this levels file is cut short".into());
    }
    let mut out = Vec::new();
    for (k, channel) in ["rgb", "red", "green", "blue"].into_iter().enumerate() {
        let at = 2 + k * 10;
        let v = |j: usize| u16_at(at + 2 * j).unwrap_or(0);
        let (ib, iw, ob, ow, g) = (v(0), v(1), v(2), v(3), v(4));
        if ib > 255 || iw > 255 || ob > 255 || ow > 255 || iw <= ib {
            return Err(format!(
                "set {} of this levels file has values outside the ranges Photoshop writes",
                k + 1
            ));
        }
        let gamma = (g as f64 / 100.0).clamp(0.1, 9.99);
        let identity = ib == 0 && iw == 255 && ob == 0 && ow == 255 && (gamma - 1.0).abs() < 0.005;
        if !identity {
            out.push(PresetLevels {
                channel,
                in_black: (ib as u8).min(253),
                in_white: (iw as u8).max(2),
                gamma,
                out_black: ob as u8,
                out_white: ow as u8,
            });
        }
    }
    Ok(out)
}

/// UX-157: a Lightroom preset (`.xmp`, Camera Raw settings as
/// `crs:` attributes), read as Pixtorium adjustment layers.
#[derive(Clone, Debug, PartialEq)]
pub struct LightroomPreset {
    /// The preset's own name (`crs:Name`), when it has one.
    pub name: Option<String>,
    /// Adjustments to add, bottom first: the operation and its parameters.
    pub layers: Vec<(&'static str, serde_json::Map<String, serde_json::Value>)>,
    /// What the preset holds that Pixtorium does not apply (named in words).
    pub left_out: Vec<&'static str>,
}

/// The `crs:` attributes of a preset: (name without the prefix, value).
fn crs_attributes(text: &str) -> Vec<(String, String)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(at) = text[i..].find("crs:") {
        let start = i + at + 4;
        i = start;
        let end = start
            + text[start..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(text.len() - start);
        if end == start || b.get(end) != Some(&b'=') {
            continue;
        }
        let Some(&q) = b.get(end + 1) else { break };
        if q != b'"' && q != b'\'' {
            continue;
        }
        let vstart = end + 2;
        let Some(len) = text[vstart..].find(q as char) else {
            break;
        };
        out.push((
            text[start..end].to_string(),
            text[vstart..vstart + len].to_string(),
        ));
        i = vstart + len;
    }
    out
}

/// A preset's settings as Pixtorium layers: Light (exposure, contrast,
/// highlights, shadows, whites, blacks), Clarity, Vibrance and Saturation,
/// Vignette and Grain, from the 2012 process version's attributes. Tone
/// curves, HSL, white balance, color grading, sharpening, noise reduction
/// and profiles are named in `left_out`. An old-process preset (no `...2012`
/// settings) or a file with no `crs:` settings is refused with the reason.
pub fn parse_lightroom_xmp(text: &str) -> Result<LightroomPreset, String> {
    let attrs = crs_attributes(text);
    if attrs.is_empty() {
        return Err(
            "this is not a Lightroom preset (.xmp): it has no Camera Raw (crs:) settings".into(),
        );
    }
    let get = |name: &str| {
        attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let num = |name: &str| get(name).and_then(|v| v.trim().parse::<f64>().ok());
    if !attrs.iter().any(|(n, _)| n.ends_with("2012")) {
        return Err(
            "this preset uses the older (2010) process version, whose settings mean something different; save it again in a current Lightroom".into(),
        );
    }
    let mut layers: Vec<(&'static str, serde_json::Map<String, serde_json::Value>)> = Vec::new();
    let map = |v: serde_json::Value| v.as_object().cloned().unwrap_or_default();
    let nz = |x: Option<f64>| x.filter(|v| v.abs() > 1e-9);
    // Light
    let (ex, co, hi, sh, wh, bl) = (
        nz(num("Exposure2012")),
        nz(num("Contrast2012")),
        nz(num("Highlights2012")),
        nz(num("Shadows2012")),
        nz(num("Whites2012")),
        nz(num("Blacks2012")),
    );
    if [ex, co, hi, sh, wh, bl].iter().any(|v| v.is_some()) {
        let c = |v: Option<f64>| v.unwrap_or(0.0).round().clamp(-100.0, 100.0) as i64;
        layers.push((
            "light",
            map(serde_json::json!({
                "exposure": ex.unwrap_or(0.0).clamp(-4.0, 4.0),
                "contrast": c(co), "highlights": c(hi), "shadows": c(sh),
                "whites": c(wh), "blacks": c(bl),
            })),
        ));
    }
    if let Some(v) = nz(num("Clarity2012")) {
        layers.push((
            "clarity",
            map(serde_json::json!({"amount": v.round().clamp(-100.0, 100.0) as i64})),
        ));
    }
    let (vib, sat) = (nz(num("Vibrance")), nz(num("Saturation")));
    if vib.is_some() || sat.is_some() {
        let c = |v: Option<f64>| v.unwrap_or(0.0).round().clamp(-100.0, 100.0) as i64;
        layers.push((
            "vibrance",
            map(serde_json::json!({"vibrance": c(vib), "saturation": c(sat)})),
        ));
    }
    if let Some(v) = nz(num("PostCropVignetteAmount")) {
        let mid = num("PostCropVignetteMidpoint")
            .unwrap_or(50.0)
            .round()
            .clamp(0.0, 100.0) as i64;
        layers.push((
            "vignette",
            map(serde_json::json!({"amount": v.round().clamp(-100.0, 100.0) as i64, "size": mid})),
        ));
    }
    if let Some(v) = nz(num("GrainAmount")) {
        let size = (num("GrainSize").unwrap_or(25.0) / 10.0)
            .round()
            .clamp(1.0, 10.0) as i64;
        let rough = num("GrainFrequency")
            .unwrap_or(50.0)
            .round()
            .clamp(0.0, 100.0) as i64;
        layers.push((
            "grain",
            map(serde_json::json!({"amount": v.round().clamp(0.0, 100.0) as i64, "size": size, "roughness": rough})),
        ));
    }
    let has = |prefixes: &[&str]| {
        attrs.iter().any(|(n, v)| {
            prefixes.iter().any(|p| n.starts_with(p))
                && v.trim()
                    .parse::<f64>()
                    .map_or(!v.trim().is_empty() && v != "False", |x| x != 0.0)
        })
    };
    let mut left_out = Vec::new();
    if attrs.iter().any(|(n, _)| n.starts_with("ToneCurvePV2012")) {
        left_out.push(crate::i18n::n_("the tone curve"));
    }
    if has(&[
        "HueAdjustment",
        "SaturationAdjustment",
        "LuminanceAdjustment",
    ]) {
        left_out.push(crate::i18n::n_("the HSL colors"));
    }
    if has(&["Temperature", "Tint"]) {
        left_out.push(crate::i18n::n_("the white balance"));
    }
    if has(&["SplitToning", "ColorGrade"]) {
        left_out.push(crate::i18n::n_("the color grading"));
    }
    if has(&[
        "Sharpness",
        "SharpenRadius",
        "SharpenDetail",
        "SharpenEdgeMasking",
    ]) {
        left_out.push(crate::i18n::n_("the sharpening"));
    }
    if has(&["LuminanceSmoothing", "ColorNoiseReduction"]) {
        left_out.push(crate::i18n::n_("the noise reduction"));
    }
    if get("LookTable").is_some() || get("CameraProfile").is_some() {
        left_out.push(crate::i18n::n_("the camera profile or look table"));
    }
    Ok(LightroomPreset {
        name: get("Name").map(str::to_string),
        layers,
        left_out,
    })
}

/// UX-167: one gradient of a Photoshop gradients file (.grd), as the
/// stops the Gradient map operation takes: `[position 0..100, red, green,
/// blue]`, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetGradient {
    pub name: String,
    pub stops: Vec<[f64; 4]>,
    /// What was not kept, in words.
    pub notes: Vec<&'static str>,
}

/// The most stops the Gradient map takes.
const MAX_STOPS: usize = 64;

fn hsb_to_rgb(h: f64, s: f64, v: f64) -> [f64; 3] {
    let (s, v) = ((s / 100.0).clamp(0.0, 1.0), (v / 100.0).clamp(0.0, 1.0));
    let h = (h.rem_euclid(360.0)) / 60.0;
    let (c, k) = (v * s, h.floor() as i32);
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, b) = match k {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [(r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0]
}

/// A color stop's color: RGB, gray, HSB and CMYK (the plain conversion, not
/// a press profile's), else mid gray with a note.
fn gradient_stop_color(
    c: &super::descriptor::Descriptor,
    notes: &mut Vec<&'static str>,
) -> [f64; 3] {
    let n = |k: &str| c.num(k).unwrap_or(0.0);
    match c.class.as_str() {
        "RGBC" => [n("Rd  "), n("Grn "), n("Bl  ")],
        "Grsc" => [255.0 - n("Gry ") * 2.55; 3],
        "HSBC" => hsb_to_rgb(n("H   "), n("Strt"), n("Brgh")),
        "CMYC" => {
            let k = 1.0 - n("Blck") / 100.0;
            [
                255.0 * (1.0 - n("Cyn ") / 100.0) * k,
                255.0 * (1.0 - n("Mgnt") / 100.0) * k,
                255.0 * (1.0 - n("Ylw ") / 100.0) * k,
            ]
        }
        _ => {
            let note = crate::i18n::n_(
                "a color stop in a color model that is not read (Lab, book colors) is mid gray",
            );
            if !notes.contains(&note) {
                notes.push(note);
            }
            [128.0; 3]
        }
    }
}

/// Reads a Photoshop gradients file (.grd, version 5): the gradients with
/// custom stops, each as Gradient map stops. Transparency stops are not
/// kept; foreground and background color stops are black and white; noise
/// gradients are left out. All said in each gradient's notes or the error.
pub fn parse_grd(b: &[u8]) -> Result<Vec<PresetGradient>, String> {
    if b.len() < 6 || &b[..4] != b"8BGR" {
        return Err("not a Photoshop gradients file (.grd)".into());
    }
    let version = u16::from_be_bytes([b[4], b[5]]);
    if version != 5 {
        return Err(format!(
            "a Photoshop gradients file of version {version}; only version 5 (Photoshop 6 and later) is read"
        ));
    }
    let root = super::descriptor::read_versioned(&b[6..]).ok_or("the gradients file is damaged")?;
    let list = root.list("GrdL").ok_or("the file holds no gradient list")?;
    let mut out = Vec::new();
    let mut noise = 0usize;
    for item in list {
        let Some(item) = item.as_obj() else { continue };
        let g = item.obj("Grad").unwrap_or(item);
        if g.enumerated("GrdF") == Some("ClNs") {
            noise += 1;
            continue;
        }
        let mut notes: Vec<&'static str> = Vec::new();
        let mut stops: Vec<[f64; 4]> = Vec::new();
        for c in g.list("Clrs").unwrap_or(&[]) {
            let Some(c) = c.as_obj() else { continue };
            let pos = (c.num("Lctn").unwrap_or(0.0) / 4096.0 * 100.0).clamp(0.0, 100.0);
            let rgb = match c.enumerated("Type") {
                Some("BckC") => {
                    notes.push(crate::i18n::n_("a background color stop is white"));
                    [255.0; 3]
                }
                Some("FrgC") => {
                    notes.push(crate::i18n::n_("a foreground color stop is black"));
                    [0.0; 3]
                }
                _ => match c.obj("Clr ") {
                    Some(color) => gradient_stop_color(color, &mut notes),
                    None => continue,
                },
            };
            stops.push([
                pos,
                rgb[0].round().clamp(0.0, 255.0),
                rgb[1].round().clamp(0.0, 255.0),
                rgb[2].round().clamp(0.0, 255.0),
            ]);
        }
        if stops.is_empty() {
            continue;
        }
        stops.sort_by(|a, b| a[0].total_cmp(&b[0]));
        if stops.len() > MAX_STOPS {
            stops.truncate(MAX_STOPS);
            notes.push(crate::i18n::n_("only the first 64 color stops are kept"));
        }
        let transparent = g
            .list("Trns")
            .unwrap_or(&[])
            .iter()
            .filter_map(|t| t.as_obj())
            .any(|t| t.num("Opct").is_some_and(|o| o < 99.5));
        if transparent {
            notes.push(crate::i18n::n_("transparency stops are not kept"));
        }
        notes.dedup();
        out.push(PresetGradient {
            name: g.text("Nm  ").unwrap_or("Gradient").trim().to_string(),
            stops,
            notes,
        });
    }
    if out.is_empty() {
        return Err(if noise > 0 {
            "the file holds only noise gradients, which are not read".into()
        } else {
            "the file holds no gradients with color stops".into()
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An .acv: version, then for each curve its (output, input) pairs.
    fn acv(version: u16, curves: &[&[(u16, u16)]]) -> Vec<u8> {
        let mut b = version.to_be_bytes().to_vec();
        b.extend((curves.len() as u16).to_be_bytes());
        for c in curves {
            b.extend((c.len() as u16).to_be_bytes());
            for (out, inp) in *c {
                b.extend(out.to_be_bytes());
                b.extend(inp.to_be_bytes());
            }
        }
        b
    }

    /// UX-153: the pairs are (output, input) in the file and come back as
    /// [input, output]; identity curves are dropped; channels follow the
    /// file's order; extra curves are ignored; both versions read.
    #[test]
    fn acv_curves_are_read_as_input_output() {
        let id: &[(u16, u16)] = &[(0, 0), (255, 255)];
        let s: &[(u16, u16)] = &[(0, 0), (60, 90), (200, 170), (255, 255)];
        let b = acv(1, &[s, id, &[(0, 0), (255, 200)], id, s]);
        let c = parse_acv(&b).unwrap();
        assert_eq!(c.len(), 2, "{c:?}");
        assert_eq!(c[0].channel, "all");
        assert_eq!(c[0].points, vec![[0, 0], [90, 60], [170, 200], [255, 255]]);
        assert_eq!(c[1].channel, "green");
        assert_eq!(
            c[1].points,
            vec![[0, 0], [200, 255]],
            "output 255, input 200"
        );
        let mut v4 = acv(4, &[s]);
        v4.extend([0, 1, 2, 3, 4, 5]); // trailing extended data
        assert_eq!(parse_acv(&v4).unwrap().len(), 1);
        assert_eq!(parse_acv(&acv(1, &[id, id, id, id])).unwrap(), vec![]);
    }

    #[test]
    fn bad_acv_files_say_why() {
        assert!(parse_acv(b"").unwrap_err().contains("isn't a Curves file"));
        assert_eq!(
            parse_acv(&acv(2, &[&[(0, 0), (1, 1)]])).unwrap_err(),
            "this isn't a Curves file (.acv)"
        );
        let good = acv(1, &[&[(0, 0), (60, 90), (255, 255)]]);
        for cut in 0..good.len() - 1 {
            assert!(parse_acv(&good[..cut]).is_err(), "cut at {cut}");
        }
        assert!(
            parse_acv(&acv(1, &[&[(0, 0), (300, 1)]]))
                .unwrap_err()
                .contains("outside 0 to 255")
        );
        assert!(
            parse_acv(&acv(1, &[&[(5, 5)]]))
                .unwrap_err()
                .contains("points")
        );
        assert!(
            parse_acv(&[0, 1, 0, 0])
                .unwrap_err()
                .contains("no usable curves")
        );
    }

    /// An .alv: version 2, then 29 records of (in floor, in ceiling, out
    /// floor, out ceiling, gamma x 100); `sets` fill the first records.
    fn alv(version: u16, sets: &[(u16, u16, u16, u16, u16)]) -> Vec<u8> {
        let mut b = version.to_be_bytes().to_vec();
        for k in 0..29 {
            let (a, c, d, e, g) = sets.get(k).copied().unwrap_or((0, 255, 0, 255, 100));
            for v in [a, c, d, e, g] {
                b.extend(v.to_be_bytes());
            }
        }
        b
    }

    /// UX-156: sets 1 to 4 are the master, red, green and blue ones; the
    /// gamma is read as hundredths; identity sets are dropped; later sets and
    /// a CS extension after the 29 records are ignored.
    #[test]
    fn alv_sets_are_read_as_levels() {
        let b = alv(
            2,
            &[
                (10, 240, 0, 255, 120),
                (0, 255, 0, 255, 100),
                (5, 250, 20, 230, 85),
                (0, 255, 0, 255, 100),
                (30, 200, 0, 255, 150), // channel 4: ignored
            ],
        );
        let l = parse_alv(&b).unwrap();
        assert_eq!(l.len(), 2, "{l:?}");
        assert_eq!(
            l[0],
            PresetLevels {
                channel: "rgb",
                in_black: 10,
                in_white: 240,
                gamma: 1.2,
                out_black: 0,
                out_white: 255
            }
        );
        assert_eq!(
            l[1],
            PresetLevels {
                channel: "green",
                in_black: 5,
                in_white: 250,
                gamma: 0.85,
                out_black: 20,
                out_white: 230
            }
        );
        let mut ext = b.clone();
        ext.extend(b"Lvls");
        ext.extend(3u16.to_be_bytes());
        ext.extend(29u16.to_be_bytes());
        assert_eq!(parse_alv(&ext).unwrap().len(), 2);
        assert_eq!(parse_alv(&alv(2, &[])).unwrap(), vec![]);
    }

    #[test]
    fn bad_alv_files_say_why() {
        assert!(parse_alv(b"").unwrap_err().contains("isn't a Levels file"));
        // A PNG's first bytes are no version (it said "version is 35152").
        assert_eq!(
            parse_alv(b"\x89PNG\r\n\x1a\n").unwrap_err(),
            "this isn't a Levels file (.alv)"
        );
        let good = alv(2, &[(10, 240, 0, 255, 120)]);
        for cut in 0..good.len() - 1 {
            assert!(parse_alv(&good[..cut]).is_err(), "cut at {cut}");
        }
        assert!(
            parse_alv(&alv(2, &[(200, 100, 0, 255, 100)]))
                .unwrap_err()
                .contains("outside the ranges")
        );
        assert!(
            parse_alv(&alv(2, &[(0, 300, 0, 255, 100)]))
                .unwrap_err()
                .contains("outside the ranges")
        );
        // A wild gamma is clamped to Photoshop's range, not refused.
        assert_eq!(
            parse_alv(&alv(2, &[(0, 255, 0, 255, 5000)])).unwrap()[0].gamma,
            9.99
        );
    }

    /// UX-157: a Lightroom 2012-process preset becomes Light, Clarity,
    /// Vibrance, Vignette and Grain layers; what it holds beyond is named;
    /// an old-process or non-preset file is refused with the reason.
    #[test]
    fn lightroom_presets_become_layers() {
        let xmp = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF><rdf:Description
          crs:PresetType="Normal" crs:Name="Matte film" crs:ProcessVersion="11.0"
          crs:Exposure2012="+0.35" crs:Contrast2012="-12" crs:Highlights2012="-40"
          crs:Shadows2012="+25" crs:Whites2012="0" crs:Blacks2012="+18"
          crs:Clarity2012="-10" crs:Vibrance="+15" crs:Saturation="-8"
          crs:PostCropVignetteAmount="-22" crs:PostCropVignetteMidpoint="40"
          crs:GrainAmount="25" crs:GrainSize="30" crs:GrainFrequency="60"
          crs:Temperature="5200" crs:Tint="+4" crs:SaturationAdjustmentBlue="-20"
          crs:Sharpness="40" crs:HueAdjustmentRed="0"
          crs:ToneCurvePV2012="..."/></rdf:RDF></x:xmpmeta>"#;
        let p = parse_lightroom_xmp(xmp).unwrap();
        assert_eq!(p.name.as_deref(), Some("Matte film"));
        let ops: Vec<&str> = p.layers.iter().map(|(o, _)| *o).collect();
        assert_eq!(ops, ["light", "clarity", "vibrance", "vignette", "grain"]);
        let light = &p.layers[0].1;
        assert_eq!(light["exposure"], 0.35);
        assert_eq!(light["highlights"], -40);
        assert_eq!(light["shadows"], 25);
        assert_eq!(light["whites"], 0);
        assert_eq!(light["blacks"], 18);
        assert_eq!(p.layers[1].1["amount"], -10);
        assert_eq!(p.layers[2].1["saturation"], -8);
        assert_eq!(p.layers[3].1["size"], 40);
        assert_eq!(
            p.layers[4].1["size"], 3,
            "grain size 30 of 100 maps to 3 of 10"
        );
        assert_eq!(
            p.left_out,
            [
                "the tone curve",
                "the HSL colors",
                "the white balance",
                "the sharpening"
            ]
        );
        // Single quotes, and values of zero add nothing.
        let q = parse_lightroom_xmp("<d crs:Contrast2012='+10' crs:Exposure2012='0'/>").unwrap();
        assert_eq!(q.layers.len(), 1);
        assert_eq!(q.layers[0].1["contrast"], 10);
        assert!(q.left_out.is_empty());
        // Only zeros: no layers, still a preset.
        assert!(
            parse_lightroom_xmp("<d crs:Contrast2012=\"0\"/>")
                .unwrap()
                .layers
                .is_empty()
        );
    }

    #[test]
    fn bad_lightroom_files_say_why() {
        assert!(
            parse_lightroom_xmp("")
                .unwrap_err()
                .contains("not a Lightroom preset")
        );
        assert!(
            parse_lightroom_xmp("<x:xmpmeta><dc:title>hi</dc:title></x:xmpmeta>")
                .unwrap_err()
                .contains("no Camera Raw")
        );
        let old =
            parse_lightroom_xmp("<d crs:Exposure=\"+0.5\" crs:Contrast=\"+20\"/>").unwrap_err();
        assert!(old.contains("older (2010) process"), "{old}");
        // Garbage inside never panics.
        for t in [
            "crs:",
            "crs:A",
            "crs:A=",
            "crs:A=\"",
            "crs:Exposure2012=\"x\"",
            "<crs:",
            "crs:=\"1\"",
        ] {
            let _ = parse_lightroom_xmp(t);
        }
    }

    /// QA: thousands of deterministic mutations (flipped bytes, cuts,
    /// duplicated and removed runs) of valid .acv, .alv and Lightroom files
    /// never make a reader panic or hang, and anything accepted is within
    /// the ranges the operations take.
    #[test]
    fn mutated_preset_files_never_panic() {
        let acv_bytes = acv(
            4,
            &[
                &[(0, 0), (60, 90), (200, 170), (255, 255)],
                &[(0, 0), (255, 200)],
            ],
        );
        let alv_bytes = alv(2, &[(10, 240, 0, 255, 120), (0, 255, 20, 230, 85)]);
        let xmp = br#"<x:xmpmeta><rdf:Description crs:Name="A" crs:Exposure2012="+0.35" crs:Contrast2012="-12" crs:Highlights2012="-40" crs:Vibrance="+15" crs:PostCropVignetteAmount="-22" crs:GrainAmount="25" crs:Temperature="5200" crs:ToneCurvePV2012="x"/></x:xmpmeta>"#.to_vec();
        let mut state = 0x9E3779B97F4A7C15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for (kind, seed) in [(0, &acv_bytes), (1, &alv_bytes), (2, &xmp)] {
            for _ in 0..4000 {
                let mut b = seed.clone();
                for _ in 0..1 + next() % 4 {
                    let at = (next() as usize) % b.len();
                    match next() % 5 {
                        0 => b[at] ^= 1 << (next() % 8),
                        1 => b[at] = (next() & 0xFF) as u8,
                        2 => b.truncate(at.max(1)),
                        3 => {
                            let end = (at + 1 + (next() as usize) % 12).min(b.len());
                            let run = b[at..end].to_vec();
                            b.splice(at..at, run);
                        }
                        _ => {
                            let n = (next() as usize) % 8;
                            b.drain(at..(at + n).min(b.len()));
                        }
                    }
                    if b.is_empty() {
                        b.push(0);
                    }
                }
                match kind {
                    0 => {
                        for c in parse_acv(&b).unwrap_or_default() {
                            assert!(
                                c.points.len() >= 2
                                    && c.points.windows(2).all(|w| w[0][0] < w[1][0]),
                                "{c:?}"
                            );
                        }
                    }
                    1 => {
                        for l in parse_alv(&b).unwrap_or_default() {
                            assert!(
                                l.in_black <= 253 && l.in_white >= 2 && l.in_white > l.in_black,
                                "{l:?}"
                            );
                            assert!((0.1..=9.99).contains(&l.gamma), "{l:?}");
                        }
                    }
                    _ => {
                        if let Ok(p) = parse_lightroom_xmp(&String::from_utf8_lossy(&b)) {
                            for (op, params) in &p.layers {
                                let o =
                                    crate::engine::catalog::find(op).expect("a known operation");
                                crate::engine::catalog::check(o, params)
                                    .expect("parameters in range");
                            }
                        }
                    }
                }
            }
        }
    }

    const GRD: &[u8] = include_bytes!("../../tests/data/gradients.grd");

    /// UX-167: a Photoshop gradients file gives its custom-stop gradients as
    /// Gradient map stops; foreground and background stops, transparency and
    /// noise gradients are said, not guessed.
    #[test]
    fn grd_gradients_become_gradient_map_stops() {
        let g = parse_grd(GRD).unwrap();
        assert_eq!(g.len(), 2, "the noise gradient is left out");
        assert_eq!(g[0].name, "Sunset");
        assert_eq!(
            g[0].stops,
            vec![
                [0.0, 255.0, 0.0, 0.0],
                [50.0, 255.0, 128.0, 0.0],
                [100.0, 255.0, 255.0, 0.0]
            ]
        );
        assert!(g[0].notes.is_empty(), "{:?}", g[0].notes);
        assert_eq!(g[1].name, "Foreground to Background");
        assert_eq!(
            g[1].stops,
            vec![[0.0, 0.0, 0.0, 0.0], [100.0, 255.0, 255.0, 255.0]]
        );
        let notes = g[1].notes.join("; ");
        assert!(
            notes.contains("foreground")
                && notes.contains("background")
                && notes.contains("transparency"),
            "{notes}"
        );
    }

    /// The other color models, and the stops' order.
    #[test]
    fn grd_color_models_convert() {
        assert_eq!(hsb_to_rgb(120.0, 100.0, 100.0), [0.0, 255.0, 0.0]);
        assert_eq!(hsb_to_rgb(0.0, 0.0, 50.0).map(|v| v.round()), [128.0; 3]);
        assert_eq!(
            hsb_to_rgb(240.0, 100.0, 100.0).map(|v| v.round()),
            [0.0, 0.0, 255.0]
        );
        let mut notes = Vec::new();
        use super::super::descriptor::{Descriptor, Value};
        let cmyk = Descriptor {
            class: "CMYC".into(),
            items: vec![
                ("Cyn ".into(), Value::Num(0.0)),
                ("Mgnt".into(), Value::Num(100.0)),
                ("Ylw ".into(), Value::Num(100.0)),
                ("Blck".into(), Value::Num(0.0)),
            ],
        };
        assert_eq!(gradient_stop_color(&cmyk, &mut notes), [255.0, 0.0, 0.0]);
        let lab = Descriptor {
            class: "LbCl".into(),
            items: vec![],
        };
        assert_eq!(gradient_stop_color(&lab, &mut notes), [128.0; 3]);
        assert_eq!(notes.len(), 1, "Lab is said once");
    }

    /// Wrong and damaged files say so; mutations never panic.
    #[test]
    fn grd_errors_and_damage() {
        assert!(
            parse_grd(b"RIFF....")
                .unwrap_err()
                .contains("not a Photoshop gradients")
        );
        let mut v3 = GRD.to_vec();
        v3[5] = 3;
        assert!(parse_grd(&v3).unwrap_err().contains("version 3"));
        for n in 0..GRD.len() {
            let _ = parse_grd(&GRD[..n]);
        }
        let mut state = 0x2545F4914F6CDD1Du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..3000 {
            let mut b = GRD.to_vec();
            for _ in 0..1 + next() % 4 {
                let at = (next() as usize) % b.len();
                b[at] = (next() & 0xFF) as u8;
            }
            if let Ok(list) = parse_grd(&b) {
                for g in list {
                    assert!(!g.stops.is_empty() && g.stops.len() <= MAX_STOPS);
                    assert!(g.stops.windows(2).all(|w| w[0][0] <= w[1][0]));
                    assert!(g.stops.iter().all(|s| (0.0..=100.0).contains(&s[0])
                        && s[1..].iter().all(|c| (0.0..=255.0).contains(c))));
                }
            }
        }
    }
}
