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
use time::Block;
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

const PORTS: &[Port] = &[Port::output::<Timeline>("timeline")];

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
        // Actions take effect on the block's first frame.
        while let Some(action) = self.actions.pop() {
            // Refused here only if it was refused when sent, which `execute` already said.
            state = state.apply(action, block.start).unwrap_or(state);
        }
        self.state.set(state); // tells subscribers, and only if it changed

        if let Some(timeline) = outputs.get_mut::<Timeline>(0) {
            let event = |at: u64| TimelineEvent {
                // `at` is inside the block, so the offset fits.
                offset: u32::try_from(at - block.start).unwrap_or(u32::MAX),
                position: state.position_at(at),
                playing: state.playing,
                bpm: state.bpm,
                metronome: state.metronome,
            };
            timeline.push(event(block.start));
            let mut from = block.start;
            while let Some(jump) = state.loop_jump_in(from, block.end()) {
                timeline.push(event(jump));
                from = jump;
            }
        }
        self.now.set(block.end());
    }
}

impl TransportProcessor {
    /// The state as of the last block. The controller's `state()` reaches it
    /// once the state pump has run, so a test driving the pair by hand can
    /// wait for exactly this.
    pub fn state(&self) -> TransportState {
        self.state.get()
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

    fn now(&self) -> u64 {
        TransportController::now(self)
    }

    fn states(&self) -> architect::Subscription<TransportState> {
        Box::pin(WatchStream::new(self.subscribe_state()))
    }
}
