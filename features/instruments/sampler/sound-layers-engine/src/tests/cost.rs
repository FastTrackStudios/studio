//! What a whole kit costs, printed: run it with `--ignored --nocapture`.

use std::time::Instant;

use sound_layers::{Action, Instrument, LayerSettings, Part, PartId};

use super::support::{FRAMES, HEAD, Packs, RATE, done, hit, pack_named, strike};

#[test]
#[ignore = "a measurement"]
fn a_kit_of_twelve_drums_with_four_layers_each() {
    let packs = Packs::new();
    let mut kit = Instrument::default();
    for key in 36..48 {
        let part = Part {
            name: format!("Drum {key}"),
            hits: vec![hit("Head", key)],
            ..Part::default()
        };
        let id = PartId(kit.next_id);
        kit = done(&kit, &Action::AddPart { at: 99, part });
        for name in ["thud", "crack", "other", "thud"] {
            let source = sound_layers::Source {
                key: Some(HEAD),
                ..pack_named(name)
            };
            kit = done(
                &kit,
                &Action::AddLayer {
                    part: id,
                    at: 99,
                    source,
                    settings: LayerSettings::default(),
                },
            );
        }
    }
    let mut player = packs.player();
    let started = Instant::now();
    player.play(&kit);
    let loaded = started.elapsed();
    let budget = f64::from(FRAMES) / f64::from(RATE) * 1e6;
    let mut time = |name: &str, every: u32| {
        // The blocks with the strikes in them, and the others.
        let mut took: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
        for n in 0..400u32 {
            let struck = every > 0 && n.is_multiple_of(every);
            let hits: Vec<_> = (36..48).filter(|_| struck).map(|key| strike(0, key, 100)).collect();
            let block = Instant::now();
            player.block(&hits);
            took[usize::from(struck)].push(block.elapsed().as_secs_f64() * 1e6);
        }
        for (blocks, took) in ["blocks without a strike", "blocks with twelve strikes"].iter().zip(&mut took) {
            took.sort_by(f64::total_cmp);
            if let [least, .., most] = took[..] {
                let middle = took[took.len() / 2];
                eprintln!("{name}, {blocks}: {least:.0} us at best, {middle:.0} the middle one, {most:.0} at worst, of {budget:.0}");
            }
        }
    };
    time("silent", 0);
    time("struck every 20 blocks", 20);
    eprintln!("loading 48 layers: {loaded:?}");
}
