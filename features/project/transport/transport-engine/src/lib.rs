//! The transport as a controller/processor pair.
//!
//! - [`TransportProcessor`] runs in the graph, once per block. It applies
//!   the actions waiting for it on the block's first frame, then writes the
//!   [`Timeline`] for the block: where the playhead is on its first frame,
//!   and on any frame where a loop jumps back. Other processors follow that
//!   port, so the engine's clock becomes timeline time in one place. It
//!   never allocates, locks or waits.
//! - [`TransportController`] is the handle everything else holds. It checks
//!   an action with the contract's rule and queues it, and hands out the
//!   state: subscribers are woken when it changes, and nobody polls. It
//!   implements the [`transport::Transport`] service.
//!
//! How each field crosses is said once, in the struct below:
//! - **actions are commands**: each happens once, in order;
//! - **the state is state**: only the latest matters, and a change is never
//!   lost to a full queue;
//! - **the clock is a measurement**: one number, read by anyone.

mod song;

use processor::{Inputs, Outputs, Port, Processor};
pub use song::Song;
use tempo_map::TempoMap;
use time::{Block, Samples};
use tokio_stream::wrappers::WatchStream;
use transport::{Timeline, TimelineEvent, TransportAction, TransportError, TransportState};

/// The transport: where playback is, and what moves it.
#[architect::processor(name = "transport")]
pub struct Transport {
    /// Everything anyone can do to the transport. Private, so `execute` is
    /// the one way in.
    #[command(capacity = 64)]
    actions: TransportAction,
    /// Where playback is, as a model anyone can evaluate on any frame.
    #[state]
    pub state: TransportState,
    /// The open song's tempo changes; `None` while its tempo never does.
    #[value]
    song: Option<Song>,
    /// The engine's clock, in frames: where the next block starts.
    #[measure]
    pub now: u64,
    /// What the state will be once everything already sent is applied. An
    /// action is checked against this, not against the state subscribers
    /// last saw: two Plays sent within one block must not both pass.
    #[control]
    #[init(state)]
    expected: TransportState,
    /// The map [`song`](Self::song) was worked out from, and what it is.
    #[control]
    followed: (Option<TempoMap>, Option<Song>),
}

/// Make the pair, at frame 0 of the engine's clock. The processor goes into
/// the graph; clone the controller wherever it's needed.
pub fn transport(initial: TransportState) -> (TransportController, TransportProcessor) {
    Transport::pair(initial, None, (None, None))
}

/// `timeline`, and `declick`: an event a fade's length before a locate
/// while playing jumps, its position as far before where it lands, for the master to fade the old
/// place out over [`transport::DECLICK_FRAMES`] and the new one in after;
/// and one on the frame play starts, `playing: false` (nothing played
/// before it), for the master to fade in only.
const PORTS: &[Port] = &[Port::output::<Timeline>("timeline"), Port::output::<Timeline>("declick")];

impl Processor for TransportProcessor {
    fn name(&self) -> &'static str {
        "transport"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let mut state = self.state.get();
        let was_playing = state.playing;
        // Actions take effect on the block's first frame.
        while let Some(action) = self.actions.pop() {
            // Refused here only if it was refused when sent, which `execute` already said.
            state = state.apply(action, block.start).unwrap_or(state);
        }
        // A locate on a block lands on this block's first frame, or waits
        // for a block to start: never inside one.
        state = state.on_block(block.start, block.end());
        self.state.set(state); // tells subscribers, and only if it changed
        // A locate a fade's length on: the master's notice to fade (none
        // for a locate on a block: it cuts; nor for a stop).
        let notice = state
            .locating
            .filter(|locate| locate.fades())
            .and_then(|locate| Some((locate, locate.at.checked_sub(transport::DECLICK_FRAMES)?)))
            .filter(|(_, from)| (block.start..block.end()).contains(from));

        // The playhead's next jump in the block: a loop going round, a
        // locate landing.
        let jump = |from: u64| match (state.loop_jump_in(from, block.end()), state.locate_in(from + 1, block.end())) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // The song's tempo from a frame of the block to where it jumps, or
        // to the block's end.
        let song = self.song.read();
        let tempo = |at: u64| {
            let until = jump(at).unwrap_or(block.end());
            tempo_from(
                song.as_ref(),
                &state.left_by(at).unwrap_or(state),
                state.exact_at(at),
                until.saturating_sub(at),
            )
        };
        if let Some(timeline) = outputs.get_mut::<Timeline>(0) {
            let event = |at: u64| {
                let position = state.position_at(at);
                let (bpm, quarters_past) = tempo(at);
                TimelineEvent {
                    // `at` is inside the block, so the offset fits.
                    offset: u32::try_from(at - block.start).unwrap_or(u32::MAX),
                    position,
                    playing: state.plays_at(at),
                    bpm,
                    quarters_past,
                    metronome: state.metronome,
                    // Varispeed: how fast it moves, and where between two
                    // samples it is (a player that resamples reads both).
                    rate: state.left_by(at).unwrap_or(state).play_rate,
                    fraction: (state.exact_at(at) - position.0 as f64).clamp(0.0, 1.0 - f64::EPSILON),
                    meter: state.meter,
                    looping: state.active_loop(),
                }
            };
            timeline.push(event(block.start));
            // Its jumps, in order.
            let mut from = block.start;
            while let Some(next) = jump(from) {
                timeline.push(event(next));
                from = next;
            }
        }
        let (bpm, quarters_past) = tempo(block.start);
        if let (Some((locate, from)), Some(declick)) = (notice, outputs.get_mut::<Timeline>(1)) {
            declick.push(TimelineEvent {
                // `from` is inside the block, so the offset fits.
                offset: u32::try_from(from - block.start).unwrap_or(0),
                position: Samples(locate.to.0 - transport::DECLICK_FRAMES as i64),
                playing: true,
                bpm,
                quarters_past,
                metronome: state.metronome,
                rate: 1.0,
                fraction: 0.0,
                meter: state.meter,
                looping: None,
            });
        }
        // Play started (on this block's first frame): faded in from it.
        if let (true, false, Some(declick)) = (state.playing, was_playing, outputs.get_mut::<Timeline>(1)) {
            declick.push(TimelineEvent {
                offset: 0,
                position: state.position_at(block.start),
                playing: false,
                bpm,
                quarters_past,
                metronome: state.metronome,
                rate: state.play_rate,
                fraction: 0.0,
                meter: state.meter,
                looping: None,
            });
        }
        self.now.set(block.end());
    }
}

/// The tempo of the `frames` from `sample` on, and the quarter notes passed
/// there beyond it ([`TimelineEvent::quarters_past`]). Real-time safe.
fn tempo_from(song: Option<&Song>, state: &TransportState, sample: f64, frames: u64) -> (f64, f64) {
    let Some(song) = song else { return (state.bpm, 0.0) };
    let rate = f64::from(state.rate.hz());
    let long = if state.playing {
        frames as f64 * state.play_rate / rate
    } else {
        0.0
    };
    song.at(sample / rate, long, state.bpm)
}

impl TransportController {
    /// Go through `map`'s tempo changes from the next block on: the tempo
    /// and beat the timeline says are the song's where the playhead is.
    /// Worked out here, and only when the map changed.
    pub fn follow(&self, map: &TempoMap) {
        let mut followed = self.followed.lock();
        if followed.0.as_ref() == Some(map) {
            return;
        }
        let song = Song::of(map);
        self.set_song(song.clone());
        *followed = (Some(map.clone()), song);
    }

    /// What the timeline says of the `frames` played from `sample` on: their
    /// tempo, and the quarter notes passed there beyond it. For a renderer
    /// that makes its own timeline. Not real-time safe.
    pub fn tempo_from(&self, sample: f64, frames: u32) -> (f64, f64) {
        let state = TransportState {
            playing: true,
            play_rate: 1.0,
            ..self.state()
        };
        tempo_from(self.followed.lock().1.as_ref(), &state, sample, u64::from(frames))
    }

    /// Run an action. Checked with the same rule the processor applies,
    /// against the state everything already sent will leave, then queued
    /// for the next block. `Ok` means the processor will apply it.
    ///
    /// The span round each action comes from `architect::Traced`, where the
    /// engine is built.
    pub fn execute(&self, action: TransportAction) -> Result<(), TransportError> {
        let now = self.now();
        let mut expected = self.expected.lock(); // held across the check and the send
        let next = expected.apply(action, now)?;
        self.send_actions(action).map_err(|_full| TransportError::Busy)?;
        *expected = next;
        Ok(())
    }
}

impl transport::Transport for TransportController {
    fn execute(&self, action: TransportAction) -> Result<(), TransportError> {
        TransportController::execute(self, action)
    }

    fn state(&self) -> TransportState {
        TransportController::state(self)
    }

    fn sent(&self) -> TransportState {
        let sent = *self.expected.lock();
        sent.left_by(self.now()).unwrap_or(sent)
    }

    fn now(&self) -> u64 {
        TransportController::now(self)
    }

    fn states(&self) -> architect::Subscription<TransportState> {
        Box::pin(WatchStream::new(self.subscribe_state()))
    }
}

#[cfg(test)]
mod tests;
