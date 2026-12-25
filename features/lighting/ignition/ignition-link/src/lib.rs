//! Ignition driven from another device (`docs/devices-and-modes.md`: the
//! Lights holder and a Control device). The machine with the lights runs
//! the busk, the desk and the engine; a controller (a phone) runs the same
//! Console page on a copy of the busk it's sent, and every press goes back
//! as the very [`BuskPress`] the local page would have made, so the holder
//! is the one authority and two controllers never show different things.
//!
//! - [`DeskHost`]: the lights machine's side, over its carrier. It hands up
//!   what controllers press and ask ([`Heard`]), answers their pings with
//!   its clock, and sends its busk when it changes (at most
//!   [`MIN_GAP_MS`] apart, and every [`HEARTBEAT_MS`] regardless) and the
//!   phone desk when it changes, whole, to a controller that just came.
//! - [`DeskLink`]: the controller's, over its carrier. Presses and asks go
//!   to [`DESK`]; the busk and desk it last heard are kept; it pings every
//!   [`PING_MS`] and keeps the round trip and the offset between its clock
//!   and the desk's (so the times in its presses are the desk's).
//! - [`Status`] and [`chip`]: what the health chip says
//!   ("Lights · voyager ● 12 ms").
//!
//! The carrier decides who may connect (`lan-carrier`'s pass). Nothing here
//! sleeps or spawns: each side is polled by its app's clock. When the link
//! drops the lights machine goes on as it was; the controller shows Lost
//! and its presses are refused, never queued to fire late.

use std::collections::{BTreeMap, BTreeSet};

use carrier::{Carrier as _, CarrierError, CarrierRef, Event, PeerId, To};
use launcher_model::busk::{Busk, BuskPress, Change};
use launcher_model::desk::{DeskPress, PhoneDesk};
use launcher_model::live_fx::LightAsk;
use serde::{Deserialize, Serialize};

/// The lights machine's own peer on its relay.
pub const DESK: PeerId = PeerId(1);
/// A controller pings this often, milliseconds…
pub const PING_MS: f64 = 500.0;
/// …is Late when it has heard nothing for this long…
pub const LATE_MS: f64 = 1_000.0;
/// …and Lost after this (the devices doc's 2 s).
pub const LOST_MS: f64 = 2_000.0;
/// The busk is sent no closer together than this, milliseconds…
pub const MIN_GAP_MS: f64 = 50.0;
/// …and at least this often, changed or not.
pub const HEARTBEAT_MS: f64 = 1_000.0;
/// Round trips a clock offset is chosen from (the quickest's is truest).
const SAMPLES: usize = 8;

/// What a controller sends the lights machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToDesk {
    /// A press on the busk, as the page made it (its times on the desk's clock).
    Press(BuskPress),
    /// One of the pages' asks the desk does (AUTO's GO, a library look,
    /// a look recorded…). Never `Drives` (the desk makes its own from the
    /// press) or `Open` (a page of the controller's own).
    Ask(LightAsk),
    /// A ping, at this many ms on the controller's clock.
    Ping { sent: f64 },
}

/// What the lights machine sends a controller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToController {
    /// The busk now.
    Busk(Box<Busk>),
    /// The phone desk now (the looks, palettes, presets, points).
    Desk(Box<PhoneDesk>),
    /// A ping's answer: the ping's own time, and the desk's clock then.
    Pong { sent: f64, desk: f64 },
}

fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    // A plain value of strings, numbers and lists: it always serialises.
    serde_json::to_vec(message).unwrap_or_default()
}

/// Whether an ask goes to the desk: everything but the drives (made there
/// from the press) and a page opened (the controller's own).
#[must_use]
pub fn travels(ask: &LightAsk) -> bool {
    !matches!(ask, LightAsk::Drives(_) | LightAsk::Open(_))
}

/// What the lights machine heard from a controller.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// A press: the host presses it on its busk and drives what it asks.
    Press { from: PeerId, press: BuskPress },
    /// An ask: the host does it as its own page's.
    Ask { from: PeerId, ask: LightAsk },
}

/// A key that does what it does while it's held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Finger {
    Hit,
    Fill,
    Stop,
    Groove,
    Build,
    Ending,
    /// An entry of a desk column flashed.
    Pad {
        column: u32,
        entry: u32,
    },
}

impl Finger {
    /// The key `press` is of, and whether it goes down.
    fn of(press: &BuskPress) -> Option<(Finger, bool)> {
        match press {
            BuskPress::Hit { item, .. } => Some((Finger::Hit, item.is_some())),
            BuskPress::Fill(item) => Some((Finger::Fill, item.is_some())),
            BuskPress::Stop { item, .. } => Some((Finger::Stop, item.is_some())),
            BuskPress::Groove { down, .. } => Some((Finger::Groove, *down)),
            BuskPress::Build { .. } => Some((Finger::Build, true)),
            BuskPress::BuildEnd => Some((Finger::Build, false)),
            BuskPress::EndingDown { .. } => Some((Finger::Ending, true)),
            BuskPress::EndingUp { .. } => Some((Finger::Ending, false)),
            BuskPress::Land(changes) => match changes.as_slice() {
                [Change::Desk(presses)] => match presses.as_slice() {
                    [DeskPress::Flash { column, entry, down }] => Some((
                        Finger::Pad {
                            column: *column,
                            entry: *entry,
                        },
                        *down,
                    )),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        }
    }

    /// What `busk` has up for it: its effect, if it has one. `None`: nothing,
    /// it ended by itself (a build at full, a stop the song's start let go).
    fn plays(self, busk: &Busk) -> Option<Option<launcher_model::live_fx::FxItem>> {
        match self {
            Finger::Hit => busk.hit.clone().map(Some),
            Finger::Fill => busk.fill.clone().map(Some),
            Finger::Stop => busk.stop.clone().map(Some),
            Finger::Build => busk.build.as_ref().map(|build| Some(build.item.clone())),
            Finger::Groove => busk.groove.map(|_| None),
            Finger::Ending => busk.ending.as_ref().map(|_| None),
            // The desk's, not the busk's: held till it's let go.
            Finger::Pad { .. } => Some(None),
        }
    }

    fn up(self, at: f64) -> BuskPress {
        match self {
            Finger::Hit => BuskPress::Hit { item: None, at },
            Finger::Pad { column, entry } => BuskPress::Land(vec![Change::Desk(vec![DeskPress::Flash {
                column,
                entry,
                down: false,
            }])]),
            Finger::Fill => BuskPress::Fill(None),
            Finger::Stop => BuskPress::Stop { item: None, at },
            Finger::Groove => BuskPress::Groove { down: false, at },
            Finger::Build => BuskPress::BuildEnd,
            // Not the end of the song: nobody asked for its black out.
            Finger::Ending => BuskPress::EndingOff,
        }
    }
}

/// The lights machine's side of the link.
pub struct DeskHost {
    carrier: CarrierRef,
    controllers: BTreeSet<PeerId>,
    /// What each has its finger on: let go of for it when it's gone.
    down: BTreeMap<PeerId, Vec<Finger>>,
    /// What each has its finger on that another took since: letting go of it
    /// lets go of nothing.
    taken: BTreeMap<PeerId, Vec<Finger>>,
    /// What each finger down put up, once the busk has it.
    playing: Vec<(Finger, Option<launcher_model::live_fx::FxItem>)>,
    /// Controllers that came since the busk / desk was last sent whole.
    new_busk: BTreeSet<PeerId>,
    new_desk: BTreeSet<PeerId>,
    busk: Option<Vec<u8>>,
    busk_at: f64,
    desk: Option<Vec<u8>>,
}

impl DeskHost {
    /// The host on `carrier` (its peer is [`DESK`]).
    #[must_use]
    pub fn new(carrier: CarrierRef) -> DeskHost {
        let controllers: BTreeSet<PeerId> = carrier.peers().into_iter().collect();
        DeskHost {
            new_busk: controllers.clone(),
            new_desk: controllers.clone(),
            controllers,
            down: BTreeMap::new(),
            taken: BTreeMap::new(),
            playing: Vec::new(),
            carrier,
            busk: None,
            busk_at: f64::NEG_INFINITY,
            desk: None,
        }
    }

    /// The controllers joined now.
    #[must_use]
    pub fn controllers(&self) -> usize {
        self.controllers.len()
    }

    /// Whether a controller is waiting for the desk (it came, or none was
    /// sent yet): the app makes the desk only then, or when it changed.
    #[must_use]
    pub fn wants_desk(&self) -> bool {
        !self.new_desk.is_empty()
    }

    /// What's down against what `busk` has up: a finger on what ended by itself
    /// holds nothing, and one on what the person at the desk put something else
    /// in place of has been taken from.
    fn still_down(&mut self, busk: &Busk) {
        for (peer, fingers) in &mut self.down {
            fingers.retain(|finger| {
                // Lifted later, it isn't to end what somebody starts meanwhile.
                let Some(now) = finger.plays(busk) else {
                    self.taken.entry(*peer).or_default().push(*finger);
                    return false;
                };
                match self.playing.iter().find(|(had, _)| had == finger) {
                    Some((_, was)) if *was != now => {
                        self.taken.entry(*peer).or_default().push(*finger);
                        false
                    }
                    Some(_) => true,
                    None => {
                        self.playing.push((*finger, now));
                        true
                    }
                }
            });
        }
        let down = &self.down;
        self.playing
            .retain(|(finger, _)| down.values().any(|fingers| fingers.contains(finger)));
    }

    /// `peer`'s fingers lifted.
    fn lift(&mut self, peer: PeerId, now: f64) -> Vec<Heard> {
        self.taken.remove(&peer);
        let fingers = self.down.remove(&peer).unwrap_or_default();
        let up = |finger: Finger| Heard::Press {
            from: peer,
            press: finger.up(now),
        };
        fingers.into_iter().map(up).collect()
    }

    /// Every controller's fingers lifted: the desk is served no more.
    pub fn lift_all(&mut self, now: f64) -> Vec<Heard> {
        let peers: Vec<PeerId> = self.down.keys().copied().collect();
        peers.into_iter().flat_map(|peer| self.lift(peer, now)).collect()
    }

    /// What arrived since the last poll, oldest first: presses and asks
    /// handed up, pings answered with the desk's clock `now` (ms).
    pub fn poll(&mut self, now: f64) -> Vec<Heard> {
        let mut heard = Vec::new();
        for event in self.carrier.receive() {
            match event {
                Event::Joined { peer } => {
                    // Back before it was missed: what it held then went
                    // with it, a release may have been lost between.
                    heard.extend(self.lift(peer, now));
                    self.controllers.insert(peer);
                    self.new_busk.insert(peer);
                    self.new_desk.insert(peer);
                }
                Event::Left { peer } => {
                    self.controllers.remove(&peer);
                    self.new_busk.remove(&peer);
                    self.new_desk.remove(&peer);
                    heard.extend(self.lift(peer, now));
                }
                Event::Received { from, bytes } => match serde_json::from_slice::<ToDesk>(&bytes) {
                    Ok(ToDesk::Press(press)) => {
                        if let Some((finger, down)) = Finger::of(&press) {
                            // Let go by one it was taken from: the other holds
                            // it still. (One that never held it ends it: a
                            // latched build tapped on another phone.)
                            let taken = self.taken.entry(from).or_default();
                            let was_taken = taken.contains(&finger);
                            taken.retain(|each| *each != finger);
                            if !down && was_taken {
                                continue;
                            }
                            self.playing.retain(|(had, _)| *had != finger);
                            // The busk has one of each: the newest press has it.
                            for (peer, fingers) in &mut self.down {
                                let held = fingers.contains(&finger);
                                fingers.retain(|each| *each != finger);
                                if held && down && *peer != from {
                                    self.taken.entry(*peer).or_default().push(finger);
                                }
                            }
                            if !down {
                                // Ended for everyone: a new press takes it from nobody.
                                for fingers in self.taken.values_mut() {
                                    fingers.retain(|each| *each != finger);
                                }
                            }
                            if down {
                                self.down.entry(from).or_default().push(finger);
                            }
                        } else if matches!(press, BuskPress::LetGo | BuskPress::BackToSong) {
                            self.down.clear();
                            self.taken.clear();
                        }
                        heard.push(Heard::Press { from, press });
                    }
                    Ok(ToDesk::Ask(ask)) if travels(&ask) => heard.push(Heard::Ask { from, ask }),
                    Ok(ToDesk::Ask(_)) => {}
                    Ok(ToDesk::Ping { sent }) => {
                        let _ = self.carrier.send(To::Peer(from), encode(&ToController::Pong { sent, desk: now }));
                    }
                    // Another version's message: not ours to guess at.
                    Err(_) => {}
                },
            }
        }
        heard
    }

    /// Send `busk` if it changed (no sooner than [`MIN_GAP_MS`] after the
    /// last), every [`HEARTBEAT_MS`] anyway, and to a controller that came.
    pub fn publish_busk(&mut self, busk: &Busk, now: f64) {
        self.still_down(busk);
        if self.controllers.is_empty() {
            return;
        }
        let since = now - self.busk_at;
        if self.new_busk.is_empty() && since < MIN_GAP_MS {
            return;
        }
        let bytes = encode(&ToController::Busk(Box::new(busk.clone())));
        let changed = self.busk.as_ref() != Some(&bytes);
        if changed || since >= HEARTBEAT_MS {
            self.send_all(&bytes);
            self.busk_at = now;
            self.new_busk.clear();
        } else {
            for peer in std::mem::take(&mut self.new_busk) {
                let _ = self.carrier.send(To::Peer(peer), bytes.clone());
            }
        }
        self.busk = Some(bytes);
    }

    /// Send `desk` if it changed, and to a controller that came.
    pub fn publish_desk(&mut self, desk: &PhoneDesk) {
        if self.controllers.is_empty() {
            return;
        }
        let bytes = encode(&ToController::Desk(Box::new(desk.clone())));
        if self.desk.as_ref() != Some(&bytes) {
            self.send_all(&bytes);
            self.new_desk.clear();
        } else {
            for peer in std::mem::take(&mut self.new_desk) {
                let _ = self.carrier.send(To::Peer(peer), bytes.clone());
            }
        }
        self.desk = Some(bytes);
    }

    fn send_all(&self, bytes: &[u8]) {
        // A controller gone in between is told `Left` next poll.
        let _ = self.carrier.send(To::Everyone, bytes.to_vec());
    }
}

/// How the link to the lights machine stands, for the chip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    /// Never heard from it yet.
    Waiting,
    /// Answering: the last round trip, ms.
    Up { rtt_ms: f64 },
    /// Quiet for a while: since when, ms.
    Late { quiet_ms: f64 },
    /// Gone (no answer for [`LOST_MS`], or not on the carrier): for how long.
    Lost { quiet_ms: f64 },
}

/// The chip's dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    Green,
    Amber,
    Red,
    Grey,
}

impl Dot {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Dot::Green => "green",
            Dot::Amber => "amber",
            Dot::Red => "red",
            Dot::Grey => "grey",
        }
    }
}

/// The health chip: "Lights · voyager ● 12 ms", "… ● lost 4 s".
#[must_use]
pub fn chip(status: Status, device: &str) -> (String, Dot) {
    let head = format!("Lights · {device} ●");
    match status {
        Status::Waiting => (format!("{head} connecting"), Dot::Grey),
        Status::Up { rtt_ms } => (format!("{head} {} ms", rtt_ms.round().max(1.0)), Dot::Green),
        Status::Late { quiet_ms } => (format!("{head} late {:.1} s", quiet_ms / 1000.0), Dot::Amber),
        Status::Lost { quiet_ms } => (format!("{head} lost {} s", (quiet_ms / 1000.0).floor()), Dot::Red),
    }
}

/// Why a press didn't go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// The lights machine isn't there now: nothing is queued to fire late.
    NotConnected,
    /// The carrier refused (closed, too large).
    Carrier(CarrierError),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkError::NotConnected => f.write_str("the lights machine isn't connected"),
            LinkError::Carrier(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for LinkError {}

/// What a poll brought.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Changed {
    pub busk: bool,
    pub desk: bool,
}

/// A controller's side of the link.
pub struct DeskLink {
    carrier: CarrierRef,
    busk: Option<Busk>,
    desk: Option<PhoneDesk>,
    /// The last round trips: (rtt, offset), newest last.
    samples: Vec<(f64, f64)>,
    heard_at: Option<f64>,
    pinged_at: f64,
    polled_at: f64,
}

impl DeskLink {
    /// The controller on `carrier`.
    #[must_use]
    pub fn new(carrier: CarrierRef) -> DeskLink {
        DeskLink {
            carrier,
            busk: None,
            desk: None,
            samples: Vec::new(),
            heard_at: None,
            pinged_at: f64::NEG_INFINITY,
            polled_at: f64::NEG_INFINITY,
        }
    }

    /// Not heard for [`LOST_MS`] at the last poll.
    fn stalled(&self) -> bool {
        self.heard_at.is_some_and(|heard| self.polled_at - heard > LOST_MS)
    }

    fn there(&self) -> bool {
        self.carrier.peers().contains(&DESK)
    }

    fn send(&self, message: &ToDesk) -> Result<(), LinkError> {
        if !self.there() {
            return Err(LinkError::NotConnected);
        }
        self.carrier.send(To::Peer(DESK), encode(message)).map_err(|why| match why {
            CarrierError::NoSuchPeer { .. } | CarrierError::Closed => LinkError::NotConnected,
            other => LinkError::Carrier(other),
        })
    }

    /// A press, to the lights machine.
    ///
    /// # Errors
    /// [`LinkError::NotConnected`] while it isn't there, or wasn't heard for
    /// [`LOST_MS`] at the last poll (what waits in a stalled network would
    /// land seconds after it was meant).
    pub fn press(&self, press: BuskPress) -> Result<(), LinkError> {
        // A finger lifted goes, however late: what it held mustn't stay on.
        if self.stalled() && !matches!(Finger::of(&press), Some((_, false))) {
            return Err(LinkError::NotConnected);
        }
        self.send(&ToDesk::Press(press))
    }

    /// An ask, to the lights machine (one that [`travels`]; others are
    /// the controller's own and go nowhere).
    ///
    /// # Errors
    /// As [`DeskLink::press`].
    pub fn ask(&self, ask: LightAsk) -> Result<(), LinkError> {
        if !travels(&ask) {
            return Ok(());
        }
        if self.stalled() {
            return Err(LinkError::NotConnected);
        }
        self.send(&ToDesk::Ask(ask))
    }

    /// What arrived, kept; a ping sent when one is due (`now`, ms on this
    /// device's clock).
    pub fn poll(&mut self, now: f64) -> Changed {
        let mut changed = Changed::default();
        self.polled_at = now;
        for event in self.carrier.receive() {
            match event {
                Event::Received { from, bytes } if from == DESK => {
                    self.heard_at = Some(now);
                    match serde_json::from_slice::<ToController>(&bytes) {
                        Ok(ToController::Busk(busk)) => {
                            if self.busk.as_ref() != Some(&busk) {
                                self.busk = Some(*busk);
                                changed.busk = true;
                            }
                        }
                        Ok(ToController::Desk(desk)) => {
                            if self.desk.as_ref() != Some(&desk) {
                                self.desk = Some(*desk);
                                changed.desk = true;
                            }
                        }
                        Ok(ToController::Pong { sent, desk }) if sent <= now => {
                            let rtt = now - sent;
                            self.samples.push((rtt, desk - (sent + now) / 2.0));
                            if self.samples.len() > SAMPLES {
                                self.samples.remove(0);
                            }
                        }
                        Ok(ToController::Pong { .. }) | Err(_) => {}
                    }
                }
                Event::Joined { peer } if peer == DESK => {
                    // Back: ping at once for a fresh round trip.
                    self.pinged_at = f64::NEG_INFINITY;
                }
                Event::Received { .. } | Event::Joined { .. } | Event::Left { .. } => {}
            }
        }
        if now - self.pinged_at >= PING_MS && self.there() {
            self.pinged_at = now;
            let _ = self.send(&ToDesk::Ping { sent: now });
        }
        changed
    }

    /// The busk as the lights machine last sent it.
    #[must_use]
    pub fn busk(&self) -> Option<&Busk> {
        self.busk.as_ref()
    }

    /// The phone desk as the lights machine last sent it.
    #[must_use]
    pub fn desk(&self) -> Option<&PhoneDesk> {
        self.desk.as_ref()
    }

    /// The desk's clock minus this device's, ms: from the quickest recent
    /// round trip. Zero until one is heard.
    #[must_use]
    pub fn offset(&self) -> f64 {
        self.samples
            .iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(0.0, |(_, offset)| *offset)
    }

    /// How the link stands at `now`.
    #[must_use]
    pub fn status(&self, now: f64) -> Status {
        let Some(heard) = self.heard_at else { return Status::Waiting };
        let quiet = (now - heard).max(0.0);
        if !self.there() || quiet >= LOST_MS {
            return Status::Lost { quiet_ms: quiet };
        }
        if quiet >= LATE_MS {
            return Status::Late { quiet_ms: quiet };
        }
        match self.samples.last() {
            Some((rtt, _)) => Status::Up { rtt_ms: *rtt },
            None => Status::Waiting,
        }
    }
}

#[cfg(test)]
mod tests;
