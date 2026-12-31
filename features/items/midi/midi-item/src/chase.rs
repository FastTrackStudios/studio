//! What's sent when playing starts in the middle of things (#850): a held
//! note started where the playhead is inside it, and the controllers, pedal,
//! bend, pressure and program as the last ones before it left them. All of
//! it unless the project says otherwise.

use item::{KindData, KindValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What is chased: sent as it would be had the song played from its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Chase {
    pub notes: bool,
    pub controllers: bool,
    /// The sustain pedal.
    pub pedal: bool,
    pub bend: bool,
    pub pressure: bool,
    pub program: bool,
}

impl Default for Chase {
    fn default() -> Chase {
        Chase {
            notes: true,
            controllers: true,
            pedal: true,
            bend: true,
            pressure: true,
            program: true,
        }
    }
}

/// One of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Chased {
    Notes,
    Controllers,
    Pedal,
    Bend,
    Pressure,
    Program,
}

impl Chased {
    pub const ALL: [Chased; 6] = [
        Chased::Notes,
        Chased::Controllers,
        Chased::Pedal,
        Chased::Bend,
        Chased::Pressure,
        Chased::Program,
    ];

    /// The item field that says it isn't, on the items a player is given.
    fn field(self) -> &'static str {
        match self {
            Chased::Notes => "unchased_notes",
            Chased::Controllers => "unchased_controllers",
            Chased::Pedal => "unchased_pedal",
            Chased::Bend => "unchased_bend",
            Chased::Pressure => "unchased_pressure",
            Chased::Program => "unchased_program",
        }
    }
}

/// What anyone can change about it. Nothing is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ChaseAction {
    /// Send this where playing starts in the middle, or not.
    SetMidiChase { what: Chased, on: bool },
}

impl Chase {
    #[must_use]
    pub fn has(&self, what: Chased) -> bool {
        match what {
            Chased::Notes => self.notes,
            Chased::Controllers => self.controllers,
            Chased::Pedal => self.pedal,
            Chased::Bend => self.bend,
            Chased::Pressure => self.pressure,
            Chased::Program => self.program,
        }
    }

    #[must_use]
    pub fn apply(mut self, action: &ChaseAction) -> Chase {
        let ChaseAction::SetMidiChase { what, on } = *action;
        *match what {
            Chased::Notes => &mut self.notes,
            Chased::Controllers => &mut self.controllers,
            Chased::Pedal => &mut self.pedal,
            Chased::Bend => &mut self.bend,
            Chased::Pressure => &mut self.pressure,
            Chased::Program => &mut self.program,
        } = on;
        self
    }

    /// The actions that take it to `to`, one for each that differs.
    pub fn actions_to(&self, to: &Chase) -> impl Iterator<Item = ChaseAction> {
        let (from, to) = (*self, *to);
        let differs = Chased::ALL.into_iter().filter(move |what| from.has(*what) != to.has(*what));
        differs.map(move |what| ChaseAction::SetMidiChase { what, on: to.has(what) })
    }

    /// As an item given to a player says it ([`write_into`](Self::write_into)).
    #[must_use]
    pub fn of(data: &KindData) -> Chase {
        let off = |what: &Chased| data.get(what.field()) == Some(&KindValue::Flag(true));
        Chased::ALL.into_iter().filter(off).fold(Chase::default(), |chase, what| {
            chase.apply(&ChaseAction::SetMidiChase { what, on: false })
        })
    }

    /// Said on an item given to a player; never on the document's.
    pub fn write_into(&self, data: &mut KindData) {
        for what in Chased::ALL.into_iter().filter(|what| !self.has(*what)) {
            data.insert(what.field().into(), KindValue::Flag(true));
        }
    }
}
