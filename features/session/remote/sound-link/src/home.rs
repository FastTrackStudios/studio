//! Home's end: the mix to everyone who is let in.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream, SendStream},
};
use n0_future::time::{self, Instant, MissedTickBehavior};
use sound_stream::{
    Depth, Packet,
    message::{Home as Say, Listener},
};
use tokio::sync::watch;

use crate::{
    Line, LinkError, line,
    wire::{self, Messages},
};

/// One listener's own reading of the mix, from now on.
pub trait Mix: Send + 'static {
    /// The next `frames` frames, or none while there aren't that many yet.
    /// Never waits.
    fn take(&mut self, frames: usize) -> Option<Packet>;
}

/// Where the mix comes from.
pub trait Source: Send + Sync + 'static {
    /// Frames a second.
    fn rate(&self) -> u32;
    /// Someone new listens.
    fn read(&self) -> Box<dyn Mix>;
}

/// Who is let in, by the key their connection proved.
pub type Door = Arc<dyn Fn(EndpointId) -> bool + Send + Sync>;

/// A listener, as home sees them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listening {
    pub who: EndpointId,
    pub line: Option<Line>,
    pub depth: Depth,
    /// From the engine handing a frame over here to that frame leaving the
    /// listener's speakers, by home's clock alone: none until they've said
    /// what they hear.
    pub delay: Option<Duration>,
    /// Frames they were too slow for.
    pub missed: u64,
    /// Bytes of sound sent.
    pub sent: u64,
}

/// Packets a second: 5 ms each.
const PACKETS: u32 = 200;

/// The machine the sound comes from.
#[derive(Clone)]
pub struct Home {
    source: Arc<dyn Source>,
    door: Door,
    listeners: Arc<Mutex<BTreeMap<usize, Listening>>>,
}

impl Home {
    #[must_use]
    pub fn new(source: Arc<dyn Source>, door: Door) -> Home {
        Home {
            source,
            door,
            listeners: Arc::default(),
        }
    }

    /// Everyone listening now.
    #[must_use]
    pub fn listeners(&self) -> Vec<Listening> {
        self.on_listeners(|listeners| listeners.values().copied().collect())
    }

    fn on_listeners<T>(&self, with: impl FnOnce(&mut BTreeMap<usize, Listening>) -> T) -> T {
        with(&mut self.listeners.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Send the mix down `connection`, which asked for [`crate::SOUND`],
    /// until either end is done with it.
    ///
    /// # Errors
    ///
    /// [`LinkError::NotLetIn`] when the door is closed to them, else why it ended.
    pub async fn answer(&self, connection: Connection) -> Result<(), LinkError> {
        if !(self.door)(connection.remote_id()) {
            connection.close(NOT_LET_IN.into(), b"not let in");
            return Err(LinkError::NotLetIn);
        }
        let ended = self.send(&connection).await;
        self.on_listeners(|listeners| listeners.remove(&connection.stable_id()));
        // Whatever they said wrong, they needn't be told what.
        connection.close(DONE.into(), b"");
        ended
    }

    async fn send(&self, connection: &Connection) -> Result<(), LinkError> {
        // They must say what they want at once: nobody holds a place open.
        let (sending, receiving) = time::timeout(PATIENCE, connection.accept_bi())
            .await
            .map_err(wire::dropped)?
            .map_err(wire::dropped)?;
        let mut receiving = Messages::new(receiving);
        let first = time::timeout(PATIENCE, receiving.next(Listener::MOST_BYTES)).await;
        let first = first.map_err(wire::dropped)??.ok_or_else(|| wire::dropped("they left"))?;
        let Listener::Send { depth } = Listener::read(first)? else {
            return Err(sound_stream::StreamError::Garbled.into());
        };
        let who = connection.remote_id();
        self.on_listeners(|listeners| {
            let new = Listening {
                who,
                line: line(connection),
                depth,
                delay: None,
                missed: 0,
                sent: 0,
            };
            listeners.insert(connection.stable_id(), new)
        });
        let (depth, wanted) = watch::channel(depth);
        let (asked, answers) = tokio::sync::mpsc::channel(8);
        let now = Arc::new(HomeClock::default());
        tokio::select! {
            ended = self.pour(connection, sending, wanted, answers, &now) => ended,
            ended = self.hear(connection, receiving, depth, asked, &now) => ended,
        }
    }

    /// The mix, as it's made, and answers between.
    async fn pour(
        &self,
        connection: &Connection,
        mut sending: SendStream,
        depth: watch::Receiver<Depth>,
        mut asked: tokio::sync::mpsc::Receiver<u32>,
        now: &HomeClock,
    ) -> Result<(), LinkError> {
        let rate = self.source.rate();
        let frames = (rate / PACKETS) as usize;
        let mut mix = self.source.read();
        let mut out = Vec::new();
        Say::Opened { rate }.write(Depth::default(), &mut out);
        // The engine can't wake anyone from its audio thread, so its ring is
        // looked at twice a packet.
        let mut look = time::interval(Duration::from_secs(1) / PACKETS / 2);
        look.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut due = None;
        loop {
            look.tick().await;
            let depth = *depth.borrow();
            let mut missed = 0;
            while let Some(packet) = mix.take(frames) {
                now.set(packet.end(), rate);
                missed += due.map_or(0, |due| packet.clock.saturating_sub(due));
                due = Some(packet.end());
                Say::Sound(packet).write(depth, &mut out);
                if out.len() > MOST_AT_ONCE {
                    break;
                }
            }
            while let Ok(number) = asked.try_recv() {
                Say::Clock { number, clock: now.get() }.write(depth, &mut out);
            }
            if out.is_empty() {
                continue;
            }
            self.on_listeners(|listeners| {
                if let Some(listener) = listeners.get_mut(&connection.stable_id()) {
                    listener.sent += out.len() as u64;
                    listener.missed += missed;
                    listener.line = line(connection);
                }
            });
            sending.write_all(&out).await.map_err(wire::dropped)?;
            out.clear();
        }
    }

    /// What the listener says, until they stop.
    async fn hear(
        &self,
        connection: &Connection,
        mut receiving: Messages<RecvStream>,
        depth: watch::Sender<Depth>,
        asked: tokio::sync::mpsc::Sender<u32>,
        now: &HomeClock,
    ) -> Result<(), LinkError> {
        while let Some(bytes) = receiving.next(Listener::MOST_BYTES).await? {
            let said = Listener::read(bytes)?;
            match said {
                Listener::Send { depth: wanted } => depth.send_replace(wanted),
                Listener::Asked { number } => {
                    // One who asks faster than they're answered isn't owed one.
                    let _: Result<(), _> = asked.try_send(number);
                    continue;
                }
                Listener::Heard { .. } => *depth.borrow(),
            };
            self.on_listeners(|listeners| {
                let Some(listener) = listeners.get_mut(&connection.stable_id()) else {
                    return;
                };
                listener.depth = *depth.borrow();
                if let Listener::Heard { clock } = said {
                    // They said so half a round trip ago.
                    let back = line(connection).map_or(Duration::ZERO, |line| line.round_trip / 2);
                    let behind = now.get().saturating_sub(clock) as f64 / f64::from(self.source.rate());
                    listener.delay = Some(Duration::from_secs_f64(behind).saturating_sub(back));
                }
            });
        }
        Ok(())
    }
}

/// How long a caller has to say what they want.
const PATIENCE: Duration = Duration::from_secs(10);
/// Written in one go before looking at anything else.
const MOST_AT_ONCE: usize = 64 * 1024;
/// Closed because the door is.
pub(crate) const NOT_LET_IN: u32 = 1;
const DONE: u32 = 0;

/// Home's device clock between two packets: the last frame made, and the
/// time since.
#[derive(Default)]
struct HomeClock(Mutex<Option<(u64, u32, Instant)>>);

impl HomeClock {
    fn set(&self, clock: u64, rate: u32) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((clock, rate, Instant::now()));
    }

    fn get(&self) -> u64 {
        let last = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        last.map_or(0, |(clock, rate, at)| clock + (at.elapsed().as_secs_f64() * f64::from(rate)) as u64)
    }
}
