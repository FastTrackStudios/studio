//! The DMX output service's promises, as tests any [`DmxOut`] can run. An
//! implementation runs them all with one line in a test file:
//!
//! ```ignore
//! dmx_out_conformance::suite!(|| my_sender());
//! ```
//!
//! Outputs are sent by unicast to a socket the promise binds on loopback
//! (`127.0.0.1`, a port the system picks) and holds while it runs, with
//! multicast and broadcast off: nothing leaves the machine. A USB output
//! names a port no machine has ([`no_such_port`]), so a real sender looks
//! for it and finds nothing: what the promises check is the rule a USB
//! output shares with the others, never the wire. A fake that
//! sends nothing keeps the same promises; frames are counted through the
//! service, never read off the wire. Times are the frame's own, so nothing
//! sleeps.

use std::net::{Ipv4Addr, UdpSocket};

use dmx_out::{
    Artnet, CHANNELS, Destination, DmxOut, Frame, Levels, Output, OutputAction, OutputError, OutputKind, Protocol, Sacn, Usb, UsbDevice,
};

/// A loopback socket for outputs to send to (private: the promises
/// make their own), so a real sender's packets
/// land somewhere and come back as nothing.
struct Receiver(UdpSocket);

impl Receiver {
    /// # Panics
    /// If loopback can't be bound: the machine has no network stack.
    #[must_use]
    fn new() -> Receiver {
        Receiver(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port"))
    }

    /// Where to send to.
    #[must_use]
    fn destination(&self) -> Destination {
        let port = self.0.local_addr().expect("a bound socket has an address").port();
        Destination { ip: [127, 0, 0, 1], port }
    }

    /// `universe` by sACN to this socket only.
    #[must_use]
    fn sacn(&self, universe: u16) -> Output {
        Output::new(
            universe,
            OutputKind::Sacn(Sacn {
                multicast: false,
                unicast: vec![self.destination()],
                ..Sacn::default()
            }),
        )
    }

    /// `universe` by Art-Net (port address 0:0:`universe - 1`) to this
    /// socket only.
    #[must_use]
    fn artnet(&self, universe: u16) -> Output {
        Output::new(
            universe,
            OutputKind::Artnet(Artnet {
                net: 0,
                subnet: 0,
                universe: u8::try_from(universe.saturating_sub(1) % 16).expect("under 16"),
                broadcast: false,
                unicast: vec![self.destination()],
            }),
        )
    }
}

/// A USB port by a serial number no converter has.
fn no_such_port(name: &str) -> UsbDevice {
    UsbDevice::Serial(format!("dmx-out-conformance-{name}"))
}

fn usb(universe: u16, port: &str) -> Output {
    Output::new(universe, OutputKind::Usb(Usb::new(no_such_port(port))))
}

fn levels(level: u8) -> Levels {
    [level; CHANNELS]
}

fn frame(at: f64, universes: &[(u16, u8)]) -> Frame {
    Frame {
        at,
        universes: universes.iter().map(|&(u, level)| (u, levels(level))).collect(),
    }
}

fn sent<S: DmxOut>(out: &S, universe: u16) -> u64 {
    out.status().universes.iter().find(|u| u.universe == universe).map_or(0, |u| u.sent)
}

fn add<S: DmxOut>(out: &S, output: Output) {
    out.execute(OutputAction::AddOutput { output }).expect("a good output is accepted");
}

/// It starts with no outputs, on, sending nothing.
pub fn it_starts_with_no_outputs<S: DmxOut>(new: impl Fn() -> S) {
    let out = new();
    assert_eq!(out.outputs().all().count(), 0);
    assert!(out.outputs().enabled);
    assert!(out.status().universes.is_empty());
    out.send(frame(0.0, &[(1, 255)]));
    assert_eq!(out.last_sent(1), None, "a universe with no output is ignored");
}

/// An output added is there, by its protocols; removed, it's gone.
pub fn outputs_appear_and_disappear<S: DmxOut>(new: impl Fn() -> S) {
    let (out, rx) = (new(), Receiver::new());
    add(&out, rx.sacn(1));
    add(&out, rx.artnet(2));
    assert_eq!(out.outputs().all().map(|o| o.universe).collect::<Vec<_>>(), [1, 2]);
    let protocols: Vec<(u16, Vec<Protocol>)> = out.status().universes.iter().map(|u| (u.universe, u.protocols.clone())).collect();
    assert_eq!(protocols, [(1, vec![Protocol::Sacn]), (2, vec![Protocol::Artnet])]);
    out.execute(OutputAction::RemoveOutput { universe: 1 }).expect("it's there");
    assert_eq!(out.outputs().all().map(|o| o.universe).collect::<Vec<_>>(), [2]);
    assert_eq!(out.status().universes.len(), 1);
}

/// A refused action says why and changes nothing.
pub fn a_refused_action_changes_nothing<S: DmxOut>(new: impl Fn() -> S) {
    let (out, rx) = (new(), Receiver::new());
    add(&out, rx.sacn(1));
    let before = out.outputs();
    assert_eq!(
        out.execute(OutputAction::AddOutput { output: rx.sacn(1) }),
        Err(OutputError::UniverseTaken { universe: 1 })
    );
    assert_eq!(
        out.execute(OutputAction::AddOutput { output: rx.sacn(0) }),
        Err(OutputError::BadUniverse { universe: 0 })
    );
    assert_eq!(
        out.execute(OutputAction::RemoveOutput { universe: 7 }),
        Err(OutputError::NoSuchUniverse { universe: 7 })
    );
    assert_eq!(out.outputs(), before);
}

/// A frame goes out on the universes that have outputs, and what went out
/// is what was offered.
pub fn a_frame_goes_out_where_there_is_an_output<S: DmxOut>(new: impl Fn() -> S) {
    let (out, rx) = (new(), Receiver::new());
    add(&out, rx.sacn(1));
    let mut ramp = [0_u8; CHANNELS];
    for (i, level) in ramp.iter_mut().enumerate() {
        *level = u8::try_from(i % 256).expect("under 256");
    }
    out.send(Frame {
        at: 0.0,
        universes: vec![(1, ramp), (2, levels(9))],
    });
    assert_eq!(out.last_sent(1), Some(ramp));
    assert_eq!(out.last_sent(2), None);
    assert_eq!(sent(&out, 1), 1);
}

/// A changed frame goes out at most `max_hz` times a second; an unchanged
/// one is kept alive at `keepalive_hz` (`r[dmx.rate]`).
pub fn frames_are_rate_limited_and_kept_alive<S: DmxOut>(new: impl Fn() -> S) {
    let (out, rx) = (new(), Receiver::new());
    add(&out, rx.sacn(1));
    // A new level every millisecond for 100 ms at 44 Hz: frames at 0 and
    // then each time the 1/44 s window opens.
    for ms in 0..100_u32 {
        out.send(frame(f64::from(ms) / 1000.0, &[(1, u8::try_from(ms).expect("under 256"))]));
    }
    let after_changes = sent(&out, 1);
    assert_eq!(after_changes, 5, "0, 23, 46, 69 and 92 ms");
    // The last change (99) is still owed and goes at 0.2 s, and twice more in
    // case it was lost; then the same level, offered every 0.3 s to 2 s, is
    // kept alive once: at 2 s.
    for step in 0..7_u32 {
        out.send(frame(0.2 + f64::from(step) * 0.3, &[(1, 99)]));
    }
    assert_eq!(sent(&out, 1), after_changes + 4);
}

/// Off at the desk, nothing goes out; back on, every universe goes at once.
pub fn the_desk_toggle_silences_and_resends<S: DmxOut>(new: impl Fn() -> S) {
    let (out, rx) = (new(), Receiver::new());
    add(&out, rx.sacn(1));
    out.send(frame(0.0, &[(1, 10)]));
    out.execute(OutputAction::SetEnabled { enabled: false }).expect("always");
    out.send(frame(5.0, &[(1, 20)]));
    assert_eq!(sent(&out, 1), 1);
    assert_eq!(out.last_sent(1), Some(levels(10)));
    out.execute(OutputAction::SetEnabled { enabled: true }).expect("always");
    out.send(frame(5.001, &[(1, 20)]));
    assert_eq!(out.last_sent(1), Some(levels(20)), "sent at once, not after the window");
}

/// A disabled universe sends nothing; the others carry on.
pub fn a_disabled_universe_sends_nothing<S: DmxOut>(new: impl Fn() -> S) {
    let (out, rx) = (new(), Receiver::new());
    add(&out, rx.sacn(1));
    add(&out, rx.artnet(2));
    out.execute(OutputAction::SetUniverseEnabled {
        universe: 1,
        enabled: false,
    })
    .expect("it's there");
    out.send(frame(0.0, &[(1, 5), (2, 6)]));
    assert_eq!(out.last_sent(1), None);
    assert_eq!(out.last_sent(2), Some(levels(6)));
}

/// A USB output is there beside the network ones, with its port's state in
/// the status; removed, it's gone.
pub fn a_usb_output_appears_with_its_port<S: DmxOut>(new: impl Fn() -> S) {
    let (out, rx) = (new(), Receiver::new());
    add(&out, rx.sacn(1));
    add(&out, usb(2, "appears"));
    assert_eq!(out.outputs().all().map(|o| o.universe).collect::<Vec<_>>(), [1, 2]);
    let status = out.status();
    let port = status.universes.iter().find(|u| u.universe == 2).expect("universe 2 is listed");
    assert!(port.usb.is_some(), "a USB output says how its port is");
    assert!(status.universes.iter().find(|u| u.universe == 1).is_some_and(|u| u.usb.is_none()));
    out.execute(OutputAction::RemoveOutput { universe: 2 }).expect("it's there");
    assert!(out.status().universes.iter().all(|u| u.universe != 2));
}

/// One port carries one universe: a second universe on it is refused.
pub fn one_usb_port_carries_one_universe<S: DmxOut>(new: impl Fn() -> S) {
    let out = new();
    add(&out, usb(1, "taken"));
    assert_eq!(
        out.execute(OutputAction::AddOutput { output: usb(2, "taken") }),
        Err(OutputError::UsbDeviceTaken { universe: 1 })
    );
    assert_eq!(out.outputs().all().count(), 1);
}

/// A USB output keeps the same rate rule as the network ones
/// (`r[dmx.rate]`): what goes to its port is what passed the limiter.
pub fn a_usb_output_shares_the_rate_rule<S: DmxOut>(new: impl Fn() -> S) {
    let out = new();
    add(&out, usb(1, "rate"));
    for ms in 0..100_u32 {
        out.send(frame(f64::from(ms) / 1000.0, &[(1, u8::try_from(ms).expect("under 256"))]));
    }
    assert_eq!(sent(&out, 1), 5, "0, 23, 46, 69 and 92 ms");
    assert_eq!(out.last_sent(1), Some(levels(92)));
    for step in 0..7_u32 {
        out.send(frame(0.2 + f64::from(step) * 0.3, &[(1, 99)]));
    }
    assert_eq!(sent(&out, 1), 9);
    assert_eq!(out.last_sent(1), Some(levels(99)));
}

/// Off at the desk, nothing goes to a USB port either.
pub fn the_desk_toggle_holds_a_usb_port<S: DmxOut>(new: impl Fn() -> S) {
    let out = new();
    add(&out, usb(1, "toggle"));
    out.send(frame(0.0, &[(1, 10)]));
    out.execute(OutputAction::SetEnabled { enabled: false }).expect("always");
    out.send(frame(5.0, &[(1, 20)]));
    assert_eq!(sent(&out, 1), 1);
    assert_eq!(out.last_sent(1), Some(levels(10)));
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl DmxOut`.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The DMX output's promises (`dmx-out-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_starts_with_no_outputs() {
                $crate::it_starts_with_no_outputs($new);
            }

            #[test]
            fn outputs_appear_and_disappear() {
                $crate::outputs_appear_and_disappear($new);
            }

            #[test]
            fn a_refused_action_changes_nothing() {
                $crate::a_refused_action_changes_nothing($new);
            }

            #[test]
            fn a_frame_goes_out_where_there_is_an_output() {
                $crate::a_frame_goes_out_where_there_is_an_output($new);
            }

            #[test]
            fn frames_are_rate_limited_and_kept_alive() {
                $crate::frames_are_rate_limited_and_kept_alive($new);
            }

            #[test]
            fn the_desk_toggle_silences_and_resends() {
                $crate::the_desk_toggle_silences_and_resends($new);
            }

            #[test]
            fn a_disabled_universe_sends_nothing() {
                $crate::a_disabled_universe_sends_nothing($new);
            }

            #[test]
            fn a_usb_output_appears_with_its_port() {
                $crate::a_usb_output_appears_with_its_port($new);
            }

            #[test]
            fn one_usb_port_carries_one_universe() {
                $crate::one_usb_port_carries_one_universe($new);
            }

            #[test]
            fn a_usb_output_shares_the_rate_rule() {
                $crate::a_usb_output_shares_the_rate_rule($new);
            }

            #[test]
            fn the_desk_toggle_holds_a_usb_port() {
                $crate::the_desk_toggle_holds_a_usb_port($new);
            }
        }
    };
}
