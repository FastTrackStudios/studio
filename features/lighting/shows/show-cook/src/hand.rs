//! Hand playback, cooked: GO, back, go to, pause and resume on a cue list,
//! on **wall time** (the engine's clock, from the moment the hand take
//! starts), over the timeline's show.
//!
//! The rule (the `show` contract's, from the old player): a hand take is a
//! second `Song` playback stacked above the transport's, and
//! `light-playback`'s stack decides who wins between them: within a class
//! the later entry takes over what it sets (latest takes precedence), except
//! the dimmer, which is the higher of the two (highest takes precedence).
//! What the hand doesn't set is the timeline's. Released, the timeline shows
//! through again.
//!
//! Cooked as frames counted from the take's start, each holding the hand's
//! bytes and, per channel, whether the hand sets it and how it meets the
//! timeline (a mask: 0 not set, 1 takes over, 2 the higher): the mask of
//! universe `u` is cooked as universe [`MASK`]` | u`. The processor lays the
//! two over the timeline's frame, channel by channel.
//!
//! A hand take is cooked [`HORIZON`] ahead; past that it holds its last
//! frame.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dmx_encode::{OutputFrame, Universes, encode};
use fixture::{Attribute, ChanId};
use light_show::{CueList, CuePlayer};
use time::SampleRate;

use crate::cooker::{Play, Source};
use crate::stage::{Stage, default_speeds};

/// Universe number bit marking a hand mask.
pub const MASK: u16 = 0x8000;
/// A mask channel the hand takes over.
pub const TAKES: u8 = 1;
/// A mask channel where the higher of hand and timeline wins (a dimmer).
pub const HIGHER: u8 = 2;
/// How far ahead a hand take is cooked, in seconds.
pub const HORIZON: f64 = 600.0;

/// What a hand command does to the hand's cue list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hand {
    /// Take the next cue.
    Go,
    /// Back to the cue before.
    Back,
    /// Take this cue (its index in the list).
    GoTo(usize),
    Pause,
    Resume,
}

/// A hand command on frame `at` of the take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandEvent {
    pub at: u64,
    pub hand: Hand,
}

/// A hand take, owned, for the cook thread.
pub struct HandSource {
    /// Which take this is.
    pub take: u64,
    pub stage: Arc<Stage>,
    pub list: CueList,
    /// The cue the take starts on (the timeline's at the first GO): GO
    /// takes the one after it.
    pub from: Option<usize>,
    pub events: Vec<HandEvent>,
    pub rate: SampleRate,
    pub hz: u32,
}

impl HandSource {
    fn frame(&self, player: &mut CuePlayer, k: u64, speeds: &light_show::SpeedMasters, encode_it: bool) -> Option<Universes> {
        let show = self.stage.show(speeds);
        if k == 0
            && let Some(from) = self.from
        {
            player.load(from + 1);
        }
        for event in self.events.iter().filter(|e| e.at == k) {
            match event.hand {
                Hand::Go => player.go(&show),
                Hand::Back => player.go_back(&show),
                Hand::GoTo(index) => {
                    player.load(index);
                    player.go(&show);
                }
                Hand::Pause => player.pause(),
                Hand::Resume => player.resume(),
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "frames and rates far below 2^24")]
        player.tick(1.0 / self.hz.max(1) as f32);
        if !encode_it {
            return None;
        }
        let values = player.output(&show);
        let intents = player.output_intents(&show);
        Some(hand_frame(&self.stage, &values, &intents))
    }
}

/// The hand's bytes and mask for one frame of what it sets.
#[must_use]
pub fn hand_frame(stage: &Stage, values: &HashMap<(ChanId, Attribute), f32>, intents: &HashMap<ChanId, light_colour::color::Intent>) -> Universes {
    let mut universes = Universes::new();
    let parked = BTreeMap::new();
    let bytes = encode(
        &stage.table,
        &OutputFrame {
            values,
            intents,
            parked_dmx: &parked,
        },
    );
    // Which channels the hand sets: each attribute it sets, at its
    // fixture's offsets (pan and tilt with their fine channels; any colour
    // with every colour channel, which the solve writes together).
    let set: HashSet<(ChanId, &Attribute)> = values.keys().map(|(chan, attr)| (*chan, attr)).collect();
    let mut mask: Vec<(u16, u16, u8)> = Vec::new();
    for (chan, fixture) in stage.table.iter() {
        let colour = set.iter().any(|(c, a)| *c == chan && matches!(a, Attribute::ColorAdd { .. } | Attribute::ColorWheel { .. }));
        for (offset, attr) in &fixture.map.channels {
            let sets = match attr {
                Attribute::ColorAdd { .. } | Attribute::ColorWheel { .. } => colour,
                Attribute::PanFine => set.contains(&(chan, &Attribute::Pan)),
                Attribute::TiltFine => set.contains(&(chan, &Attribute::Tilt)),
                other => set.contains(&(chan, other)),
            };
            if sets {
                let how = if *attr == Attribute::Dimmer { HIGHER } else { TAKES };
                for address in fixture.addresses() {
                    mask.push((MASK | address.universe, address.start_channel.saturating_sub(1).saturating_add(*offset), how));
                }
            }
        }
    }
    // Only the bytes of channels the hand sets (the encoder also rests
    // every unaimed mover, which the hand doesn't set).
    let mine: HashSet<(u16, u16)> = mask.iter().map(|(u, c, _)| (u & !MASK, *c)).collect();
    universes.set_channels(bytes.into_iter().filter(|(u, c, _)| mine.contains(&(*u, *c))));
    universes.set_channels(mask);
    universes
}

impl Source for HandSource {
    fn rate(&self) -> SampleRate {
        self.rate
    }
    fn hz(&self) -> u32 {
        self.hz
    }
    /// Each patched universe, then its mask.
    fn universes(&self) -> Vec<u16> {
        let real = self.stage.table.universes();
        real.iter().copied().chain(real.iter().map(|u| MASK | u)).collect()
    }
    fn frames(&self) -> u64 {
        crate::list::frames_for(HORIZON, self.rate, self.hz)
    }
    fn stateless(&self) -> bool {
        false
    }
    fn take(&self) -> u64 {
        self.take
    }
    fn play(&self) -> Play<'_> {
        let mut player = CuePlayer::from_list(&self.list);
        let speeds = default_speeds();
        Box::new(move |k, encode_it| self.frame(&mut player, k, &speeds, encode_it))
    }
}
