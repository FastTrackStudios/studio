//! Step 2's "done when": a real REAPER project plays, and nulls against the
//! old engine's render.
//!
//! For each of the seven reference sessions (`reference/6985ad98f/`, R1 of
//! PARITY.md's G2), it opens the session as the old engine opened it (the
//! staged copy, with its generated media), renders the whole song offline
//! at 48 kHz, and compares with the old engine's `MIX_RENDER` of it: the
//! length in frames, and the peak of the difference in dBFS, where a frame
//! one side lacks counts as silence on that side. One table row per
//! session, then what each opening didn't carry.
//!
//! **The bound, −90 dBFS:** both sides are 32-bit float. The same sums in
//! another order differ by a few units in the last place of each sample,
//! about −120 to −140 dBFS for these levels; −90 leaves room for a
//! resampler or a fade curve computed in another precision, and is still
//! 60 dB under anything audible in a mix. A session that nulls exactly
//! should tighten it.
//!
//! Every session must either pass, or be in [`NOT_YET`] with why it can't
//! yet: a declared session that starts passing fails too, so the list is
//! kept true. The numbers printed are the true ones either way.
//!
//! Each new render is kept in the test's own `target/tmp/reference/`.
//!
//! Ignored by default: the renders and staged sessions are on thebattleship
//! only. `just reference` runs it.

use std::path::{Path, PathBuf};

use studio_engine::{Config, Output};
use time::SampleRate;

/// Where the old engine's references and staged sessions are (read only).
const REFERENCE: &str = "/run/media/Development/studio/reference/6985ad98f";
const RATE: u32 = 48_000;
/// A session passes when the peak of the difference is at or under this.
const BOUND_DBFS: f64 = -90.0;

const SESSIONS: [&str; 7] = [
    "arrangements",
    "chart-repeats",
    "drum-kit",
    "markers-only",
    "multitrack-click",
    "same-name",
    "Waltz",
];

/// What the old engine adds to every song it opens: it rebuilds the song
/// from its template (`engine_core::prepare`, logged as "arranged into
/// groups … buses=[MIX BUS, INST BUS, …, CLICK + GUIDE BUS]"), with a
/// `Guide` folder at −6 dB holding its guide click, count-in and spoken
/// section cues (`FTS Guide`, synthesized samples), and mutes a track it
/// recognises as the click. The new engine has no guide, template or buses,
/// so "the guide" below means: needs the guide (step 3's click and chart)
/// and the template, or a reference rendered without them.

/// The sessions that can't pass yet, and why. The stems' part was checked
/// by fitting each old render onto the session's own media files by least
/// squares (per channel; 10 ms windows): where a file is at unity and the
/// rest of the residual sits at the floor, the new engine's sound for it is
/// the old one's, and only the old engine's additions differ.
const NOT_YET: [(&str, &str); 7] = [
    (
        "arrangements",
        "the guide (as in multitrack-click: same file, same render); and the old engine muted the file's own Click track, which plays here",
    ),
    (
        "chart-repeats",
        "the guide only: the bass fits the old render at gain 1.00000, residual -143.5 dBFS away from guide hits; and the old song \
         is 20 s, not 16: its song end counted the items it added for the chart's guide, not only the file's",
    ),
    (
        "drum-kit",
        "the guide, and the template's drum buses with their effects; and the two Trig tracks (MAINSEND 0) play here; \
         needs routing (step 4), the effects (steps 4-5) and the guide",
    ),
    (
        "markers-only",
        "no items, so the new song is 0 frames; the old render is its guide alone to \"Bridge end\" (MIX_RENDER was given `to`); \
         needs the guide and markers",
    ),
    (
        "multitrack-click",
        "the guide, and the file's own Click track, which the old engine muted and plays here; bass and keys fit the old render at \
         gain 1.0000 and 0.9999",
    ),
    (
        "same-name",
        "the guide; and the old engine played \"Bass DI\" (Media/bass.wav) 4.00 dB down (fit 0.63097), \"Bass Amp\" at unity: its \
         template's level, not the file's (no VOLPAN); residual -126 dBFS away from guide hits",
    ),
    (
        "Waltz",
        "the guide; and the old render isn't a mix of the two files at any gains (residual -12.5 dBFS throughout; vox weighted \
         -8.9 dB left, +2.2 dB right): its template processes and pans Piano and Vox; needs that template, or a reference without it",
    ),
];

/// One session's comparison.
struct Row {
    session: &'static str,
    new_frames: usize,
    old_frames: usize,
    new_peak: f64,
    old_peak: f64,
    difference: f64,
}

impl Row {
    fn passes(&self) -> bool {
        self.new_frames == self.old_frames && dbfs(self.difference) <= BOUND_DBFS
    }
}

fn dbfs(peak: f64) -> f64 {
    if peak > 0.0 { 20.0 * peak.log10() } else { f64::NEG_INFINITY }
}

/// A float WAV, interleaved stereo.
fn samples(wav: impl std::io::Read) -> Vec<f32> {
    let reader = hound::WavReader::new(wav).expect("a WAV file");
    assert_eq!((reader.spec().channels, reader.spec().sample_rate), (2, RATE), "stereo at 48 kHz");
    reader.into_samples::<f32>().map(|sample| sample.expect("a sample")).collect()
}

fn peak(samples: &[f32]) -> f64 {
    samples.iter().fold(0.0_f64, |peak, sample| peak.max(f64::from(sample.abs())))
}

/// The peak of `new − old`, a missing sample being silence.
fn difference(new: &[f32], old: &[f32]) -> f64 {
    let at = |side: &[f32], n: usize| f64::from(side.get(n).copied().unwrap_or(0.0));
    (0..new.len().max(old.len())).fold(0.0_f64, |peak, n| peak.max((at(new, n) - at(old, n)).abs()))
}

/// Open the staged session in a fresh offline engine and render the song;
/// the render is also kept in `keep`, to listen to or compare.
fn render(rpp: &Path, keep: &Path) -> (Vec<f32>, Vec<String>) {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .expect("an offline engine");
    let not_carried = engine.open(rpp).unwrap_or_else(|why| panic!("{}: {why}", rpp.display()));
    let (wav, _) = engine.render_song_wav().expect("the song renders");
    std::fs::write(keep, &wav).expect("our own folder");
    (samples(std::io::Cursor::new(wav)), not_carried.iter().map(ToString::to_string).collect())
}

#[test]
#[ignore = "needs the reference renders on this machine"]
fn every_reference_session_nulls_against_the_old_engine() {
    let mut rows = Vec::new();
    let mut opened = Vec::new();
    let kept = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reference");
    std::fs::create_dir_all(&kept).expect("our own folder");
    for session in SESSIONS {
        let rpp = PathBuf::from(format!("{REFERENCE}/work/renders/{session}/{session}.RPP"));
        let old_wav = std::fs::File::open(format!("{REFERENCE}/renders/{session}.wav")).expect("the reference render");
        let old = samples(std::io::BufReader::new(old_wav));
        let (new, not_carried) = render(&rpp, &kept.join(format!("{session}.wav")));
        rows.push(Row {
            session,
            new_frames: new.len() / 2,
            old_frames: old.len() / 2,
            new_peak: peak(&new),
            old_peak: peak(&old),
            difference: difference(&new, &old),
        });
        opened.push((session, not_carried));
    }

    println!("\n| session | frames new | frames old | peak new dBFS | peak old dBFS | difference peak dBFS | result | why |");
    println!("|---|---|---|---|---|---|---|---|");
    let mut wrong = Vec::new();
    for row in &rows {
        let declared = NOT_YET.iter().find(|(session, _)| *session == row.session).map(|(_, why)| *why);
        let result = if row.passes() { "pass" } else { "fail" };
        println!(
            "| {} | {} | {} | {:.2} | {:.2} | {:.2} | {result} | {} |",
            row.session,
            row.new_frames,
            row.old_frames,
            dbfs(row.new_peak),
            dbfs(row.old_peak),
            dbfs(row.difference),
            declared.unwrap_or("")
        );
        match (row.passes(), declared) {
            (true, Some(_)) => wrong.push(format!("{} passes now: take it out of NOT_YET", row.session)),
            (false, None) => wrong.push(format!("{} fails, and isn't declared", row.session)),
            (true, None) | (false, Some(_)) => {}
        }
    }
    println!("\nThe new renders are in {}.", kept.display());
    println!("\nWhat opening each session didn't carry:");
    for (session, not_carried) in &opened {
        println!("- {session}: {}", if not_carried.is_empty() { "nothing".into() } else { not_carried.join("; ") });
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
