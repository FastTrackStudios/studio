//! The changes a dock control asks for in the window's tree of panels:
//! `dock_model::DockIntent`'s vocabulary (`features/ui/kit/dock-model/src/intent.rs`)
//! as plain values, with string ids where the dock has UUIDs (as the old
//! `SESSION_PANEL_*` arguments carried them).
//!
//! The tree is `dock_model::Dockspace`, held with the screensets (Device
//! state). This crate says what may be asked ([`DockAction::check`]); the
//! dock carries a checked action out and refuses one naming what isn't
//! there ([`DockError::NoPanel`] and the rest). Turning arranging on,
//! saving and recalling screensets, and edge sizes are [`WorkspaceAction`]s
//! (`crate::WorkspaceAction`), not these.

use alloc::string::String;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One panel instance: an arrangement view, a mixer, a toolbar.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PanelId(pub String);

/// One stack of tabbed panels.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct StackId(pub String);

/// One divider between two halves.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SplitId(pub String);

/// One floating window.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct FloatId(pub String);

/// One of the four edges a dock sits along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];
}

/// A window's place and size, logical px.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// How a split shares its length between its two halves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Share {
    /// The first half's fraction, 0 to 1.
    Ratio(f32),
    /// The first half is this many logical px.
    First(f32),
    /// The second half is this many logical px.
    Second(f32),
}

/// How a stack draws its header.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Chrome {
    /// A tab strip over the panel.
    Tabs,
    /// No header: the panel alone.
    #[default]
    Bare,
}

/// Where on a stack a dropped panel lands.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    /// As another tab.
    Tab,
    /// In a new stack split off on `side`, sized by `share`.
    Split { side: Side, share: Share },
}

/// Where a panel goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Into the centre.
    Center,
    /// Into the dock on `side`.
    Edge(Side),
    /// Into a new floating window.
    Float(Rect),
    /// Beside or onto a stack wherever it is.
    Stack { stack: StackId, zone: Zone },
}

/// A change a dock control asks for. As JSON an action is
/// `{"action": "close_panel", "panel": "…"}`.
///
/// Covers the old `SESSION_PANEL` (toggle_panel_kind),
/// `SESSION_PANEL_OPEN` (open_panel, duplicate_panel), `SESSION_PANEL_CLOSE`,
/// `SESSION_PANEL_MOVE` (move_panel, attach_panel), `SESSION_PANEL_SHOW`,
/// `SESSION_PANEL_MAXIMIZE`, `SESSION_PANEL_TABS` (set_stack_chrome),
/// `SESSION_DOCK_SPLIT` (set_split_share) and `SESSION_DOCK_FLOAT`
/// (set_float_bounds).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DockAction {
    /// Move a panel to a place.
    MovePanel {
        panel: PanelId,
        place: Place,
    },
    /// Attach a panel beside another, on `side`, `px` thick.
    AttachPanel {
        panel: PanelId,
        beside: PanelId,
        side: Side,
        px: f32,
    },
    /// A new panel of `kind`, where the kind lives.
    OpenPanel {
        kind: String,
    },
    /// A copy of a panel, named `copy`, split off to its right.
    DuplicatePanel {
        panel: PanelId,
        copy: PanelId,
    },
    ClosePanel {
        panel: PanelId,
    },
    /// Make a panel the one its stack shows.
    ShowPanel {
        panel: PanelId,
    },
    /// A panel filling the window, or back.
    MaximizePanel {
        panel: PanelId,
    },
    /// Open a panel of `kind` where it lives when the window shows none,
    /// else close every one it shows.
    TogglePanelKind {
        kind: String,
    },
    /// Show or hide a stack's tab strip.
    SetStackChrome {
        stack: StackId,
        chrome: Chrome,
    },
    /// Where a divider sits.
    SetSplitShare {
        split: SplitId,
        share: Share,
    },
    /// Where a floating window is and how big.
    SetFloatBounds {
        float: FloatId,
        bounds: Rect,
    },
}

impl DockAction {
    /// Whether what it asks for can be asked: ids and kinds named, sizes
    /// that are sizes. What it names may still be gone; the dock says so.
    pub fn check(&self) -> Result<(), DockError> {
        match self {
            DockAction::MovePanel { panel, place } => {
                named(&panel.0)?;
                match place {
                    Place::Center | Place::Edge(_) => Ok(()),
                    Place::Float(bounds) => check_rect(bounds),
                    Place::Stack { stack, zone } => {
                        named(&stack.0)?;
                        match zone {
                            Zone::Tab => Ok(()),
                            Zone::Split { share, .. } => check_share(*share),
                        }
                    }
                }
            }
            DockAction::AttachPanel { panel, beside, px, .. } => {
                named(&panel.0)?;
                named(&beside.0)?;
                if panel == beside {
                    return Err(DockError::BesideItself { panel: panel.clone() });
                }
                check_px(*px)
            }
            DockAction::OpenPanel { kind } | DockAction::TogglePanelKind { kind } => named(kind),
            DockAction::DuplicatePanel { panel, copy } => {
                named(&panel.0)?;
                named(&copy.0)?;
                if panel == copy {
                    Err(DockError::CopyIsItself { panel: panel.clone() })
                } else {
                    Ok(())
                }
            }
            DockAction::ClosePanel { panel } | DockAction::ShowPanel { panel } | DockAction::MaximizePanel { panel } => named(&panel.0),
            DockAction::SetStackChrome { stack, .. } => named(&stack.0),
            DockAction::SetSplitShare { split, share } => {
                named(&split.0)?;
                check_share(*share)
            }
            DockAction::SetFloatBounds { float, bounds } => {
                named(&float.0)?;
                check_rect(bounds)
            }
        }
    }
}

fn named(id: &str) -> Result<(), DockError> {
    if id.trim().is_empty() { Err(DockError::Unnamed) } else { Ok(()) }
}

fn check_px(px: f32) -> Result<(), DockError> {
    if px.is_finite() && px > 0.0 {
        Ok(())
    } else {
        Err(DockError::BadLength { px })
    }
}

fn check_share(share: Share) -> Result<(), DockError> {
    match share {
        Share::Ratio(ratio) if ratio.is_finite() && (0.0..=1.0).contains(&ratio) => Ok(()),
        Share::Ratio(ratio) => Err(DockError::BadRatio { ratio }),
        Share::First(px) | Share::Second(px) => {
            if px.is_finite() && px >= 0.0 {
                Ok(())
            } else {
                Err(DockError::BadLength { px })
            }
        }
    }
}

fn check_rect(bounds: &Rect) -> Result<(), DockError> {
    let finite = [bounds.x, bounds.y, bounds.w, bounds.h].iter().all(|v| v.is_finite());
    if finite && bounds.w > 0.0 && bounds.h > 0.0 {
        Ok(())
    } else {
        Err(DockError::BadBounds { bounds: *bounds })
    }
}

/// Why a dock action was refused: by its values ([`DockAction::check`]),
/// or by the dock, for naming what isn't there.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum DockError {
    #[error("a panel, stack, split, window or kind must be named")]
    Unnamed,
    #[error("{px} px isn't a length")]
    BadLength { px: f32 },
    #[error("a share of {ratio} isn't between 0 and 1")]
    BadRatio { ratio: f32 },
    #[error("a window can't be at {bounds:?}")]
    BadBounds { bounds: Rect },
    #[error("panel {} can't be attached beside itself", panel.0)]
    BesideItself { panel: PanelId },
    #[error("a copy of panel {} needs a name of its own", panel.0)]
    CopyIsItself { panel: PanelId },
    #[error("there's no panel {}", panel.0)]
    NoPanel { panel: PanelId },
    #[error("there's no stack {}", stack.0)]
    NoStack { stack: StackId },
    #[error("there's no divider {}", split.0)]
    NoSplit { split: SplitId },
    #[error("there's no floating window {}", float.0)]
    NoFloat { float: FloatId },
}

/// The JSON Schema of [`DockAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(DockAction)
}
