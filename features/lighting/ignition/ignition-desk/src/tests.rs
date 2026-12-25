use launcher_model::busk::Focus;
use launcher_model::live_fx::FxItem;
use launcher_model::looks::LookPress;
use palette::{Body, Colour, Palette, PaletteKind, Palettes};
use playback::{Column, ColumnId, Desk, DeskAction, Family, Live};

use super::{edits, fill};

fn desk() -> Desk {
    let mut desk = Desk::default();
    for (id, name, family) in [
        (1, "Movers colour", Family::Colour),
        (2, "Wash colour", Family::Colour),
        (3, "Wash FX", Family::Fx),
    ] {
        let column = Column::new(ColumnId(id), name, None, family);
        desk = apply(&desk, &[DeskAction::AddColumn { column, index: usize::MAX }]);
    }
    desk
}

fn apply(desk: &Desk, steps: &[DeskAction]) -> Desk {
    steps.iter().fold(desk.clone(), |desk, step| {
        desk.apply(step).unwrap_or_else(|why| panic!("{step:?}: {why}"))
    })
}

fn painted(palettes: &Palettes, steps: &[palette::PaletteAction]) -> Palettes {
    steps.iter().fold(palettes.clone(), |palettes, step| {
        palettes.apply(step).unwrap_or_else(|why| panic!("{step:?}: {why}"))
    })
}

#[test]
fn a_gel_is_made_once_and_entered_on_each_column_asked() {
    let (desk, palettes) = (desk(), Palettes::default());
    let made = edits::gel(&desk, &palettes, "L201", "#a8c8ff", &[1, 2, 9]);
    assert_eq!((made.palettes.len(), made.desk.len()), (1, 2));
    let (desk, palettes) = (apply(&desk, &made.desk), painted(&palettes, &made.palettes));
    assert!(palettes.get(PaletteKind::Colour, "L201").is_some());
    assert_eq!(edits::gel(&desk, &palettes, "L201", "#a8c8ff", &[1, 2]), edits::Edits::default());
    assert_eq!(edits::gel(&desk, &palettes, "Bad", "blue", &[1]), edits::Edits::default());
}

#[test]
fn an_effect_is_entered_with_its_palette_and_a_second_one_is_told_apart() {
    let (desk, palettes) = (desk(), Palettes::default());
    let (first, one) = edits::effect(&desk, &palettes, 3, "flash").expect("a column");
    let (desk, palettes) = (apply(&desk, &first.desk), painted(&palettes, &first.palettes));
    let (second, two) = edits::effect(&desk, &palettes, 3, "flash").expect("a column");
    assert!(second.palettes.is_empty() && one != two);
    let desk = apply(&desk, &second.desk);
    let names: Vec<&str> = desk.columns[2].entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["flash", "flash 2"]);
    assert!(edits::effect(&desk, &palettes, 9, "flash").is_none());
}

/// An entry removed that a saved look still asks for: the next one added
/// isn't given its number, or the look would play that.
#[test]
fn a_removed_entrys_number_stays_the_saved_looks() {
    let palettes = Palettes::default();
    let (first, one) = edits::effect(&desk(), &palettes, 3, "flash").expect("a column");
    let mut desk = apply(&desk(), &first.desk);
    let mut look = playback::Look::new(playback::LookId(1), "Drop");
    look.cells.push(playback::LookCell {
        energy: 0,
        focus: playback::Focus::All,
        columns: vec![playback::CellColumn {
            column: ColumnId(3),
            live: vec![playback::EntryId(one)],
            params: playback::Params::default(),
        }],
    });
    desk.looks.push(look);
    desk.columns[2].entries.clear();
    let (_, next) = edits::effect(&desk, &palettes, 3, "rise").expect("a column");
    assert_ne!(next, one);
}

#[test]
fn a_colour_preset_plays_from_the_live_scheme_and_leaves_the_songs() {
    let mut palettes = Palettes::default();
    for name in ["Deep Blue", "Amber", "Red", "Blue"] {
        palettes.palettes.push(Palette::new(name, Body::Colour(Colour::rgb(1.0, 0.0, 0.0))));
    }
    let palettes = painted(&palettes, &edits::default_scheme(&palettes));
    let preset = launcher_model::desk::ColourPreset {
        name: "Two".to_owned(),
        colours: vec![("Red".to_owned(), String::new()), ("Blue".to_owned(), String::new())],
    };
    let played = painted(&palettes, &edits::colour_preset(&palettes, &preset, 1));
    assert_eq!(played.scheme.as_deref(), Some(edits::LIVE_SCHEME));
    let slots = |name: &str| played.scheme_named(name).map(|s| s.slots.values().cloned().collect::<Vec<_>>());
    assert_eq!(slots(edits::LIVE_SCHEME), Some(vec!["Blue".to_owned(), "Red".to_owned()]));
    assert_eq!(
        slots(edits::DEFAULT_SCHEME),
        palettes
            .scheme_named(edits::DEFAULT_SCHEME)
            .map(|s| s.slots.values().cloned().collect())
    );
}

#[test]
fn looks_and_tags_asked_are_on_the_desk_the_pages_read() {
    let mut palettes = Palettes::default();
    palettes
        .palettes
        .push(Palette::new("Red", Body::Colour(Colour::rgb(1.0, 0.0, 0.0))));
    let mut on = desk();
    for asked in [
        LookPress::New("Verse".to_owned()),
        LookPress::Record {
            look: 1,
            step: 0,
            focus: Focus::Lead,
        },
    ] {
        on = apply(&on, &[edits::look(&on, &Live::default(), asked)]);
    }
    on = apply(&on, &edits::tags(&on, FxItem::Effect("flash".to_owned()), vec!["mine".to_owned()]));
    on = apply(&on, &[edits::presets(vec![("One".to_owned(), vec!["Red".to_owned()])])]);
    let mut out = launcher_model::desk::PhoneDesk::default();
    fill(&mut out, &on, &palettes, vec![("flash".to_owned(), vec!["hit".to_owned()])]);
    assert_eq!(
        (out.looks[0].name.as_str(), out.looks[0].recorded.as_slice()),
        ("Verse", [(0, Focus::Lead)].as_slice())
    );
    assert_eq!(out.library, [("flash".to_owned(), vec!["mine".to_owned()])]);
    assert_eq!(out.presets[0].colours, [("Red".to_owned(), "#ff0000".to_owned())]);
    assert!(!out.library_looks.is_empty());
}
