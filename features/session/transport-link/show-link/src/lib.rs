//! The coordinator's position to the domain apps (`docs/apps.md`: Session
//! coordinates; Ignition and Signal play their own timelines locked to it).
//!
//! - [`ShowHost`]: the coordinator's side (Session), over its carrier. It
//!   sends where its set is playing ([`Cue`]: the setlist's entry and the
//!   [`show_position::ShowPosition`], stamped in its clock) when that changes (at most
//!   [`MIN_GAP_MS`] apart) and every [`HEARTBEAT_MS`] regardless, and
//!   answers pings with its clock.
//! - [`ShowLink`]: a follower's (Ignition), over its carrier. It keeps the
//!   last cue, pings every [`PING_MS`] for the offset between its clock and
//!   the host's, and says where the set is *now* on its own clock
//!   ([`ShowLink::wanted`]).
//! - A follower's presses ([`show_follow::Ask`]) go to the coordinator
//!   instead of being done at home ([`ShowLink::ask`]); the host collects
//!   them ([`ShowHost::poll`]) and does each, and the follower goes where
//!   it's then told, as ever.
//!
//! What travels, and the rule a follower's engine follows to be where the
//! coordinator is ([`show_follow::steer`]), are the `show-follow`
//! contract's: this crate is its carrier.
//!
//! The song is told by its setlist entry id, the setlist file's own (the
//! same on every machine), beside the position's song number: a song
//! missing on one machine doesn't shift the others. Nothing here sleeps or
//! spawns; each side is polled by its app's clock. A follower that loses
//! the host carries on where it was told last (playing on), never stops.
//!
//! A cue is of the moment the host stamped it, whenever it comes: one
//! overtaken by a later one is dropped ([`STALE_MS`]), so a message late on
//! the network never takes the song back. A host's clock only goes back when
//! its app is started again, and by more than that.

use carrier::{Carrier as _, CarrierRef, Event, PeerId, To};
use serde::Serialize;
use show_follow::{Ask, Cue, SEEK_AFTER, SetFiles, ToFollower, ToHost, Wanted};

/// The coordinator's own peer on its relay.
pub const HOST: PeerId = PeerId(1);
/// The position is sent no closer together than this, ms…
pub const MIN_GAP_MS: f64 = 20.0;
/// …and at least this often, changed or not.
pub const HEARTBEAT_MS: f64 = 250.0;
/// A follower pings this often, ms…
pub const PING_MS: f64 = 500.0;
/// …and reads Lost after hearing nothing this long.
pub const LOST_MS: f64 = 2_000.0;
/// A cue this much older than the one had, or less, was overtaken on its way;
/// older still, it's on another clock.
pub const STALE_MS: f64 = 5_000.0;
/// Round trips an offset is chosen from (the quickest's is truest).
const SAMPLES: usize = 8;
fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    // Plain values of strings and numbers: they always serialise.
    serde_json::to_vec(message).unwrap_or_default()
}

/// The coordinator's side.
pub struct ShowHost {
    carrier: CarrierRef,
    followers: usize,
    /// The last cue sent.
    last: Option<Cue>,
    sent_at: f64,
    /// A follower came since the cue was last sent.
    fresh: bool,
    files_asked: bool,
}

impl ShowHost {
    /// The host on `carrier` (its peer is [`HOST`]).
    #[must_use]
    pub fn new(carrier: CarrierRef) -> ShowHost {
        let followers = carrier.peers().len();
        ShowHost {
            carrier,
            followers,
            last: None,
            sent_at: f64::NEG_INFINITY,
            fresh: followers > 0,
            files_asked: false,
        }
    }

    /// The followers joined now.
    #[must_use]
    pub fn followers(&self) -> usize {
        self.followers
    }

    /// Pings answered with the host's clock `now` (ms); followers counted.
    /// What the followers asked for since, in the order it came.
    pub fn poll(&mut self, now: f64) -> Vec<Ask> {
        let mut asked = Vec::new();
        for event in self.carrier.receive() {
            match event {
                Event::Joined { .. } => {
                    self.followers += 1;
                    self.fresh = true;
                }
                Event::Left { .. } => self.followers = self.followers.saturating_sub(1),
                Event::Received { from, bytes } => match serde_json::from_slice::<ToHost>(&bytes) {
                    Ok(ToHost::Ping { sent }) => {
                        // One gone in between is told `Left` next poll.
                        let _ = self.carrier.send(To::Peer(from), encode(&ToFollower::Pong { sent, host: now }));
                    }
                    Ok(ToHost::Ask(ask)) => asked.push(ask),
                    Ok(ToHost::AskFiles) => self.files_asked = true,
                    // Another version's message: not ours to guess at.
                    Err(_) => {}
                },
            }
        }
        asked
    }

    /// Whether anyone asked what the set's songs are made of since this was
    /// last asked: [`say_files`](Self::say_files) once it's worked out.
    pub fn files_asked(&mut self) -> bool {
        std::mem::take(&mut self.files_asked)
    }

    pub fn say_files(&self, files: SetFiles) {
        // Nobody left to hear it: whoever comes asks again.
        let _ = self.carrier.send(To::Everyone, encode(&ToFollower::Files(files)));
    }

    /// Send `cue` (its position stamped `now`, the host's clock) if it
    /// changed, no sooner than [`MIN_GAP_MS`] after the last, every
    /// [`HEARTBEAT_MS`] anyway, and at once to a follower that came. A
    /// change is a different song, playing or not, or a jump: the same
    /// position moving on at its rate isn't one.
    pub fn publish(&mut self, cue: Cue, now: f64) {
        if self.followers == 0 {
            return;
        }
        let since = now - self.sent_at;
        let changed = self.last.as_ref().is_none_or(|last| moved(last, &cue, now));
        if self.fresh || since >= HEARTBEAT_MS || (changed && since >= MIN_GAP_MS) {
            // A follower gone in between is told `Left` next poll.
            let _ = self.carrier.send(To::Everyone, encode(&ToFollower::Cue(cue.clone())));
            self.sent_at = now;
            self.fresh = false;
            self.last = Some(cue);
        }
        // Otherwise `last` stays what was sent: a change held back by the
        // gap is still a change next time.
    }
}

/// Whether `next` says something `last` doesn't: another song or section,
/// playing or stopped, another rate, or a place that isn't where `last`
/// ran on to.
fn moved(last: &Cue, next: &Cue, now: f64) -> bool {
    let (a, b) = (&last.position, &next.position);
    last.entry != next.entry
        || last.section != next.section
        || last.looping != next.looping
        || last.nth != next.nth
        || last.queued != next.queued
        || a.song != b.song
        || a.playing != b.playing
        || (a.rate - b.rate).abs() > 1e-6
        || (a.at(now) - b.at(now)).abs() > SEEK_AFTER / 2.0
}

/// How the link to the coordinator stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    /// Nothing heard yet.
    Waiting,
    /// Heard, the last round trip `rtt_ms`.
    Up { rtt_ms: f64 },
    /// Nothing heard for `quiet_ms`: following on from the last cue.
    Lost { quiet_ms: f64 },
}

/// A follower's side.
pub struct ShowLink {
    carrier: CarrierRef,
    cue: Option<Cue>,
    samples: Vec<(f64, f64)>,
    heard_at: Option<f64>,
    pinged_at: f64,
    /// The host joined again: its clock may be another by now (its app
    /// started again), so the round trips measured on the last one go with
    /// the first new one.
    rejoined: bool,
    /// A cue in that clock, taken once it's measured.
    held: Option<Cue>,
    files: Option<SetFiles>,
}

impl ShowLink {
    /// The follower on `carrier`.
    #[must_use]
    pub fn new(carrier: CarrierRef) -> ShowLink {
        ShowLink {
            carrier,
            cue: None,
            samples: Vec::new(),
            heard_at: None,
            pinged_at: f64::NEG_INFINITY,
            rejoined: false,
            held: None,
            files: None,
        }
    }

    /// Whether what `cue` says was said before what's known.
    fn is_overtaken(&self, cue: &Cue) -> bool {
        let known = self.cue.as_ref().map(|known| known.position.stamp - cue.position.stamp);
        known.is_some_and(|older| older > 0.0 && older <= STALE_MS)
    }

    fn there(&self) -> bool {
        self.carrier.peers().contains(&HOST)
    }

    /// What arrived, kept; a ping sent when one is due (`now`, ms on this
    /// device's clock). Whether a new cue came.
    pub fn poll(&mut self, now: f64) -> bool {
        let mut came = false;
        for event in self.carrier.receive() {
            match event {
                Event::Received { from, bytes } if from == HOST => {
                    self.heard_at = Some(now);
                    match serde_json::from_slice::<ToFollower>(&bytes) {
                        Ok(ToFollower::Cue(cue)) if self.rejoined => self.held = Some(cue),
                        Ok(ToFollower::Cue(cue)) if self.is_overtaken(&cue) => {}
                        Ok(ToFollower::Cue(cue)) => {
                            came = true;
                            self.cue = Some(cue);
                        }
                        Ok(ToFollower::Pong { sent, host }) if sent <= now => {
                            if std::mem::take(&mut self.rejoined) {
                                self.samples.clear();
                            }
                            if let Some(cue) = self.held.take() {
                                came = true;
                                self.cue = Some(cue);
                            }
                            self.samples.push((now - sent, host - (sent + now) / 2.0));
                            if self.samples.len() > SAMPLES {
                                self.samples.remove(0);
                            }
                        }
                        Ok(ToFollower::Files(files)) => self.files = Some(files),
                        Ok(ToFollower::Pong { .. }) | Err(_) => {}
                    }
                }
                Event::Joined { peer } if peer == HOST => {
                    self.pinged_at = f64::NEG_INFINITY;
                    self.rejoined = !self.samples.is_empty();
                }
                Event::Received { .. } | Event::Joined { .. } | Event::Left { .. } => {}
            }
        }
        if now - self.pinged_at >= PING_MS && self.there() {
            self.pinged_at = now;
            let _ = self.carrier.send(To::Peer(HOST), encode(&ToHost::Ping { sent: now }));
        }
        came
    }

    /// `ask` sent to the coordinator, to do there; whether it went (not
    /// while the host isn't joined: the press is then nobody's).
    pub fn ask(&mut self, ask: Ask) -> bool {
        self.there() && self.carrier.send(To::Peer(HOST), encode(&ToHost::Ask(ask))).is_ok()
    }

    /// What the coordinator's songs are made of, asked; whether it went.
    pub fn ask_files(&mut self) -> bool {
        self.there() && self.carrier.send(To::Peer(HOST), encode(&ToHost::AskFiles)).is_ok()
    }

    /// Its answer, once.
    pub fn take_files(&mut self) -> Option<SetFiles> {
        self.files.take()
    }

    /// How long nothing has been heard of the coordinator at `now`, ms; none
    /// until something is.
    #[must_use]
    pub fn quiet(&self, now: f64) -> Option<f64> {
        self.heard_at.map(|heard| (now - heard).max(0.0))
    }

    /// The host's clock minus this device's, ms: from the quickest recent
    /// round trip; zero until one is heard.
    #[must_use]
    pub fn offset(&self) -> f64 {
        self.samples
            .iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(0.0, |(_, offset)| *offset)
    }

    /// The last cue, as the host sent it.
    #[must_use]
    pub fn cue(&self) -> Option<&Cue> {
        self.cue.as_ref()
    }

    /// Where the coordinator's set is at `now` (this device's clock): the
    /// entry, the seconds into its song, and whether it plays. None until
    /// a cue is heard, and, playing, until a ping is answered: a place
    /// stamped on a clock not yet compared with ours is any place.
    #[must_use]
    pub fn wanted(&self, now: f64) -> Option<Wanted> {
        let cue = self.cue.as_ref()?;
        if cue.position.playing && self.samples.is_empty() {
            return None;
        }
        Some(Wanted {
            entry: cue.entry,
            seconds: cue.at(now + self.offset()),
            playing: cue.position.playing,
        })
    }

    /// The section the coordinator said is playing, by name, as of its
    /// last cue: none until one is heard, or when it didn't say (between
    /// sections, a song with none, a host from before sections travelled).
    #[must_use]
    pub fn section(&self) -> Option<&str> {
        self.cue.as_ref()?.section.as_deref()
    }

    /// The setlist the coordinator's entry is of (none: it has none open).
    #[must_use]
    pub fn setlist(&self) -> Option<&str> {
        Some(self.cue.as_ref()?.position.song.as_ref()?.setlist.as_str())
    }

    /// The part of the song the coordinator goes round, seconds: as of its
    /// last cue, playing.
    #[must_use]
    pub fn looping(&self) -> Option<(f64, f64)> {
        self.cue.as_ref().filter(|cue| cue.position.playing)?.looping
    }

    /// The playback rate the coordinator last said (1: as recorded).
    #[must_use]
    pub fn rate(&self) -> f64 {
        self.cue.as_ref().map_or(1.0, |cue| cue.position.rate)
    }

    /// How the link stands at `now`.
    #[must_use]
    pub fn status(&self, now: f64) -> Status {
        let Some(heard) = self.heard_at else { return Status::Waiting };
        let quiet = (now - heard).max(0.0);
        // A cue not placed yet leaves the last one from before the loss.
        if !self.there() || quiet >= LOST_MS || self.held.is_some() {
            return Status::Lost { quiet_ms: quiet };
        }
        Status::Up {
            rtt_ms: self.samples.last().map_or(0.0, |(rtt, _)| *rtt),
        }
    }
}

#[cfg(test)]
mod tests;
