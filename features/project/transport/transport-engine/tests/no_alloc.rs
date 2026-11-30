//! `process` never allocates or frees, counted on the thread that runs it,
//! while another thread drives the controller as hard as it can.

use std::sync::atomic::{AtomicBool, Ordering};

use processor::{Format, Rig};
use time::{Block, SampleRate};
use transport::{TransportAction::*, TransportState};
use transport_engine::transport;

architect::rt::count_allocations!();

/// Tells the driving thread to stop when dropped, so a failing check ends
/// the test instead of leaving the scope waiting for that thread forever.
struct StopWhenDropped<'a>(&'a AtomicBool);

impl Drop for StopWhenDropped<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn processing_allocates_nothing_while_the_transport_is_driven() {
    let rate = SampleRate::constant(48_000);
    let (controller, mut processor) = transport(TransportState::new(rate, 120.0));
    let format = Format {
        max_frames: 256,
        channels: 0,
        events: 8,
    };
    let mut rig = Rig::new(&processor, &format); // allocated here, before counting
    let done = AtomicBool::new(false);
    let script = [
        Play,
        SetLoopRange { start: 0.0, end: 0.05 },
        SetLooping { on: true },
        SetTempo { bpm: 90.0 },
        Seek { seconds: 0.02 },
        Stop,
    ];

    let blocks = std::thread::scope(|scope| {
        scope.spawn(|| {
            for action in script.iter().cycle() {
                if done.load(Ordering::Relaxed) {
                    break;
                }
                // Refused (already playing, the queue full) is fine: it's load.
                let _ = controller.execute(*action);
            }
        });
        let _stop = StopWhenDropped(&done);
        architect::rt::assert_no_alloc(|| {
            let mut block = Block::new(0, 256, rate);
            for _ in 0..20_000 {
                rig.run(&mut processor, &block);
                block = block.next();
            }
            block.start / 256
        })
    });
    assert_eq!(blocks, 20_000);
}
