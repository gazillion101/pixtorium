//! Extreme / hostile parameters must not panic, overflow or hang.

use crate::core::{Image, Rect};
use crate::ops::fx::enhance_b::*;

fn img(w: usize, h: usize) -> Image {
    let mut i = Image::new(w, h, [0; 3]);
    for y in 0..h {
        for x in 0..w {
            i.set(
                x,
                y,
                [
                    (x * 37 % 256) as u8,
                    (y * 91 % 256) as u8,
                    ((x ^ y) * 13 % 256) as u8,
                ],
            );
        }
    }
    i
}

#[test]
fn extreme_parameters_do_not_panic() {
    for &(w, h) in &[(1, 1), (1, 9), (9, 1), (13, 7)] {
        let s = img(w, h);
        let r = s.rect();
        for &big in &[0usize, 1, 2, 1_000_000, usize::MAX / 4] {
            let i = big.min(i32::MAX as usize) as i32;
            let u = big.min(u32::MAX as usize) as u32;
            for &neg in &[i, -i, i32::MIN, i32::MAX] {
                sharpsmooth::sharpsmooth(
                    &s,
                    r,
                    &sharpsmooth::SharpsmoothParams {
                        gap: neg,
                        contrast: neg,
                        cell_x: big,
                        cell_y: big,
                    },
                );
                sigma_filter::sigma_filter(
                    &s,
                    r,
                    &sigma_filter::SigmaFilterParams {
                        gap: neg,
                        cell_x: big,
                        cell_y: big,
                    },
                );
                smartsharp::smartsharp(
                    &s,
                    r,
                    &smartsharp::SmartsharpParams {
                        contrast: neg,
                        degree: neg,
                        gap: neg,
                        cell_x: big,
                        cell_y: big,
                    },
                );
                engrave::engrave(&s, r, &engrave::EngraveParams { lightness: neg });
                strokes::strokes(&s, r, &strokes::StrokesParams { tolerance: neg });
                focus::focus(&s, r, &focus::FocusParams { focus: neg });
                soft_focus::soft_focus(
                    &s,
                    r,
                    &soft_focus::SoftFocusParams {
                        inner: neg,
                        outer: -neg.saturating_add(1),
                    },
                );
                wind_out::wind_out(
                    &s,
                    r,
                    &wind_out::WindOutParams {
                        color: [1, 2, 3],
                        phase: neg,
                    },
                );
            }
            demoire::demoire(
                &s,
                r,
                &demoire::DemoireParams {
                    percent: u,
                    cell_x: big,
                    cell_y: big,
                },
            );
            shadows_up::shadows_up(
                &s,
                r,
                &shadows_up::ShadowsUpParams {
                    percent: u,
                    shadow: u,
                    cell_x: big,
                    cell_y: big,
                },
            );
            note_paper::note_paper(
                &s,
                r,
                &note_paper::NotePaperParams {
                    levels: u,
                    relief: u,
                    grain: u,
                    seed: u,
                },
            );
            for rows in [
                deinterlace::DeinterlaceRows::Even,
                deinterlace::DeinterlaceRows::Odd,
                deinterlace::DeinterlaceRows::Both,
            ] {
                deinterlace::deinterlace(
                    &s,
                    r,
                    &deinterlace::DeinterlaceParams {
                        size: big,
                        shift: big,
                        rows,
                    },
                );
            }
        }
        // Empty ROI returns the source unchanged.
        let e = Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        };
        assert_eq!(sigma_filter::sigma_filter(&s, e, &Default::default()), s);
    }
}
