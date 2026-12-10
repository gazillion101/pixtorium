//! OpenRaster (.ora): layered images, as GIMP, Krita and MyPaint read and
//! write them. A zip with `mimetype`, `stack.xml` (layers, top first), one
//! PNG per layer, `mergedimage.png` and a thumbnail.
//!
//! What OpenRaster has no words for is kept in `pixtorium:` attributes:
//! adjustment layers (their operation and parameters; other programs see
//! an empty layer) and masks (other programs see the layer with its mask
//! applied; Pixtorium reads the unmasked pixels and the mask back).

use std::io::{Cursor, Read, Write};

use serde_json::{Map, Value};
use zip::write::SimpleFileOptions;

use super::{Error, Result};
use crate::core::{Image, Mask};
use crate::engine::blend::BlendMode;
use crate::engine::catalog;
use crate::engine::layers::{Content, Layer, LayerData, Stack};

const MIMETYPE: &str = "image/openraster";

/// Is this an OpenRaster file (a zip whose first entry says so)?
pub fn is_ora(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") && bytes.get(30..38) == Some(b"mimetype") && {
        let s = &bytes[38..bytes.len().min(38 + MIMETYPE.len() + 4)];
        s.windows(MIMETYPE.len()).any(|w| w == MIMETYPE.as_bytes())
    }
}

fn op_name(m: BlendMode) -> &'static str {
    match m {
        BlendMode::Normal => "svg:src-over",
        BlendMode::Darken => "svg:darken",
        BlendMode::Lighten => "svg:lighten",
        BlendMode::Multiply => "svg:multiply",
        BlendMode::Screen => "svg:screen",
        BlendMode::Add => "svg:plus",
        // Not in OpenRaster; other programs fall back to Normal.
        BlendMode::Subtract => "pixtorium:subtract",
        BlendMode::Hue => "svg:hue",
        BlendMode::Saturation => "svg:saturation",
        BlendMode::Color => "svg:color",
        BlendMode::Luminosity => "svg:luminosity",
        BlendMode::Overlay => "svg:overlay",
        BlendMode::SoftLight => "svg:soft-light",
        BlendMode::HardLight => "svg:hard-light",
        BlendMode::ColorDodge => "svg:color-dodge",
        BlendMode::ColorBurn => "svg:color-burn",
        BlendMode::Difference => "svg:difference",
        BlendMode::PassThrough => "svg:src-over",
        BlendMode::Exclusion => "svg:exclusion",
        // Not in OpenRaster either.
        BlendMode::LinearLight => "pixtorium:linear-light",
        BlendMode::LinearBurn => "pixtorium:linear-burn",
        BlendMode::DarkerColor => "pixtorium:darker-color",
        BlendMode::LighterColor => "pixtorium:lighter-color",
        BlendMode::VividLight => "pixtorium:vivid-light",
        BlendMode::PinLight => "pixtorium:pin-light",
        BlendMode::HardMix => "pixtorium:hard-mix",
        BlendMode::Divide => "pixtorium:divide",
    }
}

/// L-18: the locks as letters (a transparency, p pixels, m position, A all).
fn locks_text(l: crate::engine::layers::Locks) -> String {
    [
        (l.alpha, 'a'),
        (l.image, 'p'),
        (l.position, 'm'),
        (l.all, 'A'),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, c)| *c)
    .collect()
}

fn locks_of(s: &str) -> crate::engine::layers::Locks {
    crate::engine::layers::Locks {
        alpha: s.contains('a'),
        image: s.contains('p'),
        position: s.contains('m'),
        all: s.contains('A'),
    }
}

fn blend_of(op: &str) -> BlendMode {
    BlendMode::ALL
        .into_iter()
        .find(|m| op_name(*m) == op.replace("pictorium:", "pixtorium:"))
        .unwrap_or(BlendMode::Normal)
}

fn png_rgba(img: &Image, alpha: &Mask) -> Result<Vec<u8>> {
    let mut raw = Vec::with_capacity(img.px.len() * 4);
    for (p, a) in img.px.iter().zip(&alpha.data) {
        raw.extend_from_slice(&[p[0], p[1], p[2], *a]);
    }
    let rgba = image::RgbaImage::from_raw(img.w as u32, img.h as u32, raw)
        .ok_or_else(|| Error::Corrupt("layer size".into()))?;
    let mut out = Cursor::new(Vec::new());
    rgba.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

/// A layer at 16 bits (L-113).
fn png_rgba16(img: &Image, deep: &crate::depth::Deep, alpha: &Mask) -> Result<Vec<u8>> {
    super::encode_16(
        &deep.to_u16(img),
        Some(alpha),
        (img.w, img.h),
        super::Format::Png,
    )
}

fn png_rgb(img: &Image) -> Result<Vec<u8>> {
    png_rgba(img, &Mask::full(img.w, img.h))
}

fn png_gray(m: &Mask) -> Result<Vec<u8>> {
    let g = image::GrayImage::from_raw(m.w as u32, m.h as u32, m.data.clone())
        .ok_or_else(|| Error::Corrupt("mask size".into()))?;
    let mut out = Cursor::new(Vec::new());
    g.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn unesc(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn zip_err(e: zip::result::ZipError) -> Error {
    Error::Corrupt(format!("OpenRaster: {e}"))
}

/// Writes the layers as OpenRaster.
/// [`encode`] for the copy kept for the next session: its 16-bit layers
/// are written with the quick PNG setting (ST-7).
pub fn encode_quick(stack: &Stack) -> Result<Vec<u8>> {
    super::quickly(|| encode(stack))
}

pub fn encode(stack: &Stack) -> Result<Vec<u8>> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    // PNGs are compressed already.
    let png = stored;
    let deflate = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("mimetype", stored).map_err(zip_err)?;
    z.write_all(MIMETYPE.as_bytes())?;

    let mut xml = format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<image version=\"0.0.3\" w=\"{}\" h=\"{}\" xmlns:pixtorium=\"https://pixtorium.com/ora\">\n <stack>\n",
        stack.w, stack.h
    );
    // L-100: a group is a nested stack holding the layers below its entry
    // that are deeper than it; stacks close as the depth falls.
    let mut open = 0u8;
    for (k, l) in stack.layers.iter().enumerate().rev() {
        while open > l.depth {
            xml.push_str(" </stack>\n");
            open -= 1;
        }
        let src = format!("data/layer{k}.png");
        let mut extra = String::new();
        match &l.content {
            Content::Group => {}
            Content::Pixels { img, alpha } => {
                // Other programs see the mask applied.
                let shown = match &l.mask {
                    Some(m) => {
                        let a: Vec<u8> = alpha
                            .data
                            .iter()
                            .zip(&m.data)
                            .map(|(&a, &m)| ((a as u32 * m as u32 + 127) / 255) as u8)
                            .collect();
                        let full = format!("data/layer{k}-unmasked.png");
                        z.start_file(full.as_str(), png).map_err(zip_err)?;
                        z.write_all(&match l.fractions() {
                            Some(d) => png_rgba16(img, d, alpha)?,
                            None => png_rgba(img, alpha)?,
                        })?;
                        extra.push_str(&format!(" pixtorium:unmasked=\"{full}\""));
                        Mask {
                            w: alpha.w,
                            h: alpha.h,
                            data: a,
                        }
                    }
                    None => alpha.clone(),
                };
                z.start_file(src.as_str(), png).map_err(zip_err)?;
                z.write_all(&match l.fractions() {
                    Some(d) => png_rgba16(img, d, &shown)?,
                    None => png_rgba(img, &shown)?,
                })?;
                // L-123: a float layer's light, beside the PNG others read
                // (which shows it cut at white).
                if let Some(light) = l.light() {
                    let lp = format!("data/layer{k}.light");
                    z.start_file(lp.as_str(), deflate).map_err(zip_err)?;
                    for p in &light.px {
                        for v in p {
                            z.write_all(&v.to_le_bytes())?;
                        }
                    }
                    extra.push_str(&format!(" pixtorium:light=\"{lp}\""));
                }
            }
            Content::Adjustment { op, params } => {
                z.start_file(src.as_str(), png).map_err(zip_err)?;
                z.write_all(&png_rgba(
                    &Image::new(stack.w, stack.h, [255, 255, 255]),
                    &Mask::empty(stack.w, stack.h),
                )?)?;
                extra.push_str(&format!(
                    " pixtorium:adjustment=\"{}\" pixtorium:parameters=\"{}\"",
                    esc(op),
                    esc(&Value::Object(params.clone()).to_string())
                ));
            }
        }
        if let Some(t) = &l.text {
            extra.push_str(&format!(
                " pixtorium:text=\"{}\"",
                esc(&t.to_json().to_string())
            ));
        }
        if l.clipped {
            extra.push_str(" pixtorium:clipped=\"true\"");
        }
        // L-137: the layer's styles, with their settings.
        if !l.styles.is_empty() {
            extra.push_str(&format!(
                " pixtorium:styles=\"{}\"",
                esc(&crate::engine::styles::list_to_json(&l.styles).to_string())
            ));
        }
        if l.lock.any() {
            extra.push_str(&format!(" pixtorium:locks=\"{}\"", locks_text(l.lock)));
        }
        if let Some(m) = &l.mask {
            let mp = format!("data/layer{k}-mask.png");
            z.start_file(mp.as_str(), png).map_err(zip_err)?;
            z.write_all(&png_gray(m)?)?;
            extra.push_str(&format!(" pixtorium:mask=\"{mp}\""));
        }
        if l.is_group() {
            if !l.expanded {
                extra.push_str(" pixtorium:expanded=\"false\"");
            }
            let (op, isolation) = match l.blend {
                BlendMode::PassThrough => ("svg:src-over", "auto"),
                m => (op_name(m), "isolate"),
            };
            xml.push_str(&format!(
                "  <stack name=\"{}\" opacity=\"{:.2}\" visibility=\"{}\" composite-op=\"{op}\" isolation=\"{isolation}\"{}{extra}>\n",
                esc(&l.name),
                l.opacity as f32 / 100.0,
                if l.visible { "visible" } else { "hidden" },
                if k == stack.active { " selected=\"true\"" } else { "" },
            ));
            open += 1;
            continue;
        }
        xml.push_str(&format!(
            "  <layer name=\"{}\" src=\"{src}\" x=\"0\" y=\"0\" opacity=\"{:.2}\" visibility=\"{}\" composite-op=\"{}\"{}{extra}/>\n",
            esc(&l.name),
            l.opacity as f32 / 100.0,
            if l.visible { "visible" } else { "hidden" },
            op_name(l.blend),
            if k == stack.active { " selected=\"true\"" } else { "" },
        ));
    }
    for _ in 0..open {
        xml.push_str(" </stack>\n");
    }
    xml.push_str(" </stack>\n</image>\n");
    z.start_file("stack.xml", deflate).map_err(zip_err)?;
    z.write_all(xml.as_bytes())?;

    z.start_file("mergedimage.png", png).map_err(zip_err)?;
    let merged = if stack.is_deep() {
        let (v, alpha) = stack.composite_16(false);
        super::encode_16(&v, Some(&alpha), (stack.w, stack.h), super::Format::Png)?
    } else {
        let (rgb, alpha) = stack.composite_rgba(None);
        png_rgba(&rgb, &alpha)?
    };
    // F-4: the picture's color space, for this reader (beside the layers)
    // and for others (in the merged image).
    match &stack.profile {
        Some(p) => {
            z.write_all(&super::icc::embed(merged, super::Format::Png, p))?;
            z.start_file(PROFILE, deflate).map_err(zip_err)?;
            z.write_all(p)?;
        }
        None => z.write_all(&merged)?,
    }
    // F-13: the photo's details, as they came (other readers pass over
    // them); a save to JPEG, PNG, WebP or AVIF writes them out.
    for (name, block) in [(EXIF, &stack.metadata.exif), (XMP, &stack.metadata.xmp)] {
        if let Some(b) = block {
            z.start_file(name, deflate).map_err(zip_err)?;
            z.write_all(b)?;
        }
    }
    let thumb = crate::engine::thumbnail(&stack.flattened(), 256);
    z.start_file("Thumbnails/thumbnail.png", png)
        .map_err(zip_err)?;
    z.write_all(&png_rgb(&thumb)?)?;
    Ok(z.finish().map_err(zip_err)?.into_inner())
}

/// The attributes of each `<layer .../>` in `stack.xml`, top first, and
/// notes on what a nested `<stack>` (a group) could not keep. Groups are not
/// kept as groups, but what they say reaches their layers: the group's
/// opacity multiplies theirs, a hidden group hides them, and the group's
/// offset moves them (OpenRaster 0.0.5).
/// The layers and groups of stack.xml, top first: each tag's attributes,
/// whether it is a group (a nested `<stack>`), and its depth (L-100). An
/// enclosing stack's offset reaches its layers.
type Tag = (Vec<(String, String)>, bool, u8);

fn layer_tags(xml: &str) -> (Vec<Tag>, Vec<String>) {
    let mut out = Vec::new();
    // The open stacks' offsets; the first is the image's own stack.
    let mut stacks: Vec<(f64, f64)> = Vec::new();
    let mut rest = xml;
    let tag_ends = |c: char| c.is_whitespace() || c == '/' || c == '>';
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        let named = |n: &str| {
            tag.starts_with(n) && (tag.len() == n.len() || tag[n.len()..].starts_with(tag_ends))
        };
        let depth = stacks.len().saturating_sub(1) as u8;
        let (x, y) = stacks
            .iter()
            .fold((0.0, 0.0), |(x, y), s| (x + s.0, y + s.1));
        if named("stack") {
            let attrs = attributes(&tag[5..]);
            let num = |n: &str| {
                attrs
                    .iter()
                    .find(|(k, _)| k == n)
                    .and_then(|(_, v)| v.trim().parse::<f64>().ok())
            };
            if !tag.trim_end().ends_with('/') {
                if !stacks.is_empty() {
                    out.push((attrs.clone(), true, depth));
                }
                stacks.push((num("x").unwrap_or(0.0), num("y").unwrap_or(0.0)));
            }
        } else if tag.starts_with("/stack") {
            stacks.pop();
        } else if named("layer") {
            let mut attrs = attributes(&tag[5..]);
            let shift = |attrs: &mut Vec<(String, String)>, k: &str, by: f64| {
                if by == 0.0 {
                    return;
                }
                let own = attrs
                    .iter()
                    .find(|(n, _)| n == k)
                    .and_then(|(_, v)| v.trim().parse::<f64>().ok())
                    .unwrap_or(0.0);
                attrs.retain(|(n, _)| n != k);
                attrs.push((k.to_string(), format!("{}", own + by)));
            };
            shift(&mut attrs, "x", x);
            shift(&mut attrs, "y", y);
            out.push((attrs, false, depth));
        }
        rest = &rest[end..];
    }
    (out, Vec::new())
}

fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let mut s = tag;
    while let Some(eq) = s.find('=') {
        let name = s[..eq].trim().trim_start_matches('/').trim().to_string();
        let after = s[eq + 1..].trim_start();
        let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            break;
        };
        let body = &after[1..];
        let Some(close) = body.find(q) else { break };
        v.push((
            name.rsplit(char::is_whitespace)
                .next()
                .unwrap_or("")
                .to_string(),
            unesc(&body[..close]),
        ));
        s = &body[close + 1..];
    }
    v
}

fn image_attr(xml: &str, name: &str) -> Option<usize> {
    let i = xml.find("<image")?;
    let end = xml[i..].find('>')? + i;
    attributes(&xml[i + 6..end])
        .into_iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| v.trim().parse().ok())
}

/// Reads an OpenRaster file into layers.
pub fn decode(bytes: &[u8]) -> Result<Stack> {
    Ok(decode_noted(bytes)?.0)
}

/// [`decode`], with notes on adjustment layers whose operation was renamed
/// or retired (commands-audit.md, C-7).
pub fn decode_noted(bytes: &[u8]) -> Result<(Stack, Vec<String>)> {
    let mut notes = Vec::new();
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(zip_err)?;
    let mut read = |name: &str| -> Result<Vec<u8>> {
        let mut f = z
            .by_name(name)
            .map_err(|_| Error::Corrupt(format!("OpenRaster: missing {name}")))?;
        let mut v = Vec::new();
        f.read_to_end(&mut v)?;
        Ok(v)
    };
    let xml = String::from_utf8(read("stack.xml")?)
        .map_err(|_| Error::Corrupt("stack.xml is not UTF-8".into()))?;
    let (w, h) = (
        image_attr(&xml, "w").ok_or_else(|| Error::Corrupt("stack.xml: no width".into()))?,
        image_attr(&xml, "h").ok_or_else(|| Error::Corrupt("stack.xml: no height".into()))?,
    );
    if crate::core::checked_area(w, h).is_none() || w == 0 || h == 0 {
        return Err(Error::Unsupported(format!("{w} x {h} is too large")));
    }
    let mut layers = Vec::new();
    let mut active = None;
    let (tags, group_notes) = layer_tags(&xml);
    notes.extend(group_notes);
    for (k, (attrs, group, depth)) in tags.iter().rev().enumerate() {
        // Files from before the rename say pictorium: instead of pixtorium:.
        let get = |n: &str| {
            let old = n.replace("pixtorium:", "pictorium:");
            attrs
                .iter()
                .find(|(a, _)| a == n || *a == old)
                .map(|(_, v)| v.as_str())
        };
        let num = |n: &str| get(n).and_then(|v| v.trim().parse::<f64>().ok());
        let adjustment = get("pixtorium:adjustment").and_then(|name| {
            let params: Map<String, Value> = get("pixtorium:parameters")
                .and_then(|p| serde_json::from_str(p).ok())
                .unwrap_or_default();
            match catalog::resolve(name, &params) {
                Ok((op, params, note)) => {
                    notes.extend(note);
                    Some((op, params))
                }
                Err(e) => {
                    notes.push(crate::i18n::en_args(
                        "An adjustment layer was left empty: {e}.",
                        &[("e", &e)],
                    ));
                    None
                }
            }
        });
        let mut deep = None;
        let mut light = None;
        let content = if *group {
            Content::Group
        } else if let Some((op, params)) = adjustment {
            Content::Adjustment {
                op: op.name,
                params,
            }
        } else {
            let src = get("pixtorium:unmasked").or(get("src")).unwrap_or("");
            let file = image::load_from_memory(&read(src)?)?;
            // L-113: a layer saved at 16 bits opens at 16 bits.
            let wide = file.color().bytes_per_pixel() / file.color().channel_count() > 1;
            // Layers may be smaller than the image and offset.
            let (x0, y0) = (
                num("x").unwrap_or(0.0) as i64,
                num("y").unwrap_or(0.0) as i64,
            );
            let mut img = Image::new(w, h, [255, 255, 255]);
            let mut alpha = Mask::empty(w, h);
            let mut lo = wide.then(|| vec![[crate::depth::EXACT; 3]; w * h]);
            let mut put = |x: u32, y: u32, c: [u16; 4], wide: bool| {
                let (gx, gy) = (x0 + x as i64, y0 + y as i64);
                if gx >= 0 && gy >= 0 && (gx as usize) < w && (gy as usize) < h {
                    let i = gy as usize * w + gx as usize;
                    if wide {
                        for k in 0..3 {
                            let (p, f) = crate::depth::split(c[k]);
                            img.px[i][k] = p;
                            if let Some(lo) = lo.as_mut() {
                                lo[i][k] = f;
                            }
                        }
                        alpha.data[i] = ((c[3] as u32 + 128) / 257) as u8;
                    } else {
                        img.px[i] = [c[0] as u8, c[1] as u8, c[2] as u8];
                        alpha.data[i] = c[3] as u8;
                    }
                }
            };
            if wide {
                for (x, y, p) in file.to_rgba16().enumerate_pixels() {
                    put(x, y, p.0, true);
                }
            } else {
                for (x, y, p) in file.to_rgba8().enumerate_pixels() {
                    put(x, y, p.0.map(u16::from), false);
                }
            }
            deep = lo.map(|lo| crate::depth::Deep::new(&img, lo));
            // L-123: the light, when the layer had it.
            if let Some(lp) = get("pixtorium:light") {
                let b = read(lp)?;
                if b.len() == w * h * 6 {
                    let px: Vec<crate::depth::RgbLight> = b
                        .as_chunks::<6>()
                        .0
                        .iter()
                        .map(|c| {
                            std::array::from_fn(|k| {
                                half::f16::from_le_bytes([c[2 * k], c[2 * k + 1]])
                            })
                        })
                        .collect();
                    let (shown, l) = crate::depth::Light::from_samples(w, h, px);
                    img = shown;
                    light = Some(l);
                    deep = None;
                }
            }
            Content::Pixels { img, alpha }
        };
        let mask = match get("pixtorium:mask") {
            Some(src) => {
                let g = image::load_from_memory(&read(src)?)?.to_luma8();
                if (g.width() as usize, g.height() as usize) != (w, h) {
                    return Err(Error::Corrupt("mask size".into()));
                }
                Some(Mask {
                    w,
                    h,
                    data: g.into_raw(),
                })
            }
            None => None,
        };
        if get("selected") == Some("true") {
            active = Some(k);
        }
        layers.push(Layer::from(LayerData {
            id: k as u64,
            name: get("name").unwrap_or("Layer").to_string(),
            visible: get("visibility") != Some("hidden"),
            opacity: (num("opacity").unwrap_or(1.0).clamp(0.0, 1.0) * 100.0).round() as u8,
            // A group isolates (Normal and the rest) or passes through,
            // OpenRaster's isolation "auto" (L-100).
            blend: if *group
                && (get("composite-op") == Some("pass-through")
                    || get("isolation").is_some_and(|i| i != "isolate"))
            {
                BlendMode::PassThrough
            } else {
                blend_of(get("composite-op").unwrap_or("svg:src-over"))
            },
            mask,
            content,
            // A text layer's text, to edit it again.
            text: get("pixtorium:text")
                .and_then(|t| serde_json::from_str::<Value>(t).ok())
                .and_then(|v| {
                    crate::text::TextSpec::from_json(&v, &crate::text::TextSpec::default()).ok()
                }),
            // L-18: the locks, as letters (a transparency, p pixels, m
            // position, A all); OpenRaster has none of its own.
            lock: get("pixtorium:locks").map(locks_of).unwrap_or_default(),
            styles: get("pixtorium:styles")
                .and_then(|t| serde_json::from_str::<Value>(t).ok())
                .map(|v| crate::engine::styles::list_from_json(&v))
                .unwrap_or_default(),
            // L-19: clipped to the layer below (OpenRaster has no clipping).
            clipped: get("pixtorium:clipped") == Some("true"),
            depth: *depth,
            expanded: get("pixtorium:expanded") != Some("false"),
            deep,
            light,
        }));
    }
    if layers.is_empty() {
        // No layers: the merged image, if any, as the only layer.
        let img = match read("mergedimage.png") {
            Ok(b) => {
                let rgb = image::load_from_memory(&b)?.to_rgb8();
                let px = rgb.pixels().map(|p| p.0).collect();
                Image {
                    w: rgb.width() as usize,
                    h: rgb.height() as usize,
                    px,
                }
            }
            Err(_) => Image::new(w, h, [255, 255, 255]),
        };
        return Ok((Stack::new(img), notes));
    }
    let n = layers.len();
    let mut stack = Stack::from_layers(w, h, layers, active.unwrap_or(n - 1));
    // F-4: kept beside the layers.
    stack.profile = read(PROFILE)
        .ok()
        .filter(|p| super::icc::is_wide(p))
        .map(std::sync::Arc::new);
    stack.metadata = super::metadata::Metadata {
        exif: read(EXIF).ok().filter(|b| !b.is_empty()),
        xmp: read(XMP).ok().filter(|b| !b.is_empty()),
    };
    Ok((stack, notes))
}

/// F-4: where an OpenRaster file of Pixtorium's keeps the picture's color
/// profile (other readers pass over it).
const PROFILE: &str = "pixtorium/profile.icc";

/// F-13: where it keeps the photo's EXIF block and XMP packet.
const EXIF: &str = "pixtorium/exif.bin";
const XMP: &str = "pixtorium/xmp.xml";

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Stack {
        let mut img = Image::new(30, 20, [0, 0, 0]);
        for (i, p) in img.px.iter_mut().enumerate() {
            *p = [(i * 3) as u8, (i * 7) as u8, 90];
        }
        let mut s = Stack::new(img);
        s.new_layer();
        if let Content::Pixels { img, alpha } = &mut s.layers[1].content {
            for i in 0..alpha.data.len() / 2 {
                img.px[i] = [255, 0, 0];
                alpha.data[i] = 200;
            }
        }
        s.layers[1].name = "Red & <white>".into();
        s.layers[1].blend = BlendMode::Multiply;
        s.layers[1].opacity = 70;
        let mut m = Mask::full(30, 20);
        m.data[..40].fill(0);
        s.layers[1].mask = Some(m);
        let mut p = Map::new();
        p.insert("saturation".into(), Value::from(-100));
        s.new_adjustment("hue_saturation", "Muted", p);
        s.toggle(2);
        s.select(1);
        s
    }

    /// L-137: layer styles, with their settings, are kept in the file.
    #[test]
    fn round_trips_layer_styles() {
        use crate::engine::styles::{LayerStyle, StyleKind};
        let mut s = sample();
        let mut shadow = LayerStyle::new(StyleKind::DropShadow);
        shadow.params.insert("color".into(), Value::from("#12ab34"));
        shadow.enabled = false;
        s.layers[1].styles = vec![shadow, LayerStyle::new(StyleKind::Stroke)];
        let t = decode(&encode(&s).unwrap()).unwrap();
        assert_eq!(t.layers[1].styles, s.layers[1].styles);
        assert!(t.layers[0].styles.is_empty());
    }

    /// Every blend mode survives a file, Linear light included.
    #[test]
    fn every_blend_mode_round_trips() {
        for m in BlendMode::ALL {
            if m == BlendMode::PassThrough {
                continue;
            }
            let mut s = sample();
            s.layers[1].blend = m;
            let t = decode(&encode(&s).unwrap()).unwrap();
            assert_eq!(t.layers[1].blend, m, "{m:?}");
        }
    }

    #[test]
    fn round_trips_layers() {
        let mut s = sample();
        // L-18: locks are kept.
        s.layers[1].lock.image = true;
        s.layers[2].lock.all = true;
        let bytes = encode(&s).unwrap();
        assert!(is_ora(&bytes));
        let t = decode(&bytes).unwrap();
        assert_eq!((t.w, t.h, t.layers.len(), t.active), (30, 20, 3, 1));
        for (a, b) in s.layers.iter().zip(&t.layers) {
            assert_eq!(
                (
                    &a.name,
                    a.visible,
                    a.opacity,
                    a.blend,
                    a.mask.as_ref().map(|m| &m.data),
                    a.lock
                ),
                (
                    &b.name,
                    b.visible,
                    b.opacity,
                    b.blend,
                    b.mask.as_ref().map(|m| &m.data),
                    b.lock
                )
            );
        }
        match (&s.layers[1].content, &t.layers[1].content) {
            (Content::Pixels { img: a, alpha: x }, Content::Pixels { img: b, alpha: y }) => {
                assert_eq!(x.data, y.data);
                // Color where the layer has coverage (PNG keeps it all).
                assert_eq!(a.px[0], b.px[0]);
            }
            _ => panic!("pixel layer"),
        }
        match &t.layers[2].content {
            Content::Adjustment { op, params } => {
                assert_eq!(*op, "hue_saturation");
                assert_eq!(params["saturation"], -100);
            }
            _ => panic!("adjustment layer"),
        }
        let mut s2 = s.clone();
        s2.toggle(2);
        let mut t2 = t.clone();
        t2.toggle(2);
        assert_eq!(s2.flattened(), t2.flattened(), "looks the same");
    }

    #[test]
    fn is_ora_tells_zips_apart() {
        assert!(!is_ora(b"PK\x03\x04 not an ora"));
        assert!(!is_ora(b"\x89PNG"));
    }

    /// F-10: a layer group's opacity, visibility and offset reach its
    /// layers (they were ignored), and the file says groups are not kept.
    #[test]
    fn a_groups_opacity_visibility_and_position_reach_its_layers() {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        z.start_file("mimetype", o).unwrap();
        z.write_all(MIMETYPE.as_bytes()).unwrap();
        z.start_file("stack.xml", o).unwrap();
        z.write_all(
            b"<?xml version='1.0'?><image w='8' h='6'><stack>\
              <stack name='G' opacity='0.5' x='3' y='1' composite-op='svg:multiply'>\
                <layer name='dot' src='data/a.png' x='1' y='1' opacity='0.8'/>\
              </stack>\
              <stack name='H' visibility='hidden'>\
                <layer name='ghost' src='data/a.png'/>\
              </stack>\
              <layer name='bg' src='data/b.png'/>\
              </stack></image>",
        )
        .unwrap();
        z.start_file("data/a.png", o).unwrap();
        z.write_all(&png_rgb(&Image::new(2, 2, [255, 0, 0])).unwrap())
            .unwrap();
        z.start_file("data/b.png", o).unwrap();
        z.write_all(&png_rgb(&Image::new(8, 6, [0, 0, 255])).unwrap())
            .unwrap();
        let bytes = z.finish().unwrap().into_inner();
        let (s, notes) = decode_noted(&bytes).unwrap();
        let by = |n: &str| s.layers.iter().find(|l| l.name == n).unwrap();
        // L-100: the groups are kept, with their opacity, blend mode and
        // visibility; the group's offset (3, 1) reaches its layer.
        assert_eq!(by("dot").opacity, 80);
        assert_eq!((by("G").opacity, by("G").blend), (50, BlendMode::Multiply));
        assert!(by("G").is_group() && by("H").is_group() && !by("H").visible);
        assert_eq!((by("dot").depth, by("G").depth, by("bg").depth), (1, 0, 0));
        let f = s.flattened();
        assert_eq!(f.get(0, 0), [0, 0, 255]);
        // Red at 80 % multiplied onto blue, at the group's 50 %: blue
        // darkened by 40 %.
        let p = f.get(4, 2);
        assert!(p[0] < 3 && p[1] < 3 && (150..=156).contains(&p[2]), "{p:?}");
        // The hidden group hides its layer.
        assert_eq!(f.get(0, 1), [0, 0, 255]);
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn reads_offset_layers_from_other_programs() {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        z.start_file("mimetype", o).unwrap();
        z.write_all(MIMETYPE.as_bytes()).unwrap();
        z.start_file("stack.xml", o).unwrap();
        z.write_all(
            b"<?xml version='1.0'?><image w='8' h='6'><stack>\
              <layer name='dot' src='data/a.png' x='2' y='3' opacity='0.5'/>\
              <layer name='bg' src='data/b.png' composite-op='svg:src-over'/>\
              </stack></image>",
        )
        .unwrap();
        z.start_file("data/a.png", o).unwrap();
        z.write_all(&png_rgb(&Image::new(2, 2, [0, 255, 0])).unwrap())
            .unwrap();
        z.start_file("data/b.png", o).unwrap();
        z.write_all(&png_rgb(&Image::new(8, 6, [0, 0, 255])).unwrap())
            .unwrap();
        let bytes = z.finish().unwrap().into_inner();
        let s = decode(&bytes).unwrap();
        assert_eq!(s.layers.len(), 2);
        assert_eq!(
            (s.layers[0].name.as_str(), s.layers[1].name.as_str()),
            ("bg", "dot")
        );
        let f = s.flattened();
        assert_eq!(f.get(0, 0), [0, 0, 255]);
        assert_eq!(f.get(2, 3), [0, 128, 128]);
    }

    /// L-100: groups are written as nested stacks and read back as they
    /// were: nesting, Pass Through or Normal, open or closed, hidden, and
    /// the look.
    #[test]
    fn groups_round_trip() {
        let mut s = sample();
        s.select(1);
        s.group("Outer".into());
        s.select(1);
        s.group("Inner".into());
        let inner = s.layers.iter().position(|l| l.name == "Inner").unwrap();
        s.layers[inner].blend = BlendMode::Normal;
        s.layers[inner].opacity = 60;
        s.layers[inner].expanded = false;
        let outer = s.layers.iter().position(|l| l.name == "Outer").unwrap();
        s.layers[outer].visible = true;
        let t = decode(&encode(&s).unwrap()).unwrap();
        let shape = |st: &Stack| -> Vec<(String, u8, BlendMode, bool, bool, u8)> {
            st.layers
                .iter()
                .map(|l| {
                    (
                        l.name.clone(),
                        l.depth,
                        l.blend,
                        l.expanded,
                        l.is_group(),
                        l.opacity,
                    )
                })
                .collect()
        };
        assert_eq!(shape(&t), shape(&s));
        assert_eq!(t.flattened(), s.flattened());
    }

    /// ST-7: the session's copy opens as the same stack (16-bit layer and
    /// mask included) and leaves the quick setting off afterwards.
    #[test]
    fn the_quick_copy_for_the_session_opens_the_same() {
        use crate::depth::{Deep, Rgb16};
        let (w, h) = (64, 48);
        let v: Vec<Rgb16> = (0..w * h)
            .map(|i| {
                [
                    (i * 251 + 3) as u16,
                    (i * 97) as u16,
                    65535 - (i * 13) as u16,
                ]
            })
            .collect();
        let (img, deep) = Deep::from_u16(w, h, &v);
        let mut s = Stack::new(img);
        s.layers[0].deep = Some(deep);
        let quick = encode_quick(&s).unwrap();
        let slow = encode(&s).unwrap();
        let (a, b) = (decode(&quick).unwrap(), decode(&slow).unwrap());
        assert_eq!(a.layers[0].deep, b.layers[0].deep);
        assert_eq!(a.flattened(), b.flattened());
        assert_eq!(a.layers[0].deep, s.layers[0].deep, "exact at 16 bits");
        // Off again: the next normal encode is the same bytes as before.
        assert_eq!(encode(&s).unwrap(), slow);
    }

    /// L-113: a 16-bit layer is saved as a 16-bit PNG and opens as a 16-bit
    /// layer, masked or not; an 8-bit one stays 8-bit.
    #[test]
    fn a_16_bit_layer_round_trips_at_16_bits() {
        use crate::depth::{Deep, Rgb16};
        let (w, h) = (32, 8);
        let v: Vec<Rgb16> = (0..w * h)
            .map(|i| {
                [
                    (i * 251 + 3) as u16,
                    (i * 97 + 40000) as u16,
                    65535 - (i * 13) as u16,
                ]
            })
            .collect();
        let (img, deep) = Deep::from_u16(w, h, &v);
        let mut s = Stack::new(img);
        s.layers[0].deep = Some(deep);
        s.new_layer();
        if let Content::Pixels { img, alpha } = &mut s.layers[1].content {
            img.px[5] = [9, 8, 7];
            alpha.data[5] = 255;
        }
        let mut m = Mask::full(w, h);
        m.data[..10].fill(0);
        s.layers[0].mask = Some(m);
        let bytes = encode(&s).unwrap();
        // The layer file is a 16-bit PNG; the 8-bit layer's is not.
        let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut read = |name: &str| {
            let mut out = Vec::new();
            std::io::Read::read_to_end(&mut z.by_name(name).unwrap(), &mut out).unwrap();
            out
        };
        assert_eq!(
            super::super::deep_color(&read("data/layer0.png"), None),
            Some(16)
        );
        assert_eq!(
            super::super::deep_color(&read("data/layer0-unmasked.png"), None),
            Some(16)
        );
        assert_eq!(
            super::super::deep_color(&read("data/layer1.png"), None),
            None
        );
        assert_eq!(
            super::super::deep_color(&read("mergedimage.png"), None),
            Some(16)
        );
        let back = decode(&bytes).unwrap();
        assert!(back.layers[0].is_deep() && !back.layers[1].is_deep());
        let (Content::Pixels { img: a, .. }, Content::Pixels { img: b, .. }) =
            (&s.layers[0].content, &back.layers[0].content)
        else {
            panic!("pixels")
        };
        assert_eq!(a, b);
        let (want, got) = (
            s.layers[0].fractions().unwrap().to_u16(a),
            back.layers[0].fractions().unwrap().to_u16(b),
        );
        for (x, y) in want.iter().flatten().zip(got.iter().flatten()) {
            assert!(x.abs_diff(*y) <= 1);
        }
        assert!(back.layers[0].mask.is_some());
    }
    /// F-13: the photo's details are kept beside the layers and come back
    /// as they were; a picture without them gets none.
    #[test]
    fn photo_details_are_kept() {
        let mut st = sample();
        st.metadata = crate::formats::metadata::Metadata {
            exif: Some(b"II*\0\x08\0\0\0\0\0".to_vec()),
            xmp: Some(b"<x:xmpmeta/>".to_vec()),
        };
        let back = decode(&encode(&st).unwrap()).unwrap();
        assert_eq!(back.metadata, st.metadata);
        st.metadata.xmp = None;
        let back = decode(&encode(&st).unwrap()).unwrap();
        assert_eq!(back.metadata, st.metadata, "only the EXIF block");
        let back = decode(&encode(&sample()).unwrap()).unwrap();
        assert!(back.metadata.is_empty());
    }
}
