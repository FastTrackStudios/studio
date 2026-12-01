//! The live evaluator equals the old runtime's frames: Bye Bye Bye's
//! shipped cue list (its sections placed, its hits) at the Norco venue with
//! the shipped profile, every frame of the first minute and a half, each
//! worked out when it's due by `Lights::evaluate`, against the same frame
//! from the old sequence (`ListPlayer`: the cook, kept as the oracle). And a
//! frame evaluated out of order (a jump) is the played frame.

use std::sync::Arc;

use show_cook::list::{ListCook, ListPlayer};
use show_cook::live::{Lights, Playing};
use show_cook::Stage;
use show_cook::live::UNIVERSES;
use song_map::{Section, SongMap};
use tempo_map::{TempoMap, TimeSignature};
use time::SampleRate;

const RATE: SampleRate = SampleRate::constant(48_000);
const HZ: u32 = 40;
/// A minute and a half at 40 frames a second.
const FRAMES: u64 = 3_600;

fn norco() -> Stage {
    let data = lighting_data::root().join("data");
    let mut docs = light_fixture::Library::load_dir(data.join("fixtures"));
    docs.load_aliases(data.join("gdtf/aliases.json"));
    Stage::from_venue(&data.join("venues/norco"), &data.join("profiles/ignition.ig-profile"), &docs).unwrap()
}

/// Bye Bye Bye, each section it names eight bars from bar 1 in order, its
/// places resolved through the song's tempo map.
fn song(tempo: &TempoMap) -> light_show::CueList {
    let text = std::fs::read_to_string(lighting_data::root().join("data/songs/bye-bye-bye.json")).unwrap();
    let mut list: light_show::CueList = serde_json::from_str(&text).unwrap();
    let mut names: Vec<String> = Vec::new();
    for cue in &list.cues {
        let value = serde_json::to_value(&cue.at).unwrap();
        if let Some(section) = value.get("section").and_then(|s| s.as_str())
            && !names.iter().any(|n| n == section)
        {
            names.push(section.to_string());
        }
    }
    let sections = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| Section {
            name,
            start: show::Bars::bar(1 + 8 * u32::try_from(i).unwrap()),
            bars: 8.0,
        })
        .collect();
    list.resolve_positions(&SongMap {
        name: String::new(),
        tempo: show_cook::list::song_tempo(tempo),
        sections,
    });
    list
}

fn as_frame(state: &dmx_encode::Universes, numbers: &[u16]) -> Vec<[u8; 512]> {
    numbers.iter().map(|n| state.universe(*n).copied().unwrap_or([0; 512])).collect()
}

#[test]
fn every_frame_evaluated_live_is_the_old_runtimes() {
    let tempo = TempoMap::constant(173.0, TimeSignature::COMMON);
    let list = song(&tempo);
    let stage = Arc::new(norco());
    let numbers = stage.table.universes();
    let song_tempo = show_cook::list::song_tempo(&tempo);
    let mut lights = Lights::build(&Playing {
        stage: stage.clone(),
        list: Some(&list),
        tempo: &tempo,
        rate: RATE,
        hz: HZ,
        master: 1.0,
    });
    let mut oracle = ListPlayer::new(ListCook {
        stage: &stage,
        list: &list,
        tempo: &tempo,
        rate: RATE,
        hz: HZ,
        master: 1.0,
        song: Some(&song_tempo),
    });
    let mut changing = 0;
    let mut before: Option<Vec<[u8; 512]>> = None;
    for k in 0..FRAMES {
        let want = as_frame(&oracle.frame(k, true).unwrap(), &numbers);
        let frame = lights.evaluate(k, 1.0 / HZ as f32);
        let got: Vec<[u8; 512]> = numbers.iter().map(|n| *frame.universe(*n).unwrap()).collect();
        assert_eq!(got, want, "frame {k}");
        changing += usize::from(before.as_ref() != Some(&want));
        before = Some(want);
    }
    println!("{FRAMES} frames equal, {changing} differ from the one before");
    assert!(changing > 2_000, "the show moves ({changing} of {FRAMES})");
    assert!(numbers.len() <= UNIVERSES);
}

/// Jump to 1:00 and back to 0:20: each is the frame play-through shows.
#[test]
fn a_frame_out_of_order_is_the_played_frame() {
    let tempo = TempoMap::constant(173.0, TimeSignature::COMMON);
    let list = song(&tempo);
    let stage = Arc::new(norco());
    let numbers = stage.table.universes();
    let song_tempo = show_cook::list::song_tempo(&tempo);
    let mut oracle = ListPlayer::new(ListCook {
        stage: &stage,
        list: &list,
        tempo: &tempo,
        rate: RATE,
        hz: HZ,
        master: 1.0,
        song: Some(&song_tempo),
    });
    let played: Vec<Vec<[u8; 512]>> = (0..2_402).map(|k| as_frame(&oracle.frame(k, true).unwrap(), &numbers)).collect();
    let mut lights = Lights::build(&Playing {
        stage: stage.clone(),
        list: Some(&list),
        tempo: &tempo,
        rate: RATE,
        hz: HZ,
        master: 1.0,
    });
    // Jumps forward and back, landing anywhere: each frame is the played one.
    for k in [0_u64, 2_400, 800, 2_399, 1_211, 1, 1_900] {
        let frame = lights.evaluate(k, 0.0);
        let got: Vec<[u8; 512]> = numbers.iter().map(|n| *frame.universe(*n).unwrap()).collect();
        assert!(played[k as usize] == got, "frame {k} after a jump");
        // And the frame after it, played on.
        let frame = lights.evaluate(k + 1, 0.0);
        let got: Vec<[u8; 512]> = numbers.iter().map(|n| *frame.universe(*n).unwrap()).collect();
        assert!(played[k as usize + 1] == got, "frame {} after a jump", k + 1);
    }
}
