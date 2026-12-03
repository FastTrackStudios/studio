//! The translated song as a project: a lighting track with the song's
//! item, the song's clock, its cues and sections on the ruler, the venue's
//! patch and the show's library.

use std::path::Path;

use item::ItemId;
use light_show::library::{Library, Pools};
use marker::{MarkId, Marker, Marks, Region};
use project::ProjectState;
use show_cook::Stage;
use tempo_map::TempoMap;
use time::Seconds;
use track::{Track, TrackId};

use crate::clock::{AudioPlan, bar_starts, song_clock};
use crate::translate::{OldSong, Translation, translate};

/// The lighting track.
pub const LIGHTS: TrackId = TrackId(1);
/// The song's lighting item.
pub const SONG_ITEM: ItemId = ItemId(1);
/// DMX frames a second the clock lines the audio up with.
pub const HZ: u32 = 40;

/// Where an old show's files are.
#[derive(Debug, Clone)]
pub struct Sources<'a> {
    /// The song file's text.
    pub song: &'a str,
    /// The audio plan (warp markers).
    pub plan: &'a AudioPlan,
    /// The set's library (`data/library/<set>.json`), if the set has one.
    pub set_library: Option<&'a str>,
    /// The venue folder, the profile and the fixture documents.
    pub venue: &'a Path,
    pub profile: &'a Path,
    pub fixtures: &'a light_fixture::Library,
    /// The audio's start in DMX frames from the project's start: room for
    /// the count-in, on a whole frame.
    pub lead_frames: u32,
}

/// Why an old show couldn't be imported.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("the song file: {0}")]
    Song(#[from] serde_json::Error),
    #[error("the venue: {0}")]
    Venue(#[from] show_cook::StageError),
    #[error("the song's lighting item: {0}")]
    Item(String),
}

/// An imported show: the project, and what the translation found.
#[derive(Debug, Clone)]
pub struct Imported {
    pub project: ProjectState,
    pub translation: Translation,
    /// The venue as a stage, every library laid over the profile: what the
    /// show plays against (the venue's fixtures patched lamp by lamp
    /// included, which a project's patch doesn't hold yet).
    pub stage: Stage,
    pub tempo: TempoMap,
}

/// The venue with the set's library, then the song's, laid over the
/// profile (old `cook_timeline`'s layering), and the hits' shapes added as
/// FX palettes.
///
/// # Errors
/// A venue file or library that doesn't read.
pub fn stage(sources: &Sources<'_>, song: &OldSong, translation: &Translation) -> Result<Stage, ImportError> {
    let mut stage = Stage::from_venue(sources.venue, sources.profile, sources.fixtures)?;
    let set: Library = match sources.set_library {
        Some(text) => serde_json::from_str(text)?,
        None => Library::default(),
    };
    let own: Library = serde_json::from_value(song.library.clone()).unwrap_or_default();
    let Stage { palettes, profile, .. } = &mut stage;
    let mut pools = Pools {
        palettes,
        effects: &mut profile.effects,
        looks: &mut profile.looks,
        tricks: &mut profile.tricks,
    };
    set.lay_over(&mut pools);
    own.over(&set).lay_over(&mut pools);
    for (name, shape) in &translation.hit_shapes {
        profile.effects.insert(name.clone(), serde_json::from_value(shape.clone())?);
    }
    Ok(stage)
}

/// Import an old show.
///
/// # Errors
/// A file that doesn't read, or an item the contract refuses.
pub fn import(sources: &Sources<'_>) -> Result<Imported, ImportError> {
    let song: OldSong = serde_json::from_str(sources.song)?;
    let bars: Vec<f64> = song.sections.iter().map(|s| s.bars).collect();
    let starts = bar_starts(&bars);
    let tempo = song_clock(sources.plan, &starts, HZ, sources.lead_frames);
    let lead = f64::from(sources.lead_frames) / f64::from(HZ);
    let end_seconds = lead + sources.plan.seconds;
    let end_beat = tempo.beats_at(Seconds(end_seconds)).0;
    let translation = translate(&song, end_beat, &|beat| tempo.tempo_at(tempo.seconds_at(time::Beats(beat))));
    let stage = stage(sources, &song, &translation)?;
    // The item checks itself as it reads back.
    let item = translation.item.item(SONG_ITEM, LIGHTS, 0.0, end_seconds);
    if lighting_item::LightingItem::from_data(&item.data).as_ref() != Some(&translation.item) {
        return Err(ImportError::Item("it doesn't read back as written".into()));
    }
    let mut project = ProjectState::from_parts([Track::new(LIGHTS, format!("{} · lights", song.name))], [item]);
    project.tempo = tempo.clone();
    let seconds = |beat: f64| tempo.seconds_at(time::Beats(beat)).0;
    let mut id = 0_u64;
    let mut next = || {
        id += 1;
        MarkId(id)
    };
    let markers: Vec<Marker> = translation.cue_marks.iter().map(|(beat, name)| Marker::new(next(), seconds(*beat), name.clone())).collect();
    let regions: Vec<Region> = translation
        .sections
        .iter()
        .map(|(from, to, name)| Region::new(next(), seconds(*from), seconds(to.min(end_beat)), name.clone()))
        .collect();
    project.marks = Marks::from_parts(markers, regions, []);
    let venue = show_cook::stage::venue_project(sources.venue, sources.profile, sources.fixtures)?;
    project.fixtures = venue.fixtures;
    project.patch = venue.patch;
    project.show.library = light_show::contract::library_to_contract(&stage.profile, Some(&stage.palettes));
    Ok(Imported {
        project,
        translation,
        stage,
        tempo,
    })
}
