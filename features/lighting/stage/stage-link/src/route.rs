//! The viewer's place in each universe's DMX output.
//!
//! A universe has one output (`dmx_out::Outputs`), which may already send
//! somewhere: a desk on the network, a USB converter, `--dmx-to`. The
//! viewer is one more sACN unicast destination on it, `127.0.0.1:<port>`,
//! added beside whatever is there and taken out leaving it exactly as it
//! was. An output that was only ever the viewer's goes when the viewer does.

use dmx_out::{Destination, Output, OutputAction, OutputKind, Outputs, Sacn};

/// The viewer on this machine, listening on `port`.
#[must_use]
pub const fn loopback(port: u16) -> Destination {
    Destination { ip: [127, 0, 0, 1], port }
}

/// What makes `universe` reach `to` as well, if it doesn't yet.
#[must_use]
pub fn route(outputs: &Outputs, universe: u16, to: Destination) -> Option<OutputAction> {
    let Some(output) = outputs.get(universe) else {
        let sacn = Sacn {
            multicast: false,
            unicast: vec![to],
            ..Sacn::default()
        };
        return Some(OutputAction::AddOutput {
            output: Output::new(universe, OutputKind::Sacn(sacn)),
        });
    };
    let mut output = output.clone();
    match output.kinds.iter_mut().find_map(|kind| match kind {
        OutputKind::Sacn(sacn) => Some(sacn),
        OutputKind::Artnet(_) | OutputKind::Usb(_) => None,
    }) {
        Some(sacn) if sacn.unicast.contains(&to) => return None,
        Some(sacn) => sacn.unicast.push(to),
        None => output.kinds.push(OutputKind::Sacn(Sacn {
            multicast: false,
            unicast: vec![to],
            ..Sacn::default()
        })),
    }
    Some(OutputAction::ReplaceOutput { output })
}

/// What takes `to` out of `universe`'s output, leaving the rest as it is;
/// the output itself when `to` was all it sent to.
#[must_use]
pub fn unroute(outputs: &Outputs, universe: u16, to: Destination) -> Option<OutputAction> {
    let mut output = outputs.get(universe)?.clone();
    let mut found = false;
    output.kinds.retain_mut(|kind| match kind {
        OutputKind::Sacn(sacn) if sacn.unicast.contains(&to) => {
            found = true;
            sacn.unicast.retain(|d| *d != to);
            sacn.multicast || !sacn.unicast.is_empty()
        }
        OutputKind::Sacn(_) | OutputKind::Artnet(_) | OutputKind::Usb(_) => true,
    });
    if !found {
        return None;
    }
    Some(if output.kinds.is_empty() {
        OutputAction::RemoveOutput { universe }
    } else {
        OutputAction::ReplaceOutput { output }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dmx_out::{Artnet, OutputAction::*};

    fn apply(outputs: &Outputs, action: Option<OutputAction>) -> Outputs {
        outputs.apply(&action.expect("something to do")).expect("the outputs take it")
    }

    #[test]
    fn a_universe_nothing_sent_gets_an_output_of_the_viewers_own_and_loses_it_after() {
        let none = Outputs::default();
        let routed = apply(&none, route(&none, 3, loopback(50_000)));
        let OutputKind::Sacn(sacn) = &routed.get(3).unwrap().kinds[0] else {
            panic!("sACN")
        };
        assert_eq!(
            (sacn.multicast, sacn.unicast.as_slice()),
            (false, [loopback(50_000)].as_slice()),
            "to the viewer alone, not the network"
        );
        assert_eq!(route(&routed, 3, loopback(50_000)), None, "routed once");
        assert!(matches!(unroute(&routed, 3, loopback(50_000)), Some(RemoveOutput { universe: 3 })));
        assert_eq!(apply(&routed, unroute(&routed, 3, loopback(50_000))), none);
    }

    #[test]
    fn a_universe_going_elsewhere_keeps_going_there_and_comes_back_as_it_was() {
        let desk = Output::new(
            1,
            OutputKind::Sacn(Sacn {
                unicast: vec![Destination {
                    ip: [10, 0, 0, 9],
                    port: 5568,
                }],
                ..Sacn::default()
            }),
        );
        let artnet = Output::new(
            2,
            OutputKind::Artnet(Artnet {
                net: 0,
                subnet: 0,
                universe: 1,
                broadcast: true,
                unicast: Vec::new(),
            }),
        );
        let before = [desk, artnet]
            .into_iter()
            .fold(Outputs::default(), |outputs, output| outputs.apply(&AddOutput { output }).unwrap());
        let with = apply(&before, route(&before, 1, loopback(40_001)));
        let with = apply(&with, route(&with, 2, loopback(40_001)));
        let OutputKind::Sacn(sacn) = &with.get(1).unwrap().kinds[0] else {
            panic!("sACN")
        };
        assert_eq!(sacn.unicast.len(), 2, "the desk and the viewer");
        assert!(sacn.multicast, "multicast as it was");
        assert_eq!(with.get(2).unwrap().kinds.len(), 2, "Art-Net and sACN to the viewer");
        let after = apply(&with, unroute(&with, 1, loopback(40_001)));
        let after = apply(&after, unroute(&after, 2, loopback(40_001)));
        assert_eq!(after, before);
        assert_eq!(unroute(&after, 1, loopback(40_001)), None, "nothing of the viewer's left");
    }

    #[test]
    fn a_new_viewer_port_is_another_destination() {
        let none = Outputs::default();
        let first = apply(&none, route(&none, 1, loopback(40_001)));
        let both = apply(&first, route(&first, 1, loopback(40_002)));
        let gone = apply(&both, unroute(&both, 1, loopback(40_001)));
        let OutputKind::Sacn(sacn) = &gone.get(1).unwrap().kinds[0] else {
            panic!("sACN")
        };
        assert_eq!(sacn.unicast, [loopback(40_002)]);
    }
}
