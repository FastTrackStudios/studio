//! The cue player as a processor (`show-player`'s contract): the show's cue
//! list following the transport, **evaluated live**, played to the DMX
//! frame. Nothing is worked out ahead of the playhead but the next few
//! frames.
//!
//! Three parts (`show_cook::tick`):
//!
//! - **The control side** ([`ShowControl`]) holds what plays (the stage,
//!   the show's cue lists, the tempo map, the list loaded, its master, the
//!   DMX rate) and, on every change, **builds** it into
//!   [`Lights`](show_cook::live::Lights): what time doesn't change, worked
//!   out once (each cue's landed player, every recipe's units on the rig,
//!   the rest values, an arena for a frame's working memory). Hand
//!   commands are taken here too, on a copy of the hand's player.
//! - **The lighting tick** evaluates each DMX frame from the show as it is
//!   now and the time, just before it's due by the audio clock, allocating
//!   nothing; it takes a new build before the next frame it evaluates. It
//!   runs on a thread of its own ([`ShowEngine::new`]), inside the
//!   processor for an offline render ([`ShowEngine::offline`]: the same
//!   frames every time), or stepped by hand ([`ShowEngine::by_hand`]).
//! - **The processor** follows the transport's timeline and writes each
//!   frame's changes as `dmx` events on the sample it starts on. It
//!   allocates, frees, locks and waits for nothing.
//!
//! Why a tick and not `process` (measured; `PERF.md`): a frame of Bye Bye
//! Bye at Norco (69 fixtures) takes up to 0.66 ms, and of 512 RGBW pars up
//! to 1.24 ms, against a 64-frame block's whole budget of 1.33 ms at
//! 48 kHz. Evaluated in `process`, the block holding a frame start would
//! spend half to all of its budget on the lights, with the audio graph
//! still to run. On the tick, the audio thread only copies bytes.
//!
//! **Frames are on the timeline** (`show_player::frames_in_run`): DMX
//! frame `k` starts on timeline sample `frame_start(k)` and carries the
//! state at its last sample, so a cue at bar 3 is in the frame whose span
//! holds bar 3's sample and not in the one before, at any block size and
//! through any tempo change. A jump (a seek, a loop, play from elsewhere)
//! shows the frame under the playhead as if played to there; stopped, the
//! lights hold the frame at the playhead; an edit or a command is in the
//! next frame evaluated.
//!
//! **Commands** ([`PlayerCommand`]): `Load` (that list, from its first
//! cue), `SetFollow` (`Manual` plays the rest values, so only the hand
//! plays), `SetRate`, `SetMaster` for the `Song` class. **By hand** (the
//! `show` contract's "hand and timeline"): `Go`, `Back`, `GoTo`, `Pause`,
//! `Resume` play a hand take on the engine's clock over the timeline's
//! show, a second `Song` playback in the same stack (the hand takes over
//! what it sets, the higher dimmer wins). `Release` lets go of the hand
//! take, or with none, of the list.

use light_show::{CueList, CuePlayer};
use processor::{Inputs, Outputs, Port, Processor};
use show::{Class, CueListId};
use std::sync::Arc;

use dmx::Dmx;
use show_cook::live::{Hand, Lights, Playing};
use show_cook::tick::{self, Control, Running, Stamp, Tick};
use show_cook::{Stage, stage::default_speeds};
use show_player::{Follow, PlayerCommand, PlayerError, PlayerState};
use std::sync::atomic::Ordering;
use tempo_map::TempoMap;
use time::{Block, SampleRate};
use transport::Timeline;

/// The cue player.
pub struct ShowEngine;

/// The control side's handle: hands builds and hand takes to the tick.
pub struct ShowEngineController {
    control: Control<Lights>,
    /// The tick's thread, when it has one.
    _running: Option<Running>,
}

/// The real-time side.
pub struct ShowEngineProcessor {
    stamp: Stamp,
    /// The tick, run inline before each block reads (an offline render).
    inline: Option<Tick<Lights>>,
}

/// The DMX rate a player starts at, and the engine rate it assumes until
/// a block says otherwise.
const START: (u32, u32) = (48_000, show_player::DEFAULT_RATE_HZ);

impl ShowEngine {
    /// A cue player playing nothing until it's handed a show, its lighting
    /// tick on a thread of its own.
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new() -> (ShowEngineController, ShowEngineProcessor) {
        let (control, tick, stamp) = tick::link(START.0, START.1);
        let controller = ShowEngineController {
            control,
            _running: Some(tick::spawn(tick)),
        };
        (controller, ShowEngineProcessor { stamp, inline: None })
    }

    /// A cue player whose tick runs inside the processor, before each
    /// block reads: for an offline render, where the same blocks give the
    /// same frames every time.
    #[must_use]
    pub fn offline() -> (ShowEngineController, ShowEngineProcessor) {
        let (control, tick, stamp) = tick::link(START.0, START.1);
        let controller = ShowEngineController { control, _running: None };
        (controller, ShowEngineProcessor { stamp, inline: Some(tick) })
    }

    /// A cue player whose tick the caller steps (a test, stepping between
    /// blocks as the thread would).
    #[must_use]
    pub fn by_hand() -> (ShowEngineController, ShowEngineProcessor, Tick<Lights>) {
        let (control, tick, stamp) = tick::link(START.0, START.1);
        let controller = ShowEngineController { control, _running: None };
        (controller, ShowEngineProcessor { stamp, inline: None }, tick)
    }
}

impl ShowEngineController {
    /// The timeline frame last shown.
    #[must_use]
    pub fn frame(&self) -> u64 {
        self.control.shown()
    }

    /// DMX events that found no room in a block, ever (sent a block late).
    #[must_use]
    pub fn late(&self) -> u64 {
        self.control.shared().dropped.load(Ordering::Relaxed)
    }

    /// Frames not evaluated by the time they were due (after a jump, or a
    /// tick behind), ever: each was sent at the next point it was ready.
    #[must_use]
    pub fn missed(&self) -> u64 {
        self.control.shared().missed.load(Ordering::Relaxed)
    }

    /// Frames evaluated, ever.
    #[must_use]
    pub fn evaluated(&self) -> u64 {
        self.control.shared().evaluated.load(Ordering::Relaxed)
    }

    /// Builds handed over and not yet taken by the tick.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.control.waiting()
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
        let inline = self.inline.as_mut().map(|tick| tick as &mut dyn tick::Step);
        self.stamp.block(block, timeline, out, inline);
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
    #[error("only the Song class plays here; {0:?} has no playback")]
    NoPlayback(Class),
    #[error("no cue list is loaded to play by hand")]
    NothingLoaded,
    #[error("{0} needs a hand take playing: GO or go to a cue first")]
    NoHandTake(&'static str),
    #[error("the loaded list has no cue {}", cue.0)]
    NoSuchCue { cue: show::CueId },
    #[error("the lighting tick isn't taking builds (is it running?)")]
    NotTaken,
}

/// What a hand command does to the hand's cue list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandCommand {
    Go,
    Back,
    GoTo(usize),
    Pause,
    Resume,
}

/// The control side: what plays, built for the tick whenever it changes.
pub struct ShowControl {
    controller: ShowEngineController,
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
    /// The hand take's player as the control side last made it.
    hand: Option<CuePlayer>,
}

impl ShowControl {
    /// A player at `rate` on the engine's clock, with nothing loaded.
    #[must_use]
    pub fn new(controller: ShowEngineController, rate: SampleRate) -> ShowControl {
        ShowControl {
            controller,
            rate,
            stage: Arc::new(Stage::default()),
            tempo: TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON),
            lists: Vec::new(),
            sections: Vec::new(),
            loaded: None,
            state: PlayerState::default(),
            master: 1.0,
            hand: None,
        }
    }

    /// The controller, for its measurements.
    #[must_use]
    pub fn controller(&self) -> &ShowEngineController {
        &self.controller
    }

    /// What the player is doing.
    #[must_use]
    pub fn state(&self) -> PlayerState {
        let mut state = self.state;
        if let Some((_, list)) = &self.loaded {
            let current = self.timeline_cue_at(list, self.controller.frame());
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
    /// from now on: the list loaded is read again and what plays is built
    /// again, in from the next frame evaluated.
    ///
    /// # Errors
    /// The list loaded doesn't read, or the tick isn't taking builds.
    pub fn follow(
        &mut self,
        stage: Stage,
        lists: &[show::CueList],
        tempo: &TempoMap,
        sections: &[song_map::Section],
    ) -> Result<(), CommandError> {
        self.stage = Arc::new(stage);
        self.lists = lists.to_vec();
        self.tempo = tempo.clone();
        self.sections = sections.to_vec();
        if let Some(list) = self.state.list {
            self.load(list)?;
        }
        self.build()?;
        // The hand take goes on, its recipes worked out on the new stage.
        if let Some(player) = &mut self.hand {
            let speeds = default_speeds();
            player.prepare(&self.stage.show(&speeds));
            let hand = Hand {
                player: player.clone(),
                on: true,
                fresh: false,
            };
            self.controller.control.publish_hand(hand).map_err(|_| CommandError::NotTaken)?;
        }
        Ok(())
    }

    /// Carry out `command`. Refused, nothing changes.
    ///
    /// # Errors
    /// Why it was refused.
    pub fn command(&mut self, command: PlayerCommand) -> Result<(), CommandError> {
        command.check()?;
        match command {
            PlayerCommand::Load { list } => {
                self.load(list)?;
                self.state.list = Some(list);
            }
            // A hand take is let go of first; with none, the list.
            PlayerCommand::Release if self.hand.is_some() => return self.release_hand(),
            PlayerCommand::Release => {
                self.loaded = None;
                self.state.list = None;
            }
            PlayerCommand::SetFollow { follow } => self.state.follow = follow,
            PlayerCommand::SetRate { hz } => self.state.rate_hz = hz,
            PlayerCommand::SetMaster { class: Class::Song, level } => self.master = level,
            PlayerCommand::SetMaster { class, .. } => return Err(CommandError::NoPlayback(class)),
            PlayerCommand::Go => return self.by_hand(HandCommand::Go, "GO"),
            PlayerCommand::Back => return self.by_hand(HandCommand::Back, "back"),
            PlayerCommand::GoTo { cue } => {
                let index = self.cue_index(cue)?;
                return self.by_hand(HandCommand::GoTo(index), "go to");
            }
            PlayerCommand::Pause => {
                self.by_hand(HandCommand::Pause, "pause")?;
                self.state.paused = true;
                return Ok(());
            }
            PlayerCommand::Resume => {
                self.by_hand(HandCommand::Resume, "resume")?;
                self.state.paused = false;
                return Ok(());
            }
        }
        self.build()
    }

    /// Where cue `cue` is in the loaded list (as it plays: sorted by place).
    fn cue_index(&self, cue: show::CueId) -> Result<usize, CommandError> {
        let (id, read) = self.loaded.as_ref().ok_or(CommandError::NothingLoaded)?;
        let list = self
            .lists
            .iter()
            .find(|l| l.id == *id)
            .ok_or(CommandError::NoSuchList { list: *id })?;
        let (_, wanted) = list.cue(cue).ok_or(CommandError::NoSuchCue { cue })?;
        read.cues
            .iter()
            .position(|c| c.name == wanted.name)
            .ok_or(CommandError::NoSuchCue { cue })
    }

    /// The cue the timeline is on in frame `k`, in the loaded list.
    fn timeline_cue_at(&self, read: &CueList, k: u64) -> Option<usize> {
        let at = show_player::frame_start(k + 1, self.rate.hz(), self.state.rate_hz).saturating_sub(1);
        let bars = show_cook::list::bars_at(&self.tempo, self.rate.seconds(time::Samples(i64::try_from(at).unwrap_or(0))));
        read.cues.iter().rposition(|cue| cue.position().is_some_and(|p| p <= bars))
    }

    /// A hand command, on the hand's player: the first GO (or go to)
    /// starts a take from the cue the timeline is on; the rest are done on
    /// the control side's copy brought to the tick's hand time, and the
    /// result handed over to be swapped in.
    fn by_hand(&mut self, command: HandCommand, name: &'static str) -> Result<(), CommandError> {
        let (_, read) = self.loaded.as_ref().ok_or(CommandError::NothingLoaded)?;
        let speeds = default_speeds();
        let show = self.stage.show(&speeds);
        let fresh = self.hand.is_none();
        let player = match &mut self.hand {
            Some(player) => {
                let now = self.controller.control.hand_clock();
                if now > player.clock() {
                    player.tick(now - player.clock());
                }
                player
            }
            None if matches!(command, HandCommand::Go | HandCommand::GoTo(_)) => {
                let mut player = CuePlayer::from_list(read);
                let from = (self.state.follow == Follow::Transport)
                    .then(|| self.timeline_cue_at(read, self.controller.frame()))
                    .flatten();
                if let Some(from) = from {
                    player.load(from + 1);
                }
                self.hand.insert(player)
            }
            None => return Err(CommandError::NoHandTake(name)),
        };
        match command {
            HandCommand::Go => player.go(&show),
            HandCommand::Back => player.go_back(&show),
            HandCommand::GoTo(index) => {
                player.load(index);
                player.go(&show);
            }
            HandCommand::Pause => player.pause(),
            HandCommand::Resume => player.resume(),
        }
        player.prepare(&show);
        let hand = Hand {
            player: player.clone(),
            on: true,
            fresh,
        };
        self.controller.control.publish_hand(hand).map_err(|_| CommandError::NotTaken)
    }

    /// Let go of the hand take: the timeline shows through from the next frame.
    fn release_hand(&mut self) -> Result<(), CommandError> {
        self.hand = None;
        self.state.paused = false;
        let hand = Hand {
            player: CuePlayer::new(Vec::new()),
            on: false,
            fresh: true,
        };
        self.controller.control.publish_hand(hand).map_err(|_| CommandError::NotTaken)
    }

    fn load(&mut self, id: CueListId) -> Result<(), CommandError> {
        let list = self
            .lists
            .iter()
            .find(|l| l.id == id)
            .ok_or(CommandError::NoSuchList { list: id })?;
        let mut read = light_show::contract::list_from_contract(list).map_err(|why| CommandError::Unreadable {
            list: id,
            why: why.to_string(),
        })?;
        // A cue placed in a section ("bar 4 of the second chorus") is
        // placed by the song's sections, through the project's whole tempo
        // map (every tempo and meter change) as the cue engine reads it.
        let song = song_map::SongMap {
            name: String::new(),
            tempo: show_cook::list::song_tempo(&self.tempo),
            sections: self.sections.clone(),
        };
        read.resolve_positions(&song);
        self.loaded = Some((id, read));
        Ok(())
    }

    /// Build what plays now and hand it to the tick.
    fn build(&mut self) -> Result<(), CommandError> {
        let list = match (&self.loaded, self.state.follow) {
            (Some((_, list)), Follow::Transport) => Some(list),
            _ => None,
        };
        let lights = Lights::build(&Playing {
            stage: self.stage.clone(),
            list,
            tempo: &self.tempo,
            rate: self.rate,
            hz: self.state.rate_hz,
            master: self.master,
        });
        self.controller.control.publish(lights).map_err(|_| CommandError::NotTaken)
    }
}

#[cfg(test)]
mod tests;
