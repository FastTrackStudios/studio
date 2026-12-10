//! The coordinator's show link in the apps (`docs/apps.md`): the Session
//! app hosts it, publishing where its set plays; Ignition started with
//! `--follow-session <host>` follows it, its own engine kept on the
//! coordinator's song and place (`show_link::steer`).
//!
//! Each side is a thread of its own polled every [`TICK`], reading and
//! driving the engine as any client does (`engine.run`), so the windows'
//! frames never wait on the network.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use actions::{Action, Request};
use carrier::PeerId;
use session::Author;
use setlist::{PerformAction, SetPerformer as _};
use show_link::{Cue, Here, ShowHost, ShowLink, Status, Step};
use show_position::{ShowPosition, SongOf};
use studio_engine::Engine;
use transport::{Transport as _, TransportAction};

/// How often each side looks.
const TICK: Duration = Duration::from_millis(10);
/// The port the show link listens on unless told (`STUDIO_SHOW_PORT`).
pub const PORT: u16 = 47_711;
/// A follower's own peer on the coordinator's relay: its process's, so
/// two followers never share one.
fn follower_peer() -> PeerId {
    PeerId(1_000 + u64::from(std::process::id()))
}
/// A song asked for isn't asked for again sooner (it may still be loading).
const SONG_AGAIN: Duration = Duration::from_secs(2);
/// A seek isn't sent again sooner (the transport takes it on a block).
const SEEK_AGAIN: Duration = Duration::from_millis(250);

/// Where this machine's show-link pass is kept: `<data>/studio/show-link.pass`.
#[must_use]
pub fn pass_file(data_dir: Option<PathBuf>) -> Option<PathBuf> {
    data_dir.map(|data| data.join("studio").join("show-link.pass"))
}

/// The port asked for (`STUDIO_SHOW_PORT`), else [`PORT`].
#[must_use]
pub fn port(env: &dyn Fn(&str) -> Option<String>) -> u16 {
    env("STUDIO_SHOW_PORT").and_then(|port| port.parse().ok()).unwrap_or(PORT)
}

fn clock() -> f64 {
    // layout:allow(static) this process's clock for the link, from its first reading
    static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f64() * 1_000.0
}

/// The engine's playhead, seconds, with what was sent to it applied.
fn playhead(engine: &Engine) -> (f64, bool) {
    let state = engine.transport.sent();
    (state.rate.seconds(state.position_at(engine.transport.now())).0, state.playing)
}

/// Where the engine's set is, stamped `now`.
fn cue_of(engine: &Engine, now: f64) -> Cue {
    let performance = engine.performer().and_then(|performer| performer.performance());
    let (seconds, playing) = playhead(engine);
    let song = performance.as_ref().map(|performance| SongOf {
        setlist: performance.setlist.0.clone(),
        song: performance.playable.iter().position(|entry| *entry == performance.current).unwrap_or(0),
    });
    Cue {
        entry: performance.map(|performance| performance.current.0),
        position: ShowPosition { song, seconds, stamp: now, playing, ..ShowPosition::default() },
    }
}

/// The Session app's side: the link opened on `port` behind the pass kept
/// at `pass_file` (minted there the first time), and a thread sending
/// where the engine's set is for as long as the app runs.
///
/// # Errors
/// The pass can't be kept or the port can't be had.
pub fn host(engine: Arc<Engine>, pass_file: &Path, port: u16) -> Result<(), String> {
    let link = studio_assembly::lights_link(pass_file, port, show_link::HOST).map_err(|why| format!("the show link on port {port}: {why}"))?;
    eprintln!("session: followers reach the show on port {} (the pass is in {})", link.port, pass_file.display());
    std::thread::Builder::new()
        .name("show host".into())
        .spawn(move || {
            // The whole link moved in (a closure takes only the fields it
            // names): the relay lives as long as the thread, the app's.
            let link = link;
            let mut host = ShowHost::new(link.carrier.clone());
            loop {
                let now = clock();
                host.poll(now);
                host.publish(cue_of(&engine, now), now);
                std::thread::sleep(TICK);
            }
        })
        .map(drop)
        .map_err(|why| format!("the show host's thread: {why}"))
}

/// Ignition's side: the coordinator at `address` (`host[:port]`, the
/// port [`PORT`] unless given) dialled with `pass`, and a thread keeping
/// the engine on its song and place for as long as the app runs.
///
/// # Errors
/// The pass isn't one, or the address can't be dialled.
pub fn follow(engine: Arc<Engine>, address: &str, pass: &str) -> Result<(), String> {
    let address = if address.contains(':') { address.to_owned() } else { format!("{address}:{PORT}") };
    let dial = studio_assembly::dial_lights(&address, follower_peer().0, pass).map_err(|why| format!("following the session at {address}: {why}"))?;
    eprintln!("ignition: following the session at {address}");
    std::thread::Builder::new()
        .name("show follow".into())
        .spawn(move || {
            let mut link = ShowLink::new(dial.carrier());
            let mut steering = Steering::default();
            let mut was = Status::Waiting;
            let mut trouble = None;
            loop {
                let now = clock();
                link.poll(now);
                // Why it isn't joined (the pass, the address), said once a change.
                let now_trouble = dial.trouble();
                if now_trouble != trouble {
                    if let Some(why) = &now_trouble {
                        eprintln!("ignition: the session link: {why}");
                    }
                    trouble = now_trouble;
                }
                let status = link.status(now);
                if std::mem::discriminant(&status) != std::mem::discriminant(&was) {
                    tracing::info!(?status, "the session link");
                    eprintln!("ignition: the session link: {status:?}");
                    was = status;
                }
                if let Some(wanted) = link.wanted(now) {
                    steering.steer(&engine, wanted);
                }
                std::thread::sleep(TICK);
            }
        })
        .map(drop)
        .map_err(|why| format!("the show follower's thread: {why}"))
}

/// The pass a follower dials with: given (`--session-pass`,
/// `STUDIO_SHOW_PASS`), else this machine's own (a coordinator on the
/// same machine).
///
/// # Errors
/// None given, and this machine's can't be read.
pub fn pass(given: Option<String>, pass_file: Option<&Path>) -> Result<String, String> {
    if let Some(pass) = given {
        return Ok(pass);
    }
    let file = pass_file.ok_or("no pass given (--session-pass) and no data folder to find this machine's")?;
    studio_assembly::link_pass(file).map_err(|why| format!("the show link's pass in {}: {why}", file.display()))
}

/// The follower's moves, not repeated while one is still landing.
#[derive(Default)]
struct Steering {
    song_asked: Option<(u64, Instant)>,
    seeked: Option<Instant>,
}

impl Steering {
    fn steer(&mut self, engine: &Engine, wanted: show_link::Wanted) {
        let entry = engine.performer().and_then(|performer| performer.performance()).map(|performance| performance.current.0);
        let (seconds, playing) = playhead(engine);
        for step in show_link::steer(Here { entry, seconds, playing }, wanted) {
            let action = match step {
                Step::GoToSong { entry } => {
                    if self.song_asked.is_some_and(|(asked, at)| asked == entry && at.elapsed() < SONG_AGAIN) {
                        return;
                    }
                    self.song_asked = Some((entry, Instant::now()));
                    Action::Perform(PerformAction::GoToSong { entry: setlist::EntryId(entry) })
                }
                Step::Seek { seconds } => {
                    if self.seeked.is_some_and(|at| at.elapsed() < SEEK_AGAIN) {
                        continue;
                    }
                    self.seeked = Some(Instant::now());
                    Action::Transport(TransportAction::Seek { seconds })
                }
                Step::Play => Action::Transport(TransportAction::Play),
                Step::Stop => Action::Transport(TransportAction::Stop),
            };
            if let Err(why) = engine.run(Request { by: Author::LOCAL, action }) {
                tracing::warn!(?step, ?why, "following the session: refused");
            }
        }
    }
}
