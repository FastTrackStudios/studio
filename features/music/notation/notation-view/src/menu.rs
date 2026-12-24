//! A right press on the chart, outside note input: what's under it selected,
//! unless it's selected already, for the menu the window opens over it.

use chart::ChartAction;
use tool::{Button, Geometry, Held, Point};
use tool_host::host::Raw;

use crate::gesture::{Selected, picked};
use crate::tools::{Context, PRESSABLE};
use crate::{Tools, picks};

/// What's under `at` selected, unless it's part of what is: the edits that
/// makes, as any press's.
pub(crate) fn select_under(tools: &Tools, geometry: &Geometry, at: Point) -> Vec<ChartAction> {
    tools.arm();
    let mut host = tools.host.borrow_mut();
    let held = Held::default();
    // A Ctrl-click in a Mac's browser pressed the page before it asked: that
    // press is over, or the next move would drag with it.
    let mut commit = host.input(geometry, &Raw::Up { at, held }).commit;
    let selected = is_selected(&tools.context.borrow(), geometry, at);
    if !selected {
        commit.extend(
            host.input(
                geometry,
                &Raw::Down {
                    at,
                    held,
                    button: Button::Right,
                    clicks: 1,
                },
            )
            .commit,
        );
        commit.extend(host.input(geometry, &Raw::Up { at, held }).commit);
    }
    commit
}

/// Whether what's under `at` is part of what's selected: a note among the
/// notes, anything in the bars, or the beat or section itself.
fn is_selected(context: &Context, geometry: &Geometry, at: Point) -> bool {
    if context.editing.typing.is_some() {
        return false;
    }
    let pressable = geometry
        .at(at)
        .into_iter()
        .filter(|anchor| PRESSABLE.contains(&anchor.kind.as_str()));
    let under: Vec<String> = pressable.map(|anchor| anchor.id.to_string()).collect();
    let ids: Vec<&str> = under.iter().map(String::as_str).collect();
    let under = picked(geometry, &ids);
    let note = context
        .model
        .as_ref()
        .and_then(|model| picks::at(geometry, &model.score, at))
        .map(|(pick, _)| pick);
    let selected = context.editing.selected;
    match (selected, note) {
        (Selected::Nothing, _) => false,
        (Selected::Bar(_) | Selected::Bars { .. }, note) => {
            let bar = note.map(|pick| pick.bar as u32 + 1).or(under.bar());
            bar.is_some_and(|bar| selected.bars().contains(&bar))
        }
        (Selected::Beat { .. }, Some(note)) => context.has_notes() && context.input.state.picks.iter().any(|had| had.covers(note)),
        (Selected::Beat { .. }, None) => !context.has_notes() && under == selected,
        (Selected::Section(_), _) => under == selected,
    }
}

#[cfg(test)]
mod tests {
    use tool::{Anchor, Rect, Value};

    use super::*;

    /// Bars 1 to 3, side by side.
    fn bars() -> Geometry {
        let bar = |n: u32| {
            let rect = Rect {
                x: f64::from(n) * 100.0,
                y: 0.0,
                w: 100.0,
                h: 40.0,
            };
            Anchor::new(format!("bar:{n}"), "bar", rect).with("number", Value::Num(f64::from(n)))
        };
        Geometry {
            view: "keyflow".into(),
            anchors: (1..=3).map(bar).collect(),
            ..Geometry::default()
        }
    }

    #[test]
    fn a_right_press_keeps_a_selection_it_is_in_and_selects_what_is_outside_it() {
        let (tools, geometry) = (Tools::new(), bars());
        let press = |bar: f64| {
            select_under(
                &tools,
                &geometry,
                Point {
                    x: bar * 100.0 + 50.0,
                    y: 20.0,
                },
            );
            tools.context.borrow().editing.selected
        };
        assert_eq!(press(1.0), Selected::Bar(1), "nothing was selected");
        let two = Selected::Bars { from: 1, to: 2 };
        tools.context.borrow_mut().editing.selected = two;
        assert_eq!(press(2.0), two, "in it");
        assert_eq!(press(3.0), Selected::Bar(3), "outside it");
    }
}
