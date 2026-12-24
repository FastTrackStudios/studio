//! The DMX frames a session's lighting items play, every frame of the song
//! worked out by the engine's live evaluator (`ItemLights`), written as a
//! frames file the 3D viewer plays (`visualizer-3d --frames`): zlib of raw
//! frames, 512 bytes a universe, at 40 a second from the audio's start.
//!
//! ```sh
//! cargo run -p show-import --example show_frames -- \
//!     features/lighting/shared/lighting-data/data jt-recital/out-of-the-black room138-cbu out-of-the-black.frames.zz
//! ```
//!
//! The same files as `import_old_song`; the frames are of the imported
//! project, so they are what the session plays.

#![allow(clippy::print_stdout, reason = "a command-line tool; prints what it wrote")]

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::sync::Arc;

use show_cook::live_items::{ItemLights, PlayingItems};

const HZ: u32 = 40;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let (Some(data), Some(song), Some(venue), Some(out)) = (args.get(1), args.get(2), args.get(3), args.get(4)) else {
        return Err("usage: show_frames <lighting data dir> <set>/<song> <venue> <out.frames.zz>".into());
    };
    let data = Path::new(data);
    let songs = data.join("songs");
    let plain = songs.join(format!("{song}.json"));
    let text = if plain.is_file() {
        std::fs::read_to_string(&plain)?
    } else {
        let mut text = String::new();
        flate2::read::ZlibDecoder::new(std::fs::read(songs.join(format!("{song}.json.zz")))?.as_slice()).read_to_string(&mut text)?;
        text
    };
    let plan: show_import::AudioPlan = serde_json::from_str(&std::fs::read_to_string(songs.join(format!("{song}.audio.json")))?)?;
    let set = song.split('/').next().unwrap_or_default();
    let library = std::fs::read_to_string(data.join("library").join(format!("{set}.json"))).ok();
    let mut fixtures = light_fixture::Library::load_dir(data.join("fixtures"));
    fixtures.load_aliases(data.join("gdtf/aliases.json"));
    let imported = show_import::import(&show_import::Sources {
        song: &text,
        plan: &plan,
        set_library: library.as_deref(),
        venue: &data.join("venues").join(venue),
        profile: &data.join("profiles/ignition.ig-profile"),
        fixtures: &fixtures,
    })?;
    let stage = Arc::new(imported.stage.clone());
    let universes = stage.table.universes();
    let lists = show_cook::items::Lists::default();
    let items = imported.project.items.all().to_vec();
    let mut lights = ItemLights::build(&PlayingItems {
        stage,
        lists: &lists,
        items: &items,
        tempo: &imported.tempo,
        rate: time::SampleRate::constant(48_000),
        hz: HZ,
        hand: None,
    });
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a song's frames")]
    let frames = (plan.seconds * f64::from(HZ)).ceil() as u64;
    let mut raw = Vec::with_capacity(usize::try_from(frames).unwrap_or(0) * 512 * universes.len());
    for k in 0..frames {
        #[expect(clippy::cast_precision_loss, reason = "a frame count")]
        let at = time::Seconds(imported.audio_start + k as f64 / f64::from(HZ));
        let frame = lights.evaluate_at(k, at, 0.0);
        for universe in &universes {
            raw.extend_from_slice(frame.universe(*universe).map_or(&[0; 512][..], |u| &u[..]));
        }
    }
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    packed.write_all(&raw)?;
    std::fs::write(out, packed.finish()?)?;
    println!(
        "{frames} frames of universes {universes:?} at {HZ} Hz from the audio's start ({:.3} s into the project): {out}",
        imported.audio_start
    );
    Ok(())
}
