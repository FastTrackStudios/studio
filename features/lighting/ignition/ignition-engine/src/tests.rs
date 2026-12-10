//! Room 138 (lighting-data's), read as a page would (through a reader),
//! with the shipped effect library: a desk is made and the busk lights it.

use std::path::Path;

use launcher_model::busk::{BuskPress, Hold};

use super::{Ignition, Rig};

fn room() -> Ignition {
    let data = lighting_data::root().join("data");
    let read = |path: &Path| light_show::show_file::read_file(&data.join(path));
    let rig = Rig::read(Path::new("venues/room138-cbu"), lighting_data::IGNITION_PROFILE, &read).unwrap_or_else(|why| panic!("{why}"));
    Ignition::new(rig, &light_effect_library::Library::shipped())
}

fn lit(ignition: &mut Ignition, at: f64) -> usize {
    let frame = ignition.frame(at);
    frame.numbers.iter().zip(frame.levels.iter()).filter(|(n, _)| **n != 0).map(|(_, levels)| levels.iter().filter(|l| **l > 0).count()).sum()
}

#[test]
fn a_desk_is_made_from_the_rig() {
    let ignition = room();
    assert!(!ignition.desk().columns.is_empty(), "no desk");
}

#[test]
fn opening_puts_up_the_walk_in_and_black_out_takes_it_down() {
    let mut ignition = room();
    let walk_in = (1..=40).map(|i| lit(&mut ignition, f64::from(i) * 25.0)).max().unwrap_or(0);
    ignition.busk_press(BuskPress::Hold(Hold::BlackOut));
    let black = (41..=200).map(|i| lit(&mut ignition, f64::from(i) * 25.0)).last().unwrap_or(0);
    assert!(walk_in > black, "the walk-in lit {walk_in} channels, black out {black}");
}

#[test]
fn a_hit_lights_the_stage() {
    let mut ignition = room();
    ignition.busk_press(BuskPress::Hold(Hold::BlackOut));
    let black = (1..=120).map(|i| lit(&mut ignition, f64::from(i) * 25.0)).last().unwrap_or(0);
    // The hits column's "Full" (what the app's palette of hits picks from).
    let item = launcher_model::live_fx::Tagged { item: launcher_model::live_fx::FxItem::Entry("Full".to_owned()), tags: Vec::new() };
    ignition.busk_press(BuskPress::Hit { item: Some(item), at: 3000.0 });
    let hit = (121..=140).map(|i| lit(&mut ignition, f64::from(i) * 25.0)).max().unwrap_or(0);
    assert!(hit > black, "the hit lit {hit} channels, black out {black}");
}
