//! What each mark on the page is called in the accessibility tree.

use tool::{Anchor, Rect, Value};

use crate::{named_number, spoken};

fn mark(kind: &str, fields: &[(&str, Value)]) -> Anchor {
    fields.iter().fold(
        Anchor::new(
            format!("{kind}:1"),
            kind,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
            },
        ),
        |anchor, (name, value)| anchor.with(*name, value.clone()),
    )
}

fn said(anchor: &Anchor, section: &str) -> String {
    let bar = named_number(anchor, if anchor.kind == "bar" { "number" } else { "bar" });
    spoken(anchor, (&bar, &named_number(anchor, "beat")), section)
}

#[test]
fn each_mark_is_named_for_where_it_is_and_what_is_written() {
    assert_eq!(said(&mark("bar", &[("number", Value::Num(5.0))]), ""), "Bar 5");
    assert_eq!(
        said(&mark("beat", &[("bar", Value::Num(5.0)), ("beat", Value::Num(2.0))]), ""),
        "Bar 5 beat 2"
    );
    let chord = mark(
        "chord",
        &[
            ("bar", Value::Num(5.0)),
            ("beat", Value::Num(2.5)),
            ("written", Value::Text("Em7".into())),
        ],
    );
    assert_eq!(said(&chord, ""), "Chord Em7, bar 5 beat 2.5");
    assert_eq!(said(&mark("section", &[("section", Value::Num(2.0))]), "Verse"), "Section Verse");
    assert_eq!(
        said(&mark("section", &[("section", Value::Num(2.0))]), ""),
        "Section 2",
        "a section with no name by its number"
    );
    assert_eq!(said(&mark("measure-number", &[("bar", Value::Num(9.0))]), ""), "Bar number 9");
    assert_eq!(
        said(
            &mark("cue", &[("bar", Value::Num(9.0)), ("written", Value::Text("Build".into()))]),
            ""
        ),
        "Cue Build, bar 9"
    );
    assert_eq!(said(&mark("dynamic", &[]), ""), "Dynamic", "nothing written, in no bar");
}
