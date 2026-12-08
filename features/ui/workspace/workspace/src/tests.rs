extern crate std;
use std::{
    string::{String, ToString},
    vec::Vec,
};

use super::{WorkspaceAction::*, *};

fn ws() -> Workspace {
    Workspace::default()
}

fn names(workspace: &Workspace) -> Vec<&str> {
    workspace.screensets().iter().map(|set| set.name.as_str()).collect()
}

#[test]
fn the_default_is_edit_mode_with_the_built_in_screensets() {
    let workspace = ws();
    assert_eq!(workspace.mode, WindowMode::Edit);
    assert_eq!(names(&workspace), BUILT_IN_SCREENSETS);
    assert_eq!(workspace.active().unwrap().slot, Some(1));
    assert_eq!(
        workspace.edge(Side::Left),
        Edge {
            size: 280.0,
            shown: Shown::Open
        }
    );
    assert!(!workspace.docks_hidden());
}

#[test]
fn set_mode() {
    assert_eq!(ws().apply(&SetMode { mode: WindowMode::Mix }).unwrap().mode, WindowMode::Mix);
    let json: WorkspaceAction = serde_json::from_str(r#"{"action":"set_mode","mode":"scoring"}"#).unwrap();
    assert_eq!(json, SetMode { mode: WindowMode::Scoring });
}

#[test]
fn a_mode_is_in_its_first_phase_until_one_is_chosen() {
    assert_eq!(ws().phase(WindowMode::Mix), Some("rescue"));
    assert_eq!(ws().phase(WindowMode::Organize), Some("import"));
    assert_eq!(ws().phase(WindowMode::Edit), None);
    let toned = ws()
        .apply(&SetPhase {
            mode: Some(WindowMode::Mix),
            phase: "Tone".to_string(),
        })
        .unwrap();
    assert_eq!(toned.phase(WindowMode::Mix), Some("tone"), "matched whatever its case");
}

#[test]
fn set_phase_is_refused_for_a_phase_the_mode_hasnt() {
    assert_eq!(
        ws().apply(&SetPhase {
            mode: None,
            phase: "rescue".to_string()
        }),
        Err(WorkspaceError::NoSuchPhase {
            mode: WindowMode::Edit,
            phase: "rescue".to_string()
        }),
        "the mode is Edit when left out, and Edit has no phases"
    );
}

#[test]
fn set_arranging() {
    assert!(ws().apply(&SetArranging { on: true }).unwrap().arranging);
}

#[test]
fn hiding_the_docks_brings_them_back_as_they_were() {
    let collapsed = ws()
        .apply(&SetEdgeShown {
            side: Side::Right,
            shown: Shown::Collapsed,
        })
        .unwrap();
    let hidden = collapsed.apply(&SetDocksHidden { hidden: true }).unwrap();
    assert!(hidden.docks_hidden());
    assert!(Side::ALL.iter().all(|side| hidden.edge(*side).shown == Shown::Hidden));
    assert_eq!(
        hidden.apply(&SetDocksHidden { hidden: true }).unwrap(),
        hidden,
        "hiding twice remembers the first"
    );
    let back = hidden.apply(&SetDocksHidden { hidden: false }).unwrap();
    assert_eq!(back, collapsed);
    assert_eq!(ws().apply(&SetDocksHidden { hidden: false }).unwrap(), ws());
}

#[test]
fn a_dock_shown_while_the_rest_are_hidden_stays_when_they_return() {
    let hidden = ws().apply(&SetDocksHidden { hidden: true }).unwrap();
    let bottom = hidden
        .apply(&SetEdgeShown {
            side: Side::Bottom,
            shown: Shown::Collapsed,
        })
        .unwrap();
    let back = bottom.apply(&SetDocksHidden { hidden: false }).unwrap();
    assert_eq!(
        (back.edge(Side::Bottom).shown, back.edge(Side::Left).shown),
        (Shown::Collapsed, Shown::Open)
    );
}

#[test]
fn set_edge_size_and_its_refusals() {
    assert_eq!(
        ws().apply(&SetEdgeSize {
            side: Side::Top,
            size: 90.0
        })
        .unwrap()
        .edge(Side::Top)
        .size,
        90.0
    );
    for size in [-1.0, f32::NAN, MAX_EDGE + 1.0] {
        assert!(matches!(
            ws().apply(&SetEdgeSize { side: Side::Top, size }),
            Err(WorkspaceError::BadEdgeSize { .. })
        ));
    }
}

#[test]
fn recall_a_screenset_by_slot_name_or_id() {
    let mix = ws()
        .apply(&RecallScreenset {
            screenset: ScreensetRef::parse("4"),
        })
        .unwrap();
    assert_eq!(mix.active().unwrap().name, "Mix");
    let charts = ws()
        .apply(&RecallScreenset {
            screenset: ScreensetRef::parse(" charts "),
        })
        .unwrap();
    assert_eq!(charts.active().unwrap().slot, Some(6));
    let signal = ws()
        .apply(&RecallScreenset {
            screenset: ScreensetRef::Id(ScreensetId(7)),
        })
        .unwrap();
    assert_eq!(signal.active().unwrap().name, "Signal");
    assert_eq!(
        ws().apply(&RecallScreenset {
            screenset: ScreensetRef::parse("Gig")
        }),
        Err(WorkspaceError::NoSuchScreenset {
            screenset: "Gig".to_string()
        })
    );
}

#[test]
fn save_screenset_keeps_the_layout_for_this_form_class() {
    let phone = ws()
        .apply(&SetFormClass {
            form: FormClass::PhonePortrait,
        })
        .unwrap();
    let saved = phone.apply(&SaveScreenset).unwrap();
    assert_eq!(saved.active().unwrap().saved, [FormClass::PhonePortrait]);
    assert_eq!(saved.apply(&SaveScreenset).unwrap(), saved, "saving again holds it once");
}

#[test]
fn save_screenset_is_refused_with_none_shown() {
    let mut none = ws();
    none.active = None;
    assert_eq!(none.apply(&SaveScreenset), Err(WorkspaceError::NoScreensetShown));
}

#[test]
fn save_screenset_as_names_or_numbers_it_and_shows_it() {
    let named = ws()
        .apply(&SaveScreensetAs {
            id: ScreensetId(100),
            name: Some("Drums".to_string()),
        })
        .unwrap();
    assert_eq!(
        (named.active().unwrap().name.as_str(), named.active().unwrap().builtin),
        ("Drums", false)
    );
    let numbered = ws()
        .apply(&SaveScreensetAs {
            id: ScreensetId(100),
            name: None,
        })
        .unwrap();
    assert_eq!(numbered.active().unwrap().name, "Screenset 8");
}

#[test]
fn save_screenset_as_is_refused_for_a_taken_id_or_name() {
    assert_eq!(
        ws().apply(&SaveScreensetAs {
            id: ScreensetId(3),
            name: None
        }),
        Err(WorkspaceError::ScreensetExists { id: ScreensetId(3) })
    );
    assert_eq!(
        ws().apply(&SaveScreensetAs {
            id: ScreensetId(100),
            name: Some("mix".to_string())
        }),
        Err(WorkspaceError::ScreensetNameTaken { name: "mix".to_string() })
    );
}

#[test]
fn set_theme_chooses_a_pack_and_theme_or_the_default() {
    let choice = ThemeChoice {
        pack: " ableton ".into(),
        theme: Some("ableton-light".into()),
    };
    let next = ws().apply(&WorkspaceAction::SetTheme { theme: Some(choice) }).unwrap();
    assert_eq!(
        next.theme,
        Some(ThemeChoice {
            pack: "ableton".into(),
            theme: Some("ableton-light".into())
        })
    );
    assert_eq!(
        next.apply(&WorkspaceAction::SetTheme { theme: None }).unwrap().theme,
        None,
        "back to the default"
    );
    for blank in [
        ThemeChoice {
            pack: " ".into(),
            theme: None,
        },
        ThemeChoice {
            pack: "fts".into(),
            theme: Some(String::new()),
        },
    ] {
        assert_eq!(
            ws().apply(&WorkspaceAction::SetTheme { theme: Some(blank) }),
            Err(WorkspaceError::NoThemeNamed)
        );
    }
    let json = serde_json::json!({"action": "set_theme", "theme": {"pack": "protools", "theme": "protools-classic"}});
    let action: WorkspaceAction = serde_json::from_value(json).unwrap();
    assert!(matches!(action, WorkspaceAction::SetTheme { theme: Some(ThemeChoice { ref pack, .. }) } if pack == "protools"));
}

#[test]
fn a_workspace_reads_back_as_it_was() {
    let workspace = ws().apply(&SetDocksHidden { hidden: true }).unwrap();
    let json = serde_json::to_string(&workspace).unwrap();
    assert_eq!(serde_json::from_str::<Workspace>(&json).unwrap(), workspace);
}

mod dock {
    use super::*;
    use crate::dock::{Chrome, DockAction::*, FloatId, SplitId};

    fn panel(id: &str) -> PanelId {
        PanelId(id.to_string())
    }

    fn rect(w: f32, h: f32) -> Rect {
        Rect { x: 10.0, y: 10.0, w, h }
    }

    #[test]
    fn every_well_formed_action_passes() {
        let stack = StackId("s".to_string());
        for action in [
            MovePanel {
                panel: panel("a"),
                place: Place::Edge(Side::Left),
            },
            MovePanel {
                panel: panel("a"),
                place: Place::Float(rect(300.0, 200.0)),
            },
            MovePanel {
                panel: panel("a"),
                place: Place::Stack {
                    stack: stack.clone(),
                    zone: Zone::Split {
                        side: Side::Right,
                        share: Share::Ratio(0.3),
                    },
                },
            },
            AttachPanel {
                panel: panel("a"),
                beside: panel("b"),
                side: Side::Bottom,
                px: 120.0,
            },
            OpenPanel { kind: "mixer".to_string() },
            DuplicatePanel {
                panel: panel("a"),
                copy: panel("a2"),
            },
            ClosePanel { panel: panel("a") },
            ShowPanel { panel: panel("a") },
            MaximizePanel { panel: panel("a") },
            TogglePanelKind { kind: "chart".to_string() },
            SetStackChrome {
                stack,
                chrome: Chrome::Tabs,
            },
            SetSplitShare {
                split: SplitId("d".to_string()),
                share: Share::First(240.0),
            },
            SetFloatBounds {
                float: FloatId("f".to_string()),
                bounds: rect(400.0, 300.0),
            },
        ] {
            assert_eq!(action.check(), Ok(()), "{action:?}");
            let json = serde_json::to_string(&action).unwrap();
            assert_eq!(serde_json::from_str::<DockAction>(&json).unwrap(), action, "{json}");
        }
    }

    #[test]
    fn unnamed_ids_and_kinds_are_refused() {
        assert_eq!(ClosePanel { panel: panel(" ") }.check(), Err(DockError::Unnamed));
        assert_eq!(OpenPanel { kind: String::new() }.check(), Err(DockError::Unnamed));
    }

    #[test]
    fn sizes_that_arent_sizes_are_refused() {
        assert!(matches!(
            AttachPanel {
                panel: panel("a"),
                beside: panel("b"),
                side: Side::Left,
                px: 0.0
            }
            .check(),
            Err(DockError::BadLength { .. })
        ));
        assert!(matches!(
            SetSplitShare {
                split: SplitId("d".to_string()),
                share: Share::Ratio(1.5)
            }
            .check(),
            Err(DockError::BadRatio { .. })
        ));
        assert!(matches!(
            SetSplitShare {
                split: SplitId("d".to_string()),
                share: Share::Second(f32::NAN)
            }
            .check(),
            Err(DockError::BadLength { .. })
        ));
        assert!(matches!(
            SetFloatBounds {
                float: FloatId("f".to_string()),
                bounds: rect(0.0, 10.0)
            }
            .check(),
            Err(DockError::BadBounds { .. })
        ));
        assert!(matches!(
            MovePanel {
                panel: panel("a"),
                place: Place::Float(rect(f32::INFINITY, 10.0))
            }
            .check(),
            Err(DockError::BadBounds { .. })
        ));
    }

    #[test]
    fn a_panel_cant_be_beside_or_a_copy_of_itself() {
        assert_eq!(
            AttachPanel {
                panel: panel("a"),
                beside: panel("a"),
                side: Side::Left,
                px: 10.0
            }
            .check(),
            Err(DockError::BesideItself { panel: panel("a") })
        );
        assert_eq!(
            DuplicatePanel {
                panel: panel("a"),
                copy: panel("a")
            }
            .check(),
            Err(DockError::CopyIsItself { panel: panel("a") })
        );
    }
}

mod windows {
    use super::*;
    use crate::windows::WindowsAction::*;

    #[test]
    fn note_window_keeps_them_newest_last() {
        let seen = WindowTarget::default()
            .apply(&NoteWindow {
                window: "main".to_string(),
            })
            .and_then(|t| {
                t.apply(&NoteWindow {
                    window: "stage".to_string(),
                })
            })
            .and_then(|t| {
                t.apply(&NoteWindow {
                    window: "main".to_string(),
                })
            })
            .unwrap();
        assert_eq!(seen.seen(), ["stage", "main"]);
        assert_eq!(
            WindowTarget::default().apply(&NoteWindow { window: " ".to_string() }),
            Err(WindowsError::Unnamed)
        );
    }

    #[test]
    fn target_window_names_one_or_none() {
        let named = WindowTarget::default()
            .apply(&TargetWindow {
                window: Some("stage".to_string()),
            })
            .unwrap();
        assert_eq!(named.target(), Some("stage"));
        assert_eq!(
            named
                .apply(&TargetWindow {
                    window: Some(String::new())
                })
                .unwrap()
                .target(),
            None
        );
        assert_eq!(named.apply(&TargetWindow { window: None }).unwrap().target(), None);
    }

    #[test]
    fn the_schemas_are_made() {
        let _ = (action_schema(), crate::dock::action_schema(), crate::windows::action_schema());
    }
}
