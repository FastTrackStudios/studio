//! Synced and Follow: the engine keeps to another device's transport,
//! given its positions in the show's clock and pings to that clock.

use crate::{Command, Exchange, Leader, WebEngine};
use transport::TransportAction;

const RATE: u32 = 48_000;

/// The show's clock runs this far ahead of the engine's, µs.
const OFFSET: f64 = 3_000_000.0;

struct Show {
    engine: WebEngine,
    /// The leader: playing from this place at this time (show clock).
    from: (f64, f64),
    playing: bool,
}

impl Show {
    fn new(seconds: f64) -> Show {
        let mut engine = WebEngine::new(RATE).unwrap();
        engine.load(project::ProjectState::default()).unwrap();
        let now = engine.clock_micros() + OFFSET;
        Show {
            engine,
            from: (seconds, now),
            playing: true,
        }
    }

    fn leader(&self) -> Leader {
        let now = self.engine.clock_micros() + OFFSET;
        let seconds = if self.playing {
            self.from.0 + (now - self.from.1) * 1e-6
        } else {
            self.from.0
        };
        Leader {
            seconds,
            at_micros: now,
            playing: self.playing,
            rate: 1.0,
        }
    }

    /// `seconds` of blocks, pinging and hearing the leader every 100 ms
    /// (5 ms each way, a little uneven).
    fn run(&mut self, seconds: f64) {
        let blocks = (seconds * f64::from(RATE) / 128.0) as usize;
        for block in 0..blocks {
            if block % 37 == 0 {
                let sent = self.engine.clock_micros();
                let there = sent + OFFSET + 5_000.0 + (block % 3) as f64 * 300.0;
                let exchange = Exchange {
                    sent,
                    there,
                    answered: there + 100.0,
                    received: sent + 10_100.0,
                };
                self.engine.command(Command::Clock(exchange)).unwrap();
                self.engine.command(Command::Follow(Some(self.leader()))).unwrap();
            }
            self.engine.render(128);
        }
    }
}

#[test]
fn a_follower_catches_up_with_the_leader_and_stays_with_it() {
    let mut show = Show::new(10.0);
    show.run(3.0);
    let report = show.engine.report();
    let behind = report.following.unwrap().behind.unwrap();
    assert!(report.transport.playing, "it plays because the leader does");
    assert!(behind.abs() < 0.002, "within 2 ms of the leader: {behind}");
    assert!(
        (report.seconds - show.leader().seconds).abs() < 0.01,
        "{} against {}",
        report.seconds,
        show.leader().seconds
    );
}

#[test]
fn a_follower_stops_with_the_leader_and_lets_go_when_told() {
    let mut show = Show::new(2.0);
    show.run(1.0);
    show.from = (show.leader().seconds, show.engine.clock_micros() + OFFSET);
    show.playing = false;
    show.run(0.5);
    let report = show.engine.report();
    assert!(!report.transport.playing, "stopped with the leader");
    assert!(
        (report.seconds - show.from.0).abs() < 0.01,
        "where the leader stopped: {} against {}",
        report.seconds,
        show.from.0
    );
    show.engine.command(Command::Follow(None)).unwrap();
    assert!(show.engine.report().following.is_none());
    show.engine.command(Command::Transport(TransportAction::Play)).unwrap();
    show.engine.render(128);
    assert!(show.engine.report().transport.playing, "its own transport again");
}
