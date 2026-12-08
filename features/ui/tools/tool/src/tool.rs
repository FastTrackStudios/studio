//! A tool: what it draws, and what it says to each input.

use alloc::string::String;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::geometry::{Geometry, Point, Rect, Value};

/// What a tool draws over the view now: a page of the look placed at a
/// box, handed its fields; with a hit area when it can be pressed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mark {
    /// Unique within the tool: `stretch-left`.
    pub name: String,
    /// The page that draws it: `tool.multi.zone`. A theme may replace it.
    pub page: String,
    pub rect: Rect,
    #[serde(default)]
    pub fields: Vec<(String, Value)>,
    #[serde(default)]
    pub hit: Option<Hit>,
}

/// A mark's hit area.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hit {
    /// The cursor over it, by name (`ew-resize`, `grab`); a theme may draw
    /// its own.
    pub cursor: String,
    /// Over another hit area, the higher wins.
    #[serde(default)]
    pub order: i32,
}

/// The keys held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Held {
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub meta: bool,
}

impl Held {
    pub const NONE: Held = Held {
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    };
}

/// A pointer's button.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Left,
    Middle,
    Right,
    Back,
    Forward,
}

/// Input, in the view's coordinates, routed to the tool that has it.
/// `mark` is the tool's own hit area under the pointer; `anchors` what the
/// view publishes there, topmost first.
///
/// A press says which button and how many presses in a row it is (1; 2 for
/// a double-click, sent after the first press and release as their own); the
/// move and the release that follow are that button's, the gesture being the
/// tool's that took the press (a middle-button drag, a right-click). The
/// wheel says how far down (`lines`, notches; positive is down) and across
/// (`across`, positive is right).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Hover {
        at: Point,
        mark: Option<String>,
        anchors: Vec<String>,
    },
    Press {
        at: Point,
        mark: Option<String>,
        anchors: Vec<String>,
        held: Held,
        button: Button,
        clicks: u8,
    },
    Move {
        at: Point,
        held: Held,
    },
    Release {
        at: Point,
        held: Held,
    },
    Wheel {
        at: Point,
        lines: f64,
        across: f64,
        held: Held,
    },
    Key {
        name: String,
        held: Held,
    },
    Cancel,
}

/// What a tool says after an input. `A` is the view's own contract actions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Out<A> {
    Nothing,
    /// Show this cursor.
    Cursor(String),
    /// While it runs: what letting go now would do, drawn as a preview (the
    /// view applies them to a copy of its document) and sent as presence;
    /// nothing is written. Several steps are several previews.
    Preview {
        actions: Vec<A>,
        readout: Option<String>,
    },
    /// The gesture's done: written as one undo step. An armed tool stays
    /// armed (a keyboard editor's next chord, a tool's next step).
    Commit(Vec<A>),
    /// Stopped: nothing written, the preview gone; an armed tool stays armed.
    Cancel,
    /// Finished with: what's given written as one step (if anything), and
    /// the tool disarmed.
    Done(Vec<A>),
    /// Not this tool's: an armed tool asked first about a press lets the
    /// profile pick instead; a key is dropped.
    Pass,
}

/// An editing tool. It keeps its own state (which mark it started from,
/// exact values between steps); the host keeps nothing of it but which
/// tool holds the input and which is armed.
///
/// A tool may be **armed** (`tool_host`'s `Host::arm`): the current tool,
/// as a keyboard editor or a modal tool is. It's asked first about every
/// press ([`Out::Pass`] lets the profile pick instead), it gets the keys
/// when no gesture holds the input, and it stays armed across commits
/// until it says [`Out::Done`].
pub trait Tool {
    type Action;
    /// Unique: `fts.pointer`, `fts.multi`, `ext.<name>.<tool>`.
    fn id(&self) -> &str;
    /// Its zones, handles, guides and readout, from the geometry now.
    fn marks(&self, geometry: &Geometry) -> Vec<Mark>;
    /// One input.
    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Self::Action>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Anchor;
    use alloc::string::ToString;
    use alloc::vec;

    /// A tool written against the contract alone: drags the selected
    /// boxes sideways, previewing as it goes, committing on release,
    /// leaving nothing on cancel. Its action: "move these by so much".
    #[derive(Default)]
    struct Nudge {
        from: Option<f64>,
    }

    #[derive(Debug, Clone, PartialEq)]
    struct MoveBy {
        ids: Vec<String>,
        by: f64,
    }

    impl Tool for Nudge {
        type Action = MoveBy;
        fn id(&self) -> &str {
            "test.nudge"
        }
        fn marks(&self, geometry: &Geometry) -> Vec<Mark> {
            geometry
                .bounds(|a| a.flag("selected"))
                .map(|rect| Mark {
                    name: "handle".into(),
                    page: "tool.nudge.handle".into(),
                    rect,
                    fields: Vec::new(),
                    hit: Some(Hit {
                        cursor: "ew-resize".into(),
                        order: 0,
                    }),
                })
                .into_iter()
                .collect()
        }
        fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<MoveBy> {
            let selected = || {
                geometry
                    .anchors
                    .iter()
                    .filter(|a| a.flag("selected"))
                    .map(|a| a.id.to_string())
                    .collect::<Vec<_>>()
            };
            match input {
                Input::Hover { mark: Some(_), .. } => Out::Cursor("ew-resize".into()),
                Input::Press { at, mark: Some(_), .. } => {
                    self.from = Some(at.x);
                    Out::Nothing
                }
                Input::Move { at, .. } => match self.from {
                    Some(from) => Out::Preview {
                        actions: vec![MoveBy {
                            ids: selected(),
                            by: at.x - from,
                        }],
                        readout: Some((at.x - from).to_string()),
                    },
                    None => Out::Nothing,
                },
                Input::Release { at, .. } => match self.from.take() {
                    Some(from) if at.x != from => Out::Commit(vec![MoveBy {
                        ids: selected(),
                        by: at.x - from,
                    }]),
                    _ => Out::Nothing,
                },
                Input::Cancel => {
                    self.from = None;
                    Out::Cancel
                }
                _ => Out::Nothing,
            }
        }
    }

    fn geometry() -> Geometry {
        Geometry {
            anchors: vec![
                Anchor::new(
                    "a",
                    "box",
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        w: 10.0,
                        h: 10.0,
                    },
                )
                .with("selected", Value::Flag(true)),
                Anchor::new(
                    "b",
                    "box",
                    Rect {
                        x: 20.0,
                        y: 0.0,
                        w: 10.0,
                        h: 10.0,
                    },
                ),
            ],
            ..Geometry::default()
        }
    }

    fn at(x: f64) -> Point {
        Point { x, y: 5.0 }
    }

    #[test]
    fn a_tool_previews_as_it_goes_and_commits_once_on_release() {
        let (geometry, mut nudge) = (geometry(), Nudge::default());
        assert_eq!(
            nudge.marks(&geometry)[0].rect,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0
            },
            "its handle round the selection"
        );
        assert_eq!(
            nudge.input(
                &geometry,
                &Input::Press {
                    at: at(5.0),
                    mark: Some("handle".into()),
                    anchors: vec!["a".into()],
                    held: Held::NONE,
                    button: Button::Left,
                    clicks: 1
                }
            ),
            Out::Nothing
        );
        assert_eq!(
            nudge.input(
                &geometry,
                &Input::Move {
                    at: at(8.0),
                    held: Held::NONE
                }
            ),
            Out::Preview {
                actions: vec![MoveBy {
                    ids: vec!["a".into()],
                    by: 3.0
                }],
                readout: Some("3".into())
            }
        );
        assert_eq!(
            nudge.input(
                &geometry,
                &Input::Release {
                    at: at(9.0),
                    held: Held::NONE
                }
            ),
            Out::Commit(vec![MoveBy {
                ids: vec!["a".into()],
                by: 4.0
            }])
        );
        assert_eq!(
            nudge.input(
                &geometry,
                &Input::Move {
                    at: at(12.0),
                    held: Held::NONE
                }
            ),
            Out::Nothing,
            "let go: nothing follows the pointer"
        );
    }

    #[test]
    fn a_cancelled_tool_leaves_nothing() {
        let (geometry, mut nudge) = (geometry(), Nudge::default());
        nudge.input(
            &geometry,
            &Input::Press {
                at: at(5.0),
                mark: Some("handle".into()),
                anchors: Vec::new(),
                held: Held::NONE,
                button: Button::Left,
                clicks: 1,
            },
        );
        nudge.input(
            &geometry,
            &Input::Move {
                at: at(8.0),
                held: Held::NONE,
            },
        );
        assert_eq!(nudge.input(&geometry, &Input::Cancel), Out::Cancel);
        assert_eq!(
            nudge.input(
                &geometry,
                &Input::Release {
                    at: at(9.0),
                    held: Held::NONE
                }
            ),
            Out::Nothing,
            "nothing to commit after a cancel"
        );
    }
}
