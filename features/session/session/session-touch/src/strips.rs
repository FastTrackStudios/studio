//! Any strip of the song in two taps: what the name on the FX page opens.

use dioxus::prelude::*;
use mixer::StripId;
use mixer_view_model::{Strip, strips};
use project::ProjectState;

use crate::Touch;
use crate::frame::{Frame, USED};
use crate::mix::{buses, colour_of, track_of};
use crate::sheet::Sheet;
use crate::strip::{Fx, whole};

/// A strip to go to.
#[derive(Debug, Clone, PartialEq)]
pub struct To {
    pub id: StripId,
    pub name: String,
    pub colour: String,
    /// In how many folders it is.
    pub deep: usize,
}

/// Every strip of the mixer under what it is: those of `used`, without the
/// one `shown`; the master and what others are sent to; and the tracks in
/// their folders.
pub fn to_go_to(project: &ProjectState, used: &[StripId], shown: Option<StripId>) -> Vec<(&'static str, Vec<To>)> {
    let rows: Vec<Strip> = strips(project, None).into_iter().filter(|strip| !strip.hidden_in_mixer).collect();
    let sent_to = buses(project);
    let is_bus = |row: &&Strip| track_of(row.id).is_some_and(|track| sent_to.iter().any(|(id, _)| *id == track));
    let deep = |row: &Strip| {
        let mut parent = track_of(row.id).and_then(|track| project.tracks.get(track)?.parent);
        // (Folders in a ring are never let in; a song has no more than this.)
        let folders = std::iter::from_fn(|| {
            let folder = parent?;
            parent = project.tracks.get(folder)?.parent;
            Some(folder)
        });
        folders.take(rows.len()).count()
    };
    let to = |row: &Strip, deep: usize| To {
        id: row.id,
        name: row.name.clone(),
        colour: colour_of(row.color),
        deep,
    };
    let master = whole(project, StripId::MASTER).map(|strip| To {
        id: StripId::MASTER,
        name: strip.name,
        colour: String::new(),
        deep: 0,
    });
    let used = used.iter().filter(|id| Some(**id) != shown).filter_map(|id| {
        let row = rows.iter().find(|row| row.id == *id).map(|row| to(row, 0));
        row.or_else(|| master.clone().filter(|master| master.id == *id))
    });
    let last = used.take(USED).collect();
    let buses = master
        .iter()
        .cloned()
        .chain(rows.iter().filter(is_bus).map(|row| to(row, 0)))
        .collect();
    // One that has tracks in it is their folder, too.
    let tracks = rows
        .iter()
        .filter(|row| row.is_folder || !is_bus(row))
        .map(|row| to(row, deep(row)))
        .collect();
    let all = [("Last used", last), ("Buses", buses), ("Tracks", tracks)];
    all.into_iter().filter(|(_, strips): &(_, Vec<To>)| !strips.is_empty()).collect()
}

#[component]
pub(crate) fn StripSheet(#[props(default)] pin: bool) -> Element {
    let mut rack = use_context::<crate::stack::Rack>();
    let touch = use_context::<Touch>();
    let fx = use_context::<Fx>();
    let mut shows = use_context::<Frame>().shows;
    let Fx(place) = fx;
    let shown = if pin { (rack.pin)() } else { place.read().strip };
    let all = to_go_to(&touch.project.read(), &place.read().used, shown);
    rsx! {
        Sheet { name: if pin {"Pin next to the track"}else{"Go to"},
            if pin {button {class:"st-song",onclick:move |_|{rack.pin.set(None);shows.set(None);},"Follow output"}}
            for (name, strips) in all {
                div { key: "{name}", class: "st-to", class: if name == "Last used" { "few" }, "data-touch-to-in": "{name}",
                    span { class: "of", "{name}" }
                    for strip in strips {
                        button { key: "{strip.id:?}", "data-touch-to": "{strip.name}", aria_current: "{shown == Some(strip.id)}",
                            style: "padding-left: {14 + 16 * strip.deep}px;",
                            onclick: move |_| {
                                if pin {rack.pin.set(Some(strip.id))} else {fx.choose(strip.id);}
                                shows.set(None);
                            },
                            i { style: "background: {strip.colour};" }
                            span { class: "n", "{strip.name}" }
                        }
                    }
                }
            }
        }
    }
}
