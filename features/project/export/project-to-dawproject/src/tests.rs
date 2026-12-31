//! What is written, through the archive and back: the format's own file is
//! where a field that isn't serialized shows.

mod bridge;
mod clips;
mod rides;
mod sessions;

use dawproject_to_project::{Files, Opened, open};
use interchange::dawproject::{DawProject, LaneContent, parse_project_bytes};
use item::{Item, ItemId};
use project::{Parts, ProjectState, TrackEntry};
use track::{Track, TrackId};

use crate::{Media, Written, write};

/// Any file is ten seconds of stereo.
const TEN_SECONDS: Media = Media {
    seconds: 10.0,
    sample_rate: 48_000,
    channels: 2,
};

fn written(project: &ProjectState) -> Written {
    write(project, &|_| Some(TEN_SECONDS))
}

/// What `written`'s file says, read from its bytes.
fn read(written: &Written) -> DawProject {
    parse_project_bytes(&written.bytes().expect("the archive is made")).expect("it reads")
}

/// `project` written and opened again.
fn through(project: &ProjectState) -> Opened {
    let written = written(project);
    let state = |path: &str| written.files.iter().find(|(name, _)| name == path).map(|(_, bytes)| bytes.clone());
    open(
        &read(&written),
        Files {
            media: &|file| file.path.clone(),
            state: &state,
        },
    )
}

fn entry(id: u64, name: &str) -> TrackEntry {
    TrackEntry {
        track: Track::new(TrackId(id), name),
        strip: Default::default(),
        look: Default::default(),
        ports: Default::default(),
        timebase: None,
    }
}

/// An item of `source` on track 1.
fn audio(id: u64, position: f64, length: f64) -> Item {
    audio_item::AudioItem::new("Audio/hit.wav").item(ItemId(id), TrackId(1), position, length)
}

/// One track of `items`, and whatever `more` adds.
fn song(items: Vec<Item>, more: impl FnOnce(&mut Parts)) -> ProjectState {
    let mut parts = Parts {
        tracks: vec![entry(1, "Vox")],
        items,
        ..Parts::default()
    };
    more(&mut parts);
    ProjectState::from(parts)
}

/// Every automation lane's points, as time and value.
fn lanes(project: &ProjectState) -> Vec<Vec<(f64, f64)>> {
    let lanes = read(&written(project))
        .arrangement
        .map(|arrangement| arrangement.lanes)
        .unwrap_or_default();
    let points = lanes.iter().filter_map(|lane| match &lane.content {
        LaneContent::Automation(automation) => Some(automation.points.iter().map(|point| (point.time, point.value)).collect()),
        _ => None,
    });
    points.collect()
}
