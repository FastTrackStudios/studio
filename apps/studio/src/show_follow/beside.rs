//! Two apps on one song on one computer: the one that had it open first
//! plays it, and the one that joined it (`launch`: "One session, one host")
//! keeps to its clock. The joined app makes none of the sound
//! (`Config::heard_beside`): its engine runs the song's lights where the
//! other one plays, and its presses (play, stop, a seek) are the other's to
//! do, as over the show link.
//!
//! What they say to each other is the show link's ([`super`]), over a Unix
//! socket beside the session's own: found from the session joined, so it's
//! never another Session's, and there with following turned off.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use actions::{Action, Request};
use carrier::{CarrierRef, Shared};
use follower::{ChaseRules, Chaser, Followed, Follower, SyncStatus};
use session::Author;
use show_follow::Ask;
use studio_engine::Engine;
use transport::TransportAction;

use super::{Publisher, SessionLeader, TICK, clock, go_round, steer, steering};

/// How often the one that plays looks for others while there are none.
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// How soon the one that plays is asked again for a clock it hasn't yet.
const CONNECT_AGAIN: Duration = Duration::from_millis(250);

/// `engine` says over `clock` where it plays, to whoever joins its session,
/// for as long as the app runs.
///
/// # Errors
/// There's no thread to do it on.
pub fn host(engine: Arc<Engine>, clock_of_ours: CarrierRef) -> Result<(), String> {
    let mut publisher = Publisher::on(clock_of_ours);
    std::thread::Builder::new()
        .name("joined apps".into())
        .spawn(move || {
            loop {
                let followed = publisher.step(&engine, clock());
                std::thread::sleep(if followed { TICK } else { LOOK_AGAIN });
            }
        })
        .map(drop)
        .map_err(|why| format!("the joined apps' thread: {why}"))
}

/// `engine`, which joined another app's session, kept where that one plays:
/// `connect` finds its clock, asked until it's there. Until then (and with
/// one from before it had a clock) a press moves this app alone, silently.
/// Once that app is `gone` this one stops, and follows no more.
///
/// # Errors
/// There's no thread to do it on.
pub fn follow(
    engine: Arc<Engine>,
    connect: impl Fn() -> Result<CarrierRef, String> + Send + 'static,
    gone: impl Fn() -> bool + Send + 'static,
) -> Result<(), String> {
    let mut joined = Joined::led(&engine);
    std::thread::Builder::new()
        .name("joined follow".into())
        .spawn(move || {
            let mut said = false;
            let mut link = loop {
                if gone() {
                    return joined.let_go(&engine);
                }
                match connect() {
                    Ok(carrier) => break Follower::studio("this computer", carrier),
                    Err(why) if !said => {
                        said = true;
                        tracing::info!(%why, "the app that plays this song says nothing of where it is yet");
                    }
                    Err(_) => {}
                }
                std::thread::sleep(CONNECT_AGAIN);
            };
            while !gone() {
                joined.step(&engine, &mut link, clock());
                std::thread::sleep(TICK);
            }
            joined.let_go(&engine);
        })
        .map(drop)
        .map_err(|why| format!("the joined app's thread: {why}"))
}

/// The clock of this process and what keeps it: dropped, its socket goes.
#[must_use]
pub fn shared(engine: &Arc<Engine>, clock: Result<Shared, carrier::CarrierError>) -> Option<Box<dyn std::any::Any + Send + Sync>> {
    let kept = clock.map_err(|why| why.to_string()).and_then(|clock| {
        host(engine.clone(), clock.carrier)?;
        Ok(clock.keep)
    });
    // The song is open and plays all the same: only an app joining it
    // won't know where.
    kept.inspect_err(|why| tracing::warn!(%why, "an app that joins this session can't follow it"))
        .ok()
}

/// The joined side, a step at a time.
struct Joined {
    leader: Arc<SessionLeader>,
    asked: mpsc::Receiver<Ask>,
    chaser: Chaser,
    /// The host's loop, once refused here ([`go_round`]).
    round: Option<Option<(f64, f64)>>,
}

impl Joined {
    /// `engine`'s presses sent on from now.
    fn led(engine: &Engine) -> Joined {
        let (leader, asked) = SessionLeader::new();
        engine.set_leader(Some(leader.clone()));
        engine.chase(true);
        Joined {
            leader,
            asked,
            // Only its lights are here.
            chaser: Chaser::new(ChaseRules::LIGHTS),
            round: None,
        }
    }

    /// The other app closed the song: nothing leads here any more, and it
    /// stops where it is.
    fn let_go(self, engine: &Engine) {
        engine.set_leader(None);
        engine.chase(false);
        let stop = Request {
            by: Author::LOCAL,
            action: Action::Transport(TransportAction::Stop),
        };
        if let Err(why) = engine.run(stop) {
            tracing::warn!(%why, "the song goes on here though the app that played it is gone");
        }
    }

    fn step(&mut self, engine: &Engine, link: &mut Follower, now: f64) {
        link.poll(now);
        let up = matches!(link.sync(now, None), SyncStatus::Up { .. });
        self.leader.stands(up);
        for ask in self.asked.try_iter() {
            if !link.ask(ask.pressed_in(link.entry(), &[])) {
                tracing::info!(?ask, "the app that plays this song is gone: the press is nobody's");
            }
        }
        let Some(followed) = link.followed(now).filter(|_| !self.leader.by_hand()) else {
            return;
        };
        // One document, whatever set it's played in there: the song here is
        // always the song there.
        let followed = Followed {
            entry: None,
            setlist: None,
            ..followed
        };
        steering(|| {
            steer(engine, &mut self.chaser, &followed, up, now);
            go_round(engine, &mut self.round, &followed);
        });
    }
}

#[cfg(test)]
mod tests {
    use carrier::PeerId;
    use carrier_fake::FakeNetwork;
    use studio_engine::{Config, Output};
    use transport::Transport as _;

    use super::*;

    const RATE: u64 = 48_000;

    /// Two apps on one song, time told to both: each step renders what it
    /// says has passed.
    struct Two {
        plays: Engine,
        joined: Engine,
        publisher: Publisher,
        follows: Joined,
        link: Follower,
        now: f64,
    }

    impl Two {
        fn start() -> Two {
            let engine = |heard_beside| {
                studio_engine::start(Config {
                    output: Output::Offline,
                    heard_beside,
                    ..Config::default()
                })
                .expect("an offline engine")
            };
            let (plays, joined) = (engine(false), engine(true));
            let network = FakeNetwork::new();
            let publisher = Publisher::on(Arc::new(network.join(show_link::HOST)));
            let link = Follower::studio("this computer", Arc::new(network.join(PeerId(9))));
            let follows = Joined::led(&joined);
            let mut two = Two {
                plays,
                joined,
                publisher,
                follows,
                link,
                now: 0.0,
            };
            two.pass(200);
            two
        }

        /// `ms` pass, in the threads' own ticks.
        fn pass(&mut self, ms: u64) {
            for _ in 0..ms / 10 {
                self.now += 10.0;
                for engine in [&self.plays, &self.joined] {
                    engine.render_into(RATE / 100, &mut Vec::new()).expect("rendered");
                }
                self.publisher.step(&self.plays, self.now);
                self.follows.step(&self.joined, &mut self.link, self.now);
            }
        }

        fn press(engine: &Engine, action: TransportAction) {
            let action = Action::Transport(action);
            let by = Author::LOCAL;
            engine.run(Request { by, action }).expect("taken");
        }

        /// Where each is, seconds, and whether it plays.
        fn places(&self) -> [(f64, bool); 2] {
            [&self.plays, &self.joined].map(|engine| {
                let state = engine.transport.sent();
                (state.rate.seconds(state.position_at(engine.transport.now())).0, state.playing)
            })
        }

        fn together(&self, playing: bool, at: f64) {
            let places = self.places();
            assert!(
                places
                    .iter()
                    .all(|(seconds, plays)| *plays == playing && (seconds - at).abs() < 0.1)
                    && (places[0].0 - places[1].0).abs() < 0.05,
                "both {playing} at {at}: {places:?}"
            );
        }
    }

    #[test]
    fn a_press_in_the_joined_app_is_done_by_the_one_that_plays_and_both_go_on_together() {
        let mut two = Two::start();
        Two::press(&two.joined, TransportAction::Play);
        assert!(
            two.places().iter().all(|(_, playing)| !playing),
            "asked of the other, not done here"
        );
        two.pass(1_000);
        two.together(true, 1.0);
        Two::press(&two.joined, TransportAction::Seek { seconds: 30.0 });
        two.pass(1_000);
        two.together(true, 31.0);
        Two::press(&two.joined, TransportAction::Stop);
        two.pass(500);
        let [(stopped, _), _] = two.places();
        two.together(false, stopped);
        // And one made there is followed here.
        Two::press(&two.plays, TransportAction::Seek { seconds: 5.0 });
        Two::press(&two.plays, TransportAction::Play);
        two.pass(2_000);
        two.together(true, 7.0);
    }

    #[test]
    fn the_joined_app_stops_once_the_one_that_played_is_gone() {
        let mut two = Two::start();
        Two::press(&two.plays, TransportAction::Play);
        two.pass(1_000);
        two.together(true, 1.0);
        let Two { joined, follows, .. } = two;
        follows.let_go(&joined);
        joined.render_into(RATE, &mut Vec::new()).expect("rendered");
        assert!(!joined.transport.sent().playing, "nobody plays it any more");
        // A press is this app's own now, not asked of anyone.
        Two::press(&joined, TransportAction::Play);
        assert!(joined.transport.sent().playing);
    }

    /// One from before there was a clock, or not there yet: the joined
    /// app's own presses move it, and it's put right once they've met.
    #[test]
    fn with_nobody_to_follow_a_press_is_done_here_until_there_is() {
        let mut two = Two::start();
        two.link = Follower::studio("this computer", Arc::new(FakeNetwork::new().join(PeerId(9))));
        two.pass(100);
        Two::press(&two.joined, TransportAction::Play);
        two.pass(500);
        let [plays, joined] = two.places();
        assert!(!plays.1 && joined.1 && joined.0 > 0.3, "{plays:?} {joined:?}");
    }
}
