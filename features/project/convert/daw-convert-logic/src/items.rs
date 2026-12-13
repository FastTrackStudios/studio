//! A track's items: audio regions, MIDI regions, and take folders as fixed lanes.

use daw_convert_rpp::fixed_lane_settings;
use logic::model::MidiRegion;
use logic::regions::AudioRegion;
use logic::takes::{Playlist, TakeFolder};
use logic::timemap::TimeMap;
use rpp::builder::{ItemBuilder, TrackBuilder};
use rpp::types::item::FadeCurveType;

/// Ticks per quarter note.
const PPQ: i64 = 960;
/// The sample rate to assume when neither the file nor the project says.
const FALLBACK_RATE: u32 = 44_100;

/// What items need to know about the project.
pub(crate) struct Context<'a> {
    pub clock: &'a TimeMap,
    pub project_rate: Option<u32>,
    /// A file's name and its folder, as the path an item should name.
    pub resolve: &'a dyn Fn(&str, Option<&str>) -> String,
}

/// A Logic fade curve as REAPER's: linear for 0, a curve for anything else,
/// the way the Pro Tools conversion maps its fades. The format specification
/// gives the curve as a signed number without saying what each means.
fn fade_curve(curve: i8) -> FadeCurveType {
    if curve == 0 { FadeCurveType::Linear } else { FadeCurveType::Bezier }
}

/// The file's kind from its extension: REAPER reads WAV, AIFF and CAF as `WAVE`.
fn with_source(item: ItemBuilder, path: &str) -> ItemBuilder {
    match path.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("flac") => item.source_flac(path),
        Some("mp3") => item.source_mp3(path),
        _ => item.source_wave(path),
    }
}

/// An audio region as an item: where it sits, how long it plays, where in its
/// file it starts and its fades; on `lane` of a fixed-lanes track when given.
/// A region with no file or no length is left out.
pub(crate) fn audio_item(t: TrackBuilder, region: &AudioRegion, lane: Option<i32>, ctx: &Context<'_>) -> TrackBuilder {
    let Some(file) = &region.file else { return t };
    if region.length_samples == 0 {
        return t;
    }
    // A region's samples are the file's own.
    let rate = f64::from(
        region
            .file_info
            .as_ref()
            .map(|i| i.sample_rate)
            .filter(|&r| r > 0)
            .or(ctx.project_rate)
            .unwrap_or(FALLBACK_RATE),
    );
    let path = (ctx.resolve)(file, region.file_info.as_ref().map(|i| i.folder.as_str()));
    let position = ctx.clock.tick_to_seconds(region.position_tick);
    let length = f64::from(region.length_samples) / rate;
    let offset = f64::from(region.trim_in_samples) / rate;

    t.item(position, length, |item| {
        let mut item = with_source(item, &path).take_name(&region.name);
        if offset > 0.0 {
            item = item.slip_offset(offset);
        }
        if region.fade_in > 0 {
            item = item.fade_in(f64::from(region.fade_in) / rate, fade_curve(region.in_curve));
        }
        if region.fade_out > 0 {
            item = item.fade_out(f64::from(region.fade_out) / rate, fade_curve(region.out_curve));
        }
        if let Some(lane) = lane {
            item = item.fixed_lane(lane);
        }
        item
    })
}

/// A MIDI region as an item. Logic's record of a region's length is not
/// decoded, so the item runs to the end of its last note, rounded up to a
/// quarter note. A region with no notes is left out.
pub(crate) fn midi_item(t: TrackBuilder, region: &MidiRegion, ctx: &Context<'_>) -> TrackBuilder {
    let Some(end) = region.notes.iter().map(|n| n.tick + i64::from(n.length)).max() else {
        return t;
    };
    let ticks = ((end + PPQ - 1) / PPQ).max(1) * PPQ;
    let start = ctx.clock.tick_to_seconds(region.position_tick);
    let stop = ctx.clock.tick_to_seconds(region.position_tick + ticks);
    let mut notes = region.notes.clone();
    notes.sort_by_key(|n| n.tick);

    t.item(start, stop - start, |item| {
        // `.midi(...)` adds the MIDI take by itself; `.source_midi()` too would leave an empty first take.
        item.midi(|midi| {
            let mut midi = midi.ticks_per_qn(PPQ as u32);
            for n in &notes {
                midi = midi.at(n.tick.max(0) as u64).note(0, 0, n.pitch, n.velocity, n.length);
            }
            midi
        })
    })
}

/// A folder's playlists with the one Logic plays first, as lane 0 must be.
fn playing_first(folder: &TakeFolder) -> Vec<Playlist> {
    let (mut playing, rest): (Vec<_>, Vec<_>) = folder.playlists().into_iter().partition(|p| p.main);
    playing.extend(rest);
    playing
}

/// Take folders as fixed lanes: one lane per playlist (a comp or a take), the
/// playing one on lane 0, the lanes named for them, each clip an item on its lane.
pub(crate) fn take_lanes(t: TrackBuilder, folders: &[&TakeFolder], ctx: &Context<'_>) -> TrackBuilder {
    let lists: Vec<Vec<Playlist>> = folders.iter().map(|f| playing_first(f)).collect();
    let lanes = lists.iter().map(Vec::len).max().unwrap_or(0);
    if lanes == 0 {
        return t;
    }
    let names = (0..lanes)
        .map(|i| lists.iter().find_map(|l| l.get(i)).map(|p| p.name.clone()).unwrap_or_default())
        .collect();
    let mut t = fixed_lane_settings(t, names);
    for list in &lists {
        for (lane, playlist) in list.iter().enumerate() {
            for clip in &playlist.clips {
                t = audio_item(t, clip, Some(lane as i32), ctx);
            }
        }
    }
    t
}
