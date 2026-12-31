//! The macros that come with the app: sequences drum editing repeats.

use alloc::{collections::BTreeMap, string::String, vec, vec::Vec};

use action_call::{Call, Value};

use crate::{Macro, OnRefusal, Step, Target};

/// Every macro that comes with the app.
#[must_use]
pub fn shipped() -> Vec<Macro> {
    let kit = |run| Step { run, target: Target::Kit };
    let selection = |run| Step {
        run,
        target: Target::Selection,
    };
    let lanes = || kit(Call::new("edit.set_up_lanes"));
    let quantize = |settings: BTreeMap<String, Value>| kit(Call::new("edit.quantize_events").with("settings", Value::Map(settings)));
    let grid = (String::from("grid"), Value::Uint(16));
    vec![
        made(
            "Quantize the kit",
            "Find the hits of the selected kit, move each onto its sixteenth and fill the gaps that leaves",
            vec![
                kit(Call::new("edit.detect")),
                lanes(),
                quantize([grid.clone()].into()),
                kit(Call::new("edit.fill_gaps")),
            ],
        ),
        made(
            "Tighten the kit halfway",
            "The same at half strength, so it keeps some of the player's feel",
            vec![
                kit(Call::new("edit.detect")),
                lanes(),
                quantize([grid, (String::from("strength"), Value::Float(0.5))].into()),
                kit(Call::new("edit.fill_gaps")),
            ],
        ),
        made(
            "Strip silence and level",
            "Cut the silence out of the selected parts (toms, for one), then set each part's peak to -6 dB, a part's pieces together",
            vec![
                selection(Call::new("arrange.strip_silence")),
                selection(
                    Call::new("arrange.normalize_items")
                        .with("db", Value::Float(-6.0))
                        .with("by", Value::Text("peak".into()))
                        .with("together", Value::Bool(true)),
                ),
            ],
        ),
    ]
}

fn made(name: &str, says: &str, steps: Vec<Step>) -> Macro {
    Macro {
        name: name.into(),
        says: says.into(),
        params: Vec::new(),
        steps,
        on_refusal: OnRefusal::TakeBack,
    }
}
