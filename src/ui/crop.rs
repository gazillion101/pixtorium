//! The crop tool's box: a frame over the picture that can be moved,
//! resized (optionally keeping proportions) and turned to straighten.
//! Turning the frame clockwise over the picture levels a picture tilted
//! that way: the result is the frame's contents, level.

use eframe::egui::{Pos2, Vec2, pos2, vec2};
use serde_json::{Map, Value, json};

/// Proportions the box keeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aspect {
    Free,
    Original,
    Ratio(f32, f32),
}

impl Aspect {
    pub const CHOICES: [(&'static str, Aspect); 8] = [
        (crate::i18n::n_("Free"), Aspect::Free),
        (crate::i18n::n_("Original"), Aspect::Original),
        ("1 : 1", Aspect::Ratio(1.0, 1.0)),
        ("4 : 5", Aspect::Ratio(4.0, 5.0)),
        ("3 : 2", Aspect::Ratio(3.0, 2.0)),
        ("4 : 3", Aspect::Ratio(4.0, 3.0)),
        ("16 : 9", Aspect::Ratio(16.0, 9.0)),
        ("5 : 4", Aspect::Ratio(5.0, 4.0)),
    ];

    pub fn name(self) -> String {
        match self {
            Aspect::Free => "Free".into(),
            Aspect::Original => "Original".into(),
            Aspect::Ratio(a, b) => format!("{a} : {b}"),
        }
    }

    /// Width / height, for an image of `img` size.
    pub fn ratio(self, img: Vec2) -> Option<f32> {
        match self {
            Aspect::Free => None,
            Aspect::Original => Some(img.x / img.y),
            Aspect::Ratio(a, b) => Some(a / b),
        }
    }

    /// The proportions of a size, in lowest terms (1080 × 1350 is 4 : 5).
    pub fn of_size(w: usize, h: usize) -> Aspect {
        fn gcd(a: usize, b: usize) -> usize {
            if b == 0 { a } else { gcd(b, a % b) }
        }
        let g = gcd(w, h).max(1);
        Aspect::Ratio((w / g) as f32, (h / g) as f32)
    }

    pub fn swapped(self) -> Aspect {
        match self {
            Aspect::Ratio(a, b) => Aspect::Ratio(b, a),
            a => a,
        }
    }
}

/// UX-295: ready-made targets: the proportions and the size a crop ends at,
/// for a post, a story, a thumbnail. Name, width, height, and what it is
/// for (the hover text).
pub const FITS: [(&str, usize, usize, &str); 11] = [
    (
        crate::i18n::n_("Portrait post"),
        1080,
        1350,
        crate::i18n::n_("1080 × 1350, 4 : 5: Instagram and Facebook portrait posts"),
    ),
    (
        crate::i18n::n_("Square post"),
        1080,
        1080,
        crate::i18n::n_("1080 × 1080, 1 : 1: square posts and profile pictures"),
    ),
    (
        crate::i18n::n_("Story or Reel"),
        1080,
        1920,
        crate::i18n::n_("1080 × 1920, 9 : 16: stories, Reels, Shorts and TikTok"),
    ),
    (
        crate::i18n::n_("Video thumbnail"),
        1280,
        720,
        crate::i18n::n_("1280 × 720, 16 : 9: YouTube thumbnails and video covers"),
    ),
    (
        crate::i18n::n_("Link preview"),
        1200,
        630,
        crate::i18n::n_("1200 × 630: the picture shown with a shared link (Facebook, X, LinkedIn)"),
    ),
    (
        crate::i18n::n_("Pin"),
        1000,
        1500,
        crate::i18n::n_("1000 × 1500, 2 : 3: Pinterest pins"),
    ),
    (
        crate::i18n::n_("Product photo"),
        2000,
        2000,
        crate::i18n::n_("2000 × 2000, 1 : 1: product photos for stores and marketplaces"),
    ),
    (
        crate::i18n::n_("Passport photo, 2 × 2 in"),
        600,
        600,
        crate::i18n::n_("600 × 600, 1 : 1 (2 × 2 in): US and Indian passport and visa photos"),
    ),
    (
        crate::i18n::n_("Passport photo, 35 × 45 mm"),
        600,
        771,
        crate::i18n::n_(
            "600 × 771, 35 : 45: passport and ID photos of the UK, the EU, Australia, Japan, Korea, Russia and many others",
        ),
    ),
    (
        crate::i18n::n_("Passport photo, 50 × 70 mm"),
        600,
        840,
        crate::i18n::n_("600 × 840, 5 : 7 (50 × 70 mm): Canadian and Brazilian passport photos"),
    ),
    (
        crate::i18n::n_("Passport photo, 33 × 48 mm"),
        390,
        567,
        crate::i18n::n_("390 × 567, 33 : 48 (33 × 48 mm): Chinese passport and visa photos"),
    ),
];

/// The proportions of a target, and the size the crop ends at: the target's
/// own, or turned when the frame is turned (portrait / landscape).
pub fn fit_for(fit: usize, aspect: Aspect) -> Option<(usize, usize)> {
    let (_, w, h, _) = *FITS.get(fit.checked_sub(1)?)?;
    let portrait = matches!(aspect, Aspect::Ratio(a, b) if a < b);
    Some(if portrait == (w < h) || w == h {
        (w, h)
    } else {
        (h, w)
    })
}

/// What a drag on the box does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Move,
    Turn,
    /// An edge or corner: which sides move (−1 left/top, +1 right/bottom).
    Side(i8, i8),
    /// UX-192: a new frame drawn from where the drag starts.
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropBox {
    /// The image it belongs to, and the image's version when made.
    pub doc: u64,
    pub version: u64,
    pub center: Pos2,
    pub size: Vec2,
    /// Clockwise turn of the frame over the picture, degrees.
    pub angle: f32,
    pub aspect: Aspect,
}

impl CropBox {
    /// The whole picture.
    pub fn whole(doc: u64, version: u64, img: Vec2, aspect: Aspect) -> CropBox {
        let mut b = CropBox {
            doc,
            version,
            center: pos2(img.x / 2.0, img.y / 2.0),
            size: img,
            angle: 0.0,
            aspect,
        };
        b.fit_aspect(img);
        b
    }

    fn rot(&self) -> (f32, f32) {
        self.angle.to_radians().sin_cos()
    }

    /// Frame-local (u, v) (center at 0) → image coordinates.
    pub fn to_world(self, u: f32, v: f32) -> Pos2 {
        let (s, c) = self.rot();
        self.center + vec2(u * c - v * s, u * s + v * c)
    }

    /// Image coordinates → frame-local.
    pub fn to_local(self, p: Pos2) -> Vec2 {
        let (s, c) = self.rot();
        let d = p - self.center;
        vec2(d.x * c + d.y * s, -d.x * s + d.y * c)
    }

    /// Corners: top-left, top-right, bottom-right, bottom-left.
    pub fn corners(&self) -> [Pos2; 4] {
        let (hw, hh) = (self.size.x / 2.0, self.size.y / 2.0);
        [
            self.to_world(-hw, -hh),
            self.to_world(hw, -hh),
            self.to_world(hw, hh),
            self.to_world(-hw, hh),
        ]
    }

    /// The grip under `p`; `tol` in image pixels.
    pub fn grip_at(&self, p: Pos2, tol: f32) -> Grip {
        let l = self.to_local(p);
        let (hw, hh) = (self.size.x / 2.0, self.size.y / 2.0);
        let near = |a: f32, b: f32| (a - b).abs() < tol;
        let sx = if near(l.x, -hw) {
            -1
        } else if near(l.x, hw) {
            1
        } else {
            0
        };
        let sy = if near(l.y, -hh) {
            -1
        } else if near(l.y, hh) {
            1
        } else {
            0
        };
        let within = l.x.abs() < hw + tol && l.y.abs() < hh + tol;
        if within && (sx != 0 || sy != 0) {
            Grip::Side(sx, sy)
        } else if l.x.abs() <= hw && l.y.abs() <= hh {
            Grip::Move
        } else {
            Grip::Turn
        }
    }

    /// UX-192: the grip a drag from `p` takes: inside a frame that is
    /// still the whole picture it draws a new one, as Photoshop's Crop.
    pub fn grip_for(&self, p: Pos2, tol: f32, img: Vec2) -> Grip {
        match self.grip_at(p, tol) {
            Grip::Move if self.is_whole(img) => Grip::Draw,
            g => g,
        }
    }

    /// Makes the size match the proportions (keeping the area roughly).
    pub fn fit_aspect(&mut self, img: Vec2) {
        if let Some(r) = self.aspect.ratio(img) {
            let area = self.size.x * self.size.y;
            let w = (area * r).sqrt();
            self.size = vec2(w, w / r);
            self.keep_inside(img);
        }
    }

    /// Keeps the frame's center on the picture and its size no larger than
    /// what the picture holds at this angle.
    pub fn keep_inside(&mut self, img: Vec2) {
        let (s, c) = self.angle.to_radians().sin_cos();
        let (s, c) = (s.abs(), c.abs());
        // The frame's axis-aligned extent must fit the picture.
        let ext = |size: Vec2| vec2(size.x * c + size.y * s, size.x * s + size.y * c);
        let e = ext(self.size);
        let k = (img.x / e.x).min(img.y / e.y).min(1.0);
        if k < 1.0 {
            self.size *= k;
        }
        self.size = self.size.max(vec2(1.0, 1.0));
        let e = ext(self.size) / 2.0;
        self.center.x = self
            .center
            .x
            .clamp(e.x.min(img.x / 2.0), (img.x - e.x).max(img.x / 2.0));
        self.center.y = self
            .center
            .y
            .clamp(e.y.min(img.y / 2.0), (img.y - e.y).max(img.y / 2.0));
    }

    /// The box after dragging `grip` from `from` to `to` (image coords),
    /// starting from `self`.
    pub fn dragged(&self, grip: Grip, from: Pos2, to: Pos2, img: Vec2) -> CropBox {
        let mut b = *self;
        match grip {
            Grip::Move => b.center = self.center + (to - from),
            Grip::Draw => {
                let clamp = |p: Pos2| pos2(p.x.clamp(0.0, img.x), p.y.clamp(0.0, img.y));
                let (a, z) = (clamp(from), clamp(to));
                let (mut w, mut h) = ((z.x - a.x).abs().max(1.0), (z.y - a.y).abs().max(1.0));
                if let Some(ratio) = self.aspect.ratio(img) {
                    if w / ratio > h {
                        h = w / ratio;
                    } else {
                        w = h * ratio;
                    }
                }
                let x0 = if z.x >= a.x { a.x } else { a.x - w };
                let y0 = if z.y >= a.y { a.y } else { a.y - h };
                b.angle = 0.0;
                b.size = vec2(w, h);
                b.center = pos2(x0 + w / 2.0, y0 + h / 2.0);
            }
            Grip::Turn => {
                let a0 = (from - self.center).angle();
                let a1 = (to - self.center).angle();
                let mut d = (a1 - a0).to_degrees();
                if d > 180.0 {
                    d -= 360.0;
                } else if d < -180.0 {
                    d += 360.0;
                }
                b.angle = (self.angle + d).clamp(-45.0, 45.0);
            }
            Grip::Side(sx, sy) => {
                let d = self.to_local(to) - self.to_local(from);
                let (hw, hh) = (self.size.x / 2.0, self.size.y / 2.0);
                let (mut l, mut r, mut t, mut bt) = (-hw, hw, -hh, hh);
                match sx {
                    -1 => l = (l + d.x).min(r - 1.0),
                    1 => r = (r + d.x).max(l + 1.0),
                    _ => {}
                }
                match sy {
                    -1 => t = (t + d.y).min(bt - 1.0),
                    1 => bt = (bt + d.y).max(t + 1.0),
                    _ => {}
                }
                if let Some(ratio) = self.aspect.ratio(img) {
                    // Keep proportions: the dragged dimension leads; corners
                    // follow the larger change.
                    let (w, h) = (r - l, bt - t);
                    let (w, h) = match (sx, sy) {
                        (0, _) => (h * ratio, h),
                        (_, 0) => (w, w / ratio),
                        _ if w / ratio > h => (w, w / ratio),
                        _ => (h * ratio, h),
                    };
                    // Grow from the fixed side(s); centered on free axes.
                    let (cl, cr) = match sx {
                        -1 => (r - w, r),
                        1 => (l, l + w),
                        _ => ((l + r) / 2.0 - w / 2.0, (l + r) / 2.0 + w / 2.0),
                    };
                    let (ct, cb) = match sy {
                        -1 => (bt - h, bt),
                        1 => (t, t + h),
                        _ => ((t + bt) / 2.0 - h / 2.0, (t + bt) / 2.0 + h / 2.0),
                    };
                    (l, r, t, bt) = (cl, cr, ct, cb);
                }
                b.size = vec2(r - l, bt - t);
                b.center = self.to_world((l + r) / 2.0, (t + bt) / 2.0);
            }
        }
        b.keep_inside(img);
        b
    }

    /// Is this the whole picture, level (nothing to crop)?
    pub fn is_whole(&self, img: Vec2) -> bool {
        self.angle == 0.0
            && (self.size - img).length() < 0.5
            && (self.center - pos2(img.x / 2.0, img.y / 2.0)).length() < 0.5
    }

    /// The crop operation's parameters: the result is the frame's contents
    /// (a frame turned clockwise turns the picture counter-clockwise).
    pub fn params(&self) -> Map<String, Value> {
        let (w, h) = (self.size.x.round().max(1.0), self.size.y.round().max(1.0));
        let mut m = Map::new();
        m.insert("x".into(), json!((self.center.x - w / 2.0).round() as i64));
        m.insert("y".into(), json!((self.center.y - h / 2.0).round() as i64));
        m.insert("width".into(), json!(w as i64));
        m.insert("height".into(), json!(h as i64));
        m.insert("angle".into(), json!((self.angle * 100.0).round() / 100.0));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UX-192: inside the whole-picture frame a drag draws a new
    /// frame, in any direction, kept on the picture and to the proportions.
    #[test]
    fn a_drag_inside_the_whole_frame_draws_a_new_one() {
        let img = vec2(200.0, 100.0);
        let b = CropBox::whole(1, 1, img, Aspect::Free);
        assert_eq!(b.grip_for(pos2(40.0, 20.0), 4.0, img), Grip::Draw);
        let n = b.dragged(Grip::Draw, pos2(40.0, 20.0), pos2(160.0, 80.0), img);
        assert_eq!((n.center, n.size), (pos2(100.0, 50.0), vec2(120.0, 60.0)));
        let back = b.dragged(Grip::Draw, pos2(160.0, 80.0), pos2(40.0, 20.0), img);
        assert_eq!((back.center, back.size), (n.center, n.size));
        let off = b.dragged(Grip::Draw, pos2(150.0, 50.0), pos2(400.0, 300.0), img);
        assert_eq!(
            (off.center, off.size),
            (pos2(175.0, 75.0), vec2(50.0, 50.0))
        );
        let sq = CropBox::whole(1, 1, img, Aspect::Ratio(1.0, 1.0));
        let s = CropBox {
            size: img,
            center: pos2(100.0, 50.0),
            ..sq
        };
        let d = s.dragged(Grip::Draw, pos2(10.0, 10.0), pos2(50.0, 30.0), img);
        assert_eq!(d.size, vec2(40.0, 40.0));
        // A frame already drawn moves.
        assert_eq!(n.grip_for(pos2(100.0, 50.0), 4.0, img), Grip::Move);
    }

    const IMG: Vec2 = vec2(400.0, 300.0);

    #[test]
    fn local_and_world_coordinates_invert() {
        let mut b = CropBox::whole(1, 0, IMG, Aspect::Free);
        b.angle = 17.0;
        let p = pos2(123.0, 45.0);
        let back = b.to_world(b.to_local(p).x, b.to_local(p).y);
        assert!((back - p).length() < 1e-3);
    }

    #[test]
    fn dragging_a_corner_resizes_from_the_opposite_one() {
        let b = CropBox::whole(1, 0, IMG, Aspect::Free);
        let n = b.dragged(
            Grip::Side(1, 1),
            pos2(400.0, 300.0),
            pos2(300.0, 250.0),
            IMG,
        );
        assert_eq!(n.size, vec2(300.0, 250.0));
        assert_eq!(n.corners()[0], pos2(0.0, 0.0), "top-left stays");
        assert_eq!(b.grip_at(pos2(399.0, 150.0), 6.0), Grip::Side(1, 0));
        assert_eq!(b.grip_at(pos2(200.0, 150.0), 6.0), Grip::Move);
    }

    #[test]
    fn proportions_are_kept() {
        let b = CropBox::whole(1, 0, IMG, Aspect::Ratio(1.0, 1.0));
        assert!((b.size.x - b.size.y).abs() < 1e-3);
        let n = b.dragged(
            Grip::Side(1, 0),
            pos2(b.corners()[1].x, 150.0),
            pos2(b.corners()[1].x - 50.0, 150.0),
            IMG,
        );
        assert!((n.size.x - n.size.y).abs() < 1e-3);
    }

    #[test]
    fn the_box_stays_on_the_picture() {
        let b = CropBox::whole(1, 0, IMG, Aspect::Free);
        let n = b.dragged(Grip::Move, pos2(200.0, 150.0), pos2(900.0, 150.0), IMG);
        assert_eq!(
            n.center, b.center,
            "already as large as the picture: cannot move"
        );
        let small = b.dragged(
            Grip::Side(1, 1),
            pos2(400.0, 300.0),
            pos2(100.0, 100.0),
            IMG,
        );
        let moved = small.dragged(Grip::Move, small.center, pos2(1000.0, 1000.0), IMG);
        assert_eq!(
            moved.corners()[2],
            pos2(400.0, 300.0),
            "pushed to the corner"
        );
        // Turning shrinks it to fit.
        let turned = b.dragged(Grip::Turn, pos2(400.0, 150.0), pos2(400.0, 250.0), IMG);
        assert!(turned.angle > 10.0 && turned.size.x < 400.0);
    }

    #[test]
    fn the_crop_operation_returns_the_frames_contents() {
        use crate::engine::catalog;
        // A picture with one red dot; a turned frame around it.
        let mut img = crate::core::Image::new(400, 300, [0, 0, 0]);
        for y in 0..300 {
            for x in 0..400 {
                img.set(x, y, [(x / 2) as u8, (y / 2) as u8, 60]);
            }
        }
        let mut b = CropBox::whole(1, 0, IMG, Aspect::Free);
        b.size = vec2(120.0, 80.0);
        b.angle = 20.0;
        b.center = pos2(210.0, 140.0);
        let corner = b.corners()[1]; // top-right of the frame, in the picture
        let out = catalog::run(
            catalog::find("crop").unwrap(),
            &b.params(),
            &img,
            None,
            &catalog::Images::new(),
        )
        .unwrap();
        assert_eq!((out.w, out.h), (120, 80));
        let want = img.get(corner.x as usize, corner.y as usize);
        let got = out.get(119, 0);
        assert!(
            want.iter().zip(got).all(|(a, b)| a.abs_diff(b) <= 3),
            "{want:?} vs {got:?}"
        );
    }

    #[test]
    fn params_describe_the_frame() {
        let mut b = CropBox::whole(1, 0, IMG, Aspect::Free);
        assert!(b.is_whole(IMG));
        b = b.dragged(Grip::Side(-1, -1), pos2(0.0, 0.0), pos2(100.0, 50.0), IMG);
        let p = b.params();
        assert_eq!(
            (
                p["x"].as_i64(),
                p["y"].as_i64(),
                p["width"].as_i64(),
                p["height"].as_i64()
            ),
            (Some(100), Some(50), Some(300), Some(250))
        );
    }
}
