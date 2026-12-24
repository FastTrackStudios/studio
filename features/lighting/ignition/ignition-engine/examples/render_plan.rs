//! A song rebuilt from Ignition's library alone, rendered: its plan (a
//! `plans/<song>.json`-format file: sections by bars, each a library look,
//! energy, focus, preset and timed actions; and an optional intent-cue
//! file for its signature moments) played on Room 138 at the song's tempo,
//! every frame written as the recital dumps are (4 universes of 512 bytes,
//! 40 a second), to set beside the designer show's frames.
//!
//! ```sh
//! cargo run -p ignition-engine --example render_plan -- plan.json cues.json|- <bpm> <beats a bar> <seconds> out.bin
//! ```

#![allow(clippy::print_stdout, reason = "a command-line tool; prints what it wrote")]

use std::path::Path;

use ignition_engine::{HZ, Ignition, Rig};
use launcher_model::plan_player::{Clock, PlanPlayer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let [_, plan, cues, bpm, bpb, seconds, out] = args.as_slice() else {
        return Err("usage: render_plan <plan.json> <cues.json|-> <bpm> <beats a bar> <seconds> <out.bin>".into());
    };
    let plan = std::fs::read_to_string(plan)?;
    let cues = if cues == "-" {
        String::new()
    } else {
        std::fs::read_to_string(cues)?
    };
    let (bpm, bpb, seconds): (f64, f64, f64) = (bpm.parse()?, bpb.parse()?, seconds.parse()?);
    let data = lighting_data::root().join("data");
    let read = |path: &Path| light_show::show_file::read_file(&data.join(path));
    let rig = Rig::read(Path::new("venues/room138-cbu"), lighting_data::IGNITION_PROFILE, &read)?;
    let mut ignition = Ignition::new(rig, &light_effect_library::Library::shipped());
    ignition.set_tempo(bpm);
    let mut player = PlanPlayer::new(&plan, &cues);
    if !player.plays() {
        return Err("the plan doesn't read".into());
    }
    let frames = (seconds * f64::from(HZ)) as u32;
    let mut bytes = Vec::with_capacity(frames as usize * 2048);
    for k in 0..frames {
        let at = f64::from(k) * 1000.0 / f64::from(HZ);
        let beat = at / 1000.0 * bpm / 60.0;
        let clock = Clock {
            beat,
            bar: beat / bpb + 1.0,
            beats_per_bar: bpb,
            sections: Vec::new(),
        };
        ignition.play_plan(&mut player, &clock, at);
        let frame = ignition.frame(at);
        for universe in 1..=4u16 {
            let at = frame.numbers.iter().position(|n| *n == universe);
            bytes.extend_from_slice(&at.and_then(|i| frame.levels.get(i).copied()).unwrap_or([0; 512]));
        }
    }
    std::fs::write(out, &bytes)?;
    println!("{out}: {frames} frames, {} channels lit", bytes.iter().filter(|b| **b != 0).count());
    Ok(())
}
