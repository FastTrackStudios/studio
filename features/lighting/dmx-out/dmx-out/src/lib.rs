//! Sending DMX: universes of 512 levels, out of sACN, Art-Net or USB
//! outputs that come and go, at a bounded rate. Values, the rules for them,
//! and the service everything else holds.
//!
//! - [`Output`] and [`OutputKind`]: one universe on the wire, by sACN
//!   (E1.31: priority, multicast or unicast), Art-Net (port address,
//!   broadcast or unicast) and/or a USB serial port ([`Usb`]: an "Open DMX"
//!   converter, where the computer makes the break and the frame); its rate.
//!   The old `OutputConfig` / `UniverseOutput` (`dmx-artnet/src/proto.rs`),
//!   with the same defaults.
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

/// A USB port's steady frame rate by default: what this kind of converter
/// usually runs at, with room for the frame inside the period.
pub const USB_HZ: f32 = 40.0;
/// The break a USB port sends before each frame by default, in
/// microseconds: twice DMX512's least, for fixtures fussy about short ones.
pub const BREAK_US: u32 = 176;
/// The mark after break by default, in microseconds.
pub const MARK_US: u32 = 16;
/// The shortest break and mark a transmitter may send (DMX512-A: 92 µs and
/// 12 µs), and the longest this sender allows for either (a tenth of a
/// second: past that a fixture sees no signal).
pub const MIN_BREAK_US: u32 = 92;
pub const MIN_MARK_US: u32 = 12;
pub const MAX_TIMING_US: u32 = 100_000;
/// DMX512's line rate: 250 kbaud, 8 data bits, no parity, 2 stop bits.
pub const BAUD: u32 = 250_000;
/// Bits one slot takes on the line: start, 8 data, 2 stop.
pub const BITS_PER_SLOT: u32 = 11;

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

/// Which USB serial port: by the converter's serial number (so two never
/// swap when they're plugged in again), or by the port's path (a converter
/// with no serial number, or a name read off the machine).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UsbDevice {
    /// The USB serial number, as the converter reports it (`A10KXYZ1`).
    Serial(String),
    /// The port: `/dev/ttyUSB0` on Linux, `/dev/cu.usbserial-A10KXYZ1` on macOS.
    Path(String),
}

impl UsbDevice {
    /// A port as a person names it: `serial:<number>` for a serial number,
    /// anything else a path. Nothing named, none.
    #[must_use]
    pub fn named(text: &str) -> Option<UsbDevice> {
        let device = match text.strip_prefix("serial:") {
            Some(serial) => UsbDevice::Serial(serial.into()),
            None => UsbDevice::Path(text.into()),
        };
        (!device.is_empty()).then_some(device)
    }

    fn is_empty(&self) -> bool {
        match self {
            UsbDevice::Serial(name) | UsbDevice::Path(name) => name.is_empty(),
        }
    }
}

/// How one universe goes out of a USB serial port (an FTDI "Open DMX"
/// converter): the sender makes each frame itself, a break, a mark after
/// break, the start code and the 512 slots at 250 kbaud 8N2, at a steady
/// rate, sending the last frame again when nothing changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Usb {
    pub device: UsbDevice,
    /// Frames a second on the wire, steady. [`USB_HZ`] by default.
    #[serde(default = "usb_hz")]
    pub hz: f32,
    /// The break before each frame, in microseconds. [`BREAK_US`] by default.
    #[serde(default = "break_us")]
    pub break_us: u32,
    /// The mark after break, in microseconds. [`MARK_US`] by default.
    #[serde(default = "mark_us")]
    pub mark_us: u32,
}

const fn usb_hz() -> f32 {
    USB_HZ
}
const fn break_us() -> u32 {
    BREAK_US
}
const fn mark_us() -> u32 {
    MARK_US
}

impl Usb {
    /// `device` at the default rate and timing.
    #[must_use]
    pub const fn new(device: UsbDevice) -> Usb {
        Usb {
            device,
            hz: USB_HZ,
            break_us: BREAK_US,
            mark_us: MARK_US,
        }
    }

    /// Seconds one frame takes on the wire: the break, the mark, then the
    /// start code and 512 slots.
    #[must_use]
    pub fn frame_seconds(&self) -> f64 {
        let slots = 1.0 + f64::from(u16::try_from(CHANNELS).unwrap_or(u16::MAX));
        (f64::from(self.break_us) + f64::from(self.mark_us)) / 1e6 + slots * f64::from(BITS_PER_SLOT) / f64::from(BAUD)
    }

    /// Why this port's settings can't go out, if they can't.
    pub fn check(&self) -> Result<(), OutputError> {
        let (break_us, mark_us) = (self.break_us, self.mark_us);
        if !(MIN_BREAK_US..=MAX_TIMING_US).contains(&break_us) || !(MIN_MARK_US..=MAX_TIMING_US).contains(&mark_us) {
            return Err(OutputError::BadUsbTiming { break_us, mark_us });
        }
        if !(self.hz > 0.0 && self.hz <= MAX_HZ) {
            return Err(OutputError::BadRate { hz: self.hz });
        }
        let frame = self.frame_seconds();
        if 1.0 / f64::from(self.hz) < frame {
            #[expect(clippy::cast_possible_truncation, reason = "a rate under 44 Hz")]
            let most = (1.0 / frame) as f32;
            return Err(OutputError::UsbTooFast { hz: self.hz, most });
        }
        Ok(())
    }
}

/// The protocol a universe goes out by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutputKind {
    Sacn(Sacn),
    Artnet(Artnet),
    Usb(Usb),
}

/// Which protocol, without its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Sacn,
    Artnet,
    Usb,
}

impl OutputKind {
    #[must_use]
    pub const fn protocol(&self) -> Protocol {
        match self {
            OutputKind::Sacn(_) => Protocol::Sacn,
            OutputKind::Artnet(_) => Protocol::Artnet,
            OutputKind::Usb(_) => Protocol::Usb,
        }
    }

    /// The USB port this kind sends to, if it's one.
    #[must_use]
    pub const fn usb(&self) -> Option<&Usb> {
        match self {
            OutputKind::Usb(usb) => Some(usb),
            OutputKind::Sacn(_) | OutputKind::Artnet(_) => None,
        }
    }
}

/// One universe on the wire: by sACN, Art-Net, a USB port or any of them
/// together, at a rate.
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
                OutputKind::Usb(usb) if usb.device.is_empty() => return Err(OutputError::NoUsbDevice { universe }),
                OutputKind::Usb(usb) => usb.check()?,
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

    /// Another universe already sending to `output`'s USB port, if one is.
    fn port_taken(&self, output: &Output) -> Result<(), OutputError> {
        let ports = |o: &Output| {
            o.kinds
                .iter()
                .filter_map(OutputKind::usb)
                .map(|usb| usb.device.clone())
                .collect::<Vec<_>>()
        };
        let wanted = ports(output);
        match self
            .all()
            .find(|other| other.universe != output.universe && ports(other).iter().any(|port| wanted.contains(port)))
        {
            Some(other) => Err(OutputError::UsbDeviceTaken { universe: other.universe }),
            None => Ok(()),
        }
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
                self.port_taken(output)?;
                next.universes.insert(output.universe, output.clone());
            }
            OutputAction::ReplaceOutput { output } => {
                output.check()?;
                if !self.universes.contains_key(&output.universe) {
                    return Err(OutputError::NoSuchUniverse { universe: output.universe });
                }
                self.port_taken(output)?;
                next.universes.insert(output.universe, output.clone());
            }
            OutputAction::RemoveOutput { universe } => {
                next.universes
                    .remove(universe)
                    .ok_or(OutputError::NoSuchUniverse { universe: *universe })?;
            }
            OutputAction::SetUniverseEnabled { universe, enabled } => {
                next.universes
                    .get_mut(universe)
                    .ok_or(OutputError::NoSuchUniverse { universe: *universe })?
                    .enabled = *enabled;
            }
            OutputAction::SetEnabled { enabled } => next.enabled = *enabled,
            // The room's view, not the outputs: held where frames leave
            // the engine, never saved with them.
            OutputAction::SetBlind { .. } => {}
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
    /// Send a universe, or stop sending it while its output is kept.
    SetUniverseEnabled { universe: u16, enabled: bool },
    /// The desk toggle: nothing goes out while off, and every universe is
    /// sent again at once when it comes back on.
    SetEnabled { enabled: bool },
    /// Blind (`on`): the room's lights hold the frame going out now and
    /// don't change, while the show, the desk, the visualizer and every
    /// read of the lights go on with what would go out. Off: live again,
    /// over a short crossfade. Never remembered: every start is live. Not
    /// [`SetEnabled`](OutputAction::SetEnabled), which sends nothing at all.
    SetBlind { on: bool },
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
    #[error("universe {universe} needs sACN, Art-Net or a USB port")]
    NoProtocol { universe: u16 },
    #[error("universe {universe} has one protocol twice")]
    TwoOfOneProtocol { universe: u16 },
    #[error("an sACN priority is 0 to {SACN_MAX_PRIORITY}, not {priority}")]
    BadPriority { priority: u8 },
    #[error("Art-Net {net}:{subnet}:{universe} is outside net 0-127, subnet 0-15, universe 0-15")]
    BadPortAddress { net: u8, subnet: u8, universe: u8 },
    #[error("universe {universe}'s USB port needs a serial number or a path")]
    NoUsbDevice { universe: u16 },
    #[error("universe {universe} already sends to that USB port")]
    UsbDeviceTaken { universe: u16 },
    #[error("a break of {break_us} µs and a mark of {mark_us} µs are outside {MIN_BREAK_US} and {MIN_MARK_US} to {MAX_TIMING_US} µs")]
    BadUsbTiming { break_us: u32, mark_us: u32 },
    #[error("a USB frame doesn't fit {hz} Hz with that break and mark: at most {most:.1} Hz")]
    UsbTooFast { hz: f32, most: f32 },
    #[error("slots {from} for {count} are outside a universe's 1 to 512")]
    BadSlots { from: u16, count: u16 },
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
    /// Times the last frame is still to be sent again.
    repeats: u8,
}

/// How many times a changed frame is sent again, unchanged: a packet lost on
/// the way isn't known here, and a black out can't wait for the keep-alive.
pub const REPEATS: u8 = 2;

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
            repeats: 0,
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
                ((self.pending || self.repeats > 0) && since >= self.min_interval) || since >= self.keepalive
            }
        };
        if send {
            self.repeats = if self.pending { REPEATS } else { self.repeats.saturating_sub(1) };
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
    /// The USB port's own state, when the universe has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usb: Option<UsbStatus>,
}

/// A USB port's state: whether it's there, and what the wire lost.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UsbStatus {
    /// The port is open. Unplugged, it's `false`, the show keeps running,
    /// and the port is looked for again until it's back.
    pub connected: bool,
    /// The port found, the last time it was open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Frames written to the port since the output appeared.
    pub written: u64,
    /// Frame slots of the steady rate missed because a write stalled a
    /// whole period past its slot (a frame only a little late moves the
    /// clock instead).
    pub dropped: u64,
    /// What the last frame took, from its break to its last slot gone, in
    /// microseconds: 22,764 on the line at the default break and mark, the
    /// rest the driver's. Past `1 / hz`, the port runs slower than `hz`.
    #[serde(default)]
    pub frame_us: u32,
    /// Times the port came back after it went.
    pub reconnects: u64,
}

/// What the sender is doing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutputStatus {
    pub enabled: bool,
    /// Blind ([`OutputAction::SetBlind`]): the wire holds a parked frame.
    #[serde(default)]
    pub blind: bool,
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
    /// The bytes `universe` last sent ([`DmxOut::last_sent`]): what's on
    /// the wire after parks, encoding and the rate rule, so what a fixture
    /// receives. Slots `from` (1 to 512, 1 by default) for `count` (to the
    /// universe's end by default). Named `sent_frame`, not `frame`:
    /// `lights_read.frame` is the levels the show wants, before output.
    SentFrame {
        universe: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u16>,
    },
}

/// [`OutputRead::SentFrame`]'s answer: `levels[i]` is slot `from + i`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SentFrame {
    pub universe: u16,
    /// The first slot read, 1-based as a patch numbers it.
    pub from: u16,
    /// The levels last sent, or none when the universe hasn't sent a frame.
    pub levels: Option<Vec<u8>>,
}

/// The slots `from` for `count` of the frame `universe` last sent (`last`),
/// or why they're outside the universe.
///
/// # Errors
/// [`OutputError::BadSlots`]: `from` isn't 1 to 512, or `count` is 0 or
/// runs past slot 512.
pub fn sent_frame(universe: u16, from: Option<u16>, count: Option<u16>, last: Option<&Levels>) -> Result<SentFrame, OutputError> {
    let first = from.unwrap_or(1);
    let end = u16::try_from(CHANNELS).unwrap_or(u16::MAX);
    let count = count.unwrap_or_else(|| end.saturating_sub(first).saturating_add(1));
    let fits = (1..=end).contains(&first) && count > 0 && u32::from(first) + u32::from(count) - 1 <= u32::from(end);
    if !fits {
        return Err(OutputError::BadSlots { from: first, count });
    }
    let start = usize::from(first) - 1;
    Ok(SentFrame {
        universe,
        from: first,
        levels: last.map(|levels| levels[start..start + usize::from(count)].to_vec()),
    })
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
