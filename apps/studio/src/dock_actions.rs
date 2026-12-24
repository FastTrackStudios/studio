//! The window's dock and the catalog's actions, both ways: what a divider
//! dragged, an edge double-clicked or a rail pressed asks for
//! ([`DockIntent`]) is a named action ([`named`]: `dock.set_split_share`,
//! `workspace.set_edge_size`, `workspace.set_edge_shown`…), run through the
//! window's one `run_action` like a key or `session do`; and a named action
//! is carried out on the dock ([`intent`], [`edge`]), its string ids read
//! back into the dock's.
//!
//! Pure: values in, values out. The window ([`crate::screen`]) does the
//! running.

use actions::Action;
use dock_model::dockspace as model;
use dock_model::intent::DockIntent;
use workspace::{DockAction, DockError, WorkspaceAction};

/// The named action a dock control's intent is, or none for one that has
/// no action of its own here (a recall by the dock's id, which the window
/// names itself; save-as, which needs an id; Arrange, a toggle).
#[must_use]
pub fn named(intent: &DockIntent) -> Option<Action> {
    let action: Action = match intent {
        DockIntent::Share { split, share } => DockAction::SetSplitShare {
            split: split_id(*split),
            share: share_of(*share),
        }
        .into(),
        DockIntent::EdgeSize { side, size } => WorkspaceAction::SetEdgeSize {
            side: side_of(*side),
            size: *size,
        }
        .into(),
        DockIntent::EdgeShown { side, shown } => WorkspaceAction::SetEdgeShown {
            side: side_of(*side),
            shown: shown_of(*shown),
        }
        .into(),
        DockIntent::Chrome { stack, chrome } => DockAction::SetStackChrome {
            stack: stack_id(*stack),
            chrome: chrome_of(*chrome),
        }
        .into(),
        DockIntent::Show { panel } => DockAction::ShowPanel { panel: panel_id(*panel) }.into(),
        DockIntent::Maximize { panel } => DockAction::MaximizePanel { panel: panel_id(*panel) }.into(),
        DockIntent::Close { panel } => DockAction::ClosePanel { panel: panel_id(*panel) }.into(),
        DockIntent::Open { kind } => DockAction::OpenPanel { kind: kind.clone() }.into(),
        DockIntent::Duplicate { panel, copy } => DockAction::DuplicatePanel {
            panel: panel_id(*panel),
            copy: panel_id(*copy),
        }
        .into(),
        DockIntent::FloatBounds { float, bounds } => DockAction::SetFloatBounds {
            float: workspace::FloatId(float.to_string()),
            bounds: rect_of(*bounds),
        }
        .into(),
        DockIntent::Move { panel, place } => DockAction::MovePanel {
            panel: panel_id(*panel),
            place: place_of(*place),
        }
        .into(),
        DockIntent::Attach { panel, beside, side, px } => DockAction::AttachPanel {
            panel: panel_id(*panel),
            beside: panel_id(*beside),
            side: side_of(*side),
            px: *px,
        }
        .into(),
        DockIntent::Save => WorkspaceAction::SaveScreenset.into(),
        DockIntent::Recall { .. } | DockIntent::SaveAs { .. } | DockIntent::Arrange => return None,
    };
    Some(action)
}

/// What a dock action does to the dock, its ids read back; refused, by its
/// values or for an id that isn't one. Whether what it names is there is
/// the dock's to say ([`refusal`]). `TogglePanelKind` is the window's own
/// (it remembers what it hid), so none.
///
/// # Errors
/// [`DockAction::check`]'s refusals, and `NoPanel` (and the rest) for an id
/// that doesn't read as one.
pub fn intent(action: &DockAction) -> Result<Option<DockIntent>, DockError> {
    action.check()?;
    let intent = match action {
        DockAction::MovePanel { panel, place } => DockIntent::Move {
            panel: panel_of(panel)?,
            place: model_place(place)?,
        },
        DockAction::AttachPanel { panel, beside, side, px } => DockIntent::Attach {
            panel: panel_of(panel)?,
            beside: panel_of(beside)?,
            side: model_side(*side),
            px: *px,
        },
        DockAction::OpenPanel { kind } => DockIntent::Open { kind: kind.clone() },
        DockAction::DuplicatePanel { panel, copy } => DockIntent::Duplicate {
            panel: panel_of(panel)?,
            copy: panel_of(copy)?,
        },
        DockAction::ClosePanel { panel } => DockIntent::Close { panel: panel_of(panel)? },
        DockAction::ShowPanel { panel } => DockIntent::Show { panel: panel_of(panel)? },
        DockAction::MaximizePanel { panel } => DockIntent::Maximize { panel: panel_of(panel)? },
        DockAction::SetStackChrome { stack, chrome } => DockIntent::Chrome {
            stack: stack_of(stack)?,
            chrome: model_chrome(*chrome),
        },
        DockAction::SetSplitShare { split, share } => DockIntent::Share {
            split: split_of(split)?,
            share: model_share(*share),
        },
        DockAction::SetFloatBounds { float, bounds } => DockIntent::FloatBounds {
            float: float_of(float)?,
            bounds: model_rect(*bounds),
        },
        DockAction::TogglePanelKind { .. } => return Ok(None),
    };
    Ok(Some(intent))
}

/// Why this window doesn't do `action`, when it changes which panels are
/// where (moving, opening, closing, tab strips): in Session a layout
/// changes by screenset. Sizing a divider or a floating window, showing a
/// panel or filling the window with it, it does.
#[must_use]
pub fn by_screenset_only(action: &DockAction) -> Option<&'static str> {
    match action {
        DockAction::MovePanel { .. }
        | DockAction::AttachPanel { .. }
        | DockAction::OpenPanel { .. }
        | DockAction::DuplicatePanel { .. }
        | DockAction::ClosePanel { .. }
        | DockAction::SetStackChrome { .. } => {
            Some("panels stay where their screenset puts them in this window (a layout changes by screenset)")
        }
        DockAction::ShowPanel { .. }
        | DockAction::MaximizePanel { .. }
        | DockAction::SetSplitShare { .. }
        | DockAction::SetFloatBounds { .. }
        | DockAction::TogglePanelKind { .. } => None,
    }
}

/// What a workspace action does to the window's dock as well as to the
/// workspace: an edge's thickness, or how much of it shows. None for the
/// rest.
#[must_use]
pub fn edge(action: &WorkspaceAction) -> Option<DockIntent> {
    match action {
        WorkspaceAction::SetEdgeSize { side, size } => Some(DockIntent::EdgeSize {
            side: model_side(*side),
            size: *size,
        }),
        WorkspaceAction::SetEdgeShown { side, shown } => Some(DockIntent::EdgeShown {
            side: model_side(*side),
            shown: model_shown(*shown),
        }),
        _ => None,
    }
}

/// The dock's refusal as the catalog's.
#[must_use]
pub fn refusal(error: &model::DockError) -> DockError {
    match error {
        model::DockError::NoPanel(id) => DockError::NoPanel { panel: panel_id(*id) },
        model::DockError::NoStack(id) => DockError::NoStack { stack: stack_id(*id) },
        model::DockError::NoSplit(id) => DockError::NoSplit { split: split_id(*id) },
        model::DockError::NoFloat(id) => DockError::NoFloat {
            float: workspace::FloatId(id.to_string()),
        },
    }
}

/// The edge on top, open or hidden: the title bar's progress button
/// (the progress bar is the top edge's panel).
#[must_use]
pub fn progress_toggled(top: model::Shown) -> WorkspaceAction {
    let shown = if top == model::Shown::Open {
        workspace::Shown::Hidden
    } else {
        workspace::Shown::Open
    };
    WorkspaceAction::SetEdgeShown {
        side: workspace::Side::Top,
        shown,
    }
}

fn panel_id(id: model::InstanceId) -> workspace::PanelId {
    workspace::PanelId(id.to_string())
}

fn stack_id(id: model::StackId) -> workspace::StackId {
    workspace::StackId(id.to_string())
}

fn split_id(id: model::SplitId) -> workspace::SplitId {
    workspace::SplitId(id.to_string())
}

fn panel_of(id: &workspace::PanelId) -> Result<model::InstanceId, DockError> {
    model::InstanceId::parse(&id.0).ok_or_else(|| DockError::NoPanel { panel: id.clone() })
}

fn stack_of(id: &workspace::StackId) -> Result<model::StackId, DockError> {
    model::StackId::parse(&id.0).ok_or_else(|| DockError::NoStack { stack: id.clone() })
}

fn split_of(id: &workspace::SplitId) -> Result<model::SplitId, DockError> {
    model::SplitId::parse(&id.0).ok_or_else(|| DockError::NoSplit { split: id.clone() })
}

fn float_of(id: &workspace::FloatId) -> Result<model::FloatId, DockError> {
    model::FloatId::parse(&id.0).ok_or_else(|| DockError::NoFloat { float: id.clone() })
}

fn side_of(side: model::Side) -> workspace::Side {
    match side {
        model::Side::Left => workspace::Side::Left,
        model::Side::Right => workspace::Side::Right,
        model::Side::Top => workspace::Side::Top,
        model::Side::Bottom => workspace::Side::Bottom,
    }
}

fn model_side(side: workspace::Side) -> model::Side {
    match side {
        workspace::Side::Left => model::Side::Left,
        workspace::Side::Right => model::Side::Right,
        workspace::Side::Top => model::Side::Top,
        workspace::Side::Bottom => model::Side::Bottom,
    }
}

fn shown_of(shown: model::Shown) -> workspace::Shown {
    match shown {
        model::Shown::Open => workspace::Shown::Open,
        model::Shown::Collapsed => workspace::Shown::Collapsed,
        model::Shown::Hidden => workspace::Shown::Hidden,
    }
}

fn model_shown(shown: workspace::Shown) -> model::Shown {
    match shown {
        workspace::Shown::Open => model::Shown::Open,
        workspace::Shown::Collapsed => model::Shown::Collapsed,
        workspace::Shown::Hidden => model::Shown::Hidden,
    }
}

fn share_of(share: model::Share) -> workspace::Share {
    match share {
        model::Share::Ratio(ratio) => workspace::Share::Ratio(ratio),
        model::Share::First(px) => workspace::Share::First(px),
        model::Share::Second(px) => workspace::Share::Second(px),
    }
}

fn model_share(share: workspace::Share) -> model::Share {
    match share {
        workspace::Share::Ratio(ratio) => model::Share::Ratio(ratio),
        workspace::Share::First(px) => model::Share::First(px),
        workspace::Share::Second(px) => model::Share::Second(px),
    }
}

fn chrome_of(chrome: model::Chrome) -> workspace::Chrome {
    match chrome {
        model::Chrome::Tabs => workspace::Chrome::Tabs,
        model::Chrome::Bare => workspace::Chrome::Bare,
    }
}

fn model_chrome(chrome: workspace::Chrome) -> model::Chrome {
    match chrome {
        workspace::Chrome::Tabs => model::Chrome::Tabs,
        workspace::Chrome::Bare => model::Chrome::Bare,
    }
}

fn rect_of(rect: model::Rect) -> workspace::Rect {
    workspace::Rect {
        x: rect.x,
        y: rect.y,
        w: rect.w,
        h: rect.h,
    }
}

fn model_rect(rect: workspace::Rect) -> model::Rect {
    model::Rect::new(rect.x, rect.y, rect.w, rect.h)
}

fn place_of(place: model::Place) -> workspace::Place {
    match place {
        model::Place::Center => workspace::Place::Center,
        model::Place::Edge(side) => workspace::Place::Edge(side_of(side)),
        model::Place::Float(bounds) => workspace::Place::Float(rect_of(bounds)),
        model::Place::Stack(stack, zone) => workspace::Place::Stack {
            stack: stack_id(stack),
            zone: zone_of(zone),
        },
    }
}

fn model_place(place: &workspace::Place) -> Result<model::Place, DockError> {
    Ok(match place {
        workspace::Place::Center => model::Place::Center,
        workspace::Place::Edge(side) => model::Place::Edge(model_side(*side)),
        workspace::Place::Float(bounds) => model::Place::Float(model_rect(*bounds)),
        workspace::Place::Stack { stack, zone } => model::Place::Stack(stack_of(stack)?, model_zone(*zone)),
    })
}

fn zone_of(zone: model::Zone) -> workspace::Zone {
    match zone {
        model::Zone::Tab => workspace::Zone::Tab,
        model::Zone::Split(side, share) => workspace::Zone::Split {
            side: side_of(side),
            share: share_of(share),
        },
    }
}

fn model_zone(zone: workspace::Zone) -> model::Zone {
    match zone {
        workspace::Zone::Tab => model::Zone::Tab,
        workspace::Zone::Split { side, share } => model::Zone::Split(model_side(side), model_share(share)),
    }
}
