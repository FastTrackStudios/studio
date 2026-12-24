//! The translated song as a project: an Ignition folder of lighting
//! tracks, each holding its scenes as items ([`crate::scenes`]), the song's
//! clock, its sections on the ruler, the venue's patch and the show's
//! library.

use std::path::Path;

use item::ItemId;
use light_show::library::{Library, Pools};
use marker::{MarkId, Marker, Marks, Region};
use project::ProjectState;
use show_cook::Stage;
use tempo_map::TempoMap;
use time::Seconds;
use track::{Track, TrackId};

use crate::clock::{AudioPlan, audio_start, bar_starts, song_clock};
use crate::scenes::{Layer, cut};
use crate::translate::{OldSong, Translation, translate};

/// The Ignition folder: every lighting track of the show is in it.
pub const IGNITION: TrackId = TrackId(1);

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
}

/// Why an old show couldn't be imported.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("the song file: {0}")]
    Song(#[from] serde_json::Error),
    #[error("the venue: {0}")]
    Venue(#[from] show_cook::StageError),
    #[error("the show's library: {0}")]
    Library(#[from] light_show::contract::FromContractError),
    #[error("the song's lighting item: {0}")]
    Item(String),
}

/// An imported show: the project, and what the translation found.
#[derive(Debug, Clone)]
pub struct Imported {
    pub project: ProjectState,
    /// The show's tracks and their scenes, as the project holds them.
    pub layers: Vec<Layer>,
    pub translation: Translation,
    /// The venue as a stage, every library laid over the profile: what the
    /// show plays against (the venue's fixtures patched lamp by lamp
    /// included, which a project's patch doesn't hold yet).
    pub stage: Stage,
    pub tempo: TempoMap,
    /// Where the song's audio starts in the project, in seconds.
    pub audio_start: f64,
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
    // Raw values the cues set, each as a beam preset a clip names.
    for (name, beam) in &translation.raw_beams {
        stage.beams.insert(name.clone(), serde_json::from_value(beam.clone())?);
    }
    Ok(stage)
}

/// Every set clip's palettes moved into the library as a scene, the clip
/// left naming it: `<cue> · <track>`, the first cue to light that track
/// that way. A scene played again (the same palettes on the same track)
/// is the same library scene, so it's changed in one place.
fn into_library(layers: &mut [Layer]) -> std::collections::BTreeMap<String, lighting_item::Palettes> {
    let mut scenes = std::collections::BTreeMap::new();
    let mut named: std::collections::BTreeMap<(String, String), String> = std::collections::BTreeMap::new();
    for layer in layers.iter_mut() {
        for scene in &mut layer.scenes {
            for clip in scene.item.clips.values_mut() {
                let lighting_item::ClipContent::Preset {
                    kind: lighting_item::PresetKind::Set,
                    name,
                    palettes,
                } = &mut clip.content
                else {
                    continue;
                };
                if palettes.is_empty() {
                    continue;
                }
                let key = (layer.name.clone(), serde_json::to_string(&*palettes).expect("palettes serialize"));
                let entry = named.entry(key).or_insert_with(|| {
                    let base = format!("{name} · {}", layer.name);
                    let mut unique = base.clone();
                    let mut n = 2;
                    while scenes.contains_key(&unique) {
                        unique = format!("{base} ({n})");
                        n += 1;
                    }
                    scenes.insert(unique.clone(), std::mem::take(palettes));
                    unique
                });
                *palettes = lighting_item::Palettes::default();
                name.clone_from(entry);
            }
        }
    }
    scenes
}

/// Import an old show.
///
/// # Errors
/// A file that doesn't read, or an item the contract refuses.
pub fn import(sources: &Sources<'_>) -> Result<Imported, ImportError> {
    let song: OldSong = serde_json::from_str(sources.song)?;
    let bars: Vec<f64> = song.sections.iter().map(|s| s.bars).collect();
    let starts = bar_starts(&bars);
    let tempo = song_clock(sources.plan, &starts);
    let lead = audio_start(sources.plan);
    let end_seconds = lead + sources.plan.seconds;
    let end_beat = tempo.beats_at(Seconds(end_seconds)).0;
    let translation = translate(&song, end_beat, &|beat| tempo.tempo_at(tempo.seconds_at(time::Beats(beat))));
    let stage = stage(sources, &song, &translation)?;
    let mut layers = cut(&translation.item, &translation.sections);
    let scenes = into_library(&mut layers);
    let seconds = |beat: f64| tempo.seconds_at(time::Beats(beat)).0;
    let mut tracks = vec![Track::new(IGNITION, "Ignition")];
    let mut items = Vec::new();
    for (n, layer) in layers.iter().enumerate() {
        let track = TrackId(IGNITION.0 + 1 + n as u64);
        tracks.push(Track {
            parent: Some(IGNITION),
            ..Track::new(track, layer.name.clone())
        });
        for scene in &layer.scenes {
            let id = ItemId(items.len() as u64 + 1);
            let (from, to) = (seconds(scene.start), seconds(scene.end.min(end_beat)));
            let item = scene.item.item(id, track, from, to - from);
            // Each scene checks itself as it reads back.
            if lighting_item::LightingItem::from_data(&item.data).as_ref() != Some(&scene.item) {
                return Err(ImportError::Item(format!("a scene on {} doesn't read back as written", layer.name)));
            }
            items.push(item);
        }
    }
    let mut project = ProjectState::from_parts(tracks, items);
    project.tempo = tempo.clone();
    let mut id = 0_u64;
    let mut next = || {
        id += 1;
        MarkId(id)
    };
    let regions: Vec<Region> = translation
        .sections
        .iter()
        .map(|(from, to, name)| Region::new(next(), seconds(*from), seconds(to.min(end_beat)), name.clone()))
        .collect();
    // The band's notes as markers after the regions; the drums' onsets as
    // hit items in the Ignition folder, never markers (`drum_markers`: the
    // same steps a session that has them takes when it opens).
    let markers: Vec<Marker> = translation
        .markers
        .iter()
        .map(|(beat, name)| Marker::new(next(), seconds(beat.min(end_beat)), name.clone()))
        .collect();
    project.marks = Marks::from_parts(markers, regions, []);
    let drums = crate::drum_markers::migration(&project);
    project = project
        .apply_all(&drums.actions)
        .map_err(|why| ImportError::Item(format!("the drums' hits: {why}")))?;
    let venue = show_cook::stage::venue_project(sources.venue, sources.profile, sources.fixtures)?;
    project.fixtures = venue.fixtures;
    project.patch = venue.patch;
    project.show.library = light_show::contract::library_to_contract(&stage.profile, Some(&stage.palettes));
    project.show.library.beams = stage
        .beams
        .iter()
        .map(|(name, beam)| (name.clone(), show::Json(serde_json::to_string(beam).expect("a beam serializes"))))
        .collect();
    project.show.library.scenes = scenes
        .iter()
        .map(|(name, palettes)| {
            (
                name.clone(),
                show::Json(serde_json::to_string(palettes).expect("palettes serialize")),
            )
        })
        .collect();
    // Its colours, colour pool and beams as typed palettes (#868), the
    // rest of the library as it was: the desk picks from these.
    let (library, palettes) = light_show::contract::split_library(&project.show.library)?;
    project.show.library = library;
    project.show.palettes = palettes;
    let mut stage = stage;
    stage.scenes = scenes;
    Ok(Imported {
        project,
        layers,
        translation,
        stage,
        tempo,
        audio_start: lead,
    })
}
