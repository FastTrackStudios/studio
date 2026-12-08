//! Step 2's "done when": a real REAPER project plays, and nulls against the
//! old engine's render.
//!
//! Three reference sets, each of the seven sessions in `reference/6985ad98f/`
//! (R1 of PARITY.md's G2), each compared in its own table:
//!
//! - **as opened**: the old engine's `MIX_RENDER` of each song as it opens
//!   one, with its guide and template added (see [`AS_OPENED`]);
//! - **plain**: the same songs rendered with everything that isn't in the
//!   file turned off (`FTS_SESSION_PREPARE=0`: no template, no chart, no
//!   guide; see `reference/6985ad98f/README.md`), so what's compared is
//!   the file alone;
//! - **prepared**: the songs as the old engine opens them, its guide muted
//!   (`TRACK_SET` on the Guide folder and each of its tracks) and staged
//!   without the chart (no `.kf`), against the new engine opening each
//!   file and preparing it with the golden template ([`Engine::prepare`]):
//!   what the template and its application make of a song, the guide and
//!   the chart aside (see `reference/6985ad98f/README.md`, "The prepared
//!   set").
//!
//! For each session it opens the staged copy the old engine opened (with
//! its generated media), renders the whole song offline at 48 kHz, and
//! compares: the length in frames, and the peak of the difference in dBFS,
//! where a frame one side lacks counts as silence on that side.
//!
//! **The bound, −90 dBFS:** both sides are 32-bit float. The same sums in
//! another order differ by a few units in the last place of each sample,
//! about −120 to −140 dBFS for these levels; −90 leaves room for a
//! resampler or a fade curve computed in another precision, and is still
//! 60 dB under anything audible in a mix. A session that nulls exactly
//! should tighten it.
//!
//! **Honest results:** each set has an explicit list of the sessions
//! expected to fail, each with its reason. The test fails if a session not
//! on its list fails, or if a session on its list passes (then the list
//! must be shortened). Every row prints its true numbers either way, and
//! its result says which of the four cases it is.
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

/// One reference set: where its renders and staged sessions are, and which
/// of its sessions are expected to fail, and why.
struct Set {
    name: &'static str,
    /// Under [`REFERENCE`]: `<folder>renders/<session>.wav` and
    /// `<folder>work/renders/<session>/<session>.RPP`.
    folder: &'static str,
    /// Whether the new engine prepares each song after opening it.
    prepare: bool,
    /// With `prepare`: whether the guide it adds is muted (the prepared set's
    /// old renders had the Guide folder muted; the as-opened ones heard it).
    guide_muted: bool,
    /// With `prepare`: whether its guide reproduces old Studio's early MIDI
    /// placement (a fault; see [`AS_OPENED_OLD_PLACEMENT`]). Only that set's.
    old_placement: bool,
    /// What a session that nulls is called in this set's table.
    pass: &'static str,
    expected_to_fail: &'static [(&'static str, &'static str)],
}

/// The old engine's renders of each song as it opens one. It rebuilds the
/// song from its template (`engine_core::prepare`, logged as "arranged into
/// groups … buses=[MIX BUS, INST BUS, …, CLICK + GUIDE BUS]"), with a
/// `Guide` folder at −6 dB holding its guide click, count-in and spoken
/// section cues (`FTS Guide`, synthesized samples), and mutes a track it
/// recognises as the click. The new engine prepares each song with its
/// golden template and its guide heard, every guide sound on its own frame:
/// nothing of the old engine's faults reproduced, so this table is the true
/// distance between the two, and only a session that nulls here passes.
/// [`AS_OPENED_OLD_PLACEMENT`] is the same with old Studio's early MIDI
/// placement reproduced, to show what remains besides it.
///
/// The stems' part was checked by fitting each old render onto the
/// session's own media files by least squares (per channel; 10 ms windows):
/// where a file is at unity and the rest of the residual sits at the floor,
/// the new engine's sound for it is the old one's, and only the old
/// engine's additions differ.
const AS_OPENED: Set = Set {
    name: "as opened (the old engine's guide and template added)",
    folder: "",
    prepare: true,
    guide_muted: false,
    old_placement: false,
    pass: "pass",
    expected_to_fail: &[
        (
            "arrangements",
            "old Studio played 16 of its clicks and 7 of its counts a frame early (see AS_OPENED_OLD_PLACEMENT), the worst at \
             14.0 s (bar 8's accent and a count's 1); and with that reproduced, something small left at 14.0 s (-40.9 dBFS after \
             a one-sample shift), not yet known",
        ),
        (
            "chart-repeats",
            "its chart laid over it on prepare as old Studio laid it (VS 0-12 s with its repeat, CH 12-16, =END at 20 s, so \
             both 960,000 frames) and its guide over the song as old Studio's song builder read it (to =END, the 16-20 s \
             ring-out counted into and counted out); expected to differ only where old Studio played the guide's sounds a \
             frame early (120 bpm in 4/4, as arrangements': see AS_OPENED_OLD_PLACEMENT)",
        ),
        (
            "drum-kit",
            "as prepared (-37.1 dBFS on the first kick only: at the old render's start its kick Room reverb was still ramping from its saved state's Mix 50% to the template's 100%, so the dry kick leaked through it for about 20 ms'); and the guide's clicks and counts old Studio played a frame early (120 bpm \
             in 4/4, as arrangements')",
        ),
        (
            "markers-only",
            "nulls only with old Studio's early MIDI placement reproduced: its six clicks at 0.667, 1.333, 4.667, 8.667, 9.333 \
             and 11.333 s old Studio played a frame early (-29.7 dBFS); nothing else differs",
        ),
        (
            "multitrack-click",
            "as arrangements (the same song, sections and render): the guide's sounds old Studio played a frame early, and the \
             residual at 14.0 s with that reproduced",
        ),
        (
            "same-name",
            "old Studio played 7 of its clicks and the counts' 3 and 4 (7.0, 7.5 s) a frame early; and with that reproduced, \
             something small left at 7.0 s (-52.0 dBFS after a one-sample shift), not yet known",
        ),
        (
            "Waltz",
            "as prepared: the old render's delay compensation primed at 0 learned the pitch returns' 2048 frames a block late, so \
             from 0.085 s everything it played, its guide's clicks included, is 2048 frames late against ours (a fault not \
             reproduced), and its Verb Long return is 1.2 dB louder with a longer tail; the clicks now make the lateness the \
             loudest difference (-5.06 dBFS); and its clicks and count old Studio played a frame early",
        ),
    ],
};

/// The as-opened set again, with one known fault of the old engine
/// reproduced so the table shows what remains besides it: old Studio's
/// renderer placed a MIDI event at the floor of `(time − block start) × rate`
/// (`daw-standalone/src/audio_engine/render/midi.rs:50` at `6985ad98f`),
/// rendering 48 kHz in 1,024-frame blocks, its times worked out through its
/// generator's arithmetic, the project's one tempo and its renderer's tempo
/// map (`snapshot.rs:681`, `:510`). Float error in the time and in the
/// block's start (`n × 1024 / 48000`) left some a hair under their frame, so
/// floor played them a frame early: a fault, not a rule (a sound belongs on
/// its own frame, where the new engine puts it). Here the guide is prepared
/// with `guide::Options::old_placement` (those notes on the early channel,
/// their sound begun a frame before); every project's guide places every
/// sound on its own frame. A session that nulls here "matches with the old
/// placement reproduced"; it passes only in [`AS_OPENED`].
const AS_OPENED_OLD_PLACEMENT: Set = Set {
    name: "as opened, old Studio's early MIDI placement reproduced",
    folder: "",
    prepare: true,
    guide_muted: false,
    old_placement: true,
    pass: "matches with the old placement reproduced",
    expected_to_fail: &[
        (
            "drum-kit",
            "as prepared (-37.1 dBFS on the first kick only: at the old render's start its kick Room reverb was still ramping from its saved state's Mix 50% to the template's 100%, so the dry kick leaked through it for about 20 ms)",
        ),
        (
            "Waltz",
            "as prepared: the old render's late delay compensation (everything from 0.085 s 2048 frames late, its clicks included), \
             a fault not reproduced; and its Verb Long return 1.2 dB louder with a longer tail, in the old plug-in's layer",
        ),
    ],
};

/// The old engine's renders of each file alone (`FTS_SESSION_PREPARE=0`):
/// no template, chart or guide, nothing muted, every track at the file's
/// level with no effects, as its `SESSION_TRACKS` showed for each.
const PLAIN: Set = Set {
    name: "plain (FTS_SESSION_PREPARE=0: the file alone)",
    folder: "plain/",
    prepare: false,
    guide_muted: false,
    old_placement: false,
    pass: "pass",
    // markers-only passes since the song ends at its last region
    // (`render::song_end`): 12 s of silence, as the old render to "Bridge
    // end" was.
    expected_to_fail: &[],
};

/// The old engine's renders of each song prepared (its template applied:
/// folders and buses, chains, levels found by listening, the kit's and
/// vocals' returns), its guide muted and its chart left out, against the
/// new engine's `open` then `prepare`.
const PREPARED: Set = Set {
    name: "prepared (the old engine's template, its guide muted, no chart; the new engine with --prepare)",
    folder: "prepared/",
    prepare: true,
    guide_muted: true,
    old_placement: false,
    pass: "pass",
    expected_to_fail: &[
        (
            "chart-repeats",
            "the old render is 60 s, not 16: staged without its .kf (no chart, so no sections), old Studio's MIX_RENDER \
             rendered to the last item's end, and its muted guide's items ran on to 60 s; the new engine finds no chart \
             beside it either, so no sections, no guide and no =END, and renders to its last item, the file's 16 s, which \
             is the song (-198.7 dBFS over the 16 s both have)",
        ),
        (
            "drum-kit",
            "-37.1 dBFS, on the first kick only, and not its gates: the kick's Room return (FTS Reverb, Room, Mix 100%, its fader \
             -23 dB). Muted on both sides, the first 2,000 frames agree to -77.5 dBFS. At the old render's start its Room still \
             held its saved state's Mix 50% and was ramping to 100% (the reverb chain's 5 ms mix smoother): the dry kick leaked \
             through it at -12.5 dB before the fader (0.24), halving about every 190 frames, gone by about 1,000 (20 ms); so the \
             old Room reads +10.7 dB in its first 2 ms and 3.5 to 4.6 dB under ours at 8 to 12 ms, about 0.15 dB of the whole \
             kick. Ours is the template's 100% from its first frame. Every later hit, the snare's Plate tails included, agrees \
             to about -48 dBFS now that a synced reverb follows the tempo",
        ),
        (
            "Waltz",
            "-12.0 dBFS: the old render's start: it primed its delay compensation at 0 (its answer's latency: 0), learned the pitch returns' 2048 frames a block late, and moved its lines then: a hole from frame 2176 to 4096 (0.045 to 0.085 s), the song 2048 frames late after it, never lined up. Ours is lined up from the start. Moved 2048 frames to meet it, from 0.1 s: -29.1 dBFS, the dry sound and the Slap, Verb Short and Oct- returns each within 0.5 dB of the old in a least-squares fit. The Verb Long return differs: isolated exactly (the old engine rendered again with it muted, its full render byte-identical to the reference), the old one is 1.2 dB louder from 1 s on (-42.0 against -43.2 dB), correlates 0.91 with ours (Verb Short 0.995), its sides at -0.09 where ours are at +0.12: as if its Concert Hall rang about 5.5 s where the template sets 3.5 s (ours measures 3.46 s). Its settings, its send and the reverb's code are the same (old Studio's hall and FDN code renders here byte for byte as ours), so the longer tail is in the old plug-in's layer, not found. (An earlier fit read it as inverted and 2.8 dB louder: on a sung tone the fit took up other returns' differences.)",
        ),
    ],
};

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
fn render(rpp: &Path, set: &Set, keep: &Path) -> (Vec<f32>, Vec<String>) {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .expect("an offline engine");
    let mut not_carried: Vec<String> = engine
        .open(rpp)
        .unwrap_or_else(|why| panic!("{}: {why}", rpp.display()))
        .not_carried()
        .iter()
        .map(ToString::to_string)
        .collect();
    if set.prepare {
        let guide = guide::Options {
            old_placement: set.old_placement.then_some(guide::OldPlacement::REFERENCES),
            ..guide::Options::default()
        };
        // The chart beside the staged session, as old Studio's prepare
        // found it: the prepared set was staged without it.
        let options = studio_engine::PrepareOptions {
            chart: studio_engine::ChartSource::Beside(rpp.to_path_buf()),
            guide,
        };
        let prepared = engine
            .prepare_with(options)
            .unwrap_or_else(|why| panic!("{}: preparing: {why}", rpp.display()));
        not_carried.extend(
            prepared
                .notes
                .into_iter()
                .filter(|note| note.contains("not carried") || note.contains("unavailable")),
        );
        engine
            .mute_guide(set.guide_muted)
            .unwrap_or_else(|why| panic!("{}: muting the guide: {why}", rpp.display()));
    }
    let (wav, _) = engine.render_song_wav().expect("the song renders");
    std::fs::write(keep, &wav).expect("our own folder");
    (samples(std::io::Cursor::new(wav)), not_carried)
}

/// What a row's result is, from whether it passes and whether it is
/// listed; `Err` for the two that make the test fail.
fn verdict(passes: bool, listed: bool, pass: &'static str) -> Result<&'static str, &'static str> {
    match (passes, listed) {
        (true, false) => Ok(pass),
        (false, true) => Ok("fail (expected)"),
        (false, false) => Err("FAIL (not listed)"),
        (true, true) => Err("PASS (listed: take it off the list)"),
    }
}

/// Render every session against `set`, print its table, and return what
/// is wrong with it.
fn compare(set: &Set, kept: &Path) -> Vec<String> {
    let folder = kept.join(set.folder);
    std::fs::create_dir_all(&folder).expect("our own folder");
    let mut rows = Vec::new();
    let mut opened = Vec::new();
    for session in SESSIONS {
        let base = format!("{REFERENCE}/{}", set.folder);
        let rpp = PathBuf::from(format!("{base}work/renders/{session}/{session}.RPP"));
        let old_wav = std::fs::File::open(format!("{base}renders/{session}.wav")).expect("the reference render");
        let old = samples(std::io::BufReader::new(old_wav));
        let keep = folder.join(format!("{session}.wav"));
        let (new, not_carried) = render(&rpp, set, &keep);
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

    println!("\n### {} — reference {REFERENCE}/{}renders", set.name, set.folder);
    println!("\n| session | frames new | frames old | peak new dBFS | peak old dBFS | difference peak dBFS | result | why |");
    println!("|---|---|---|---|---|---|---|---|");
    let mut wrong = Vec::new();
    for row in &rows {
        let listed = set
            .expected_to_fail
            .iter()
            .find(|(session, _)| *session == row.session)
            .map(|(_, why)| *why);
        let result = verdict(row.passes(), listed.is_some(), set.pass);
        if let Err(what) = result {
            wrong.push(format!("{}: {}: {what}", set.name, row.session));
        }
        println!(
            "| {} | {} | {} | {:.2} | {:.2} | {:.2} | {} | {} |",
            row.session,
            row.new_frames,
            row.old_frames,
            dbfs(row.new_peak),
            dbfs(row.old_peak),
            dbfs(row.difference),
            result.unwrap_or_else(|what| what),
            listed.unwrap_or("")
        );
    }
    let passing = rows.iter().filter(|row| row.passes()).count();
    println!(
        "\n{passing} of {} null (difference ≤ {BOUND_DBFS} dBFS, same length); {} expected to fail; {} wrong.",
        rows.len(),
        set.expected_to_fail.len(),
        wrong.len()
    );
    println!("The new renders are in {}.", folder.display());
    println!("\nWhat opening each session didn't carry:");
    for (session, not_carried) in &opened {
        println!(
            "- {session}: {}",
            if not_carried.is_empty() {
                "nothing".into()
            } else {
                not_carried.join("; ")
            }
        );
    }
    wrong
}

#[test]
fn a_rows_result_fails_the_test_only_when_it_contradicts_its_list() {
    assert_eq!(verdict(true, false, "pass"), Ok("pass"));
    assert_eq!(
        verdict(true, false, AS_OPENED_OLD_PLACEMENT.pass),
        Ok("matches with the old placement reproduced")
    );
    assert_eq!(verdict(false, true, "pass"), Ok("fail (expected)"));
    assert!(verdict(false, false, "pass").is_err(), "a failure nobody listed");
    assert!(verdict(true, true, "pass").is_err(), "a listed session that passes now");
}

#[test]
fn every_expected_failure_names_a_session_once() {
    for set in [&AS_OPENED, &AS_OPENED_OLD_PLACEMENT, &PLAIN, &PREPARED] {
        for (n, (session, why)) in set.expected_to_fail.iter().enumerate() {
            assert!(SESSIONS.contains(session), "{}: {session} is not a session", set.name);
            assert!(!why.is_empty(), "{}: {session} needs its reason", set.name);
            assert!(
                set.expected_to_fail[..n].iter().all(|(earlier, _)| earlier != session),
                "{}: {session} is listed twice",
                set.name
            );
        }
    }
}

#[test]
#[ignore = "needs the reference renders on this machine"]
fn every_reference_session_nulls_against_the_old_engine() {
    let kept = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reference");
    let mut wrong = compare(&AS_OPENED, &kept);
    wrong.extend(compare(&AS_OPENED_OLD_PLACEMENT, &kept));
    wrong.extend(compare(&PLAIN, &kept));
    wrong.extend(compare(&PREPARED, &kept));
    assert!(wrong.is_empty(), "{wrong:#?}");
}
