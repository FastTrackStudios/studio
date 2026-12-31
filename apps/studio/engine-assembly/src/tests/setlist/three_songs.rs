//! The proof the pieces of playing a set work together (#1037): three
//! made-up songs in different tempos, keys and meters, played from the first
//! frame to a clean stop, with a section vamped, two hand-overs and jumps.
//! Outputs 1 and 2 are the house's; 3 to 6 the players', the click in both
//! pairs, the count and the guide in the last.
//!
//! What a lost sound card adds is #1030's, which this script is for.

use project::Project as _;
use routing::{Audience, Channels, Destination, RoutingAction, Send, SendId};
use set_playback::SetPlayback as _;
use tempo_map::{TempoAction, TimeSignature};
use track::TrackId;

use super::*;

const WIDTH: usize = 6;
const FRAMES: usize = RATE as usize;

struct Made {
    name: &'static str,
    bpm: f64,
    /// Beats in a bar; a bar of each is two seconds.
    beats: u32,
    root: u8,
    /// The tone all through it, Hz.
    tone: f64,
}

/// Each of 16 bars: Intro 2, Verse 8, Chorus 4, Outro 2.
const SONGS: [Made; 3] = [
    Made {
        name: "One",
        bpm: 120.0,
        beats: 4,
        root: 9,
        tone: 220.0,
    },
    Made {
        name: "Two",
        bpm: 90.0,
        beats: 3,
        root: 4,
        tone: 330.0,
    },
    Made {
        name: "Three",
        bpm: 150.0,
        beats: 5,
        root: 2,
        tone: 440.0,
    },
];
const SECTIONS: [(u64, &str, f64, f64); 4] = [
    (1, "Intro", 0.0, 4.0),
    (2, "Verse", 4.0, 20.0),
    (3, "Chorus", 20.0, 28.0),
    (4, "Outro", 28.0, 32.0),
];
const SECONDS: u32 = 32;

fn tone(path: &Path, hz: f64) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..SECONDS * RATE {
        let at = f64::from(n) * hz * std::f64::consts::TAU / f64::from(RATE);
        wav.write_sample(at.sin() as f32 * 0.2).unwrap();
    }
    wav.finalize().unwrap();
}

fn make(engine: &Engine, songs: &Path, made: &Made) {
    let folder = songs.join(made.name);
    engine.new_session(&folder).unwrap();
    let media = folder.join("Media");
    std::fs::create_dir_all(&media).unwrap();
    tone(&media.join("tone.wav"), made.tone);
    write_wav(&media.join("count.wav"), 0.05, SECONDS * RATE);
    write_wav(&media.join("guide.wav"), 0.03, SECONDS * RATE);
    let run = |json| by_name(engine, json).unwrap();
    for (id, name, media) in [(1, "Keys", "tone"), (2, "Count", "count"), (3, "Guide", "guide")] {
        run(serde_json::json!({"action": "add_track", "track": {"id": id, "name": name}}));
        run(serde_json::json!({"action": "add_item", "item": {
            "id": id, "track": id, "kind": "audio", "position": 0.0, "length": SECONDS,
            "data": {"source": format!("Media/{media}.wav")},
        }}));
    }
    run(serde_json::json!({"action": "add_track", "track": {"id": 4, "name": "Players"}}));
    let outputs = Channels { start: 4, count: 2 };
    let to_players = |id, track| RoutingAction::AddSend {
        send: Send::to_track(SendId(id), TrackId(track), TrackId(4)),
    };
    let mut routing: Vec<project::ProjectAction> = [Channels { start: 2, count: 2 }, outputs]
        .map(|outputs| {
            RoutingAction::SetOutputAudience {
                outputs,
                audience: Audience::Ears,
            }
            .into()
        })
        .to_vec();
    routing.extend([
        RoutingAction::AddSend {
            send: Send {
                to: Destination::Hardware { outputs },
                ..Send::to_hardware(SendId(1), TrackId(4))
            },
        }
        .into(),
        to_players(2, 2).into(),
        to_players(3, 3).into(),
    ]);
    for track in 2..=4 {
        routing.push(
            RoutingAction::SetParentSend {
                track: TrackId(track),
                on: false,
            }
            .into(),
        );
    }
    for track in 2..=3 {
        routing.push(
            RoutingAction::SetEarsOnly {
                track: TrackId(track),
                on: true,
            }
            .into(),
        );
    }
    let regions = SECTIONS.map(|(id, name, start, end)| {
        marker::MarkerAction::AddRegion {
            region: marker::Region::new(marker::MarkId(id), start, end, name),
        }
        .into()
    });
    let song = [
        TempoAction::SetSongTempo { bpm: made.bpm }.into(),
        TempoAction::SetSongSignature {
            signature: TimeSignature::new(made.beats, 4),
        }
        .into(),
        song_key::SongKeyAction::SetKeyChange {
            change: song_key::KeyChange {
                at: 0.0,
                key: song_key::Key::major(made.root),
            },
        }
        .into(),
    ];
    for action in song.into_iter().chain(regions).chain(routing) {
        engine.project.execute(action).unwrap();
    }
    engine.save().unwrap();
}

fn at(engine: &Engine) -> f64 {
    use transport::Transport as _;
    engine.transport.sent().position_at(engine.transport.now()).0 as f64 / f64::from(RATE)
}

/// What the outputs play from the set's first frame to a second after its
/// stop, a list each; and the longest a hand-over took. The first time (with
/// the `click`) makes the songs and the set.
fn played(songs: &Path, setlists: &Path, click: bool) -> (Vec<Vec<f32>>, std::time::Duration) {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        channels: WIDTH as u16,
        ..Config::default()
    })
    .unwrap();
    // Routed as it's played to a sound card: a render has the house's mix and
    // none of the card's other outputs.
    engine.mix.lock().unwrap().rendering = effect_making::Rendering::Live;
    if click {
        for made in &SONGS {
            make(&engine, songs, made);
        }
    }
    engine.open_setlists(Folders {
        songs: songs.into(),
        setlists: setlists.into(),
    });
    let run = |json| by_name(&engine, json).unwrap();
    if click {
        run(serde_json::json!({"action": "create_setlist", "id": "gig", "name": "Gig"}));
        for song in ["one", "two", "three"] {
            run(serde_json::json!({"action": "add_entry", "setlist": "gig", "piece": {"kind": "song", "song": song}}));
        }
    }
    run(serde_json::json!({"action": "open_setlist", "setlist": "gig"}));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !engine.setlist_ready().unwrap().done {
        assert!(std::time::Instant::now() < until, "the set isn't ready");
        std::thread::yield_now();
    }
    let prepared = engine.set_playback().unwrap().prepared();
    eprintln!("held with three songs prepared: {} bytes", prepared.used);
    // Three files a song, of a mono float each: streamed, all but their starts.
    let whole = 3 * 3 * 4 * u64::from(SECONDS * RATE);
    assert!((1..whole / 10).contains(&prepared.used), "{} of {whole}", prepared.used);
    // The changes so far taken, as an engine that's running has.
    engine.render_wav(2_048).unwrap();
    run(serde_json::json!({"action": "set_metronome", "on": click}));
    run(serde_json::json!({"action": "play_setlist"}));
    let mut samples = Vec::with_capacity(80 * FRAMES * WIDTH);
    let mut hear = |seconds: f64| {
        let started = std::time::Instant::now();
        engine
            .render_into((seconds * f64::from(RATE)).round() as u64, &mut samples)
            .unwrap();
        started.elapsed()
    };
    let set = || engine.performer().unwrap().performance().unwrap();
    let is_at = |seconds: f64| assert!((at(&engine) - seconds).abs() < 1e-6, "{} is not {seconds}", at(&engine));

    // One: its chorus vamped, round twice more, and let go.
    hear(21.0);
    is_at(21.0);
    run(serde_json::json!({"action": "vamp_section"}));
    hear(16.0);
    is_at(21.0);
    run(serde_json::json!({"action": "release_vamp"}));
    run(serde_json::json!({"action": "set_live", "on": true}));
    hear(10.99);
    assert_eq!(set().current, EntryId(1));
    let first = hear(0.02);
    assert_eq!(set().current, EntryId(2));
    is_at(0.01);

    // Two: from its ninth bar to the outro at the end of the bar.
    hear(16.99);
    run(serde_json::json!({"action": "jump_to_section", "section": 4, "when": "end_of_bar"}));
    hear(4.99);
    is_at(31.99);
    let second = hear(0.02);
    assert_eq!(set().current, EntryId(3));
    is_at(0.01);

    // Three: out of the intro into the outro, and the set stops at its end.
    run(serde_json::json!({"action": "jump_to_section", "section": 4, "when": "end_of_section"}));
    hear(4.99);
    is_at(29.0);
    run(serde_json::json!({"action": "stop_set_at", "when": "end_of_song", "fade_ms": 0}));
    hear(4.0);
    assert!(!transport::Transport::sent(&*engine.transport).playing);
    let sides = (0..WIDTH)
        .map(|side| samples.iter().skip(side).step_by(WIDTH).copied().collect())
        .collect();
    (sides, first.max(second))
}

#[test]
fn a_three_song_set_plays_to_a_clean_stop_with_the_click_in_the_ears_alone() {
    let root = tempfile::tempdir().unwrap();
    let (songs, setlists) = (root.path().join("Songs"), root.path().join("Setlists"));
    let started = std::time::Instant::now();
    let (with, hand_over) = played(&songs, &setlists, true);
    eprintln!(
        "the set, made and rendered: {:?}; its slowest hand-over: {hand_over:?}",
        started.elapsed()
    );

    // Every beat of each song once: 48 s of One (two rounds more), 22 of
    // Two, 8 of Three.
    let mut beats = Vec::new();
    let mut from = 0;
    for (seconds, made) in [48, 22, 8].into_iter().zip(&SONGS) {
        let beat = (f64::from(RATE) * 60.0 / made.bpm) as usize;
        beats.extend((0..seconds * FRAMES / beat).map(|n| from + n * beat));
        from += seconds * FRAMES;
    }
    let clicks = onsets(&with[2]);
    let missed = beats.iter().find(|beat| !clicks.iter().any(|click| click.abs_diff(**beat) <= 1));
    if let Some(at) = missed {
        let loud = |from: usize| {
            with.iter()
                .map(|side| side[from..from + 1_000].iter().fold(0.0_f32, |a, b| a.max(b.abs())))
                .collect::<Vec<_>>()
        };
        panic!(
            "no click on frame {at}: {:?} on it, {:?} before it; clicks {:?}",
            loud(*at),
            loud(at - 6_000),
            &clicks[clicks.len().saturating_sub(4)..]
        );
    }
    assert_eq!(clicks.len(), beats.len());
    for (n, (click, beat)) in clicks.iter().zip(&beats).enumerate() {
        assert!(click.abs_diff(*beat) <= 1, "beat {n} at {click}, not {beat}");
    }
    assert_eq!(with[2], with[3]);
    // Nothing after the stop, anywhere.
    for side in &with {
        assert!(side[from..].iter().all(|sample| *sample == 0.0));
    }

    let (without, _) = played(&songs, &setlists, false);
    // The house is the same, sample for sample, with the click and without.
    assert!(with[0] == without[0] && with[1] == without[1], "the house hears the click");
    // Nor the count and the guide, a level all through: nothing but the
    // tone, whose mean is nought over each second.
    for second in with[0][..from].chunks(FRAMES) {
        let mean = second.iter().sum::<f32>() / FRAMES as f32;
        assert!(mean.abs() < 1e-3, "{mean}");
    }
    // They're in the singer's ears, whatever song.
    for second in [1, 30, 50, 65, 72] {
        let sample = without[4][second * FRAMES + FRAMES / 2];
        assert!((sample - 0.08).abs() < 0.03, "{sample} at {second} s");
    }
    assert!(without[2].iter().all(|sample| *sample == 0.0), "no click asked for");
    // Each hand-over is on its frame: the tone's pitch on both sides.
    for (at, before, after) in [(48, 0, 1), (70, 1, 2)] {
        for (from, song) in [(at * FRAMES - FRAMES, before), (at * FRAMES, after)] {
            let heard = &with[0][from..from + FRAMES];
            let crossed = heard.windows(2).filter(|at| at[0] <= 0.0 && at[1] > 0.0).count();
            assert!(
                (crossed as f64 - SONGS[song].tone).abs() <= 2.0,
                "{crossed} Hz in song {}",
                song + 1
            );
        }
    }
}
