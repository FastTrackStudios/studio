use action_call::{Call, Value};
use macros::{Macro, OnRefusal, Param, Step, Target};

use super::*;

fn louder() -> Macro {
    let db = Value::Map([("param".to_owned(), Value::Text("db".into()))].into());
    Macro {
        name: "Louder: \"the lot\"".into(),
        says: "Each selected item up a little".into(),
        params: vec![Param {
            name: "db".into(),
            says: "How much".into(),
            default: Value::Float(1.5),
        }],
        steps: vec![
            Step {
                run: Call::new("item.set_gain").with("db", db),
                target: Target::EachItem,
            },
            Step {
                run: Call::new("command.split"),
                target: Target::AsSaid,
            },
        ],
        on_refusal: OnRefusal::Skip,
    }
}

#[test]
fn a_macro_reads_back_as_it_was_written() {
    for one in macros::shipped().into_iter().chain([louder()]) {
        let written = text(&one);
        let read = of_text(&written).expect(&written);
        assert_eq!(text(&read), written, "read and written again");
        assert_eq!((&read.name, &read.says, read.steps.len()), (&one.name, &one.says, one.steps.len()));
        // Written over itself, it's there already.
        let room = tempfile::tempdir().unwrap();
        let file = write(room.path(), &one).unwrap();
        assert_eq!(write(room.path(), &one).unwrap(), file);
    }
    assert_eq!(of_text(&text(&louder())), Ok(louder()));
    let written = text(&louder());
    assert!(written.lines().count() == 11, "a step a line:\n{written}");
}

#[test]
fn what_isnt_a_macro_is_said() {
    let good = text(&louder());
    for (text, why) in [
        (good.replace("version 1", "version 2"), "newer"),
        (good.replace("version 1\n", ""), "no version"),
        ("version 1\nname \"Empty\"\n".to_owned(), "no steps"),
        (good.replace("each_item", "every_song"), "steps: "),
        ("{ unclosed".to_owned(), "Styx"),
    ] {
        let said = of_text(&text).map(|_| why).unwrap_err();
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn a_folders_macros_are_found_and_none_is_written_over() {
    let room = tempfile::tempdir().unwrap();
    let there = room.path().join(FOLDER);
    assert!(folder(&there).is_empty(), "no folder: none");
    let file = write(&there, &louder()).unwrap();
    assert_eq!(file.file_name().unwrap(), "louder-the-lot.macro.styx");
    assert_eq!(write(&there, &louder()).unwrap(), file, "the same again is there already");
    let other = Macro {
        says: "Another".into(),
        ..louder()
    };
    assert!(matches!(write(&there, &other), Err(WriteError::Taken(taken)) if taken == file));
    std::fs::write(there.join("broken.macro.styx"), "steps").unwrap();
    std::fs::write(there.join("notes.txt"), "not one").unwrap();
    let found = folder(&there);
    assert_eq!(found.len(), 2);
    assert!(found[0].1.is_err());
    assert_eq!(found[1], (file, Ok(louder())));
}
