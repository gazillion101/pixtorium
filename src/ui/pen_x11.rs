//! UX-351: a pen's pressure on Linux under X11.
//!
//! winit does not pass a graphics tablet's pressure on, so a thread of our
//! own listens to the X server's XInput2 raw events (every device's raw
//! valuators, whichever window has the pointer) and reports the pressure of
//! a pen touching the tablet to `pressure::set_hardware`, as the trackpad's
//! force does on a Mac; lifting the pen clears it. Mice have no pressure
//! valuator, so they are left alone. Where there is no X server (Wayland
//! without XWayland tablets, a terminal) nothing starts.

/// What the pressure axis of one device looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub struct Axis {
    /// The valuator's number among the device's axes.
    pub number: u16,
    pub min: f64,
    pub max: f64,
}

/// The pressure, 0..=1, in a raw event that carries `mask` (the bits of the
/// valuators it has, lowest first) and `values` (their raw values, in the
/// same order), or `None` when the event holds no pressure.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub fn pressure_in(mask: &[u32], values: &[f64], axis: Axis) -> Option<f32> {
    let n = axis.number as usize;
    if mask.get(n / 32).is_none_or(|w| w & (1 << (n % 32)) == 0) {
        return None;
    }
    // The values are those of the set bits only: count the ones before it.
    let before: usize = mask
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let upto = if i < n / 32 {
                *w
            } else if i == n / 32 {
                *w & ((1u32 << (n % 32)) - 1)
            } else {
                0
            };
            upto.count_ones() as usize
        })
        .sum();
    let v = *values.get(before)?;
    let span = axis.max - axis.min;
    (span > 0.0).then(|| (((v - axis.min) / span) as f32).clamp(0.0, 1.0))
}

#[cfg(all(unix, not(target_os = "macos"), not(target_arch = "wasm32")))]
mod x11 {
    use super::{Axis, pressure_in};
    use crate::ui::pressure::set_hardware;
    use std::collections::HashMap;
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xinput::{self, ConnectionExt as _, DeviceClassData, XIEventMask};
    use x11rb::protocol::xproto::ConnectionExt as _;

    fn fp(v: xinput::Fp3232) -> f64 {
        v.integral as f64 + v.frac as f64 / 4_294_967_296.0
    }

    /// The pressure axis of every device that has one, by device.
    fn pressure_axes(
        conn: &impl Connection,
    ) -> Result<HashMap<u16, Axis>, Box<dyn std::error::Error>> {
        let mut axes = HashMap::new();
        for info in conn
            .xinput_xi_query_device(xinput::Device::ALL)?
            .reply()?
            .infos
        {
            for class in info.classes {
                if let DeviceClassData::Valuator(v) = class.data {
                    let name = conn.get_atom_name(v.label)?.reply()?.name;
                    if name == b"Abs Pressure" {
                        axes.insert(
                            info.deviceid,
                            Axis {
                                number: v.number,
                                min: fp(v.min),
                                max: fp(v.max),
                            },
                        );
                    }
                }
            }
        }
        Ok(axes)
    }

    fn listen() -> Result<(), Box<dyn std::error::Error>> {
        let (conn, screen) = x11rb::connect(None)?;
        conn.xinput_xi_query_version(2, 0)?.reply()?;
        let axes = pressure_axes(&conn)?;
        if axes.is_empty() {
            // No pen now; a pen plugged in later is found at the next start.
            return Ok(());
        }
        let root = conn.setup().roots[screen].root;
        let mask = XIEventMask::RAW_MOTION
            | XIEventMask::RAW_BUTTON_PRESS
            | XIEventMask::RAW_BUTTON_RELEASE;
        conn.xinput_xi_select_events(
            root,
            &[xinput::EventMask {
                deviceid: xinput::Device::ALL.into(),
                mask: vec![mask],
            }],
        )?
        .check()?;
        // PIXTORIUM_PEN_DEBUG=1 prints what the pen reports.
        let debug = std::env::var_os("PIXTORIUM_PEN_DEBUG").is_some();
        if debug {
            eprintln!(
                "pen pressure: listening to devices {:?}",
                axes.keys().collect::<Vec<_>>()
            );
        }
        loop {
            let event = conn.wait_for_event()?;
            let (raw, released) = match &event {
                Event::XinputRawMotion(e) | Event::XinputRawButtonPress(e) => (e, false),
                Event::XinputRawButtonRelease(e) => (e, true),
                _ => continue,
            };
            let Some(&axis) = axes.get(&raw.sourceid) else {
                continue;
            };
            if released {
                set_hardware(None);
                continue;
            }
            let values: Vec<f64> = raw.axisvalues_raw.iter().map(|&v| fp(v)).collect();
            if let Some(p) = pressure_in(&raw.valuator_mask, &values, axis) {
                if debug {
                    eprintln!("pen {}: pressure {p:.3}", raw.sourceid);
                }
                // A pen above the tablet reports 0: no pressure, not a feather.
                set_hardware((p > 0.0).then_some(p));
            }
        }
    }

    pub fn install() {
        use std::sync::Once;
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            if std::env::var_os("DISPLAY").is_none() {
                return;
            }
            let _ = std::thread::Builder::new()
                .name("pen-pressure".into())
                .spawn(|| {
                    // Any failure (no XInput2, the server going away) just
                    // leaves the pen without pressure.
                    let _ = listen();
                });
        });
    }
}

/// Starts reading a pen's pressure (once).
pub fn install() {
    #[cfg(all(unix, not(target_os = "macos"), not(target_arch = "wasm32")))]
    x11::install();
}

#[cfg(test)]
mod tests {
    use super::*;

    const AXIS: Axis = Axis {
        number: 2,
        min: 0.0,
        max: 2047.0,
    };

    /// The pressure is read from its place among the valuators present.
    #[test]
    fn pressure_is_found_among_the_valuators_present() {
        // X, Y and pressure present (bits 0, 1, 2): pressure is the third value.
        let p = pressure_in(&[0b111], &[100.0, 200.0, 1023.5], AXIS).unwrap();
        assert!((p - 0.5).abs() < 1e-3, "{p}");
        // Only pressure present: it is the first value.
        let p = pressure_in(&[0b100], &[2047.0], AXIS).unwrap();
        assert_eq!(p, 1.0);
        // Pressure present with tilt (bit 3) after it, and X (bit 0) before.
        let p = pressure_in(&[0b1101], &[10.0, 512.0, 3.0], AXIS).unwrap();
        assert!((p - 0.25).abs() < 1e-3, "{p}");
    }

    /// An event without the pressure axis says nothing about pressure.
    #[test]
    fn an_event_without_pressure_says_none() {
        assert_eq!(pressure_in(&[0b011], &[1.0, 2.0], AXIS), None);
        assert_eq!(pressure_in(&[], &[], AXIS), None);
    }

    /// Axes past the first 32 are found in the later words of the mask.
    #[test]
    fn a_high_axis_number_is_found_in_a_later_word() {
        let axis = Axis {
            number: 33,
            min: 0.0,
            max: 100.0,
        };
        // Bits 0 and 33 set: the second value.
        let p = pressure_in(&[0b1, 0b10], &[7.0, 25.0], axis).unwrap();
        assert!((p - 0.25).abs() < 1e-6, "{p}");
    }

    /// Values past the range are clamped; a flat range gives nothing.
    #[test]
    fn pressure_is_clamped_and_needs_a_range() {
        assert_eq!(pressure_in(&[0b100], &[5000.0], AXIS), Some(1.0));
        assert_eq!(pressure_in(&[0b100], &[-3.0], AXIS), Some(0.0));
        let flat = Axis {
            number: 2,
            min: 5.0,
            max: 5.0,
        };
        assert_eq!(pressure_in(&[0b100], &[5.0], flat), None);
    }
}
