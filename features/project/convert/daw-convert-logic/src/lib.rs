//! A Logic Pro project (`.logicx`) converted to a REAPER project.
//!
//! What converts:
//!
//! - the **tempo map** and **time signatures** (REAPER's tempo envelope), and the **markers**;
//! - every **track** of the arrange list, in order, with its name, fader and pan;
//! - **audio regions** as items: position, length, where in the file the item
//!   starts, fades (lengths; the curve is linear or curved), and the file, found in
//!   the bundle's `Media` folder or under a given audio base;
//! - **MIDI regions** as MIDI items with their notes (the item runs to its last
//!   note, rounded up to a quarter note: a region's length is not decoded);
//! - **take folders** the way Pro Tools playlists convert: fixed lanes, the take or comp
//!   Logic plays on lane 0, every other comp and take on a lane of its own, named;
//! - each track's **plug-ins**, as a list in its track notes.
//!
//! What does not: plug-in state and settings, automation, sends and routing,
//! summing-stack nesting (the stack's tracks come out flat), track and region
//! colours (the palette's values are not in the format specification), mute
//! and solo, Flex time and pitch, and a MIDI region's own length. The fader
//! is exact at Logic's default position and approximate elsewhere.
//!
//! The reading is `logic`, ported from LogicProFormatWriter (see its `NOTICE`).

mod files;
mod items;
mod mix;
mod timeline;

use std::path::Path;

use daw_convert_rpp::with_track_notes;
use logic::model::SessionModel;
use logic::takes::TakeFolder;
use logic::timemap::TimeMap;
use logic::tracks::Track;
use rpp::RppSerialize;
use rpp::builder::{ReaperProjectBuilder, TrackBuilder};

use crate::files::Files;
use crate::items::Context;

/// The `.rpp` text of the Logic project at `path` (a `.logicx` bundle).
///
/// # Errors
///
/// The bundle could not be read.
pub fn logic_to_rpp(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    convert(path, None)
}

/// [`logic_to_rpp`], naming every audio file under `audio_base`: for a project
/// converted on one machine and opened on another, the folder as it will be there.
///
/// # Errors
///
/// The bundle could not be read.
pub fn logic_to_rpp_with_audio_base(path: &str, audio_base: &str) -> Result<String, Box<dyn std::error::Error>> {
    convert(path, Some(audio_base))
}

fn convert(path: &str, audio_base: Option<&str>) -> Result<String, Box<dyn std::error::Error>> {
    let model = logic::model::read_model(path)?;
    let files = Files::new(Path::new(path), audio_base.map(Path::new));
    Ok(model_to_rpp(&model, &|name, folder| files.resolve(name, folder))?)
}

/// A read session as `.rpp` text; `resolve` turns an audio file's name and
/// folder into the path an item names.
///
/// # Errors
///
/// The notes could not be added to the written project (not expected: the text is the builder's own).
pub fn model_to_rpp(model: &SessionModel, resolve: &dyn Fn(&str, Option<&str>) -> String) -> Result<String, String> {
    let clock = TimeMap::new(&model.timeline.tempo_map, &model.timeline.meter_map);
    let ctx = Context {
        clock: &clock,
        project_rate: model.sample_rate,
        resolve,
    };

    let mut builder = ReaperProjectBuilder::new();
    if let Some(rate) = model.sample_rate.and_then(|r| i32::try_from(r).ok()) {
        builder = builder.sample_rate(rate);
    }
    builder = timeline::apply(builder, &model.timeline, &clock);

    let mut notes = Vec::with_capacity(model.tracks.len());
    for track in &model.tracks {
        notes.push(mix::plugin_notes(&track.plugins));
        builder = builder.track(&track.name, |t| build_track(t, track, model, &ctx));
    }
    with_track_notes(&builder.build().to_rpp_string(), &notes)
}

/// One track: its mixer state, then its take folders, audio regions and MIDI regions.
fn build_track(t: TrackBuilder, track: &Track, model: &SessionModel, ctx: &Context<'_>) -> TrackBuilder {
    let mut t = t;
    if let Some(strip) = &track.strip {
        t = t.volume(mix::gain(strip.fader)).pan(mix::pan(strip.pan));
    }
    let folders: Vec<&TakeFolder> = model.take_folders.iter().filter(|f| f.track == track.number).collect();
    if !folders.is_empty() {
        t = items::take_lanes(t, &folders, ctx);
    }
    // On a take-folder track, the regions that are not the folder's own sit on lane 0.
    let lane = (!folders.is_empty()).then_some(0);
    // What a folder plays is already on its lanes.
    for region in model
        .audio_regions
        .iter()
        .filter(|r| r.track == track.number && r.take_folder.is_none())
    {
        t = items::audio_item(t, region, lane, ctx);
    }
    for region in model.midi_regions.iter().filter(|r| r.track == track.number) {
        t = items::midi_item(t, region, ctx);
    }
    t
}

#[cfg(test)]
mod tests;
