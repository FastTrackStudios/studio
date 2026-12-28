//! Sitting here at a song on another machine: the desk, the way into its
//! session, and its sound. Each comes back by itself when it drops.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use home_link::desk::{self as line, Desk, Heard};
use home_machine::desk::{Answer, Ask, News, Offered, Open, Say};
use iroh::{Endpoint, EndpointAddr, EndpointId};
use iroh_carrier::{Traffic, Tunnels};
use media::{MediaId, MediaPeaks};
use sound_link::{
    Line, Route,
    away::{self, Ear, Mouth, listen},
};
use sound_stream::{Buffer, Counts, Depth, Hearing, Speaker, message::From, speaker};
use tokio::{runtime::Runtime, task::JoinHandle};

use super::Remote;

/// How long the sound waits here before it's heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Listens {
    /// As little as the line allows.
    #[default]
    Mixing,
    /// A second and a half, so nothing the line does is heard.
    Closely,
}

/// What comes, to whoever has the engine here. None of it waits long.
pub trait Arrives: Send + Sync + 'static {
    /// The desk's line is new.
    fn back(&self);
    fn news(&self, news: News);
    /// The sound comes from this from now on.
    fn sounds(&self, speaker: Speaker, hearing: Hearing);
    /// What a recording asked for looks like; none when home can't say yet.
    fn shows(&self, media: MediaId, peaks: Option<MediaPeaks>);
}

/// How the desk's line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Way {
    #[default]
    Trying,
    Up,
    /// Home is there and doesn't know this machine, or is turned off.
    NotLetIn,
}

/// The line, in numbers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Told {
    pub desk: Way,
    /// The sound is coming.
    pub sounds: bool,
    pub direct: Option<bool>,
    pub round_trip: Option<Duration>,
    /// From home's engine making a frame to it being heard here.
    pub delay: Option<Duration>,
    pub counts: Counts,
    /// Frames a second at home; not this device's, nothing can be heard.
    pub rate: u32,
}

struct Shared {
    told: Mutex<Told>,
    listens: Mutex<Listens>,
    arrives: Arc<dyn Arrives>,
    /// This device's own frames a second.
    rate: u32,
}

/// Dropping it is leaving.
pub struct Journey {
    runtime: Arc<Runtime>,
    desk: Arc<Desk>,
    tunnels: Tunnels,
    shared: Arc<Shared>,
    endpoint: Endpoint,
    home: EndpointAddr,
    sound: Mutex<Option<JoinHandle<()>>>,
}

impl Remote {
    /// Sit here at the machine whose key is `key`; what comes goes to
    /// `arrives`, heard on a device that plays `rate` frames a second once
    /// [`Journey::hear`] asks for the sound.
    ///
    /// # Errors
    ///
    /// Why this device can't call anyone, in words. One that doesn't answer
    /// is no error: it's tried until it does.
    pub fn go(&self, key: &str, rate: u32, listens: Listens, arrives: Arc<dyn Arrives>) -> Result<Journey, String> {
        let known = self.status().known;
        known
            .iter()
            .find(|machine| machine.key == key && machine.offers)
            .ok_or("this computer isn't paired with that one")?;
        let key: EndpointId = key.parse().map_err(|_| "that computer's key isn't one")?;
        let (runtime, endpoint) = self.device()?;
        let home = self.address(key)?;
        let _inside = runtime.enter();
        let hear = {
            let arrives = Arc::clone(&arrives);
            Arc::new(move |heard| match heard {
                Heard::Up => arrives.back(),
                Heard::News(news) => arrives.news(news),
                Heard::Down => {}
            })
        };
        let shared = Arc::new(Shared {
            told: Mutex::default(),
            listens: Mutex::new(listens),
            arrives,
            rate,
        });
        let journey = Journey {
            desk: Arc::new(Desk::open(endpoint.clone(), home.clone(), hear)),
            tunnels: Tunnels::new(endpoint.clone(), home.clone(), Traffic::default()),
            endpoint,
            home,
            sound: Mutex::default(),
            shared,
            runtime: Arc::clone(&runtime),
        };
        Ok(journey)
    }
}

impl Journey {
    /// The way into its session, for a session host and for each window.
    #[must_use]
    pub fn network(&self) -> Arc<dyn carrier::Network> {
        Arc::new(self.tunnels.clone())
    }

    /// Have its sound come, from now on. Home may be silent in its own room
    /// meanwhile, so not before there's something to hear.
    pub fn hear(&self) {
        self.sound.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(|| {
            self.runtime
                .spawn(sound(self.endpoint.clone(), self.home.clone(), Arc::clone(&self.shared)))
        });
    }

    /// False while it can't be reached.
    pub fn say(&self, say: Say) -> bool {
        self.desk.say(say)
    }

    /// Ask what `media` looks like: told to [`Arrives::shows`], roughly at
    /// first and then finely.
    pub fn look_at(&self, media: &MediaId) {
        let (desk, shared, media) = (Arc::clone(&self.desk), Arc::clone(&self.shared), media.clone());
        self.runtime.spawn(async move {
            for fine in [false, true] {
                let ask = Ask::Peaks {
                    media: media.clone(),
                    fine,
                };
                match desk.ask(ask).await {
                    Ok(Answer::Peaks(Some(peaks))) => shared.arrives.shows(media.clone(), Some(peaks.unpacked())),
                    _ if fine => {}
                    _ => {
                        // Home is still working it out, or away: asked again
                        // when it's next looked at.
                        tokio::time::sleep(LOOKS_AGAIN).await;
                        shared.arrives.shows(media.clone(), None);
                        return;
                    }
                }
            }
        });
    }

    /// Its projects. Takes until it answers: never on a window's thread.
    ///
    /// # Errors
    ///
    /// Why not, in words.
    pub fn projects(&self) -> Result<Vec<Offered>, String> {
        match self.runtime.block_on(self.desk.ask(Ask::Projects)) {
            Ok(Answer::Projects(projects)) => Ok(projects),
            Ok(_) => Err(home_machine::desk::Unknown.to_string()),
            Err(why) => Err(why.to_string()),
        }
    }

    /// Have it open `project`, or a copy of it: what's open there once it
    /// is. So never on a window's thread either.
    ///
    /// # Errors
    ///
    /// Why not, in words.
    pub fn open(&self, project: u64, copy: bool) -> Result<Open, String> {
        match self.runtime.block_on(self.desk.ask(Ask::Open { project, copy })) {
            Ok(Answer::Opened(open)) => Ok(open),
            Ok(_) => Err(home_machine::desk::Unknown.to_string()),
            Err(why) => Err(why.to_string()),
        }
    }

    pub fn listen(&self, listens: Listens) {
        *self.shared.listens.lock().unwrap_or_else(PoisonError::into_inner) = listens;
    }

    #[must_use]
    pub fn told(&self) -> Told {
        let mut told = *self.shared.told.lock().unwrap_or_else(PoisonError::into_inner);
        told.desk = match self.desk.way() {
            line::Way::Trying => Way::Trying,
            line::Way::Up => Way::Up,
            line::Way::NotLetIn => Way::NotLetIn,
        };
        told
    }
}

impl Drop for Journey {
    fn drop(&mut self) {
        if let Some(sound) = self.sound.lock().unwrap_or_else(PoisonError::into_inner).take() {
            sound.abort();
        }
    }
}

const LOOKS_AGAIN: Duration = Duration::from_secs(1);

impl Shared {
    fn buffer(&self, round_trip: Duration) -> Buffer {
        match *self.listens.lock().unwrap_or_else(PoisonError::into_inner) {
            Listens::Mixing => Buffer::mixing(self.rate, round_trip),
            Listens::Closely => Buffer::listening(self.rate),
        }
    }

    fn told(&self, tell: impl FnOnce(&mut Told)) {
        tell(&mut self.told.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

/// Listen for as long as it's asked for: one line after another, one speaker
/// all along, so what the last line brought is played while the next one
/// comes, and that one begins where it ended.
async fn sound(endpoint: Endpoint, home: EndpointAddr, shared: Arc<Shared>) {
    let mut playing: Option<Playing> = None;
    let mut wait = AT_FIRST;
    loop {
        let since = playing.as_ref().map_or(0, |playing| playing.next);
        let from = |round_trip| From {
            back_ms: (shared.buffer(round_trip).least as u64 * 1_000 / u64::from(shared.rate.max(1))) as u32,
            since,
        };
        match listen(&endpoint, home.clone(), Depth::default(), from).await {
            Ok((ear, mouth)) if ear.rate() != shared.rate => {
                // Nothing is resampled in secret: whoever listens is told.
                shared.told(|told| told.rate = ear.rate());
                drop((ear, mouth));
                wait = AT_MOST;
            }
            Ok((ear, mouth)) => {
                let playing = playing.get_or_insert_with(|| {
                    let buffer = shared.buffer(ear.line().map_or(Duration::ZERO, |line| line.round_trip));
                    let (feed, speaker, hearing) = speaker(ear.rate(), buffer);
                    shared.arrives.sounds(speaker, hearing.clone());
                    Playing { feed, hearing, next: 0 }
                });
                shared.told(|told| (told.rate, told.sounds) = (ear.rate(), true));
                hear(ear, mouth, playing, &shared).await;
                shared.told(|told| (told.sounds, told.direct, told.round_trip, told.delay) = (false, None, None, None));
                wait = AT_FIRST;
            }
            Err(why) => tracing::debug!(%why, "no sound from that machine yet"),
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(AT_MOST);
    }
}

const AT_FIRST: Duration = Duration::from_millis(250);
const AT_MOST: Duration = Duration::from_secs(5);

struct Playing {
    feed: sound_stream::Feed,
    hearing: Hearing,
    /// Home's frame that comes next.
    next: u64,
}

/// How often home is told what's heard, and its clock is asked for.
const TELLS: Duration = Duration::from_millis(500);

/// One line, until it ends.
async fn hear(mut ear: Ear, mut mouth: Mouth, playing: &mut Playing, shared: &Shared) {
    let mut tells = tokio::time::interval(TELLS);
    let mut asked = (0_u32, Instant::now());
    let mut buffer = None;
    loop {
        tokio::select! {
            heard = ear.next() => match heard {
                Ok(Some(away::Heard::Sound(packet))) => {
                    playing.next = packet.end();
                    playing.feed.give(packet);
                }
                Ok(Some(away::Heard::Clock { number, clock })) if number == asked.0 => {
                    let half = asked.1.elapsed() / 2;
                    let made = clock + (half.as_secs_f64() * f64::from(ear.rate())) as u64;
                    let behind = playing.hearing.moment().map(|moment| made.saturating_sub(moment.clock));
                    let delay = behind.map(|frames| Duration::from_secs_f64(frames as f64 / f64::from(ear.rate())));
                    shared.told(|told| told.delay = delay);
                }
                Ok(Some(_)) => {}
                Ok(None) => return,
                Err(why) => {
                    tracing::info!(%why, "the sound from that machine stopped: it's asked for again");
                    return;
                }
            },
            _ = tells.tick() => {
                let line = ear.line();
                shared.told(|told| {
                    told.direct = line.map(|Line { route, .. }| route == Route::Direct);
                    told.round_trip = line.map(|line| line.round_trip);
                    told.counts = playing.hearing.counts().0;
                });
                // The buffer is as long as was chosen, if that has changed.
                let chosen = *shared.listens.lock().unwrap_or_else(PoisonError::into_inner);
                if buffer.replace(chosen).is_some_and(|before| before != chosen) {
                    playing.feed.set_buffer(shared.buffer(line.map_or(Duration::ZERO, |line| line.round_trip)));
                }
                asked = (asked.0.wrapping_add(1), Instant::now());
                if mouth.ask(asked.0).await.is_err() {
                    return;
                }
                if let Some(moment) = playing.hearing.moment()
                    && mouth.heard(moment.clock).await.is_err()
                {
                    return;
                }
            }
        }
    }
}
