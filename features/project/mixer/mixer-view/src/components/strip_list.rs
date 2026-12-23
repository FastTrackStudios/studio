//! A strip's list, drawn: the view model's rows (`mixer_view_model::list`)
//! in the kit's menu (or the platform's own), a pick handed on as the edit
//! it is. The input menu's twin, for what the project alone decides.

use crate::prelude::*;
use mixer_view_model::Edit;
use mixer_view_model::list::{Row, edits};

/// The rows as the kit's menu has them.
fn menu_rows(rows: &[Row]) -> Vec<::components::MenuRow> {
    use ::components::MenuRow;
    rows.iter()
        .map(|row| match row {
            Row::Pick { label, checked, .. } => MenuRow::item(label.clone(), *checked),
            Row::Dim(label) => MenuRow::Item {
                label: label.clone(),
                checked: false,
                enabled: false,
            },
            Row::Heading(label) => MenuRow::Heading(label.clone()),
            Row::Separator => MenuRow::Separator,
            Row::Sub(label, inside) => MenuRow::submenu(label.clone(), menu_rows(inside)),
        })
        .collect()
}

/// `rows` in a menu at `left`, `top`, called `named` to a script
/// (`data-strip-list`), every list of it whole inside `room` (the box it's
/// drawn in, which cuts off what's past it): a pick is told as its edit, then
/// `onchosen` that the menu shut (picked or not).
#[component]
pub fn StripList(
    named: &'static str,
    rows: Vec<Row>,
    left: f64,
    top: f64, room: (f64, f64),
    onpick: EventHandler<Edit>,
    onchosen: EventHandler<()>,
) -> Element {
    let drawn = menu_rows(&rows);
    rsx! {
        div { "data-strip-list": named, style: "display:contents;",
            ::components::Menu {
                rows: drawn,
                left,
                top,
                width: 280.0,
                room,
                on_pick: move |n: usize| {
                    if let Some(Some(edit)) = edits(&rows).get(n) {
                        onpick.call((*edit).clone());
                    }
                },
                on_close: move |()| onchosen.call(()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mixer_view_model::sends;
    use track::TrackId;

    /// The kit numbers a pick by its flattened rows; the edits must stand
    /// in the same count or a pick would run its neighbour.
    #[test]
    fn the_kits_count_of_the_rows_is_the_edits_count() {
        let project = project::ProjectState::from_parts([track::Track::new(TrackId(1), "Kick"), track::Track::new(TrackId(2), "Verb")], []);
        let mixer_view_model::Edit::Project(add) = sends::add(&project, TrackId(1), TrackId(2)) else {
            panic!("the project's")
        };
        let rows = sends::menu(&project.apply(&add).expect("sends"), TrackId(1));
        let drawn = menu_rows(&rows);
        let flat = ::components::flatten(&drawn);
        let picks: Vec<bool> = edits(&rows).iter().map(Option::is_some).collect();
        let pickable: Vec<bool> = flat
            .iter()
            .map(|(row, _)| matches!(row, ::components::MenuRow::Item { enabled: true, .. }))
            .collect();
        assert_eq!(picks, pickable);
    }
}
