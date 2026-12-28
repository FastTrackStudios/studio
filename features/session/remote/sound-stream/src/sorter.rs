//! Puts packets that came by two ways in order again.
//!
//! On a direct line home sends each packet at once, on its own, where it may
//! be lost or overtaken, and again a moment later in the stream, where it
//! can't be. Whichever copy comes first is heard; a lost one costs a moment
//! and not a round trip.

use std::collections::BTreeMap;

use crate::Packet;

/// Packets kept while an earlier one is waited for: four seconds of them.
const MOST_AHEAD: usize = 800;

#[derive(Default)]
pub struct Sorter {
    /// The frame that's handed on next; none before the first packet.
    next: Option<u64>,
    /// What came before its turn.
    ahead: BTreeMap<u64, Packet>,
}

impl Sorter {
    /// `packet` came in the stream: all before it that's still to come has
    /// come. Those whose turn it is go onto the end of `ready`.
    pub fn in_order(&mut self, packet: Packet, ready: &mut impl Extend<Packet>) {
        if self.next.is_some_and(|next| packet.end() <= next) {
            return;
        }
        // Everything ahead and before it is played now: home sent nothing else.
        let after = self.ahead.split_off(&packet.clock);
        let before = std::mem::replace(&mut self.ahead, after);
        for packet in before.into_values().chain([packet]) {
            self.hand_on(packet, ready);
        }
        self.follow(ready);
    }

    /// `packet` came on its own. Nothing is heard before the stream's first.
    pub fn alone(&mut self, packet: Packet, ready: &mut impl Extend<Packet>) {
        if self.next.is_some_and(|next| packet.end() <= next) {
            return;
        }
        if self.ahead.len() < MOST_AHEAD {
            self.ahead.insert(packet.clock, packet);
        }
        self.follow(ready);
    }

    /// Those that follow straight on.
    fn follow(&mut self, ready: &mut impl Extend<Packet>) {
        while let Some(next) = self.next
            && let Some(first) = self.ahead.first_entry()
            && *first.key() <= next
        {
            let packet = first.remove();
            self.hand_on(packet, ready);
        }
    }

    fn hand_on(&mut self, packet: Packet, ready: &mut impl Extend<Packet>) {
        // Home cuts both copies alike, so one is whole or has been heard.
        if self.next.is_none_or(|next| packet.clock >= next) {
            self.next = Some(packet.end());
            ready.extend([packet]);
        }
    }
}
