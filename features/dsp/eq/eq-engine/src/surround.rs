//! Multichannel PCM buses use independent histories for each stereo pair
//! and separate mono histories for center and LFE. No object metadata is decoded.
use super::*;
use std::sync::atomic::AtomicU16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Surround51,
    Surround71,
    Atmos714,
    Atmos916,
}

impl Layout {
    /// Host channel order. Each speaker corresponds to one bit in a band mask.
    pub fn speakers(self) -> &'static [&'static str] {
        match self {
            Self::Surround51 => &["L", "R", "C", "LFE", "Ls", "Rs"],
            Self::Surround71 => &["L", "R", "C", "LFE", "Ls", "Rs", "Lrs", "Rrs"],
            Self::Atmos714 => &["L", "R", "C", "LFE", "Ls", "Rs", "Lrs", "Rrs", "Ltf", "Rtf", "Ltr", "Rtr"],
            Self::Atmos916 => &[
                "L", "R", "C", "LFE", "Ls", "Rs", "Lrs", "Rrs", "Lw", "Rw", "Ltf", "Rtf", "Ltm", "Rtm", "Ltr", "Rtr",
            ],
        }
    }
}

pub struct Routing {
    pub(crate) names: &'static [&'static str],
    masks: [AtomicU16; BANDS],
}

impl Routing {
    fn new(layout: Layout) -> Self {
        let names = layout.speakers();
        let all = u16::MAX >> (16 - names.len());
        Self {
            names,
            masks: std::array::from_fn(|_| AtomicU16::new(all)),
        }
    }

    pub(crate) fn mask(&self, band: usize) -> Option<u16> {
        self.masks.get(band).map(|v| v.load(Ordering::Acquire))
    }

    pub(crate) fn select(&self, band: usize, mask: u16) -> bool {
        let Some(slot) = self.masks.get(band) else { return false };
        if u32::from(mask) >> self.names.len() != 0 {
            return false;
        }
        slot.store(mask, Ordering::Release);
        true
    }
}

impl Eq {
    /// Construct outside the callback. The host supplies exactly the layout's
    /// channels in the order returned by Layout::speakers.
    pub fn multichannel(layout: Layout, values: Values, rate: SampleRate, max_frames: u32) -> (EqController, EqProcessor) {
        let (controller, mut processor) = Self::with_values(values, rate, max_frames);
        let routing = Arc::new(Routing::new(layout));
        *controller.routing.lock() = Some(routing.clone());
        processor.surround = Some(Surround::new(routing, values, rate, max_frames, processor.spectral));
        (controller, processor)
    }
}

impl EqController {
    pub fn speakers(&self) -> &'static [&'static str] {
        self.routing.lock().as_ref().map_or(&[], |r| r.names)
    }
    pub fn select_speakers(&self, band: usize, mask: u16) -> bool {
        self.routing.lock().as_ref().is_some_and(|r| r.select(band, mask))
    }
}

pub struct Surround {
    routing: Arc<Routing>,
    groups: Vec<Group>,
}

struct Group {
    channels: [usize; 2],
    stage: Box<Stage>,
    values: Values,
    audio: [Vec<f64>; 2],
    delay: Vec<[f64; 2]>,
    position: usize,
    delayed: bool,
}

impl Surround {
    pub(super) fn reset(&mut self) {
        for group in &mut self.groups {
            group.stage.reset();
        }
    }
    fn new(routing: Arc<Routing>, values: Values, rate: SampleRate, frames: u32, spectral: u32) -> Self {
        let groups = [[0, 1], [2, 2], [3, 3]]
            .into_iter()
            .chain((4..routing.names.len()).step_by(2).map(|i| [i, i + 1]))
            .map(|channels| Group {
                channels,
                stage: Box::new(stage(&values, rate, frames)),
                values,
                audio: std::array::from_fn(|_| vec![0.; frames as usize]),
                delay: vec![[0.; 2]; spectral as usize],
                position: 0,
                delayed: false,
            })
            .collect();
        Self { routing, groups }
    }

    /// The front pair's stage: whose bands a panel shows.
    pub(crate) fn front(&self) -> &Stage {
        &self.groups[0].stage
    }

    pub(crate) fn load(&mut self, input: &audio::AudioBuffer, frames: usize) {
        for group in &mut self.groups {
            for (dst, ch) in group.audio.iter_mut().zip(group.channels) {
                dst[..frames].fill(0.);
                if ch < input.channels() {
                    for (v, x) in dst[..frames].iter_mut().zip(input.channel(ch)) {
                        *v = f64::from(playable(*x));
                    }
                }
            }
        }
    }

    pub(crate) fn render(&mut self, values: Values, latency: u32, span: std::ops::Range<usize>, key: Option<(&[f64], &[f64])>) {
        let masks = self.routing.masks.each_ref().map(|m| m.load(Ordering::Acquire));
        for group in &mut self.groups {
            let next = placed(values, group.channels, &masks);
            if group.values != next {
                sync(&mut group.stage, &next);
                group.values = next;
            }
            let [left, right] = &mut group.audio;
            let (left, right) = (&mut left[span.clone()], &mut right[span.clone()]);
            group.stage.process_keyed(left, right, key);
            // Removing the final spectral band on one group must not advance
            // that group by a full analysis window relative to its neighbors.
            let delayed = group.stage.latency() < latency;
            if delayed && !group.delayed {
                group.delay.fill([0.; 2]);
                group.position = 0;
            }
            group.delayed = delayed;
            if delayed && !group.delay.is_empty() {
                for (l, r) in left.iter_mut().zip(right) {
                    let slot = &mut group.delay[group.position];
                    std::mem::swap(l, &mut slot[0]);
                    std::mem::swap(r, &mut slot[1]);
                    group.position = (group.position + 1) % group.delay.len();
                }
            }
        }
    }

    pub(crate) fn write(&self, out: &mut audio::AudioBuffer, frames: usize, meter: &mut [f32]) {
        meter.fill(0.);
        for group in &self.groups {
            for (i, ch) in group.channels.into_iter().enumerate() {
                if ch >= out.channels() || (i == 1 && ch == group.channels[0]) {
                    continue;
                }
                for ((dst, level), &x) in out.channel_mut(ch)[..frames].iter_mut().zip(meter.iter_mut()).zip(&group.audio[i]) {
                    *dst = x as f32;
                    *level += *dst / self.routing.names.len() as f32;
                }
            }
        }
    }
}

fn placed(mut values: Values, [l, r]: [usize; 2], masks: &[u16; BANDS]) -> Values {
    for (i, mask) in masks.iter().enumerate() {
        let base = STAGE_PARAMETERS + i * BAND_PARAMETERS;
        let placement = &mut values.0[base + 13];
        match (mask & (1 << l) != 0, mask & (1 << r) != 0) {
            (false, false) => {
                values.0[base] = 0.;
                values.0[base + 6] = 0.;
            }
            (true, false) => *placement = 1.,
            (false, true) => *placement = 2.,
            (true, true) if l == r => *placement = 0.,
            (true, true) => {}
        }
    }
    values
}
