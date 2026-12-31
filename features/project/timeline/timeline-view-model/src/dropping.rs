//! What's dragged in from outside the lanes (a file from a browser or the
//! desktop, a template) and where it would land if it were let go: what the
//! arrangement draws under the pointer, and why something is refused.

use project::ProjectState;
use timeline::View;
use track::TrackId;

use crate::gesture::PointerAt;

/// A file on its way in.
#[derive(Debug, Clone, PartialEq)]
pub struct Offered {
    pub name: String,
    /// How long it plays, when that's known before it's read.
    pub seconds: Option<f64>,
    /// Whether it's a kind the song can play.
    pub plays: bool,
}

/// What the pointer holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Held {
    /// Files; `apart`, each on a track of its own, else one after another.
    Files { files: Vec<Offered>, apart: bool },
    /// A track template, and why the song won't take it.
    Template { name: String, refused: Option<String> },
    /// A lighting effect, by its name in the library.
    Effect { name: String },
}

/// Something held, and where the pointer is in the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Dropping {
    pub held: Held,
    pub at: (f64, f64),
}

/// Where one of them would be.
#[derive(Debug, Clone, PartialEq)]
pub struct Landing {
    pub name: String,
    /// The track it goes on; none: a new one, below the last.
    pub track: Option<TrackId>,
    pub start: f64,
    pub length: Option<f64>,
}

/// Why it wouldn't land.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    NotMedia {
        name: String,
    },
    /// An effect plays in a lighting item.
    NotLighting,
    /// The song says no: the words are its own.
    Song {
        why: String,
    },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotMedia { name } => write!(f, "{name} isn’t audio, MIDI or an image"),
            Refused::NotLighting => f.write_str("Drop it on a lighting item"),
            Refused::Song { why } => f.write_str(why),
        }
    }
}

/// What letting go would do.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub landings: Vec<Landing>,
    pub refused: Option<Refused>,
}

/// Where a drop at `at` starts: on the grid, with `view`'s magnet on.
#[must_use]
pub fn snapped(project: &ProjectState, view: &View, at: PointerAt) -> PointerAt {
    let snapping = crate::snapping::Snapping::of(view, crate::ruler(project), false);
    PointerAt {
        seconds: snapping.time(at.seconds),
        ..at
    }
}

/// `held` let go `at` (already [`snapped`]): each landing, and why not.
#[must_use]
pub fn preview(project: &ProjectState, held: &Held, at: PointerAt) -> Preview {
    match held {
        Held::Template { name, refused } => Preview {
            landings: vec![Landing {
                name: name.clone(),
                track: None,
                start: 0.0,
                length: None,
            }],
            refused: refused.clone().map(|why| Refused::Song { why }),
        },
        // Along the item it becomes a layer of, or at the pointer with why not.
        Held::Effect { name } => {
            let over = lit_at(project, at);
            let landing = |start, length| Landing {
                name: name.clone(),
                track: at.track,
                start,
                length,
            };
            Preview {
                landings: vec![over.map_or_else(|| landing(at.seconds, None), |item| landing(item.position, Some(item.length)))],
                refused: effect_layer(project, name, at).err(),
            }
        }
        Held::Files { files, apart } => Preview {
            landings: landings(files, *apart, at),
            refused: files
                .iter()
                .find(|file| !file.plays)
                .map(|file| Refused::NotMedia { name: file.name.clone() })
                .or_else(|| taken(project, at)),
        },
    }
}

/// The lighting item under `at`.
fn lit_at(project: &ProjectState, at: PointerAt) -> Option<&item::Item> {
    let on = project.items.on(at.track?);
    // The one drawn over the others: it starts last.
    on.filter(|item| item.kind == lighting_item::KIND && item.position <= at.seconds && at.seconds < item.end())
        .max_by(|a, b| a.position.total_cmp(&b.position))
}

/// Library effect `name` let go `at`: a layer of the lighting item there, as
/// long as the item, over its other layers, on what the layer it was let
/// go on lights. One edit, so one undo.
///
/// # Errors
/// There's no lighting item there, or the song won't take it.
pub fn effect_layer(project: &ProjectState, name: &str, at: PointerAt) -> Result<project::ProjectAction, Refused> {
    let item = lit_at(project, at).ok_or(Refused::NotLighting)?;
    layered(project, item, name, at.across)
}

/// Library effect `name` as a new layer of lighting item `item`, `across`
/// (0 at its top, 1 at its foot) saying which layer's lights it plays on.
///
/// # Errors
/// The item isn't lighting, or the song won't take it.
pub fn layered(project: &ProjectState, item: &item::Item, name: &str, across: f64) -> Result<project::ProjectAction, Refused> {
    use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};
    let mut lights = LightingItem::from_data(&item.data)
        .filter(|_| item.kind == lighting_item::KIND)
        .ok_or(Refused::NotLighting)?;
    let under = (across.clamp(0.0, 1.0) * lights.lanes.len() as f64) as usize;
    let target = lights
        .lanes
        .get(under.min(lights.lanes.len().saturating_sub(1)))
        .and_then(|lane| lane.target.clone());
    let lane = LaneId(lights.lanes.iter().map(|lane| lane.id.0 + 1).max().unwrap_or(1));
    let clip = ClipId(lights.clips.keys().map(|clip| clip.0 + 1).max().unwrap_or(1));
    // The item's own span in its content's beats, as it plays them.
    let beats = |seconds: f64| project.tempo.beats_at(time::Seconds(seconds)).0;
    let origin = beats(item.position - item.offset);
    let (start, end) = (
        (beats(item.position) - origin) * item.rate,
        (beats(item.end()) - origin) * item.rate,
    );
    let mut effect = Clip::new(clip, lane, start, end - start, ClipContent::effect(name, None));
    // Over whatever it's laid on.
    effect.priority = lights.clips.values().map(|clip| clip.priority).fold(effect.priority, u8::max);
    lights.lanes.push(Lane {
        target,
        ..Lane::new(lane, name)
    });
    let lights = lights
        .apply(&lighting_item::Edit::AddClip { clip: effect })
        .map_err(|why| Refused::Song { why: why.to_string() })?;
    let edit = project::ProjectAction::from(item::ItemAction::SetItemData {
        id: item.id,
        data: lights.to_data(),
    });
    match project.apply(&edit) {
        Ok(_) => Ok(edit),
        Err(why) => Err(Refused::Song { why: why.to_string() }),
    }
}

/// Files as they'd be placed: apart, the first here and each other on a new
/// track; else one after another. Past one of unknown length nobody knows
/// where the next starts, so none is shown.
fn landings(files: &[Offered], apart: bool, at: PointerAt) -> Vec<Landing> {
    let mut start = Some(at.seconds);
    let landings = files.iter().enumerate().map_while(|(index, file)| {
        let here = start?;
        if !apart {
            start = file.seconds.map(|seconds| here + seconds);
        }
        Some(Landing {
            name: file.name.clone(),
            track: at.track.filter(|_| !apart || index == 0),
            start: here,
            length: file.seconds,
        })
    });
    landings.collect()
}

/// Why the song won't take an item `at` this track, if it won't.
fn taken(project: &ProjectState, at: PointerAt) -> Option<Refused> {
    let item = audio_item::AudioItem::new("").item(crate::gesture::next_item(project), at.track?, at.seconds, 1.0);
    let add = project::ProjectAction::from(item::ItemAction::AddItem { item });
    project.apply(&add).err().map(|why| Refused::Song { why: why.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASS: TrackId = TrackId(2);

    fn song() -> ProjectState {
        ProjectState::from_parts([track::Track::new(BASS, "Bass")], [])
    }

    fn at(track: Option<TrackId>, seconds: f64) -> PointerAt {
        PointerAt {
            seconds,
            track,
            across: 0.5,
        }
    }

    fn files(names: &[(&str, Option<f64>)], apart: bool) -> Held {
        let files = names.iter().map(|(name, seconds)| Offered {
            name: (*name).to_owned(),
            seconds: *seconds,
            plays: !name.ends_with("txt"),
        });
        Held::Files {
            files: files.collect(),
            apart,
        }
    }

    fn landed(preview: &Preview) -> Vec<(Option<TrackId>, f64, Option<f64>)> {
        preview.landings.iter().map(|one| (one.track, one.start, one.length)).collect()
    }

    #[test]
    fn a_drop_starts_on_the_grid() {
        let bars = View {
            grid: timeline::Grid::Bar,
            ..View::default()
        };
        assert_eq!(snapped(&song(), &bars, at(None, 4.9)).seconds, 4.0, "a bar is 2 s");
        let free = View { snap: false, ..bars };
        assert_eq!(snapped(&song(), &free, at(None, 4.9)).seconds, 4.9);
    }

    #[test]
    fn a_drop_on_empty_space_previews_a_new_track() {
        let shown = preview(&song(), &files(&[("Loop.wav", Some(8.0))], false), at(None, 4.0));
        assert_eq!((landed(&shown), shown.refused), (vec![(None, 4.0, Some(8.0))], None));
        let on = preview(&song(), &files(&[("Loop.wav", Some(8.0))], false), at(Some(BASS), 4.0));
        assert_eq!(landed(&on), [(Some(BASS), 4.0, Some(8.0))]);
    }

    #[test]
    fn several_files_follow_one_another_or_get_a_track_each() {
        let two = [("A.wav", Some(8.0)), ("B.wav", Some(2.0))];
        let after = preview(&song(), &files(&two, false), at(Some(BASS), 4.0));
        assert_eq!(landed(&after), [(Some(BASS), 4.0, Some(8.0)), (Some(BASS), 12.0, Some(2.0))]);
        let apart = preview(&song(), &files(&two, true), at(Some(BASS), 4.0));
        assert_eq!(landed(&apart), [(Some(BASS), 4.0, Some(8.0)), (None, 4.0, Some(2.0))]);
        let unknown = [("A.mp3", None), ("B.wav", Some(2.0))];
        assert_eq!(landed(&preview(&song(), &files(&unknown, false), at(None, 0.0))).len(), 1);
    }

    /// A lighting item of two layers (everyone; the movers) from 4 to 12 s,
    /// its content begun a second before, on a track of its own.
    fn lit() -> ProjectState {
        use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};
        use palette::Target;
        let mut lights = LightingItem {
            lanes: vec![
                Lane::new(LaneId(1), "Colour"),
                Lane {
                    target: Some(Target::Role("Movers".into())),
                    ..Lane::new(LaneId(4), "Moves")
                },
            ],
            clips: Default::default(),
        };
        let look = ClipContent::Look { look: "warm".into() };
        lights.clips.insert(
            ClipId(6),
            Clip {
                priority: 5,
                ..Clip::new(ClipId(6), LaneId(1), 0.0, 32.0, look)
            },
        );
        let item = item::Item {
            offset: 1.0,
            ..lights.item(item::ItemId(3), BASS, 4.0, 8.0)
        };
        ProjectState::from_parts([track::Track::new(BASS, "Lights")], [item])
    }

    #[test]
    fn an_effect_dropped_on_a_lighting_item_is_a_layer_along_it() {
        use lighting_item::{ClipContent, ClipId, LaneId, LightingItem};
        use palette::Target;
        let song = lit();
        let over = |seconds, across| PointerAt {
            across,
            ..at(Some(BASS), seconds)
        };
        let held = Held::Effect { name: "circle".into() };
        let shown = preview(&song, &held, over(6.0, 0.9));
        assert_eq!((landed(&shown), shown.refused), (vec![(Some(BASS), 4.0, Some(8.0))], None));
        let after = song.apply(&effect_layer(&song, "circle", over(6.0, 0.9)).unwrap()).unwrap();
        let read = |song: &ProjectState| LightingItem::from_data(&song.items.get(item::ItemId(3)).unwrap().data).unwrap();
        let (was, now) = (read(&song), read(&after));
        assert_eq!((now.lanes.len(), now.clips.len()), (3, 2));
        assert_eq!(now.clips[&ClipId(6)], was.clips[&ClipId(6)], "what was there stays");
        let (lane, clip) = (&now.lanes[2], &now.clips[&ClipId(7)]);
        assert_eq!((lane.id, lane.name.as_str()), (LaneId(5), "circle"));
        assert_eq!(
            lane.target,
            Some(Target::Role("Movers".into())),
            "what the layer under the pointer lights"
        );
        // 120 BPM: its content begun 2 beats before it, 16 beats long.
        assert_eq!((clip.lane, clip.start, clip.length, clip.priority), (LaneId(5), 2.0, 16.0, 5));
        assert_eq!(clip.content, ClipContent::effect("circle", None));
        let top = song.apply(&effect_layer(&song, "circle", over(6.0, 0.1)).unwrap()).unwrap();
        assert_eq!(read(&top).lanes[2].target, None, "on the top layer, everyone");
    }

    #[test]
    fn an_effect_dropped_anywhere_else_says_where_it_goes() {
        let held = Held::Effect { name: "circle".into() };
        for (song, at) in [(lit(), at(Some(BASS), 1.0)), (lit(), at(None, 6.0)), (song(), at(Some(BASS), 6.0))] {
            let shown = preview(&song, &held, at);
            assert_eq!(shown.refused, Some(Refused::NotLighting));
            assert_eq!(landed(&shown), [(at.track, at.seconds, None)]);
        }
    }

    #[test]
    fn a_refused_drop_says_why() {
        let said = |held: &Held, track| preview(&song(), held, at(track, 0.0)).refused.map(|why| why.to_string());
        let text = files(&[("Loop.wav", None), ("Notes.txt", None)], false);
        assert_eq!(said(&text, Some(BASS)).as_deref(), Some("Notes.txt isn’t audio, MIDI or an image"));
        let gone = said(&files(&[("Loop.wav", None)], false), Some(TrackId(9)));
        assert!(gone.is_some(), "a track someone took away");
        let template = Held::Template {
            name: "Drums".to_owned(),
            refused: Some("There’s a Drums already".to_owned()),
        };
        assert_eq!(said(&template, None).as_deref(), Some("There’s a Drums already"));
    }
}
