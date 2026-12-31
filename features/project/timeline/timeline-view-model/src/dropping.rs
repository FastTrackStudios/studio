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
    /// The song says no: the words are its own.
    Song {
        why: String,
    },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotMedia { name } => write!(f, "{name} isn’t audio or MIDI"),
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

    #[test]
    fn a_refused_drop_says_why() {
        let said = |held: &Held, track| preview(&song(), held, at(track, 0.0)).refused.map(|why| why.to_string());
        let text = files(&[("Loop.wav", None), ("Notes.txt", None)], false);
        assert_eq!(said(&text, Some(BASS)).as_deref(), Some("Notes.txt isn’t audio or MIDI"));
        let gone = said(&files(&[("Loop.wav", None)], false), Some(TrackId(9)));
        assert!(gone.is_some(), "a track someone took away");
        let template = Held::Template {
            name: "Drums".to_owned(),
            refused: Some("There’s a Drums already".to_owned()),
        };
        assert_eq!(said(&template, None).as_deref(), Some("There’s a Drums already"));
    }
}
