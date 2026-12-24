use alloc::{string::ToString, vec, vec::Vec};

use super::*;

fn colour(name: &str, red: f32, green: f32, blue: f32) -> Palette {
    Palette::new(name, Body::Colour(Colour::rgb(red, green, blue)))
}

fn split(name: &str, colours: &[&str]) -> Palette {
    Palette::new(
        name,
        Body::Split(Split {
            colours: colours.iter().map(ToString::to_string).collect(),
            distribute: Distribute::Cycle,
        }),
    )
}

fn level(name: &str, level: f32) -> Palette {
    Palette::new(name, Body::Intensity(Intensity { level }))
}

fn scheme(name: &str, slots: &[(&str, &str)]) -> Scheme {
    Scheme {
        name: name.into(),
        slots: slots.iter().map(|(slot, colour)| (slot.to_string(), colour.to_string())).collect(),
        meta: Meta::default(),
    }
}

/// Red, Amber, a split of the two, a half level, an FX; a scheme `Fire`
/// whose Primary is Red, in use.
fn desk() -> Palettes {
    let mut palettes = Palettes::default();
    for action in [
        PaletteAction::AddPalette {
            palette: colour("Red", 1.0, 0.0, 0.0),
        },
        PaletteAction::AddPalette {
            palette: colour("Amber", 1.0, 0.5, 0.0),
        },
        PaletteAction::AddPalette {
            palette: split("Embers", &["Red", "Amber"]),
        },
        PaletteAction::AddPalette {
            palette: level("Half", 0.5),
        },
        PaletteAction::AddPalette {
            palette: Palette::new(
                "Chase",
                Body::Fx(Fx {
                    effect: "chase".into(),
                    bars: Some(1.0),
                    ..Fx::default()
                }),
            ),
        },
        PaletteAction::AddScheme {
            scheme: scheme("Fire", &[("Primary", "Red"), ("Accent", "Amber")]),
        },
        PaletteAction::SetScheme {
            scheme: Some("Fire".into()),
        },
    ] {
        palettes = palettes.apply(&action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    }
    palettes
}

#[test]
fn a_slot_of_the_scheme_in_use_is_among_the_colours() {
    let desk = desk();
    assert_eq!(desk.colour("Primary"), Some(Colour::rgb(1.0, 0.0, 0.0)));
    assert_eq!(desk.colour("Amber").map(|c| c.green), Some(0.5));
    let other = desk
        .apply(&PaletteAction::AddScheme {
            scheme: scheme("Ice", &[("Primary", "Amber")]),
        })
        .and_then(|d| {
            d.apply(&PaletteAction::SetScheme {
                scheme: Some("Ice".into()),
            })
        })
        .unwrap();
    assert_eq!(
        other.colour("Primary").map(|c| c.green),
        Some(0.5),
        "another scheme: Primary re-coloured"
    );
    let none = desk.apply(&PaletteAction::SetScheme { scheme: None }).unwrap();
    assert_eq!(none.colour("Primary"), None, "no scheme in use: no slots");
    assert_eq!(desk.colour("Embers"), None, "a split isn't one colour");
}

#[test]
fn a_name_is_unique_within_its_kind_and_free_across_kinds() {
    let desk = desk();
    assert_eq!(
        desk.apply(&PaletteAction::AddPalette {
            palette: colour("Red", 0.9, 0.0, 0.0)
        }),
        Err(PaletteError::Duplicate {
            kind: PaletteKind::Colour,
            name: "Red".into()
        })
    );
    assert_eq!(
        desk.apply(&PaletteAction::AddPalette {
            palette: split("Red", &["Amber"])
        })
        .map(|_| ()),
        Err(PaletteError::Duplicate {
            kind: PaletteKind::Colour,
            name: "Red".into()
        }),
        "a split is a colour palette"
    );
    assert!(
        desk.apply(&PaletteAction::AddPalette {
            palette: level("Red", 1.0)
        })
        .is_ok(),
        "an intensity may share a colour's name"
    );
}

#[test]
fn bodies_are_checked() {
    let empty = Palettes::default();
    let bad = |palette: Palette| {
        matches!(
            empty.apply(&PaletteAction::AddPalette { palette }),
            Err(PaletteError::BadBody { .. })
        )
    };
    assert!(bad(colour("Hot", 1.5, 0.0, 0.0)));
    assert!(bad(colour("Nan", f32::NAN, 0.0, 0.0)));
    assert!(bad(level("Loud", 1.2)));
    assert!(bad(split("None", &[])));
    assert!(bad(split("Self", &["Self"])));
    assert!(bad(Palette::new(
        "Nowhere",
        Body::Position(Position::Direction { x: 0.0, y: 0.0, z: 0.0 })
    )));
    assert!(bad(Palette::new(
        "Far",
        Body::Position(Position::FocusPoint {
            x: f64::INFINITY,
            y: 0.0,
            z: 0.0
        })
    )));
    assert!(bad(Palette::new(
        "Wide",
        Body::Beam(Beam {
            values: vec![(fixture::Attribute::Zoom, 2.0)]
        })
    )));
    assert!(bad(Palette::new("Nothing", Body::Fx(Fx::default()))));
    assert!(bad(Palette::new(
        "Never",
        Body::Fx(Fx {
            effect: "chase".into(),
            bars: Some(0.0),
            ..Fx::default()
        })
    )));
    assert_eq!(
        empty.apply(&PaletteAction::AddPalette { palette: level(" ", 0.5) }),
        Err(PaletteError::NoName)
    );
    assert!(
        empty
            .apply(&PaletteAction::AddPalette {
                palette: Palette::new("Front", Body::Position(Position::PanTilt { pan: 0.0, tilt: 45.0 }))
            })
            .is_ok()
    );
}

#[test]
fn a_replacement_keeps_its_kind_and_its_place() {
    let desk = desk();
    let warmer = colour("Amber", 1.0, 0.6, 0.0);
    let next = desk
        .apply(&PaletteAction::ReplacePalette {
            kind: PaletteKind::Colour,
            name: "Amber".into(),
            palette: warmer.clone(),
        })
        .unwrap();
    assert_eq!(next.palettes[1], warmer, "in its place");
    assert_eq!(
        desk.apply(&PaletteAction::ReplacePalette {
            kind: PaletteKind::Colour,
            name: "Amber".into(),
            palette: level("Amber", 1.0)
        }),
        Err(PaletteError::WrongKind {
            name: "Amber".into(),
            expected: PaletteKind::Colour,
            got: PaletteKind::Intensity
        })
    );
    assert_eq!(
        desk.apply(&PaletteAction::ReplacePalette {
            kind: PaletteKind::Colour,
            name: "Teal".into(),
            palette: warmer
        }),
        Err(PaletteError::Unknown {
            kind: PaletteKind::Colour,
            name: "Teal".into()
        })
    );
    assert_eq!(
        desk.apply(&PaletteAction::ReplacePalette {
            kind: PaletteKind::Colour,
            name: "Amber".into(),
            palette: colour("Red", 1.0, 0.0, 0.0)
        }),
        Err(PaletteError::Duplicate {
            kind: PaletteKind::Colour,
            name: "Red".into()
        })
    );
}

#[test]
fn a_rename_is_followed_by_what_names_it() {
    let desk = desk()
        .apply(&PaletteAction::RenamePalette {
            kind: PaletteKind::Colour,
            name: "Red".into(),
            to: "Crimson".into(),
        })
        .unwrap();
    assert!(desk.get(PaletteKind::Colour, "Crimson").is_some());
    assert_eq!(desk.scheme_named("Fire").unwrap().slots["Primary"], "Crimson");
    assert!(matches!(&desk.get(PaletteKind::Colour, "Embers").unwrap().body, Body::Split(s) if s.colours == ["Crimson", "Amber"]));
    assert_eq!(desk.colour("Primary").map(|c| c.red), Some(1.0));
    assert_eq!(
        desk.apply(&PaletteAction::RenamePalette {
            kind: PaletteKind::Colour,
            name: "Crimson".into(),
            to: "Amber".into()
        }),
        Err(PaletteError::Duplicate {
            kind: PaletteKind::Colour,
            name: "Amber".into()
        })
    );
    assert_eq!(
        desk.apply(&PaletteAction::RenamePalette {
            kind: PaletteKind::Colour,
            name: "Crimson".into(),
            to: String::new()
        }),
        Err(PaletteError::NoName)
    );
}

#[test]
fn a_colour_something_names_isnt_removed_and_the_refusal_says_who() {
    let desk = desk();
    let refused = desk.apply(&PaletteAction::RemovePalette {
        kind: PaletteKind::Colour,
        name: "Red".into(),
    });
    assert_eq!(
        refused,
        Err(PaletteError::StillUsed {
            name: "Red".into(),
            by: vec!["split Embers".into(), "scheme Fire: Primary".into()]
        })
    );
    let freed = desk
        .apply(&PaletteAction::RemovePalette {
            kind: PaletteKind::Colour,
            name: "Embers".into(),
        })
        .and_then(|d| {
            d.apply(&PaletteAction::SetSchemeSlot {
                scheme: "Fire".into(),
                slot: "Primary".into(),
                colour: None,
            })
        })
        .and_then(|d| {
            d.apply(&PaletteAction::RemovePalette {
                kind: PaletteKind::Colour,
                name: "Red".into(),
            })
        })
        .unwrap();
    assert!(freed.get(PaletteKind::Colour, "Red").is_none());
    assert_eq!(
        desk.apply(&PaletteAction::RemovePalette {
            kind: PaletteKind::Beam,
            name: "Red".into()
        }),
        Err(PaletteError::Unknown {
            kind: PaletteKind::Beam,
            name: "Red".into()
        })
    );
}

#[test]
fn meta_is_set() {
    let meta = Meta {
        about: "hot".into(),
        tags: vec!["warm".into()],
        folder: "Warm/Fire".into(),
    };
    let desk = desk()
        .apply(&PaletteAction::SetPaletteMeta {
            kind: PaletteKind::Colour,
            name: "Red".into(),
            meta: meta.clone(),
        })
        .unwrap();
    assert_eq!(desk.get(PaletteKind::Colour, "Red").unwrap().meta, meta);
}

#[test]
fn schemes_name_colour_palettes_only() {
    let desk = desk();
    assert_eq!(
        desk.apply(&PaletteAction::AddScheme {
            scheme: scheme("Fire", &[])
        }),
        Err(PaletteError::DuplicateScheme { name: "Fire".into() })
    );
    assert_eq!(
        desk.apply(&PaletteAction::AddScheme {
            scheme: scheme("Bad", &[("Primary", "Teal")])
        }),
        Err(PaletteError::Unknown {
            kind: PaletteKind::Colour,
            name: "Teal".into()
        })
    );
    assert_eq!(
        desk.apply(&PaletteAction::SetSchemeSlot {
            scheme: "Fire".into(),
            slot: "Primary".into(),
            colour: Some("Half".into())
        }),
        Err(PaletteError::WrongKind {
            name: "Half".into(),
            expected: PaletteKind::Colour,
            got: PaletteKind::Intensity
        })
    );
    assert_eq!(
        desk.apply(&PaletteAction::SetSchemeSlot {
            scheme: "Ice".into(),
            slot: "Primary".into(),
            colour: None
        }),
        Err(PaletteError::UnknownScheme { name: "Ice".into() })
    );
    assert_eq!(
        desk.apply(&PaletteAction::SetScheme {
            scheme: Some("Ice".into())
        }),
        Err(PaletteError::UnknownScheme { name: "Ice".into() })
    );
    assert!(
        desk.apply(&PaletteAction::SetSchemeSlot {
            scheme: "Fire".into(),
            slot: "Embers".into(),
            colour: Some("Embers".into())
        })
        .is_ok(),
        "a split in a slot"
    );
    let gone = desk.apply(&PaletteAction::RemoveScheme { name: "Fire".into() }).unwrap();
    assert_eq!(
        (gone.schemes.len(), gone.scheme.as_deref()),
        (0, None),
        "the scheme in use goes with it"
    );
    assert_eq!(
        gone.apply(&PaletteAction::RemoveScheme { name: "Fire".into() }),
        Err(PaletteError::UnknownScheme { name: "Fire".into() })
    );
}

#[test]
fn a_swatch_shows_what_a_control_shows() {
    let desk = desk();
    let swatch = |kind, name: &str| desk.get(kind, name).unwrap().swatch(&desk);
    assert_eq!(
        swatch(PaletteKind::Colour, "Embers"),
        Swatch::Colours(vec![Colour::rgb(1.0, 0.0, 0.0), Colour::rgb(1.0, 0.5, 0.0)])
    );
    assert_eq!(swatch(PaletteKind::Intensity, "Half"), Swatch::Level(0.5));
    assert_eq!(swatch(PaletteKind::Fx, "Chase"), Swatch::Fx("chase".into()));
}

/// `from.actions_to(to)`, applied to `from` one by one, makes `to`.
fn round_trip(from: &Palettes, to: &Palettes) {
    let mut at = from.clone();
    for action in from.actions_to(to) {
        at = at.apply(&action).unwrap_or_else(|why| panic!("{action:?} refused: {why}"));
    }
    assert_eq!(&at, to);
}

#[test]
fn building_actions_take_any_palettes_to_any_other() {
    let desk = desk();
    round_trip(&Palettes::default(), &desk);
    round_trip(&desk, &Palettes::default());
    assert!(desk.actions_to(&desk).is_empty());
    // A colour re-gelled in the middle, a kept split naming it.
    let regelled = desk
        .apply(&PaletteAction::ReplacePalette {
            kind: PaletteKind::Colour,
            name: "Amber".into(),
            palette: colour("Amber", 1.0, 0.7, 0.1),
        })
        .unwrap();
    round_trip(&desk, &regelled);
    round_trip(&regelled, &desk);
    // Another scheme in use; the order of two palettes swapped.
    let ice = desk
        .apply(&PaletteAction::AddScheme {
            scheme: scheme("Ice", &[("Primary", "Amber")]),
        })
        .and_then(|d| {
            d.apply(&PaletteAction::SetScheme {
                scheme: Some("Ice".into()),
            })
        })
        .unwrap();
    round_trip(&desk, &ice);
    let mut swapped = desk.clone();
    swapped.palettes.swap(3, 4);
    round_trip(&desk, &swapped);
    // A split named before the colours it names.
    let early = Palettes {
        palettes: vec![
            split("Embers", &["Red", "Amber"]),
            colour("Red", 1.0, 0.0, 0.0),
            colour("Amber", 1.0, 0.5, 0.0),
        ],
        ..Palettes::default()
    };
    round_trip(&desk, &early);
    round_trip(&early, &desk);
    let actions: Vec<PaletteAction> = desk.actions();
    assert_eq!(actions.len(), 7, "five palettes, a scheme, the scheme in use: {actions:?}");
}

#[test]
fn a_palette_reads_and_writes_as_its_kind() {
    let json = serde_json::to_value(colour("Red", 1.0, 0.0, 0.0)).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "name": "Red", "body": { "kind": "colour", "red": 1.0, "green": 0.0, "blue": 0.0 }, "meta": {} })
    );
    let action: PaletteAction = serde_json::from_value(serde_json::json!({
        "action": "add_palette",
        "palette": { "name": "Front", "body": { "kind": "position", "aim": "pan_tilt", "pan": 0.0, "tilt": 45.0 } }
    }))
    .unwrap();
    assert!(matches!(action, PaletteAction::AddPalette { palette } if palette.kind() == PaletteKind::Position));
}

/// A colour reads as `light_colour::ColorPreset` writes one (its name
/// aside): a white's colour temperature, a quality, per-type values.
#[test]
fn a_colour_reads_as_a_colour_preset_writes_it() {
    // Values an f32 holds exactly, so they write back as written.
    let preset = serde_json::json!({ "red": 1.0, "green": 0.875, "blue": 0.75, "intent": { "cct": { "kelvin": 3200.0, "tint": 0.0 } }, "quality": 0.5, "scope": { "global": { "Acme Par": { "red": 1.0, "green": 0.75, "blue": 0.625 } } } });
    let colour: Colour = serde_json::from_value(preset.clone()).unwrap();
    assert_eq!(colour.intent, Some(Intent::Cct { kelvin: 3200.0, tint: 0.0 }));
    assert_eq!(colour.quality, Some(0.5));
    assert!(matches!(&colour.scope, Scope::Global(types) if types.contains_key("Acme Par")));
    assert_eq!(serde_json::to_value(&colour).unwrap(), preset, "written back the same");
    assert_eq!(
        serde_json::to_value(Colour::rgb(1.0, 0.0, 0.0)).unwrap(),
        serde_json::json!({ "red": 1.0, "green": 0.0, "blue": 0.0 }),
        "a plain triple stays plain"
    );
}
