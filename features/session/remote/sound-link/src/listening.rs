//! Listening for as long as somebody wants to: one line after another, one
//! player all along, so what the last line brought is played while the next
//! one comes, and that one begins where it ended.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use iroh::Endpoint;
use n0_future::time;
use sound_stream::{Buffer, Counts, Depth, Moment, Packet, message::From};
use web_time::Instant;

use crate::{
    Line, LinkError, Route,
    away::{self, Called, Ear, Mouth, listen},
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
    /// Home's song stands still in what's heard now. By a link: what the
    /// link lets hear isn't open there, and this is silence.
    pub is_still: bool,
    /// Why whoever answers won't have this listener, till it does.
    pub refused: Option<Refused>,
}

/// The answer was no.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not a device it knows; by a link: the wrong password.
    NotLetIn,
    /// The link has ended.
    Over,
    /// As many listen by this link as can.
    Full,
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

    /// Nobody listens any more: nothing of how it went is told.
    pub fn forget(&self) {
        self.tell(|told| *told = Told::default());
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

    /// Told, if `why` is a refusal. Whether it's for good, by a link.
    fn refused(&self, why: &LinkError) -> bool {
        let refused = match why {
            LinkError::NotLetIn => Some(Refused::NotLetIn),
            LinkError::Over => Some(Refused::Over),
            LinkError::Full => Some(Refused::Full),
            _ => None,
        };
        self.tell(|told| told.refused = refused);
        matches!(refused, Some(Refused::NotLetIn | Refused::Over))
    }

    fn tell(&self, tell: impl FnOnce(&mut Told)) {
        tell(&mut self.told.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

struct Playing<P> {
    player: P,
    rate: u32,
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

/// Listen to the machine at `home` in `room`, for as long as this is kept
/// going. By a link that has ended or a wrong password it ends by itself, for
/// asking again changes nothing: [`Told::refused`] says why.
pub async fn keep<R: Room>(endpoint: Endpoint, home: impl Into<Called>, room: R, listening: Arc<Listening>) {
    let home = home.into();
    let mut playing: Option<Playing<R::Player>> = None;
    let mut wait = AT_FIRST;
    loop {
        let since = playing.as_ref().map_or(0, |playing| playing.next);
        let listens = listening.listens();
        let from = |round_trip| From {
            // Of a thousand frames a second.
            back_ms: listens.buffer(1_000, round_trip).least as u32,
            since,
        };
        match listen(&endpoint, home.clone(), Depth::default(), from).await {
            Ok((ear, mouth)) => {
                let rate = ear.rate();
                playing = playing.filter(|playing| playing.rate == rate).or_else(|| {
                    let buffer = listens.buffer(rate, ear.line().map_or(Duration::ZERO, |line| line.round_trip));
                    let player = room.player(rate, buffer)?;
                    Some(Playing { player, rate, next: 0 })
                });
                let cannot = playing.is_none();
                listening.tell(|told| (told.rate, told.cannot, told.sounds, told.refused) = (rate, cannot, !cannot, None));
                match &mut playing {
                    Some(playing) => {
                        let why = hear(ear, mouth, playing, &listening).await;
                        listening.tell(|told| (told.sounds, told.direct, told.round_trip, told.delay) = (false, None, None, None));
                        if home.is_a_link() && why.is_some_and(|why| listening.refused(&why)) {
                            return;
                        }
                        wait = AT_FIRST;
                    }
                    None => {
                        drop((ear, mouth));
                        time::sleep(CANNOT).await;
                    }
                }
            }
            Err(why) => {
                tracing::debug!(%why, "no sound from that machine yet");
                if listening.refused(&why) && home.is_a_link() {
                    return;
                }
            }
        }
        time::sleep(wait).await;
        wait = (wait * 2).min(AT_MOST);
    }
}

/// One line, until it ends: why, if home didn't simply finish.
async fn hear<P: Player>(mut ear: Ear, mut mouth: Mouth, playing: &mut Playing<P>, listening: &Listening) -> Option<LinkError> {
    let rate = f64::from(ear.rate());
    let mut tells = time::interval(TELLS);
    let mut asked = (0_u32, Instant::now());
    let mut buffer = None;
    let mut came = Instant::now();
    loop {
        tokio::select! {
            heard = ear.next() => match heard {
                Ok(Some(away::Heard::Sound(packet))) => {
                    came = Instant::now();
                    playing.next = packet.end();
                    playing.player.give(packet);
                }
                Ok(Some(away::Heard::Clock { number, clock })) if number == asked.0 => {
                    let half = asked.1.elapsed() / 2;
                    let made = clock + (half.as_secs_f64() * rate) as u64;
                    let behind = playing.player.heard().0.map(|moment| made.saturating_sub(moment.clock));
                    listening.tell(|told| told.delay = behind.map(|frames| Duration::from_secs_f64(frames as f64 / rate)));
                }
                Ok(Some(_)) => {}
                Ok(None) => return None,
                Err(why) => {
                    tracing::info!(%why, "the sound from that machine stopped: it's asked for again");
                    return Some(why);
                }
            },
            _ = tells.tick() => {
                let line = ear.line();
                let (moment, counts) = playing.player.heard();
                listening.tell(|told| {
                    told.sounds = came.elapsed() < QUIET;
                    told.direct = line.map(|Line { route, .. }| route == Route::Direct);
                    told.round_trip = line.map(|line| line.round_trip);
                    told.counts = counts;
                    told.is_still = moment.is_some_and(|moment| moment.rate == 0.);
                });
                // The buffer is as long as was chosen, if that has changed.
                let chosen = listening.listens();
                if buffer.replace(chosen).is_some_and(|before| before != chosen) {
                    let round_trip = line.map_or(Duration::ZERO, |line| line.round_trip);
                    playing.player.set_buffer(chosen.buffer(ear.rate(), round_trip));
                }
                asked = (asked.0.wrapping_add(1), Instant::now());
                if let Err(why) = mouth.ask(asked.0).await {
                    return Some(why);
                }
                if let Some(moment) = moment
                    && let Err(why) = mouth.heard(moment.clock).await
                {
                    return Some(why);
                }
            }
        }
    }
}
