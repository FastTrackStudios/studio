//! One insert, with the two custom microphone responses prepared before playback.
use audio::Audio;
use bass_channel::{DEFAULTS, Values};
use bass_channel_dsp::Channel;
use dsp_core::playable;
use parameters::{Automated, Normalized, Parameter};
use processor::{Inputs, Outputs, Port, Processor};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};
use time::{Block, SampleRate};

#[derive(Default, Clone)]
pub struct Meters(Arc<[AtomicU32; 2]>);
impl Meters {
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        vec![(
            "bass".into(),
            self.0
                .iter()
                .map(|v| f64::from(f32::from_bits(v.load(Ordering::Relaxed))))
                .collect(),
        )]
    }
}

#[architect::processor(name = "bass-channel")]
pub struct BassChannel {
    #[value]
    #[init(DEFAULTS)]
    values: Values,
    #[control]
    held: (Vec<Parameter>, u32, u32, u32),
    #[control]
    reader: Meters,
    meters: Meters,
    playing: (f64, f64),
    granted: Option<u32>,
    channel: Box<Channel>,
    automated: Automated,
}

impl BassChannel {
    pub fn make(rate: SampleRate, irs: [Option<&[u8]>; 2]) -> Result<(BassChannelController, BassChannelProcessor), String> {
        Self::with_state(rate, irs, None)
    }

    /// Resolve only the local library key. A missing grid must never
    /// prevent the rest of the insert (or the whole graph) from playing.
    pub fn with_state(
        rate: SampleRate,
        irs: [Option<&[u8]>; 2],
        state: Option<&str>,
    ) -> Result<(BassChannelController, BassChannelProcessor), String> {
        let rate = f64::from(rate.hz());
        let pair = || {
            let load = |bytes: Option<&[u8]>| {
                bytes
                    .map(|data| amp_sim_dsp::Convolver::from_bytes(data, "Custom", rate))
                    .transpose()
            };
            Ok::<_, String>([load(irs[0])?, load(irs[1])?])
        };
        let mut channel = Channel::new(rate, [pair()?, pair()?]).map_err(|e| format!("{e:?}"))?;
        if let Some(key) = bass_channel_dsp::pack::name(state) {
            let grid = bass_channel_dsp::pack::load(key).ok();
            channel.set_cabinet(grid.as_ref());
            channel.set_alignment(bass_channel_dsp::pack::alignment(state));
        }
        let meters = Meters::default();
        Ok(Self::pair(
            (
                bass_channel::parameters(),
                channel.base_latency(),
                channel.base_latency() + channel.pitch_latency(),
                channel.base_latency(),
            ),
            meters.clone(),
            meters,
            (0., 0.),
            None,
            Box::new(channel),
            Automated::new(bass_channel::parameters()),
        ))
    }
}

impl BassChannelController {
    pub fn reader(&self) -> Meters {
        self.reader.lock().clone()
    }
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut next = DEFAULTS;
        let mut held = self.held.lock();
        for (index, value) in values {
            if let Some(p) = held.0.get(index as usize) {
                next[index as usize] = p.plain(value);
            }
        }
        held.1 = if !spectral(&next) { held.3 } else { held.2 };
        drop(held);
        self.set_values(next);
    }
    pub fn latency(&self) -> u32 {
        self.held.lock().1
    }
    pub fn most_latency(&self) -> u32 {
        self.held.lock().2
    }
}

fn spectral(v: &Values) -> bool {
    v[4].round() != 0. && v[40] < 0.5
}

impl Processor for BassChannelProcessor {
    fn restart_dynamics(&mut self, _rolling: bool) {
        self.channel.restart_dynamics();
    }

    fn name(&self) -> &'static str {
        "bass-channel"
    }
    fn ports(&self) -> &'static [Port] {
        const PORTS: [Port; 2] = [Port::input::<Audio>("in"), Port::output::<Audio>("out")];
        &PORTS
    }
    fn latency(&self) -> u32 {
        self.channel.base_latency()
            + if self.playing.0.round() == 0. || self.playing.1 >= 0.5 {
                0
            } else {
                self.channel.pitch_latency()
            }
    }
    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
    }
    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::BlockStart
    }

    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        self.automated.hold(index, value);
    }
    fn release_automation(&mut self) {
        self.automated.release();
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let _ = self.values.updated();
        let mut v = *self.values.read();
        // A transition into or out of the pitch shifter needs the graph's
        // compensation. Automation can move within the granted latency.
        let shifting = spectral(&v);
        self.automated.over(&mut v, |next| spectral(next) == shifting);
        let requested = self.channel.base_latency() + if shifting { self.channel.spectral_latency() } else { 0 };
        if self.granted.is_some_and(|frames| frames != requested) {
            (v[4], v[40]) = self.playing;
        }
        self.playing = (v[4], v[40]);
        self.channel.configure(v);
        if input.channels() == 0 {
            return;
        }
        for i in 0..input.frames().min(out.frames()).min(block.frames as usize) {
            let frame = self
                .channel
                .frame([0, 1].map(|c| f64::from(playable(input.channel(c.min(input.channels() - 1))[i]))));
            for (c, sample) in frame.into_iter().take(out.channels()).enumerate() {
                out.channel_mut(c)[i] = sample as f32;
            }
        }
        for (m, value) in self.meters.0.iter().zip(self.channel.meters()) {
            m.store((value as f32).to_bits(), Ordering::Relaxed);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use processor::{Format, Rig};
    architect::rt::count_allocations!();
    const RATE: SampleRate = SampleRate::constant(48000);
    processor_conformance::suite!(|| BassChannel::make(RATE, [None, None]).unwrap().1);
    #[test]
    fn pack_motion_and_dynamic_drive_allocate_nothing_in_audio() {
        assert_eq!(paths(Some("cabinet:Test:5")).unwrap(), [None, None]);
        let mut bytes = b"CAB1".to_vec();
        for x in [48000u32, 1, 6, 3, 2] {
            bytes.extend(x.to_le_bytes());
        }
        for i in 0..18 {
            for x in [0f32, (i + 1) as f32 / 18., 0.] {
                bytes.extend(x.to_le_bytes());
            }
        }
        let cab = amp_sim_dsp::cab::Cabinet::read(&bytes, 48000).unwrap();
        let mut channel = Channel::new(48000., [[None, None], [None, None]]).unwrap();
        let latency = channel.base_latency();
        channel.set_cabinet(Some(&cab));
        channel.set_alignment(5);
        assert_eq!(channel.base_latency(), latency + 5);
        let mut v = DEFAULTS;
        v[33] = 0.;
        v[41] = 1.;
        architect::rt::assert_no_alloc(|| {
            for i in 0..1024 {
                if i % 64 == 0 {
                    v[27] = i as f64 / 1024.;
                    v[35] = 1. - v[27];
                    channel.configure(v);
                }
                assert!(channel.frame([0.05; 2])[0].is_finite());
            }
        });
    }
    #[test]
    fn its_envelopes_are_heard() {
        processor_conformance::check_rides(
            || BassChannel::make(RATE, [None, None]).unwrap(),
            |controller, index, value| controller.set_all([(index, value)]),
            &bass_channel::parameters(),
            &[("output", 0.2)],
            &["transpose"],
        );
    }
    #[test]
    fn transpose_waits_for_delay_compensation_and_allocates_nothing() {
        let (control, mut processor) = BassChannel::make(RATE, [None, None]).unwrap();
        let mut rig = Rig::new(
            &processor,
            &Format {
                max_frames: 64,
                channels: 2,
                events: 8,
            },
        );
        rig.clear_inputs(64);
        let base = control.latency();
        processor.compensate(base);
        control.set_all([(4, Normalized::new(1.))]);
        assert_eq!(control.latency(), control.most_latency());
        assert_ne!(control.latency(), 0);
        rig.run(&mut processor, &Block::new(0, 64, RATE));
        assert_eq!(processor.latency(), base);
        processor.compensate(control.latency());
        architect::rt::assert_no_alloc(|| rig.run(&mut processor, &Block::new(64, 64, RATE)));
        assert_eq!(processor.latency(), control.latency());
        control.set_all([(4, Normalized::new(1.)), (40, Normalized::new(1.))]);
        assert_eq!(control.latency(), base);
        rig.run(&mut processor, &Block::new(128, 64, RATE));
        assert_eq!(processor.latency(), control.most_latency());
        processor.compensate(base);
        for i in 3..80 {
            architect::rt::assert_no_alloc(|| rig.run(&mut processor, &Block::new(i * 64, 64, RATE)));
        }
        assert_eq!(processor.latency(), base);
        control.set_all([]);
        assert_eq!(control.latency(), base);
    }

    #[test]
    fn matches_model_and_changes_without_allocation() {
        let (control, mut processor) = BassChannel::make(RATE, [None, None]).unwrap();
        let mut direct = Channel::new(48000., [[None, None], [None, None]]).unwrap();
        let mut rig = Rig::new(
            &processor,
            &Format {
                max_frames: 256,
                channels: 2,
                events: 8,
            },
        );
        let block = Block::new(0, 256, RATE);
        rig.clear_inputs(256);
        rig.input::<Audio>(0).unwrap().channel_mut(0)[0] = 0.1;
        architect::rt::assert_no_alloc(|| rig.run(&mut processor, &block));
        for i in 0..256 {
            let expected = direct.frame([if i == 0 { 0.1f32 as f64 } else { 0. }, 0.]);
            assert_eq!(rig.output::<Audio>(0).unwrap().channel(0)[i], expected[0] as f32);
        }
        std::thread::scope(|s| {
            s.spawn(move || {
                for i in 0..1000 {
                    control.set_all([(8, Normalized::new(i as f64 / 1000.)), (20, Normalized::new(0.7))]);
                }
            });
            for i in 1..64 {
                architect::rt::assert_no_alloc(|| rig.run(&mut processor, &Block::new(i * 256, 256, RATE)));
            }
        });
    }
}

/// Optional file names in microphone order, kept in the block's state.
pub fn paths(state: Option<&str>) -> Result<[Option<String>; 2], String> {
    state
        .filter(|s| bass_channel_dsp::pack::name(Some(s)).is_none())
        .map(serde_json::from_str)
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(|e| e.to_string())
}
