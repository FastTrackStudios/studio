//! The cue player as a processor (`show-player`'s contract): the show's cue
//! list following the transport, played to the DMX frame.
//!
//! A controller/processor pair, as `midi-item-player` is. The
//! **controller** ([`ShowControl`]) holds what plays (the stage, the show's
//! cue lists, the tempo map, the list loaded, its master, the DMX rate)
//! and, on every change, **cooks** it (`show-cook`): every DMX frame of the
//! timeline played through the cue engine as old Studio's runtime played
//! it, encoded to bytes (`dmx-encode`), kept as keyframes and changes. The
//! **processor** follows the transport's timeline and writes each frame's
//! changes as `dmx` events on the frame it starts on. It allocates, frees,
//! locks and waits for nothing: the cue engine and the colour solve run on
//! the control side only.
//!
//! **Frames are on the timeline** (`show_player::frames_in_run`): DMX
//! frame `k` starts on timeline sample `frame_start(k)` and carries the
//! state at its last sample, so a cue at bar 3 is in the frame whose span
//! holds bar 3's sample and not in the one before, at any block size and
//! through any tempo change (the tempo map turns bars into samples when
//! cooking). A jump (a seek, a loop, play from elsewhere) sends the frame
//! under the playhead at once, as if played to there; stopped, the lights
//! hold the state at the playhead; an edit or a command is sent from the
//! next block.
//!
//! **Commands** ([`PlayerCommand`]): `Load` (that list, from its first
//! cue), `SetFollow` (`Manual` cooks the timeline at rest, so only the hand
//! plays), `SetRate`, `SetMaster` for the `Song` class. **By hand** (the
//! `show` contract's "hand and timeline"): `Go`, `Back`, `GoTo`, `Pause`,
//! `Resume` play a hand take on wall time over the timeline's show, cooked on
//! a thread of its own from the moment the processor takes it, the stack
//! deciding per channel (the hand takes over what it sets, the higher dimmer
//! wins). A command on a take already playing happens [`HAND_LEAD`] frames
//! ahead of the take's frame now, so it's cooked before it's due. `Release`
//! lets go of the hand take, or with none, of the list.

use dmx::Dmx;
use light_show::CueList;
use processor::{Inputs, Outputs, Port, Processor};
use show::{Class, CueListId};
use std::{sync::Arc, time::Duration};

use architect::rt::{self, Collector, GiveBack};
use show_cook::list::{ListSource, RestSource};
use show_cook::hand::{Hand, HandEvent, HandSource};
use show_cook::{Cooked, Cooker, HandTake, Player, Source, Stage};
use show_player::{Follow, PlayerCommand, PlayerError, PlayerState};
use tempo_map::TempoMap;
use time::{Block, SampleRate};
use transport::Timeline;

/// How many cooked versions may be out to the real-time side before the
/// cook waits for one to come back.
const IN_FLIGHT: usize = 64;

/// The cue player.
#[architect::processor(name = "cue-player")]
pub struct ShowEngine {
    /// Versions of the cooked show, newest last: the processor plays the
    /// newest and gives the rest back.
    #[command(capacity = 64)]
    shows: Box<Cooked>,
    #[init(None)]
    playing: Option<Box<Cooked>>,
    /// Replaced versions, back to the control side to be freed.
    returns: GiveBack<Option<Box<Cooked>>>,
    /// The control side's end of `returns`.
    #[control]
    collector: Collector<Option<Box<Cooked>>>,
    /// What plays before anything is cooked: nothing.
    #[init(Cooked::default())]
    nothing: Cooked,
    /// Versions of the hand take, newest last; an empty one is a release.
    #[command(capacity = 64)]
    hands: Box<Cooked>,
    #[init(None)]
    hand: Option<Box<Cooked>>,
    /// The engine-clock sample the hand take's frame 0 starts on, and the
    /// newest take released (an older take's version is ignored).
    #[init(0)]
    origin: u64,
    #[init(0)]
    released: u64,
    /// The hand take's frame now, counted from its start.
    #[measure]
    pub hand_frame: u64,
    /// What it last sent, where the playhead was, what it owes.
    #[init(Player::new())]
    player: Player,
    /// The DMX frame last shown, counted on the timeline.
    #[measure]
    pub frame: u64,
    /// DMX events that found no room in a block, ever (sent a block late).
    #[measure]
    pub late: u64,
}

impl ShowEngine {
    /// A cue player playing nothing until it's handed a cooked show.
    #[must_use]
    pub fn new() -> (ShowEngineController, ShowEngineProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        ShowEngine::pair(returns, collector)
    }
}

impl ShowEngineController {
    /// Hand `cooked` to the real-time side; it plays from the next block,
    /// and the version it replaces comes back here to be freed. Given back
    /// when too many versions are still out.
    ///
    /// # Errors
    /// `cooked` itself, when [`IN_FLIGHT`] versions haven't come back yet.
    pub fn publish(&self, cooked: Box<Cooked>) -> Result<(), Box<Cooked>> {
        let mut collector = self.collector.lock();
        if collector.reserve().is_err() {
            return Err(cooked);
        }
        // `reserve` keeps the versions out within the queue's capacity.
        let _ = self.send_shows(cooked);
        Ok(())
    }

    /// Hand a version of the hand take to the real-time side (an empty one
    /// releases it). As [`publish`](Self::publish).
    ///
    /// # Errors
    /// `cooked` itself, when too many versions haven't come back yet.
    pub fn publish_hand(&self, cooked: Box<Cooked>) -> Result<(), Box<Cooked>> {
        let mut collector = self.collector.lock();
        if collector.reserve().is_err() {
            return Err(cooked);
        }
        let _ = self.send_hands(cooked);
        Ok(())
    }
}

impl Processor for ShowEngineProcessor {
    fn name(&self) -> &'static str {
        show_player::NAME
    }

    fn ports(&self) -> &[Port] {
        show_player::PORTS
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
        let mut hand_changed = false;
        while let Some(next) = self.hands.pop() {
            if next.take <= self.released {
                self.returns.give(Some(next));
                continue;
            }
            hand_changed = true;
            if next.frames() == 0 {
                // Released: the timeline shows through again.
                self.released = next.take;
                let replaced = self.hand.take();
                self.returns.give(replaced);
                self.returns.give(Some(next));
                continue;
            }
            if self.hand.as_ref().is_none_or(|playing| playing.take != next.take) {
                self.origin = block.start;
            }
            let replaced = self.hand.replace(next);
            self.returns.give(replaced);
        }
        let cooked = self.playing.as_deref().unwrap_or(&self.nothing);
        let hand = self.hand.as_deref().map(|cooked| HandTake { cooked, origin: self.origin });
        if let Some(take) = hand {
            let since = u128::from(block.start.saturating_sub(take.origin));
            self.hand_frame.set(u64::try_from(since * u128::from(take.cooked.hz) / u128::from(take.cooked.rate.max(1))).unwrap_or(0));
        }
        self.player.block_with_hand(cooked, changed, hand, hand_changed, block, timeline, out);
        if let Some(frame) = self.player.shown() {
            self.frame.set(frame);
        }
        self.late.set(self.player.dropped);
    }
}

/// How many DMX frames ahead of the hand take's frame now a hand command is
/// placed, so its cook is done before it's due (100 ms at 40 a second).
pub const HAND_LEAD: u64 = 4;

/// Why a command wasn't carried out.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CommandError {
    #[error(transparent)]
    Refused(#[from] PlayerError),
    #[error("the show has no cue list {}", list.0)]
    NoSuchList { list: CueListId },
    #[error("cue list {}: {why}", list.0)]
    Unreadable { list: CueListId, why: String },
    #[error("only the Song class is cooked; {0:?} has no playback here")]
    NoPlayback(Class),
    #[error("no cue list is loaded to play by hand")]
    NothingLoaded,
    #[error("{0} needs a hand take playing: GO or go to a cue first")]
    NoHandTake(&'static str),
    #[error("the loaded list has no cue {}", cue.0)]
    NoSuchCue { cue: show::CueId },
}

/// The control side: what plays, cooked into the processor whenever it
/// changes.
pub struct ShowControl {
    controller: Arc<ShowEngineController>,
    cooker: Cooker,
    /// The hand take's cook, and the take: its number, the cue it started
    /// from and what was done on it, when.
    hand_cooker: Cooker,
    hand: Option<(u64, Option<usize>, Vec<HandEvent>)>,
    takes: u64,
    rate: SampleRate,
    stage: Arc<Stage>,
    tempo: TempoMap,
    lists: Vec<show::CueList>,
    /// The song's sections, which a cue placed in one is placed by.
    sections: Vec<song_map::Section>,
    /// The list loaded, read for the cue engine.
    loaded: Option<(CueListId, CueList)>,
    state: PlayerState,
    master: f32,
    /// How much timeline is cooked, in seconds from the start.
    length: f64,
}

impl ShowControl {
    /// A player at `rate` on the engine's clock, cooking `length` seconds of
    /// timeline, with nothing loaded.
    #[must_use]
    pub fn new(controller: ShowEngineController, rate: SampleRate, length: f64) -> ShowControl {
        let controller = Arc::new(controller);
        let publishing = controller.clone();
        let handing = controller.clone();
        ShowControl {
            cooker: Cooker::start(Box::new(move |cooked| publishing.publish(cooked))),
            hand_cooker: Cooker::start(Box::new(move |cooked| handing.publish_hand(cooked))),
            hand: None,
            takes: 0,
            controller,
            rate,
            stage: Arc::new(Stage::default()),
            tempo: TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON),
            lists: Vec::new(),
            sections: Vec::new(),
            loaded: None,
            state: PlayerState::default(),
            master: 1.0,
            length,
        }
    }

    /// The controller, for its measurements.
    #[must_use]
    pub fn controller(&self) -> &ShowEngineController {
        &self.controller
    }

    /// Block until the newest change is cooked whole and handed to the
    /// real-time side, for at most `within`; `false` if it wasn't by then.
    #[must_use]
    pub fn wait_cooked(&self, within: Duration) -> bool {
        let deadline = std::time::Instant::now() + within;
        self.cooker.wait(within) && self.hand_cooker.wait(deadline.saturating_duration_since(std::time::Instant::now()))
    }

    /// How long the newest change took to reach the real-time side (the
    /// chunks at the playhead) and to be cooked whole, once each has.
    #[must_use]
    pub fn timings(&self) -> (Option<Duration>, Option<Duration>) {
        self.cooker.timings()
    }

    /// What the player is doing.
    #[must_use]
    pub fn state(&self) -> PlayerState {
        let mut state = self.state;
        if let Some((_, list)) = &self.loaded {
            let hz = state.rate_hz;
            let at = show_player::frame_start(self.controller.frame() + 1, self.rate.hz(), hz).saturating_sub(1);
            let at = self.rate.seconds(time::Samples(i64::try_from(at).unwrap_or(i64::MAX)));
            let bars = show_cook::list::bars_at(&self.tempo, at);
            let current = list.cues.iter().rposition(|cue| cue.position().is_some_and(|p| p <= bars));
            let id = |index: usize| {
                self.lists
                    .iter()
                    .find(|l| Some(l.id) == state.list)
                    .and_then(|l| l.cues.get(index))
                    .map(|cue| cue.id)
            };
            state.current = current.and_then(id);
            state.next = id(current.map_or(0, |c| c + 1));
        }
        state
    }

    /// Play against `stage`, `lists`, `tempo` and the song's `sections`
    /// from now on: the list loaded is read again and everything is cooked
    /// again.
    pub fn follow(&mut self, stage: Stage, lists: &[show::CueList], tempo: &TempoMap, sections: &[song_map::Section]) -> Result<(), CommandError> {
        self.stage = Arc::new(stage);
        self.lists = lists.to_vec();
        self.tempo = tempo.clone();
        self.sections = sections.to_vec();
        if let Some(list) = self.state.list {
            self.load(list)?;
        }
        self.cook();
        Ok(())
    }

    /// Carry out `command`. Refused, nothing changes.
    pub fn command(&mut self, command: PlayerCommand) -> Result<(), CommandError> {
        command.check()?;
        match command {
            PlayerCommand::Load { list } => {
                self.load(list)?;
                self.state.list = Some(list);
            }
            // A hand take is let go of first; with none, the list.
            PlayerCommand::Release if self.hand.is_some() => {
                self.release_hand();
                return Ok(());
            }
            PlayerCommand::Release => {
                self.loaded = None;
                self.state.list = None;
            }
            PlayerCommand::SetFollow { follow } => self.state.follow = follow,
            PlayerCommand::SetRate { hz } => self.state.rate_hz = hz,
            PlayerCommand::SetMaster { class: Class::Song, level } => self.master = level,
            PlayerCommand::SetMaster { class, .. } => return Err(CommandError::NoPlayback(class)),
            PlayerCommand::Go => return self.by_hand(Hand::Go, "GO"),
            PlayerCommand::Back => return self.by_hand(Hand::Back, "back"),
            PlayerCommand::GoTo { cue } => {
                let index = self.cue_index(cue)?;
                return self.by_hand(Hand::GoTo(index), "go to");
            }
            PlayerCommand::Pause => {
                self.by_hand(Hand::Pause, "pause")?;
                self.state.paused = true;
                return Ok(());
            }
            PlayerCommand::Resume => {
                self.by_hand(Hand::Resume, "resume")?;
                self.state.paused = false;
                return Ok(());
            }
        }
        self.cook();
        Ok(())
    }

    /// Where cue `cue` is in the loaded list (as it plays: sorted by place).
    fn cue_index(&self, cue: show::CueId) -> Result<usize, CommandError> {
        let (id, read) = self.loaded.as_ref().ok_or(CommandError::NothingLoaded)?;
        let list = self.lists.iter().find(|l| l.id == *id).ok_or(CommandError::NoSuchList { list: *id })?;
        let (_, wanted) = list.cue(cue).ok_or(CommandError::NoSuchCue { cue })?;
        read.cues.iter().position(|c| c.name == wanted.name).ok_or(CommandError::NoSuchCue { cue })
    }

    /// The cue the timeline is on at the playhead, in the loaded list.
    fn timeline_cue(&self, read: &CueList) -> Option<usize> {
        if self.state.follow != Follow::Transport {
            return None;
        }
        let k = self.controller.frame();
        let at = show_player::frame_start(k + 1, self.rate.hz(), self.state.rate_hz).saturating_sub(1);
        let bars = show_cook::list::bars_at(&self.tempo, self.rate.seconds(time::Samples(i64::try_from(at).unwrap_or(0))));
        read.cues.iter().rposition(|cue| cue.position().is_some_and(|p| p <= bars))
    }

    /// A hand command: the first GO (or go to) starts a take from the
    /// cue the timeline is on; the rest happen a few frames ahead of the
    /// take's frame now, so they're cooked before they're due.
    fn by_hand(&mut self, hand: Hand, name: &'static str) -> Result<(), CommandError> {
        let read = self.loaded.as_ref().map(|(_, read)| read.clone()).ok_or(CommandError::NothingLoaded)?;
        let at = match &mut self.hand {
            Some((_, _, events)) => {
                let at = self.controller.hand_frame() + HAND_LEAD;
                events.push(HandEvent { at, hand });
                at
            }
            None if matches!(hand, Hand::Go | Hand::GoTo(_)) => {
                self.takes += 1;
                let from = self.timeline_cue(&read);
                self.hand = Some((self.takes, from, vec![HandEvent { at: 0, hand }]));
                0
            }
            None => return Err(CommandError::NoHandTake(name)),
        };
        let Some((take, from, events)) = &self.hand else { return Ok(()) };
        let source: Arc<dyn Source> = Arc::new(HandSource {
            take: *take,
            stage: self.stage.clone(),
            list: read,
            from: *from,
            events: events.clone(),
            rate: self.rate,
            hz: self.state.rate_hz,
        });
        self.hand_cooker.cook(source, at);
        Ok(())
    }

    /// Let go of the hand take: the timeline shows through from the next block.
    fn release_hand(&mut self) {
        let Some((take, _, _)) = self.hand.take() else { return };
        self.hand_cooker.cancel();
        let mut release = Box::new(Cooked::default());
        release.take = take;
        // The queue has room for far more versions than are ever out.
        let _ = self.controller.publish_hand(release);
        self.state.paused = false;
    }

    fn load(&mut self, id: CueListId) -> Result<(), CommandError> {
        let list = self.lists.iter().find(|l| l.id == id).ok_or(CommandError::NoSuchList { list: id })?;
        let mut read = light_show::contract::list_from_contract(list).map_err(|why| CommandError::Unreadable { list: id, why: why.to_string() })?;
        // A cue placed in a section ("bar 4 of the second chorus") is
        // placed by the song's sections. The cue engine's own tempo map
        // (bars to seconds, for a section's last bar) is the project's
        // first tempo and meter: a tempo change inside a song moves where
        // the project puts a bar, not which bar a cue is in.
        let signature = self.tempo.signature;
        let song = song_map::SongMap {
            name: String::new(),
            tempo: song_map::TempoMap::constant(
                self.tempo.bpm,
                song_map::TimeSignature {
                    numerator: signature.numerator,
                    denominator: signature.denominator,
                },
            ),
            sections: self.sections.clone(),
        };
        read.resolve_positions(&song);
        self.loaded = Some((id, read));
        Ok(())
    }

    /// Cook what plays now, the playhead's part first, on the cook thread.
    fn cook(&self) {
        let hz = self.state.rate_hz;
        let source: Arc<dyn Source> = match (&self.loaded, self.state.follow) {
            (Some((_, list)), Follow::Transport) => Arc::new(ListSource {
                stage: self.stage.clone(),
                list: list.clone(),
                tempo: self.tempo.clone(),
                rate: self.rate,
                hz,
                master: self.master,
                seconds: self.length,
            }),
            _ => Arc::new(RestSource {
                stage: self.stage.clone(),
                rate: self.rate,
                hz,
                seconds: self.length,
            }),
        };
        self.cooker.cook(source, self.controller.frame());
    }
}
