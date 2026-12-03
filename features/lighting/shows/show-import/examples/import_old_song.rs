//! Import one of old Studio's light shows as a Studio session.
//!
//! ```sh
//! cargo run -p show-import --example import_old_song -- \
//!     <lighting data dir> <set>/<song> <venue> <out.session> [lead frames]
//! # Out of the Black, from this repository's copy of old Studio's data:
//! cargo run -p show-import --example import_old_song -- \
//!     features/lighting/shared/lighting-data/data jt-recital/out-of-the-black room138-cbu out-of-the-black.session
//! ```
//!
//! Reads `songs/<set>/<song>.json` (or `.json.zz`), its audio plan
//! `songs/<set>/<song>.audio.json` (warp markers only), `library/<set>.json`,
//! `venues/<venue>`, `profiles/ignition.ig-profile` and `fixtures/`, writes
//! the session text, and prints what came across and what didn't.

#![allow(clippy::print_stdout, reason = "a command-line tool; prints what it imported")]

use std::io::Read as _;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let (Some(data), Some(song), Some(venue), Some(out)) = (args.get(1), args.get(2), args.get(3), args.get(4)) else {
        return Err("usage: import_old_song <lighting data dir> <set>/<song> <venue> <out.session> [lead frames]".into());
    };
    let lead: u32 = args.get(5).map_or(Ok(115), |l| l.parse())?;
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
        lead_frames: lead,
    })?;
    std::fs::write(out, session_text::to_text(&imported.project))?;
    println!("{:#?}", imported.translation.counts);
    for n in &imported.translation.not_carried {
        println!("not carried: {}: {}", n.what, n.why);
    }
    println!("wrote {out}");
    Ok(())
}
