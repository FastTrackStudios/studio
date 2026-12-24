//! The tool host's rules, apart from any window: which tool an input goes
//! to, and what the view does with what the tool says. Pure, so every
//! routing rule is a test.
//!
//! - A press on a tool's own mark goes to that tool; anywhere else the
//!   profile picks the tool by what's under it and the keys held.
//! - The tool a press went to has every input until it's done: a move, a
//!   release, the wheel, a key. Escape cancels it.
//! - A release that still previews keeps the tool (a tool of several
//!   steps); one that commits, cancels or says nothing lets it go.
//! - Hovering asks the tool under the pointer for its cursor.
//! - A tool may be armed ([`Host::arm`]): asked first about a press (it
//!   may pass, and the profile picks), given the keys and the wheel when
//!   no gesture holds the input, and kept armed across its commits until
//!   it says it's done (`Out::Done`) or is disarmed.

use tool::{Button, Geometry, Held, Input, Mark, Out, Point, Profile, Tool, Trigger};

/// An input as the window has it.
#[derive(Debug, Clone, PartialEq)]
pub enum Raw {
    /// A press: its button, and how many in a row (2 for a double-click,
    /// sent after the first press and release).
    Down {
        at: Point,
        held: Held,
        button: Button,
        clicks: u8,
    },
    Move {
        at: Point,
        held: Held,
    },
    Up {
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
}

/// What the view shows of a tool at work.
#[derive(Debug, Clone, PartialEq)]
pub enum Preview<A> {
    /// As it was.
    Keep,
    /// What letting go now would do, and what the tool says of it.
    Show { actions: Vec<A>, readout: Option<String> },
    /// None any more.
    Clear,
}

/// What the view does after an input.
#[derive(Debug, Clone, PartialEq)]
pub struct Effects<A> {
    /// The cursor to show, when the tool said.
    pub cursor: Option<String>,
    pub preview: Preview<A>,
    /// Actions to write, as one undo step; empty for none.
    pub commit: Vec<A>,
    /// The tool that has the input now, by id.
    pub holding: Option<String>,
    /// The armed tool, by id.
    pub armed: Option<String>,
}

impl<A> Effects<A> {
    fn nothing(holding: Option<String>) -> Effects<A> {
        Effects {
            cursor: None,
            preview: Preview::Keep,
            commit: Vec::new(),
            holding,
            armed: None,
        }
    }
}

/// The tools of one view, and which has the input.
pub struct Host<A> {
    tools: Vec<Box<dyn Tool<Action = A>>>,
    /// How many of `tools` are the view's own; the rest are added later
    /// ([`Host::set_added`]: tools people load).
    own: usize,
    profile: Profile,
    active: Option<usize>,
    armed: Option<usize>,
}

impl<A> Host<A> {
    #[must_use]
    pub fn new(tools: Vec<Box<dyn Tool<Action = A>>>, profile: Profile) -> Host<A> {
        let own = tools.len();
        Host {
            tools,
            own,
            profile,
            active: None,
            armed: None,
        }
    }

    /// The tools added after the view's own (tools people load), in place
    /// of those added before; a gesture or an arming held by one of those
    /// ends.
    pub fn set_added(&mut self, added: Vec<Box<dyn Tool<Action = A>>>) {
        let own = self.own;
        if self.active.is_some_and(|n| n >= own) {
            self.active = None;
        }
        if self.armed.is_some_and(|n| n >= own) {
            self.armed = None;
        }
        self.tools.truncate(own);
        self.tools.extend(added);
    }

    /// Arm the tool `id`: the current tool until it says it's done. False
    /// when there's no such tool.
    pub fn arm(&mut self, id: &str) -> bool {
        self.armed = self.tools.iter().position(|tool| tool.id() == id);
        self.armed.is_some()
    }

    /// No tool armed.
    pub fn disarm(&mut self) {
        self.armed = None;
    }

    /// The armed tool, by id.
    #[must_use]
    pub fn armed(&self) -> Option<&str> {
        self.armed.map(|n| self.tools[n].id())
    }

    /// Use `profile` from now on (a theme's, asked once).
    pub fn set_profile(&mut self, profile: Profile) {
        self.profile = profile;
    }

    /// Every tool's marks now, each with its tool's id, in drawing order.
    #[must_use]
    pub fn marks(&self, geometry: &Geometry) -> Vec<(String, Mark)> {
        self.tools
            .iter()
            .flat_map(|tool| tool.marks(geometry).into_iter().map(|mark| (tool.id().to_owned(), mark)))
            .collect()
    }

    /// The tool and mark whose hit area is under `at`, the highest order
    /// winning, then the last drawn.
    fn mark_at(&self, geometry: &Geometry, at: Point) -> Option<(usize, String)> {
        self.tools
            .iter()
            .enumerate()
            .flat_map(|(n, tool)| tool.marks(geometry).into_iter().map(move |mark| (n, mark)))
            .filter_map(|(n, mark)| {
                mark.hit
                    .as_ref()
                    .filter(|_| mark.rect.contains(at))
                    .map(|hit| (hit.order, n, mark.name.clone()))
            })
            .max_by_key(|(order, ..)| *order)
            .map(|(_, n, name)| (n, name))
    }

    /// The tool a press at `at` with `held` would take up, by id: its own
    /// mark's tool, else the profile's pick (what the pointer shows, and
    /// what the others see it holding).
    #[must_use]
    pub fn tool_at(&self, geometry: &Geometry, at: Point, held: Held) -> Option<&str> {
        let n = self
            .active
            .or_else(|| self.mark_at(geometry, at).map(|(n, _)| n))
            .or_else(|| self.picked(geometry, at, held))?;
        Some(self.tools[n].id())
    }

    fn picked(&self, geometry: &Geometry, at: Point, held: Held) -> Option<usize> {
        self.picked_on(geometry, at, held, &Trigger::press(Button::Left, 1))
    }

    fn picked_on(&self, geometry: &Geometry, at: Point, held: Held, what: &Trigger) -> Option<usize> {
        let id = self.profile.pick_on(geometry, at, held, what)?;
        self.tools.iter().position(|tool| tool.id() == id)
    }

    fn anchors(geometry: &Geometry, at: Point) -> Vec<String> {
        geometry.at(at).into_iter().map(|anchor| anchor.id.to_string()).collect()
    }

    fn holding(&self) -> Option<String> {
        self.active.map(|n| self.tools[n].id().to_owned())
    }

    /// Hand `input` to tool `n` and say what follows. `releasing`: the
    /// gesture has ended, so a tool that doesn't keep previewing lets go.
    fn ask(&mut self, n: usize, geometry: &Geometry, input: &Input, releasing: bool) -> Effects<A> {
        self.asked(n, geometry, input, releasing).0
    }

    /// [`Host::ask`], and whether the tool passed.
    fn asked(&mut self, n: usize, geometry: &Geometry, input: &Input, releasing: bool) -> (Effects<A>, bool) {
        let out = self.tools[n].input(geometry, input);
        let mut effects = Effects::nothing(None);
        let mut passed = false;
        match out {
            Out::Nothing => {
                if releasing {
                    self.active = None;
                    effects.preview = Preview::Clear;
                }
            }
            Out::Cursor(cursor) => effects.cursor = Some(cursor),
            Out::Preview { actions, readout } => effects.preview = Preview::Show { actions, readout },
            Out::Commit(actions) => {
                self.active = None;
                effects.preview = Preview::Clear;
                effects.commit = actions;
            }
            Out::Cancel => {
                self.active = None;
                effects.preview = Preview::Clear;
            }
            Out::Done(actions) => {
                self.active = None;
                if self.armed == Some(n) {
                    self.armed = None;
                }
                effects.preview = Preview::Clear;
                effects.commit = actions;
            }
            // Not this tool's. A press passed (an armed tool letting the
            // profile pick) gives up the gesture it would have started; any
            // other input passed (a key, the held zoom's `z` repeating mid
            // drag) is dropped, and the gesture under way goes on.
            Out::Pass => {
                if self.active == Some(n) && matches!(input, Input::Press { .. }) {
                    self.active = None;
                }
                passed = true;
            }
        }
        effects.holding = self.holding();
        effects.armed = self.armed().map(str::to_owned);
        (effects, passed)
    }

    /// One input from the window.
    pub fn input(&mut self, geometry: &Geometry, raw: &Raw) -> Effects<A> {
        match raw {
            Raw::Down { at, held, button, clicks } => {
                let press = |mark: Option<String>| Input::Press {
                    at: *at,
                    mark,
                    anchors: Self::anchors(geometry, *at),
                    held: *held,
                    button: *button,
                    clicks: *clicks,
                };
                if let Some((n, mark)) = self.mark_at(geometry, *at) {
                    self.active = Some(n);
                    return self.ask(n, geometry, &press(Some(mark)), false);
                }
                if let Some(n) = self.active {
                    return self.ask(n, geometry, &press(None), false);
                }
                // The armed tool first; if it passes, the profile's pick.
                if let Some(n) = self.armed {
                    self.active = Some(n);
                    let (effects, passed) = self.asked(n, geometry, &press(None), false);
                    if !passed {
                        return effects;
                    }
                }
                let Some(n) = self.picked_on(geometry, *at, *held, &Trigger::press(*button, *clicks)) else {
                    return Effects {
                        armed: self.armed().map(str::to_owned),
                        ..Effects::nothing(self.holding())
                    };
                };
                self.active = Some(n);
                self.ask(n, geometry, &press(None), false)
            }
            Raw::Move { at, held } => match self.active {
                Some(n) => self.ask(n, geometry, &Input::Move { at: *at, held: *held }, false),
                None => {
                    let hover = |mark: Option<String>| Input::Hover {
                        at: *at,
                        mark,
                        anchors: Self::anchors(geometry, *at),
                    };
                    if let Some((n, mark)) = self.mark_at(geometry, *at) {
                        return self.ask(n, geometry, &hover(Some(mark)), false);
                    }
                    // The armed tool's cursor; if it passes, the pick's.
                    if let Some(n) = self.armed {
                        let (effects, passed) = self.asked(n, geometry, &hover(None), false);
                        if !passed {
                            return effects;
                        }
                    }
                    match self.picked(geometry, *at, *held) {
                        Some(n) => self.ask(n, geometry, &hover(None), false),
                        None => Effects {
                            cursor: Some("default".into()),
                            ..Effects::nothing(None)
                        },
                    }
                }
            },
            Raw::Up { at, held } => match self.active {
                Some(n) => self.ask(n, geometry, &Input::Release { at: *at, held: *held }, true),
                None => Effects::nothing(None),
            },
            // The wheel: the gesture under way's; else the armed tool's (it
            // may pass); else the profile's wheel pick there.
            Raw::Wheel { at, lines, across, held } => {
                let wheel = Input::Wheel {
                    at: *at,
                    lines: *lines,
                    across: *across,
                    held: *held,
                };
                if let Some(n) = self.active {
                    return self.ask(n, geometry, &wheel, false);
                }
                if let Some(n) = self.armed {
                    let (effects, passed) = self.asked(n, geometry, &wheel, false);
                    if !passed {
                        return effects;
                    }
                }
                match self.picked_on(geometry, *at, *held, &Trigger::Wheel) {
                    Some(n) => self.ask(n, geometry, &wheel, false),
                    None => Effects::nothing(self.holding()),
                }
            }
            // A gesture under way: Escape cancels it, other keys are its.
            // Else the armed tool has the keys (Escape too: it says whether
            // that's done); else they're no tool's.
            Raw::Key { name, held } => match (self.active, self.armed) {
                (Some(n), _) if name == "Escape" => self.ask(n, geometry, &Input::Cancel, true),
                (Some(n), _) | (None, Some(n)) => self.ask(
                    n,
                    geometry,
                    &Input::Key {
                        name: name.clone(),
                        held: *held,
                    },
                    false,
                ),
                (None, None) => Effects::nothing(None),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tool::{Anchor, Hit, Pick, Rect};

    /// A tool that records what it's asked and answers from a script.
    struct Scripted {
        id: &'static str,
        marks: Vec<Mark>,
        answer: fn(&Input) -> Out<&'static str>,
    }

    impl Tool for Scripted {
        type Action = &'static str;
        fn id(&self) -> &str {
            self.id
        }
        fn marks(&self, _: &Geometry) -> Vec<Mark> {
            self.marks.clone()
        }
        fn input(&mut self, _: &Geometry, input: &Input) -> Out<&'static str> {
            (self.answer)(input)
        }
    }

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    fn at(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn geometry() -> Geometry {
        Geometry {
            anchors: vec![
                Anchor::new("lane:1", "lane", r(0.0, 0.0, 500.0, 60.0)),
                Anchor::new("item:1", "item", r(100.0, 0.0, 200.0, 60.0)).inside("lane:1"),
            ],
            ..Geometry::default()
        }
    }

    /// Moves what's pressed: previews while held, commits on release, and
    /// remembers whether it holds anything (so a cancel leaves nothing).
    #[derive(Default)]
    struct Mover {
        holding: bool,
    }

    impl Tool for Mover {
        type Action = &'static str;
        fn id(&self) -> &str {
            "move"
        }
        fn marks(&self, _: &Geometry) -> Vec<Mark> {
            Vec::new()
        }
        fn input(&mut self, _: &Geometry, input: &Input) -> Out<&'static str> {
            match input {
                Input::Hover { .. } => Out::Cursor("grab".into()),
                Input::Press { .. } => {
                    self.holding = true;
                    Out::Nothing
                }
                Input::Move { .. } if self.holding => Out::Preview {
                    actions: vec!["moved"],
                    readout: None,
                },
                Input::Release { .. } if self.holding => {
                    self.holding = false;
                    Out::Commit(vec!["moved"])
                }
                Input::Cancel => {
                    self.holding = false;
                    Out::Cancel
                }
                _ => Out::Nothing,
            }
        }
    }

    fn mover() -> Box<dyn Tool<Action = &'static str>> {
        Box::new(Mover::default())
    }

    /// The mover, checked against the contract's promises.
    struct MoverRig(Mover);

    impl tool_conformance::Rig for MoverRig {
        type Tool = Mover;
        fn tool(&mut self) -> &mut Mover {
            &mut self.0
        }
        fn geometry(&self) -> Geometry {
            geometry()
        }
        fn start(&self) -> Vec<Input> {
            vec![
                Input::Press {
                    at: at(200.0, 40.0),
                    mark: None,
                    anchors: vec!["item:1".into()],
                    held: Held::NONE,
                    button: Button::Left,
                    clicks: 1,
                },
                Input::Move {
                    at: at(260.0, 40.0),
                    held: Held::NONE,
                },
            ]
        }
        fn finish(&self) -> Input {
            Input::Release {
                at: at(260.0, 40.0),
                held: Held::NONE,
            }
        }
    }

    fn mover_rig() -> MoverRig {
        MoverRig(Mover::default())
    }

    tool_conformance::suite!(mover_rig);

    /// A tool of several steps with a handle: a release previews (the next
    /// step), Enter commits.
    fn stepper() -> Box<dyn Tool<Action = &'static str>> {
        Box::new(Scripted {
            id: "stepper",
            marks: vec![Mark {
                name: "handle".into(),
                page: "tool.handle".into(),
                rect: r(140.0, 10.0, 20.0, 20.0),
                fields: Vec::new(),
                hit: Some(Hit {
                    cursor: "ew-resize".into(),
                    order: 1,
                }),
            }],
            answer: |input| match input {
                Input::Hover { mark: Some(_), .. } => Out::Cursor("ew-resize".into()),
                Input::Press { mark, .. } if mark.as_deref() == Some("handle") => Out::Nothing,
                Input::Move { .. } | Input::Release { .. } => Out::Preview {
                    actions: vec!["stretched"],
                    readout: Some("x1.5".into()),
                },
                Input::Key { name, .. } if name == "Enter" => Out::Commit(vec!["stretched"]),
                Input::Cancel => Out::Cancel,
                _ => Out::Nothing,
            },
        })
    }

    fn host() -> Host<&'static str> {
        Host::new(
            vec![mover(), stepper()],
            Profile {
                name: "test".into(),
                picks: vec![Pick {
                    over: "item".into(),
                    held: Some(Held::NONE),
                    on: Trigger::default(),
                    tool: "move".into(),
                }],
            },
        )
    }

    /// A key the gesture under way passes (the armed zoom's own `z`,
    /// repeating while it is held) is dropped, not the gesture: the drag
    /// still previews and commits. It used to end the gesture at the first
    /// repeat, half a second in, and the release then wrote nothing.
    #[test]
    fn a_key_the_gesture_passes_is_dropped_and_the_gesture_goes_on() {
        let zoom = Box::new(Scripted {
            id: "zoom",
            marks: Vec::new(),
            answer: |input| match input {
                Input::Press { .. } => Out::Cursor("zoom-in".into()),
                Input::Move { .. } => Out::Preview {
                    actions: vec!["zoomed"],
                    readout: None,
                },
                Input::Release { .. } => Out::Commit(vec!["zoomed"]),
                Input::Key { .. } => Out::Pass,
                _ => Out::Nothing,
            },
        });
        let geometry = geometry();
        let mut host: Host<&'static str> = Host::new(vec![mover(), zoom], Profile::default());
        assert!(host.arm("zoom"));
        assert_eq!(
            host.input(
                &geometry,
                &Raw::Down {
                    at: at(400.0, 40.0),
                    held: Held::NONE,
                    button: Button::Left,
                    clicks: 1
                }
            )
            .holding
            .as_deref(),
            Some("zoom")
        );
        host.input(
            &geometry,
            &Raw::Move {
                at: at(420.0, 40.0),
                held: Held::NONE,
            },
        );
        let repeated = host.input(
            &geometry,
            &Raw::Key {
                name: "z".into(),
                held: Held::NONE,
            },
        );
        assert_eq!(
            (repeated.holding.as_deref(), repeated.commit),
            (Some("zoom"), Vec::new()),
            "the key dropped, the drag held"
        );
        let moved = host.input(
            &geometry,
            &Raw::Move {
                at: at(460.0, 40.0),
                held: Held::NONE,
            },
        );
        assert_eq!(
            moved.preview,
            Preview::Show {
                actions: vec!["zoomed"],
                readout: None
            },
            "still zooming after the key"
        );
        let done = host.input(
            &geometry,
            &Raw::Up {
                at: at(460.0, 40.0),
                held: Held::NONE,
            },
        );
        assert_eq!(
            (done.commit, done.holding, done.armed.as_deref()),
            (vec!["zoomed"], None, Some("zoom"))
        );
    }

    #[test]
    fn a_press_goes_to_the_profiles_tool_which_holds_until_it_commits_once() {
        let (geometry, mut host) = (geometry(), host());
        assert_eq!(
            host.input(
                &geometry,
                &Raw::Move {
                    at: at(200.0, 40.0),
                    held: Held::NONE
                }
            )
            .cursor
            .as_deref(),
            Some("grab"),
            "hover asks the tool under it"
        );
        assert_eq!(
            host.input(
                &geometry,
                &Raw::Down {
                    at: at(200.0, 40.0),
                    held: Held::NONE,
                    button: Button::Left,
                    clicks: 1
                }
            )
            .holding
            .as_deref(),
            Some("move")
        );
        let moved = host.input(
            &geometry,
            &Raw::Move {
                at: at(260.0, 40.0),
                held: Held::NONE,
            },
        );
        assert_eq!(
            moved.preview,
            Preview::Show {
                actions: vec!["moved"],
                readout: None
            }
        );
        assert!(moved.commit.is_empty(), "nothing written while it moves");
        let done = host.input(
            &geometry,
            &Raw::Up {
                at: at(260.0, 40.0),
                held: Held::NONE,
            },
        );
        assert_eq!((done.commit, done.preview, done.holding), (vec!["moved"], Preview::Clear, None));
    }

    #[test]
    fn a_press_on_a_tools_own_mark_goes_to_it_over_the_profile() {
        let (geometry, mut host) = (geometry(), host());
        assert_eq!(
            host.input(
                &geometry,
                &Raw::Move {
                    at: at(150.0, 20.0),
                    held: Held::NONE
                }
            )
            .cursor
            .as_deref(),
            Some("ew-resize")
        );
        assert_eq!(
            host.input(
                &geometry,
                &Raw::Down {
                    at: at(150.0, 20.0),
                    held: Held::NONE,
                    button: Button::Left,
                    clicks: 1
                }
            )
            .holding
            .as_deref(),
            Some("stepper")
        );
        assert_eq!(host.marks(&geometry).len(), 1, "its handle, drawn");
    }

    #[test]
    fn a_tool_of_several_steps_keeps_the_input_after_a_release_until_it_commits_or_is_cancelled() {
        let (geometry, mut host) = (geometry(), host());
        host.input(
            &geometry,
            &Raw::Down {
                at: at(150.0, 20.0),
                held: Held::NONE,
                button: Button::Left,
                clicks: 1,
            },
        );
        let step = host.input(
            &geometry,
            &Raw::Up {
                at: at(170.0, 20.0),
                held: Held::NONE,
            },
        );
        assert_eq!(
            (step.holding.as_deref(), step.preview),
            (
                Some("stepper"),
                Preview::Show {
                    actions: vec!["stretched"],
                    readout: Some("x1.5".into())
                }
            )
        );
        let done = host.input(
            &geometry,
            &Raw::Key {
                name: "Enter".into(),
                held: Held::NONE,
            },
        );
        assert_eq!((done.commit, done.holding), (vec!["stretched"], None));

        host.input(
            &geometry,
            &Raw::Down {
                at: at(150.0, 20.0),
                held: Held::NONE,
                button: Button::Left,
                clicks: 1,
            },
        );
        host.input(
            &geometry,
            &Raw::Up {
                at: at(170.0, 20.0),
                held: Held::NONE,
            },
        );
        let gone = host.input(
            &geometry,
            &Raw::Key {
                name: "Escape".into(),
                held: Held::NONE,
            },
        );
        assert_eq!(
            (gone.commit.len(), gone.preview, gone.holding),
            (0, Preview::Clear, None),
            "escape: nothing written, the preview gone"
        );
    }

    /// A keyboard editor: keys only, each chord written as it's typed,
    /// done on Escape; a press isn't its (it passes).
    #[derive(Default)]
    struct Keys;

    impl Tool for Keys {
        type Action = &'static str;
        fn id(&self) -> &str {
            "keys"
        }
        fn marks(&self, _: &Geometry) -> Vec<Mark> {
            Vec::new()
        }
        fn input(&mut self, _: &Geometry, input: &Input) -> Out<&'static str> {
            match input {
                Input::Key { name, .. } if name == "Escape" => Out::Done(Vec::new()),
                Input::Key { name, .. } if name == "c" => Out::Commit(vec!["C"]),
                Input::Key { name, .. } if name == "g" => Out::Commit(vec!["G"]),
                Input::Press { .. } => Out::Pass,
                _ => Out::Nothing,
            }
        }
    }

    #[test]
    fn an_armed_tool_keeps_the_keys_across_its_commits_until_it_is_done() {
        let geometry = geometry();
        let mut host: Host<&'static str> = Host::new(
            vec![mover(), Box::new(Keys)],
            Profile {
                name: "test".into(),
                picks: vec![Pick {
                    over: "item".into(),
                    held: Some(Held::NONE),
                    on: Trigger::default(),
                    tool: "move".into(),
                }],
            },
        );
        let key = |name: &str| Raw::Key {
            name: name.into(),
            held: Held::NONE,
        };
        assert_eq!(
            host.input(&geometry, &key("c")).commit,
            Vec::<&str>::new(),
            "no tool armed: a key is no tool's"
        );
        assert!(host.arm("keys"));
        assert_eq!(host.input(&geometry, &key("c")).commit, vec!["C"]);
        let second = host.input(&geometry, &key("g"));
        assert_eq!(
            (second.commit, second.armed.as_deref()),
            (vec!["G"], Some("keys")),
            "still armed after a commit: the next chord is its"
        );
        // A press it passes on goes to the profile's pick, and back.
        assert_eq!(
            host.input(
                &geometry,
                &Raw::Down {
                    at: at(200.0, 40.0),
                    held: Held::NONE,
                    button: Button::Left,
                    clicks: 1
                }
            )
            .holding
            .as_deref(),
            Some("move")
        );
        host.input(
            &geometry,
            &Raw::Up {
                at: at(260.0, 40.0),
                held: Held::NONE,
            },
        );
        assert_eq!(host.armed(), Some("keys"), "armed through someone else's gesture");
        let done = host.input(&geometry, &key("Escape"));
        assert_eq!((done.armed, host.armed()), (None, None), "done: disarmed");
        assert_eq!(host.input(&geometry, &key("c")).commit, Vec::<&str>::new());
    }

    /// A tool that says what it was handed.
    struct Says(&'static str);

    impl Tool for Says {
        type Action = &'static str;
        fn id(&self) -> &str {
            self.0
        }
        fn marks(&self, _: &Geometry) -> Vec<Mark> {
            Vec::new()
        }
        fn input(&mut self, _: &Geometry, input: &Input) -> Out<&'static str> {
            match input {
                Input::Release { .. } | Input::Wheel { .. } => Out::Commit(vec![self.0]),
                _ => Out::Nothing,
            }
        }
    }

    #[test]
    fn a_middle_drag_a_right_click_a_double_click_and_the_wheel_go_to_what_the_profile_binds_them_to() {
        let geometry = geometry();
        let pick = |on: Trigger, tool: &str| Pick {
            over: "lane".into(),
            held: None,
            on,
            tool: tool.into(),
        };
        let profile = Profile {
            name: "test".into(),
            picks: vec![
                pick(
                    Trigger::Press {
                        button: Button::Middle,
                        clicks: None,
                    },
                    "pan",
                ),
                pick(Trigger::press(Button::Right, 1), "menu"),
                pick(Trigger::press(Button::Left, 2), "rename"),
                pick(Trigger::Wheel, "zoom"),
            ],
        };
        let mut host: Host<&'static str> = Host::new(
            vec![
                Box::new(Says("pan")),
                Box::new(Says("menu")),
                Box::new(Says("rename")),
                Box::new(Says("zoom")),
            ],
            profile,
        );
        let press_release = |host: &mut Host<&'static str>, button: Button, clicks: u8| {
            host.input(
                &geometry,
                &Raw::Down {
                    at: at(400.0, 20.0),
                    held: Held::NONE,
                    button,
                    clicks,
                },
            );
            host.input(
                &geometry,
                &Raw::Move {
                    at: at(420.0, 20.0),
                    held: Held::NONE,
                },
            );
            host.input(
                &geometry,
                &Raw::Up {
                    at: at(420.0, 20.0),
                    held: Held::NONE,
                },
            )
            .commit
        };
        assert_eq!(press_release(&mut host, Button::Middle, 1), vec!["pan"], "a middle-button drag");
        assert_eq!(press_release(&mut host, Button::Right, 1), vec!["menu"], "a right-click");
        assert_eq!(press_release(&mut host, Button::Left, 2), vec!["rename"], "a double-click");
        assert_eq!(
            press_release(&mut host, Button::Left, 1),
            Vec::<&str>::new(),
            "a single left press: nothing bound"
        );
        assert_eq!(
            host.input(
                &geometry,
                &Raw::Wheel {
                    at: at(400.0, 20.0),
                    lines: 1.0,
                    across: 0.0,
                    held: Held::NONE
                }
            )
            .commit,
            vec!["zoom"]
        );
    }

    #[test]
    fn a_press_nothing_is_bound_on_does_nothing() {
        let (geometry, mut host) = (geometry(), host());
        let pressed = host.input(
            &geometry,
            &Raw::Down {
                at: at(400.0, 20.0),
                held: Held::NONE,
                button: Button::Left,
                clicks: 1,
            },
        );
        assert_eq!((pressed.holding, pressed.commit.len()), (None, 0), "the lane has no pick here");
        assert_eq!(
            host.input(
                &geometry,
                &Raw::Up {
                    at: at(400.0, 20.0),
                    held: Held::NONE
                }
            )
            .preview,
            Preview::Keep
        );
    }
}
