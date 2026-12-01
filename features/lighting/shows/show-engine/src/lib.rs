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
//! **Commands served** ([`PlayerCommand`]): `Load` (that list, from its
//! first cue), `Release` (nothing loaded: every fixture at rest),
//! `SetFollow` (`Manual` leaves the positioned cues where they are and
//! cooks the list at rest, since hand stepping isn't served), `SetRate`,
//! `SetMaster` for the `Song` class (the only playback cooked). **Not
//! served**: `Go`, `Back`, `GoTo`, `Pause`, `Resume`: hand playback runs on
//! wall time (a fade goes on while the transport stands still), and the
//! cooked show runs on the timeline. They're refused as
//! [`CommandError::NotServed`].

use dmx::Dmx;
use light_show::CueList;
use processor::{Inputs, Outputs, Port, Processor};
use show::{Class, CueListId};
use std::{sync::Arc, time::Duration};

use architect::rt::{self, Collector, GiveBack};
use show_cook::list::{ListSource, RestSource};
use show_cook::{Cooked, Cooker, Player, Source, Stage};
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
        let cooked = self.playing.as_deref().unwrap_or(&self.nothing);
        self.player.block(cooked, changed, timeline, block.frames, out);
        if let Some(frame) = self.player.shown() {
            self.frame.set(frame);
        }
        self.late.set(self.player.dropped);
    }
}

/// Why a command wasn't carried out.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CommandError {
    #[error(transparent)]
    Refused(#[from] PlayerError),
    #[error("the show has no cue list {}", list.0)]
    NoSuchList { list: CueListId },
    #[error("cue list {}: {why}", list.0)]
    Unreadable { list: CueListId, why: String },
    #[error("{0} isn't served: hand playback runs on wall time, and the cooked show runs on the timeline")]
    NotServed(&'static str),
    #[error("only the Song class is cooked; {0:?} has no playback here")]
    NoPlayback(Class),
}

/// The control side: what plays, cooked into the processor whenever it
/// changes.
pub struct ShowControl {
    controller: Arc<ShowEngineController>,
    cooker: Cooker,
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
        ShowControl {
            cooker: Cooker::start(Box::new(move |cooked| publishing.publish(cooked))),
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
        self.cooker.wait(within)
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
            PlayerCommand::Release => {
                self.loaded = None;
                self.state.list = None;
            }
            PlayerCommand::SetFollow { follow } => self.state.follow = follow,
            PlayerCommand::SetRate { hz } => self.state.rate_hz = hz,
            PlayerCommand::SetMaster { class: Class::Song, level } => self.master = level,
            PlayerCommand::SetMaster { class, .. } => return Err(CommandError::NoPlayback(class)),
            PlayerCommand::Go => return Err(CommandError::NotServed("GO")),
            PlayerCommand::Back => return Err(CommandError::NotServed("back")),
            PlayerCommand::GoTo { .. } => return Err(CommandError::NotServed("go to")),
            PlayerCommand::Pause => return Err(CommandError::NotServed("pause")),
            PlayerCommand::Resume => return Err(CommandError::NotServed("resume")),
        }
        self.cook();
        Ok(())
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
