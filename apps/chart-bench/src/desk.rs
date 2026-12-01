//! The song in memory: a project holding one chart item, edited only by
//! chart actions (`chart_editing::edit_song`), each one undo step. No
//! engine: nothing plays, nothing is heard.

#[cfg(feature = "window")]
pub mod window;

use chart::ChartAction;
use chart_editor_view::Reading;
use notation_view::gesture::{self, Editing, Held, Selected};
use project::ProjectState;

/// The song, its undo and redo, and a count of its changes.
#[derive(Debug, Clone)]
pub struct Desk {
    project: ProjectState,
    undo: Vec<ProjectState>,
    redo: Vec<ProjectState>,
    revision: u64,
}

impl Desk {
    /// A song whose chart is `text`.
    pub fn open(text: &str) -> Result<Desk, String> {
        let mut desk = Desk { project: ProjectState::default(), undo: Vec::new(), redo: Vec::new(), revision: 0 };
        desk.execute(ChartAction::SetChartText { text: text.to_owned() })?;
        desk.undo.clear();
        Ok(desk)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// What the modes draw.
    pub fn reading(&self) -> Reading {
        chart_editor_view::read(&self.project)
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

/// One edit in each mode, made as that mode makes it, then each undone:
/// what `--check` prints (and the app's test runs).
pub fn check(mut desk: Desk) -> Result<String, String> {
    let opened = desk.reading();
    let mut said = Vec::new();
    // Chart mode: the chart view sends a chord typed on a beat.
    let first = opened.page.bars().next().ok_or("the chart has no bars")?.number;
    let chord = ChartAction::SetChord { bar: first, beat: 1, chord: "Em7".into() };
    desk.execute(chord.clone())?;
    said.push(format!("chart: set_chord on bar {first} → {:?}", line(&desk, first)));
    // Engraved mode: a press on bar 2's first beat, Ctrl+K, typed, Enter.
    let second = opened.page.bars().nth(1).ok_or("the chart has one bar")?.number;
    let page = desk.reading().page;
    let mut editing = Editing { selected: Selected::Beat { bar: second, beat: 1 }, typing: None };
    let mut sent = Vec::new();
    for (key, held) in [("k", Held { shift: false, ctrl: true }), ("B", Held::default()), ("b", Held::default()), ("m", Held::default()), ("a", Held::default()), ("j", Held::default()), ("7", Held::default()), ("Enter", Held::default())] {
        let out = gesture::key(&page, &editing, key, held);
        editing = out.editing;
        sent.extend(out.action);
    }
    for action in sent {
        desk.execute(action)?;
    }
    said.push(format!("engraved: Ctrl+K Bbmaj7 Enter on bar {second} → {:?}", line(&desk, second)));
    // Text mode: the source with one more bar's chord changed, sent whole.
    let text = desk.reading().text;
    let typed = text.replacen("Em7", "C#m7b5", 1);
    desk.execute(ChartAction::SetChartText { text: typed.clone() })?;
    said.push(format!("text: set_chart_text → bar {first} {:?}, the source kept as typed: {}", line(&desk, first), desk.reading().text == typed));
    let mut undone = 0;
    while desk.undo() {
        undone += 1;
    }
    said.push(format!("undone {undone}: back to the chart as opened: {}", desk.reading() == opened));
    Ok(said.join("\n"))
}

/// Bar `bar`'s chord symbols, in order.
fn line(desk: &Desk, bar: u32) -> Vec<String> {
    desk.reading()
        .page
        .bar(bar)
        .map(|bar| {
            bar.slots
                .iter()
                .filter_map(|slot| match &slot.kind {
                    chart::SlotKind::Chord { symbol, .. } => Some(symbol.clone()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}
