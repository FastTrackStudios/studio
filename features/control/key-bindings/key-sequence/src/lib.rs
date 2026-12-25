//! A key sequence being typed (`z`, then `t`): what each key pressed does
//! with the bindings in use, and what stays pending between keys. Ported
//! from old architect's `InputProcessor` (`architect-input` 7e36656,
//! `processor.rs`), its key half only (no modes, counts or macros):
//!
//! - **A pending prefix.** A key that starts longer bindings waits for the
//!   next ([`Pressed::Pending`]): which-key shows what can follow. A key
//!   that goes nowhere drops the sequence and is nobody's
//!   ([`Pressed::Unhandled`]), so the window can use it.
//! - **A held first key keeps it open.** Hold `z`, tap `t`, then `v`: both
//!   `z t` and `z v` run, the sequence going back to `z` after each, until
//!   `z` goes up ([`Sequence::release`] then says to hide which-key). Tap
//!   `g` twice instead and `g g` runs once: the first `g` went up between.
//! - **Auto-repeat is ignored inside a sequence**, so a held `z` doesn't
//!   enter its group again thirty times a second or run `z z`. Outside one
//!   a repeat runs again (a held arrow keeps moving), but for what runs
//!   once a press (play, the next song: [`key_bindings::Binding::repeats`]).
//! - **Escape cancels** a pending sequence ([`Pressed::Cancelled`]); with
//!   nothing pending it's a key like any other (the profile's "clear
//!   selection").
//!
//! It owns no clock: a sequence waits until the next key, Escape, or the
//! host's [`Sequence::cancel`].

use key_bindings::{Binding, Chord, Context, KeyBindings, Keys, Lookup};

/// What a key pressed did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pressed<'a> {
    /// It completed this binding: run it.
    Run(&'a Binding),
    /// It started (or continued) a sequence: wait for the next key.
    Pending,
    /// Escape dropped the sequence pending.
    Cancelled,
    /// An auto-repeat inside a sequence, or of what runs once a press
    /// ([`Binding::repeats`](key_bindings::Binding::repeats)): nothing happens.
    Ignored,
    /// No binding has it: the key is the window's.
    Unhandled,
}

/// The keys typed so far and the keys held down.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sequence {
    pending: Vec<Chord>,
    /// The keys down now (by key, not modifiers: letting go of Ctrl first
    /// still lets go of Ctrl+g).
    held: Vec<String>,
    /// The sequence's first key went up since it began: tells a tapped
    /// `g g` from `g` held while another key is tapped.
    anchor_released: bool,
    /// Held after a binding ran under it: the sequence goes back to it.
    sticky: Option<Chord>,
    /// Bindings run under the sticky key, so letting it go can tell "done"
    /// from "only looking".
    sticky_runs: u32,
}

impl Sequence {
    pub fn new() -> Sequence {
        Sequence::default()
    }

    /// The keys pressed so far, waiting for more (empty: nothing pending).
    pub fn pending(&self) -> Keys {
        Keys(self.pending.clone())
    }

    /// `chord` pressed in `context` (`repeat`: the system says it's an
    /// auto-repeat), looked up in `bindings`.
    pub fn press<'a>(&mut self, chord: Chord, repeat: bool, bindings: &'a KeyBindings, context: &Context) -> Pressed<'a> {
        let escape = chord.key == "escape" && chord.modifiers == key_bindings::Modifiers::default();
        if escape && !self.pending.is_empty() {
            self.cancel();
            return Pressed::Cancelled;
        }
        let held_already = self.held.contains(&chord.key);
        if !held_already {
            self.held.push(chord.key.clone());
        }
        let in_sequence = !self.pending.is_empty() || self.sticky.is_some();
        if (repeat || held_already) && in_sequence {
            return Pressed::Ignored;
        }
        if self.pending.is_empty() {
            self.anchor_released = false;
        }
        self.pending.push(chord);
        match bindings.lookup(context, &Keys(self.pending.clone())) {
            Lookup::Run(binding) if repeat && !binding.repeats() => {
                self.cancel();
                Pressed::Ignored
            }
            Lookup::Run(binding) => {
                self.settle();
                Pressed::Run(binding)
            }
            Lookup::Prefix => Pressed::Pending,
            Lookup::Miss => {
                self.cancel();
                Pressed::Unhandled
            }
        }
    }

    /// After a binding ran: back to the first key if it's still held (a
    /// sticky prefix: the next key is its sibling), else nothing pending.
    fn settle(&mut self) {
        let anchor = self
            .pending
            .first()
            .filter(|anchor| self.pending.len() > 1 && self.held.contains(&anchor.key) && !self.anchor_released)
            .cloned();
        self.pending.clear();
        if let Some(anchor) = anchor {
            self.pending.push(anchor.clone());
            self.sticky = Some(anchor);
            self.sticky_runs = self.sticky_runs.saturating_add(1);
        }
    }

    /// `key` went up. True when which-key should go: a held first key that
    /// ran something under it was let go. A first key held and let go with
    /// nothing run under it leaves the sequence pending, still guiding.
    pub fn release(&mut self, key: &str) -> bool {
        self.held.retain(|held| held != key);
        if self.pending.first().is_some_and(|anchor| anchor.key == key) {
            self.anchor_released = true;
        }
        if !self.sticky.as_ref().is_some_and(|sticky| sticky.key == key) {
            return false;
        }
        let ran = self.sticky_runs > 0;
        self.cancel();
        ran
    }

    /// Drop the sequence pending (Escape, or the host's own reason).
    pub fn cancel(&mut self) {
        self.pending.clear();
        self.sticky = None;
        self.sticky_runs = 0;
        self.anchor_released = false;
    }

    /// The window lost the keyboard: no key-ups will come for the keys
    /// down, so none is held any more, and nothing is pending.
    pub fn lost_focus(&mut self) {
        self.cancel();
        self.held.clear();
    }
}

#[cfg(test)]
mod tests;
