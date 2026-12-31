use alloc::string::ToString;

use super::*;

fn ok(_: Call) -> Result<(), String> {
    Ok(())
}

fn one(run: Call, target: Target) -> Macro {
    Macro {
        name: " Mine ".into(),
        says: String::new(),
        params: Vec::new(),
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

fn param(name: &str) -> Value {
    Value::Map([(String::from("param"), Value::Text(name.into()))].into())
}

#[test]
fn a_run_says_a_macros_parameters_otherwise() {
    let settings = Value::Map(
        [
            (String::from("strength"), param("strength")),
            (String::from("grid"), Value::Uint(16)),
        ]
        .into(),
    );
    let tighten = Macro {
        params: vec![Param {
            name: "strength".into(),
            says: String::new(),
            default: Value::Float(0.5),
        }],
        ..one(Call::new("edit.quantize_events").with("settings", settings), Target::Kit)
    };
    let strength = |with: BTreeMap<String, Value>| {
        let steps = tighten.given(&with)?;
        let Value::Map(settings) = &steps[0].run.args["settings"] else {
            panic!("settings")
        };
        assert_eq!(settings["grid"], Value::Uint(16));
        Ok(settings["strength"].clone())
    };
    assert_eq!(strength(BTreeMap::new()), Ok(Value::Float(0.5)));
    assert_eq!(strength([("strength".into(), Value::Uint(1))].into()), Ok(Value::Uint(1)));
    let none = MacroError::NoSuchParam { name: "force".into() };
    assert_eq!(strength([("force".into(), Value::Uint(1))].into()), Err(none.clone()));
    // Checked with its own in it, and refused where a step wants one it hasn't.
    let check = |call: Call| {
        if alloc::format!("{:?}", call.args).contains("param") {
            Err("unfilled".into())
        } else {
            Ok(())
        }
    };
    assert!(checked(&tighten, &check).is_ok());
    let unsaid = one(Call::new("a.b").with("db", param("force")), Target::AsSaid);
    assert_eq!(checked(&unsaid, &ok), Err(none));
    let twice = Macro {
        params: vec![tighten.params[0].clone(); 2],
        ..tighten
    };
    assert_eq!(checked(&twice, &ok), Err(MacroError::ParamTwice { name: "strength".into() }));
}

#[test]
fn a_name_means_the_first_macro_and_one_nobody_read_doesnt_run() {
    let found = |name: &str, says: &str, unread| Found {
        made: Macro {
            name: name.into(),
            says: says.into(),
            ..one(Call::new("a.b"), Target::AsSaid)
        },
        place: Place::Song,
        file: None,
        unread,
    };
    let here = [
        found("Tighten the kit!", "mine", false),
        found("Tighten the kit!", "theirs", false),
        found("Theirs", "", true),
    ];
    assert_eq!(to_run(&here, "Tighten the kit!").unwrap().says, "mine");
    assert_eq!(
        called("macro.tighten-the-kit").map(|name| to_run(&here, name).unwrap().says.as_str()),
        Some("mine")
    );
    assert_eq!(to_run(&here, "Theirs"), Err(MacroError::Unread { name: "Theirs".into() }));
    assert_eq!(to_run(&here, "Nothing"), Err(MacroError::NoSuchMacro { name: "Nothing".into() }));
    assert_eq!(
        (slug("Kick & Snare, 1/16"), called("macros.run_macro"), called("macro.")),
        ("kick-snare-1-16".into(), None, None)
    );
}
