//! Home's end: the mix to everyone who is let in.

use std::{
    collections::{BTreeMap, VecDeque},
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
    message::{Home as Say, Listener, Report},
};
use tokio::sync::watch;

use crate::{
    Line, LinkError, Route, line,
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
    /// Someone new listens: from `back` frames ago if they're still here, but
    /// from none before the frame `since`.
    fn read(&self, back: u64, since: u64) -> Box<dyn Mix>;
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
    pub report: Option<Report>,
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
        let Listener::Send { depth, from } = Listener::read(first)? else {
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
                report: None,
            };
            listeners.insert(connection.stable_id(), new)
        });
        let (depth, wanted) = watch::channel(depth);
        let (asked, answers) = tokio::sync::mpsc::channel(8);
        let now = Arc::new(HomeClock::default());
        let back = u64::from(from.back_ms) * u64::from(self.source.rate()) / 1_000;
        let mix = self.source.read(back, from.since);
        tokio::select! {
            ended = self.pour(connection, sending, mix, wanted, answers, &now) => ended,
            ended = self.hear(connection, receiving, depth, asked, &now) => ended,
        }
    }

    /// The mix, as it's made, and answers between.
    async fn pour(
        &self,
        connection: &Connection,
        mut sending: SendStream,
        mut mix: Box<dyn Mix>,
        depth: watch::Receiver<Depth>,
        mut asked: tokio::sync::mpsc::Receiver<u32>,
        now: &HomeClock,
    ) -> Result<(), LinkError> {
        let rate = self.source.rate();
        let frames = (rate / PACKETS) as usize;
        let mut out = Vec::new();
        Say::Opened { rate }.write(Depth::default(), &mut out);
        let mut twice = Twice::default();
        // The engine can't wake anyone from its audio thread, so its ring is
        // looked at twice a packet.
        let mut look = time::interval(Duration::from_secs(1) / PACKETS / 2);
        look.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut due = None;
        loop {
            look.tick().await;
            let depth = *depth.borrow();
            let mut missed = 0;
            let packets: Vec<Packet> = std::iter::from_fn(|| mix.take(frames)).take(MOST_AT_ONCE).collect();
            let late = if packets.len() < MOST_AT_ONCE {
                packets.len().saturating_sub(NEW)
            } else {
                MOST_AT_ONCE
            };
            for (n, packet) in packets.into_iter().enumerate() {
                now.set(packet.end(), rate);
                missed += due.map_or(0, |due| packet.clock.saturating_sub(due));
                due = Some(packet.end());
                twice.send(connection, packet, n >= late, depth, &mut out);
            }
            while let Ok(number) = asked.try_recv() {
                Say::Clock { number, clock: now.get() }.write(depth, &mut out);
            }
            twice.due(&mut out);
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
            // No progress on the reliable stream: discard its outstanding
            // data and let the next reader start at the live edge.
            time::timeout(Duration::from_millis(1500), sending.write_all(&out))
                .await
                .map_err(wire::dropped)?
                .map_err(wire::dropped)?;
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
        let mut mixing = false;
        while let Some(bytes) = receiving.next(Listener::MOST_BYTES).await? {
            let said = Listener::read(bytes)?;
            // The player can be keeping up with an already stale stream.
            // Compare real produced frames, never the extrapolated clock:
            // an idle engine has no backlog. Closely deliberately runs behind.
            if let Listener::Report(report) = said {
                mixing = (1..u64::from(self.source.rate())).contains(&report.buffer);
            }
            if let Listener::Heard { clock } = said
                && mixing
                && now.stale(clock)
            {
                return Err(wire::dropped("the stream fell behind the mix"));
            }
            match said {
                Listener::Send { depth: wanted, .. } => depth.send_replace(wanted),
                Listener::Asked { number } => {
                    // One who asks faster than they're answered isn't owed one.
                    let reply = if number == super::REPORT_QUERY { super::REPORT_ACK } else { number };
                    let _: Result<(), _> = asked.try_send(reply);
                    continue;
                }
                Listener::Report(_) | Listener::Heard { .. } => *depth.borrow(),
            };
            self.on_listeners(|listeners| {
                let Some(listener) = listeners.get_mut(&connection.stable_id()) else {
                    return;
                };
                listener.depth = *depth.borrow();
                if let Listener::Report(report) = said {
                    use telemetry::metric;
                    let last = listener.report.replace(report).unwrap_or_default();
                    tracing::info!(
                        { metric::REMOTE_BREAKS } = report.breaks.saturating_sub(last.breaks),
                        { metric::REMOTE_LATE_FRAMES } = report.late.saturating_sub(last.late),
                        { metric::REMOTE_REPEATED_FRAMES } = report.repeated.saturating_sub(last.repeated),
                        skipped_frames = report.skipped,
                        held_frames = report.held,
                        buffer_frames = report.buffer,
                        sounding = report.sounding,
                        end = "home",
                        "listener playout"
                    );
                }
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

/// Sends sound twice where that helps: straight from machine to machine, a
/// packet goes at once on its own, where it may be lost, and [`LATER`] in the
/// stream, where it can't be. The two aren't lost together, and a lost one
/// costs that long and not a round trip. A relay's line loses nothing on the
/// way, so there it goes once, at once.
#[derive(Default)]
struct Twice {
    /// Written, and when they go into the stream.
    later: VecDeque<(Instant, Vec<u8>)>,
}

impl Twice {
    fn send(&mut self, connection: &Connection, packet: Packet, new: bool, depth: Depth, out: &mut Vec<u8>) {
        let direct = new && line(connection).is_some_and(|line| line.route == Route::Direct);
        let most = connection.max_datagram_size().filter(|_| direct);
        let Some(most) = most else {
            // Behind what still waits, never past it.
            let mut bytes = Vec::new();
            Say::Sound(packet).write(depth, &mut bytes);
            if self.later.is_empty() {
                out.append(&mut bytes);
            } else {
                self.later.push_back((Instant::now(), bytes));
            }
            return;
        };
        let mut bytes = Vec::new();
        Say::Sound(packet.clone()).write(depth, &mut bytes);
        let halves = bytes.len() > most + wire::LENGTH && packet.frames() > 1;
        let pieces = if halves {
            let half = packet.frames() / 2;
            let (first, second) = packet.split(half);
            [Some(first), Some(second)]
        } else {
            [Some(packet), None]
        };
        let at = Instant::now() + LATER;
        for piece in pieces.into_iter().flatten() {
            if halves {
                bytes = Vec::new();
                Say::Sound(piece).write(depth, &mut bytes);
            }
            // One that doesn't go this way comes by the other.
            if bytes.len() <= most + wire::LENGTH {
                let _: Result<(), _> = connection.send_datagram(bytes[wire::LENGTH..].to_vec().into());
            }
            self.later.push_back((at, std::mem::take(&mut bytes)));
        }
    }

    /// Those whose time it is, onto the end of `out`.
    fn due(&mut self, out: &mut Vec<u8>) {
        let now = Instant::now();
        while let Some((_, bytes)) = self.later.pop_front_if(|(at, _)| *at <= now) {
            out.extend(bytes);
        }
    }
}

/// How long after a packet its second copy goes: two packets.
const LATER: Duration = Duration::from_millis(10);
/// How long a caller has to say what they want.
const PATIENCE: Duration = Duration::from_secs(10);
/// Packets written in one go before looking at anything else.
const MOST_AT_ONCE: usize = 64;
/// Of those taken at once, the last so many are sent twice: the rest were
/// made a while ago (a listener's start) and gain nothing by it.
const NEW: usize = 4;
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

    fn stale(&self, heard: u64) -> bool {
        let last = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        last.is_some_and(|(clock, rate, _)| clock.saturating_sub(heard) > u64::from(rate) * 3 / 2)
    }

    fn get(&self) -> u64 {
        let last = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        last.map_or(0, |(clock, rate, at)| {
            // Interpolate only to the next packet. If the engine stops,
            // wall time since the last frame is not listener latency.
            let frames = (at.elapsed().as_secs_f64() * f64::from(rate)) as u64;
            clock.saturating_add(frames.min(u64::from(rate / PACKETS)))
        })
    }
}

#[test]
fn stale_sound_is_measured_only_in_frames_home_actually_made() {
    let now = HomeClock::default();
    assert!(!now.stale(0));
    now.set(96_000, 48_000);
    assert!(!now.stale(24_000));
    assert!(now.stale(23_999));
    assert!(!now.stale(96_000));
}
