//! The dock's intents are the catalog's actions and back: a divider let go,
//! an edge dragged or double-clicked, the progress button, each one named
//! action, and a named action read back into the dock's ids.

use actions::Action;
use dock_model::dockspace as model;
use dock_model::intent::DockIntent;
use workspace::{DockAction, DockError, WorkspaceAction};

use crate::dock_actions::{by_screenset_only, edge, intent, named, progress_toggled, refusal};

#[test]
fn a_divider_let_go_is_set_split_share_and_reads_back_to_the_same_divider() {
    let split = model::SplitId::new();
    let asked = DockIntent::Share {
        split,
        share: model::Share::Ratio(0.4),
    };
    let action = named(&asked).expect("a divider has its action");
    assert_eq!(action.name().to_string(), "dock.set_split_share");
    let Action::Dock(dock) = action else { panic!("a dock action") };
    assert_eq!(intent(&dock), Ok(Some(asked)), "the same divider, the same share");
}

#[test]
fn an_edge_dragged_or_double_clicked_is_the_workspaces_edge_action_and_the_dock_follows_it() {
    let size = named(&DockIntent::EdgeSize {
        side: model::Side::Left,
        size: 260.0,
    })
    .expect("named");
    assert_eq!(
        size,
        Action::Workspace(WorkspaceAction::SetEdgeSize {
            side: workspace::Side::Left,
            size: 260.0
        })
    );
    let collapse = named(&DockIntent::EdgeShown {
        side: model::Side::Bottom,
        shown: model::Shown::Collapsed,
    })
    .expect("named");
    assert_eq!(collapse.name().to_string(), "workspace.set_edge_shown");
    let Action::Workspace(collapse) = collapse else {
        panic!("a workspace action")
    };
    assert_eq!(
        edge(&collapse),
        Some(DockIntent::EdgeShown {
            side: model::Side::Bottom,
            shown: model::Shown::Collapsed
        })
    );
    assert_eq!(edge(&WorkspaceAction::SetArranging { on: true }), None, "not an edge's");
}

#[test]
fn the_progress_button_shows_the_top_edge_or_hides_it() {
    let shows = WorkspaceAction::SetEdgeShown {
        side: workspace::Side::Top,
        shown: workspace::Shown::Open,
    };
    let hides = WorkspaceAction::SetEdgeShown {
        side: workspace::Side::Top,
        shown: workspace::Shown::Hidden,
    };
    assert_eq!(progress_toggled(model::Shown::Hidden), shows);
    assert_eq!(progress_toggled(model::Shown::Collapsed), shows);
    assert_eq!(progress_toggled(model::Shown::Open), hides);
}

#[test]
fn an_id_that_isnt_one_is_refused_as_naming_nothing() {
    let split = workspace::SplitId("not-a-divider".into());
    let asked = DockAction::SetSplitShare {
        split: split.clone(),
        share: workspace::Share::Ratio(0.5),
    };
    assert_eq!(intent(&asked), Err(DockError::NoSplit { split }));
    let bad = DockAction::SetSplitShare {
        split: workspace::SplitId(model::SplitId::new().to_string()),
        share: workspace::Share::Ratio(2.0),
    };
    assert_eq!(
        intent(&bad),
        Err(DockError::BadRatio { ratio: 2.0 }),
        "the contract's own rule first"
    );
}

#[test]
fn the_docks_refusal_is_the_catalogs_naming_the_same_id() {
    let split = model::SplitId::new();
    assert_eq!(
        refusal(&model::DockError::NoSplit(split)),
        DockError::NoSplit {
            split: workspace::SplitId(split.to_string())
        }
    );
}

#[test]
fn moving_opening_closing_and_tab_strips_change_by_screenset_only() {
    let panel = workspace::PanelId(model::InstanceId::new().to_string());
    assert!(by_screenset_only(&DockAction::ClosePanel { panel: panel.clone() }).is_some());
    assert!(
        by_screenset_only(&DockAction::SetStackChrome {
            stack: workspace::StackId("s".into()),
            chrome: workspace::Chrome::Tabs
        })
        .is_some()
    );
    assert!(by_screenset_only(&DockAction::ShowPanel { panel }).is_none());
    assert!(
        by_screenset_only(&DockAction::SetSplitShare {
            split: workspace::SplitId("s".into()),
            share: workspace::Share::Ratio(0.5)
        })
        .is_none()
    );
}

#[test]
fn every_layout_intent_has_its_action_and_reads_back() {
    let (panel, other, stack) = (model::InstanceId::new(), model::InstanceId::new(), model::StackId::new());
    let intents = [
        DockIntent::Show { panel },
        DockIntent::Maximize { panel },
        DockIntent::Close { panel },
        DockIntent::Duplicate { panel, copy: other },
        DockIntent::Chrome {
            stack,
            chrome: model::Chrome::Tabs,
        },
        DockIntent::Attach {
            panel,
            beside: other,
            side: model::Side::Right,
            px: 200.0,
        },
        DockIntent::Move {
            panel,
            place: model::Place::Stack(stack, model::Zone::Split(model::Side::Top, model::Share::First(120.0))),
        },
        DockIntent::FloatBounds {
            float: model::FloatId::new(),
            bounds: model::Rect::new(1.0, 2.0, 300.0, 200.0),
        },
    ];
    for asked in intents {
        let Some(Action::Dock(dock)) = named(&asked) else {
            panic!("{asked:?}: a dock action")
        };
        assert_eq!(intent(&dock), Ok(Some(asked.clone())), "{asked:?}");
    }
    assert_eq!(
        named(&DockIntent::Arrange),
        None,
        "a toggle: the workspace's set_arranging says which way"
    );
}
