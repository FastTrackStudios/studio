//! The window's workspace: what it is set up for and how its panels sit.
//! None of it is the project's: it is never in the project document, never
//! synced as document state and never undone (the guide's
//! `state/kinds.md`).
//!
//! - [`Workspace`]: the window's [`WindowMode`] and each mode's phase,
//!   whether panels are being arranged, the four edge docks (thickness and
//!   open, collapsed or hidden, and all of them hidden at once), the
//!   screensets and which is shown, the window's [`FormClass`], and the
//!   theme it's drawn in ([`ThemeChoice`]).
//!   [`WorkspaceAction`] and [`Workspace::apply`].
//! - [`DockAction`] ([`dock`]): a change a dock control asks for in the
//!   window's tree of panels, stacks, splits and floating windows. The
//!   tree itself is `dock-model`'s `Dockspace` (a library, which a contract
//!   may not depend on), so this crate says the vocabulary, mirrored from
//!   `dock_model::DockIntent` (`features/ui/kit/dock-model/src/intent.rs`),
//!   and the rules for its values ([`DockAction::check`]); what the tree
//!   refuses (no such panel, stack, split or window) is [`DockError`] too.
//! - [`WindowTarget`] ([`windows`]): with several windows on one engine,
//!   which one the window actions go to.
//!
//! Where each lives: mode, phase, arranging and the theme are View state (the
//! window's own, gone with it; a screenset recalled sets them again); the
//! edge docks, the screensets and the dock tree are Device state (this
//! machine's settings file, beside the screensets' layouts); the window
//! target is the engine's View of its windows (never saved).
//!
//! The old engine had these as `SESSION_MODE`, `SESSION_PHASE`,
//! `SESSION_ARRANGE`, `SESSION_DOCKS`, `SESSION_DOCK_*`, `SESSION_PANEL*`,
//! `SESSION_SCREENSET*` and `SESSION_WINDOW_TARGET`, run by the window's
//! dock (`daw-view-kit/src/app.rs`, `dock-model`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod dock;
pub mod windows;

use alloc::{format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use self::dock::{Chrome, DockAction, DockError, FloatId, PanelId, Place, Rect, Share, Side, SplitId, StackId, Zone};
pub use self::windows::{WindowTarget, WindowsAction, WindowsError};

/// What the window is set up for: what its panels show and how (Edit shows
/// every cut on a folder's row; Live and Mix a folder's row whole). The old
/// `engine_domain::modes::Mode`, in its order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WindowMode {
    Organize,
    Write,
    Produce,
    Record,
    #[default]
    Edit,
    Mix,
    Master,
    Live,
    Video,
    Scoring,
}

/// Organising a song: bring the material in, then lay its tempo map
/// (old `engine_domain::mode_phases::ORGANIZE`).
pub const ORGANIZE_PHASES: [&str; 2] = ["import", "tempo-map"];
/// Mixing, in the order it's worked through (old `SESSION_PHASE`'s list).
pub const MIX_PHASES: [&str; 8] = ["rescue", "balance", "tone", "polish", "relational", "depth", "creative", "overview"];

impl WindowMode {
    pub const ALL: [WindowMode; 10] = [
        WindowMode::Organize,
        WindowMode::Write,
        WindowMode::Produce,
        WindowMode::Record,
        WindowMode::Edit,
        WindowMode::Mix,
        WindowMode::Master,
        WindowMode::Live,
        WindowMode::Video,
        WindowMode::Scoring,
    ];

    /// Its phases, in order: none for a mode without any.
    pub fn phases(self) -> &'static [&'static str] {
        match self {
            WindowMode::Organize => &ORGANIZE_PHASES,
            WindowMode::Mix => &MIX_PHASES,
            _ => &[],
        }
    }
}

/// The shape of the window a layout is made for (`dock_model::screenset::FormClass`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FormClass {
    PhonePortrait,
    PhoneLandscape,
    TabletPortrait,
    TabletLandscape,
    #[default]
    Desk,
}

/// How much of an edge dock shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    /// Full size, taking room from the centre.
    #[default]
    Open,
    /// A rail of its panels' icons.
    Collapsed,
    /// Gone until shown again.
    Hidden,
}

/// The dock along one edge: how thick, and how much shows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Edge {
    /// Width (left, right) or height (top, bottom), logical px.
    pub size: f32,
    #[serde(default)]
    pub shown: Shown,
}

/// The thickest an edge dock can be, logical px.
pub const MAX_EDGE: f32 = 4_000.0;

/// A screenset's id, chosen by whoever saves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ScreensetId(pub u64);

/// A named, recallable layout of the window's panels. Its layouts (one per
/// form class it was saved on) are the dock's, kept beside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Screenset {
    pub id: ScreensetId,
    pub name: String,
    /// The number key it's recalled by, if any.
    #[serde(default)]
    pub slot: Option<u8>,
    /// Shipped with the app.
    #[serde(default)]
    pub builtin: bool,
    /// The form classes it holds a layout for.
    #[serde(default)]
    pub saved: Vec<FormClass>,
}

/// The screensets shipped, by slot (old `SESSION_SCREENSET`'s list).
pub const BUILT_IN_SCREENSETS: [&str; 7] = ["Performance", "Overview", "Session", "Mix", "Edit", "Charts", "Signal"];

/// Which screenset: its id, its number key or its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScreensetRef {
    Id(ScreensetId),
    Slot(u8),
    /// Matched whatever its case, spaces either end ignored.
    Name(String),
}

impl ScreensetRef {
    /// What a person types: a number key, or a name.
    pub fn parse(text: &str) -> ScreensetRef {
        match text.trim().parse::<u8>() {
            Ok(slot) => ScreensetRef::Slot(slot),
            Err(_) => ScreensetRef::Name(text.trim().into()),
        }
    }

    fn matches(&self, set: &Screenset) -> bool {
        match self {
            ScreensetRef::Id(id) => set.id == *id,
            ScreensetRef::Slot(slot) => set.slot == Some(*slot),
            ScreensetRef::Name(name) => set.name.trim().eq_ignore_ascii_case(name.trim()),
        }
    }
}

/// A theme: a pack by its name (`fts`, `ableton`, a folder in the themes
/// directory), and one of its themes (else its first).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ThemeChoice {
    pub pack: String,
    #[serde(default)]
    pub theme: Option<String>,
}

/// The window's workspace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Workspace {
    #[serde(default)]
    pub mode: WindowMode,
    /// The phase chosen for each mode that has had one chosen.
    #[serde(default)]
    phases: Vec<(WindowMode, String)>,
    /// Arranging: every panel shows its name and can be dragged.
    #[serde(default)]
    pub arranging: bool,
    /// Left, right, top, bottom.
    edges: [Edge; 4],
    /// While every edge dock is hidden: how each side was, to bring back.
    #[serde(default)]
    hidden: Option<Vec<(Side, Shown)>>,
    screensets: Vec<Screenset>,
    #[serde(default)]
    active: Option<ScreensetId>,
    #[serde(default)]
    pub form: FormClass,
    /// The theme the window is drawn in; none is the default (FTS's).
    #[serde(default)]
    pub theme: Option<ThemeChoice>,
}

impl Default for Workspace {
    /// Edit mode, edge docks open at `dock-model`'s sizes (left 280, right
    /// 320, top 160, bottom 300), the built-in screensets in slots 1 to 7,
    /// the first shown.
    fn default() -> Workspace {
        let screensets = (1u8..)
            .zip(BUILT_IN_SCREENSETS)
            .map(|(slot, name)| Screenset {
                id: ScreensetId(u64::from(slot)),
                name: name.into(),
                slot: Some(slot),
                builtin: true,
                saved: Vec::new(),
            })
            .collect();
        let edge = |size| Edge { size, shown: Shown::Open };
        Workspace {
            mode: WindowMode::default(),
            phases: Vec::new(),
            arranging: false,
            edges: [edge(280.0), edge(320.0), edge(160.0), edge(300.0)],
            hidden: None,
            screensets,
            active: Some(ScreensetId(1)),
            form: FormClass::default(),
            theme: None,
        }
    }
}

fn side_index(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => 1,
        Side::Top => 2,
        Side::Bottom => 3,
    }
}

impl Workspace {
    /// The phase `mode` is in: the one chosen, else its first; none for a
    /// mode without phases.
    pub fn phase(&self, mode: WindowMode) -> Option<&str> {
        self.phases
            .iter()
            .find(|(each, _)| *each == mode)
            .map(|(_, phase)| phase.as_str())
            .or_else(|| mode.phases().first().copied())
    }

    pub fn edge(&self, side: Side) -> Edge {
        self.edges[side_index(side)]
    }

    /// Whether every edge dock is hidden at once (`SESSION_DOCKS`).
    pub fn docks_hidden(&self) -> bool {
        self.hidden.is_some()
    }

    pub fn screensets(&self) -> &[Screenset] {
        &self.screensets
    }

    /// The screenset on show.
    pub fn active(&self) -> Option<&Screenset> {
        self.active.and_then(|id| self.screensets.iter().find(|set| set.id == id))
    }

    pub fn screenset(&self, which: &ScreensetRef) -> Option<&Screenset> {
        self.screensets.iter().find(|set| which.matches(set))
    }

    /// The workspace after `action`, or why it's refused.
    pub fn apply(&self, action: &WorkspaceAction) -> Result<Workspace, WorkspaceError> {
        let mut next = self.clone();
        match action {
            WorkspaceAction::SetMode { mode } => next.mode = *mode,
            WorkspaceAction::SetPhase { mode, phase } => {
                let mode = mode.unwrap_or(WindowMode::Edit);
                let Some(known) = mode.phases().iter().find(|known| known.eq_ignore_ascii_case(phase.trim())) else {
                    return Err(WorkspaceError::NoSuchPhase {
                        mode,
                        phase: phase.clone(),
                    });
                };
                next.phases.retain(|(each, _)| *each != mode);
                next.phases.push((mode, String::from(*known)));
            }
            WorkspaceAction::SetArranging { on } => next.arranging = *on,
            WorkspaceAction::SetDocksHidden { hidden } => match (*hidden, next.hidden.take()) {
                (true, None) => {
                    next.hidden = Some(Side::ALL.iter().map(|side| (*side, self.edge(*side).shown)).collect());
                    for edge in &mut next.edges {
                        edge.shown = Shown::Hidden;
                    }
                }
                (true, remembered @ Some(_)) => next.hidden = remembered,
                (false, Some(remembered)) => {
                    for (side, shown) in remembered {
                        next.edges[side_index(side)].shown = shown;
                    }
                }
                (false, None) => {}
            },
            WorkspaceAction::SetEdgeSize { side, size } => {
                if !(size.is_finite() && (0.0..=MAX_EDGE).contains(size)) {
                    return Err(WorkspaceError::BadEdgeSize { size: *size });
                }
                next.edges[side_index(*side)].size = *size;
            }
            WorkspaceAction::SetEdgeShown { side, shown } => {
                next.edges[side_index(*side)].shown = *shown;
                // Shown on its own while the rest are hidden: it stays as
                // set when they come back.
                if let Some(remembered) = &mut next.hidden {
                    remembered.retain(|(each, _)| each != side);
                }
            }
            WorkspaceAction::SetFormClass { form } => next.form = *form,
            WorkspaceAction::RestartStage3d | WorkspaceAction::ToggleSettings { .. } => {}
            WorkspaceAction::SetTheme { theme } => {
                next.theme = match theme {
                    Some(choice) if choice.pack.trim().is_empty() => return Err(WorkspaceError::NoThemeNamed),
                    Some(choice) if choice.theme.as_deref().is_some_and(|name| name.trim().is_empty()) => {
                        return Err(WorkspaceError::NoThemeNamed);
                    }
                    Some(choice) => Some(ThemeChoice {
                        pack: String::from(choice.pack.trim()),
                        theme: choice.theme.as_deref().map(|name| String::from(name.trim())),
                    }),
                    None => None,
                };
            }
            WorkspaceAction::RecallScreenset { screenset } => {
                let set = self.screenset(screenset).ok_or_else(|| WorkspaceError::NoSuchScreenset {
                    screenset: describe(screenset),
                })?;
                next.active = Some(set.id);
            }
            WorkspaceAction::SaveScreenset => {
                let form = next.form;
                let id = next.active.ok_or(WorkspaceError::NoScreensetShown)?;
                let set = next
                    .screensets
                    .iter_mut()
                    .find(|set| set.id == id)
                    .ok_or(WorkspaceError::NoScreensetShown)?;
                if !set.saved.contains(&form) {
                    set.saved.push(form);
                }
            }
            WorkspaceAction::SaveScreensetAs { id, name } => {
                if self.screensets.iter().any(|set| set.id == *id) {
                    return Err(WorkspaceError::ScreensetExists { id: *id });
                }
                let name = match name.as_deref().map(str::trim) {
                    Some(name) if !name.is_empty() => String::from(name),
                    _ => format!("Screenset {}", self.screensets.len() + 1),
                };
                if self.screenset(&ScreensetRef::Name(name.clone())).is_some() {
                    return Err(WorkspaceError::ScreensetNameTaken { name });
                }
                next.screensets.push(Screenset {
                    id: *id,
                    name,
                    slot: None,
                    builtin: false,
                    saved: alloc::vec![self.form],
                });
                next.active = Some(*id);
            }
        }
        Ok(next)
    }
}

fn describe(which: &ScreensetRef) -> String {
    match which {
        ScreensetRef::Id(id) => format!("#{}", id.0),
        ScreensetRef::Slot(slot) => format!("{slot}"),
        ScreensetRef::Name(name) => name.clone(),
    }
}

/// Everything anyone can do to the window's workspace. As JSON an action
/// is `{"action": "set_mode", "mode": "mix"}`.
///
/// Covers the old `SESSION_MODE` (and studio-mcp's `session_mode`),
/// `SESSION_PHASE`, `SESSION_ARRANGE` (a toggle there: here the state it
/// goes to), `SESSION_DOCKS`, `SESSION_DOCK_EDGE` (`edge_size`,
/// `edge_shown`), `SESSION_SCREENSET`, `SESSION_SCREENSET_SAVE` and
/// `SESSION_SCREENSET_SAVE_AS`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum WorkspaceAction {
    /// Put the window in a mode.
    SetMode { mode: WindowMode },
    /// Put a mode (Edit when left out) in one of its phases.
    SetPhase {
        #[serde(default)]
        mode: Option<WindowMode>,
        phase: String,
    },
    /// Arrange panels, or stop.
    SetArranging { on: bool },
    /// Hide every edge dock (the centre stays), or bring back the ones
    /// hidden as they were.
    SetDocksHidden { hidden: bool },
    /// An edge dock's thickness, logical px.
    SetEdgeSize { side: Side, size: f32 },
    /// An edge dock open, collapsed to a rail, or hidden.
    SetEdgeShown { side: Side, shown: Shown },
    /// The window is now this shape (a device turned round, a window resized).
    SetFormClass { form: FormClass },
    /// Draw the window in a theme, or (none) the default. Whether the pack
    /// is there is the window's to find: one it can't read leaves the look
    /// as it was and says why.
    SetTheme {
        #[serde(default)]
        theme: Option<ThemeChoice>,
    },
    /// Show a screenset.
    RecallScreenset { screenset: ScreensetRef },
    /// Keep the window's layout in the screenset on show, for this form class.
    SaveScreenset,
    /// Keep the window's layout as a new screenset, named (else numbered), and show it.
    SaveScreensetAs {
        id: ScreensetId,
        #[serde(default)]
        name: Option<String>,
    },
    /// Start the 3D stage's viewer again (the pane's Restart button). The
    /// window does it; the workspace itself is unchanged.
    RestartStage3d,
    /// Settings shown or hidden (⌘,); with a `section` (`audio`, `midi`),
    /// shown on it (⌘⇧, is Audio's). The window does it: a window of its
    /// own on the desktop, a drawer on a phone. The workspace is unchanged.
    ToggleSettings {
        #[serde(default)]
        section: Option<String>,
    },
}

/// Why a workspace action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum WorkspaceError {
    #[error("{mode:?} has no phase {phase}")]
    NoSuchPhase { mode: WindowMode, phase: String },
    #[error("an edge dock can't be {size} px thick")]
    BadEdgeSize { size: f32 },
    #[error("there's no screenset {screenset}")]
    NoSuchScreenset { screenset: String },
    #[error("no screenset is shown")]
    NoScreensetShown,
    #[error("screenset #{} already exists", id.0)]
    ScreensetExists { id: ScreensetId },
    #[error("a screenset is already named {name}")]
    ScreensetNameTaken { name: String },
    #[error("a theme needs a pack's name, and a theme's name if one is given")]
    NoThemeNamed,
}

/// The JSON Schema of [`WorkspaceAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(WorkspaceAction)
}

#[cfg(test)]
mod tests;
