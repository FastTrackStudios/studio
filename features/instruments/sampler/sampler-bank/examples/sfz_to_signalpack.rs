//! An SFZ instrument written as one `.signalpack`: its zones as the pack's
//! embedded spec (styx: its name and its zones, every other field the
//! engine's default, as a written spec says only what differs), its
//! samples packed, then played back once to be
//! sure it sounds.
//!
//! ```text
//! cargo run -p sampler-bank --example sfz_to_signalpack -- \
//!     <in.sfz> <samples root> <out.signalpack> [--ogg <quality>] [--name <name>] [--vendor <vendor>]
//! ```
//!
//! `--ogg 0.5` packs Ogg Vorbis at that quality (-0.2..=1.0), small enough
//! to ship; without it, lossless FLAC. Sample paths are the SFZ's, under
//! the samples root. Keyflow's piano is made this way from the Salamander
//! Grand (`sampler-pack-builder/salamander/`).

use std::path::{Path, PathBuf};

use sample_stream::cache::{PackCodec, PackSpecSource, create_signal_pack_with};
use sampler_dsp::spec::LibrarySpec;

const SR: u32 = 48_000;

fn main() -> eyre::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "sfz_to_signalpack <in.sfz> <samples root> <out.signalpack> [--ogg <quality>] [--name <name>] [--vendor <vendor>]";
    let [sfz, root, out, ..] = args.as_slice() else {
        eyre::bail!(usage)
    };
    let flag = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let codec = match flag("--ogg") {
        Some(quality) => PackCodec::OggVorbis { quality: quality.parse()? },
        None => PackCodec::FlacI24,
    };

    let mut spec = LibrarySpec::from_sfz(&std::fs::read_to_string(sfz)?)?;
    if let Some(name) = flag("--name") {
        spec.name = name;
    }
    if let Some(vendor) = flag("--vendor") {
        spec.vendor = vendor;
    }
    let root = Path::new(root);
    let mut samples: Vec<PathBuf> = spec.zones.iter().map(|zone| root.join(&zone.file)).collect();
    samples.sort();
    samples.dedup();
    if let Some(missing) = samples.iter().find(|path| !path.is_file()) {
        eyre::bail!("a zone's sample isn't there: {}", missing.display());
    }
    let styx = spec_styx(&spec);
    let out = Path::new(out);
    let stats = create_signal_pack_with(
        out,
        PackSpecSource::Text {
            text: &styx,
            format: "styx",
        },
        root,
        samples.iter().map(PathBuf::as_path),
        codec,
    )?;
    println!(
        "{} zones, {} samples -> {} ({:.1} MB) {stats:?}",
        spec.zones.len(),
        samples.len(),
        out.display(),
        std::fs::metadata(out)?.len() as f64 / 1e6
    );

    // Played back: middle C at a middle velocity, a tenth of a second.
    let mut bank = sampler_bank::SamplerBank::new(SR);
    bank.load_pack("check", out)?;
    // Decoded before it plays (an Ogg pack isn't streamed from disk).
    let loaded = bank.preload_instrument("check")?;
    println!("preloaded: {loaded:?}");
    bank.note_on("check", 60, 80);
    let mut block = vec![0.0f32; 4_800 * 2];
    bank.render(&mut block);
    let rms = (block.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / block.len() as f64).sqrt();
    println!("middle C plays: rms {rms:.4}");
    if rms < 1e-4 {
        eyre::bail!("the pack is silent at middle C");
    }
    Ok(())
}

/// The spec as styx: its name, vendor and zones (each zone's file, keys
/// and velocities), the rest left to the engine's defaults. A whole spec
/// written by `facet_styx` doesn't read back (its dynamics' controller).
fn spec_styx(spec: &LibrarySpec) -> String {
    let quote = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let zones: Vec<String> = spec
        .zones
        .iter()
        .map(|zone| {
            format!(
                "    {{file {}, key_min {}, key_max {}, root_key {}, vel_min {}, vel_max {}}}",
                quote(&zone.file),
                zone.key_min,
                zone.key_max,
                zone.root_key,
                zone.vel_min,
                zone.vel_max
            )
        })
        .collect();
    format!(
        "name {}\nvendor {}\n\nzones (\n{}\n)\n",
        quote(&spec.name),
        quote(&spec.vendor),
        zones.join("\n")
    )
}
