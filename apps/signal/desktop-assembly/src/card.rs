//! The rigs on this machine's sound card: a profile's patches made by the
//! registry (`crate::effects`, signal-web's, its files read from disk),
//! run a block at a time by `crate::rig::WebRig` on the device's real-time
//! thread, the instrument on the setup's input. No engine, no session:
//! Signal alone plays nothing else.
//!
//! The card is opened once and every open rig has a seat in its rack
//! ([`signal_engine::rack`]), so going from one rig to another neither
//! closes it nor clicks. It closes with the last rig on it.

use std::any::Any;
use std::path::Path;
use std::sync::{
    Arc, Mutex, PoisonError, Weak,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use audio::AudioBuffer;
use audio_device::{AudioDevice as _, Config};
use signal_engine::beside::{Filler, beside};
use signal_engine::patches::PatchesControl;
use signal_engine::rack::{Rack, Seat, rack};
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

/// The sound card the open rigs share: opened for the first, held by each,
/// closed with the last.
#[derive(Default)]
pub struct SharedCard {
    open: Mutex<Weak<OpenCard>>,
    /// Given the ring a song is put in, each time the card opens.
    feed: Option<Box<dyn Fn(Filler) + Send + Sync>>,
}

/// The card kept open, whether or not a rig is on it, until this is dropped.
pub struct Held {
    _card: Box<dyn Any + Send + Sync>,
}

impl Held {
    /// Whatever keeps the card open.
    pub fn new(card: impl Any + Send + Sync) -> Held {
        Held { _card: Box::new(card) }
    }
}

/// Holds the card open for a song.
pub type HoldCard = Arc<dyn Fn() -> Result<Held, RigError> + Send + Sync>;

impl SharedCard {
    /// A card that a song plays on beside the rigs.
    pub fn feeding(feed: impl Fn(Filler) + Send + Sync + 'static) -> SharedCard {
        SharedCard {
            open: Mutex::default(),
            feed: Some(Box::new(feed)),
        }
    }

    /// The card open for as long as it's held: the one the rigs are on,
    /// whatever `setup` says now (a song never moves them), else opened on
    /// `setup`'s interface.
    ///
    /// # Errors
    ///
    /// The device wouldn't open.
    pub fn hold(&self, setup: &RigSetup) -> Result<Held, RigError> {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner).upgrade();
        match open {
            Some(card) => Ok(Held::new(card)),
            None => Ok(Held::new(self.card(setup)?)),
        }
    }

    /// The rig of `profile` on the interface `setup` names (its device,
    /// input and outputs; a rate or buffer of 0 is 48 kHz, 128 frames),
    /// silent until it's let sound. When the card is open on another
    /// interface, it's closed under the rigs on it ([`LiveRig::closed`])
    /// once this one is ready to play.
    ///
    /// # Errors
    ///
    /// A block that can't be made, the device wouldn't open, or as many
    /// rigs are open as the rack holds.
    pub fn rig(&self, profile: &Profile, setup: &RigSetup) -> Result<Made, RigError> {
        let (rate, block) = rate_and_block(setup);
        let patches = profile.rig_patches();
        let assets = Assets::default();
        for path in Assets::wanted(&patches) {
            if let Ok(bytes) = std::fs::read(Path::new(&path)) {
                assets.insert(path, bytes);
            }
        }
        let played = WebRig::load(&patches, Arc::new(assets), rate, block)?;
        let card = self.card(setup)?;
        let device = card.name.clone();
        let rig = Arc::new(CardRig::on(card, played)?);
        Ok(Made { rig, device, block })
    }

    /// The card open on `setup`'s interface.
    fn card(&self, setup: &RigSetup) -> Result<Arc<OpenCard>, RigError> {
        // Held while it opens: two rigs made at once share one card.
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(card) = open.upgrade() {
            if same_interface(&card.setup, setup) {
                return Ok(card);
            }
            card.close();
        }
        let (card, song) = OpenCard::open(setup)?;
        let card = Arc::new(card);
        if let Some(feed) = &self.feed {
            feed(song);
        }
        *open = Arc::downgrade(&card);
        Ok(card)
    }
}

/// `setup`'s rate and block, its own or the usual ones.
fn rate_and_block(setup: &RigSetup) -> (u32, u32) {
    let or = |value, usual| if value == 0 { usual } else { value };
    (or(setup.rate, 48_000), or(setup.buffer, 128))
}

/// Whether a card open for `a` plays `b` as it is (its name and levels
/// aren't the card's).
fn same_interface(a: &RigSetup, b: &RigSetup) -> bool {
    let of = |setup: &RigSetup| (setup.device.clone(), setup.input_channel, Outputs::of(setup), rate_and_block(setup));
    of(a) == of(b)
}

/// How much of a song is rendered ahead of the card, seconds: what a slow
/// moment of the song's own thread is covered by.
const SONG_AHEAD: f32 = 0.5;

/// The sound card open, and the rack its rigs sit in.
struct OpenCard {
    rack: Rack,
    card: Mutex<SoundCard>,
    closed: AtomicBool,
    name: String,
    setup: RigSetup,
}

impl OpenCard {
    /// Open on `setup`'s interface, and the end a song is put in at.
    fn open(setup: &RigSetup) -> Result<(OpenCard, Filler), RigError> {
        let not_started = |why: String| RigError::NotStarted { why };
        let (rate, block) = rate_and_block(setup);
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
        let (rack, mut played) = rack(rate, block);
        let (song, mut beside) = beside(rate, (rate as f32 * SONG_AHEAD) as usize);
        card.open(
            config,
            Box::new(move |block: &Block, _late: u64, input: &AudioBuffer, out: &mut AudioBuffer| {
                let frames = block.frames as usize;
                let mut channels = out.channels_mut();
                let (Some(left), Some(right)) = (channels.next(), channels.next()) else {
                    return;
                };
                let (left, right) = (&mut left[..frames], &mut right[..frames]);
                played.process(&input.channel(0)[..frames], left, right);
                beside.add(left, right);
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
        let open = OpenCard {
            rack,
            name: card.name(),
            card: Mutex::new(card),
            closed: AtomicBool::new(false),
            setup: setup.clone(),
        };
        Ok((open, song))
    }

    /// Close it under the rigs still on it.
    fn close(&self) {
        self.closed.store(true, Relaxed);
        *self.card.lock().unwrap_or_else(PoisonError::into_inner) = SoundCard::default();
    }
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

/// A rig on the sound card: its patches' control, its seat in the rack
/// (dropped, it fades out), and the card, open while a rig is on it.
struct CardRig {
    control: Arc<PatchesControl>,
    seat: Seat,
    card: Arc<OpenCard>,
}

impl CardRig {
    /// `played` on `card`, silent.
    fn on(card: Arc<OpenCard>, mut played: WebRig) -> Result<CardRig, RigError> {
        let control = played.control().clone();
        let seat = card
            .rack
            .join(Box::new(move |input, left, right| played.process(input, left, right)))
            .map_err(|why| RigError::NotStarted { why: why.to_string() })?;
        Ok(CardRig { control, seat, card })
    }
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
    fn panic(&self, patches: &[(String, signal::Chain)]) -> Result<(), RigError> {
        self.control.panic(patches).map_err(RigError::from)
    }
    fn parameters_of(&self, block: &signal::Block) -> Option<Vec<parameters::Parameter>> {
        crate::effects::parameters_of(block)
    }
    fn health(&self) -> DeviceHealth {
        // Asked for every so often: when the rigs closed since are freed.
        self.card.rack.collect();
        let status = self.card.card.lock().unwrap_or_else(PoisonError::into_inner).status();
        DeviceHealth {
            xruns: status.xruns,
            input_dropped: status.input_dropped,
            round_trip_frames: status.latency.input_frames + status.latency.output_frames,
        }
    }
    fn rate(&self) -> u32 {
        rate_and_block(&self.card.setup).0
    }
    fn sound(&self, on: bool) {
        self.seat.sound(on);
    }
    fn sounds(&self) -> bool {
        self.seat.sounds()
    }
    fn closed(&self) -> bool {
        self.card.closed.load(Relaxed)
    }
}

/// The interface to play through: the setup's chosen one when it's plugged
/// in, else the first saved one that is, else the chosen one anyway
/// (studio-engine's `rig::choose_interface`, as `signal-live` chose).
#[must_use]
pub fn choose_interface(setup: &signal_performance::setup::Setup) -> RigSetup {
    let (outputs, _) = sound_card::device_names();
    let present = |rig: &&RigSetup| outputs.iter().any(|name| sound_card::matches_name(name, &rig.device));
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
    use signal_engine::rack::RackPlayer;

    use super::*;

    /// A card never opened, its rack played by hand.
    fn unopened() -> (Arc<OpenCard>, RackPlayer) {
        let (rack, player) = rack(48_000, 128);
        let card = OpenCard {
            rack,
            card: Mutex::default(),
            closed: AtomicBool::new(false),
            name: String::new(),
            setup: RigSetup::default(),
        };
        (Arc::new(card), player)
    }

    fn loaded(patches: &signal::Patches) -> WebRig {
        WebRig::load(patches, Arc::new(Assets::default()), 48_000, 128).expect("built-in blocks always load")
    }

    fn gain() -> signal::Patches {
        let chain = signal::Chain::serial("clean", vec![signal::Block::signal("gain", "gain")]);
        signal::Patches {
            patches: vec![("clean/one".into(), chain)],
            playing: "clean/one".into(),
        }
    }

    /// The card rig's promises: its patches made as a sound card's are,
    /// their control what the rig answers with.
    fn unplugged(patches: &signal::Patches) -> CardRig {
        CardRig::on(unopened().0, loaded(patches)).expect("an empty rack has a seat")
    }

    signal_performance_conformance::suite!(rig, unplugged);

    #[test]
    fn two_rigs_share_the_card_and_only_the_one_let_sound_is_heard() {
        let (card, mut player) = unopened();
        let patches = gain();
        let rigs = [(); 2].map(|()| CardRig::on(card.clone(), loaded(&patches)).expect("a seat"));
        assert!(rigs.iter().all(|rig| !rig.sounds()), "silent until let sound");
        let mut peak = || {
            let (mut left, mut right) = ([0.0; 128], [0.0; 128]);
            (0..200).fold(0.0_f32, |peak, block| {
                let input: [f32; 128] = std::array::from_fn(|at| ((block * 128 + at) as f32 * 0.03).sin() * 0.3);
                player.process(&input, &mut left, &mut right);
                left.iter().fold(peak, |peak, sample| peak.max(sample.abs()))
            })
        };
        assert_eq!(peak(), 0.0);
        rigs[1].sound(true);
        assert!(peak() > 0.0);
        assert!(rigs[1].take_peak() > 0.0 && rigs[0].take_peak() == 0.0, "the other isn't even run");
    }

    #[test]
    fn a_card_closed_for_another_interface_says_so_to_its_rigs() {
        let (card, _player) = unopened();
        let rig = CardRig::on(card.clone(), loaded(&gain())).expect("a seat");
        assert!(!rig.closed());
        card.close();
        assert!(rig.closed());
    }

    #[test]
    fn only_what_the_card_is_opened_with_makes_it_another_interface() {
        let setup = RigSetup::default();
        let renamed = RigSetup {
            name: "Church".into(),
            trim_db: -3.0,
            rate: 48_000,
            ..setup.clone()
        };
        assert!(same_interface(&setup, &renamed), "48 kHz is what a rate of 0 means");
        assert!(!same_interface(
            &setup,
            &RigSetup {
                input_channel: 1,
                ..setup.clone()
            }
        ));
        assert!(!same_interface(
            &setup,
            &RigSetup {
                buffer: 64,
                ..setup.clone()
            }
        ));
    }

    #[test]
    fn a_mirrored_pair_plays_beside_the_main_one() {
        let setup = |main, mirror| RigSetup {
            output_channels: (main, main + 1),
            mirror,
            ..RigSetup::default()
        };
        let plain = Outputs {
            first: 2,
            channels: 2,
            mirror_at: None,
        };
        assert_eq!(Outputs::of(&setup(2, None)), plain);
        let phones_and_mains = Outputs {
            first: 0,
            channels: 4,
            mirror_at: Some(2),
        };
        assert_eq!(Outputs::of(&setup(0, Some((2, 3)))), phones_and_mains);
        assert_eq!(Outputs::of(&setup(2, Some((0, 1)))), phones_and_mains, "either pair named first");
        assert_eq!(
            Outputs::of(&setup(0, Some((6, 7)))),
            Outputs {
                first: 0,
                channels: 8,
                mirror_at: Some(6)
            }
        );
        assert_eq!(Outputs::of(&setup(2, Some((3, 4)))), plain, "an overlapping mirror is none");
    }
}
