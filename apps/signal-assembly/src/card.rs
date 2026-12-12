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

/// Makes the rig for a profile: the sound card's, or a test's.
pub type MakeRig = Box<dyn Fn(&Profile) -> Result<Made, RigError>>;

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
    let mut card = SoundCard::choosing(Choice {
        output: setup.device.clone(),
        input: String::new(),
        input_from: setup.input_channel,
        output_at: setup.output_channels.0,
        buffer: 0,
    });
    let config = Config {
        rate: SampleRate::new(rate).map_err(|why| not_started(why.to_string()))?,
        block_frames: block,
        channels: 2,
        inputs: 1,
    };
    card.open(
        config,
        Box::new(move |block: &Block, _late: u64, input: &AudioBuffer, out: &mut AudioBuffer| {
            let frames = block.frames as usize;
            let mut channels = out.channels_mut();
            if let (Some(left), Some(right)) = (channels.next(), channels.next()) {
                played.process(&input.channel(0)[..frames], &mut left[..frames], &mut right[..frames]);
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
}
