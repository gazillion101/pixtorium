//! UX-317: Effects › Water & glass › Vitrage: the picture as a stained-glass
//! window.
//!
//! The picture is cut into pieces of glass (the cells of scattered points,
//! closer together where the picture has fine detail, so small things get
//! small pieces and thin lead); each piece takes the picture's average color there,
//! made bolder, a little different from its neighbors, brighter toward the
//! middle as if lit from behind and streaked like real glass; the pieces
//! are held by a skeleton of lead: rounded metal lines lit from the upper
//! left, with soldered blobs where they meet and a shadow on the glass
//! beside them.

use crate::core::{Image, Rect};
use crate::ops::develop::color::{par_each, par_fill};
use crate::ops::fx::texture_fill::craquelure::{hash, noise, unit};

/// Vitrage's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// The pieces' size in pixels.
    pub size: u32,
    /// How much smaller the pieces are where the picture has small details,
    /// 0..=100 (0: all the same size).
    pub detail: u32,
    /// How thick the lead lines are, 0..=100 (0: none).
    pub lead: u32,
    /// How bold the colors are, 0..=100.
    pub color: u32,
    /// How much light shines through the middle of each piece, 0..=100.
    pub light: u32,
    /// How streaked the glass is, 0..=100.
    pub texture: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            size: 32,
            detail: 50,
            lead: 35,
            color: 60,
            light: 50,
            texture: 40,
            seed: 1,
        }
    }
}

/// What a pixel knows of the pieces around it: its piece, how far it is
/// from the piece's point (in the piece's own size), how far from the border
/// with the next piece and with the third nearest (where three pieces meet
/// both are small), and the direction from its own point to the next piece's.
struct Cell {
    owner: u32,
    near: f32,
    edge: f32,
    edge3: f32,
    dir: (f32, f32),
}

/// One piece of glass: where its point is and how big the piece is.
#[derive(Clone, Copy)]
struct Piece {
    x: f32,
    y: f32,
    size: f32,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much small detail there is around each pixel, 0..1: the strength of
/// the picture's edges, spread over about half a piece.
fn detail_map(src: &Image, c: f32) -> Vec<f32> {
    use crate::ops::develop::guided::box_mean;
    let (w, h) = (src.w, src.h);
    let luma: Vec<f32> = src
        .px
        .iter()
        .map(|q| 0.3 * q[0] as f32 + 0.59 * q[1] as f32 + 0.11 * q[2] as f32)
        .collect();
    let soft = box_mean(&luma, w, h, ((c / 16.0) as usize).max(1));
    let mut grad = vec![0f32; w * h];
    par_each(&mut grad, |k, g| {
        let (x, y) = (k % w, k / w);
        let at = |x: usize, y: usize| soft[y * w + x];
        let dx = at((x + 1).min(w - 1), y) - at(x.saturating_sub(1), y);
        let dy = at(x, (y + 1).min(h - 1)) - at(x, y.saturating_sub(1));
        *g = dx.hypot(dy);
    });
    let mut area = box_mean(&grad, w, h, ((c * 0.5) as usize).max(1));
    // The strongest detail of the picture counts as 1, but a nearly flat
    // picture has none.
    let mut sample: Vec<f32> = area
        .iter()
        .step_by((w * h / 20_000).max(1))
        .copied()
        .collect();
    sample.sort_by(|a, b| a.total_cmp(b));
    let top = sample[(sample.len() * 95 / 100).min(sample.len() - 1)].max(2.0);
    par_each(&mut area, |_, v| *v = (*v / top).clamp(0.0, 1.0));
    area
}

/// The points of the pieces: scattered so that no two are closer than about
/// the size of the pieces there (`size`, smaller where `detail` is high),
/// each point in its own random place.
fn pieces(w: usize, h: usize, c: f32, detail: &[f32], amount: f32, seed: u32) -> Vec<Piece> {
    let size_at = |x: f32, y: f32| {
        let (ix, iy) = (
            x.clamp(0.0, w as f32 - 1.0) as usize,
            y.clamp(0.0, h as f32 - 1.0) as usize,
        );
        (c * (1.0 - 0.85 * amount * detail[iy * w + ix])).max(3.0)
    };
    // Candidates: one in each square of the smallest piece's size, tried in
    // a random order; one is taken if no taken point is too near.
    let g = (c * (1.0 - 0.85 * amount)).max(3.0);
    let margin = c;
    let (nx, ny) = (
        ((w as f32 + 2.0 * margin) / g).ceil() as i64,
        ((h as f32 + 2.0 * margin) / g).ceil() as i64,
    );
    let mut order: Vec<(u32, i64, i64)> = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .map(|(i, j)| (hash(i, j, seed ^ 0xabcd) & 0xff_ffff, i, j))
        .collect();
    order.sort_unstable();
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); (nx * ny) as usize];
    let mut taken: Vec<Piece> = Vec::new();
    for (_, i, j) in order {
        let hh = hash(i, j, seed);
        let x = (i as f32 + 0.1 + 0.8 * unit(hh)) * g - margin;
        let y = (j as f32 + 0.1 + 0.8 * unit(hh.rotate_left(16) ^ 0x9e37_79b9)) * g - margin;
        let size = size_at(x, y);
        let reach = (size.max(c * 0.5) / g).ceil() as i64 + 1;
        let (ci, cj) = (i, j);
        let mut free = true;
        'look: for jj in (cj - reach).max(0)..=(cj + reach).min(ny - 1) {
            for ii in (ci - reach).max(0)..=(ci + reach).min(nx - 1) {
                for &t in &grid[(jj * nx + ii) as usize] {
                    let t = taken[t as usize];
                    let need = 0.9 * 0.5 * (size + t.size);
                    if (t.x - x).powi(2) + (t.y - y).powi(2) < need * need {
                        free = false;
                        break 'look;
                    }
                }
            }
        }
        if free {
            grid[(j * nx + i) as usize].push(taken.len() as u32);
            taken.push(Piece { x, y, size });
        }
    }
    taken
}

/// Makes `roi` of `src` a stained-glass window; pixels outside are unchanged.
pub fn vitrage(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let (w, h) = (src.w, src.h);
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w == 0 || roi.h == 0 {
        return out;
    }
    let c = p.size.max(4) as f32;
    let seed = p.seed;
    let amount = p.detail.min(100) as f32 / 100.0;
    let detail = if amount > 0.0 {
        detail_map(src, c)
    } else {
        vec![0.0; w * h]
    };
    let pcs = pieces(w, h, c, &detail, amount, seed);
    // The points in square buckets, to find the nearest of them quickly.
    let b = (c * 0.5).max((c * (1.0 - 0.85 * amount)).max(3.0));
    let margin = c;
    let (bw, bh) = (
        ((w as f32 + 2.0 * margin) / b).ceil() as i64,
        ((h as f32 + 2.0 * margin) / b).ceil() as i64,
    );
    let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); (bw * bh) as usize];
    for (k, t) in pcs.iter().enumerate() {
        let (i, j) = (
            (((t.x + margin) / b) as i64).clamp(0, bw - 1),
            (((t.y + margin) / b) as i64).clamp(0, bh - 1),
        );
        buckets[(j * bw + i) as usize].push(k as u32);
    }
    let mut cells: Vec<Cell> = (0..w * h)
        .map(|_| Cell {
            owner: 0,
            near: 0.0,
            edge: 0.0,
            edge3: f32::MAX,
            dir: (0.0, 0.0),
        })
        .collect();
    par_each(&mut cells, |k, cell| {
        let (px, py) = ((k % w) as f32 + 0.5, (k / w) as f32 + 0.5);
        let (ci, cj) = (
            (((px + margin) / b) as i64).clamp(0, bw - 1),
            (((py + margin) / b) as i64).clamp(0, bh - 1),
        );
        // The three nearest points, in order, looking ring by ring of
        // buckets until nothing farther out can be nearer.
        let mut best = (f32::MAX, 0usize);
        let mut second = (f32::MAX, 0usize);
        let mut third = (f32::MAX, 0usize);
        let mut ring = 0i64;
        loop {
            for j in (cj - ring).max(0)..=(cj + ring).min(bh - 1) {
                for i in (ci - ring).max(0)..=(ci + ring).min(bw - 1) {
                    if (i - ci).abs().max((j - cj).abs()) != ring {
                        continue;
                    }
                    for &t in &buckets[(j * bw + i) as usize] {
                        let t = t as usize;
                        let d = (pcs[t].x - px).powi(2) + (pcs[t].y - py).powi(2);
                        if d < best.0 {
                            third = second;
                            second = best;
                            best = (d, t);
                        } else if d < second.0 {
                            third = second;
                            second = (d, t);
                        } else if d < third.0 {
                            third = (d, t);
                        }
                    }
                }
            }
            let reach = ring as f32 * b;
            if (third.0 <= reach * reach && third.0 < f32::MAX)
                || (ring > bw.max(bh) && best.0 < f32::MAX)
            {
                break;
            }
            ring += 1;
            if ring > bw.max(bh) + 1 {
                break;
            }
        }
        if best.0 == f32::MAX {
            return;
        }
        let (a, s2) = (pcs[best.1], pcs[second.1]);
        // Distance to the line half way between the two nearest points.
        let sep = ((a.x - s2.x).powi(2) + (a.y - s2.y).powi(2))
            .sqrt()
            .max(1e-3);
        cell.owner = best.1 as u32;
        cell.near = best.0.sqrt() / a.size;
        if second.0 < f32::MAX {
            cell.edge = (second.0 - best.0) / (2.0 * sep);
            cell.dir = ((s2.x - a.x) / sep, (s2.y - a.y) / sep);
        } else {
            cell.edge = f32::MAX;
        }
        if third.0 < f32::MAX {
            let s3 = pcs[third.1];
            let sep3 = ((a.x - s3.x).powi(2) + (a.y - s3.y).powi(2))
                .sqrt()
                .max(1e-3);
            cell.edge3 = (third.0 - best.0) / (2.0 * sep3);
        }
    });
    // Each piece's average color.
    let mut sums = vec![[0u64; 4]; pcs.len().max(1)];
    for (k, cell) in cells.iter().enumerate() {
        let q = src.px[k];
        let s = &mut sums[cell.owner as usize];
        s[0] += q[0] as u64;
        s[1] += q[1] as u64;
        s[2] += q[2] as u64;
        s[3] += 1;
    }
    let bold = p.color.min(100) as f32 / 100.0;
    let light = p.light.min(100) as f32 / 100.0;
    let streak = p.texture.min(100) as f32 / 100.0;
    let lead_share = p.lead.min(100) as f32 / 100.0 * 0.3;
    // The glass of every piece: bolder, a little lighter or darker than the
    // next.
    let glass: Vec<[f32; 3]> = sums
        .iter()
        .enumerate()
        .map(|(id, s)| {
            let n = s[3].max(1) as f32;
            let avg = [s[0] as f32 / n, s[1] as f32 / n, s[2] as f32 / n];
            let l = 0.3 * avg[0] + 0.59 * avg[1] + 0.11 * avg[2];
            let gain = 1.0 + 1.3 * bold;
            let vary = 1.0 + 0.16 * (unit(hash(id as i64, 7, seed ^ 0x51a5)) - 0.5);
            std::array::from_fn(|k| (l + (avg[k] - l) * gain) * vary)
        })
        .collect();
    par_fill(&mut out, roi, |x, y| {
        let (x, y) = (roi.x + x, roi.y + y);
        let k = y * w + x;
        let cell = &cells[k];
        let size = pcs.get(cell.owner as usize).map_or(c, |t| t.size);
        // The lead's width: a share of the piece size, never less than a
        // line that can be seen.
        let lead = if p.lead == 0 {
            0.0
        } else {
            (lead_share * size).max(1.6)
        };
        let base = glass[cell.owner as usize];
        let (fx, fy) = (x as f32, y as f32);
        // Light from behind: brightest in the middle of the piece.
        let glow = light * (1.0 - cell.near * 1.6).clamp(0.0, 1.0).powf(1.5);
        // Streaks and ripples of the glass, long across the piece.
        let fine = noise(fx / (size * 0.35), fy / (size * 0.9), seed ^ 0x7a1)
            + 0.5 * noise(fx / (size * 0.12), fy / (size * 0.3), seed ^ 0x7a2);
        let tex = 1.0 + streak * 0.5 * fine;
        // Where three pieces meet the lead is soldered into a blob.
        let join = smooth(1.0 - cell.edge.max(cell.edge3) / (lead * 0.9 + 1e-3));
        let half = lead * 0.5 * (1.0 + 0.7 * join);
        // A shadow on the glass beside the lead.
        let shade = 1.0 - 0.3 * (1.0 - smooth((cell.edge - half) / (0.14 * size)));
        let glass_px: [f32; 3] = std::array::from_fn(|i| {
            let v = base[i] * tex * shade;
            v + (255.0 - v) * 0.4 * glow
        });
        // The lead: a rounded bar of metal. Across it the surface turns from
        // flat on top to steep at the sides; it is lit from the upper left.
        let cover = ((half - cell.edge) + 0.5).clamp(0.0, 1.0);
        let metal = if cover > 0.0 {
            let u = (cell.edge / half.max(1e-3)).clamp(0.0, 1.0);
            let (nx, ny) = (-cell.dir.0 * u, -cell.dir.1 * u);
            let nz = (1.0 - u * u).max(0.0).sqrt();
            let diffuse = (nx * -0.5 + ny * -0.5 + nz * 0.7).max(0.0);
            // A blob is a dome: flat in the middle.
            let diffuse = diffuse * (1.0 - join) + (0.55 + 0.45 * nz) * join;
            let half_vec = (-0.30f32, -0.30f32, 0.90f32);
            let spec = (nx * half_vec.0 + ny * half_vec.1 + nz * half_vec.2)
                .max(0.0)
                .powi(18);
            let grain = 1.0 + 0.08 * noise(fx / 2.5, fy / 2.5, seed ^ 0x1ead);
            let body = [46.0f32, 48.0, 54.0];
            std::array::from_fn(|i| body[i] * (0.25 + 1.05 * diffuse) * grain + 150.0 * spec)
        } else {
            [0.0; 3]
        };
        Some(std::array::from_fn(|i| {
            (glass_px[i] * (1.0 - cover) + metal[i] * cover)
                .round()
                .clamp(0.0, 255.0) as u8
        }))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo() -> Image {
        let mut img = Image::new(200, 150, [0; 3]);
        for y in 0..150 {
            for x in 0..200 {
                let v = if x < 100 {
                    [200, 60, 50]
                } else {
                    [50, 90, 190]
                };
                img.set(x, y, v);
            }
        }
        img
    }

    fn dark(img: &Image) -> usize {
        img.px
            .iter()
            .filter(|q| q[0] < 50 && q[1] < 50 && q[2] < 50)
            .count()
    }

    /// Lead lines hold the pieces: some pixels are nearly black, and with no
    /// lead there are none.
    #[test]
    fn pieces_are_held_by_lead_lines() {
        let img = photo();
        let with = vitrage(&img, img.rect(), &Params::default());
        let none = vitrage(
            &img,
            img.rect(),
            &Params {
                lead: 0,
                ..Default::default()
            },
        );
        assert!(dark(&with) > 300, "{}", dark(&with));
        assert_eq!(dark(&none), 0);
    }

    /// More lead covers more of the glass.
    #[test]
    fn thicker_lead_covers_more() {
        let img = photo();
        let at = |lead| {
            dark(&vitrage(
                &img,
                img.rect(),
                &Params {
                    lead,
                    ..Default::default()
                },
            ))
        };
        assert!(at(80) > at(30) && at(30) > at(10));
    }

    /// Each piece keeps the hue of the picture there: reds stay red and
    /// blues stay blue.
    #[test]
    fn the_glass_keeps_the_pictures_colors() {
        let img = photo();
        let out = vitrage(&img, img.rect(), &Params::default());
        let (mut red, mut blue) = (0, 0);
        for y in 0..150 {
            for x in 0..200 {
                let q = out.get(x, y);
                let lit = q.iter().map(|&v| v as u32).sum::<u32>() > 150;
                if lit && x < 90 && q[0] > q[2] {
                    red += 1;
                }
                if lit && x > 110 && q[2] > q[0] {
                    blue += 1;
                }
            }
        }
        assert!(
            red > 90 * 150 * 3 / 5 && blue > 90 * 150 * 3 / 5,
            "{red} {blue}"
        );
    }

    /// Lead keeps its share of the glass at any piece size: bigger pieces
    /// have thicker, fewer lines.
    #[test]
    fn lead_keeps_its_share_at_any_size() {
        let img = photo();
        let share = |size| {
            dark(&vitrage(
                &img,
                img.rect(),
                &Params {
                    size,
                    ..Default::default()
                },
            )) as f32
                / (200 * 150) as f32
        };
        let (a, b) = (share(20), share(50));
        assert!(
            a > 0.005 && b > 0.005 && (a / b > 0.25) && (a / b < 4.0),
            "{a} {b}"
        );
    }

    /// Small details get small pieces: where the picture is busy there are
    /// more lead lines than with Detail 0, where it is plain no more.
    #[test]
    fn busy_places_get_finer_pieces() {
        let mut img = Image::new(320, 160, [120, 150, 200]);
        for y in 0..160 {
            for x in 160..320 {
                if (x / 8 + y / 8) % 2 == 0 {
                    img.set(x, y, [200, 60, 40]);
                }
            }
        }
        let share = |detail: u32, x0: usize| {
            let out = vitrage(
                &img,
                img.rect(),
                &Params {
                    detail,
                    size: 40,
                    ..Default::default()
                },
            );
            let mut n = 0;
            for y in 0..160 {
                for x in x0..x0 + 160 {
                    let q = out.get(x, y);
                    n += (q[0] < 100 && q[1] < 100 && q[2] < 100) as usize;
                }
            }
            n
        };
        let (busy_flat, busy_fine) = (share(0, 160), share(100, 160));
        let (plain_flat, plain_fine) = (share(0, 0), share(100, 0));
        assert!(
            busy_fine > busy_flat * 3 / 2,
            "{busy_fine} against {busy_flat}"
        );
        assert!(
            plain_fine < plain_flat * 3 / 2,
            "{plain_fine} against {plain_flat}"
        );
    }

    /// Nothing outside the selection changes, and the same seed gives the
    /// same window.
    #[test]
    fn selection_and_seed_are_respected() {
        let img = photo();
        let roi = Rect {
            x: 40,
            y: 30,
            w: 80,
            h: 60,
        };
        let out = vitrage(&img, roi, &Params::default());
        for y in 0..150 {
            for x in 0..200 {
                if !roi.contains(x, y) {
                    assert_eq!(out.get(x, y), img.get(x, y));
                }
            }
        }
        assert_ne!(out, img);
        assert_eq!(out, vitrage(&img, roi, &Params::default()));
        let other = vitrage(
            &img,
            roi,
            &Params {
                seed: 9,
                ..Default::default()
            },
        );
        assert_ne!(out, other);
    }

    /// Tiny and empty pictures do not panic.
    #[test]
    fn tiny_pictures_behave() {
        for (w, h) in [(1, 1), (3, 2), (5, 40)] {
            let img = Image::new(w, h, [120, 80, 40]);
            let _ = vitrage(&img, img.rect(), &Params::default());
        }
        let img = Image::new(10, 10, [1, 2, 3]);
        let empty = Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        };
        assert_eq!(vitrage(&img, empty, &Params::default()), img);
    }

    #[test]
    #[ignore]
    fn render_samples() {
        let Ok(dir) = std::env::var("VITRAGE_OUT") else {
            return;
        };
        let img = crate::formats::load_bytes(
            include_bytes!("../../assets/sample.jpg"),
            Some(crate::formats::Format::Jpeg),
        )
        .unwrap();
        for (name, p) in [
            ("default", Params::default()),
            (
                "flat",
                Params {
                    detail: 0,
                    ..Default::default()
                },
            ),
            (
                "fine",
                Params {
                    detail: 100,
                    ..Default::default()
                },
            ),
            (
                "large",
                Params {
                    size: 70,
                    lead: 50,
                    ..Default::default()
                },
            ),
        ] {
            let out = vitrage(&img, img.rect(), &p);
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
    }
}
