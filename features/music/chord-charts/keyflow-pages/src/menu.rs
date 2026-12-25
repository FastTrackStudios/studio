//! The chart's right-click menu, as MuseScore's: what can be done to what's
//! selected, at the pointer. A right press selects what's under it first
//! ([`notation_view::EngravedPage`]'s `onmenu`), so every row here acts on
//! the selection, by the same action its key runs.

use app_frame::look::{DIM, INK, PILL, RIM};
use app_shell::ui::FormFactor;
use chart::{Articulation, ChartViewAction as V, Starts};
use dioxus::prelude::*;
use notation_view::PageState;
use notation_view::gesture::Selected;

use crate::actions::{Action, Mark};
use crate::state::Keyflow;
use crate::touch_bar::{SIDE, TALL};

/// What a row runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Runs {
    /// One of the window's actions.
    Window(Action),
    /// One of the page's that the window has no action for: its name here,
    /// and its key.
    Page { view: V, id: &'static str, key: &'static str },
}

/// A row of the menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub runs: Runs,
}

impl Row {
    const fn window(label: &'static str, action: Action) -> Row {
        Row {
            label,
            runs: Runs::Window(action),
        }
    }

    const fn page(label: &'static str, view: V, id: &'static str, key: &'static str) -> Row {
        Row {
            label,
            runs: Runs::Page { view, id, key },
        }
    }

    /// Its name, as a script finds it.
    fn id(self) -> String {
        match self.runs {
            Runs::Window(action) => action.id(),
            Runs::Page { id, .. } => id.to_owned(),
        }
    }

    fn key(self) -> &'static str {
        match self.runs {
            Runs::Window(action) => action.key_here(),
            Runs::Page { key, .. } => key,
        }
    }
}

/// What there is to paste.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Copied {
    /// Bars or their chords, by the window's Copy.
    pub bars: bool,
    /// Notes, by the page's.
    pub notes: bool,
}

/// The menu's rows for what `page` has selected and what was `copied`, in
/// groups with a line between: only those that do something to it.
#[must_use]
pub fn rows(page: &PageState, copied: Copied) -> Vec<Vec<Row>> {
    let in_a_bar = page.selected.bar().is_some();
    let one_bar = matches!(page.selected, Selected::Bar(_) | Selected::Beat { .. });
    // Notes picked themselves, not a bar with its notes.
    let noted = page.notes.is_some();
    let alone = noted && matches!(page.selected, Selected::Beat { .. });
    // A rest can't be tied, marked or respelled.
    let pitched = page.notes.is_some_and(|common| !common.rests);
    let groups = [
        clipboard_rows(page, alone, copied),
        vec![
            (one_bar || noted, Row::page("Delete", V::ChartDelete, "notes.delete", "Delete")),
            (
                alone,
                Row::page("Delete and close up", V::ChartRemoveBar, "notes.close-up", "Ctrl+Delete"),
            ),
        ],
        vec![
            (pitched, Row::window("Tie", Action::Tie)),
            (pitched, Row::window("Slur", Action::Slur)),
            // On a bar these mark its first chord, not its notes.
            (pitched && alone, Row::window("Accent", Action::Articulate(Articulation::Accent))),
            (
                pitched && alone,
                Row::window("Staccato", Action::Articulate(Articulation::Staccato)),
            ),
            (pitched, Row::page("Respell", V::RespellNote, "notes.respell", "J")),
            (pitched, Row::page("Flip the stem", V::FlipStem, "notes.flip-stem", "X")),
        ],
        rhythm_rows(page, pitched && alone, in_a_bar && !alone),
        vec![
            (one_bar, Row::window("Add chord", Action::TypeChord)),
            (one_bar, Row::window("Words", Action::Words)),
            // A chord's symbol is its beat; on notes it is theirs.
            (
                matches!(page.selected, Selected::Beat { .. }) && !noted,
                Row::window("Fretboard shape…", Action::Frets),
            ),
        ],
        // On notes these are their bar's, and the key closes up what is left
        // of it.
        vec![
            (in_a_bar && !alone, Row::window("Add a bar after", Action::AddBar)),
            (one_bar && !alone, Row::window("Remove the bar", Action::RemoveBar)),
            (
                one_bar && !alone && page.selected.bar() == Some(1),
                Row::window("A quarter's pickup before it", Action::Pickup(1, 4)),
            ),
            (
                one_bar && !alone,
                Row::window("Start a line here", Action::Mark(Mark::Break(Starts::Line))),
            ),
            (
                one_bar && !alone,
                Row::window("Start a page here", Action::Mark(Mark::Break(Starts::Page))),
            ),
        ],
        vec![
            (true, Row::window("Go to a bar or section", Action::GoTo)),
            (true, Row::window("Transpose to a key", Action::TransposeTo)),
            (
                true,
                Row::page("Select whole chart", V::SelectWholeChart, "chart.select-all", "Ctrl+A"),
            ),
            (
                alone,
                Row::page("Select similar", V::SelectSimilarNotes, "notes.select-similar", ""),
            ),
            (
                alone,
                Row::page(
                    "Select similar in these bars",
                    V::SelectSimilarInRange,
                    "notes.select-similar-in-range",
                    "",
                ),
            ),
        ],
    ];
    let fitting = |group: Vec<(bool, Row)>| group.into_iter().filter_map(|(fits, row)| fits.then_some(row)).collect::<Vec<_>>();
    groups.into_iter().map(fitting).filter(|group| !group.is_empty()).collect()
}

/// Cut, Copy and the pastes of what was `copied`, for what `page` has
/// selected (`alone`: notes, not a bar): notes only at half or double their
/// length, or swapped.
fn clipboard_rows(page: &PageState, alone: bool, copied: Copied) -> Vec<(bool, Row)> {
    let in_a_bar = page.selected.bar().is_some();
    let bars = matches!(page.selected, Selected::Bar(_) | Selected::Bars { .. });
    let stretched = in_a_bar && copied.notes;
    vec![
        (alone || bars, Row::window("Cut", Action::CutNotes)),
        (in_a_bar, Row::window("Copy", Action::CopyBars)),
        (bars, Row::window("Copy the chords only", Action::CopyChords)),
        (in_a_bar && (copied.bars || copied.notes), Row::window("Paste", Action::PasteBars)),
        (
            in_a_bar && !alone && copied.bars,
            Row::window("Paste as new bars before", Action::PasteAsNewBars),
        ),
        (
            stretched,
            Row::page("Paste at half length", V::ChartPasteHalf, "notes.paste-half", "Ctrl+Shift+Q"),
        ),
        (
            stretched,
            Row::page("Paste at double length", V::ChartPasteDouble, "notes.paste-double", "Ctrl+Shift+W"),
        ),
        (
            page.notes.is_some() && copied.notes,
            Row::page("Swap with copied", V::ChartSwap, "notes.swap", "Ctrl+Shift+X"),
        ),
    ]
}

/// The rhythm and the voice of `notes` picked, or the voices of `bars`
/// where the second has something.
fn rhythm_rows(page: &PageState, notes: bool, bars: bool) -> Vec<(bool, Row)> {
    let picks = &page.input.picks;
    let to_voice = if picks.first().is_some_and(|pick| pick.voice > 0) {
        Row::page("Move to voice 1", V::SetVoice { voice: 1 }, "notes.voice-1", "Ctrl+Alt+1")
    } else {
        Row::page("Move to voice 2", V::SetVoice { voice: 2 }, "notes.voice-2", "Ctrl+Alt+2")
    };
    vec![
        (notes, Row::page("Regroup rhythm", V::RegroupRhythms, "notes.regroup", "")),
        (
            notes,
            Row::page("Hold to the next note", V::ExtendToNextNote, "notes.hold", "Alt+W"),
        ),
        (notes, to_voice),
        (
            bars && picks.iter().any(|pick| pick.voice == 1),
            Row::page("Exchange voices 1 and 2", V::ExchangeVoices, "bars.exchange-voices", ""),
        ),
    ]
}

/// The menu's width, a row's height, a line's with its margins, and the
/// box's padding and edge on one side, px.
const WIDTH: f64 = 236.0;
const ROW: f64 = 24.0;
const LINE: f64 = 9.0;
const EDGE: f64 = 5.0;

/// By finger: a row's height, and what stays clear under the menu besides
/// the chart's own keys, which opened it: a docked window's status line.
const TOUCH_ROW: f64 = 44.0;
const STATUS: f64 = 32.0;

/// `groups` without what the keys under the menu do, and with the palette,
/// unless it is there beside the chart (`palette`).
fn beyond_the_keys(groups: Vec<Vec<Row>>, palette: bool) -> Vec<Vec<Row>> {
    let on_a_key = |row: &Row| {
        matches!(
            row.runs,
            Runs::Window(Action::CutNotes | Action::CopyBars | Action::PasteBars | Action::Tie | Action::Slur | Action::Articulate(_))
                | Runs::Page { view: V::ChartDelete, .. }
        )
    };
    let all = (!palette).then(|| vec![Row::window("All marks and symbols", Action::Palette)]);
    all.into_iter()
        .chain(groups)
        .map(|group| group.into_iter().filter(|row| !on_a_key(row)).collect::<Vec<_>>())
        .filter(|group| !group.is_empty())
        .collect()
}

/// What stays clear in a window of `room`: a phone on its side has two rows
/// of keys less.
fn foot((width, height): (f64, f64)) -> f64 {
    match FormFactor::for_width(width) {
        FormFactor::Phone => TALL + 2.0,
        _ if width > height && height < 500.0 => TALL + 2.0 - 2.0 * SIDE,
        _ => TALL + STATUS,
    }
}

/// Where the menu of `groups` goes by finger, and how high it is there: over
/// the keys at the foot, at the right, what doesn't fit scrolled to. It then
/// ends half way down a row, so there is seen to be more.
fn over_the_keys(groups: &[Vec<Row>], room: (f64, f64)) -> ((f64, f64), f64) {
    let (tall, most) = (height(groups, TOUCH_ROW), (room.1 - foot(room) - 16.0).max(TOUCH_ROW));
    let shown = if tall <= most { tall } else { half_way(groups, most) };
    (
        ((room.0 - WIDTH - 8.0).max(0.0), (room.1 - foot(room) - 8.0 - shown).max(0.0)),
        shown,
    )
}

/// The most of a menu of `groups` within `most` that ends half way down a row.
fn half_way(groups: &[Vec<Row>], most: f64) -> f64 {
    let mut top = EDGE;
    let mut middles = Vec::new();
    for group in groups {
        middles.extend((0..group.len()).map(|n| top + (n as f64 + 0.5) * TOUCH_ROW));
        top += group.len() as f64 * TOUCH_ROW + LINE;
    }
    middles.into_iter().rfind(|middle| *middle <= most).unwrap_or(most)
}

/// How tall the menu of `groups` is with rows `row` high, px.
fn height(groups: &[Vec<Row>], row: f64) -> f64 {
    let rows: usize = groups.iter().map(Vec::len).sum();
    rows as f64 * row + groups.len().saturating_sub(1) as f64 * LINE + 2.0 * EDGE
}

/// Where a menu `size` asked for at `at` goes to be whole in a window of
/// `room`: moved left or up as far as it must, never past the top left.
fn placed(at: (f64, f64), size: (f64, f64), room: Option<(f64, f64)>) -> (f64, f64) {
    let Some(room) = room else { return at };
    (at.0.min(room.0 - size.0).max(0.0), at.1.min(room.1 - size.1).max(0.0))
}

/// The menu opened at `at`, the window's px.
pub(crate) fn open(keyflow: Keyflow, at: (f64, f64)) {
    let mut menu = keyflow.menu;
    menu.set(Some(at));
}

/// The menu gone, and the keyboard the page's again.
fn close(keyflow: Keyflow) {
    let mut menu = keyflow.menu;
    menu.set(None);
    // A field opened by finger has the keyboard.
    if keyflow.touch_pane().is_none() {
        keyflow.page_takes_keys();
    }
}

/// A key pressed in the window: an open menu closes. True when that was all
/// it was for (Escape); any other key then does what it always does.
pub(crate) fn key_down(keyflow: Keyflow, name: &str) -> bool {
    if keyflow.menu.peek().is_none() {
        return false;
    }
    close(keyflow);
    name == "Escape"
}

/// A row pressed: what it runs run, as its key would.
fn choose(keyflow: Keyflow, runs: Runs) {
    // First: what it runs may open a field, which takes the keyboard.
    close(keyflow);
    match runs {
        Runs::Window(action) => keyflow.run(action),
        Runs::Page { view, .. } => {
            let refused = keyflow.keys().run(view).err();
            let mut said = keyflow.said;
            said.set(refused);
        }
    }
}

/// The menu, while it's open, over a layer that takes the press outside it.
#[component]
pub fn ChartMenu() -> Element {
    let keyflow: Keyflow = use_context();
    let Some(at) = (keyflow.menu)() else {
        return rsx! {};
    };
    let copied = Copied {
        bars: keyflow.clipboard.read().is_some(),
        notes: notation_view::picks::copied(),
    };
    let groups = rows(&keyflow.page.read(), copied);
    let room = (keyflow.viewport)();
    let by_finger = room.filter(|_| keyflow.touch_pane().is_some());
    let groups = if by_finger.is_some() {
        beyond_the_keys(groups, !keyflow.phone() && keyflow.shown_layout().left.shown)
    } else {
        groups
    };
    let ((left, top), tallest) = match by_finger {
        Some(room) => {
            let (at, shown) = over_the_keys(&groups, room);
            (at, format!("{shown}px"))
        }
        None => (placed(at, (WIDTH, height(&groups, ROW)), room), "100%".to_owned()),
    };
    let font = if by_finger.is_some() { 16 } else { 12 };
    rsx! {
        div {
            "data-chart-menu-outside": "",
            style: "position:absolute; inset:0; z-index:48;",
            onclick: move |_| close(keyflow),
            oncontextmenu: move |event: MouseEvent| {
                event.prevent_default();
                close(keyflow);
            },
        }
        div {
            "data-chart-menu": "",
            style: "position:absolute; left:{left}px; top:{top}px; z-index:49; width:{WIDTH}px; \
                    max-height:{tallest}; overflow-y:auto; box-sizing:border-box; \
                    padding:{EDGE - 1.0}px; border:1px solid {RIM}; border-radius:8px; background:{PILL}; color:{INK}; font-size:{font}px; \
                    box-shadow:0 10px 28px rgba(0,0,0,0.45); cursor:default;",
            oncontextmenu: move |event: MouseEvent| event.prevent_default(),
            for (n, group) in groups.into_iter().enumerate() {
                div { key: "{n}",
                    if n > 0 {
                        div { style: "height:1px; margin:4px 6px; background:{RIM};" }
                    }
                    for row in group {
                        MenuRow { key: "{row.id()}", row, by_finger: by_finger.is_some() }
                    }
                }
            }
        }
    }
}

/// A row: its label at the left, its key at the right (a finger has none).
#[component]
fn MenuRow(row: Row, by_finger: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let tall = if by_finger { TOUCH_ROW } else { ROW };
    rsx! {
        div {
            "data-menu-row": "{row.id()}",
            role: "button",
            aria_label: "{row.label}",
            style: "box-sizing:border-box; height:{tall}px; padding:0 8px; border-radius:5px; display:flex; align-items:center; \
                    justify-content:space-between; gap:12px; white-space:nowrap;",
            onclick: move |_| choose(keyflow, row.runs),
            span { "{row.label}" }
            if !by_finger {
                span { style: "color:{DIM}; font-size:11px;", "{row.key()}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_by_touch_leaves_out_what_the_keys_do() {
        let page = PageState {
            selected: Selected::Bar(2),
            ..PageState::default()
        };
        let every = rows(&page, Copied { bars: true, notes: true });
        let labels = |palette: bool| -> Vec<&str> {
            let left = beyond_the_keys(every.clone(), palette);
            left.into_iter().flatten().map(|row| row.label).collect()
        };
        let left = labels(false);
        assert!(!labels(true).contains(&"All marks and symbols"), "the palette is there already");
        assert!(!left.iter().any(|label| ["Copy", "Paste", "Delete"].contains(label)), "{left:?}");
        assert!(
            left.contains(&"Paste at half length") && left.contains(&"Add a bar after") && left.contains(&"All marks and symbols"),
            "{left:?}"
        );
    }

    #[test]
    fn a_bars_menu_cuts_it_puts_bars_before_it_and_starts_a_line() {
        let copied = Copied { bars: true, notes: false };
        let labels = |selected: Selected| -> Vec<&str> {
            let page = PageState {
                selected,
                ..PageState::default()
            };
            rows(&page, copied).into_iter().flatten().map(|row| row.label).collect()
        };
        let bar = labels(Selected::Bar(2));
        for label in ["Cut", "Paste as new bars before", "Start a line here", "Go to a bar or section"] {
            assert!(bar.contains(&label), "{label}: {bar:?}");
        }
        assert!(!labels(Selected::Nothing).contains(&"Paste as new bars before"));
    }

    #[test]
    fn the_menu_by_touch_stands_over_the_keys_and_inside_the_window() {
        for room in [(402.0, 874.0), (820.0, 1180.0), (844.0, 390.0)] {
            for counts in [vec![1], vec![4, 2], vec![9, 8, 10]] {
                let every = rows(&PageState::default(), Copied { bars: true, notes: true }).concat();
                let groups: Vec<Vec<Row>> = counts.iter().map(|n| every.iter().cycle().take(*n).cloned().collect()).collect();
                let tall = height(&groups, TOUCH_ROW);
                let ((x, y), shown) = over_the_keys(&groups, room);
                if shown < tall {
                    // Half a row at its foot says there are more.
                    let mut top = EDGE;
                    let halved = groups.iter().any(|group| {
                        let from = top;
                        top += group.len() as f64 * TOUCH_ROW + LINE;
                        let at = (shown - from) / TOUCH_ROW;
                        at > 0.0 && at < group.len() as f64 && (at.fract() - 0.5).abs() < 0.01
                    });
                    assert!(halved, "{room:?} {counts:?}: {shown}");
                }
                assert!(x >= 0.0 && x + WIDTH <= room.0, "{room:?}");
                assert!(y >= 0.0 && y + shown <= room.1 - foot(room), "{room:?} {tall}: {y} {shown}");
            }
        }
    }
}
