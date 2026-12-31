use fixture::{Attribute, ColorChannel};
use item::ItemAction;
use lighting_item::Lane;
use project::ProjectAction;
use show::Cue;
use track::{Track, TrackAction, TrackId};

use super::*;

const LANE: LaneId = LaneId(1);
const HITS: LaneId = LaneId(2);

/// A show of two cues (red on fixtures 1 and 2; a position with no colour
/// on 3), and a lighting item at 0 s playing the red for eight beats on
/// its first lane; its second lane, Hits, empty. 120 BPM: a beat 0.5 s.
fn song() -> ProjectState {
    let c = |channel| Attribute::ColorAdd { channel };
    let red = Cue {
        appearance: Some(Appearance {
            color: "#ff3030".into(),
            label: None,
        }),
        values: [1, 2]
            .into_iter()
            .flat_map(|chan| {
                [
                    (Attribute::Dimmer, 1.0),
                    (c(ColorChannel::Red), 1.0),
                    (c(ColorChannel::Green), 0.0),
                    (c(ColorChannel::Blue), 0.0),
                ]
                .map(|(attr, value)| CueValue { chan, attr, value })
            })
            .collect(),
        ..Cue::new(CueId(1), "Red")
    };
    let aim = Cue {
        values: vec![CueValue {
            chan: 3,
            attr: Attribute::Pan,
            value: 45.0,
        }],
        ..Cue::new(CueId(2), "Aim")
    };
    let mut lights = LightingItem {
        lanes: vec![Lane::new(LANE, "Pars"), Lane::new(HITS, "Hits")],
        clips: Default::default(),
    };
    lights = lights
        .apply(&Edit::AddClip {
            clip: Clip {
                fade_in: 1.0,
                ..Clip::new(
                    ClipId(1),
                    LANE,
                    0.0,
                    8.0,
                    ClipContent::Cue {
                        list: CueListId(1),
                        cue: CueId(1),
                    },
                )
            },
        })
        .unwrap();
    let actions: Vec<ProjectAction> = vec![
        ShowAction::AddList {
            list: CueListId(1),
            name: "Song".into(),
        }
        .into(),
        ShowAction::AddCue {
            list: CueListId(1),
            index: 0,
            cue: red,
        }
        .into(),
        ShowAction::AddCue {
            list: CueListId(1),
            index: 1,
            cue: aim,
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Lights"),
        }
        .into(),
        ItemAction::AddItem {
            item: lights.item(ItemId(7), TrackId(1), 0.0, 8.0),
        }
        .into(),
    ];
    ProjectState::default().apply_all(&actions).unwrap()
}

/// `change` done to `project`, as the window does it.
fn done(project: &ProjectState, change: &Change) -> ProjectState {
    let actions: Vec<ProjectAction> = match change {
        Change::Item(action) => action
            .to_item_actions(&project.items)
            .unwrap()
            .into_iter()
            .map(ProjectAction::from)
            .collect(),
        Change::Show(actions) => actions.iter().cloned().map(ProjectAction::from).collect(),
        Change::Palette(actions) => actions.iter().cloned().map(ProjectAction::from).collect(),
        Change::Hand(_) => panic!("the engine's, not the document's"),
    };
    project.apply_all(&actions).unwrap()
}

fn row(editor: &Editor) -> ClipRow {
    editor.clips[0].clone()
}

#[test]
fn the_editor_lists_the_items_clips_and_the_shows_cues() {
    let editor = editor(&song(), ItemId(7), 1.0).expect("a lighting item");
    assert_eq!(
        editor.lanes.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(),
        ["Pars", "Hits"]
    );
    let red = row(&editor);
    assert_eq!(
        (red.name.as_str(), red.colour.as_deref(), red.lane_name.as_str()),
        ("Red", Some("#ff3030"), "Pars")
    );
    assert!(red.playing, "1 s is inside it");
    assert_eq!((editor.at, red.start, red.length), (2.0, 0.0, 8.0), "beats");
    assert_eq!(editor.cues.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Red", "Aim"]);
    assert_eq!(super::editor(&song(), ItemId(9), 0.0), None);
}

#[test]
fn level_fades_and_speed_are_the_clips_own_edits() {
    let project = song();
    let editor = editor(&project, ItemId(7), 0.0).unwrap();
    let after = done(&project, &level(&editor, &row(&editor), -LEVEL_STEP));
    assert_eq!(row(&super::editor(&after, ItemId(7), 0.0).unwrap()).intensity, 0.9);
    assert_eq!(
        row(&super::editor(&done(&project, &level(&editor, &row(&editor), 0.5)), ItemId(7), 0.0).unwrap()).intensity,
        1.0,
        "kept within 1"
    );
    let faded = super::editor(
        &done(&project, &fades(&editor, &row(&editor), FADE_STEP, FADE_STEP)),
        ItemId(7),
        0.0,
    )
    .unwrap();
    assert_eq!((row(&faded).fade_in, row(&faded).fade_out), (1.5, 0.5));
    let faster = super::editor(&done(&project, &speed(&editor, &row(&editor), 2.0)), ItemId(7), 0.0).unwrap();
    assert_eq!(row(&faster).speed, 2.0);
}

#[test]
fn a_swatch_recolours_the_cue_keeping_its_level_and_its_colour_in_the_list() {
    let project = song();
    let editor = editor(&project, ItemId(7), 0.0).unwrap();
    let blue = SWATCHES.iter().find(|s| s.name == "Blue").unwrap();
    let after = done(&project, &colour(&editor, &row(&editor), blue).expect("it plays a cue"));
    let cue = after.show.cue(CueListId(1), CueId(1)).unwrap();
    let value = |chan, attr: Attribute| cue.values.iter().find(|v| v.chan == chan && v.attr == attr).map(|v| v.value);
    assert_eq!(
        value(
            2,
            Attribute::ColorAdd {
                channel: ColorChannel::Blue
            }
        ),
        Some(1.0)
    );
    assert_eq!(
        value(
            2,
            Attribute::ColorAdd {
                channel: ColorChannel::Red
            }
        ),
        Some(0.1)
    );
    assert_eq!(value(1, Attribute::Dimmer), Some(1.0), "its level kept");
    assert_eq!(cue.appearance.as_ref().map(|a| a.color.as_str()), Some("#2f6fff"));
    // A cue with no colour gets none.
    let aim = ClipRow {
        cue: Some((CueListId(1), CueId(2))),
        ..row(&editor)
    };
    let Some(Change::Show(actions)) = colour(&editor, &aim, blue) else {
        panic!("the show's edit")
    };
    let ShowAction::SetValues { values, .. } = &actions[0] else {
        panic!("values")
    };
    assert_eq!(values.len(), 1, "only its pan: no fixture to colour");
}

#[test]
fn a_cue_is_placed_at_the_playhead_on_the_first_lane_free_there() {
    let project = song();
    let editor = editor(&project, ItemId(7), 1.2).unwrap();
    let aim = editor.cues[1].clone();
    let after = done(&project, &place(&editor, &aim).expect("Hits is free"));
    let placed = super::editor(&after, ItemId(7), 1.2).unwrap();
    let new = placed.clips.iter().find(|c| c.id == ClipId(2)).expect("a new clip");
    assert_eq!(
        (new.lane, new.start, new.length, new.name.as_str()),
        (HITS, 2.0, PLACED_BEATS, "Aim"),
        "on beat 2 of Hits (Pars is taken)"
    );
    assert_eq!(place(&placed, &aim), None, "both lanes taken there");
}

#[test]
fn a_swatch_on_a_palette_colour_recolours_the_entry_itself() {
    let sky = r#"{"name":"Sky","red":0.45,"green":0.72,"blue":1.0}"#;
    let red = r#"{"name":"Red","red":1.0,"green":0.05,"blue":0.03}"#;
    let library = show::Library {
        colours: vec![show::Json(sky.into()), show::Json(red.into())],
        ..show::Library::default()
    };
    let project = song().apply(&ShowAction::SetLibrary { library }.into()).unwrap();
    let editor = editor(&project, ItemId(7), 0.0).unwrap();
    assert_eq!(palette_css(&editor, "Sky").as_deref(), Some("#73b8ff"));
    let cue_row = row(&editor);
    let row = ClipRow {
        palette: Some("Sky".into()),
        cue: None,
        ..cue_row.clone()
    };
    let magenta = SWATCHES.iter().find(|s| s.name == "Magenta").unwrap();
    let after = done(&project, &palette(&editor, &row, magenta).expect("Sky is in the palette"));
    let again = super::editor(&after, ItemId(7), 0.0).unwrap();
    assert_eq!(palette_css(&again, "Sky").as_deref(), Some("#ff1acc"), "Sky is magenta now");
    assert_eq!(palette_css(&again, "Red").as_deref(), Some("#ff0d08"), "the others kept");
    assert_eq!(
        palette(
            &editor,
            &ClipRow {
                palette: Some("Nothing".into()),
                ..row.clone()
            },
            magenta
        ),
        None,
        "not in the palette"
    );
    assert_eq!(palette(&editor, &cue_row, magenta), None, "a cue's clip has no palette colour");
}

/// A typed colour palette (#868) is drawn and recoloured before the
/// library's: a clip naming the scheme in use's slot recolours the palette
/// the slot names, with `palette.replace_palette`.
#[test]
fn a_swatch_on_a_typed_palette_or_its_slot_recolours_that_palette() {
    use palette::{Body, Colour, Palette, PaletteAction as A, Scheme};
    let mut project = song();
    for action in [
        A::AddPalette {
            palette: Palette::new("Sky", Body::Colour(Colour::rgb(0.45, 0.72, 1.0))),
        },
        A::AddScheme {
            scheme: Scheme {
                name: "Day".into(),
                slots: [("Primary".to_owned(), "Sky".to_owned())].into(),
                ..Scheme::default()
            },
        },
        A::SetScheme {
            scheme: Some("Day".into()),
        },
    ] {
        project = project.apply(&action.into()).unwrap();
    }
    let editor = editor(&project, ItemId(7), 0.0).unwrap();
    assert_eq!(palette_css(&editor, "Primary").as_deref(), Some("#73b8ff"), "the slot is Sky");
    let row = ClipRow {
        palette: Some("Primary".into()),
        cue: None,
        ..row(&editor)
    };
    let magenta = SWATCHES.iter().find(|s| s.name == "Magenta").unwrap();
    let change = palette(&editor, &row, magenta).expect("Primary is Sky");
    assert!(
        matches!(&change, Change::Palette(actions) if matches!(&actions[..], [A::ReplacePalette { name, .. }] if name == "Sky")),
        "{change:?}"
    );
    let after = done(&project, &change);
    let again = super::editor(&after, ItemId(7), 0.0).unwrap();
    assert_eq!(palette_css(&again, "Sky").as_deref(), Some("#ff1acc"), "Sky is magenta now");
    assert_eq!(palette_css(&again, "Primary").as_deref(), Some("#ff1acc"), "and so the slot");
    assert!(after.show.library.colours.is_empty(), "the library untouched");
}

/// A curve drawn over a clip with the pencil, then two of its points moved
/// together, through the editor: each one step, taken back as one.
#[test]
fn a_pencil_stroke_and_a_grouped_move_on_a_clips_envelope_undo_as_one_step_each() {
    use envelopes::{band, dots, height_at, moved, point_at, reset, stroke, without};
    let project = song();
    let shown = |project: &ProjectState| super::editor(project, ItemId(7), 0.0).unwrap();
    let (rate, first) = (ClipParam::Rate, shown(&project));
    assert_eq!(height_at(&row(&first), rate, 4.0), 0.25, "as written: 1 of 4");
    // Down from beat 1 to 3, then up to beat 6, wobbling less than it shows.
    let path: Vec<(f64, f64)> = (0..=50)
        .map(|n| {
            let beat = 1.0 + f64::from(n) / 10.0;
            let height = if beat < 3.0 {
                0.75 - (beat - 1.0) * 0.25
            } else {
                0.25 + (beat - 3.0) / 6.0
            };
            (beat, height + if n % 2 == 0 { 0.001 } else { 0.0 })
        })
        .collect();
    let drawn_by = stroke(&first, &row(&first), rate, &path).unwrap();
    let drawn = done(&project, &drawn_by);
    let after = shown(&drawn);
    let curve = dots(&row(&after), rate);
    assert!((3..=5).contains(&curve.len()), "thinned to its corners: {curve:?}");
    for (beat, height) in &path {
        assert!((height_at(&row(&after), rate, *beat) - height).abs() < 0.02, "at {beat}");
    }
    // The last two points, picked with a band and dragged a beat on and up.
    let last = curve[curve.len() - 1];
    assert_eq!(point_at(&row(&after), rate, (last.1 + 0.01, last.2), (320.0, 64.0)), Some(last.0));
    let picked = band(&row(&after), rate, (2.5, 0.0), (7.0, 1.0));
    assert!(picked.len() >= 2 && picked.len() < curve.len(), "{picked:?} of {curve:?}");
    let moved_by = moved(&after, &row(&after), rate, &picked, 1.0, 0.1).unwrap();
    let grouped = done(&drawn, &moved_by);
    let now = dots(&row(&shown(&grouped)), rate);
    for (was, is) in curve.iter().zip(&now) {
        let (beats, heights) = if picked.contains(&was.0) { (1.0, 0.1) } else { (0.0, 0.0) };
        assert!(
            (is.1 - was.1 - beats).abs() < 1e-9 && (is.2 - was.2 - heights).abs() < 1e-9,
            "{was:?} {is:?}"
        );
    }
    // Each is one item action, and so one undo.
    for (before, change) in [(&project, &drawn_by), (&drawn, &moved_by)] {
        let Change::Item(action) = change else { panic!("the item's edit") };
        let actions = action.to_item_actions(&before.items).unwrap();
        let [action] = &actions[..] else { panic!("one step: {actions:?}") };
        assert!(matches!(ProjectAction::from(action.clone()).undo(), project::Undo::Step(_)));
    }
    let fewer = done(&drawn, &without(&after, &row(&after), rate, 0).unwrap());
    assert_eq!(dots(&row(&shown(&fewer)), rate).len(), curve.len() - 1);
    let none = done(&drawn, &reset(&after, &row(&after), rate).unwrap());
    assert_eq!(none.items, project.items, "a double-click takes it off");
    assert_eq!(reset(&first, &row(&first), rate), None);
}
