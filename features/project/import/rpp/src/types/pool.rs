//! Pooled MIDI: REAPER writes a pool's events once, in the first of its
//! items, and only `POOLEDEVTS {guid}` in the others. Read, every item of a
//! pool holds the events.

use std::collections::HashMap;

use super::{item::MidiSource, project::ReaperProject};

/// The events of every pool of `project`, in each item that shares it.
pub(crate) fn share_pools(project: &mut ReaperProject) {
    let mut pools: HashMap<String, MidiSource> = HashMap::new();
    for source in sources(project).filter(|source| has_events(source)) {
        if let Some(guid) = &source.pooled_evts_guid {
            pools.entry(guid.clone()).or_insert_with(|| source.clone());
        }
    }
    for source in sources(project).filter(|source| !has_events(source)) {
        let Some(pool) = source.pooled_evts_guid.as_ref().and_then(|guid| pools.get(guid)) else {
            continue;
        };
        source.has_data = pool.has_data;
        source.ticks_per_qn = pool.ticks_per_qn;
        source.ticks_timebase.clone_from(&pool.ticks_timebase);
        source.events.clone_from(&pool.events);
        source.extended_events.clone_from(&pool.extended_events);
        source.event_stream.clone_from(&pool.event_stream);
    }
}

fn has_events(source: &MidiSource) -> bool {
    !source.event_stream.is_empty() || !source.events.is_empty() || !source.extended_events.is_empty()
}

/// Every MIDI source of the project's takes.
fn sources(project: &mut ReaperProject) -> impl Iterator<Item = &mut MidiSource> {
    project
        .tracks
        .iter_mut()
        .flat_map(|track| &mut track.items)
        .chain(&mut project.items)
        .flat_map(|item| &mut item.takes)
        .filter_map(|take| take.source.as_mut()?.midi_data.as_mut())
}

#[cfg(test)]
mod tests {
    use crate::parse_project_text;

    const POOLED: &str = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME T\n    <ITEM\n      POSITION 0\n      LENGTH 1\n      <SOURCE MIDIPOOL\n        HASDATA 1 960 QN\n        POOLEDEVTS {A}\n        E 0 90 3c 7f\n        E 480 80 3c 00\n      >\n    >\n    <ITEM\n      POSITION 2\n      LENGTH 1\n      <SOURCE MIDIPOOL\n        HASDATA 1 960 QN\n        POOLEDEVTS {A}\n      >\n    >\n    <ITEM\n      POSITION 4\n      LENGTH 1\n      <SOURCE MIDIPOOL\n        HASDATA 1 960 QN\n        POOLEDEVTS {B}\n      >\n    >\n  >\n>\n";

    #[test]
    fn a_pool_s_events_are_in_every_item_that_shares_it() {
        let project = parse_project_text(POOLED).unwrap();
        let events: Vec<usize> = project.tracks[0]
            .items
            .iter()
            .map(|item| {
                item.takes[0]
                    .source
                    .as_ref()
                    .unwrap()
                    .midi_data
                    .as_ref()
                    .unwrap()
                    .event_stream
                    .len()
            })
            .collect();
        assert_eq!(events, [2, 2, 0], "a pool with no events anywhere stays empty");
    }
}
