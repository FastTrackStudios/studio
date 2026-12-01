//! Plays one track's lighting items, to the DMX frame.
//!
//! A controller/processor pair, as `midi-item-player` is. The **controller**
//! follows the project: given a track's lighting items and the song (its
//! tempo map, as a value), it cooks them on the control side
//! (`show_cook::items`): at every DMX frame of the timeline, what each clip
//! contributes (`lighting_item::LightingItem::contributions`, the function
//! the view draws from too) is played through the show's cue engine and
//! encoded to bytes. The **processor** follows the transport's `timeline`
//! and writes each frame's changes on the frame it starts on
//! (`show_cook::Player`). It never reads the document and never
//! allocates, frees, locks or waits.
//!
//! What items play against besides themselves (the patch, fixture types,
//! groups, the profile's effects, the show's cue lists) isn't in
//! `item::Song`, so the assembly hands it to every player through one
//! [`LightingSource`] and sets it before players follow.
//!
//! A track's player sends every patched universe: at rest where none of its
//! items play. Two tracks of lighting items both send, and the outlet's
//! rule (latest takes precedence) decides; one lighting track is the case
//! this is built for.

use std::sync::{Arc, PoisonError, RwLock};

use dmx::Dmx;
use item::{Item, ItemPlayer, KindPlayer, Song};
use processor::{Inputs, Outputs, Port, Processor};
use show_cook::items::{ItemsCook, Lists, cook_items, lists};
use show_cook::{Player, Schedule, Stage};
use time::{Block, SampleRate};
use transport::Timeline;

/// The lighting items of one track, played.
#[architect::processor(name = "lighting items")]
pub struct LightingItemPlayer {
    /// What to play: cooked and published by the controller.
    #[value]
    #[init(Schedule::default())]
    schedule: Schedule,
    #[init(Player::new())]
    player: Player,
    /// The DMX frame last shown, counted on the timeline.
    #[measure]
    pub frame: u64,
    /// DMX events that found no room in a block, ever (sent a block late).
    #[measure]
    pub late: u64,
}

const PORTS: &[Port] = &[Port::input::<Timeline>(show_player::TIMELINE), Port::output::<Dmx>(show_player::DMX)];

impl Processor for LightingItemPlayerProcessor {
    fn name(&self) -> &'static str {
        "lighting items"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(timeline), Some(out)) = (inputs.get::<Timeline>(0), outputs.get_mut::<Dmx>(0)) else {
            return;
        };
        let changed = self.schedule.updated();
        let schedule: &Schedule = self.schedule.read();
        self.player.block(schedule, changed, timeline, block.frames, out);
        if let Some(frame) = self.player.shown() {
            self.frame.set(frame);
        }
        self.late.set(self.player.dropped);
    }
}

/// What lighting items play against: the stage and the show's cue lists.
#[derive(Debug, Default)]
pub struct Lighting {
    pub stage: Stage,
    pub lists: Lists,
}

/// Where every lighting player finds what items play against; the
/// assembly sets it from the project. Cheap to clone.
#[derive(Clone, Default)]
pub struct LightingSource(Arc<RwLock<Arc<Lighting>>>);

impl LightingSource {
    /// From now on items play against `stage` and `show`'s cue lists.
    pub fn set(&self, stage: Stage, show: &[show::CueList]) {
        let lighting = Arc::new(Lighting { stage, lists: lists(show) });
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = lighting;
    }

    #[must_use]
    pub fn get(&self) -> Arc<Lighting> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// The lighting kind's player part, registered in the engine's
/// [`item::ItemKinds`]: a player per track, its DMX to the lighting outlet.
pub struct LightingItems {
    pub rate: SampleRate,
    /// DMX frames a second.
    pub hz: u32,
    pub source: LightingSource,
}

impl KindPlayer for LightingItems {
    fn kind(&self) -> &'static str {
        lighting_item::KIND
    }

    /// DMX, into the lighting outlet.
    fn outputs(&self) -> &'static [Port] {
        &PORTS[1..]
    }

    fn player(&self) -> (Box<dyn Processor>, Box<dyn ItemPlayer>) {
        let (controller, processor) = LightingItemPlayer::pair();
        let follower = Follower {
            controller,
            rate: self.rate,
            hz: self.hz,
            source: self.source.clone(),
        };
        (Box::new(processor), Box::new(follower))
    }
}

/// Follows one track's lighting items.
pub struct Follower {
    pub controller: LightingItemPlayerController,
    pub rate: SampleRate,
    pub hz: u32,
    pub source: LightingSource,
}

impl ItemPlayer for Follower {
    fn follow(&self, items: &[&Item], song: &Song<'_>) {
        let lighting = self.source.get();
        let cook = ItemsCook {
            stage: &lighting.stage,
            lists: &lighting.lists,
            tempo: song.tempo,
            rate: self.rate,
            hz: self.hz,
        };
        self.controller.set_schedule(cook_items(cook, items));
    }
}
