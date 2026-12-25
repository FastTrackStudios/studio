//! [`dmx_out::DmxOut`] over the [`Sender`], with the sender's internals as
//! they were. The outputs live here as the contract's [`Outputs`]; a change
//! to them binds a new `Sender` for the new [`OutputConfig`] (the old one
//! is stopped first, so sACN receivers are told a universe is gone). The
//! desk toggle goes straight to [`Sender::set_enabled`]. Frames are counted
//! and kept through the sender's loopback [`Sink`], which sees exactly
//! what passed the rate limiter, and offers it to the universe's USB port
//! ([`UsbPorts`]), whose links outlive a rebind when their port's settings
//! didn't change.

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use dmx_out::{Destination, DmxOut, Frame, Levels, OutputAction, OutputError, OutputKind, OutputStatus, Outputs, UniverseStatus};

use crate::usb::{NoPorts, Offering, UsbPorts, link::Ports, serial::SystemPorts};
use crate::{ArtnetOutput, BindAddrs, OutputConfig, Protocol, SacnOutput, Sender, UniverseOutput, default_broadcast_addr};

/// What went out per universe: how many frames, and the last.
type Sent = Arc<Mutex<BTreeMap<u16, (u64, Levels)>>>;

struct State {
    outputs: Outputs,
    sender: Sender,
}

/// The real DMX sender, as the service.
pub struct ArtnetOut {
    addrs: BindAddrs,
    /// The clock a frame's `at` counts from.
    start: Instant,
    sent: Sent,
    usb: UsbPorts,
    state: Mutex<State>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn socket(destination: &Destination) -> SocketAddr {
    let [a, b, c, d] = destination.ip;
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(a, b, c, d)), destination.port)
}

/// The sender's configuration for the contract's outputs.
#[must_use]
pub fn config_of(outputs: &Outputs) -> OutputConfig {
    let universes = outputs
        .all()
        .map(|output| {
            let mut universe = UniverseOutput {
                enabled: output.enabled,
                sacn: None,
                artnet: None,
                usb: None,
                max_hz: output.max_hz,
                keepalive_hz: output.keepalive_hz,
            };
            for kind in &output.kinds {
                match kind {
                    OutputKind::Sacn(sacn) => {
                        universe.sacn = Some(SacnOutput {
                            priority: sacn.priority,
                            unicast: sacn.unicast.iter().map(socket).collect(),
                            multicast: sacn.multicast,
                        });
                    }
                    OutputKind::Artnet(art) => {
                        universe.artnet = Some(ArtnetOutput {
                            net: art.net,
                            subnet: art.subnet,
                            universe: art.universe,
                            unicast: art.unicast.iter().map(socket).collect(),
                            broadcast: art.broadcast,
                            broadcast_addr: default_broadcast_addr(),
                        });
                    }
                    OutputKind::Usb(usb) => universe.usb = Some(usb.clone()),
                }
            }
            (output.universe, universe)
        })
        .collect();
    OutputConfig { universes }
}

impl ArtnetOut {
    /// A sender named `source` (its sACN CID comes from the name) with no
    /// outputs yet, binding at `addrs` (the defaults are a real rig's) and
    /// sending to the machine's USB serial ports.
    #[must_use]
    pub fn new(source: &str, addrs: BindAddrs) -> ArtnetOut {
        ArtnetOut::with_ports(source, addrs, Arc::new(SystemPorts))
    }

    /// [`ArtnetOut::new`], with the USB ports found in `ports`.
    #[must_use]
    pub fn with_ports(source: &str, addrs: BindAddrs, ports: Arc<dyn Ports>) -> ArtnetOut {
        let sent: Sent = Arc::default();
        let outputs = Outputs::default();
        let usb = UsbPorts::new(ports);
        let sender = Self::bind(&outputs, source, addrs, &sent, usb.offering());
        ArtnetOut {
            addrs,
            start: Instant::now(),
            sent,
            usb,
            state: Mutex::new(State { outputs, sender }),
        }
    }

    /// Bound to loopback on ports the system picks, and opening no USB
    /// port: for tests.
    #[must_use]
    pub fn loopback(source: &str) -> ArtnetOut {
        let any = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        ArtnetOut::with_ports(source, BindAddrs { sacn: any, artnet: any }, Arc::new(NoPorts))
    }

    fn bind(outputs: &Outputs, source: &str, addrs: BindAddrs, sent: &Sent, usb: Offering) -> Sender {
        let counts = Arc::clone(sent);
        // Its loopback offers to whatever USB ports run, so it outlives a
        // change of outputs.
        let sender = Sender::bind_at(config_of(outputs), source, addrs).with_sink(Box::new(move |universe: u16, data: &[u8; 512]| {
            usb.offer(universe, data);
            let mut counts = lock(&counts);
            let entry = counts.entry(universe).or_insert((0, [0; 512]));
            entry.0 += 1;
            entry.1 = *data;
        }));
        sender.set_enabled(outputs.enabled);
        sender
    }
}

impl DmxOut for ArtnetOut {
    fn execute(&self, action: OutputAction) -> Result<(), OutputError> {
        let mut state = lock(&self.state);
        let next = state.outputs.apply(&action)?;
        if matches!(action, OutputAction::SetBlind { .. }) {
            return Ok(());
        }
        self.usb.follow(&next);
        if let OutputAction::SetEnabled { enabled } = action {
            // Off, every node is told, and lets go at once.
            if enabled {
                state.sender.restart();
            } else {
                state.sender.stop();
            }
        } else {
            state.sender.reconfigure(config_of(&next), self.addrs);
            // A universe that's gone or changed starts its count afresh.
            lock(&self.sent).retain(|universe, _| next.get(*universe) == state.outputs.get(*universe));
        }
        state.outputs = next;
        Ok(())
    }

    fn outputs(&self) -> Outputs {
        lock(&self.state).outputs.clone()
    }

    fn send(&self, frame: Frame) {
        let at = self.start + Duration::from_secs_f64(frame.at.max(0.0));
        let universes: HashMap<u16, [u8; 512]> = frame.universes.into_iter().collect();
        lock(&self.state).sender.send(&universes, at);
    }

    fn last_sent(&self, universe: u16) -> Option<Levels> {
        lock(&self.sent).get(&universe).map(|(_, levels)| *levels)
    }

    fn status(&self) -> OutputStatus {
        let status = lock(&self.state).sender.status();
        let sent = lock(&self.sent);
        let mut errors = status.errors;
        let universes = status
            .per_universe
            .iter()
            .map(|u| {
                let mut protocols: Vec<dmx_out::Protocol> = u
                    .protocols
                    .iter()
                    .map(|p| match p {
                        Protocol::Sacn => dmx_out::Protocol::Sacn,
                        Protocol::Artnet => dmx_out::Protocol::Artnet,
                    })
                    .collect();
                let usb = self.usb.status(u.universe).map(|(port, error)| {
                    if port.connected {
                        protocols.push(dmx_out::Protocol::Usb);
                    }
                    errors.extend(error);
                    port
                });
                UniverseStatus {
                    universe: u.universe,
                    protocols,
                    sent: sent.get(&u.universe).map_or(0, |(count, _)| *count),
                    usb,
                }
            })
            .collect();
        OutputStatus {
            enabled: status.enabled,
            blind: false,
            universes,
            errors,
        }
    }
}
