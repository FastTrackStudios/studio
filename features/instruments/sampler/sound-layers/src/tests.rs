//! Every action, every refusal, undo, and the saved form.

mod actions;
mod history;
mod refusals;
mod saved;
mod shelf;

use alloc::{string::String, vec, vec::Vec};

use crate::{Action, Cut, Hit, Instrument, LayerId, LayerSettings, Part, PartId, Source};

fn hit(name: &str, key: u8) -> Hit {
    Hit {
        name: name.into(),
        low_key: key,
        high_key: key,
        cut: Cut::Nothing,
    }
}

fn pack(name: &str) -> Source {
    Source {
        pack: name.into(),
        ..Source::default()
    }
}

fn done(instrument: &Instrument, action: &Action) -> Instrument {
    instrument.apply(action).expect("an action it allows")
}

const SNARE: PartId = PartId(0);
const SHELL: LayerId = LayerId(1);
const CRACK: LayerId = LayerId(2);
const KICK: PartId = PartId(3);

/// A snare (head on 38, rim on 40) with two layers, and a kick with one.
fn kit() -> Instrument {
    let snare = Part {
        name: "Snare".into(),
        hits: vec![hit("Head", 38), hit("Rim", 40)],
        ..Part::default()
    };
    let kick = Part {
        name: "Kick".into(),
        hits: vec![hit("Head", 36)],
        ..Part::default()
    };
    let add = |part, at, name| Action::AddLayer {
        part,
        at,
        source: pack(name),
        settings: LayerSettings::default(),
    };
    [
        Action::Rename { name: "Kit".into() },
        Action::AddPart { at: 0, part: snare },
        add(SNARE, 0, "shell"),
        add(SNARE, 9, "crack"),
        Action::AddPart { at: 9, part: kick },
        add(KICK, 0, "thump"),
    ]
    .iter()
    .fold(Instrument::default(), |instrument, action| done(&instrument, action))
}

fn packs(instrument: &Instrument, part: PartId) -> Vec<String> {
    let part = instrument.part(part).expect("the part");
    part.layers.iter().map(|layer| layer.source.pack.clone()).collect()
}
