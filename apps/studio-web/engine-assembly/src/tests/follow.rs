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

/// How far a line's messages take, seconds: 20 ms and up to 15 more.
fn delay(seed: &mut u64) -> f64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    0.020 + (*seed >> 33) as f64 / f64::from(u32::MAX >> 1) * 0.015
}

/// An engine on a sound card of its own: when it was switched on, and how
/// fast its crystal really runs.
struct Machine {
    engine: WebEngine,
    on: f64,
    speed: f64,
    blocks: u64,
}

impl Machine {
    fn new(on: f64, speed: f64) -> Machine {
        let mut engine = WebEngine::new(RATE).unwrap();
        engine.load(project::ProjectState::default()).unwrap();
        Machine {
            engine,
            on,
            speed,
            blocks: 0,
        }
    }

    /// When its next block starts, in true seconds.
    fn next(&self) -> f64 {
        self.on + self.blocks as f64 * 128.0 / f64::from(RATE) / self.speed
    }

    /// Its own clock at a true time, µs.
    fn clock(&self, at: f64) -> f64 {
        (at - self.on) * self.speed * 1e6
    }

    fn run_to(&mut self, at: f64) {
        while self.next() < at {
            self.engine.render(128);
            self.blocks += 1;
        }
    }

    /// Where it plays at a true time close to now.
    fn place(&self, at: f64) -> f64 {
        let report = self.engine.report();
        let moved = if report.transport.playing { at - self.next() } else { 0.0 };
        report.seconds + moved
    }
}

/// Two engines apart, switched on at different times, their crystals 80 ppm
/// apart, over an uneven line: pressing play on one starts both together,
/// they stay together, and one that comes late or lost the line is put right.
#[test]
fn two_engines_apart_start_together_and_stay_together() {
    let mut home = Machine::new(0.0, 1.0);
    let mut away = Machine::new(1.7, 1.000_08);
    let mut seed = 11;
    // On their way to `away`: when each arrives.
    let mut line: Vec<(f64, Command)> = Vec::new();
    let mut worst = 0.0_f64;
    for tick in 0..3_000_u32 {
        let now = 2.0 + f64::from(tick) * 0.01;
        home.run_to(now);
        away.run_to(now);
        // The line is gone from 12 s to 15 s, while home seeks.
        let cut = (1_000..1_300).contains(&tick);
        match tick {
            200 => home.engine.command(Command::Transport(TransportAction::Play)).unwrap(),
            1_100 => home
                .engine
                .command(Command::Transport(TransportAction::SeekNow { seconds: 60.0 }))
                .unwrap(),
            2_600 => home.engine.command(Command::Transport(TransportAction::Stop)).unwrap(),
            _ => {}
        }
        if tick % 10 == 0 && !cut {
            let (there, back) = (now + delay(&mut seed), delay(&mut seed));
            let exchange = Exchange {
                sent: away.clock(now),
                there: home.clock(there),
                answered: home.clock(there),
                received: away.clock(there + back),
            };
            line.push((there + back, Command::Clock(exchange)));
            let leader = Leader {
                seconds: home.engine.report().seconds,
                at_micros: home.clock(home.next()),
                playing: home.engine.report().transport.playing,
                rate: 1.0,
            };
            line.push((now + delay(&mut seed), Command::Follow(Some(leader))));
        }
        line.sort_by(|a, b| a.0.total_cmp(&b.0));
        while line.first().is_some_and(|(at, _)| *at <= now) {
            away.engine.command(line.remove(0).1).unwrap();
        }
        let apart = (home.place(now) - away.place(now)).abs();
        // From 1 s after play, a cut's end or a stop, to the next of them.
        if (300..1_000).contains(&tick) || (1_400..2_600).contains(&tick) || tick >= 2_700 {
            worst = worst.max(apart);
            assert!(apart < 0.005, "{apart} s apart at tick {tick}");
        }
    }
    assert!(!away.engine.report().transport.playing, "stopped with home");
    println!("at most {:.2} ms apart", worst * 1000.0);
}
