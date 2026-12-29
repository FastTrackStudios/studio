//! **Markers Without a Hit**: the drum markers no mic hears a stroke under,
//! in the order they play. A press on one goes there in the arrangement,
//! where it's marked and can be dragged; its buttons put it on the hit it
//! was meant for, take it out, or keep it as it is.
//!
//! What the engine heard and what the presses do are its host's.

use std::rc::Rc;

use audio_editor_view::Press;
use dioxus::prelude::*;
use editing::{EditGroupId, EditRequest, Editing, EditingAction, EventMark, NoHit, NoHits, Origin, Shift};
use track::TrackId;

/// What the engine heard under the markers of each kit.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Said {
    /// Still listening: what's here is from before.
    pub listening: bool,
    pub heard: Rc<Vec<(EditGroupId, NoHits)>>,
    /// Why it couldn't listen.
    pub refused: Option<String>,
}

/// A change asked for: one step.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Worked out by the engine, which listens.
    Moves(Vec<EditRequest>),
    Mark(EditingAction),
}

/// A marker listed, for the host to show on its track.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub group: EditGroupId,
    pub event: editing::EventId,
    pub track: TrackId,
    pub at: f64,
}

/// The markers still as they were heard: one moved, taken out or kept since
/// is done with, before the engine has listened again.
#[must_use]
pub fn left(said: &Said, editing: &Editing) -> Vec<(EditGroupId, NoHit)> {
    let as_heard = |id: EditGroupId, marker: &NoHit| {
        let event = editing.group(id).and_then(|group| group.event(&marker.event));
        event.is_some_and(|event| event.origin != Origin::Approved && (event.at - marker.at).abs() < 1e-9)
    };
    let mut left: Vec<(EditGroupId, NoHit)> = said
        .heard
        .iter()
        .flat_map(|(id, heard)| heard.markers.iter().map(move |marker| (*id, marker)))
        .filter(|(id, marker)| as_heard(*id, marker))
        .map(|(id, marker)| (id, marker.clone()))
        .collect();
    left.sort_by(|(_, a), (_, b)| a.plays.total_cmp(&b.plays));
    left
}

/// Onto the hit it was meant for.
#[must_use]
pub fn onto_its_hit(group: EditGroupId, marker: &NoHit) -> Option<EditRequest> {
    Some(EditRequest::MoveMarker {
        group,
        id: marker.event.clone(),
        to: Shift::By { ms: marker.nearest_ms? },
        snap: false,
    })
}

/// When two markers point at one stroke, only the nearer one can land there.
fn moves_to_hits(left: &[(EditGroupId, NoHit)]) -> Vec<EditRequest> {
    let mut near: Vec<_> = left
        .iter()
        .filter_map(|(group, marker)| {
            let ms = marker.nearest_ms?;
            Some((*group, marker, ms.abs(), (marker.at + ms / 1000.) * 1e6))
        })
        .collect();
    near.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut taken = std::collections::HashSet::new();
    near.into_iter()
        .filter_map(|(group, marker, _, at)| {
            if !taken.insert((group, &marker.class.0, at.round() as i64)) {
                return None;
            }
            onto_its_hit(group, marker)
        })
        .collect()
}

/// Where its hit is, in words.
fn near(marker: &NoHit) -> String {
    match marker.nearest_ms {
        Some(ms) if ms < 0.0 => format!("Hit {:.0} ms before", -ms),
        Some(ms) => format!("Hit {ms:.0} ms after"),
        None => "Nothing near".into(),
    }
}

fn counted(said: &Said, left: usize) -> String {
    let heard: u32 = said.heard.iter().map(|(_, heard)| heard.heard).sum();
    match (left, said.listening) {
        (_, true) => "Listening…".into(),
        _ if said.refused.is_some() && left == 0 => said.refused.clone().unwrap_or_default(),
        (0, false) if heard == 0 => "No drum markers".into(),
        (0, false) => format!("All {heard} markers have a hit"),
        (1, _) => format!("1 of {heard} markers has no hit"),
        (left, _) => format!("{left} of {heard} markers have no hit"),
    }
}

/// The most listed at once: past it the count says the rest.
const LISTED: usize = 200;

#[component]
pub fn WithoutAHit(
    said: Said,
    editing: Editing,
    /// Listen: the window has opened, or a marker has changed.
    listen: EventHandler<()>,
    change: EventHandler<Change>,
    /// What's listed, whenever that changes; nothing once the window shuts.
    show: EventHandler<Vec<Shown>>,
    /// Go there in the arrangement.
    go: EventHandler<(EditGroupId, NoHit)>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let mut gone_to = use_signal(|| None::<editing::EventId>);
    let heard_of = editing.clone();
    use_effect(use_reactive!(|heard_of| {
        let _ = heard_of;
        listen.call(());
    }));
    let left = left(&said, &editing);
    let shown: Vec<Shown> = left
        .iter()
        .map(|(group, marker)| Shown {
            group: *group,
            event: marker.event.clone(),
            track: marker.track,
            at: marker.plays,
        })
        .collect();
    use_effect(use_reactive!(|(shown,)| show.call(shown)));
    use_drop(move || show.call(Vec::new()));
    let moves = if said.listening { Vec::new() } else { moves_to_hits(&left) };
    let (listed, movable) = (left.len(), moves.len());
    let count = counted(&said, listed);
    rsx! {
        div {
            "data-no-hit": "{listed}",
            style: "width:100%; height:100%; display:flex; flex-direction:column; background:{chrome.surface.css()}; color:{chrome.text.css()}; font-size:13px;",
            div { style: "flex:none; height:48px; padding:0 14px; display:flex; align-items:center; gap:12px; border-bottom:1px solid {chrome.border.css()};",
                span { "data-no-hit-says": "", style: "flex:1; color:{chrome.text_bright.css()};", "{count}" }
                if movable > 1 {
                    Press { name: "Move all to their hits", word: "Move {movable} to their hits", on: true, onpress: move |()| change.call(Change::Moves(moves.clone())) }
                }
            }
            div { style: "flex:1; min-height:0; overflow-y:auto;",
                for (group , marker) in left.into_iter().take(LISTED) {
                    MarkerRow {
                        key: "{marker.event.0}",
                        here: gone_to.read().as_ref() == Some(&marker.event),
                        group,
                        marker,
                        go: move |to: (EditGroupId, NoHit)| {
                            gone_to.set(Some(to.1.event.clone()));
                            go.call(to);
                        },
                        change,
                    }
                }
            }
        }
    }
}

#[component]
fn MarkerRow(
    group: EditGroupId,
    marker: NoHit,
    here: bool,
    go: EventHandler<(EditGroupId, NoHit)>,
    change: EventHandler<Change>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let ground = if here { chrome.selected.css() } else { "transparent".to_owned() };
    let ids = vec![marker.event.clone()];
    let kept = EditingAction::MarkEvents {
        id: group,
        ids: ids.clone(),
        mark: EventMark {
            approve: Some(true),
            ..EventMark::default()
        },
    };
    let taken_out = EditingAction::RemoveEditEvents { id: group, ids };
    let onto = onto_its_hit(group, &marker);
    let there = marker.clone();
    rsx! {
        div {
            "data-no-hit-row": "{marker.event.0}",
            style: "height:40px; padding:0 14px; display:flex; align-items:center; gap:12px; background:{ground}; cursor:pointer;",
            onclick: move |_| go.call((group, there.clone())),
            span { style: "flex:none; width:80px; color:{chrome.text_bright.css()}; font-variant-numeric:tabular-nums;", "{marker.count}" }
            span { style: "flex:none; width:84px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{marker.class.as_str()}" }
            span { style: "flex:1; min-width:0; color:{chrome.text_dim.css()}; font-variant-numeric:tabular-nums; white-space:nowrap;", "{near(&marker)}" }
            if let Some(onto) = onto {
                Press { name: "Move to its hit", word: "Move to hit", onpress: move |()| change.call(Change::Moves(vec![onto.clone()])) }
            }
            Press { name: "Remove marker", word: "Remove", onpress: move |()| change.call(Change::Mark(taken_out.clone())) }
            Press { name: "Keep marker", word: "Keep", onpress: move |()| change.call(Change::Mark(kept.clone())) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use editing::{ClassLabel, EditGroup, Event, EventId, Preset};

    const KIT: EditGroupId = EditGroupId(1);

    fn marker(id: &str, at: f64, nearest_ms: Option<f64>) -> NoHit {
        NoHit {
            event: EventId::new(id),
            class: ClassLabel::new("Kick"),
            track: TrackId(1),
            at,
            plays: at,
            count: "1.1.00".into(),
            nearest_ms,
        }
    }

    fn kit(events: &[(&str, f64)]) -> Editing {
        let mut kit = EditGroup::new(KIT, "Kit", Preset::plain());
        kit.events = events
            .iter()
            .map(|(id, at)| Event::new(EventId::new(*id), ClassLabel::new("Kick"), *at))
            .collect();
        Editing::from_groups([kit])
    }

    fn said(markers: Vec<NoHit>, listening: bool) -> Said {
        let heard = NoHits {
            count: markers.len() as u32,
            markers,
            heard: 40,
        };
        Said {
            listening,
            heard: Rc::new(vec![(KIT, heard)]),
            refused: None,
        }
    }

    #[test]
    fn a_marker_moved_taken_out_or_kept_leaves_the_list_at_once() {
        let all = [("a", 1.0), ("b", 2.0), ("c", 3.0), ("d", 4.0)];
        let said = said(all.iter().map(|(id, at)| marker(id, *at, None)).collect(), false);
        let ids = |editing: &Editing| -> Vec<String> { left(&said, editing).into_iter().map(|(_, m)| m.event.0).collect() };
        let song = kit(&all);
        assert_eq!(ids(&song), ["a", "b", "c", "d"]);
        let id = |id: &str| EventId::new(id);
        let done = [
            EditingAction::MoveEvent {
                id: KIT,
                event: id("a"),
                to: Shift::By { ms: 12.0 },
            },
            EditingAction::RemoveEditEvents {
                id: KIT,
                ids: vec![id("b")],
            },
            EditingAction::MarkEvents {
                id: KIT,
                ids: vec![id("c")],
                mark: EventMark {
                    approve: Some(true),
                    ..EventMark::default()
                },
            },
        ];
        let song = done.iter().fold(song, |song, action| song.apply(action).unwrap());
        assert_eq!(ids(&song), ["d"]);
    }

    #[test]
    fn only_the_nearest_moves_to_the_hit_the_list_found() {
        let moves = moves_to_hits(&[(KIT, marker("a", 1., Some(20.))), (KIT, marker("b", 1.03, Some(-10.)))]);
        assert!(matches!(&moves[..], [EditRequest::MoveMarker { id, snap: false, .. }] if id.0 == "b"));
    }

    #[test]
    fn it_says_how_many_and_where_each_one_s_hit_is() {
        assert_eq!(near(&marker("a", 1.0, Some(-12.4))), "Hit 12 ms before");
        assert_eq!(near(&marker("a", 1.0, Some(30.0))), "Hit 30 ms after");
        assert_eq!(near(&marker("a", 1.0, None)), "Nothing near");
        assert!(onto_its_hit(KIT, &marker("a", 1.0, None)).is_none());
        assert_eq!(counted(&said(vec![], true), 0), "Listening…");
        assert_eq!(counted(&said(vec![], false), 0), "All 40 markers have a hit");
        assert_eq!(counted(&said(vec![], false), 3), "3 of 40 markers have no hit");
        assert_eq!(counted(&Said::default(), 0), "No drum markers");
    }
}
