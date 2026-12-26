//! The song Signal plays beside the rig: Session's engine on a thread of its
//! own, handed the song as a value (nothing near it is written) and rendered
//! ahead into the ring the card's callback takes it from. The rig waits for
//! nothing here: an engine that is loading, late or stuck is a silent song.
//!
//! No plug-in of the song's mix is made, so none can take the rig with it;
//! they pass their sound through.

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use project::ProjectState;
use setlist::EntryId;
use signal_assembly::{Asked, Filler, Held, HoldCard, Now, Played, SongPlayer};
use studio_engine::{Config, Engine, Output};
use transport::{Transport as _, TransportAction};

/// Frames rendered at a time.
const BLOCK: u32 = 512;
/// How long the last notes ring after the song's end before it stops, seconds.
const RING_OUT: f64 = 1.5;
/// How long a full ring is left before it's looked at.
const FULL: Duration = Duration::from_millis(10);
/// How long what's stopped goes on ringing (reverbs, delays), as in Session, seconds.
const TAILS: f64 = 3.0;
/// Closer to its end than this, a song is at it, seconds.
const AT_THE_END: f64 = 0.05;
/// How long the card is kept open with nothing playing.
const IDLE: Duration = Duration::from_secs(30);
/// How often a card that went away under a song is tried again.
const AGAIN: Duration = Duration::from_secs(1);
/// How long it's tried for before the song is stopped.
const GIVE_UP: Duration = Duration::from_secs(60);
/// How often the engine frees what it's done with.
const TIDY: Duration = Duration::from_secs(2);

enum Ask {
    Play(Asked),
    Stop,
    /// To there, and whether it was playing as the window saw it.
    Seek(f64, bool),
}

/// Where the song is, as the window sees it.
struct Place {
    now: Now,
    /// Sounding since the ring's frame, at a rate; `None` until it does.
    since: Option<(Played, u64, u32)>,
    ends: f64,
}

impl Place {
    fn now(&self) -> Now {
        let Some((played, from, rate)) = self.since.as_ref().filter(|_| self.now.playing) else {
            return self.now;
        };
        let seconds = self.now.seconds + played.frames().saturating_sub(*from) as f64 / f64::from(*rate);
        Now {
            seconds: seconds.min(self.ends),
            playing: seconds < self.ends,
            ..self.now
        }
    }
}

/// What both threads see.
#[derive(Default)]
struct Shared {
    place: Mutex<Option<Place>>,
    /// The ring of the card opened last, not taken yet.
    fed: Mutex<Option<Filler>>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The song player, as the window has it.
pub struct EngineSong {
    asks: Sender<(u64, Ask)>,
    shared: Arc<Shared>,
    /// The press this is: what the thread says of an older one is dropped.
    turn: Arc<Mutex<u64>>,
}

/// Where the card gives its rings: made before the card, which the player then holds.
#[derive(Clone, Default)]
pub struct Feed(Arc<Shared>);

impl Feed {
    pub fn give(&self, filler: Filler) {
        *lock(&self.0.fed) = Some(filler);
    }

    /// The player on the card `hold` opens, which gives its rings here.
    pub fn player(self, hold: HoldCard) -> EngineSong {
        let (asks, asked) = channel();
        let (shared, turn) = (self.0, Arc::<Mutex<u64>>::default());
        let desk = Desk {
            hold,
            shared: shared.clone(),
            turn: turn.clone(),
            held: None,
            filler: None,
            passed: None,
            engine: None,
            song: None,
            samples: Vec::new(),
            answered: 0,
            ringing: 0.0,
            away: None,
        };
        let started = std::thread::Builder::new()
            .name("signal song".into())
            .spawn(move || desk.run(&asked));
        if let Err(why) = started {
            tracing::warn!(%why, "signal: songs aren't played here");
        }
        EngineSong { asks, shared, turn }
    }
}

impl EngineSong {
    /// `place` made of the one now, and `ask` of the thread, as one press.
    fn press(&self, ask: Ask, place: impl FnOnce(Option<Now>) -> Option<Place>) {
        let mut turn = lock(&self.turn);
        *turn += 1;
        let mut at = lock(&self.shared.place);
        let now = at.as_ref().map(Place::now);
        *at = place(now);
        // The thread is gone only when it couldn't start, which is said.
        let _ = self.asks.send((*turn, ask));
    }
}

/// A place the song isn't sounding at: stopped, or about to.
fn silent(now: Now) -> Place {
    Place {
        now,
        since: None,
        ends: f64::INFINITY,
    }
}

impl SongPlayer for EngineSong {
    fn play(&self, song: Asked) {
        let now = Now {
            entry: song.entry,
            seconds: song.from,
            playing: true,
        };
        self.press(Ask::Play(song), |_| Some(silent(now)));
    }

    fn stop(&self) {
        self.press(Ask::Stop, |now| now.map(|now| silent(Now { playing: false, ..now })));
    }

    fn seek(&self, seconds: f64) {
        let now = self.now();
        let playing = now.is_some_and(|now| now.playing);
        self.press(Ask::Seek(seconds, playing), |_| now.map(|now| silent(Now { seconds, ..now })));
    }

    fn forget(&self) {
        // Asked with every frame while a show is followed: once is enough.
        if lock(&self.shared.place).is_some() {
            self.press(Ask::Stop, |_| None);
        }
    }

    fn now(&self) -> Option<Now> {
        lock(&self.shared.place).as_ref().map(Place::now)
    }
}

/// The song the engine has, and how far it's rendered.
struct OnDesk {
    entry: EntryId,
    ends: f64,
    /// How long past its end what sounds there may last: nothing for a part,
    /// after which the session's next song starts.
    rings: f64,
    /// Rendered up to here, seconds; `None`: stopped.
    at: Option<f64>,
}

/// The thread's side.
struct Desk {
    hold: HoldCard,
    shared: Arc<Shared>,
    turn: Arc<Mutex<u64>>,
    held: Option<Held>,
    filler: Option<Filler>,
    /// A song whose Play was pressed past by a Seek still to come.
    passed: Option<Asked>,
    /// The engine, at the card's rate.
    engine: Option<(u32, Engine)>,
    song: Option<OnDesk>,
    samples: Vec<f32>,
    /// The press done last.
    answered: u64,
    /// Seconds still to render of what rings on after a stop.
    ringing: f64,
    /// The card went away under the song: since when, and when it was last
    /// tried.
    away: Option<(Instant, Instant)>,
}

impl Desk {
    fn run(mut self, asked: &Receiver<(u64, Ask)>) {
        let mut tidied = Instant::now();
        loop {
            let wait = match self.fill() {
                Filled::More => Duration::ZERO,
                Filled::Full => FULL,
                Filled::Nothing => IDLE,
                Filled::Away => AGAIN,
            };
            match asked.recv_timeout(wait) {
                Ok((turn, ask)) => self.answer(turn, ask),
                Err(RecvTimeoutError::Disconnected) => return,
                // Nothing played for a while: the card is the rigs' to keep open.
                Err(RecvTimeoutError::Timeout) if wait == IDLE => self.held = None,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if let Some((_, engine)) = self.engine.as_ref().filter(|_| tidied.elapsed() > TIDY) {
                engine.report();
                tidied = Instant::now();
            }
        }
    }

    /// Whether something was pressed since `turn`.
    fn outdated(&self, turn: u64) -> bool {
        *lock(&self.turn) != turn
    }

    fn answer(&mut self, turn: u64, ask: Ask) {
        self.answered = turn;
        let done = match ask {
            // Pressed past already: the press that's wanted comes next.
            Ask::Play(song) if self.outdated(turn) => {
                self.stop();
                self.passed = Some(song);
                Ok(())
            }
            Ask::Seek(..) if self.outdated(turn) => {
                self.stop();
                Ok(())
            }
            Ask::Play(song) => self.play(turn, &song),
            Ask::Stop => {
                self.passed = None;
                self.stop();
                Ok(())
            }
            // Of the song pressed last, which may not be the one here yet.
            Ask::Seek(seconds, true) => match self.passed.take() {
                Some(song) => self.play(turn, &Asked { from: seconds, ..song }),
                None => self.go(turn, seconds),
            },
            // Stopped: Play says where from.
            Ask::Seek(_, false) => Ok(()),
        };
        if let Err(why) = done {
            tracing::warn!(%why, "signal: the song isn't played");
            self.stop();
            self.say_stopped();
        }
    }

    /// The window told that the song isn't playing, unless something was
    /// pressed since the last press done.
    fn say_stopped(&self) {
        self.say(self.answered, |place| {
            *place = silent(Now {
                playing: false,
                ..place.now()
            });
        });
    }

    /// The window's place changed, unless something was pressed since `turn`.
    fn say(&self, turn: u64, change: impl FnOnce(&mut Place)) {
        let now = lock(&self.turn);
        if *now == turn
            && let Some(place) = lock(&self.shared.place).as_mut()
        {
            change(place);
        }
    }

    fn play(&mut self, turn: u64, asked: &Asked) -> Result<(), String> {
        self.passed = None;
        self.open_card()?;
        self.make_engine()?;
        let text = std::fs::read_to_string(&asked.session).map_err(|why| format!("{}: {why}", asked.session.display()))?;
        let mut song = session_text::from_text(&text).map_err(|why| format!("{}: {why}", asked.session.display()))?;
        // As Session's set does it; the file is never written.
        if let Some(moved) = &asked.key {
            song = reference_playback::in_key(&song, moved.own, moved.key);
        }
        let folder = asked.session.parent().unwrap_or(Path::new(""));
        let (_, engine) = self.engine.as_ref().ok_or("no engine")?;
        engine.hear(asked.hear).map_err(|why| why.to_string())?;
        engine
            .play_project(&chart_playback::played_only(&song), folder)
            .map_err(|why| why.to_string())?;
        // The metronome is the guide's, and never over a song's own click.
        let on = asked.hear.guide() && !chart_playback::has_its_own_click(&song);
        told(engine, TransportAction::SetMetronome { on });
        let (start, end) = asked.part;
        let ends = end.unwrap_or_else(|| end_of(&song));
        self.song = Some(OnDesk {
            entry: asked.entry,
            ends,
            rings: if end.is_some() { 0.0 } else { RING_OUT },
            at: None,
        });
        if self.outdated(turn) {
            return Ok(());
        }
        self.go(turn, if asked.from < ends - AT_THE_END { asked.from } else { start })
    }

    /// Playing on from `seconds`, what was rendered ahead of it gone.
    fn go(&mut self, turn: u64, seconds: f64) -> Result<(), String> {
        let seconds = seconds.max(0.0);
        let (Some((rate, engine)), Some(filler), Some(song)) = (&self.engine, &mut self.filler, &mut self.song) else {
            return Err("nothing is open".to_owned());
        };
        told(engine, TransportAction::Seek { seconds });
        told(engine, TransportAction::Play);
        filler.cut();
        song.at = Some(seconds);
        (self.ringing, self.away) = (0.0, None);
        let (entry, ends) = (song.entry, song.ends);
        let since = Some((filler.played(), filler.next(), *rate));
        self.say(turn, |place| {
            let now = Now {
                entry,
                seconds,
                playing: true,
            };
            *place = Place { now, since, ends };
        });
        Ok(())
    }

    fn stop(&mut self) {
        self.away = None;
        if let Some(song) = &mut self.song
            && song.at.take().is_some()
        {
            self.ringing = TAILS;
        }
        if let Some((_, engine)) = &self.engine {
            told(engine, TransportAction::Stop);
        }
        if let Some(filler) = &mut self.filler {
            filler.cut();
        }
    }

    /// The card open, with a ring to it.
    fn open_card(&mut self) -> Result<(), String> {
        let open = |filler: &Option<Filler>| filler.as_ref().is_some_and(|filler| !filler.is_closed());
        // One whose interface went away still has its ring, which nothing takes from.
        let gone = self.held.as_ref().is_none_or(Held::is_closed);
        if gone || !open(&self.filler) {
            // Held first: it may be what opens it.
            let held = (self.hold)().map_err(|why| why.to_string())?;
            self.held = Some(held);
            if let Some(fed) = lock(&self.shared.fed).take() {
                self.filler = Some(fed);
            }
        }
        open(&self.filler).then_some(()).ok_or_else(|| "the card takes no song".to_owned())
    }

    /// An engine at the card's rate: the one there is, or a new one.
    fn make_engine(&mut self) -> Result<(), String> {
        let rate = self.filler.as_ref().map_or(48_000, Filler::rate);
        if self.engine.as_ref().is_some_and(|(at, _)| *at == rate) {
            return Ok(());
        }
        self.engine = None;
        self.engine = Some((rate, engine(rate)?));
        self.samples = Vec::with_capacity(BLOCK as usize * 2);
        Ok(())
    }

    /// One block more rendered into the ring, if there's a song on and room.
    fn fill(&mut self) -> Filled {
        let at = self.song.as_ref().and_then(|song| song.at);
        let closed = self.filler.as_ref().is_some_and(Filler::is_closed) || self.held.as_ref().is_some_and(Held::is_closed);
        if at.is_none() && (closed || self.ringing <= 0.0) {
            return Filled::Nothing;
        }
        if closed && let Some(at) = at {
            // Another interface was chosen, or it's on its way back: on from
            // there on the new card.
            let now = Instant::now();
            if self.away.is_some_and(|(_, tried)| now.duration_since(tried) < AGAIN) {
                return Filled::Away;
            }
            if let Err(why) = self.open_card() {
                let since = self.away.map_or(now, |(since, _)| since);
                if now.duration_since(since) < GIVE_UP {
                    if self.away.is_none() {
                        tracing::warn!(%why, "signal: the song waits for its card");
                    }
                    self.away = Some((since, Instant::now()));
                    return Filled::Away;
                }
                tracing::warn!(%why, "signal: the song stopped with its card");
                self.stop();
                self.say_stopped();
                return Filled::Nothing;
            }
            let turn = self.answered;
            let here = lock(&self.shared.place).as_ref().map_or(at, |place| place.now().seconds);
            let rate = self.filler.as_ref().map(Filler::rate);
            let on = match self.engine.as_ref().map(|(at, _)| *at) == rate {
                true => self.go(turn, here),
                false => Err("the card's rate changed: press Play".to_owned()),
            };
            if let Err(why) = on {
                tracing::warn!(%why, "signal: the song stopped with its card");
                self.stop();
                self.say_stopped();
                return Filled::Nothing;
            }
        }
        let (Some((rate, engine)), Some(filler), Some(song)) = (&self.engine, &mut self.filler, &mut self.song) else {
            return Filled::Nothing;
        };
        if filler.room() < BLOCK as usize {
            return Filled::Full;
        }
        self.samples.clear();
        if let Err(why) = engine.render_into(u64::from(BLOCK), &mut self.samples) {
            tracing::warn!(%why, "signal: the song stopped rendering");
            (song.at, self.ringing) = (None, 0.0);
            self.say_stopped();
            return Filled::Nothing;
        }
        filler.put(&self.samples);
        let block = f64::from(BLOCK) / f64::from(*rate);
        match at {
            Some(at) if at + block < song.ends + song.rings => song.at = Some(at + block),
            Some(_) => {
                told(engine, TransportAction::Stop);
                (song.at, self.ringing) = (None, TAILS);
            }
            None => self.ringing -= block,
        }
        Filled::More
    }
}

/// How the ring stands.
enum Filled {
    More,
    Full,
    /// The card isn't there: it's tried again soon.
    Away,
    Nothing,
}

fn told(engine: &Engine, action: TransportAction) {
    // Refused only for what is so already: stopping what's stopped.
    if let Err(why) = engine.transport.execute(action) {
        tracing::debug!(%why, "signal: the song's transport refused");
    }
}

/// Session's engine, playing into a ring instead of a card: no inputs, no
/// lights, no pictures of its media kept, and nothing on the machine's
/// other threads, which are the rig's.
fn engine(rate: u32) -> Result<Engine, String> {
    let config = Config {
        output: Output::Offline,
        rate: time::SampleRate::new(rate).map_err(|why| why.to_string())?,
        block_frames: BLOCK,
        inputs: 0,
        dmx: studio_engine::DmxOutput::Off,
        workers: Some(0),
        prepare_set: false,
        keep_beside_media: false,
        ..Config::default()
    };
    let engine = studio_engine::start_with_effects(config, studio_assembly::built_in_effects()).map_err(|why| why.to_string())?;
    for part in studio_assembly::engine_parts() {
        engine.register(part);
    }
    Ok(engine)
}

/// Where the last thing that sounds ends, seconds.
fn end_of(song: &ProjectState) -> f64 {
    let sounds = song
        .items
        .all()
        .iter()
        .filter(|item| matches!(item.kind.as_str(), "audio" | "midi"));
    sounds.map(item::Item::end).fold(0.0, f64::max)
}

#[cfg(test)]
#[path = "song_player/tests.rs"]
mod tests;
