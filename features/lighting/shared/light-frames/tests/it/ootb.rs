//! Out of the Black as old Studio played it: the venue, the libraries laid
//! over the profile, the cue list placed on the song's real bars, and the
//! clock the golden was recorded against.

use std::sync::Arc;

use light_frames::{Golden, inflate};
use light_show::library::{Library, Pools};
use show_cook::Stage;
use show_import::{AudioPlan, audio_start, bar_starts, song_clock};
use song_map::{Section, SongMap};
use tempo_map::TempoMap;

pub const HZ: u32 = 40;

pub fn data() -> std::path::PathBuf {
    lighting_data::root().join("data")
}

pub fn song_text() -> String {
    let packed = std::fs::read(data().join("songs/jt-recital/out-of-the-black.json.zz")).unwrap();
    String::from_utf8(inflate(&packed).unwrap()).unwrap()
}

pub fn plan() -> AudioPlan {
    serde_json::from_str(&std::fs::read_to_string(data().join("songs/jt-recital/out-of-the-black.audio.json")).unwrap()).unwrap()
}

pub fn golden() -> Golden {
    Golden::read(&data().join("goldens/out-of-the-black.frames.zz"), HZ, &[1]).unwrap()
}

pub fn section_bars(document: &serde_json::Value) -> Vec<(String, f64)> {
    document["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["name"].as_str().unwrap().to_string(), s["bars"].as_f64().unwrap()))
        .collect()
}

pub fn clock(document: &serde_json::Value) -> TempoMap {
    let bars: Vec<f64> = section_bars(document).into_iter().map(|(_, b)| b).collect();
    song_clock(&plan(), &bar_starts(&bars))
}

/// The sections at their real bars (old `cook_timeline::song_map`).
pub fn song_map(document: &serde_json::Value, tempo: &TempoMap) -> SongMap {
    let sections = section_bars(document);
    let starts = bar_starts(&sections.iter().map(|(_, b)| *b).collect::<Vec<_>>());
    let mut beat = 0.0_f64;
    let mut out = Vec::new();
    for (name, bars) in sections {
        let index = starts.iter().rposition(|s| *s <= beat + 1e-9).unwrap();
        out.push(Section {
            name,
            start: show::Bars::new(u32::try_from(index).unwrap() + 1, beat - starts[index] + 1.0),
            bars,
        });
        beat = bars.mul_add(4.0, beat);
    }
    SongMap {
        name: "Out Of The Black".to_string(),
        tempo: show_cook::list::song_tempo(tempo),
        sections: out,
    }
}

/// Room 138 with the profile, and the set's then the song's library laid
/// over it (old `cook_timeline`'s layering).
pub fn stage(document: &serde_json::Value) -> Arc<Stage> {
    let mut docs = light_fixture::Library::load_dir(data().join("fixtures"));
    docs.load_aliases(data().join("gdtf/aliases.json"));
    let mut stage = Stage::from_venue(
        &data().join("venues/room138-cbu"),
        &data().join("profiles/ignition.ig-profile"),
        &docs,
    )
    .unwrap();
    let set: Library = serde_json::from_str(&std::fs::read_to_string(data().join("library/jt-recital.json")).unwrap()).unwrap();
    let own: Library = serde_json::from_value(document["library"].clone()).unwrap();
    let Stage { palettes, profile, .. } = &mut stage;
    let mut pools = Pools {
        palettes,
        effects: &mut profile.effects,
        looks: &mut profile.looks,
        tricks: &mut profile.tricks,
    };
    set.lay_over(&mut pools);
    own.over(&set).lay_over(&mut pools);
    Arc::new(stage)
}

/// The project time golden frame `g` was recorded at: the audio's second
/// `g / HZ`, after the count-in.
pub fn at(g: usize) -> time::Seconds {
    time::Seconds(audio_start(&plan()) + f64::from(u32::try_from(g).unwrap()) / f64::from(HZ))
}

/// Golden frames before the song's first tempo change (the second warp
/// segment's start).
pub fn steady_frames() -> usize {
    let plan = plan();
    let change = plan.segments().get(1).map_or(plan.seconds, |(s, _)| *s);
    (change * f64::from(HZ)).floor() as usize + 1
}
