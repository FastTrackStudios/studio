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
    /// A diagnostic: each send into a bus folded back into the parent send
    /// it replaced (see [`PREPARED_FOLDED`]).
    fold_buses: bool,
    expected_to_fail: &'static [(&'static str, &'static str)],
}

/// The old engine's renders of each song as it opens one. It rebuilds the
/// song from its template (`engine_core::prepare`, logged as "arranged into
/// groups … buses=[MIX BUS, INST BUS, …, CLICK + GUIDE BUS]"), with a
/// `Guide` folder at −6 dB holding its guide click, count-in and spoken
/// section cues (`FTS Guide`, synthesized samples), and mutes a track it
/// recognises as the click. The new engine has no guide, template or buses,
/// so "the guide" below means: needs the guide (step 3's click and chart)
/// and the template.
///
/// The stems' part was checked by fitting each old render onto the
/// session's own media files by least squares (per channel; 10 ms windows):
/// where a file is at unity and the rest of the residual sits at the floor,
/// the new engine's sound for it is the old one's, and only the old
/// engine's additions differ.
const AS_OPENED: Set = Set {
    name: "as opened (the old engine's guide and template added)",
    folder: "",
    prepare: false,
    fold_buses: false,
    expected_to_fail: &[
        (
            "arrangements",
            "the guide (as in multitrack-click: the same audio, and the same render; the \"Big Chorus\" arrangement only relabels \
             sections, so its render, arrangements-big-chorus.wav, is the same bytes too); and the old engine muted the file's own \
             Click track, which plays here",
        ),
        (
            "chart-repeats",
            "the guide only: the bass fits the old render at gain 1.00000, residual -143.5 dBFS away from guide hits; and the old \
             song is 20 s, not 16: its song end counted the items it added for the chart's guide, not only the file's",
        ),
        (
            "drum-kit",
            "the guide, and the template's drum buses with their effects; and the two Trig tracks (MAINSEND 0) play here; \
             needs routing (step 4), the effects (steps 4-5) and the guide",
        ),
        (
            "markers-only",
            "the guide only: the old render is its guide alone to \"Bridge end\" (MIX_RENDER was given `to`); the length agrees \
             now that the song ends at its last region (render::song_end); needs the guide",
        ),
        (
            "multitrack-click",
            "the guide, and the file's own Click track, which the old engine muted and plays here; bass and keys fit the old \
             render at gain 1.0000 and 0.9999",
        ),
        (
            "same-name",
            "the guide; and the old engine played \"Bass DI\" (Media/bass.wav) 4.00 dB down (fit 0.63097), \"Bass Amp\" at unity: \
             its template's level, not the file's (no VOLPAN); residual -126 dBFS away from guide hits",
        ),
        (
            "Waltz",
            "the guide; and the old render isn't a mix of the two files at any gains (residual -12.5 dBFS throughout; vox \
             weighted -8.9 dB left, +2.2 dB right): its template processes and pans Piano and Vox; needs that template",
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
    fold_buses: false,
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
    fold_buses: false,
    expected_to_fail: &[
        ("arrangements", "silent: every prepared track reaches the master through its group folder's send to its bus (MIX BUS/INST BUS/...), and the graph doesn't play sends yet (project-graph: \"routing's sends aren't played\"); the template's part is in the diagnostic table below"),
        (
            "chart-repeats",
            "silent: every prepared track reaches the master through its group folder's send to its bus (MIX BUS/INST BUS/...), and the graph doesn't play sends yet (project-graph: \"routing's sends aren't played\"); the template's part is in the diagnostic table below; and the old render is 60 s, not 16: MIX_RENDER renders to the last item's end, and the muted guide's items run on",
        ),
        ("drum-kit", "silent: every prepared track reaches the master through its group folder's send to its bus (MIX BUS/INST BUS/...), and the graph doesn't play sends yet (project-graph: \"routing's sends aren't played\"); the template's part is in the diagnostic table below"),
        ("multitrack-click", "silent: every prepared track reaches the master through its group folder's send to its bus (MIX BUS/INST BUS/...), and the graph doesn't play sends yet (project-graph: \"routing's sends aren't played\"); the template's part is in the diagnostic table below"),
        ("same-name", "silent: every prepared track reaches the master through its group folder's send to its bus (MIX BUS/INST BUS/...), and the graph doesn't play sends yet (project-graph: \"routing's sends aren't played\"); the template's part is in the diagnostic table below"),
        ("Waltz", "silent: every prepared track reaches the master through its group folder's send to its bus (MIX BUS/INST BUS/...), and the graph doesn't play sends yet (project-graph: \"routing's sends aren't played\"); the template's part is in the diagnostic table below"),
    ],
};

/// A diagnostic beside [`PREPARED`], not a set of its own: the same
/// renders, the new engine's prepared project with each send into a bus
/// (a post-fader send at unity from a track whose parent send it replaced)
/// folded back into that parent send. The graph doesn't play sends yet
/// (`project-graph`: "routing's sends aren't played"), so without this
/// every prepared song is silent; and with the buses' chains bypassed and
/// their faders at 0 dB, the bus tree passes its sum through unchanged, so
/// folding them changes nothing else. What's left is the template's own:
/// its levels, mutes, returns and effects.
const PREPARED_FOLDED: Set = Set {
    name: "prepared, buses folded into parent sends (diagnostic: the graph doesn't play sends yet)",
    folder: "prepared/",
    prepare: true,
    fold_buses: true,
    expected_to_fail: &[
        ("arrangements", "a 37-sample delay: the bypassed FTS EQ, Comp and Saturate slots keep their latency in the new graph (effect-slot: \"bypassing never moves the rest of the graph\") and the render doesn't compensate it, where the old engine's bypassed slots added none; with it taken out, the difference is -186.6 dBFS (the click muted, the buses at unity)"),
        ("chart-repeats", "a 37-sample delay: the bypassed FTS EQ, Comp and Saturate slots keep their latency in the new graph (effect-slot: \"bypassing never moves the rest of the graph\") and the render doesn't compensate it, where the old engine's bypassed slots added none (-198.7 dBFS with it taken out); and the old render is 60 s: the muted guide's items run on"),
        (
            "drum-kit",
            "a 37-sample delay: the bypassed FTS EQ, Comp and Saturate slots keep their latency in the new graph (effect-slot: \"bypassing never moves the rest of the graph\") and the render doesn't compensate it, where the old engine's bypassed slots added none; and, with it taken out, -2.1 dBFS at 3 ms: the golden kit's Sub and Fund, the pieces' verb returns (Kick Room at -23 dB, Snare Plate at -20) and the triggers' keys into the gates' sidechains are all sends, not played; and the rewrite's gate has no key input (it gates the kick and snare on themselves at the old thresholds, -25.9 and -24.9 dB) nor attack, hold or release. The item gains and the kit's fader are the old engine's (to the last digit, and 8 parts in 10^9)",
        ),
        ("multitrack-click", "a 37-sample delay: the bypassed FTS EQ, Comp and Saturate slots keep their latency in the new graph (effect-slot: \"bypassing never moves the rest of the graph\") and the render doesn't compensate it, where the old engine's bypassed slots added none; with it taken out, the difference is -186.6 dBFS"),
        ("same-name", "a 37-sample delay: the bypassed FTS EQ, Comp and Saturate slots keep their latency in the new graph (effect-slot: \"bypassing never moves the rest of the graph\") and the render doesn't compensate it, where the old engine's bypassed slots added none; with it taken out, -198.7 dBFS: the Bass DI's gain staging is the old engine's to the last digit"),
        (
            "Waltz",
            "a 37-sample delay: the bypassed FTS EQ, Comp and Saturate slots keep their latency in the new graph (effect-slot: \"bypassing never moves the rest of the graph\") and the render doesn't compensate it, where the old engine's bypassed slots added none; and, with it taken out, -8.0 dBFS: the vocal returns playing in the old render (Slap -6.7 dB, Verb Short -16.5, Long -28.6, Oct- -29.4) are fed by sends from Vox, not played; behind that, the returns' effects' sound (the effects' to match) and the Wide's unison (muted in the old render, unavailable here)",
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
/// Each send into a bus folded back into the parent send it replaced.
fn fold_buses(engine: &studio_engine::Engine) {
    use project::{Project, ProjectAction};
    use routing::{RoutingAction, Tap};
    let state = engine.project.state();
    let golden = golden_template::golden();
    let is_bus = |id| {
        state.tracks.get(id).is_some_and(|track| golden.buses.iter().any(|bus| bus.name == track.name || bus.aliases.contains(&track.name)))
    };
    let mut actions = Vec::new();
    for send in state.routing.sends() {
        let Some(to) = send.to_track_id() else { continue };
        if is_bus(to) && send.tap == Tap::PostFader && send.gain == 1.0 && !state.routing.parent_send(send.from) {
            actions.push(ProjectAction::Routing(RoutingAction::RemoveSend { id: send.id }));
            actions.push(ProjectAction::Routing(RoutingAction::SetParentSend { track: send.from, on: true }));
        }
    }
    engine.project.execute_all(actions).expect("its own sends");
}

fn render(rpp: &Path, prepare: bool, fold: bool, keep: &Path) -> (Vec<f32>, Vec<String>) {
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
    if prepare {
        let prepared = engine.prepare().unwrap_or_else(|why| panic!("{}: preparing: {why}", rpp.display()));
        not_carried.extend(prepared.notes.into_iter().filter(|note| note.contains("not carried") || note.contains("unavailable")));
    }
    if fold {
        fold_buses(&engine);
    }
    let (wav, _) = engine.render_song_wav().expect("the song renders");
    std::fs::write(keep, &wav).expect("our own folder");
    (
        samples(std::io::Cursor::new(wav)),
        not_carried,
    )
}

/// What a row's result is, from whether it passes and whether it is
/// listed; `Err` for the two that make the test fail.
fn verdict(passes: bool, listed: bool) -> Result<&'static str, &'static str> {
    match (passes, listed) {
        (true, false) => Ok("pass"),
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
        let keep = folder.join(format!("{session}{}.wav", if set.fold_buses { ".folded" } else { "" }));
        let (new, not_carried) = render(&rpp, set.prepare, set.fold_buses, &keep);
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
        let result = verdict(row.passes(), listed.is_some());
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
    assert_eq!(verdict(true, false), Ok("pass"));
    assert_eq!(verdict(false, true), Ok("fail (expected)"));
    assert!(verdict(false, false).is_err(), "a failure nobody listed");
    assert!(verdict(true, true).is_err(), "a listed session that passes now");
}

#[test]
fn every_expected_failure_names_a_session_once() {
    for set in [&AS_OPENED, &PLAIN, &PREPARED, &PREPARED_FOLDED] {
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
    wrong.extend(compare(&PLAIN, &kept));
    wrong.extend(compare(&PREPARED, &kept));
    wrong.extend(compare(&PREPARED_FOLDED, &kept));
    assert!(wrong.is_empty(), "{wrong:#?}");
}
