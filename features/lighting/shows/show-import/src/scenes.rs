//! The translated show cut into scenes: a lighting track per lane (the
//! looks, each role, each lane of hits), in an Ignition folder, and on each
//! track the scenes as items, as myDMX's super scenes are blocks on their
//! timelines. Built that way the show is edited the way a light show is
//! made in the arrangement: a scene is moved, copied, stretched or muted
//! as an item, a track of them stacks with every other, and any number of
//! tracks can be added to the folder. It no longer reads back as one cue
//! list, and it doesn't need to.
//!
//! **Where a scene starts:** on a role's or the looks' track, at each clip
//! that doesn't track the one before it (a cue that blocks, or the first
//! to light the role after a gap); the clips that track it are in its
//! scene, so what they don't touch carries on as it did. On a hits track,
//! a scene per section.

use lighting_item::{Clip, Lane, LightingItem};

use crate::translate::FIRST_HITS;

/// One scene: its item's content, where it starts and ends (song beats).
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub start: f64,
    pub end: f64,
    /// Its clips from its own start, on the one lane it has.
    pub item: LightingItem,
}

/// One lighting track's scenes, top of the stack last.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// The track's name: the lane's.
    pub name: String,
    pub scenes: Vec<Scene>,
}

/// `show` (one item, a lane per role) as a layer per lane, in its lanes'
/// order, cut into scenes; `sections` (start and end beat, name) cut the
/// hits.
#[must_use]
pub fn cut(show: &LightingItem, sections: &[(f64, f64, String)]) -> Vec<Layer> {
    let mut layers = Vec::new();
    for lane in &show.lanes {
        let mut clips: Vec<&Clip> = show.clips.values().filter(|c| c.lane == lane.id).collect();
        clips.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)));
        let runs = if lane.id.0 >= FIRST_HITS {
            by_section(&clips, sections)
        } else {
            by_tracking(&clips)
        };
        let scenes = runs
            .into_iter()
            .filter(|run| !run.is_empty())
            .map(|run| scene(lane, &run))
            .collect();
        layers.push(Layer {
            name: lane.name.clone(),
            scenes,
        });
    }
    layers
}

/// A new run at every clip that doesn't track the clip just before it.
fn by_tracking<'c>(clips: &[&'c Clip]) -> Vec<Vec<&'c Clip>> {
    let mut runs: Vec<Vec<&Clip>> = Vec::new();
    for clip in clips {
        let joins = clip.tracks
            && runs
                .last()
                .and_then(|run| run.last())
                .is_some_and(|before| (before.end() - clip.start).abs() < 1e-9);
        match runs.last_mut() {
            Some(run) if joins => run.push(clip),
            _ => runs.push(vec![clip]),
        }
    }
    runs
}

/// A run per section, of the clips that start in it.
fn by_section<'c>(clips: &[&'c Clip], sections: &[(f64, f64, String)]) -> Vec<Vec<&'c Clip>> {
    let mut runs: Vec<Vec<&Clip>> = vec![Vec::new(); sections.len().max(1)];
    for clip in clips {
        let at = sections.iter().rposition(|(from, _, _)| *from <= clip.start + 1e-9).unwrap_or(0);
        let last = runs.len() - 1;
        runs[at.min(last)].push(clip);
    }
    runs
}

fn scene(lane: &Lane, run: &[&Clip]) -> Scene {
    let start = run.iter().map(|c| c.start).fold(f64::INFINITY, f64::min);
    let end = run.iter().map(|c| c.end()).fold(f64::NEG_INFINITY, f64::max);
    let mut item = LightingItem {
        lanes: vec![lane.clone()],
        ..LightingItem::default()
    };
    for clip in run {
        // A first clip that tracks carries on from the scene before it on
        // the track: the show's one cue stack joins them.
        let mut clip = (*clip).clone();
        clip.start -= start;
        item.clips.insert(clip.id, clip);
    }
    Scene { start, end, item }
}
