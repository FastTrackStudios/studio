//! A Super Scene as a Studio lighting item (`lighting-item`), and back.
//!
//! **What carries over, both ways:** each `TIMELINE` is a lane (its index
//! as its name, muted and locked kept); each scene `BLOCK` is a clip
//! playing that scene as a look by name, with its start and length, fades,
//! `SPEED`, `POSITION` (the clip's offset into its content) and
//! `ALLOWLOOP`. Times are milliseconds on the desk and beats in Studio,
//! converted at the Super Scene's grid tempo (`GRID_BPM`).
//!
//! **What a lighting item can't hold:** audio blocks (`TYPE="2"`: in Studio
//! the song's audio is an audio item on its own track), `DASTLSUBLINES`
//! (always empty in every show read; their meaning is unknown),
//! `CONFORM_TO_TEMPO`, the grid's `GRID_OFFSET` and `DISPLAY_MODE`, a
//! timeline's `DASTLFOLDED` (how it's drawn), and the scene's own playback
//! settings (`LTPPRIORITY`, `RELEASE_MODE`, its fades), which belong to the
//! scene, not the block.
//!
//! **What the desk can't hold** (what [`to_super_scene`] returns as
//! lost): clips playing a cue, an effect, a preset or a nested item (the
//! desk plays scenes; a cue or effect becomes one by cooking it first,
//! [`crate::cook`]), lane targets, a clip's intensity, blend, priority and
//! phase, and its speed and loop (the writer gives every block `SPEED` 1 and
//! `ALLOWLOOP` 1). Tempo changes: the desk has one grid tempo.

use std::collections::BTreeMap;

use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};

use crate::timeline::{Block, Content, SuperScene};
use crate::xml::Element;

/// What didn't carry over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lost {
    /// Block or clip names, with why.
    pub reasons: Vec<String>,
}

fn number(element: &Element, key: &str) -> Option<f64> {
    element.get(key)?.trim().parse().ok()
}

/// The lighting item a Super Scene's timeline rack (`RACK TYPE="1"`) holds,
/// its scenes named through `scene_name` (a `SCENEUUID` to a scene's name).
#[must_use]
pub fn from_rack(rack: &Element, scene_name: &dyn Fn(&str) -> Option<String>) -> (LightingItem, Lost) {
    let bpm = number(rack, "GRID_BPM").filter(|b| *b > 0.0).unwrap_or(120.0);
    let beats = |ms: f64| ms / 1000.0 * bpm / 60.0;
    let mut item = LightingItem::default();
    let mut lost = Lost::default();
    let mut next_clip = 1_u32;
    for (index, timeline) in rack.descendants("TIMELINE").into_iter().enumerate() {
        let lane = LaneId(u32::try_from(index + 1).unwrap_or(u32::MAX));
        item.lanes.push(Lane {
            muted: timeline.get("DASTLMUTED") == Some("1"),
            locked: timeline.get("DASTLLOCKED") == Some("1"),
            ..Lane::new(lane, timeline.get("NAME").unwrap_or_default())
        });
        for block in timeline.descendants("BLOCK") {
            let name = block.get("NAME").unwrap_or_default().to_owned();
            if block.get("TYPE") != Some("1") {
                lost.reasons.push(format!("{name}: an audio block (an audio item's job in Studio)"));
                continue;
            }
            let Some(look) = block.get("SCENEUUID").and_then(scene_name) else {
                lost.reasons.push(format!("{name}: its scene isn't in the showfile"));
                continue;
            };
            if look.trim().is_empty() {
                // The desk allows a nameless scene; a look is found by name.
                lost.reasons.push(format!("{name}: its scene has no name to find it by"));
                continue;
            }
            let (start, end) = (number(block, "START").unwrap_or(0.0), number(block, "END").unwrap_or(0.0));
            let id = ClipId(next_clip);
            next_clip += 1;
            let clip = Clip {
                offset: beats(number(block, "POSITION").unwrap_or(0.0)),
                fade_in: beats(number(block, "FADEIN").unwrap_or(0.0)),
                fade_out: beats(number(block, "FADEOUT").unwrap_or(0.0)),
                speed: number(block, "SPEED").filter(|s| *s > 0.0).unwrap_or(1.0),
                looped: block.get("ALLOWLOOP") == Some("1"),
                ..Clip::new(id, lane, beats(start), beats(end - start), ClipContent::Look { look })
            };
            item.clips.insert(id, clip);
        }
    }
    // A saved Super Scene ends with an empty timeline below the last used
    // one (`timeline.rs`); it isn't a lane anyone made.
    if let Some(last) = item.lanes.last().map(|l| l.id)
        && item.clips_on(last).next().is_none()
        && item.lanes.len() > 1
    {
        item.lanes.pop();
    }
    (item, lost)
}

/// The Super Scene `name` that plays `item` at `bpm`, each look clip's
/// scene found by `scene_uid` (a scene's name to its `DASUID`). What the
/// desk can't play is returned as lost.
#[must_use]
pub fn to_super_scene(
    item: &LightingItem,
    name: &str,
    color: &str,
    bpm: f64,
    scene_uid: &dyn Fn(&str) -> Option<String>,
) -> (SuperScene, Lost) {
    let millis = |beats: f64| crate::timeline::millis(beats * 60.0 / bpm);
    let mut lost = Lost::default();
    let mut tracks: BTreeMap<usize, Vec<Block>> = BTreeMap::new();
    for (index, lane) in item.lanes.iter().enumerate() {
        if lane.target.is_some() {
            lost.reasons
                .push(format!("lane {}: its target (the desk's scenes name their fixtures)", lane.name));
        }
        let blocks = tracks.entry(index).or_default();
        for clip in item.clips_on(lane.id) {
            let label = format!("clip {}", clip.id.0);
            let ClipContent::Look { look } = &clip.content else {
                lost.reasons.push(format!(
                    "{label}: plays a cue, effect, preset or item, not a scene (cook it into one first)"
                ));
                continue;
            };
            let Some(uid) = scene_uid(look) else {
                lost.reasons.push(format!("{label}: no scene called {look}"));
                continue;
            };
            let unheld = [
                (clip.intensity != 1.0, "intensity"),
                (clip.speed != 1.0, "speed"),
                (clip.phase != 0.0, "phase"),
                (clip.offset != 0.0, "offset"),
                (clip.priority != 2 || clip.blend != lighting_item::Blend::Ltp, "blend and priority"),
                (clip.loop_beats.is_some(), "loop length"),
                (clip.fan.is_some(), "fade and delay fan"),
            ];
            for (_, what) in unheld.iter().filter(|(differs, _)| *differs) {
                lost.reasons.push(format!("{label}: its {what}"));
            }
            blocks.push(Block {
                name: look.clone(),
                content: Content::Scene { uid },
                start: millis(clip.start),
                end: millis(clip.end()),
                fade_in: millis(clip.fade_in),
                fade_out: millis(clip.fade_out),
            });
        }
    }
    let scene = SuperScene {
        name: name.to_owned(),
        color: color.to_owned(),
        bpm,
        tracks: tracks.into_values().collect(),
    };
    (scene, lost)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Showfile;

    fn sample() -> Showfile {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/mobile-lighting.dvc");
        Showfile::open(&path).expect("the sample show")
    }

    #[test]
    fn the_sample_shows_super_scenes_become_lighting_items() {
        let show = sample();
        let names = show.scenes_by_uid();
        let racks = show.super_scenes();
        assert_eq!(racks.len(), 3, "the SUPER SCENE bank's three");
        let mut lost_blocks = Vec::new();
        for (name, rack) in &racks {
            let (item, lost) = from_rack(rack, &|uid| names.get(uid).cloned());
            lost_blocks.extend(lost.reasons);
            assert!(!item.clips.is_empty(), "{name}");
            // Stored as an item's fields and read back: the same.
            assert_eq!(LightingItem::from_data(&item.to_data()).as_ref(), Some(&item), "{name}");
        }
        assert!(lost_blocks.is_empty(), "{lost_blocks:?}");
        let (_, first) = &racks[0];
        let (item, _) = from_rack(first, &|uid| names.get(uid).cloned());
        // 5000 ms at the grid's 120 bpm is 10 beats.
        let clip = item.clips.values().next().expect("a clip");
        assert_eq!((clip.start, clip.length, clip.speed, clip.looped), (0.0, 10.0, 1.0, true));
    }

    #[test]
    fn an_item_of_scenes_goes_back_to_the_desk_and_round_trips() {
        let show = sample();
        let names = show.scenes_by_uid();
        let uids: BTreeMap<String, String> = names.iter().map(|(uid, name)| (name.clone(), uid.clone())).collect();
        let (_, rack) = &show.super_scenes()[0];
        let (item, _) = from_rack(rack, &|uid| names.get(uid).cloned());
        let (scene, lost) = to_super_scene(&item, "again", "#ff009f81", 120.0, &|name| uids.get(name).cloned());
        assert!(lost.reasons.is_empty(), "{:?}", lost.reasons);
        let (back, _) = from_rack(&scene.rack("SHOWS/again"), &|uid| names.get(uid).cloned());
        assert_eq!(back, item, "desk → item → desk → item is the same item");
    }

    #[test]
    fn what_the_desk_cant_play_is_reported() {
        let lane = LaneId(1);
        let mut item = LightingItem {
            lanes: vec![Lane {
                target: Some(palette::Target::Group("Movers".into())),
                ..Lane::new(lane, "0")
            }],
            ..LightingItem::default()
        };
        item.clips.insert(
            ClipId(1),
            Clip {
                intensity: 0.5,
                ..Clip::new(ClipId(1), lane, 0.0, 4.0, ClipContent::Look { look: "warm".into() })
            },
        );
        let effect = ClipContent::effect("circle", None);
        item.clips.insert(ClipId(2), Clip::new(ClipId(2), lane, 4.0, 4.0, effect));
        let (scene, lost) = to_super_scene(&item, "s", "#ffffffff", 120.0, &|_| Some("uid".into()));
        assert_eq!(scene.tracks[0].len(), 1, "the look goes; the effect can't");
        assert_eq!(lost.reasons.len(), 3, "{:?}", lost.reasons);
    }
}
