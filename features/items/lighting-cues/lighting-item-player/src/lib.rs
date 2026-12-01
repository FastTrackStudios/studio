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
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError, RwLock, Weak},
    time::{Duration, Instant},
};

use architect::rt::{self, Collector, GiveBack};

use dmx::Dmx;
use item::{Item, ItemPlayer, KindPlayer, Song};
use processor::{Inputs, Outputs, Port, Processor};
use show_cook::items::{ItemsSource, Lists, lists};
use show_cook::{Cooked, Cooker, Player, Source, Stage};
use tempo_map::TempoMap;
use track::TrackId;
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

/// Where every lighting player finds what items play against, and where
/// the players of all tracks meet: the assembly sets it from the project.
/// Cheap to clone.
///
/// **Several lighting tracks** play as one show: the player of the
/// lowest-numbered track holding lighting items (the leader) cooks every
/// track's items together, so their clips stack by the item rule (by
/// priority, then tracks top to bottom as lanes are: a later one on top, a
/// dimmer the higher within one priority), and the other players send
/// nothing (they don't bring down what the leader sends).
#[derive(Clone, Default)]
pub struct LightingSource {
    lighting: Arc<RwLock<Arc<Lighting>>>,
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    /// Every track's lighting items, as each player last followed them.
    items: BTreeMap<TrackId, Vec<Item>>,
    tempo: Option<TempoMap>,
    players: Vec<Weak<Core>>,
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

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Block until every lighting player's newest change is cooked whole
    /// and handed over, for at most `within`. `false` if one wasn't.
    #[must_use]
    pub fn wait_cooked(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        let players: Vec<Arc<Core>> = {
            let mut shared = self.lock();
            shared.players.retain(|player| player.strong_count() > 0);
            shared.players.iter().filter_map(Weak::upgrade).collect()
        };
        players.iter().all(|player| player.cooker.wait(deadline.saturating_duration_since(Instant::now())))
    }

    /// `core` follows `items` (its track's): the leader cooks every track's
    /// items; the rest are silent.
    fn follow(&self, core: &Arc<Core>, items: &[&Item], tempo: &TempoMap) {
        let mut shared = self.lock();
        let mut own = core.track.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(track) = items.first().map(|item| item.track) {
            *own = Some(track);
        }
        if let Some(track) = *own {
            if items.is_empty() {
                shared.items.remove(&track);
            } else {
                shared.items.insert(track, items.iter().map(|item| (*item).clone()).collect());
            }
        }
        drop(own);
        shared.tempo = Some(tempo.clone());
        shared.players.retain(|player| player.strong_count() > 0);
        let leader = shared.items.keys().next().copied();
        let all: Vec<Item> = shared.items.values().flatten().cloned().collect();
        let players: Vec<Arc<Core>> = shared.players.iter().filter_map(Weak::upgrade).collect();
        let tempo = shared.tempo.clone().unwrap_or_else(|| tempo.clone());
        drop(shared);
        let lighting = self.get();
        for player in players {
            let track = *player.track.lock().unwrap_or_else(PoisonError::into_inner);
            if track.is_some() && track == leader {
                let source: Arc<dyn Source> = Arc::new(ItemsSource {
                    stage: lighting.stage.clone(),
                    lists: lighting.lists.clone(),
                    items: all.clone(),
                    tempo: tempo.clone(),
                    rate: player.rate,
                    hz: player.hz,
                });
                player.cooker.cook(source, player.controller.frame());
            } else {
                player.silence(lighting.stage.table.universes());
            }
        }
    }
}

/// One player's shared part.
struct Core {
    controller: Arc<LightingItemPlayerController>,
    cooker: Cooker,
    rate: SampleRate,
    hz: u32,
    /// The track it plays, once it has followed an item.
    track: Mutex<Option<TrackId>>,
}

impl Core {
    /// Send nothing from now on, without bringing down what was sent.
    fn silence(&self, universes: Vec<u16>) {
        self.cooker.cancel();
        // The universes it had, and no frames: nothing more is sent.
        let _ = self.controller.publish(Box::new(Cooked::empty(self.rate.hz(), self.hz, universes, 0, 0)));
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
/// thread, the chunks at the playhead first (by the leader of the tracks;
/// see [`LightingSource`]).
pub struct Follower {
    core: Arc<Core>,
    source: LightingSource,
}

impl Follower {
    #[must_use]
    pub fn new(controller: LightingItemPlayerController, rate: SampleRate, hz: u32, source: LightingSource) -> Follower {
        let controller = Arc::new(controller);
        let publishing = controller.clone();
        let core = Arc::new(Core {
            cooker: Cooker::start(Box::new(move |cooked| publishing.publish(cooked))),
            controller,
            rate,
            hz,
            track: Mutex::new(None),
        });
        source.lock().players.push(Arc::downgrade(&core));
        Follower { core, source }
    }

    pub fn controller(&self) -> &LightingItemPlayerController {
        &self.core.controller
    }

    /// Block until every lighting player's newest change is cooked whole
    /// and handed over (the leader may cook this track's items).
    #[must_use]
    pub fn wait_cooked(&self, within: Duration) -> bool {
        self.source.wait_cooked(within)
    }
}

impl ItemPlayer for Follower {
    fn follow(&self, items: &[&Item], song: &Song<'_>) {
        self.source.follow(&self.core, items, song.tempo);
    }
}
