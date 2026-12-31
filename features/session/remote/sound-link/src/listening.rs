//! Listening for as long as somebody wants to: one line after another, one
//! player all along, so what the last line brought is played while the next
//! one comes, and that one begins where it ended.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use iroh::{Endpoint, EndpointAddr};
use n0_future::time;
use sound_stream::{
    Buffer, Counts, Depth, Moment, Packet,
    message::{From, Listener, Report},
};
use web_time::Instant;

use crate::{
    Line, Route,
    away::{self, Ear, Mouth, listen},
};

/// How long the sound waits here before it's heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Listens {
    /// As little as the line allows.
    #[default]
    Mixing,
    /// A second and a half, so nothing the line does is heard.
    Closely,
}

impl Listens {
    fn buffer(self, rate: u32, round_trip: Duration) -> Buffer {
        match self {
            Listens::Mixing => Buffer::mixing(rate, round_trip),
            Listens::Closely => Buffer::listening(rate),
        }
    }
}

/// Whoever has the loudspeakers.
pub trait Room {
    type Player: Player;

    /// What plays `rate` frames a second from now on, holding `buffer`; none
    /// when they can't, for nothing is resampled in secret.
    fn player(&self, rate: u32, buffer: Buffer) -> Option<Self::Player>;
}

/// What plays the packets, each in its turn. None of it waits.
pub trait Player {
    fn give(&mut self, packet: Packet);
    fn set_buffer(&mut self, buffer: Buffer);
    /// The last of home's frames that was heard, and what has gone wrong.
    fn heard(&self) -> (Option<Moment>, Counts);
}

/// How it goes, in numbers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Told {
    /// The sound is coming.
    pub sounds: bool,
    pub direct: Option<bool>,
    pub round_trip: Option<Duration>,
    /// From home's engine making a frame to it being heard here.
    pub delay: Option<Duration>,
    pub counts: Counts,
    /// Frames a second at home, once known.
    pub rate: u32,
    /// They can't be played here.
    pub cannot: bool,
}

/// What's chosen and told while it goes on.
#[derive(Default)]
pub struct Listening {
    listens: Mutex<Listens>,
    told: Mutex<Told>,
}

impl Listening {
    #[must_use]
    pub fn new(listens: Listens) -> Listening {
        Listening {
            listens: Mutex::new(listens),
            told: Mutex::default(),
        }
    }

    /// From now on.
    pub fn choose(&self, listens: Listens) {
        *self.listens.lock().unwrap_or_else(PoisonError::into_inner) = listens;
    }

    #[must_use]
    pub fn told(&self) -> Told {
        *self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn listens(&self) -> Listens {
        *self.listens.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, tell: impl FnOnce(&mut Told)) {
        tell(&mut self.told.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

struct Playing<P> {
    player: P,
    rate: u32,
    listens: Listens,
    /// Home's frame that comes next.
    next: u64,
}

const AT_FIRST: Duration = Duration::from_millis(250);
/// A home that isn't there takes ten seconds to be given up each time, so
/// it's hardly ever called; one that's back is heard within a second or two.
const AT_MOST: Duration = Duration::from_secs(1);
/// Until sound that can't be played here is tried again.
const CANNOT: Duration = Duration::from_secs(5);
/// How often home is told what's heard, and its clock is asked for.
const TELLS: Duration = Duration::from_millis(500);
/// Home sends all the time, its silence too: without a packet for this long
/// the sound is late. That says nothing about the line: a busy home makes
/// none for seconds and answers all the same.
const QUIET: Duration = Duration::from_millis(1_500);

/// A phone that was away for longer than this may be on another line.
const REMEMBERS: Duration = Duration::from_secs(60);

/// Listen to the machine at `home` in `room`, for as long as this is kept
/// going.
pub async fn keep<R: Room>(endpoint: Endpoint, home: EndpointAddr, room: R, listening: Arc<Listening>) {
    let mut playing: Option<Playing<R::Player>> = None;
    // What the line had needed when its player was given up, and for how long
    // that says anything of it.
    let mut needed: Option<(Listens, Duration, Instant)> = None;
    let mut wait = AT_FIRST;
    loop {
        let since = playing.as_ref().map_or(0, |playing| playing.next);
        let listens = listening.listens();
        let learned = needed
            .filter(|(before, _, at)| *before == listens && at.elapsed() < REMEMBERS)
            .map_or(Duration::ZERO, |(_, needed, _)| needed);
        let buffer = |rate: u32, round_trip| {
            let frames = learned.as_secs_f64() * f64::from(rate);
            listens.buffer(rate, round_trip).beginning_with(frames as usize)
        };
        let from = |round_trip| From {
            // Of a thousand frames a second.
            back_ms: buffer(1_000, round_trip).begins as u32,
            since,
        };
        match listen(&endpoint, home.clone(), Depth::default(), from).await {
            Ok((ear, mouth)) => {
                let rate = ear.rate();
                playing = playing.filter(|playing| playing.rate == rate).or_else(|| {
                    let buffer = buffer(rate, ear.line().map_or(Duration::ZERO, |line| line.round_trip));
                    let player = room.player(rate, buffer)?;
                    Some(Playing {
                        player,
                        rate,
                        listens,
                        next: 0,
                    })
                });
                let cannot = playing.is_none();
                listening.tell(|told| (told.rate, told.cannot, told.sounds) = (rate, cannot, !cannot));
                match &mut playing {
                    Some(current) => {
                        let fresh = hear(ear, mouth, current, &listening).await;
                        listening.tell(|told| (told.sounds, told.direct, told.round_trip, told.delay) = (false, None, None, None));
                        wait = AT_FIRST;
                        if fresh {
                            // What it learned of the line is all that's kept: the next
                            // one would only learn it again, by breaking.
                            let reserve = current.player.heard().1.buffer as f64 / f64::from(current.rate);
                            needed = Some((current.listens, Duration::from_secs_f64(reserve), Instant::now()));
                            // Discard the stream, sorter, device queue and resume cursor together.
                            playing = None;
                            continue;
                        }
                    }
                    None => {
                        drop((ear, mouth));
                        time::sleep(CANNOT).await;
                    }
                }
            }
            Err(why) => tracing::debug!(%why, "no sound from that machine yet"),
        }
        time::sleep(wait).await;
        wait = (wait * 2).min(AT_MOST);
    }
}

/// A stationary source is allowed. Only arriving frames can prove the
/// player stalled. Measure both a frozen clock and a slowly growing backlog.
#[derive(Default)]
struct Progress {
    last: Option<u64>,
    next: u64,
    still: Duration,
}

impl Progress {
    fn check(&mut self, clock: Option<u64>, next: u64, elapsed: Duration, rate: u32, listens: Listens) -> (bool, bool) {
        let moving = clock.is_some() && clock != self.last;
        let advancing = next > self.next;
        self.still = if moving || !advancing {
            Duration::ZERO
        } else {
            self.still + elapsed
        };
        self.last = clock;
        self.next = next;
        let backlog = clock.is_some_and(|heard| next.saturating_sub(heard) > u64::from(rate));
        let startup = clock.is_none() && listens == Listens::Closely;
        let stuck = self.still >= if startup { QUIET * 2 } else { QUIET };
        (moving, stuck || (listens == Listens::Mixing && backlog))
    }
}

/// True when the next line must start at the present moment.
async fn hear<P: Player>(mut ear: Ear, mut mouth: Mouth, playing: &mut Playing<P>, listening: &Listening) -> bool {
    let rate = f64::from(ear.rate());
    let mut tells = time::interval(TELLS);
    let mut asked = (0_u32, Instant::now());
    let mut buffer = Some(listening.listens());
    let mut came = Instant::now();
    let mut checked = came;
    let mut progress = Progress::default();
    let mut reports = false;
    let mut sent: Option<(Instant, u64)> = None;
    if mouth.ask(crate::REPORT_QUERY).await.is_err() {
        return false;
    }
    loop {
        tokio::select! {
            heard = ear.next() => match heard {
                Ok(Some(away::Heard::Sound(packet))) => {
                    // A suspended page or process may wake with minutes of
                    // unread stream data. Never feed those packets to the device.
                    if checked.elapsed() > QUIET && playing.next != 0 {
                        return true;
                    }
                    came = Instant::now();
                    playing.next = packet.end();
                    playing.player.give(packet);
                }
                Ok(Some(away::Heard::Clock { number: crate::REPORT_ACK, .. })) => reports = true,
                Ok(Some(away::Heard::Clock { number, clock })) if number == asked.0 => {
                    let half = asked.1.elapsed() / 2;
                    let made = clock + (half.as_secs_f64() * rate) as u64;
                    let behind = playing.player.heard().0.map(|moment| made.saturating_sub(moment.clock));
                    listening.tell(|told| told.delay = behind.map(|frames| Duration::from_secs_f64(frames as f64 / rate)));
                }
                Ok(Some(_)) => {}
                Ok(None) => return false,
                Err(why) => {
                    tracing::info!(%why, "the sound from that machine stopped: it's asked for again");
                    return came.elapsed() >= QUIET;
                }
            },
            _ = tells.tick() => {
                let line = ear.line();
                let (moment, counts) = playing.player.heard();
                let chosen = listening.listens();
                let elapsed = checked.elapsed();
                checked = Instant::now();
                let (moving, stale) = progress.check(moment.map(|m| m.clock), playing.next, elapsed, ear.rate(), chosen);
                let sounding = moving && came.elapsed() < QUIET;
                if reports && sent.is_none_or(|(at, breaks)| breaks != counts.breaks || at.elapsed() >= Duration::from_secs(5) || stale) {
                    let report = Report {
                        breaks: counts.breaks, late: counts.late, repeated: counts.repeated,
                        skipped: counts.skipped, held: counts.held, buffer: counts.buffer, sounding,
                    };
                    if mouth.say(Listener::Report(report)).await.is_err() {
                        return true;
                    }
                    sent = Some((Instant::now(), counts.breaks));
                }
                if stale || (elapsed > QUIET && playing.next != 0) {
                    tracing::info!(moving, "reopening remote sound at the current frame");
                    return true;
                }
                listening.tell(|told| {
                    told.sounds = sounding;
                    told.direct = line.map(|Line { route, .. }| route == Route::Direct);
                    told.round_trip = line.map(|line| line.round_trip);
                    told.counts = counts;
                });
                // The buffer is as long as was chosen, if that has changed.
                if buffer.replace(chosen).is_some_and(|before| before != chosen) {
                    playing.listens = chosen;
                    let round_trip = line.map_or(Duration::ZERO, |line| line.round_trip);
                    playing.player.set_buffer(chosen.buffer(ear.rate(), round_trip));
                }
                asked = (asked.0.wrapping_add(1), Instant::now());
                if mouth.ask(asked.0).await.is_err() {
                    return false;
                }
                if let Some(moment) = moment
                    && mouth.heard(moment.clock).await.is_err()
                {
                    return false;
                }
            }
        }
    }
}
