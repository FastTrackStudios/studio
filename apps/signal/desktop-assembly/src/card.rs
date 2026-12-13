//! The rig on this machine's sound card: a profile's patches made by the
//! registry (`crate::effects`, signal-web's, its files read from disk),
//! run a block at a time by `crate::rig::WebRig` on the device's real-time
//! thread, the instrument on the setup's input. No engine, no session:
//! Signal alone plays nothing else.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use audio::AudioBuffer;
use audio_device::{AudioDevice as _, Config};
use signal_engine::patches::PatchesControl;
use signal_performance::setup::RigSetup;
use signal_performance::{DeviceHealth, LiveRig, Profile, RigError};
use sound_card::{Choice, SoundCard};
use time::{Block, SampleRate};

use crate::effects::Assets;
use crate::rig::WebRig;

/// A rig made: what plays, the device it plays on and its block.
pub struct Made {
    pub rig: Arc<dyn LiveRig>,
    pub device: String,
    pub block: u32,
}

/// Makes the rig for a profile: the sound card's, or a test's. Called on a
/// worker thread (reading captures and opening the device take seconds),
/// so the window stays drawn while it works.
pub type MakeRig = Arc<dyn Fn(&Profile) -> Result<Made, RigError> + Send + Sync>;

/// The rig of `profile` on the interface `setup` names (its device, input
/// and outputs; a rate or buffer of 0 is 48 kHz, 128 frames).
///
/// # Errors
///
/// A block that can't be made, or the device wouldn't open.
pub fn on_sound_card(profile: &Profile, setup: &RigSetup) -> Result<Made, RigError> {
    let not_started = |why: String| RigError::NotStarted { why };
    let rate = if setup.rate == 0 { 48_000 } else { setup.rate };
    let block = if setup.buffer == 0 { 128 } else { setup.buffer };
    let patches = profile.rig_patches();
    let assets = Assets::default();
    for path in Assets::wanted(&patches) {
        if let Ok(bytes) = std::fs::read(Path::new(&path)) {
            assets.insert(path, bytes);
        }
    }
    let mut played = WebRig::load(&patches, Arc::new(assets), rate, block)?;
    let control = played.control().clone();
    let outputs = Outputs::of(setup);
    let mut card = SoundCard::choosing(Choice {
        output: setup.device.clone(),
        input: String::new(),
        input_from: setup.input_channel,
        output_at: outputs.first,
        buffer: 0,
    });
    let config = Config {
        rate: SampleRate::new(rate).map_err(|why| not_started(why.to_string()))?,
        block_frames: block,
        channels: outputs.channels,
        inputs: 1,
    };
    card.open(
        config,
        Box::new(move |block: &Block, _late: u64, input: &AudioBuffer, out: &mut AudioBuffer| {
            let frames = block.frames as usize;
            let mut channels = out.channels_mut();
            let (Some(left), Some(right)) = (channels.next(), channels.next()) else { return };
            let (left, right) = (&mut left[..frames], &mut right[..frames]);
            played.process(&input.channel(0)[..frames], left, right);
            // The second pair plays the same; the channels between, nothing.
            let Some(gap) = outputs.mirror_at else { return };
            for _ in 2..gap {
                if let Some(between) = channels.next() {
                    between.fill(0.0);
                }
            }
            if let (Some(mirror_left), Some(mirror_right)) = (channels.next(), channels.next()) {
                mirror_left[..frames].copy_from_slice(left);
                mirror_right[..frames].copy_from_slice(right);
            }
        }),
    )
    .map_err(|why| not_started(why.to_string()))?;
    let device = card.name();
    Ok(Made {
        rig: Arc::new(CardRig {
            control,
            rate,
            card: Mutex::new(card),
        }),
        device,
        block,
    })
}

/// The device's channels a rig plays on: from `first`, `channels` of them,
/// the lower pair first and the mirrored pair (if any) `mirror_at` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outputs {
    first: u16,
    channels: u16,
    mirror_at: Option<u16>,
}

impl Outputs {
    /// `setup`'s pair, and its mirror when it has one (each pair played
    /// as two neighbouring channels from its first).
    fn of(setup: &RigSetup) -> Outputs {
        let main = setup.output_channels.0;
        match setup.mirror.map(|(left, _)| left).filter(|mirror| mirror.abs_diff(main) >= 2) {
            Some(mirror) => {
                let (first, last) = (main.min(mirror), main.max(mirror));
                Outputs {
                    first,
                    channels: last - first + 2,
                    mirror_at: Some(last - first),
                }
            }
            None => Outputs {
                first: main,
                channels: 2,
                mirror_at: None,
            },
        }
    }
}

/// The rig playing on a sound card: its patches' control, and the card,
/// held open while the rig lives (dropped, the stream closes).
struct CardRig {
    control: Arc<PatchesControl>,
    rate: u32,
    card: Mutex<SoundCard>,
}

impl LiveRig for CardRig {
    fn patches(&self) -> Vec<String> {
        self.control.patches()
    }
    fn play(&self, id: &str) -> bool {
        self.control.play(id)
    }
    fn playing(&self) -> String {
        self.control.playing()
    }
    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        self.control.set(patch, block, parameter, value)
    }
    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        self.control.bypass(patch, block, bypass)
    }
    fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        self.control.bypassed(patch, block)
    }
    fn take_peak(&self) -> f32 {
        self.control.take_peak()
    }
    fn mute_input(&self, muted: bool) {
        self.control.mute_input(muted);
    }
    fn heard(&self) -> Vec<f32> {
        self.control.heard()
    }
    fn replace_patch(&self, id: &str, chain: &signal::Chain) -> Result<(), RigError> {
        self.control.replace_patch(id, chain).map_err(RigError::from)
    }
    fn parameters_of(&self, block: &signal::Block) -> Option<Vec<parameters::Parameter>> {
        crate::effects::parameters_of(block)
    }
    fn health(&self) -> DeviceHealth {
        let status = self.card.lock().unwrap_or_else(PoisonError::into_inner).status();
        DeviceHealth {
            xruns: status.xruns,
            input_dropped: status.input_dropped,
            round_trip_frames: status.latency.input_frames + status.latency.output_frames,
        }
    }
    fn rate(&self) -> u32 {
        self.rate
    }
}

/// The interface to play through: the setup's chosen one when it's plugged
/// in, else the first saved one that is, else the chosen one anyway
/// (studio-engine's `rig::choose_interface`, as `signal-live` chose).
#[must_use]
pub fn choose_interface(setup: &signal_performance::setup::Setup) -> RigSetup {
    let (outputs, _) = sound_card::device_names();
    let present = |rig: &&RigSetup| {
        let part = rig.device.to_lowercase();
        outputs.iter().any(|name| name.to_lowercase().contains(&part))
    };
    setup
        .rigs
        .get(setup.rig_index)
        .filter(present)
        .or_else(|| setup.rigs.iter().find(present))
        .or_else(|| setup.rigs.get(setup.rig_index))
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card rig's promises, over a card never opened: its patches made
    /// as a sound card's are, their control what the rig answers with.
    fn unplugged(patches: &signal::Patches) -> CardRig {
        let played = WebRig::load(patches, Arc::new(Assets::default()), 48_000, 128).expect("built-in blocks always load");
        CardRig {
            control: played.control().clone(),
            rate: 48_000,
            card: Mutex::new(SoundCard::choosing(Choice::default())),
        }
    }

    signal_performance_conformance::suite!(rig, unplugged);

    #[test]
    fn a_mirrored_pair_plays_beside_the_main_one() {
        let setup = |main, mirror| RigSetup {
            output_channels: (main, main + 1),
            mirror,
            ..RigSetup::default()
        };
        let plain = Outputs { first: 2, channels: 2, mirror_at: None };
        assert_eq!(Outputs::of(&setup(2, None)), plain);
        let phones_and_mains = Outputs { first: 0, channels: 4, mirror_at: Some(2) };
        assert_eq!(Outputs::of(&setup(0, Some((2, 3)))), phones_and_mains);
        assert_eq!(Outputs::of(&setup(2, Some((0, 1)))), phones_and_mains, "either pair named first");
        assert_eq!(Outputs::of(&setup(0, Some((6, 7)))), Outputs { first: 0, channels: 8, mirror_at: Some(6) });
        assert_eq!(Outputs::of(&setup(2, Some((3, 4)))), plain, "an overlapping mirror is none");
    }
}
