//! Playback of continuous readings. The display clock advances the drawing,
//! including between replies. Commands, beat flags and tables stay discrete.
use std::collections::BTreeMap;

use crate::PanelSurface;

#[derive(Default)]
pub(crate) struct Motion(BTreeMap<String, Line>);

struct Line {
    shown: Vec<f64>,
    target: Vec<f64>,
    /// Points that scrolled off the left while the picture was catching up.
    past: Vec<f64>,
    behind: f64,
    received: f64,
    active: bool,
    painted: f64,
}

impl Motion {
    pub(crate) fn receive(&mut self, panel: &mut PanelSurface, name: &str, values: &[f64], t: f64) {
        let continuous = matches!(
            name,
            "input" | "output" | "wet" | "gain_reduction" | "input_trace" | "output_trace" | "gain_reduction_trace"
        ) || name.starts_with("spectrum")
            || name.starts_with("band_reduction_");
        if !continuous || values.is_empty() || !values.iter().all(|v| v.is_finite()) {
            self.0.remove(name);
            panel.feed(name, values, t);
            return;
        }
        if !panel.package().face.meters().any(|(_, feed)| feed == name) {
            return;
        }
        if let Some(line) = self.0.get_mut(name)
            && line.target.len() == values.len()
        {
            line.receive(values, t, name.ends_with("_trace"));
            return;
        }
        panel.feed(name, values, t);
        self.0.insert(
            name.into(),
            Line {
                shown: values.to_vec(),
                target: values.to_vec(),
                past: Vec::new(),
                behind: 0.0,
                received: t,
                active: false,
                painted: t,
            },
        );
    }

    pub(crate) fn moving(&self) -> bool {
        self.0.values().any(Line::moving)
    }

    pub(crate) fn advance(&mut self, panel: &mut PanelSurface, t: f64) {
        for (name, line) in &mut self.0 {
            if line.moving() {
                line.advance(t);
                panel.feed(name, &line.shown, t);
            }
        }
    }
}

impl Line {
    fn moving(&self) -> bool {
        self.active
    }

    fn receive(&mut self, values: &[f64], t: f64, trace: bool) {
        if self.target == values {
            return;
        }
        // Trace points are oldest first. The newest point can still change
        // within an audio block. Find the overlap without comparing that one.
        let n = values.len();
        let shift = if trace && n > 4 {
            (1..=32.min(n / 2)).find(|&k| self.target[k..n - 1] == values[..n - 1 - k])
        } else {
            None
        };
        if let Some(k) = shift {
            self.past.extend_from_slice(&self.target[..k]);
            self.behind += k as f64;
            if self.past.len() > n {
                self.past.drain(..self.past.len() - n);
                self.behind = self.behind.min(n as f64);
            }
        } else {
            self.past.clear();
            self.behind = 0.0;
        }
        self.painted = self.painted.max(t - 8.0);
        self.active = true;
        self.received = t;
        self.target.copy_from_slice(values);
    }

    fn advance(&mut self, t: f64) {
        // A long pause between paints must not count as time chasing a
        // newly arrived reading. Settle exactly so a stopped face sleeps.
        let keep = if t >= self.received + 320.0 {
            0.0
        } else {
            (-(t - self.painted).max(0.0) / 80.0).exp()
        };
        self.active = keep > 0.0;
        self.painted = t;
        if self.behind > 0.0 {
            self.behind *= keep;
            let whole = self.behind.floor() as usize;
            let fraction = self.behind.fract();
            let start = self.past.len() - whole;
            let point = |i: usize| {
                if i < self.past.len() {
                    self.past[i]
                } else {
                    self.target[i - self.past.len()]
                }
            };
            for (i, v) in self.shown.iter_mut().enumerate() {
                let at = start + i;
                *v = point(at) * (1.0 - fraction) + point(at.saturating_sub(1)) * fraction;
            }
            self.past.drain(..start.saturating_sub(1));
        } else {
            for (v, target) in self.shown.iter_mut().zip(&self.target) {
                *v = *target + (*v - *target) * keep;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effect_face::{Held, Place};
    use frame::embed::{PanelLayer, Recording, cpu};
    use kurbo::Affine;

    architect::rt::count_allocations!();

    fn compressor() -> PanelSurface {
        let library = crate::tests::library();
        let mut panel = PanelSurface::new(library.pro("comp").unwrap().at(Some(Place::Phone)));
        panel.show(&Held::new());
        panel
    }

    #[test]
    fn readings_scroll_between_replies_then_sleep() {
        let mut panel = compressor();
        let mut motion = Motion::default();
        for (at, offset) in [(0.0, 0), (75.0, 5), (225.0, 15), (517.0, 34)] {
            let trace: Vec<_> = (0..480).map(|i| -f64::from(i + offset) / 10.0).collect();
            motion.receive(&mut panel, "input_trace", &trace, at);
            motion.receive(&mut panel, "gain_reduction", &[-f64::from(offset)], at);
            if offset == 0 {
                continue;
            }
            for frame in 1..=if offset == 5 { 17 } else { 35 } {
                let before = motion.0["input_trace"].shown[100];
                let gain = motion.0["gain_reduction"].shown[0];
                motion.advance(&mut panel, at + f64::from(frame) * 1000.0 / 120.0);
                assert!(motion.0["input_trace"].shown[100] < before);
                assert!(motion.0["gain_reduction"].shown[0] < gain);
            }
        }
        motion.advance(&mut panel, 900.0);
        assert!(!motion.moving());
        assert_eq!(motion.0["input_trace"].shown[100], -13.4);
    }

    #[test]
    #[ignore = "manual timing of the phone picture, without a compositor"]
    fn phone_picture_cost_and_allocator_calls() {
        for smooth in [false, true] {
            for raster in [false, true] {
                let mut panel = compressor();
                let mut motion = Motion::default();
                let mut cpu = cpu::Rasterizer::new();
                let mut times = Vec::new();
                let mut counts = Vec::new();
                let mut next = 0;
                let mut packets = 0;
                for i in 0..360 {
                    let t = 137.0 + f64::from(i) * 1000.0 / 120.0;
                    let mut feeds = Vec::new();
                    if i == next {
                        next += [9, 18, 10, 14][packets % 4];
                        packets += 1;
                        for (name, db) in [
                            ("input_trace", -18.0),
                            ("output_trace", -22.0),
                            ("gain_reduction_trace", -6.0),
                            ("spectrum", -40.0),
                            ("gain_reduction", -6.0),
                        ] {
                            let n = match name {
                                "spectrum" => 128,
                                "gain_reduction" => 1,
                                _ => 480,
                            };
                            let offset = (t / 15.0).floor();
                            feeds.push((
                                name,
                                (0..n)
                                    .map(|j| db + 4.0 * ((f64::from(j) + offset) * 0.15).sin())
                                    .collect::<Vec<_>>(),
                            ));
                        }
                    }
                    let (time, calls) = architect::rt::allocator_calls(|| {
                        let start = std::time::Instant::now();
                        for (name, values) in &feeds {
                            if smooth {
                                motion.receive(&mut panel, name, values, t);
                            } else {
                                panel.feed(name, values, t);
                            }
                        }
                        let layer = PanelLayer::Moving;
                        if motion.moving() || panel.layer_needs_draw(layer, t) {
                            motion.advance(&mut panel, t);
                            panel.poll(t);
                            if raster {
                                std::hint::black_box(cpu.render(402, 240, 1.0, cpu::STRIP_GROUND, |canvas, at| {
                                    panel.paint_layer(layer, canvas, at, t)
                                }));
                            } else {
                                panel.paint_layer(layer, &mut Recording::new(), Affine::IDENTITY, t);
                            }
                            return Some(start.elapsed().as_micros());
                        }
                        None
                    });
                    if i >= 24
                        && let Some(time) = time
                    {
                        times.push(time);
                        counts.push(calls);
                    }
                }
                times.sort_unstable();
                counts.sort_unstable();
                let n = times.len();
                eprintln!(
                    "smooth={smooth} cpu={raster} packets={packets} paints={n}/336 us median={} p99={} max={} median allocator calls={}",
                    times[n / 2],
                    times[n * 99 / 100],
                    times[n - 1],
                    counts[n / 2]
                );
            }
        }
    }
}
