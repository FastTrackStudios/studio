//! What this editor has sounding (#850), and nothing left of it when it
//! goes: the notes of the gesture under way, and its items heard alone.

use dioxus::prelude::*;
use item::ItemId;
use midi_audition::MidiAuditionAction;

use crate::model::{
    heard::{self, Heard},
    pointer::Edit,
};

/// What was last asked for.
#[derive(Default)]
pub(crate) struct Sounding {
    notes: Heard,
    solo: Vec<ItemId>,
}

impl Sounding {
    /// `notes` sound from now, and `solo` alone (all with none); what that
    /// asks for goes to `execute`. A refusal is no edit's: it isn't said.
    pub(crate) fn now(&mut self, notes: Heard, solo: Vec<ItemId>, execute: &Callback<Edit, Result<(), String>>) {
        for action in heard::changed(&self.notes, &notes) {
            let _ = execute.call(Edit::Hear(action));
        }
        self.notes = notes;
        if self.solo != solo {
            let _ = execute.call(Edit::Hear(MidiAuditionAction::SoloItems { items: solo.clone() }));
            self.solo = solo;
        }
    }
}
