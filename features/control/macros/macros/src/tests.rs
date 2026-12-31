use alloc::string::ToString;

use super::*;

fn ok(_: Call) -> Result<(), String> {
    Ok(())
}

fn one(run: Call, target: Target) -> Macro {
    Macro {
        name: " Mine ".into(),
        says: String::new(),
        steps: vec![Step { run, target }],
        on_refusal: OnRefusal::default(),
    }
}

#[test]
fn a_step_is_done_to_whats_selected_as_it_runs() {
    let selected = Selected {
        on: Some(Value::Text("these".into())),
        items: vec![4, 5],
        tracks: vec![7],
        kit: vec![],
    };
    let ids = |target, field: &str| -> Vec<Value> {
        let step = Step {
            run: Call::new("a.b").with("db", Value::Uint(3)),
            target,
        };
        let calls = step.calls(&selected);
        assert!(calls.iter().all(|call| call.args["db"] == Value::Uint(3)));
        calls
            .into_iter()
            .map(|mut call| call.args.remove(field).unwrap_or_default())
            .collect()
    };
    assert_eq!(ids(Target::EachItem, "id"), [Value::Uint(4), Value::Uint(5)]);
    assert_eq!(ids(Target::EachTrack, "id"), [Value::Uint(7)]);
    assert_eq!(ids(Target::Selection, "on"), [Value::Text("these".into())]);
    assert_eq!(ids(Target::AsSaid, "id"), [Value::Null], "once, as it says");
    assert_eq!(ids(Target::Kit, "group"), [], "no kit: nothing to do it to");
}

#[test]
fn what_cant_run_is_refused_when_its_saved() {
    let good = one(Call::new("item.set_pitch"), Target::EachItem);
    assert_eq!(checked(&good, &ok).unwrap().name, "Mine");
    let is = |macro_: Macro| checked(&macro_, &ok).unwrap_err();
    assert_eq!(
        is(Macro {
            name: " ".into(),
            ..good.clone()
        }),
        MacroError::NoName
    );
    assert_eq!(
        is(Macro {
            steps: vec![],
            ..good.clone()
        }),
        MacroError::NoSteps
    );
    let many = vec![good.steps[0].clone(); MOST_STEPS + 1];
    assert_eq!(
        is(Macro {
            steps: many,
            ..good.clone()
        }),
        MacroError::TooManySteps { count: 201 }
    );
    let theirs = shipped()[0].name.clone();
    assert_eq!(
        is(Macro {
            name: theirs.clone(),
            ..good.clone()
        }),
        MacroError::Shipped { name: theirs }
    );
    for name in [
        "macros.run_macro",
        "run_macro",
        "history.undo",
        "command.undo",
        "project_history.end_history_step",
    ] {
        assert!(
            matches!(is(one(Call::new(name), Target::AsSaid)), MacroError::BadStep { step: 1, .. }),
            "{name}"
        );
    }
    // The catalog's own word on it, asked with the selection put in.
    let check = |call: Call| if call.args.contains_key("id") { Err("no".into()) } else { Ok(()) };
    let why = checked(&good, &check).unwrap_err();
    assert_eq!(why.to_string(), "step 1, item.set_pitch: no");
}

#[test]
fn a_macro_reads_back_as_it_was_written() {
    for one in shipped() {
        let text = serde_json::to_string(&one).unwrap();
        assert_eq!(serde_json::from_str::<Macro>(&text).unwrap(), one);
    }
    let read: MacroAction = serde_json::from_str(
        r#"{"action": "save_macro", "macro": {"name": "Up", "steps": [{"run": {"action": "command.change_item_gain", "db": 1}}]}}"#,
    )
    .unwrap();
    let MacroAction::SaveMacro { saved } = read else { panic!("a save") };
    assert_eq!((saved.steps[0].target, saved.on_refusal), (Target::AsSaid, OnRefusal::TakeBack));
}
