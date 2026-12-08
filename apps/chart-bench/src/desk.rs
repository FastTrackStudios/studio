//! The song in memory: a project holding one chart item, edited only by
//! chart actions (`chart_editing::edit_song`), each one undo step. No
//! engine: nothing plays, nothing is heard.

#[cfg(feature = "window")]
pub mod window;

use chart::{ChartAction, ChartPage};
use keyflow_lang::edit::{InputState, Pos};
use notation_view::gesture::{self, Editing, Held, Selected};
use notation_view::modes::{self, Input, Model};
use project::ProjectState;

/// The song, its undo and redo, and a count of its changes.
#[derive(Debug, Clone)]
pub struct Desk {
    project: ProjectState,
    undo: Vec<ProjectState>,
    redo: Vec<ProjectState>,
    revision: u64,
}

/// What the chart view draws: the chart's page and its `.kf`, as its
/// author wrote it while that still says what the MIDI says.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reading {
    pub page: ChartPage,
    pub text: String,
}

impl Desk {
    /// A song whose chart is `text` (the `.kf` read in).
    pub fn open(text: &str) -> Result<Desk, String> {
        let mut desk = Desk {
            project: ProjectState::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
        };
        desk.execute(ChartAction::SetChartText { text: text.to_owned() })?;
        desk.undo.clear();
        Ok(desk)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn reading(&self) -> Reading {
        Reading {
            page: chart_editing::page(&self.project, chart_editing::UNTITLED),
            text: chart_editing::chart_source(&self.project, chart_editing::UNTITLED).unwrap_or_default(),
        }
    }

    /// The chart as `.kf`, written out from the chart item's MIDI.
    pub fn export(&self) -> Option<String> {
        chart_editing::chart_text(&self.project, chart_editing::UNTITLED)
    }

    /// `action` done to the chart: one step, or refused with why.
    pub fn execute(&mut self, action: ChartAction) -> Result<(), String> {
        let actions = chart_editing::edit_song(&self.project, &action).map_err(|why| why.to_string())?;
        let next = self.project.apply_all(&actions).map_err(|why| why.to_string())?;
        self.undo.push(std::mem::replace(&mut self.project, next));
        self.redo.clear();
        self.revision += 1;
        Ok(())
    }

    /// The step before, if there is one.
    pub fn undo(&mut self) -> bool {
        let Some(before) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.project, before));
        self.revision += 1;
        true
    }

    /// The step undone last, again.
    pub fn redo(&mut self) -> bool {
        let Some(after) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.project, after));
        self.revision += 1;
        true
    }
}

const PLAIN: Held = Held {
    shift: false,
    ctrl: false,
    alt: false,
};

/// `keys` in the input modes from `input`, each edit done to `desk`.
fn type_keys(desk: &mut Desk, mut input: Input, keys: &[(&str, Held)]) -> Result<Input, String> {
    for (key, held) in keys {
        let model = Model::read(&desk.reading().text)?;
        let step = modes::key(&model, &input, key, *held).ok_or(format!("{key} isn't an input key"))?;
        if let Some(action) = step.action {
            desk.execute(action)?;
        }
        if let Some(said) = step.said.filter(|_| step.input == input) {
            return Err(said);
        }
        input = step.input;
    }
    Ok(input)
}

/// One edit in each input mode, made as the chart view makes it, the
/// chart written out as `.kf` and read back in, then every step undone:
/// what `--check` prints (and the app's test runs).
pub fn check(mut desk: Desk) -> Result<String, String> {
    let opened = desk.reading();
    let bar = |desk: &Desk, n: u32| -> Vec<String> {
        desk.reading()
            .page
            .bar(n)
            .map(|b| {
                b.slots
                    .iter()
                    .filter_map(|s| match &s.kind {
                        chart::SlotKind::Chord { symbol, .. } => Some(symbol.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut said = Vec::new();
    // Normal: bar 1's first beat selected, Ctrl+K, a chord typed, Enter.
    let page = desk.reading().page;
    let mut editing = Editing {
        selected: Selected::Beat { bar: 1, beat: 1 },
        typing: None,
    };
    for (key, held) in [
        ("k", Held { ctrl: true, ..PLAIN }),
        ("E", PLAIN),
        ("m", PLAIN),
        ("7", PLAIN),
        ("Enter", PLAIN),
    ] {
        let out = gesture::key(&page, &editing, key, held);
        editing = out.editing;
        if let Some(action) = out.action {
            desk.execute(action)?;
        }
    }
    said.push(format!("normal: Ctrl+K Em7 Enter on bar 1 → {:?}", bar(&desk, 1)));
    // By note name: N, a half (6), F — at bar 2's start.
    let at_bar_2 = Input {
        state: InputState {
            cursor: Pos { bar: 1, tick: 0 },
            ..InputState::default()
        },
        typed: String::new(),
    };
    let after = type_keys(&mut desk, at_bar_2, &[("n", PLAIN), ("6", PLAIN), ("f", PLAIN), ("Escape", PLAIN)])?;
    said.push(format!(
        "by note name: N 6 F Esc at bar 2 → {:?} ({:?})",
        bar(&desk, 2),
        after.mode()
    ));
    // By duration: Shift+N, the pitch cursor up a step, a quarter (5) — at bar 3.
    let at_bar_3 = Input {
        state: InputState {
            cursor: Pos { bar: 2, tick: 0 },
            ..InputState::default()
        },
        typed: String::new(),
    };
    let before = desk.revision();
    type_keys(
        &mut desk,
        at_bar_3,
        &[
            ("N", Held { shift: true, ..PLAIN }),
            ("ArrowUp", PLAIN),
            ("5", PLAIN),
            ("Escape", PLAIN),
        ],
    )?;
    said.push(format!(
        "by duration: Shift+N ↑ 5 Esc at bar 3 → {:?} ({} step)",
        bar(&desk, 3),
        desk.revision() - before
    ));
    // Via syntax: Ctrl+T, two bars typed, Enter — at bar 5.
    let at_bar_5 = Input {
        state: InputState {
            cursor: Pos { bar: 4, tick: 0 },
            ..InputState::default()
        },
        typed: String::new(),
    };
    let mut keys: Vec<(String, Held)> = vec![("t".into(), Held { ctrl: true, ..PLAIN })];
    keys.extend("Bbmaj7 // C // | F".chars().map(|c| (c.to_string(), PLAIN)));
    keys.push(("Enter".into(), PLAIN));
    let keys: Vec<(&str, Held)> = keys.iter().map(|(k, h)| (k.as_str(), *h)).collect();
    type_keys(&mut desk, at_bar_5, &keys)?;
    said.push(format!(
        "via syntax: Ctrl+T \"Bbmaj7 // C // | F\" Enter at bar 5 → {:?} {:?}",
        bar(&desk, 5),
        bar(&desk, 6)
    ));
    // The whole chart out as .kf and in again: the same chart.
    let exported = desk.export().ok_or("no chart to write out")?;
    let again = Desk::open(&exported)?;
    said.push(format!(
        ".kf out and in: the same chart: {}",
        again.reading().page == desk.reading().page
    ));
    let mut undone = 0;
    while desk.undo() {
        undone += 1;
    }
    said.push(format!(
        "undone {undone}: back to the chart as opened: {}",
        desk.reading() == opened
    ));
    Ok(said.join("\n"))
}
