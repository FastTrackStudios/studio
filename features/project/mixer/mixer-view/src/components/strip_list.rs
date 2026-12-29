//! A strip's list, drawn: the view model's rows (`mixer_view_model::list`)
//! in the kit's menu (or the platform's own), a pick handed on as what it
//! asks for. The input menu's twin, for what the project alone decides.

use crate::prelude::*;
use mixer_view_model::inserts::Ask;
use mixer_view_model::list::{Row, edits};

/// The rows as the kit's menu has them.
fn menu_rows<E>(rows: &[Row<E>]) -> Vec<::components::MenuRow> {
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
/// drawn in, which cuts off what's past it) and the `aside` px left of it: a
/// pick is told as what it asks, then `onchosen` that the menu shut (picked or
/// not).
#[component]
pub fn AskList(
    named: &'static str,
    rows: Vec<Row<Ask>>,
    left: f64,
    top: f64,
    room: (f64, f64),
    #[props(default)] aside: f64,
    /// More choices, under headings, for typing to find.
    #[props(default)]
    finds: Vec<Row<Ask>>,
    onpick: EventHandler<Ask>,
    onchosen: EventHandler<()>,
) -> Element {
    let drawn = menu_rows(&rows);
    let found = menu_rows(&finds);
    rsx! {
        div { "data-strip-list": named, style: "position:absolute; left:{-aside}px; top:0; right:0; bottom:0;",
            ::components::Menu {
                rows: drawn,
                left: left + aside,
                top,
                width: 280.0,
                room: (room.0 + aside, room.1),
                finds: found,
                find_hint: "Type a track's name",
                on_pick: move |n: usize| {
                    // What typing finds is numbered on from the list's own.
                    if let Some(Some(ask)) = edits(&rows).into_iter().chain(edits(&finds)).nth(n) {
                        onpick.call((*ask).clone());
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

    /// The tallest of `rows` and every list in it, as the kit draws them, px.
    fn tallest(rows: &[::components::MenuRow]) -> f64 {
        let inside = rows.iter().map(|row| {
            if let ::components::MenuRow::Submenu { rows, .. } = row {
                tallest(rows)
            } else {
                0.0
            }
        });
        inside.fold(::components::list_height(rows), f64::max)
    }

    /// Thirty tracks, each sending to the next ten, in eight groups and six
    /// VCAs, two of them picked: every list the strip opens fits a mixer 300
    /// tall, so its last choice can be reached.
    #[test]
    fn every_list_fits_a_short_mixer_however_much_is_in_the_song() {
        use group::{Family, Group, GroupAction, GroupId, Member, Role};
        let id = TrackId;
        let mut project = project::ProjectState::from_parts((1..=30).map(|n| track::Track::new(id(n), format!("T{n}"))), []);
        let sent = (2..=12)
            .map(|to| (1, to))
            .chain((13..=29).map(|from| (from, 30)))
            .chain((13..=29).map(|from| (from, 1)));
        for (from, to) in sent {
            let mixer_view_model::Edit::Project(add) = sends::add(&project, id(from), id(to)) else {
                panic!("the project's")
            };
            project = project.apply(&add).expect("sends");
        }
        for slot in 1..=14 {
            let vca = slot > 8;
            let linked = if vca { [Family::Vca].into() } else { Family::gang() };
            let members = [
                (id(1), Member::new(Role::Follow)),
                (id(u64::from(slot) + 1), Member::new(Role::Lead)),
            ]
            .into();
            let group = Group {
                linked,
                members,
                ..Group::new(format!("Group {slot}"))
            };
            project = project
                .apply(&GroupAction::PutGroup { id: GroupId(slot), group }.into())
                .expect("groups");
        }
        let groups = menu_rows(&mixer_view_model::groups::menu(&project, id(1), &[id(1), id(2)]));
        let list = menu_rows(&sends::menu(&project, id(1)));
        assert!(
            tallest(&groups) <= 300.0 && tallest(&list) <= 300.0,
            "{} {}",
            tallest(&groups),
            tallest(&list)
        );
        // The whole routing has a line to type in over it, and its sends under it.
        // Eleven tracks are buses.
        for n in 2..=12 {
            let ways = mixer_view_model::output::finds(&project, id(n + 11), &[]);
            let to = ways.iter().find_map(|row| match row {
                Row::Pick {
                    label,
                    edit: mixer_view_model::Edit::Together(actions),
                    ..
                } if *label == format!("T{n}") => Some(actions),
                _ => None,
            });
            project = project.apply_all(to.expect("offered")).expect("goes there");
        }
        let mut routing = menu_rows(&mixer_view_model::output::routing(&project, id(5), &[]));
        routing.push(::components::MenuRow::submenu("Sends and receives", list));
        assert!(tallest(&routing) + ::components::FIND <= 330.0, "{}", tallest(&routing));
        let last = ::components::flatten(&groups).last().map(|(row, _)| (*row).clone());
        assert_eq!(last, Some(::components::MenuRow::item("Grouping on", true)));
    }
}
