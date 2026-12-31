//! The guide, measured: generated for a song and rendered, its click lands
//! on the frames worked out by hand through a tempo and meter change
//! (120 bpm in 4/4, then 90 in 6/8), its count where old Studio's rule puts
//! it, its cues on their notes; and a prepared song with its guide muted
//! renders what it renders with no guide at all, sample for sample (what
//! the references' prepared set compares).

use super::studio_parts;
use super::template;
use std::path::Path;
use template::Prepares as _;

use crate::{Config, Engine, Output};
use audio_item::AudioItem;
use item::ItemId;
use marker::{MarkId, MarkerAction, Region};
use midi_conventions::{Cue, Role};
use mixer::{MixerAction, StripId};
use project::{Project as _, ProjectAction};
use tempo_map::{TempoAction, TempoPoint, TimeSignature};
use time::Seconds;
use track::{Track, TrackAction, TrackId};

const RATE: u32 = 48_000;

fn offline() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

/// A song of two sections: Verse 0-4 s at 120 bpm in 4/4, Chorus 4-8 s at
/// 90 in 6/8; its guide generated.
fn song() -> Engine {
    let engine = offline();
    let mut change = TempoPoint::new(4.0, 90.0);
    change.signature = Some(TimeSignature::new(6, 8));
    let mut actions = vec![ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
        bpm: 120.0,
        signature: TimeSignature::COMMON,
        points: vec![change],
    })];
    for (id, start, end, name) in [(1, 0.0, 4.0, "Verse"), (2, 4.0, 8.0, "Chorus")] {
        actions.push(ProjectAction::Marker(MarkerAction::AddRegion {
            region: Region::new(MarkId(id), start, end, name),
        }));
    }
    engine.project.execute_all(actions).unwrap();
    assert!(engine.regenerate_guide().unwrap() > 0, "the guide made");
    engine
}

/// The guide's track called `name` (not the Guide folder).
fn track(engine: &Engine, name: &str) -> TrackId {
    engine
        .project
        .state()
        .tracks
        .all()
        .iter()
        .find(|t| t.name == name && t.parent.is_some())
        .unwrap_or_else(|| panic!("no {name}"))
        .id
}

/// The song rendered with only `heard` of the guide's tracks heard; its
/// left channel.
fn heard(engine: &Engine, heard: &str) -> Vec<f32> {
    let mutes = ["Click", "Count", "Guide"]
        .into_iter()
        .map(|name| {
            ProjectAction::Mixer(MixerAction::SetMute {
                id: StripId::Track(track(engine, name)),
                muted: name != heard,
            })
        })
        .collect();
    engine.project.execute_all(mutes).unwrap();
    left(engine)
}

fn left(engine: &Engine) -> Vec<f32> {
    let (wav, _) = engine.render_song_wav().unwrap();
    let reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
    reader.into_samples::<f32>().step_by(2).map(Result::unwrap).collect()
}

/// The frame each note of `role`'s item plays on, and whether it's on the
/// early channel (old Studio played it a frame before).
fn notes_of(engine: &Engine, role: &str) -> Vec<(usize, bool)> {
    let state = engine.project.state();
    let item = state.items.on(track(engine, role)).next().unwrap();
    let start = state.tempo.beats_at(Seconds(item.position)).0;
    let mut out: Vec<(usize, bool)> = midi_item::MidiItem::of(item)
        .unwrap()
        .notes
        .values()
        .filter(|n| n.velocity > midi_conventions::count::UNDER_CUE_VELOCITY)
        .map(|n| {
            let at = state.tempo.seconds_at(time::Beats(start + n.start as f64 / 960.0)).0;
            (
                (at * f64::from(RATE)).round() as usize,
                n.channel == midi_conventions::EARLY_CHANNEL,
            )
        })
        .collect();
    out.sort();
    out
}

/// Every sound starts on a frame of `onsets` (a sine from zero: silent on
/// its first frame, sounding on its next; one old Studio played a frame
/// early sounding on its own frame, begun the frame before), lasts at most
/// `longest` frames, and nothing else sounds.
fn sounds_only_from(samples: &[f32], onsets: &[(usize, bool)], longest: usize) {
    for &(at, early) in onsets {
        let begun = if early { at - 1 } else { at };
        assert_eq!(samples[begun], 0.0, "silent on its first frame, {begun}");
        assert!(begun == 0 || samples[begun - 1] == 0.0, "nothing just before {begun}");
        assert_ne!(samples[begun + 1], 0.0, "sounding from {}", begun + 1);
    }
    let onsets: Vec<usize> = onsets.iter().map(|(at, early)| at - usize::from(*early)).collect();
    let held = |n: usize| onsets.iter().any(|&at| n > at && n < at + longest);
    let stray: Vec<usize> = (0..samples.len()).filter(|&n| samples[n] != 0.0 && !held(n)).take(5).collect();
    assert!(stray.is_empty(), "sound where no note is: {stray:?}");
}

#[test]
fn the_click_lands_on_the_frames_worked_out_by_hand_through_a_tempo_and_meter_change() {
    let engine = song();
    let samples = heard(&engine, "Click");
    assert_eq!(samples.len(), 8 * RATE as usize, "the song's 8 s");
    // 120 in 4/4: a beat every 24,000 frames to 4 s. Then 90 in 6/8: an
    // eighth (the meter's beat) every 16,000 frames from 192,000 to 8 s.
    let mut onsets: Vec<usize> = (0..8).map(|k| k * 24_000).collect();
    onsets.extend((0..12).map(|k| 192_000 + k * 16_000));
    let notes = notes_of(&engine, "Click");
    assert_eq!(
        notes.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
        onsets,
        "the item's notes on those frames"
    );
    // The accent (35 ms) is the longest click: 1,680 frames.
    sounds_only_from(&samples, &notes, 1_680);
    // The accent on each bar's first: 0 and 96,000, then 192,000 and 288,000.
    let state = engine.project.state();
    let click = state.items.on(track(&engine, "Click")).next().unwrap();
    let accents: Vec<f64> = midi_item::MidiItem::of(click)
        .unwrap()
        .notes
        .values()
        .filter(|n| n.pitch == midi_conventions::click::ACCENT)
        .map(|n| state.tempo.seconds_at(time::Beats(n.start as f64 / 960.0)).0)
        .collect();
    assert_eq!(accents, [0.0, 2.0, 4.0, 6.0]);
}

#[test]
fn the_count_sounds_where_old_studios_rule_puts_it() {
    let engine = song();
    let samples = heard(&engine, "Count");
    // At the tempo and meter there: into the chorus from 2 s, at 120 in 4/4
    // ("1" under its cue, silent; 2 3 4 at 2.5, 3 and 3.5 s), and out over
    // the last two bars from 4 s, at 90 in 6/8, an eighth a third of a
    // second ("1" under "Ending", silent; "2" two eighths on; then 1 to 6
    // from 6 s).
    let third = RATE as usize / 3;
    let mut onsets: Vec<usize> = [5, 6, 7].map(|half| half * RATE as usize / 2).to_vec();
    onsets.push(4 * RATE as usize + 2 * third);
    onsets.extend((0..6).map(|eighth| 6 * RATE as usize + eighth * third));
    let notes = notes_of(&engine, "Count");
    assert_eq!(
        notes.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
        onsets,
        "the item's heard notes on those frames"
    );
    sounds_only_from(&samples, &notes, 2_640);
}

#[test]
fn the_cues_are_a_bar_before_each_section_and_the_ending_two_before_the_end() {
    let engine = song();
    let state = engine.project.state();
    let cues = state.items.on(track(&engine, "Guide")).next().unwrap();
    assert_eq!(Role::of(&cues.data), Some(Role::Guide));
    let mut at: Vec<(f64, u8)> = midi_item::MidiItem::of(cues)
        .unwrap()
        .notes
        .values()
        .map(|n| (state.tempo.seconds_at(time::Beats(n.start as f64 / 960.0)).0, n.pitch))
        .collect();
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(at, [(0.0, Cue::Verse.note()), (2.0, Cue::Chorus.note()), (4.0, Cue::Ending.note())]);
    // Old Studio's synthesized kit speaks no cue: the Guide track is silent.
    assert!(heard(&engine, "Guide").iter().all(|s| *s == 0.0));
    let _ = Seconds(0.0);
}

/// A song with a bass line on a track of its own, its sections marked.
fn a_bass_song(dir: &Path) -> Engine {
    let engine = offline();
    let path = dir.join("bass.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for n in 0..8 * RATE {
        writer
            .write_sample(((std::f64::consts::TAU * 110.0 * f64::from(n) / f64::from(RATE)).sin() * 0.3) as f32)
            .unwrap();
    }
    writer.finalize().unwrap();
    let mut actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Bass"),
        }
        .into(),
        item::ItemAction::AddItem {
            item: AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 8.0),
        }
        .into(),
    ];
    for (id, start, end, name) in [(1, 0.0, 4.0, "Verse 1"), (2, 4.0, 8.0, "Chorus 1")] {
        actions.push(ProjectAction::Marker(MarkerAction::AddRegion {
            region: Region::new(MarkId(id), start, end, name),
        }));
    }
    engine.project.execute_all(actions).unwrap();
    engine
}

#[test]
fn prepared_with_its_guide_muted_a_song_renders_as_with_no_guide_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let engine = a_bass_song(dir.path());
    engine.prepare().unwrap();
    assert!(engine.prepare().unwrap().actions == 0, "prepared again: nothing");
    let with_guide = left(&engine);
    assert_eq!(engine.mute_guide(true).unwrap(), 4, "Click, Shaker, Count, Guide");
    let muted = left(&engine);
    assert_ne!(with_guide, muted, "the guide is heard when it isn't muted");
    // The guide's tracks and folder taken away altogether.
    let state = engine.project.state();
    let folder = state
        .tracks
        .all()
        .iter()
        .find(|t| t.name == "Guide" && t.parent.is_none())
        .unwrap()
        .id;
    let mut gone: Vec<ProjectAction> = state
        .tracks
        .all()
        .iter()
        .filter(|t| t.parent == Some(folder))
        .map(|t| TrackAction::RemoveTrack { id: t.id }.into())
        .collect();
    gone.push(TrackAction::RemoveTrack { id: folder }.into());
    // And the bus the Guide folder came with (the song had no click of its
    // own, so without the guide there'd be no Guide folder to file).
    if let Some(bus) = state.tracks.all().iter().find(|t| t.name == "CLICK + GUIDE BUS") {
        gone.push(TrackAction::RemoveTrack { id: bus.id }.into());
    }
    engine.project.execute_all(gone).unwrap();
    let without = left(&engine);
    assert!(muted == without, "muted, the guide changes nothing: sample for sample");
}

/// A song of `sections` at `bpm` in `num`/4, its guide generated.
fn constant(bpm: f64, num: u32, sections: &[(f64, f64, &str)]) -> Engine {
    let engine = offline();
    let mut actions = vec![ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
        bpm,
        signature: TimeSignature::new(num, 4),
        points: Vec::new(),
    })];
    for (n, (start, end, name)) in sections.iter().enumerate() {
        actions.push(ProjectAction::Marker(MarkerAction::AddRegion {
            region: Region::new(MarkId(n as u64 + 1), *start, *end, *name),
        }));
    }
    engine.project.execute_all(actions).unwrap();
    engine.regenerate_guide().unwrap();
    engine
}

/// The first frame of `samples` from `from` that isn't silent.
fn sounds_from(samples: &[f32], from: usize) -> usize {
    from + samples[from..].iter().position(|s| *s != 0.0).expect("it sounds")
}

/// Each kind of guide sound starts on its own frame by default, at the
/// windows where old Studio's render started it a frame early: a sine from
/// zero is silent on the frame it begins and sounds from the next, so a note
/// on frame F first sounds on F + 1.
#[test]
fn each_kind_sounds_from_its_own_frame() {
    // markers-only (90 bpm, 3/4): clicks on 2/3 s (frame 32,000) and on
    // 26/3 s (416,000), the accent on 2 s (96,000).
    let markers_only = constant(90.0, 3, &[(0.0, 8.0, "Verse 1"), (8.0, 12.0, "Bridge")]);
    let click = heard(&markers_only, "Click");
    assert_eq!(sounds_from(&click, 31_000), 32_001, "a click (window 0.5 s)");
    assert_eq!(sounds_from(&click, 95_000), 96_001, "an accent");
    assert_eq!(sounds_from(&click, 415_000), 416_001, "a click (window 8.5 s)");
    // same-name (120 bpm, 4/4): the count's 3 on 7 s (336,000), its 1 on 6 s.
    let same_name = constant(120.0, 4, &[(0.0, 8.0, "Verse 1")]);
    let count = heard(&same_name, "Count");
    assert_eq!(sounds_from(&count, 335_000), 336_001, "a count (window 7.0 s)");
    assert_eq!(sounds_from(&count, 287_000), 288_001, "the count's 1");
    // arrangements (120 bpm, 4/4): bar 8's accent on 14 s (672,000).
    let arrangements = constant(120.0, 4, &[(0.0, 4.0, "Intro"), (4.0, 12.0, "Verse 1"), (12.0, 16.0, "Chorus 1")]);
    assert_eq!(
        sounds_from(&heard(&arrangements, "Click"), 671_000),
        672_001,
        "an accent (window 14.0 s)"
    );
    // No note of a project's guide is on the early channel.
    for engine in [&markers_only, &same_name, &arrangements] {
        for role in ["Click", "Count", "Guide"] {
            assert!(notes_of(engine, role).iter().all(|(_, early)| !early), "{role}");
        }
    }
}

/// Only when asked (the reference comparison's `prepare_with`): old Studio's
/// early placement reproduced, its click on 2/3 s begun a frame early.
#[test]
fn old_studios_early_placement_only_when_asked() {
    let engine = offline();
    let actions = vec![
        ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
            bpm: 90.0,
            signature: TimeSignature::new(3, 4),
            points: Vec::new(),
        }),
        ProjectAction::Marker(MarkerAction::AddRegion {
            region: Region::new(MarkId(1), 0.0, 8.0, "Verse 1"),
        }),
        ProjectAction::Marker(MarkerAction::AddRegion {
            region: Region::new(MarkId(2), 8.0, 12.0, "Bridge"),
        }),
    ];
    engine.project.execute_all(actions).unwrap();
    engine
        .prepare_with(song_template::PrepareOptions {
            old_placement: true,
            ..Default::default()
        })
        .unwrap();
    let click = heard(&engine, "Click");
    assert_eq!(sounds_from(&click, 31_000), 32_000, "begun on 31,999, as old Studio played it");
    assert_eq!(
        sounds_from(&click, 95_000),
        96_001,
        "the accent on its own frame, as old Studio's was"
    );
}

#[test]
fn in_a_song_with_outputs_of_the_players_the_guide_is_theirs_alone() {
    use routing::{Audience, Channels, Destination, RoutingAction};
    let engine = offline();
    let ears = Channels { start: 2, count: 2 };
    let verse = Region::new(MarkId(1), 0.0, 4.0, "Verse");
    let said = RoutingAction::SetOutputAudience {
        outputs: ears,
        audience: Audience::Ears,
    };
    let actions = vec![
        ProjectAction::Marker(MarkerAction::AddRegion { region: verse }),
        ProjectAction::Routing(said),
    ];
    engine.project.execute_all(actions).unwrap();
    assert!(engine.regenerate_guide().unwrap() > 0, "the guide made");
    let state = engine.project.state();
    for name in ["Click", "Count", "Guide"] {
        let id = track(&engine, name);
        assert!(state.routing.ears().tracks.contains(&id), "{name}");
        let to: Vec<Destination> = state.routing.sends_from(id).map(|send| send.to).collect();
        assert_eq!(to, [Destination::Hardware { outputs: ears }], "{name}");
    }
    assert!(left(&engine).iter().all(|sample| *sample == 0.0), "the house's mix has none of it");
    assert_eq!(engine.regenerate_guide().unwrap(), 0, "again: nothing left to do");
}
