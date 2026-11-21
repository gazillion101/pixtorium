//! The PSD import against Photoshop's own picture (spec-assurance phase 3,
//! scripts/psd_corpus.py): for each file, the layers composited by the
//! engine over white beside the flattened picture Photoshop saved in the
//! same file, as a line of tab-separated values:
//!
//!   file  ok|nopreview|error  width  height  off%  mean  features
//!
//! `off%` is the share of pixels where a channel differs by more than 24
//! levels, `mean` the mean difference in levels; `features` names what the
//! file's layers use (blend modes, groups, clipping, masks, adjustments,
//! styles, text, opacity, bit depth).
//!
//!   cargo run --release --example psd_fidelity -- FILE.psd...
//!
//! With `PSD_FIDELITY_PNG=DIR`, each file's two pictures are written there
//! too (NAME.ours.png, NAME.photoshop.png), to look at what differs.

use pixtorium::engine::layers::{Content, Stack};
use std::collections::BTreeSet;

fn features(s: &Stack) -> String {
    let mut f = BTreeSet::new();
    for l in &s.layers {
        if !l.visible {
            continue;
        }
        let blend = format!("{:?}", l.blend);
        if blend != "Normal" {
            f.insert(format!("blend:{blend}"));
        }
        if l.opacity < 100 {
            f.insert("opacity".to_string());
        }
        if l.mask.is_some() {
            f.insert("mask".to_string());
        }
        if l.clipped {
            f.insert("clipping".to_string());
        }
        if l.text.is_some() {
            f.insert("text".to_string());
        }
        match &l.content {
            Content::Group => {
                f.insert("group".to_string());
            }
            Content::Adjustment { op, .. } => {
                f.insert(format!("adjust:{op}"));
            }
            Content::Pixels { .. } => {}
        }
        for st in l.styles.iter().filter(|st| st.enabled) {
            f.insert(format!("style:{:?}", st.kind));
        }
        if l.deep.is_some() {
            f.insert("deep".to_string());
        }
    }
    f.into_iter().collect::<Vec<_>>().join(",")
}

fn main() {
    for path in std::env::args().skip(1) {
        let name = std::path::Path::new(&path)
            .file_name()
            .map_or(path.clone(), |n| n.to_string_lossy().into_owned());
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                println!("{name}\terror\t0\t0\t\t\tread: {e}");
                continue;
            }
        };
        // As the import does (F-34): a file with adjustment layers keeps
        // its own color numbers, any other is converted by its profile.
        let fmt = pixtorium::formats::psd::decode(&bytes).and_then(|(s, _)| {
            let convert = !s
                .layers
                .iter()
                .any(|l| matches!(l.content, Content::Adjustment { .. }));
            Ok((
                s,
                pixtorium::formats::psd::photoshop_composite(&bytes, convert)?,
            ))
        });
        let (stack, saved) = match fmt {
            Ok(v) => v,
            Err(e) => {
                println!("{name}\terror\t0\t0\t\t\t{e}");
                continue;
            }
        };
        // Saved without "maximize compatibility", the picture is one blank
        // color: nothing to compare with.
        if saved.px.iter().all(|p| *p == saved.px[0]) {
            println!(
                "{name}\tnopreview\t{}\t{}\t\t\t{}",
                saved.w,
                saved.h,
                features(&stack)
            );
            continue;
        }
        let (img, alpha) = stack.composite_rgba(None);
        if (img.w, img.h) != (saved.w, saved.h) {
            println!(
                "{name}\terror\t{}\t{}\t\t\tsizes differ: {}x{}",
                img.w, img.h, saved.w, saved.h
            );
            continue;
        }
        let (mut off, mut sum) = (0usize, 0u64);
        for i in 0..img.w * img.h {
            let a = alpha.data[i] as u32;
            let mut worst = 0u32;
            for c in 0..3 {
                // Ours over white, as Photoshop's picture shows transparency.
                let ours = (img.px[i][c] as u32 * a + 255 * (255 - a) + 127) / 255;
                let d = ours.abs_diff(saved.px[i][c] as u32);
                sum += d as u64;
                worst = worst.max(d);
            }
            if worst > 24 {
                off += 1;
            }
        }
        if let Some(dir) = std::env::var_os("PSD_FIDELITY_PNG") {
            let dir = std::path::Path::new(&dir);
            let mut ours = img.clone();
            for i in 0..ours.w * ours.h {
                let a = alpha.data[i] as u32;
                for c in 0..3 {
                    ours.px[i][c] = ((img.px[i][c] as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
                }
            }
            for (pic, kind) in [(&ours, "ours"), (&saved, "photoshop")] {
                if let Ok(b) = pixtorium::formats::encode(pic, pixtorium::formats::Format::Png) {
                    let _ = std::fs::write(dir.join(format!("{name}.{kind}.png")), b);
                }
            }
        }
        let n = (img.w * img.h).max(1);
        println!(
            "{name}\tok\t{}\t{}\t{:.2}\t{:.2}\t{}",
            img.w,
            img.h,
            off as f64 * 100.0 / n as f64,
            sum as f64 / (3 * n) as f64,
            features(&stack)
        );
    }
}
