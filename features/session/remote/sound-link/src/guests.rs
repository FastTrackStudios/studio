//! Those who come by a link: strangers who may hear the mix, and that's all.
//!
//! - A link's endpoint is its own ([`crate::device::open_to_guests`]) and
//!   answers [`crate::LISTEN`] alone, so there is nothing else on it to ask for.
//! - They show a proof first ([`listen_link::Key`]), on a stream of its own.
//!   One is looked at at a time, and a wrong one holds up the next for a
//!   second, so a password isn't found by trying.
//! - What they're sent says nothing but the sound: where the song is, and how
//!   long this machine has been on, are taken out of it. What isn't theirs to
//!   hear ([`IsTheirs`]) is silence before it leaves here, and that it is, is
//!   all they're told.
//! - When the link ends ([`Guests::end`]) they're told so and gone at once.
//!   Answered anew ([`Guests::move_on`]) they're gone too, and call again.

use std::{sync::Arc, time::Duration};

use iroh::{Endpoint, endpoint::Connection};
use listen_link::Given;
use n0_future::{task::JoinSet, time};
use sound_stream::{Packet, Place};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore, watch};
use web_time::{SystemTime, UNIX_EPOCH};

use crate::{
    LinkError,
    home::{Home, Listening, Mix, NOT_LET_IN, Source},
    wire,
};

/// Closed because the link has ended.
pub(crate) const OVER: u32 = 2;
/// Closed because as many listen as may.
pub(crate) const FULL: u32 = 3;

/// How long a caller has to show their proof.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long a wrong one holds up the next.
const WRONG: Duration = Duration::from_secs(1);
/// Callers who haven't been let in yet, at a time: another is turned away.
const AT_THE_DOOR: usize = 16;
/// How long whoever listened is given to be told it's over.
const GOODBYE: Duration = Duration::from_millis(500);

/// Whether the sound from a frame of this machine's clock on is what the link
/// lets hear. Asked once that sound has been read, so what's made after the
/// answer isn't in it: it must be `false` before anything else is made.
pub type IsTheirs = Arc<dyn Fn(u64) -> bool + Send + Sync>;

/// One link's listeners. Clones are the same.
#[derive(Clone)]
pub struct Guests(Arc<Inner>);

struct Inner {
    home: Home,
    link: Given,
    door: Arc<Semaphore>,
    /// Held while a proof is looked at.
    looking: Mutex<()>,
    places: Semaphore,
    over: watch::Sender<Option<Ended>>,
}

/// Why nobody is answered any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// The link is good no more.
    Over,
    /// Somebody else answers it from now on.
    Anew,
}

impl Guests {
    /// Of `link`, at most `most` at a time, hearing what of `source` is
    /// theirs. `apart` is how far the clock they're told is from this
    /// machine's: any number, another for each link.
    #[must_use]
    pub fn new(source: Arc<dyn Source>, is_theirs: IsTheirs, link: Given, most: usize, apart: u32) -> Guests {
        let sound = Arc::new(OnlySound {
            source,
            is_theirs,
            apart: u64::from(apart),
        });
        Guests(Arc::new(Inner {
            // Whoever comes this far has shown they have the link.
            home: Home::new(sound, Arc::new(|_| true)),
            link,
            door: Arc::new(Semaphore::new(AT_THE_DOOR)),
            looking: Mutex::new(()),
            places: Semaphore::new(most),
            over: watch::Sender::new(None),
        }))
    }

    /// Everyone listening by it now.
    #[must_use]
    pub fn listeners(&self) -> Vec<Listening> {
        self.0.home.listeners()
    }

    /// The link is good no more: whoever listens is told, and nobody else is
    /// answered.
    pub fn end(&self) {
        self.0.over.send_replace(Some(Ended::Over));
    }

    /// The link is answered anew elsewhere, with another mix: whoever listens
    /// is cut off without a word, so they call again.
    pub fn move_on(&self) {
        self.0
            .over
            .send_if_modified(|over| over.is_none() && over.replace(Ended::Anew).is_none());
    }

    /// Once nobody is answered any more.
    pub async fn ended(&self) {
        let mut over = self.0.over.subscribe();
        // It can't close while this holds it.
        let _: Result<_, _> = over.wait_for(Option::is_some).await;
    }

    /// Answer whoever calls `endpoint`, the link's own, until it has ended.
    pub async fn answer(self, endpoint: Endpoint) {
        let mut over = self.0.over.subscribe();
        let mut calls = JoinSet::new();
        loop {
            let incoming = tokio::select! {
                biased;
                _ = over.wait_for(Option::is_some) => break,
                Some(_) = calls.join_next(), if !calls.is_empty() => continue,
                incoming = endpoint.accept() => incoming,
            };
            let Some(incoming) = incoming else { break };
            // Counted before anything of theirs is read.
            let Ok(at_the_door) = Arc::clone(&self.0.door).try_acquire_owned() else {
                incoming.refuse();
                continue;
            };
            let guests = self.clone();
            calls.spawn(async move {
                if let Ok(Ok(connection)) = time::timeout(PATIENCE, incoming).await {
                    guests.hear(connection, at_the_door).await;
                }
            });
        }
        // Each hears that it's over from its own task.
        let _: Result<(), _> = time::timeout(GOODBYE, async { while calls.join_next().await.is_some() {} }).await;
        endpoint.close().await;
    }

    async fn hear(&self, connection: Connection, at_the_door: OwnedSemaphorePermit) {
        let mut over = self.0.over.subscribe();
        let heard = async {
            // The one their proof comes on, and no other after it.
            connection.set_max_concurrent_uni_streams(0_u8.into());
            let shown = shown(&connection).await?;
            self.look(&connection, &shown).await?;
            let _place = self.0.places.try_acquire().map_err(|_| LinkError::Full)?;
            drop(at_the_door);
            self.0.home.answer(connection.clone()).await
        };
        let ended = tokio::select! {
            biased;
            Ok(why) = over.wait_for(Option::is_some) => match *why {
                Some(Ended::Anew) => Err(LinkError::Dropped { why: "the link is answered anew".into() }),
                _ => Err(LinkError::Over),
            },
            ended = heard => ended,
        };
        let code = match &ended {
            Err(LinkError::Over) => OVER,
            Err(LinkError::Full) => FULL,
            Err(LinkError::NotLetIn) => NOT_LET_IN,
            // Whatever they said wrong, they needn't be told what.
            _ => 0,
        };
        connection.close(code.into(), b"");
        if let Err(why) = ended {
            tracing::debug!(%why, "somebody who came by a link is gone");
        }
    }

    /// Whether `proof` is this link's. The next one's turn comes after, and
    /// later still when this was wrong, whether or not its caller waits.
    async fn look(&self, connection: &Connection, proof: &[u8; 32]) -> Result<(), LinkError> {
        let looking = self.0.looking.lock().await;
        let caller = connection.remote_id();
        let link = &self.0.link;
        // This computer may have slept past its time.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        if link.lasts(now.as_secs()).is_zero() {
            return Err(LinkError::Over);
        }
        if link.key.is_proved_by(proof, caller.as_bytes(), &link.home) {
            return Ok(());
        }
        time::sleep(WRONG).await;
        drop(looking);
        Err(LinkError::NotLetIn)
    }
}

/// The proof they show.
async fn shown(connection: &Connection) -> Result<[u8; 32], LinkError> {
    let shown = async {
        let mut showing = connection.accept_uni().await.map_err(wire::dropped)?;
        let bytes = showing.read_to_end(32).await.map_err(wire::dropped)?;
        <[u8; 32]>::try_from(bytes).map_err(|_| LinkError::NotLetIn)
    };
    time::timeout(PATIENCE, shown).await.map_err(wire::dropped)?
}

/// The mix without anything it says besides: where the song is, and since
/// when this machine's device has run.
struct OnlySound {
    source: Arc<dyn Source>,
    is_theirs: IsTheirs,
    apart: u64,
}

impl Source for OnlySound {
    fn rate(&self) -> u32 {
        self.source.rate()
    }

    fn read(&self, back: u64, since: u64) -> Box<dyn Mix> {
        Box::new(JustHeard {
            // As a listener's buffer needs, whatever they ask for.
            mix: self
                .source
                .read(back.min(u64::from(self.rate()) * MOST_BACK), since.saturating_sub(self.apart)),
            is_theirs: Arc::clone(&self.is_theirs),
            apart: self.apart,
            told: None,
        })
    }
}

/// Seconds of what has been made that a guest is given at the start, at most.
const MOST_BACK: u64 = 5;

struct JustHeard {
    mix: Box<dyn Mix>,
    is_theirs: IsTheirs,
    apart: u64,
    /// Whether it was theirs, as they were last told.
    told: Option<bool>,
}

impl Mix for JustHeard {
    fn take(&mut self, frames: usize) -> Option<Packet> {
        let mut packet = self.mix.take(frames)?;
        let is_theirs = (self.is_theirs)(packet.clock);
        if !is_theirs {
            packet.samples.fill(0.);
        }
        packet.clock += self.apart;
        packet.places.clear();
        // A player tells what it has heard from a place on. This one is
        // nowhere, and stands still while they wait for what's theirs.
        if self.told.replace(is_theirs) != Some(is_theirs) {
            packet.places.push(Place {
                clock: packet.clock,
                position: 0.,
                rate: f64::from(u8::from(is_theirs)),
            });
        }
        Some(packet)
    }
}
