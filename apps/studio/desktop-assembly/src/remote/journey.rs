//! Sitting here at a song on another machine: the desk, the way into its
//! session, and its sound. Each comes back by itself when it drops.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use home_link::desk::{self as line, Desk, Heard};
use home_machine::{
    desk::{Answer, Ask, News, Offered, Open, Say},
    effects::{Question, Reading},
};
use iroh::{Endpoint, EndpointAddr, EndpointId};
use iroh_carrier::{Traffic, Tunnels};
use media::{MediaId, MediaPeaks};
use sound_link::listening::{self, Listening};
use sound_stream::{Buffer, Counts, Feed, Hearing, Moment, Packet, Speaker, speaker_at};
use tokio::{runtime::Runtime, task::JoinHandle};

use super::Remote;

/// How long the sound waits here before it's heard.
pub type Listens = sound_link::listening::Listens;

/// What comes, to whoever has the engine here. None of it waits long.
pub trait Arrives: Send + Sync + 'static {
    /// The desk's line is new.
    fn back(&self);
    fn news(&self, news: News);
    /// Home said something this Session is too old to know.
    fn unknown(&self);
    /// The sound comes from this from now on.
    fn sounds(&self, speaker: Speaker, hearing: Hearing);
    /// What a recording asked for looks like; none when home can't say yet.
    fn shows(&self, media: MediaId, peaks: Option<MediaPeaks>);
    /// What the effects asked about in question `number` show; none when home
    /// doesn't say.
    fn shows_effects(&self, number: u64, reading: Option<Reading>);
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
    pub sound: listening::Told,
}

/// This device's loudspeakers: sound at any other rate is converted to theirs,
/// and the window says so.
struct Room {
    arrives: Arc<dyn Arrives>,
    rate: u32,
}

struct Player {
    feed: Feed,
    hearing: Hearing,
}

impl listening::Room for Room {
    type Player = Player;

    fn player(&self, rate: u32, buffer: Buffer) -> Option<Player> {
        let (feed, speaker, hearing) = speaker_at(rate, self.rate, buffer);
        self.arrives.sounds(speaker, hearing.clone());
        Some(Player { feed, hearing })
    }
}

impl listening::Player for Player {
    fn give(&mut self, packet: Packet) {
        self.feed.give(packet);
    }

    fn set_buffer(&mut self, buffer: Buffer) {
        self.feed.set_buffer(buffer);
    }

    fn heard(&self) -> (Option<Moment>, Counts) {
        (self.hearing.moment(), self.hearing.counts().0)
    }
}

/// Dropping it is leaving.
pub struct Journey {
    runtime: Arc<Runtime>,
    desk: Arc<Desk>,
    tunnels: Tunnels,
    arrives: Arc<dyn Arrives>,
    listening: Arc<Listening>,
    rate: u32,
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
                Heard::Unknown => arrives.unknown(),
                Heard::Down => {}
            })
        };
        let journey = Journey {
            desk: Arc::new(Desk::open(endpoint.clone(), home.clone(), self.0.name.clone(), hear)),
            tunnels: Tunnels::new(endpoint.clone(), home.clone(), Traffic::default()),
            endpoint,
            home,
            sound: Mutex::default(),
            arrives,
            listening: Arc::new(Listening::new(listens)),
            rate,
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
            let room = Room {
                arrives: Arc::clone(&self.arrives),
                rate: self.rate,
            };
            let hears = listening::keep(self.endpoint.clone(), self.home.clone(), room, Arc::clone(&self.listening));
            self.runtime.spawn(hears)
        });
    }

    /// False while it can't be reached.
    pub fn say(&self, say: Say) -> bool {
        self.desk.say(say)
    }

    /// Start a review on the home computer or poll the caller's job.
    pub fn review(&self, project: u64, title: Option<String>, consent: Option<String>) -> bool {
        self.say(Say::Review { project, title, consent })
    }

    /// Ask what `media` looks like: told to [`Arrives::shows`], roughly at
    /// first and then finely.
    pub fn look_at(&self, media: &MediaId) {
        let (desk, arrives, media) = (Arc::clone(&self.desk), Arc::clone(&self.arrives), media.clone());
        self.runtime.spawn(async move {
            for fine in [false, true] {
                let ask = Ask::Peaks {
                    media: media.clone(),
                    fine,
                };
                match desk.ask(ask).await {
                    Ok(Answer::Peaks(Some(peaks))) => arrives.shows(media.clone(), Some(peaks.unpacked())),
                    _ if fine => {}
                    _ => {
                        // Home is still working it out, or away: asked again
                        // when it's next looked at.
                        tokio::time::sleep(LOOKS_AGAIN).await;
                        arrives.shows(media.clone(), None);
                        return;
                    }
                }
            }
        });
    }

    /// Ask what effects show: told to [`Arrives::shows_effects`].
    pub fn look_into(&self, Question { number, slots }: Question) {
        let (desk, arrives) = (Arc::clone(&self.desk), Arc::clone(&self.arrives));
        self.runtime.spawn(async move {
            let reading = match desk.ask(Ask::Effects { slots }).await {
                Ok(Answer::Effects(reading)) => Some(reading),
                _ => None,
            };
            arrives.shows_effects(number, reading);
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
        self.opened(Ask::Open { project, copy })
    }

    /// Have it make a new song, called `name` if that says anything, and
    /// open it.
    ///
    /// # Errors
    ///
    /// Why not, in words.
    pub fn new_song(&self, name: String, bpm: Option<f64>) -> Result<Open, String> {
        self.opened(Ask::New { name, bpm })
    }

    fn opened(&self, ask: Ask) -> Result<Open, String> {
        match self.runtime.block_on(self.desk.ask(ask)) {
            Ok(Answer::Opened(open)) => Ok(open),
            Ok(_) => Err(home_machine::desk::Unknown.to_string()),
            Err(why) => Err(why.to_string()),
        }
    }

    pub fn listen(&self, listens: Listens) {
        self.listening.choose(listens);
    }

    #[must_use]
    pub fn told(&self) -> Told {
        let desk = match self.desk.way() {
            line::Way::Trying => Way::Trying,
            line::Way::Up => Way::Up,
            line::Way::NotLetIn => Way::NotLetIn,
        };
        Told {
            desk,
            sound: self.listening.told(),
        }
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
