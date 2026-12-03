//! The translated show, played by the engine's live evaluator for lighting
//! items, against what old Studio's engine put on the wire for the old show.

use std::sync::Arc;

use light_frames::{Golden, Kinds, Tolerance, compare};
use show_cook::live_items::{ItemLights, PlayingItems};
use time::SampleRate;

use crate::out_of_the_black::{LEAD, imported};

const HZ: u32 = 40;

pub fn golden() -> Golden {
    Golden::read(&lighting_data::root().join("data/goldens/out-of-the-black.frames.zz"), HZ, &[1]).unwrap()
}

/// The engine frame that shows golden frame `g` (frame k shows its last
/// sample, about (k + 1) / HZ seconds).
pub fn engine_frame(g: usize) -> u64 {
    u64::try_from(g).unwrap() + u64::from(LEAD) - 1
}

pub fn lights() -> (ItemLights, Kinds) {
    let imported = imported();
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
    (lights, kinds)
}

#[test]
fn the_translated_items_play_the_old_shows_frames() {
    let golden = golden();
    let (mut lights, kinds) = lights();
    let report = compare(&golden, 0..golden.frames.len(), &kinds, &Tolerance::exact(), |g, out| {
        out.copy_from_slice(lights.evaluate(engine_frame(g)).universe(1).unwrap());
    });
    println!("{report}");
}
