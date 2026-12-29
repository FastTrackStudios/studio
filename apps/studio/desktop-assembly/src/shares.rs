//! Links that let whoever has one hear a song's finished mix, or all this
//! machine plays, and nothing else (`listen-link` says what one is,
//! `sound-link`'s `guests` who is let in by it).
//!
//! A song's link is silent while another song is open (`front`).
//!
//! Each has an endpoint of its own, apart from the one a person's other
//! machines know (`remote`): none of those is told of, nor this machine's own
//! key. It's found through our relay alone: whoever calls is told no address of
//! this machine's. Nothing listens until a person makes a link here; one that's still
//! good is answered again once the app has a mix to give ([`Shares::offer`]).

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use iroh::SecretKey;
use listen_link::{Fresh, Given, Hears, LinkRefused, Links, MOST_LISTENERS, Wanted};
use sound_link::{
    device::{self, OUR_RELAY, Reach},
    guests::{Guests, IsTheirs},
};
use tokio::runtime::Runtime;

use self::front::Front;
pub use self::front::{SongHeard, Stage};
use crate::remote::Tap;

mod front;

/// The page a link opens in a browser.
pub const PAGE: &str = "https://session.fasttrackstudio.app/listen";

/// This machine's links. Clone it to share it.
#[derive(Clone)]
pub struct Shares(Arc<Inner>);

struct Inner {
    folder: PathBuf,
    reach: Reach,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    links: Links,
    offer: Option<Offered>,
    /// What the links are answered on: made for the first.
    runtime: Option<Arc<Runtime>>,
    answered: BTreeMap<u32, Answered>,
    problem: Option<String>,
}

/// What this machine has to hear.
pub struct Offer {
    /// All that leaves it.
    pub everything: live_tap::Outgoing,
    /// The open song's own mix, without what's played beside it.
    pub song: live_tap::Outgoing,
    /// Frames a second of both.
    pub rate: u32,
    /// Which song that is.
    pub stage: Arc<dyn Stage>,
}

#[derive(Clone)]
struct Offered {
    everything: live_tap::Outgoing,
    song: live_tap::Outgoing,
    rate: u32,
    front: Arc<Front>,
}

struct Answered {
    guests: Guests,
    /// Keeps the tap open, so whoever starts to listen has the last moments.
    _tap: live_tap::OutgoingReader,
}

/// A link, as a screen shows it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Shared {
    pub number: u32,
    pub label: String,
    /// To be sent to someone: whoever has it can listen. Not told to an agent
    /// that asks how the settings are, whose words are kept.
    #[serde(skip_serializing)]
    pub address: String,
    pub asks_password: bool,
    /// The one song it lets hear, by its name; none: all this machine plays.
    pub song: Option<String>,
    /// When it ends, in seconds since 1970.
    pub until: u64,
    /// How many hear it now.
    pub listening: usize,
}

impl Shares {
    /// Those `folder` has from before. Nothing is opened yet.
    #[must_use]
    pub fn new(folder: PathBuf) -> Shares {
        Shares::reached(
            folder,
            // A direct line would tell strangers where this machine is, those
            // too who don't know the password.
            Reach::Relayed {
                relays: vec![OUR_RELAY.into()],
            },
        )
    }

    fn reached(folder: PathBuf, reach: Reach) -> Shares {
        let (links, problem) = match read(&folder.join(LINKS)) {
            Ok(links) => (links, None),
            // Nobody is let in by it.
            Err(why) => (Links::default(), Some(format!("the listen links can't be read: {why}"))),
        };
        Shares(Arc::new(Inner {
            folder,
            reach,
            now: Mutex::new(Now {
                links,
                problem,
                ..Now::default()
            }),
        }))
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The links that are still good, the newest last, and what's wrong.
    #[must_use]
    pub fn all(&self) -> (Vec<Shared>, Option<String>) {
        let at = seconds();
        let now = self.now();
        let shown = |given: &Given| Shared {
            number: given.number,
            label: given.label.clone(),
            address: given.invitation().address(PAGE),
            asks_password: given.asks_password,
            song: match &given.hears {
                Hears::Song { name, .. } => Some(name.clone()),
                Hears::Everything => None,
            },
            until: given.until,
            listening: now.answered.get(&given.number).map_or(0, |one| one.guests.listeners().len()),
        };
        let links = now.links.iter().filter(|given| given.until > at).map(shown).collect();
        (links, now.problem.clone())
    }

    /// How many hear this machine's mix by a link now.
    #[must_use]
    pub fn listening(&self) -> usize {
        self.now().answered.values().map(|one| one.guests.listeners().len()).sum()
    }

    /// What there is to hear, in place of what there was: links that are
    /// still good are answered from now on.
    pub fn offer(&self, offer: Offer) {
        let Offer {
            everything,
            song,
            rate,
            stage,
        } = offer;
        let front = Arc::new(Front::new(stage, song.clone(), rate));
        let again: Vec<Given> = {
            let mut now = self.now();
            now.offer = Some(Offered {
                everything,
                song,
                rate,
                front,
            });
            std::mem::take(&mut now.answered).into_values().for_each(|one| one.guests.move_on());
            let at = seconds();
            now.links.iter().filter(|given| given.until > at).cloned().collect()
        };
        for given in again {
            if let Err(why) = self.answer(given) {
                tracing::warn!(%why, "a listen link from before isn't answered");
                self.now().problem = Some(why);
            }
        }
    }

    /// A new link: its address.
    ///
    /// # Errors
    ///
    /// Why there's none, in words.
    pub fn give(&self, wanted: &Wanted) -> Result<String, String> {
        let mut random = [0; 48];
        getrandom::fill(&mut random).map_err(|why| why.to_string())?;
        let (endpoint, secret) = random.split_at(32);
        let endpoint: [u8; 32] = endpoint.try_into().expect("thirty-two of them");
        let fresh = Fresh {
            endpoint,
            home: *SecretKey::from_bytes(&endpoint).public().as_bytes(),
            secret: secret.try_into().expect("sixteen of them"),
        };
        let given = self.change(|links| links.give(wanted, fresh, seconds()).cloned())?;
        if let Err(why) = self.answer(given.clone()) {
            // One nobody answers is no link.
            self.change(|links| links.end(given.number))?;
            return Err(why);
        }
        Ok(given.invitation().address(PAGE))
    }

    /// Whoever listens by the link `number` is cut off, and nobody comes in
    /// by it any more.
    ///
    /// # Errors
    ///
    /// It has ended already, or that couldn't be kept: whoever listens is cut
    /// off all the same, but it's answered again when the app next starts or
    /// its sound changes.
    pub fn end(&self, number: u32) -> Result<(), String> {
        // Forgotten first: it isn't answered anew meanwhile.
        let forgotten = self.change(|links| links.end(number));
        if let Some(answered) = self.now().answered.remove(&number) {
            answered.guests.end();
        }
        forgotten
    }

    /// Change what's given out, on the disk first.
    fn change<T>(&self, change: impl FnOnce(&mut Links) -> Result<T, LinkRefused>) -> Result<T, String> {
        let mut now = self.now();
        let mut links = now.links.clone();
        let changed = change(&mut links).map_err(|why| why.to_string())?;
        crate::remote::write(&self.0.folder.join(LINKS), &links).map_err(|why| format!("the listen links couldn't be kept: {why}"))?;
        (now.links, now.problem) = (links, None);
        Ok(changed)
    }

    /// Let in whoever comes by `given`, until its time is up.
    fn answer(&self, given: Given) -> Result<(), String> {
        let mut now = self.now();
        if now.links.get(given.number).is_none() {
            // Ended meanwhile.
            return Ok(());
        }
        let offered = now.offer.clone().ok_or("this app has no sound to share")?;
        let runtime = match &now.runtime {
            Some(runtime) => Arc::clone(runtime),
            None => {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .thread_name("listen links")
                    .enable_all()
                    .build()
                    .map_err(|why| why.to_string())?;
                Arc::clone(now.runtime.insert(Arc::new(runtime)))
            }
        };
        let mut apart = [0; 4];
        getrandom::fill(&mut apart).map_err(|why| why.to_string())?;
        let (number, until, key) = (given.number, given.until, SecretKey::from_bytes(&given.endpoint));
        let (mix, is_theirs): (_, IsTheirs) = match &given.hears {
            Hears::Everything => (offered.everything, Arc::new(|_| true)),
            Hears::Song { folder, .. } => {
                let (front, folder) = (Arc::clone(&offered.front), folder.clone());
                if front.begins() {
                    runtime.spawn(front::keep_looking(Arc::downgrade(&front)));
                }
                (offered.song, Arc::new(move |clock| front.is_in(&folder, clock)))
            }
        };
        let _tap = mix.read();
        let source = Arc::new(Tap { mix, rate: offered.rate });
        let guests = Guests::new(source, is_theirs, given, MOST_LISTENERS, u32::from_le_bytes(apart));
        now.answered.insert(
            number,
            Answered {
                guests: guests.clone(),
                _tap,
            },
        );
        drop(now);
        let shares = self.clone();
        runtime.spawn(async move {
            let mut failed = false;
            let endpoint = loop {
                match device::open_to_guests(key.clone(), &shares.0.reach).await {
                    Ok(endpoint) => {
                        if std::mem::take(&mut failed) {
                            shares.now().problem = None;
                        }
                        break endpoint;
                    }
                    Err(why) => {
                        tracing::warn!(%why, "nobody can come in by a listen link: tried again");
                        failed = true;
                        shares.now().problem = Some(format!("a listen link can't be reached yet: {why}"));
                    }
                }
                if seconds() >= until {
                    return shares.is_up(number);
                }
                let again = Duration::from_secs(LOOKS);
                if tokio::time::timeout(again, guests.ended()).await.is_ok() {
                    return;
                }
            };
            let answering = tokio::spawn(guests.clone().answer(endpoint));
            shares.goes_out(number, &guests, until, answering).await;
        });
        tracing::info!(number, "a link lets whoever has it hear this machine");
        Ok(())
    }

    /// The link `number` ends as its time is up, unless a person ends it
    /// before.
    async fn goes_out(&self, number: u32, guests: &Guests, until: u64, answering: tokio::task::JoinHandle<()>) {
        let mut answering = answering;
        // Not one long sleep: a computer that slept meanwhile looks at the clock again.
        while let left @ 1.. = until.saturating_sub(seconds()) {
            let looks = Duration::from_secs(left.min(LOOKS));
            if tokio::time::timeout(looks, &mut answering).await.is_ok() {
                return;
            }
        }
        guests.end();
        let _: Result<(), _> = answering.await;
        self.is_up(number);
    }

    /// The time of the link `number` is up: it's forgotten.
    fn is_up(&self, number: u32) {
        self.now().answered.remove(&number);
        if let Err(why) = self.change(|links| {
            links.tidy(seconds());
            Ok(())
        }) {
            tracing::warn!(%why, "a listen link whose time is up is still written down");
        }
    }
}

/// How often it's looked whether a link's time is up, in seconds.
const LOOKS: u64 = 30;
const LINKS: &str = "listen-links.json";

/// What a link for the song in `folder`, called `name`, lets hear.
#[must_use]
pub fn only(folder: &Path, name: String) -> Hears {
    Hears::Song {
        folder: front::whole(folder),
        name,
    }
}

/// Since 1970.
fn seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn read(file: &Path) -> io::Result<Links> {
    match std::fs::read(file) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(Links::default()),
        Err(why) => Err(why),
    }
}

#[cfg(test)]
mod tests;
