//! A strip's list, drawn: the view model's rows (`mixer_view_model::list`)
//! in the kit's menu (or the platform's own), a pick handed on as what it
//! asks for. The input menu's twin, for what the project alone decides.

use crate::prelude::*;
use mixer_view_model::inserts::Ask;
use mixer_view_model::list::{Row, edits};

/// The rows as the kit's menu has them.
#[must_use]
pub fn menu_rows<E>(rows: &[Row<E>]) -> Vec<::components::MenuRow> {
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

/// Group names stay in view as a small mixer scrolls across the parameters.
#[component]
pub(crate) fn GroupMatrix(project: project::ProjectState, edit: EventHandler<mixer_view_model::Edit>, close: EventHandler<()>) -> Element {
    let rows = mixer_view_model::groups::matrix(&project);
    let headings = rows
        .first()
        .map(|(_, links)| links.iter().map(|link| link.name).collect::<Vec<_>>())
        .unwrap_or_default();
    const NAME: &str = "position:sticky;left:0;background:#222429;text-align:left;min-width:116px;max-width:180px;overflow:hidden;text-overflow:ellipsis;padding:0 10px;";
    rsx! {
        div { "data-group-matrix":"",style:"position:absolute;inset:0;z-index:50;background:#111216e8;display:flex;align-items:center;justify-content:center;color:#e4e4e7;font-size:12px;",
            onmousedown:move |e|e.stop_propagation(),
            onclick:move |_|close.call(()),
            ::components::OnTop {on_close:move |()|close.call(())}
            div { style:"max-width:100%;max-height:100%;min-width:0;display:flex;flex-direction:column;background:#1a1b20;border:1px solid #404248;border-radius:8px;overflow:hidden;",
                onclick:move |e|e.stop_propagation(),
                div {style:"display:flex;align-items:center;justify-content:space-between;padding:5px 12px;",
                    strong {"Group links"}
                    button {autofocus:true,style:"background:transparent;border:none;color:#aad2ff;height:32px;",onclick:move |_|close.call(()),"Done"}
                }
                div {style:"overflow:auto;",
                    table {style:"font:inherit;border-spacing:2px;white-space:nowrap;",
                        thead {style:"position:sticky;top:0;z-index:1;background:#222429;",
                            tr {th {style:NAME,"Group"} for heading in headings {th {style:"height:32px;padding:0 7px;font-weight:500;color:#bec2ca;","{heading}"}}}
                        }
                        tbody {
                            for (name,links) in rows {
                                tr {key:"{name}",th {style:NAME,title:"{name}","{name}"}
                                    for link in links {
                                        {let active=link.linked;let toggle=link.toggle;let bg=match (active,toggle.is_some()){(true,true)=>"#225da0",(true,false)=>"#50545c",(false,_)=>"#282a30"};
                                        let label=format!("{name} · {}",link.name);
                                        rsx!{td {style:"padding:0;",
                                            button {style:"width:100%;min-width:44px;height:40px;border:0;border-radius:4px;background:{bg};color:#e4eefc;font-size:12px;",
                                                aria_label:"{label}",aria_pressed:"{active}",disabled:toggle.is_none(),
                                                title:if toggle.is_none(){"Edit VCA roles in the strip’s group menu"}else{label.as_str()},
                                                onclick:move |_|if let Some(action)=&toggle{edit.call(action.clone())},
                                                if active {"On"}else{"–"}
                                            }
                                        }}}
                                    }
                                }
                            }
                        }
                    }
                }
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
