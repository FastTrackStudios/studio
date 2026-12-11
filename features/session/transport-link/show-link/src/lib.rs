//! The coordinator's position to the domain apps (`docs/apps.md`: Session
//! coordinates; Ignition and Signal play their own timelines locked to it).
//!
//! - [`ShowHost`]: the coordinator's side (Session), over its carrier. It
//!   sends where its set is playing ([`Cue`]: the setlist's entry and the
//!   [`ShowPosition`], stamped in its clock) when that changes (at most
//!   [`MIN_GAP_MS`] apart) and every [`HEARTBEAT_MS`] regardless, and
//!   answers pings with its clock.
//! - [`ShowLink`]: a follower's (Ignition), over its carrier. It keeps the
//!   last cue, pings every [`PING_MS`] for the offset between its clock and
//!   the host's, and says where the set is *now* on its own clock
//!   ([`ShowLink::wanted`]).
//! - [`Ask`]: a follower's press (play, stop, a seek, another song) sent to
//!   the coordinator instead of done at home ([`ShowLink::ask`]); the host
//!   collects them ([`ShowHost::poll`]) and does each, and the follower
//!   goes where it's then told, as ever.
//! - [`steer`]: what a follower's engine does to be where the coordinator
//!   is: open the song, play or stop, seek when it's out by more than
//!   [`SEEK_AFTER`]. A pure rule over plain values, so it's tested alone.
//!
//! The song is told by its setlist entry id, the setlist file's own (the
//! same on every machine), beside the position's song number: a song
//! missing on one machine doesn't shift the others. Nothing here sleeps or
//! spawns; each side is polled by its app's clock. A follower that loses
//! the host carries on where it was told last (playing on), never stops.

use carrier::{CarrierRef, Carrier as _, Event, PeerId, To};
use serde::{Deserialize, Serialize};
use show_position::ShowPosition;
#[cfg(test)]
use show_position::SongOf;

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
/// Round trips an offset is chosen from (the quickest's is truest).
const SAMPLES: usize = 8;
/// How far a follower may be from the coordinator, seconds, before it
/// seeks: closer, it plays on (a seek re-cues the lights).
pub const SEEK_AFTER: f64 = 0.040;
/// A follower stopped is put on the coordinator's place this closely.
pub const PARKED_WITHIN: f64 = 0.005;

/// Where the coordinator's set is: the setlist entry of the song open (the
/// setlist file's id) and the position, stamped in the host's clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub entry: Option<u64>,
    pub position: ShowPosition,
}

/// What the coordinator sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToFollower {
    Cue(Cue),
    /// A ping's answer: its own time, and the host's clock then.
    Pong { sent: f64, host: f64 },
}

/// What a follower sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToHost {
    Ping { sent: f64 },
    Ask(Ask),
}

/// A follower's press, for the coordinator to do: the follower's transport
/// and setlist moves while it follows. Seconds are the song's own session's,
/// as a [`Cue`]'s position.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    Play,
    Stop,
    Seek { seconds: f64 },
    /// The song of this setlist entry, at its start.
    GoToSong { entry: u64 },
    NextSong,
    PreviousSong,
}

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
}

impl ShowHost {
    /// The host on `carrier` (its peer is [`HOST`]).
    #[must_use]
    pub fn new(carrier: CarrierRef) -> ShowHost {
        let followers = carrier.peers().len();
        ShowHost { carrier, followers, last: None, sent_at: f64::NEG_INFINITY, fresh: followers > 0 }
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
                    // Another version's message: not ours to guess at.
                    Err(_) => {}
                },
            }
        }
        asked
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

/// Whether `next` says something `last` doesn't: another song, playing or
/// stopped, another rate, or a place that isn't where `last` ran on to.
fn moved(last: &Cue, next: &Cue, now: f64) -> bool {
    let (a, b) = (&last.position, &next.position);
    last.entry != next.entry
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
}

impl ShowLink {
    /// The follower on `carrier`.
    #[must_use]
    pub fn new(carrier: CarrierRef) -> ShowLink {
        ShowLink { carrier, cue: None, samples: Vec::new(), heard_at: None, pinged_at: f64::NEG_INFINITY }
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
                        Ok(ToFollower::Cue(cue)) => {
                            came = true;
                            self.cue = Some(cue);
                        }
                        Ok(ToFollower::Pong { sent, host }) if sent <= now => {
                            self.samples.push((now - sent, host - (sent + now) / 2.0));
                            if self.samples.len() > SAMPLES {
                                self.samples.remove(0);
                            }
                        }
                        Ok(ToFollower::Pong { .. }) | Err(_) => {}
                    }
                }
                Event::Joined { peer } if peer == HOST => self.pinged_at = f64::NEG_INFINITY,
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

    /// The host's clock minus this device's, ms: from the quickest recent
    /// round trip; zero until one is heard.
    #[must_use]
    pub fn offset(&self) -> f64 {
        self.samples.iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |(_, offset)| *offset)
    }

    /// The last cue, as the host sent it.
    #[must_use]
    pub fn cue(&self) -> Option<&Cue> {
        self.cue.as_ref()
    }

    /// Where the coordinator's set is at `now` (this device's clock): the
    /// entry, the seconds into its song, and whether it plays. None until
    /// a cue is heard.
    #[must_use]
    pub fn wanted(&self, now: f64) -> Option<Wanted> {
        let cue = self.cue.as_ref()?;
        Some(Wanted { entry: cue.entry, seconds: cue.position.at(now + self.offset()), playing: cue.position.playing })
    }

    /// How the link stands at `now`.
    #[must_use]
    pub fn status(&self, now: f64) -> Status {
        let Some(heard) = self.heard_at else { return Status::Waiting };
        let quiet = (now - heard).max(0.0);
        if !self.there() || quiet >= LOST_MS {
            return Status::Lost { quiet_ms: quiet };
        }
        Status::Up { rtt_ms: self.samples.last().map_or(0.0, |(rtt, _)| *rtt) }
    }
}

/// Where the coordinator is, on the follower's clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wanted {
    pub entry: Option<u64>,
    pub seconds: f64,
    pub playing: bool,
}

/// Where the follower's own engine is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Here {
    /// The setlist entry open, if a set is.
    pub entry: Option<u64>,
    pub seconds: f64,
    pub playing: bool,
}

/// One thing the follower's engine does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Open the set's song `entry` (once it's open, the rest follows).
    GoToSong { entry: u64 },
    /// Put the playhead at `seconds`.
    Seek { seconds: f64 },
    Play,
    Stop,
}

/// What the follower does to be where the coordinator is: its song first
/// (nothing else until it's open); then playing or stopped as it is; a
/// seek when the playhead is out by more than [`SEEK_AFTER`] playing,
/// [`PARKED_WITHIN`] stopped. Nothing when it's there.
#[must_use]
pub fn steer(here: Here, wanted: Wanted) -> Vec<Step> {
    if let Some(entry) = wanted.entry
        && here.entry != Some(entry)
    {
        return vec![Step::GoToSong { entry }];
    }
    let out = (here.seconds - wanted.seconds).abs();
    match (here.playing, wanted.playing) {
        (false, true) => vec![Step::Seek { seconds: wanted.seconds }, Step::Play],
        (true, false) => vec![Step::Stop, Step::Seek { seconds: wanted.seconds }],
        (true, true) if out > SEEK_AFTER => vec![Step::Seek { seconds: wanted.seconds }],
        (false, false) if out > PARKED_WITHIN => vec![Step::Seek { seconds: wanted.seconds }],
        (true, true) | (false, false) => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
