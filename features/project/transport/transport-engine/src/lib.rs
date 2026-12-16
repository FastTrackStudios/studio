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

use processor::{Inputs, Outputs, Port, Processor};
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
    /// The engine's clock, in frames: where the next block starts.
    #[measure]
    pub now: u64,
    /// What the state will be once everything already sent is applied. An
    /// action is checked against this, not against the state subscribers
    /// last saw: two Plays sent within one block must not both pass.
    #[control]
    #[init(state)]
    expected: TransportState,
}

/// Make the pair, at frame 0 of the engine's clock. The processor goes into
/// the graph; clone the controller wherever it's needed.
pub fn transport(initial: TransportState) -> (TransportController, TransportProcessor) {
    Transport::pair(initial)
}

/// `timeline`, and `declick`: an event on the frame a locate while
/// playing starts, its position the target, for the master to fade the old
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
        let before = state.locating;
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
        // A locate started this block: the master's notice to fade (none
        // for a locate on a block: it cuts).
        let started = state
            .locating
            .filter(|locate| Some(*locate) != before && !locate.on_block && locate.at == block.start + transport::DECLICK_FRAMES);

        if let Some(timeline) = outputs.get_mut::<Timeline>(0) {
            let event = |at: u64| {
                let position = state.position_at(at);
                TimelineEvent {
                    // `at` is inside the block, so the offset fits.
                    offset: u32::try_from(at - block.start).unwrap_or(u32::MAX),
                    position,
                    playing: state.playing,
                    bpm: state.bpm,
                    metronome: state.metronome,
                    // Varispeed: how fast it moves, and where between two
                    // samples it is (a player that resamples reads both).
                    rate: state.play_rate,
                    fraction: (state.exact_at(at) - position.0 as f64).clamp(0.0, 1.0 - f64::EPSILON),
                    meter: state.meter,
                    looping: state.active_loop(),
                }
            };
            timeline.push(event(block.start));
            // The playhead's jumps in the block, in order: a loop going
            // round, a locate landing.
            let mut from = block.start;
            loop {
                let next = match (state.loop_jump_in(from, block.end()), state.locate_in(from + 1, block.end())) {
                    (Some(a), Some(b)) => a.min(b),
                    (a, b) => match a.or(b) {
                        Some(at) => at,
                        None => break,
                    },
                };
                timeline.push(event(next));
                from = next;
            }
        }
        if let (Some(locate), Some(declick)) = (started, outputs.get_mut::<Timeline>(1)) {
            declick.push(TimelineEvent {
                offset: 0,
                position: Samples(locate.to.0 - transport::DECLICK_FRAMES as i64),
                playing: true,
                bpm: state.bpm,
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
                bpm: state.bpm,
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

impl TransportController {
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
        *self.expected.lock()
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
