use crate::core::{Image, LcgRand, Rect};
use crate::ops::fx::enhance_a::*;

fn gradient(w: usize, h: usize) -> Image {
    let mut img = Image::new(w, h, [0; 3]);
    for y in 0..h {
        for x in 0..w {
            img.set(
                x,
                y,
                [
                    (x * 255 / w.max(1)) as u8,
                    (y * 255 / h.max(1)) as u8,
                    ((x + y) * 127 / (w + h).max(1)) as u8,
                ],
            );
        }
    }
    img
}

fn noisy(w: usize, h: usize, seed: u32) -> Image {
    let mut r = LcgRand::new(seed);
    let mut img = gradient(w, h);
    for p in img.px.iter_mut() {
        for c in p.iter_mut() {
            *c = (*c as i32 + (r.rand() % 61) - 30).clamp(0, 255) as u8;
        }
    }
    img
}

fn flat(w: usize, h: usize, c: [u8; 3]) -> Image {
    Image::new(w, h, c)
}

type Op = Box<dyn Fn(&Image, Rect) -> Image>;

fn all_ops() -> Vec<(&'static str, Op)> {
    vec![
        (
            "harmonic",
            Box::new(|s, r| harmonic_smoothing(s, r, &HarmonicSmoothingParams::default())),
        ),
        (
            "harmonic_legacy",
            Box::new(|s, r| {
                harmonic_smoothing(
                    s,
                    r,
                    &HarmonicSmoothingParams {
                        cell_x: 5,
                        cell_y: 7,
                        legacy_precision: true,
                    },
                )
            }),
        ),
        (
            "despeckle",
            Box::new(|s, r| true_despeckle(s, r, &TrueDespeckleParams::default())),
        ),
        (
            "despeckle_big",
            Box::new(|s, r| {
                true_despeckle(
                    s,
                    r,
                    &TrueDespeckleParams {
                        gap: 5,
                        degree: 100,
                        cell_x: 9,
                        cell_y: 5,
                    },
                )
            }),
        ),
        (
            "unsharp",
            Box::new(|s, r| {
                unsharp_mask(
                    s,
                    r,
                    &UnsharpMaskParams {
                        percent: 60,
                        cell_x: 5,
                        cell_y: 5,
                    },
                )
            }),
        ),
        (
            "decontrast",
            Box::new(|s, r| {
                local_decontrast(
                    s,
                    r,
                    &LocalDecontrastParams {
                        gap: 10,
                        degree: 50,
                        cell_x: 5,
                        cell_y: 3,
                    },
                )
            }),
        ),
        (
            "contrast",
            Box::new(|s, r| {
                local_contrast(
                    s,
                    r,
                    &LocalContrastParams {
                        contrast: 20,
                        cell_x: 5,
                        cell_y: 5,
                    },
                )
            }),
        ),
        (
            "custom_sharp2",
            Box::new(|s, r| custom_filter(s, r, &CustomFilterPreset::Sharp2.params())),
        ),
        (
            "custom_wild",
            Box::new(|s, r| {
                let mut p = CustomFilterParams::default();
                for row in p.kernel.iter_mut() {
                    for k in row.iter_mut() {
                        *k = i32::MAX;
                    }
                }
                p.norm = 0;
                p.shift = i32::MIN;
                custom_filter(s, r, &p)
            }),
        ),
    ]
}

#[test]
fn deterministic() {
    let img = noisy(23, 17, 7);
    for (name, op) in all_ops() {
        assert_eq!(op(&img, img.rect()), op(&img, img.rect()), "{name}");
    }
}

#[test]
fn outside_roi_untouched() {
    let img = noisy(30, 20, 3);
    let roi = Rect {
        x: 7,
        y: 5,
        w: 11,
        h: 8,
    };
    for (name, op) in all_ops() {
        let out = op(&img, roi);
        assert_eq!(out.w, img.w);
        assert_eq!(out.h, img.h);
        for y in 0..img.h {
            for x in 0..img.w {
                if !roi.contains(x, y) {
                    assert_eq!(out.get(x, y), img.get(x, y), "{name} at {x},{y}");
                }
            }
        }
    }
}

#[test]
fn tiny_and_edge_images_do_not_panic() {
    let sizes = [(1, 1), (1, 9), (9, 1), (2, 2), (3, 1)];
    for &(w, h) in &sizes {
        let img = noisy(w, h, 11);
        for (_, op) in all_ops() {
            let _ = op(&img, img.rect());
            let _ = op(
                &img,
                Rect {
                    x: w - 1,
                    y: h - 1,
                    w: 5,
                    h: 5,
                },
            );
            let _ = op(
                &img,
                Rect {
                    x: w + 3,
                    y: 0,
                    w: 2,
                    h: 2,
                },
            );
            let _ = op(
                &img,
                Rect {
                    x: 0,
                    y: 0,
                    w: 0,
                    h: 0,
                },
            );
        }
    }
}

#[test]
fn huge_params_are_capped() {
    let img = noisy(12, 9, 5);
    let _ = harmonic_smoothing(
        &img,
        img.rect(),
        &HarmonicSmoothingParams {
            cell_x: usize::MAX,
            cell_y: 1 << 40,
            legacy_precision: false,
        },
    );
    let _ = true_despeckle(
        &img,
        img.rect(),
        &TrueDespeckleParams {
            gap: u32::MAX,
            degree: u32::MAX,
            cell_x: usize::MAX,
            cell_y: usize::MAX,
        },
    );
    let _ = unsharp_mask(
        &img,
        img.rect(),
        &UnsharpMaskParams {
            percent: u32::MAX,
            cell_x: 1000,
            cell_y: 0,
        },
    );
    let _ = local_decontrast(
        &img,
        img.rect(),
        &LocalDecontrastParams {
            gap: u32::MAX,
            degree: u32::MAX,
            cell_x: usize::MAX,
            cell_y: 4,
        },
    );
    let _ = local_contrast(
        &img,
        img.rect(),
        &LocalContrastParams {
            contrast: u32::MAX,
            cell_x: 9999,
            cell_y: 2,
        },
    );
}

// --- defaults: plausible results --------------------------------------------

#[test]
fn defaults_are_identity() {
    let img = gradient(16, 12);
    assert_eq!(
        unsharp_mask(&img, img.rect(), &UnsharpMaskParams::default()),
        img
    );
    assert_eq!(
        local_decontrast(&img, img.rect(), &LocalDecontrastParams::default()),
        img
    );
    assert_eq!(
        local_contrast(&img, img.rect(), &LocalContrastParams::default()),
        img
    );
    assert_eq!(
        custom_filter(&img, img.rect(), &CustomFilterParams::default()),
        img
    );
}

#[test]
fn harmonic_default_smooths_but_keeps_flat_and_linear_close() {
    for v in [0u8, 1, 50, 128, 204, 210, 255] {
        let img = flat(5, 5, [v, v, v]);
        assert_eq!(
            harmonic_smoothing(&img, img.rect(), &Default::default()),
            img,
            "flat {v}"
        );
    }
    let img = gradient(16, 12);
    let out = harmonic_smoothing(&img, img.rect(), &Default::default());
    for (a, b) in img.px.iter().zip(&out.px) {
        for c in 0..3 {
            // the harmonic mean is pulled toward dark values, but on the
            // locally linear gradient it stays close once values are not tiny
            if a[c] >= 60 {
                assert!((a[c] as i32 - b[c] as i32).abs() <= 8, "{a:?} {b:?}");
            }
        }
    }
    let n = noisy(20, 20, 1);
    let o = harmonic_smoothing(&n, n.rect(), &Default::default());
    assert!(roughness(&o) < roughness(&n));
}

fn roughness(img: &Image) -> i64 {
    let mut s = 0i64;
    for y in 0..img.h {
        for x in 1..img.w {
            for c in 0..3 {
                s += (img.get(x, y)[c] as i64 - img.get(x - 1, y)[c] as i64).abs();
            }
        }
    }
    s
}

#[test]
fn despeckle_default_removes_isolated_spikes_only() {
    let mut img = flat(7, 7, [100, 100, 100]);
    img.set(3, 3, [250, 10, 100]);
    let out = true_despeckle(&img, img.rect(), &TrueDespeckleParams::default());
    assert_eq!(out.get(3, 3), [100, 100, 100]);
    assert_eq!(out.get(0, 0), [100, 100, 100]);
    // smooth gradient: nothing deviates by more than the gap
    let g = gradient(16, 12);
    assert_eq!(
        true_despeckle(&g, g.rect(), &TrueDespeckleParams::default()),
        g
    );
    // degree 0 never replaces anything
    let p = TrueDespeckleParams {
        degree: 0,
        ..Default::default()
    };
    assert_eq!(true_despeckle(&img, img.rect(), &p), img);
}

// --- known values worked out by hand ---------------------------------------

#[test]
fn harmonic_legacy_known_values() {
    let p = HarmonicSmoothingParams {
        legacy_precision: true,
        ..Default::default()
    };
    // flat v: N*1024 / (N*floor(1024/(v+1)))
    for (v, expect) in [
        (0u8, 1u8),
        (100, 102),
        (169, 170),
        (170, 204),
        (203, 204),
        (204, 255),
        (205, 255),
        (255, 255),
    ] {
        let img = flat(3, 3, [v, v, v]);
        let o = harmonic_smoothing(&img, img.rect(), &p);
        assert_eq!(o.get(1, 1), [expect; 3], "v={v}");
    }
    // 3x3 with one 0 and eight 255: sum = 1024 + 8*4 = 1056; 9216/1056 = 8
    let mut img = flat(3, 3, [255; 3]);
    img.set(1, 1, [0; 3]);
    assert_eq!(harmonic_smoothing(&img, img.rect(), &p).get(1, 1), [8; 3]);
}

#[test]
fn despeckle_known_value() {
    // 3x3 window, center 200, neighbors 100 except one 180.
    // m = (100*7 + 180) / 8 = 110; gap 30: 200 > 140 -> bright outlier.
    // high = {200} (180 is within 110+30? no: 180 > 140 -> high too) -> |high| = 2,
    // 2*100/9 = 22 <= 35 -> replace by mean of not-high = 700/7 = 100.
    let mut img = flat(3, 3, [100; 3]);
    img.set(1, 1, [200; 3]);
    img.set(0, 0, [180; 3]);
    let o = true_despeckle(
        &img,
        Rect {
            x: 1,
            y: 1,
            w: 1,
            h: 1,
        },
        &TrueDespeckleParams::default(),
    );
    assert_eq!(o.get(1, 1), [100; 3]);
    // degree 22 keeps it (22 > 22 is false -> replaced), degree 21 keeps
    let o = true_despeckle(
        &img,
        Rect {
            x: 1,
            y: 1,
            w: 1,
            h: 1,
        },
        &TrueDespeckleParams {
            degree: 21,
            ..Default::default()
        },
    );
    assert_eq!(o.get(1, 1), [200; 3]);
}

#[test]
fn unsharp_known_value() {
    // center 100 in a field of 50: S = 8*50 + 100 = 500, m = 55;
    // p = 50: (100*100 - 50*55) / 50 = 145
    let mut img = flat(3, 3, [50; 3]);
    img.set(1, 1, [100; 3]);
    let o = unsharp_mask(
        &img,
        img.rect(),
        &UnsharpMaskParams {
            percent: 50,
            ..Default::default()
        },
    );
    assert_eq!(o.get(1, 1), [145; 3]);
    // percent is clamped to 99: (100*100 - 99*55)/1 = 4555 -> 255
    let o = unsharp_mask(
        &img,
        img.rect(),
        &UnsharpMaskParams {
            percent: 500,
            ..Default::default()
        },
    );
    assert_eq!(o.get(1, 1), [255; 3]);
}

#[test]
fn decontrast_known_value() {
    // center 200 among 100s: m = (800+200)/9 = 111; gap 10 -> hi 121;
    // degree 50: 121 + (200-121)*50/100 = 121 + 39 = 160
    let mut img = flat(3, 3, [100; 3]);
    img.set(1, 1, [200; 3]);
    let p = LocalDecontrastParams {
        gap: 10,
        degree: 50,
        ..Default::default()
    };
    assert_eq!(local_decontrast(&img, img.rect(), &p).get(1, 1), [160; 3]);
    // dark side truncates toward zero: center 0 among 100s: m = 88, lo = 78,
    // 78 + (0-78)*50/100 = 78 - 39 = 39
    let mut img = flat(3, 3, [100; 3]);
    img.set(1, 1, [0; 3]);
    assert_eq!(local_decontrast(&img, img.rect(), &p).get(1, 1), [39; 3]);
    // degree 100 clamps into the band
    let p = LocalDecontrastParams {
        gap: 10,
        degree: 100,
        ..Default::default()
    };
    assert_eq!(local_decontrast(&img, img.rect(), &p).get(1, 1), [78; 3]);
}

#[test]
fn local_contrast_known_value() {
    // brightness range: min 3*50, max 3*150 -> mn 50, mx 150; c = 20:
    // hi = 150 + 105*20/100 = 171, lo = 50 - 10 = 40, scale 131, range 100.
    // v = 100: (50*131)/100 + 40 = 65 + 40 = 105
    let mut img = flat(3, 3, [100; 3]);
    img.set(0, 0, [50; 3]);
    img.set(2, 2, [150; 3]);
    let o = local_contrast(
        &img,
        img.rect(),
        &LocalContrastParams {
            contrast: 20,
            ..Default::default()
        },
    );
    assert_eq!(o.get(1, 1), [105; 3]);
    // flat neighborhood is left alone
    let f = flat(5, 5, [200, 10, 30]);
    let o = local_contrast(
        &f,
        f.rect(),
        &LocalContrastParams {
            contrast: 32,
            ..Default::default()
        },
    );
    assert_eq!(o, f);
}

#[test]
fn custom_filter_presets_and_orientation() {
    // North: light from the top. Top row bright -> positive response.
    let mut img = flat(5, 5, [100; 3]);
    for x in 0..5 {
        img.set(x, 1, [110; 3]);
    }
    let o = custom_filter(&img, img.rect(), &CustomFilterPreset::North.params());
    // at (2,2): top row 3*110, middle 110+110-200=20... compute: 330 + (100-200+100) - 300 = 30 -> 158
    assert_eq!(o.get(2, 2), [158; 3]);
    // Smooth 1 on flat -> flat (border clamped, not zero-padded)
    let f = flat(4, 4, [77; 3]);
    assert_eq!(
        custom_filter(&f, f.rect(), &CustomFilterPreset::Smooth1.params()),
        f
    );
    // Laplas on flat -> shift
    let o = custom_filter(&f, f.rect(), &CustomFilterPreset::Laplas2.params());
    assert!(o.px.iter().all(|p| *p == [128; 3]));
    // negative norm inverts
    let p = CustomFilterParams {
        norm: -1,
        shift: 255,
        ..Default::default()
    };
    assert_eq!(custom_filter(&f, f.rect(), &p).get(0, 0), [178; 3]);
    assert_eq!(CustomFilterPreset::ALL.len(), 18);
}

#[test]
fn fil_roundtrip() {
    let p = CustomFilterPreset::SouthWest.params();
    let bytes = write_fil(&p);
    assert_eq!(bytes.len(), 120);
    assert_eq!(&bytes[..12], FIL_MAGIC);
    assert_eq!(parse_fil(&bytes), Some(p));
    assert_eq!(parse_fil(&bytes[..100]), None);
    assert_eq!(parse_fil(b"NotAFilterFile and more bytes......"), None);
}
