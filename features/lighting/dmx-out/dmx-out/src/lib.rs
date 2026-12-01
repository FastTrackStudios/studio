//! Sending DMX: universes of 512 levels, out of sACN or Art-Net outputs
//! that come and go, at a bounded rate. Values, the rules for them, and
//! the service everything else holds.
//!
//! - [`Output`] and [`OutputKind`]: one universe on the wire, by sACN
//!   (E1.31: priority, multicast or unicast) and/or Art-Net (port address,
//!   broadcast or unicast); its rate. The old `OutputConfig` /
//!   `UniverseOutput` (`dmx-artnet/src/proto.rs`), with the same defaults.
//! - [`Outputs`] and [`OutputAction`]: which outputs exist, what can be
//!   done to them and when it's refused ([`Outputs::apply`]).
//! - [`Limiter`]: the rate rule (`r[dmx.rate]`): a changed frame no sooner
//!   than `1/max_hz` after the last one sent, an unchanged one no later
//!   than `1/keepalive_hz`, and a change that came too soon still owed.
//! - [`DmxOut`]: the service: change the outputs, offer frames, read the
//!   status and the last frame each universe sent.
//! - [`OutputSummary`]: the overlay's one line (moved here from
//!   `lighting-vocabulary`).
//!
//! `dmx-artnet` is the real one (sockets); `dmx-out-fake` keeps the same
//! promises with no network (`dmx-out-conformance`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod summary;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use summary::OutputSummary;

/// Levels in a universe.
pub const CHANNELS: usize = 512;
/// The fastest a universe is sent: DMX512's full-universe rate.
pub const MAX_HZ: f32 = 44.0;
/// The old default keep-alive: an unchanged universe once a second.
pub const KEEPALIVE_HZ: f32 = 1.0;
/// sACN's default priority (E1.31), and its highest.
pub const SACN_PRIORITY: u8 = 100;
pub const SACN_MAX_PRIORITY: u8 = 200;
/// The highest sACN universe (E1.31: 1 to 63999).
pub const SACN_MAX_UNIVERSE: u16 = 63_999;

/// Every level of one universe.
pub type Levels = [u8; CHANNELS];

/// A place to send to: an IPv4 address and a UDP port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Destination {
    pub ip: [u8; 4],
    pub port: u16,
}

/// How one universe goes out on sACN.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Sacn {
    /// 0 to 200; a receiver takes the highest it hears. 100 by default.
    pub priority: u8,
    /// To `239.255.<hi>.<lo>:5568`.
    pub multicast: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unicast: Vec<Destination>,
}

impl Default for Sacn {
    fn default() -> Sacn {
        Sacn {
            priority: SACN_PRIORITY,
            multicast: true,
            unicast: Vec::new(),
        }
    }
}

/// How one universe goes out on Art-Net: its 15-bit port address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Artnet {
    /// 0 to 127.
    pub net: u8,
    /// 0 to 15.
    pub subnet: u8,
    /// 0 to 15.
    pub universe: u8,
    /// To the broadcast address on `:6454`.
    pub broadcast: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unicast: Vec<Destination>,
}

/// The protocol a universe goes out by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutputKind {
    Sacn(Sacn),
    Artnet(Artnet),
}

/// Which protocol, without its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Sacn,
    Artnet,
}

impl OutputKind {
    #[must_use]
    pub const fn protocol(&self) -> Protocol {
        match self {
            OutputKind::Sacn(_) => Protocol::Sacn,
            OutputKind::Artnet(_) => Protocol::Artnet,
        }
    }
}

/// One universe on the wire: by sACN, Art-Net or both, at a rate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Output {
    pub universe: u16,
    pub enabled: bool,
    /// At most one of each protocol.
    pub kinds: Vec<OutputKind>,
    pub max_hz: f32,
    pub keepalive_hz: f32,
}

impl Output {
    /// `universe` out by `kind`, at the default rates.
    pub fn new(universe: u16, kind: OutputKind) -> Output {
        Output {
            universe,
            enabled: true,
            kinds: alloc::vec![kind],
            max_hz: MAX_HZ,
            keepalive_hz: KEEPALIVE_HZ,
        }
    }

    /// Why this output can't go out, if it can't.
    pub fn check(&self) -> Result<(), OutputError> {
        let universe = self.universe;
        if universe == 0 || universe > SACN_MAX_UNIVERSE {
            return Err(OutputError::BadUniverse { universe });
        }
        if !(self.max_hz > 0.0 && self.max_hz <= MAX_HZ) {
            return Err(OutputError::BadRate { hz: self.max_hz });
        }
        if !(self.keepalive_hz > 0.0 && self.keepalive_hz <= self.max_hz) {
            return Err(OutputError::BadRate { hz: self.keepalive_hz });
        }
        if self.kinds.is_empty() {
            return Err(OutputError::NoProtocol { universe });
        }
        for (i, kind) in self.kinds.iter().enumerate() {
            if self.kinds.iter().skip(i + 1).any(|other| other.protocol() == kind.protocol()) {
                return Err(OutputError::TwoOfOneProtocol { universe });
            }
            match kind {
                OutputKind::Sacn(sacn) if sacn.priority > SACN_MAX_PRIORITY => {
                    return Err(OutputError::BadPriority { priority: sacn.priority });
                }
                OutputKind::Artnet(art) if art.net > 127 || art.subnet > 15 || art.universe > 15 => {
                    return Err(OutputError::BadPortAddress {
                        net: art.net,
                        subnet: art.subnet,
                        universe: art.universe,
                    });
                }
                OutputKind::Sacn(_) | OutputKind::Artnet(_) => {}
            }
        }
        Ok(())
    }
}

/// Every output, by universe, and the desk's switch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Outputs {
    /// The desk toggle (`r[dmx.output-toggle]`): off, nothing leaves.
    pub enabled: bool,
    universes: BTreeMap<u16, Output>,
}

impl Default for Outputs {
    fn default() -> Outputs {
        Outputs {
            enabled: true,
            universes: BTreeMap::new(),
        }
    }
}

impl Outputs {
    #[must_use]
    pub fn get(&self, universe: u16) -> Option<&Output> {
        self.universes.get(&universe)
    }

    pub fn all(&self) -> impl Iterator<Item = &Output> {
        self.universes.values()
    }

    /// The outputs after `action`, or why it's refused.
    pub fn apply(&self, action: &OutputAction) -> Result<Outputs, OutputError> {
        let mut next = self.clone();
        match action {
            OutputAction::AddOutput { output } => {
                output.check()?;
                if self.universes.contains_key(&output.universe) {
                    return Err(OutputError::UniverseTaken { universe: output.universe });
                }
                next.universes.insert(output.universe, output.clone());
            }
            OutputAction::ReplaceOutput { output } => {
                output.check()?;
                if !self.universes.contains_key(&output.universe) {
                    return Err(OutputError::NoSuchUniverse { universe: output.universe });
                }
                next.universes.insert(output.universe, output.clone());
            }
            OutputAction::RemoveOutput { universe } => {
                next.universes.remove(universe).ok_or(OutputError::NoSuchUniverse { universe: *universe })?;
            }
            OutputAction::SetUniverseEnabled { universe, enabled } => {
                next.universes
                    .get_mut(universe)
                    .ok_or(OutputError::NoSuchUniverse { universe: *universe })?
                    .enabled = *enabled;
            }
            OutputAction::SetEnabled { enabled } => next.enabled = *enabled,
        }
        Ok(next)
    }
}

/// Everything anyone can do to the outputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum OutputAction {
    /// A universe starts going out.
    AddOutput { output: Output },
    /// Change how a universe goes out.
    ReplaceOutput { output: Output },
    /// A universe stops going out (sACN receivers are told it's gone).
    RemoveOutput { universe: u16 },
    SetUniverseEnabled { universe: u16, enabled: bool },
    /// The desk toggle: nothing goes out while off, and every universe is
    /// sent again at once when it comes back on.
    SetEnabled { enabled: bool },
}

/// Why an output action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum OutputError {
    #[error("universe {universe} is outside 1 to {SACN_MAX_UNIVERSE}")]
    BadUniverse { universe: u16 },
    #[error("universe {universe} already goes out")]
    UniverseTaken { universe: u16 },
    #[error("universe {universe} doesn't go out")]
    NoSuchUniverse { universe: u16 },
    #[error("a rate of {hz} Hz is outside what DMX carries (above 0, at most {MAX_HZ}, keep-alive no faster than the rate)")]
    BadRate { hz: f32 },
    #[error("universe {universe} needs sACN, Art-Net or both")]
    NoProtocol { universe: u16 },
    #[error("universe {universe} has one protocol twice")]
    TwoOfOneProtocol { universe: u16 },
    #[error("an sACN priority is 0 to {SACN_MAX_PRIORITY}, not {priority}")]
    BadPriority { priority: u8 },
    #[error("Art-Net {net}:{subnet}:{universe} is outside net 0-127, subnet 0-15, universe 0-15")]
    BadPortAddress { net: u8, subnet: u8, universe: u8 },
}

/// One frame offered: the levels of some universes, at a time of the
/// sender's clock (seconds, only ever going forward).
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub at: f64,
    pub universes: Vec<(u16, Levels)>,
}

/// The rate rule for one universe (the old `RateLimiter`, `dmx-artnet`):
/// whether a frame goes out now.
#[derive(Debug, Clone, PartialEq)]
pub struct Limiter {
    min_interval: f64,
    keepalive: f64,
    last_sent: Option<f64>,
    last: Option<Levels>,
    pending: bool,
}

impl Limiter {
    /// A changed frame at most `max_hz` times a second, an unchanged one
    /// at least `keepalive_hz` times; a rate that isn't a positive number
    /// is the default.
    #[must_use]
    pub fn new(max_hz: f32, keepalive_hz: f32) -> Limiter {
        let positive = |hz: f32, default: f32| if hz.is_finite() && hz > 0.0 { hz } else { default };
        Limiter {
            min_interval: 1.0 / f64::from(positive(max_hz, MAX_HZ)),
            keepalive: 1.0 / f64::from(positive(keepalive_hz, KEEPALIVE_HZ)),
            last_sent: None,
            last: None,
            pending: false,
        }
    }

    /// Whether `levels` go out at `now`; if so, they're remembered as sent.
    /// A change that couldn't go out yet stays owed until the window
    /// opens, even if the next frame equals the last one sent.
    pub fn should_send(&mut self, levels: &Levels, now: f64) -> bool {
        self.pending |= self.last.as_ref() != Some(levels);
        let send = match self.last_sent {
            None => true,
            Some(last) => {
                let since = now - last;
                (self.pending && since >= self.min_interval) || since >= self.keepalive
            }
        };
        if send {
            self.last_sent = Some(now);
            self.last = Some(*levels);
            self.pending = false;
        }
        send
    }

    /// Forget what was sent, so the next frame goes out regardless.
    pub fn reset(&mut self) {
        self.last_sent = None;
        self.last = None;
        self.pending = false;
    }
}

/// One universe's state, as the desk shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UniverseStatus {
    pub universe: u16,
    /// The protocols actually going out (a socket that wouldn't open isn't).
    pub protocols: Vec<Protocol>,
    /// Frames sent since the output appeared.
    pub sent: u64,
}

/// What the sender is doing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutputStatus {
    pub enabled: bool,
    pub universes: Vec<UniverseStatus>,
    /// Problems, each once (a socket that won't bind, a node that's gone):
    /// status, never a crash (`r[dmx.output-toggle]`).
    pub errors: Vec<String>,
}

/// The DMX sender, as everything outside it sees it: the engine's output
/// stage, the patch screen, the stage's loopback, a test.
#[architect::service(fake)]
pub trait DmxOut {
    /// Change the outputs. **Every** front end comes through here.
    #[traced(name = "action", record(action))]
    fn execute(&self, action: OutputAction) -> Result<(), OutputError>;

    /// The outputs as they are.
    #[traced(skip)]
    fn outputs(&self) -> Outputs;

    /// Offer a frame: each enabled universe in it goes out if its
    /// [`Limiter`] says so. A universe with no output is ignored.
    #[traced(skip)]
    fn send(&self, frame: Frame);

    /// The levels `universe` last sent, if it has sent any.
    #[traced(skip)]
    fn last_sent(&self, universe: u16) -> Option<Levels>;

    #[traced(skip)]
    fn status(&self) -> OutputStatus;
}

/// What anyone can ask the outputs without changing them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum OutputRead {
    /// Every universe that goes out, how, and whether output is on
    /// ([`DmxOut::outputs`]).
    ListOutputs,
    /// What each universe last did on the wire ([`DmxOut::status`]).
    OutputStatus,
}

/// The JSON Schema of [`OutputRead`].
pub fn read_schema() -> schemars::Schema {
    schemars::schema_for!(OutputRead)
}

/// The JSON Schema of [`OutputAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(OutputAction)
}

#[cfg(test)]
mod tests;
