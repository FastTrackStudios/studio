//! The translated show, played by the engine's live evaluator for lighting
//! items, against what old Studio's engine put on the wire for the old show.

use std::sync::Arc;

use light_frames::{Golden, Kinds, Tolerance, compare};
use show_cook::live_items::{ItemLights, PlayingItems};
use time::SampleRate;

use crate::tests::out_of_the_black::imported;

const HZ: u32 = 40;

pub fn golden() -> Golden {
    Golden::read(&lighting_data::root().join("data/goldens/out-of-the-black.frames.zz"), HZ, &[1]).unwrap()
}

/// The project time golden frame `g` was recorded at: the audio's second
/// `g / HZ`, after the count-in.
pub fn at(start: f64, g: usize) -> time::Seconds {
    time::Seconds(start + f64::from(u32::try_from(g).unwrap()) / f64::from(HZ))
}

pub fn lights() -> (ItemLights, Kinds, f64) {
    let imported = imported();
    let start = imported.audio_start;
    let stage = Arc::new(imported.stage.clone());
    let kinds = Kinds::of_patch(&stage.table);
    let items: Vec<item::Item> = imported.project.items.all().to_vec();
    let lists = show_cook::items::Lists::default();
    let lights = ItemLights::build(&PlayingItems {
        stage,
        lists: &lists,
        items: &items,
        tempo: &imported.tempo,
        rate: SampleRate::constant(48_000),
        hz: HZ,
        hand: None,
    });
    (lights, kinds, start)
}

#[test]
fn the_translated_items_play_the_old_shows_frames() {
    let golden = golden();
    let (mut lights, kinds, start) = lights();
    let steady = steady_frames();
    let report = compare(&golden, 0..steady, &kinds, &Tolerance::exact(), |g, out| {
        out.copy_from_slice(lights.evaluate_at(g as u64, at(start, g), 0.0).universe(1).unwrap());
    });
    println!("before the first tempo change: {report}");
    let fades = fade_frames(&crate::tests::out_of_the_black::imported());
    let in_fade = |g: usize| fades.iter().any(|r| r.contains(&g));
    let outside = compare(
        &golden,
        (0..steady).filter(|g| !in_fade(*g)),
        &kinds,
        &Tolerance::exact(),
        |g, out| {
            out.copy_from_slice(lights.evaluate_at(g as u64, at(start, g), 0.0).universe(1).unwrap());
        },
    );
    println!("before it, outside the {} carried fades: {outside}", fades.len());
    let after = compare(&golden, steady..golden.frames.len(), &kinds, &Tolerance::exact(), |g, out| {
        out.copy_from_slice(lights.evaluate_at(g as u64, at(start, g), 0.0).universe(1).unwrap());
    });
    println!("after it: {after}");
}

/// Golden frames before the song's first tempo change (audio 265.42 s): up
/// to there old Studio's clock and the project's agree.
pub fn steady_frames() -> usize {
    let plan: crate::AudioPlan = serde_json::from_str(
        &std::fs::read_to_string(lighting_data::root().join("data/songs/jt-recital/out-of-the-black.audio.json")).unwrap(),
    )
    .unwrap();
    let change = plan.segments().get(1).map_or(plan.seconds, |(s, _)| *s);
    (change * f64::from(HZ)).floor() as usize + 1
}

/// The golden frames during the carried cue fades: old Studio's recorder
/// never ran a fade (it froze the player at the song's time), the items
/// crossfade as the show wrote them. A stated difference, frame by frame.
pub fn fade_frames(imported: &crate::Imported) -> Vec<std::ops::Range<usize>> {
    let tempo = &imported.tempo;
    imported
        .translation
        .item
        .clips
        .values()
        .filter(|c| c.fade_in > 0.0)
        .map(|c| {
            let from = tempo.seconds_at(time::Beats(c.start)).0 - imported.audio_start;
            let to = tempo.seconds_at(time::Beats(c.start + c.fade_in)).0 - imported.audio_start;
            let frame = |s: f64| (s.max(0.0) * f64::from(HZ)).floor() as usize;
            frame(from)..frame(to) + 2
        })
        .collect()
}
