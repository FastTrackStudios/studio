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

use std::{
    sync::{Arc, Mutex, PoisonError, RwLock, Weak},
    time::{Duration, Instant},
};

use architect::rt::{self, Collector, GiveBack};

use dmx::Dmx;
use item::{Item, ItemPlayer, KindPlayer, Song};
use processor::{Inputs, Outputs, Port, Processor};
use show_cook::items::{ItemsSource, Lists, lists};
use show_cook::{Cooked, Cooker, Player, Source, Stage};
use time::{Block, SampleRate};
use transport::Timeline;

/// The lighting items of one track, played.
#[architect::processor(name = "lighting items")]
pub struct LightingItemPlayer {
    /// Versions of the cooked items, newest last: the processor plays the
    /// newest and gives the rest back.
    #[command(capacity = 64)]
    shows: Box<Cooked>,
    #[init(None)]
    playing: Option<Box<Cooked>>,
    /// Replaced versions, back to the control side to be freed.
    returns: GiveBack<Option<Box<Cooked>>>,
    #[control]
    collector: Collector<Option<Box<Cooked>>>,
    #[init(Cooked::default())]
    nothing: Cooked,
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

impl LightingItemPlayer {
    /// A player playing nothing until it's handed cooked items.
    #[must_use]
    pub fn new() -> (LightingItemPlayerController, LightingItemPlayerProcessor) {
        let (collector, returns) = rt::give_back(64);
        LightingItemPlayer::pair(returns, collector)
    }
}

impl LightingItemPlayerController {
    /// Hand `cooked` to the real-time side; the version it replaces comes
    /// back here to be freed.
    ///
    /// # Errors
    /// `cooked` itself, when too many versions haven't come back yet.
    pub fn publish(&self, cooked: Box<Cooked>) -> Result<(), Box<Cooked>> {
        let mut collector = self.collector.lock();
        if collector.reserve().is_err() {
            return Err(cooked);
        }
        let _ = self.send_shows(cooked);
        Ok(())
    }
}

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
        let mut changed = false;
        while let Some(next) = self.shows.pop() {
            let replaced = self.playing.replace(next);
            self.returns.give(replaced);
            changed = true;
        }
        let cooked = self.playing.as_deref().unwrap_or(&self.nothing);
        self.player.block(cooked, changed, timeline, block.frames, out);
        if let Some(frame) = self.player.shown() {
            self.frame.set(frame);
        }
        self.late.set(self.player.dropped);
    }
}

/// What lighting items play against: the stage and the show's cue lists.
#[derive(Debug, Default)]
pub struct Lighting {
    pub stage: Arc<Stage>,
    pub lists: Arc<Lists>,
}

/// Where every lighting player finds what items play against; the
/// assembly sets it from the project. Also where every player's cook is
/// known, so one can wait for all of them. Cheap to clone.
#[derive(Clone, Default)]
pub struct LightingSource {
    lighting: Arc<RwLock<Arc<Lighting>>>,
    cooks: Arc<Mutex<Vec<Weak<Cooker>>>>,
}

impl LightingSource {
    /// From now on items play against `stage` and `show`'s cue lists.
    pub fn set(&self, stage: Stage, show: &[show::CueList]) {
        let lighting = Arc::new(Lighting {
            stage: Arc::new(stage),
            lists: Arc::new(lists(show)),
        });
        *self.lighting.write().unwrap_or_else(PoisonError::into_inner) = lighting;
    }

    #[must_use]
    pub fn get(&self) -> Arc<Lighting> {
        self.lighting.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Block until every lighting player's newest change is cooked whole
    /// and handed over, for at most `within`. `false` if one wasn't.
    #[must_use]
    pub fn wait_cooked(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        let cooks: Vec<Arc<Cooker>> = {
            let mut cooks = self.cooks.lock().unwrap_or_else(PoisonError::into_inner);
            cooks.retain(|cook| cook.strong_count() > 0);
            cooks.iter().filter_map(Weak::upgrade).collect()
        };
        cooks.iter().all(|cook| cook.wait(deadline.saturating_duration_since(Instant::now())))
    }

    fn known(&self, cook: &Arc<Cooker>) {
        self.cooks.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(cook));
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
        let (controller, processor) = LightingItemPlayer::new();
        let follower = Follower::new(controller, self.rate, self.hz, self.source.clone());
        (Box::new(processor), Box::new(follower))
    }
}

/// Follows one track's lighting items: every change cooked on its own
/// thread, the chunks at the playhead first.
pub struct Follower {
    controller: Arc<LightingItemPlayerController>,
    cooker: Arc<Cooker>,
    rate: SampleRate,
    hz: u32,
    source: LightingSource,
}

impl Follower {
    #[must_use]
    pub fn new(controller: LightingItemPlayerController, rate: SampleRate, hz: u32, source: LightingSource) -> Follower {
        let controller = Arc::new(controller);
        let publishing = controller.clone();
        let cooker = Arc::new(Cooker::start(Box::new(move |cooked| publishing.publish(cooked))));
        source.known(&cooker);
        Follower {
            controller,
            cooker,
            rate,
            hz,
            source,
        }
    }

    pub fn controller(&self) -> &LightingItemPlayerController {
        &self.controller
    }

    /// Block until the newest change is cooked whole and handed over.
    #[must_use]
    pub fn wait_cooked(&self, within: Duration) -> bool {
        self.cooker.wait(within)
    }
}

impl ItemPlayer for Follower {
    fn follow(&self, items: &[&Item], song: &Song<'_>) {
        let lighting = self.source.get();
        let source: Arc<dyn Source> = Arc::new(ItemsSource {
            stage: lighting.stage.clone(),
            lists: lighting.lists.clone(),
            items: items.iter().map(|item| (*item).clone()).collect(),
            tempo: song.tempo.clone(),
            rate: self.rate,
            hz: self.hz,
        });
        self.cooker.cook(source, self.controller.frame());
    }
}
