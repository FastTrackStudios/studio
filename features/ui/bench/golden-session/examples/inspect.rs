//! What the golden session holds, track by track: its lanes, its comps
//! and which one plays, its items by lane, the files they read, and the
//! items with more than one take.
//!
//! `cargo run -p golden-session --example inspect [-- <track name filter>]`

use std::collections::{BTreeMap, BTreeSet};

use audio_item::AudioItem;
use comping::Choice;
use project::lanes::Owner;

fn main() {
    let filter = std::env::args().nth(1).unwrap_or_default();
    let project = golden_session::project();
    let item_compings = project
        .compings
        .all()
        .iter()
        .filter(|owned| matches!(owned.owner, Owner::Item(_)))
        .count();
    println!("item-owned compings (takes): {item_compings}");
    for track in project.tracks.all() {
        if !track.name.contains(filter.as_str()) {
            continue;
        }
        let items: Vec<_> = project.items.on(track.id).collect();
        if items.is_empty() {
            continue;
        }
        let mut by_lane: BTreeMap<String, usize> = BTreeMap::new();
        let mut files = BTreeSet::new();
        let mut takes = 0;
        for item in &items {
            *by_lane.entry(format!("{:?}", item.lane.map(|lane| lane.0))).or_default() += 1;
            if let Some(audio) = AudioItem::from_data(&item.data) {
                files.insert(audio.source.0);
            }
            if item.takes.len() > 1 {
                takes += 1;
            }
        }
        let comping = project.compings.get(Owner::Track(track.id));
        let lanes = comping
            .map(|c| {
                c.lanes()
                    .iter()
                    .map(|lane| format!("{}:{}", lane.id.0, lane.name))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let comps = comping
            .map(|c| {
                c.comps()
                    .iter()
                    .map(|comp| format!("{}({} areas)", comp.name, comp.areas.len()))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let active = comping.and_then(|c| c.active()).map(|choice| match choice {
            Choice::Lane(lane) => format!("lane {}", lane.0),
            Choice::Comp(comp) => format!("comp {}", comp.0),
        });
        println!(
            "{:14} id {:3} items {:5} files {:4} multi-take items {:3} | lanes [{lanes}] comps [{comps}] plays {active:?} | by lane {by_lane:?}",
            track.name,
            track.id.0,
            items.len(),
            files.len(),
            takes
        );
    }
}
