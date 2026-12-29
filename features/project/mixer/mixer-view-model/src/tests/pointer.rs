//! The mixer's pointer as a tool: a press on a hit area, a held control
//! dragged and let go as one edit, fine and reset by the value map.

use std::{cell::RefCell, rc::Rc};

use mixer::{MixerAction, StripId};
use tool::{Held, Input, Out, Point, Tool};
use track::TrackId;

use crate::Edit;
use crate::fader;
use crate::hit::{Control, Drag, Entry, Menu};
use crate::pointer::{Act, MixerTool, Scene, Spot, spot};

fn scene() -> Rc<RefCell<Scene>> {
    let strips = super::project_strips();
    Rc::new(RefCell::new(Scene {
        strips,
        ..Scene::default()
    }))
}

fn press(tool: &mut MixerTool, area: &str, y: f64, held: Held, clicks: u8) -> Out<Act> {
    let anchors = vec![format!("strip:1@{area}"), "strip:1".to_owned()];
    tool.input(
        &tool::Geometry::default(),
        &Input::Press {
            at: Point { x: 10.0, y },
            mark: None,
            anchors,
            held,
            button: tool::Button::Left,
            clicks,
        },
    )
}

fn moved(tool: &mut MixerTool, y: f64, held: Held) -> Out<Act> {
    tool.input(
        &tool::Geometry::default(),
        &Input::Move {
            at: Point { x: 10.0, y },
            held,
        },
    )
}

fn let_go(tool: &mut MixerTool, y: f64, held: Held) -> Out<Act> {
    tool.input(
        &tool::Geometry::default(),
        &Input::Release {
            at: Point { x: 10.0, y },
            held,
        },
    )
}

const SHIFT: Held = Held { shift: true, ..Held::NONE };

fn set_value(out: &Out<Act>) -> f64 {
    match out {
        Out::Preview { actions, .. } | Out::Commit(actions) => match actions.as_slice() {
            [Act::Set { value, .. }] => *value,
            other => panic!("one held value: {other:?}"),
        },
        other => panic!("a preview or a commit: {other:?}"),
    }
}

#[test]
fn a_press_names_its_strip_and_hit_area_by_the_anchors_under_it() {
    assert_eq!(
        spot(&["strip:7@solo-safe".into(), "strip:7".into()]),
        Some(Spot::Area {
            guid: "7".into(),
            control: Control::SoloSafe
        })
    );
    assert_eq!(spot(&["step:7".into()]), Some(Spot::Step { guid: "7".into() }));
    assert_eq!(spot(&["strip:7".into()]), Some(Spot::Strip { guid: "7".into() }));
    assert_eq!(spot(&["lane:1".into()]), None);
}

#[test]
fn a_right_press_on_a_fader_opens_its_envelope_else_the_whole_strip() {
    let mut tool = MixerTool::new(scene());
    for on in [
        vec!["strip:1@fader".to_owned(), "strip:1".to_owned()],
        vec!["strip:1".to_owned()],
        vec!["step:1".to_owned()],
    ] {
        let input = Input::Press {
            at: Point { x: 10.0, y: 5.0 },
            mark: None,
            anchors: on.clone(),
            held: Held::NONE,
            button: tool::Button::Right,
            clicks: 1,
        };
        let out = tool.input(&tool::Geometry::default(), &input);
        assert_eq!(
            out,
            Out::Commit(vec![Act::Open {
                guid: "1".into(),
                menu: if on[0].ends_with("@fader") {
                    Menu::Envelope(crate::hit::Control::Fader)
                } else {
                    Menu::Strip
                }
            }]),
            "{on:?}"
        );
        assert_eq!(moved(&mut tool, 40.0, Held::NONE), Out::Nothing, "nothing held");
    }
}

#[test]
fn a_button_is_one_edit_on_the_press() {
    let mut tool = MixerTool::new(scene());
    let out = press(&mut tool, "mute", 0.0, Held::NONE, 1);
    assert!(
        matches!(out, Out::Commit(ref acts) if matches!(acts.as_slice(), [Act::Edit(Edit::Project(_))])),
        "{out:?}"
    );
}

#[test]
fn a_fader_dragged_previews_and_lets_go_as_one_edit_and_shift_is_ten_times_finer() {
    let place = |out: &Out<Act>| fader::position(set_value(out));
    let mut tool = MixerTool::new(scene());
    assert_eq!(press(&mut tool, "fader", 100.0, Held::NONE, 1), Out::Cursor("ns-resize".into()));
    let from = place(&moved(&mut tool, 97.0, Held::NONE));
    let plain = place(&moved(&mut tool, 94.0, Held::NONE));
    // Shift pressed: it stays where it is, and goes on slower from there.
    assert_eq!(place(&moved(&mut tool, 94.0, SHIFT)), plain);
    let fine = place(&moved(&mut tool, 91.0, SHIFT));
    assert!((plain - from - 10.0 * (fine - plain)).abs() < 1e-6, "{from} {plain} {fine}");
    // And lifted just before the button.
    let done = let_go(&mut tool, 91.0, Held::NONE);
    assert!((place(&done) - fine).abs() < 1e-9);
    assert!(
        matches!(done, Out::Commit(ref acts) if matches!(acts.as_slice(), [Act::Set { drag: Drag::Volume, guid, .. }] if guid == "1")),
        "{done:?}"
    );
    assert_eq!(moved(&mut tool, 10.0, Held::NONE), Out::Nothing, "let go: nothing held");
}

/// A press let go of where it was, or a shaky click, changes nothing.
#[test]
fn a_click_on_a_fader_is_no_edit() {
    let mut tool = MixerTool::new(scene());
    press(&mut tool, "fader", 100.0, Held::NONE, 1);
    assert_eq!(moved(&mut tool, 101.0, Held::NONE), Out::Nothing);
    assert_eq!(let_go(&mut tool, 101.0, Held::NONE), Out::Cancel);
}

/// Alt moves one of a group alone: a fader begun with it stays alone
/// however it ends, and a button pressed with it.
#[test]
fn alt_drags_and_presses_a_strip_without_its_group() {
    let alt = Held { alt: true, ..Held::NONE };
    let alone = |out: &Out<Act>| match out {
        Out::Preview { actions, .. } | Out::Commit(actions) => matches!(actions.as_slice(), [Act::Set { alone: true, .. }]),
        _ => false,
    };
    let mut tool = MixerTool::new(scene());
    press(&mut tool, "fader", 100.0, alt, 1);
    assert!(alone(&moved(&mut tool, 70.0, alt)));
    let done = let_go(&mut tool, 70.0, Held::NONE);
    assert!(alone(&done), "Alt let go before the button: {done:?}");
    press(&mut tool, "fader", 100.0, Held::NONE, 1);
    moved(&mut tool, 80.0, Held::NONE);
    assert!(!alone(&let_go(&mut tool, 70.0, alt)), "begun with its group, it ends so");
    let mute = press(&mut tool, "mute", 0.0, alt, 1);
    assert!(
        matches!(mute, Out::Commit(ref acts) if matches!(acts.as_slice(), [Act::EditAlone(_)])),
        "{mute:?}"
    );
}

#[test]
fn a_double_click_resets_and_the_mouse_map_decides_it() {
    let scene = scene();
    let mut tool = MixerTool::new(scene.clone());
    let reset = press(&mut tool, "pan", 0.0, Held::NONE, 2);
    let centre = Edit::from(MixerAction::SetPan {
        id: StripId::Track(TrackId(1)),
        pan: 0.0,
    });
    let put_back = Act::Reset {
        guid: "1".into(),
        drag: Drag::Pan,
        edit: centre,
    };
    assert_eq!(reset, Out::Commit(vec![put_back]));
    assert_eq!(
        press(&mut tool, "clip", 0.0, Held::NONE, 1),
        Out::Commit(vec![Act::ClearClips]),
        "the clip lamps are put out"
    );
    // Unbound by a person: nothing.
    let unbind = key_bindings::MouseBinding {
        place: "mixer.pan.double_click".into(),
        held: key_bindings::Modifiers::default(),
        does: key_bindings::UNBOUND.into(),
    };
    let values = scene.borrow().values.clone().with(&[unbind]).0;
    scene.borrow_mut().values = values;
    assert_eq!(press(&mut tool, "pan", 0.0, Held::NONE, 2), Out::Nothing);
    // And a drag rebound away from Shift is no longer fine.
    let fine_on_ctrl = key_bindings::MouseBinding {
        place: "mixer.fader".into(),
        held: key_bindings::Modifiers {
            shift: true,
            ..Default::default()
        },
        does: key_bindings::UNBOUND.into(),
    };
    let values = scene.borrow().values.clone().with(&[fine_on_ctrl]).0;
    scene.borrow_mut().values = values;
    assert_eq!(
        press(&mut tool, "fader", 100.0, SHIFT, 1),
        Out::Nothing,
        "Shift-drag on the fader binds nothing now"
    );
}

/// A value typed over a control: Alt-double-click on the fader (the
/// factory map's), a press on its readout, or Enter with the pointer over
/// it. A plain double click still resets.
#[test]
fn a_value_is_typed_by_alt_double_click_the_readout_or_enter() {
    let typed = |entry| Out::Commit(vec![Act::Type { guid: "1".into(), entry }]);
    let mut tool = MixerTool::new(scene());
    let alt = Held { alt: true, ..Held::NONE };
    assert_eq!(press(&mut tool, "fader", 50.0, alt, 2), typed(Entry::Volume));
    assert_eq!(press(&mut tool, "pan", 10.0, alt, 2), typed(Entry::Pan));
    assert_eq!(press(&mut tool, "readout", 10.0, Held::NONE, 1), typed(Entry::Volume));
    assert!(
        matches!(press(&mut tool, "fader", 50.0, Held::NONE, 2), Out::Commit(ref acts) if matches!(acts.as_slice(), [Act::Reset { .. }])),
        "a plain double click resets"
    );
    let enter = |tool: &mut MixerTool| {
        tool.input(
            &tool::Geometry::default(),
            &Input::Key {
                name: "Enter".into(),
                held: Held::NONE,
            },
        )
    };
    assert_eq!(enter(&mut tool), Out::Pass, "over nothing: not the mixer's key");
    let over = |tool: &mut MixerTool, area: &str| {
        tool.input(
            &tool::Geometry::default(),
            &Input::Hover {
                at: Point { x: 10.0, y: 10.0 },
                mark: None,
                anchors: vec![format!("strip:1@{area}"), "strip:1".into()],
            },
        )
    };
    over(&mut tool, "pan");
    assert_eq!(enter(&mut tool), typed(Entry::Pan));
    over(&mut tool, "mute");
    assert_eq!(enter(&mut tool), Out::Pass, "a button has no value to type");
}

#[test]
fn a_press_on_the_sends_or_the_groups_opens_the_strips_list() {
    let mut tool = MixerTool::new(scene());
    assert_eq!(
        press(&mut tool, "group", 0.0, Held::NONE, 1),
        Out::Commit(vec![Act::Open {
            guid: "1".into(),
            menu: Menu::Group
        }])
    );
    assert_eq!(
        press(&mut tool, "sends", 0.0, Held::NONE, 1),
        Out::Commit(vec![Act::Open {
            guid: "1".into(),
            menu: Menu::Sends
        }])
    );
    for (control, menu) in [
        ("output", Menu::Output),
        // The routing bars took the track out of its bus at once.
        ("routing", Menu::Routing),
        ("pan-mode", Menu::PanMode),
        ("automation", Menu::Automation),
        ("fx", Menu::Fx),
    ] {
        assert_eq!(
            press(&mut tool, control, 0.0, Held::NONE, 1),
            Out::Commit(vec![Act::Open { guid: "1".into(), menu }]),
            "{control}"
        );
    }
}

#[test]
fn a_folders_step_folds_it() {
    let mut tool = MixerTool::new(scene());
    let out = tool.input(
        &tool::Geometry::default(),
        &Input::Press {
            at: Point { x: 0.0, y: 0.0 },
            mark: None,
            anchors: vec!["step:1".into()],
            held: Held::NONE,
            button: tool::Button::Left,
            clicks: 1,
        },
    );
    assert_eq!(out, Out::Commit(vec![Act::Fold { guid: "1".into() }]));
}

/// The fader held and dragged, checked against the tool contract's promises.
struct FaderRig(MixerTool);

impl tool_conformance::Rig for FaderRig {
    type Tool = MixerTool;
    fn tool(&mut self) -> &mut MixerTool {
        &mut self.0
    }
    fn geometry(&self) -> tool::Geometry {
        tool::Geometry::default()
    }
    fn start(&self) -> Vec<Input> {
        let anchors = vec!["strip:1@fader".to_owned()];
        vec![
            Input::Press {
                at: Point { x: 10.0, y: 100.0 },
                mark: None,
                anchors,
                held: Held::NONE,
                button: tool::Button::Left,
                clicks: 1,
            },
            Input::Move {
                at: Point { x: 10.0, y: 80.0 },
                held: Held::NONE,
            },
        ]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: Point { x: 10.0, y: 80.0 },
            held: Held::NONE,
        }
    }
}

fn fader_rig() -> FaderRig {
    FaderRig(MixerTool::new(scene()))
}

tool_conformance::suite!(fader_rig);

#[test]
fn mixer_name_selects_then_renames() {
    let mut tool = MixerTool::new(scene());
    assert_eq!(
        press(&mut tool, "name", 0.0, Held::NONE, 1),
        Out::Commit(vec![Act::Select {
            track: TrackId(1),
            range: false,
            toggle: false
        }])
    );
    assert_eq!(
        press(&mut tool, "name", 0.0, Held::NONE, 2),
        Out::Commit(vec![Act::Type {
            guid: "1".into(),
            entry: Entry::Name
        }])
    );
}

#[test]
fn volume_lock_wheel_is_still_scrolling_without_an_edit() {
    let scene = scene();
    scene.borrow_mut().strips[0].volume_locked = true;
    let mut tool = MixerTool::new(scene);
    let wheel = Input::Wheel {
        at: Point { x: 10., y: 100. },
        lines: 1.,
        across: 0.,
        held: Held::NONE,
    };
    assert_eq!(tool.input(&tool::Geometry::default(), &wheel), Out::Nothing);
}
