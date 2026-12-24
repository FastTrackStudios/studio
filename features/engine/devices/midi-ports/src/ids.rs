//! A port's id: its direction and lasting name (`in:IAC Bus 1`), a second
//! port of the same lasting name numbered (`in:IAC Bus 1 (2)`).
//!
//! Names are all every backend keeps when a device is plugged back in, so
//! two identical devices can be told apart only by number. The numbers
//! follow two rules, so that settings stay with the device they were made
//! for as far as names allow:
//! - a port keeps its id for as long as it stays plugged in (the backend's
//!   handle on it is the same from one listing to the next, and so is its
//!   name), even when an identical one before it goes away;
//! - a port plugged in takes the lowest number free for its name.
//!
//! So the same device unplugged and plugged back in gets its id back, and
//! of two identical devices the one plugged in first is `…`, the second
//! `… (2)`. The limit: unplug both and plug them back in the other order,
//! and each gets the other's id (and settings): nothing the platforms
//! report tells them apart.

use std::collections::BTreeMap;

use midi_device::{Direction, PortId};

/// The id of the `n`th port (from 1) of lasting name `name`.
fn numbered(direction: Direction, name: &str, n: u32) -> PortId {
    let prefix = match direction {
        Direction::Input => "in",
        Direction::Output => "out",
    };
    match n {
        1 => PortId(format!("{prefix}:{name}")),
        n => PortId(format!("{prefix}:{name} ({n})")),
    }
}

/// Whether `id` is one of the ids of lasting name `name`.
fn is_named(id: &PortId, direction: Direction, name: &str) -> bool {
    let base = numbered(direction, name, 1).0;
    id.0 == base
        || id
            .0
            .strip_prefix(&base)
            .and_then(|rest| rest.strip_prefix(" (")?.strip_suffix(')'))
            .is_some_and(|n| n.parse::<u32>().is_ok_and(|n| n > 1))
}

/// Ids for the ports listed now, each `(handle, lasting name)` (the
/// backend's handle on a port while it's plugged in), in the order listed;
/// `before` is the last listing's ids by handle.
pub fn assign(direction: Direction, ports: &[(&str, &str)], before: &BTreeMap<String, PortId>) -> Vec<PortId> {
    let mut ids: Vec<Option<PortId>> = vec![None; ports.len()];
    for (at, (handle, name)) in ports.iter().enumerate() {
        let Some(id) = before.get(*handle) else { continue };
        if is_named(id, direction, name) && !ids.contains(&Some(id.clone())) {
            ids[at] = Some(id.clone());
        }
    }
    for (at, (_, name)) in ports.iter().enumerate() {
        if ids[at].is_some() {
            continue;
        }
        let free = (1..)
            .map(|n| numbered(direction, name, n))
            .find(|id| !ids.contains(&Some(id.clone())))
            .expect("a number is free");
        ids[at] = Some(free);
    }
    ids.into_iter().map(|id| id.expect("every port has an id")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(ids: Vec<PortId>) -> Vec<String> {
        ids.into_iter().map(|id| id.0).collect()
    }

    #[test]
    fn a_port_s_id_is_its_direction_and_lasting_name_a_second_numbered() {
        let ids = assign(
            Direction::Input,
            &[("1", "IAC Bus 1"), ("2", "Ratio 3:2"), ("3", "IAC Bus 1")],
            &BTreeMap::new(),
        );
        assert_eq!(strings(ids), ["in:IAC Bus 1", "in:Ratio 3:2", "in:IAC Bus 1 (2)"]);
        let ids = assign(Direction::Output, &[("1", "IAC Bus 1")], &BTreeMap::new());
        assert_eq!(strings(ids), ["out:IAC Bus 1"]);
    }

    #[test]
    fn a_device_plugged_back_in_gets_its_id_back_under_a_new_handle() {
        let first = assign(Direction::Input, &[("24:0", "Keys:Keys MIDI 1")], &BTreeMap::new());
        let again = assign(Direction::Input, &[("28:0", "Keys:Keys MIDI 1")], &BTreeMap::new());
        assert_eq!(first, again);
    }

    #[test]
    fn of_two_identical_devices_the_one_left_keeps_its_id_and_the_one_back_gets_its_own() {
        let both = [("24:0", "Keys"), ("28:0", "Keys")];
        let ids = assign(Direction::Input, &both, &BTreeMap::new());
        assert_eq!(strings(ids.clone()), ["in:Keys", "in:Keys (2)"]);
        let present: BTreeMap<String, PortId> = both.iter().map(|(handle, _)| handle.to_string()).zip(ids).collect();
        // The first unplugged: the second keeps `(2)`.
        let left = assign(Direction::Input, &[("28:0", "Keys")], &present);
        assert_eq!(strings(left.clone()), ["in:Keys (2)"]);
        // The first plugged back in under a new handle, listed after it.
        let present: BTreeMap<String, PortId> = [("28:0".to_string(), left[0].clone())].into();
        let back = assign(Direction::Input, &[("28:0", "Keys"), ("32:0", "Keys")], &present);
        assert_eq!(strings(back), ["in:Keys (2)", "in:Keys"]);
    }

    #[test]
    fn a_handle_given_to_another_port_doesn_t_carry_the_old_id() {
        let present: BTreeMap<String, PortId> = [("2".to_string(), PortId::from("in:Keys"))].into();
        let ids = assign(Direction::Input, &[("2", "Pads")], &present);
        assert_eq!(strings(ids), ["in:Pads"]);
        assert!(!is_named(&PortId::from("in:Keys (1)"), Direction::Input, "Keys"));
        assert!(!is_named(&PortId::from("in:Keys (x)"), Direction::Input, "Keys"));
        assert!(is_named(&PortId::from("in:Keys (3)"), Direction::Input, "Keys"));
    }
}
