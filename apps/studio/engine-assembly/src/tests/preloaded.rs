//! A setlist's songs are all made ready when it opens (#1158: each song's
//! session, players and lights ahead), but only the song open sounds,
//! moves or lights: playing renders exactly the current song, as it
//! renders alone, and after a switch exactly the new one, from its start.
//! The owner heard every song opened play at once.
//!
//! Each song is a ramp whose samples say which song they are and where
//! (`ramp_wav`), on the offline output: what the setlist renders is nulled
//! against the same song rendered alone by an engine of its own.

use super::studio_parts;
use std::path::{Path, PathBuf};

use crate::{Config, Engine, EngineAction, Output};
use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
use setlist_files::Folders;
use time::SampleRate;
use transport::{Transport as _, TransportAction};

use super::follow_support;

const RATE: u32 = 48_000;
/// Rendered at a time: a block that doesn't divide a second.
const CHUNK: u64 = 1_000;

/// A mono 32-bit float WAV of `seconds`, frame `k` being `base + k × 1e-7`.
fn ramp_wav(path: &Path, base: f32, seconds: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for k in 0..RATE * seconds {
        writer.write_sample(base + k as f32 * 1e-7).unwrap();
    }
    writer.finalize().unwrap();
}

fn offline() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .unwrap();
    engine
        .execute(EngineAction::Transport(TransportAction::SetMetronome { on: false }))
        .unwrap();
    engine
}

/// `Songs/Song <n>/`, saved through `engine`: `project` (as JSON), and
/// a ramp from `base` on `track` when there is one.
fn make_song(engine: &Engine, songs: &Path, n: u32, ramp: Option<(f32, u64)>, project: Option<project::ProjectState>) -> PathBuf {
    let folder = songs.join(format!("Song {n}"));
    engine.new_session(&folder).unwrap();
    let description = folder.join("song.json");
    let json = match (ramp, project) {
        (Some((base, track)), None) => {
            ramp_wav(&folder.join("Media/ramp.wav"), base, 10);
            format!(
                r#"{{"tracks": [{{"id": {track}, "name": "Song {n}"}}],
                    "items": [{{"id": 1, "track": {track}, "kind": "audio", "position": 0, "length": 10, "data": {{"source": "Media/ramp.wav"}}}}]}}"#
            )
        }
        (None, Some(project)) => serde_json::to_string(&project).unwrap(),
        _ => unreachable!("a ramp or a project"),
    };
    std::fs::write(&description, json).unwrap();
    engine.open(&description).unwrap();
    engine.save().unwrap();
    std::fs::remove_file(description).unwrap();
    folder
}

/// A setlist of `songs` (by entry, from 1) opened on `engine`, every song
/// made ready before it returns. A set opened waits for Play: one that
/// played is played again.
fn open_setlist(engine: &Engine, folders: Folders, songs: u32) -> setlist::SetPerformerRef {
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Gig".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=songs {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(song::SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    let performer = engine.performer().unwrap();
    let played = engine.transport.sent().playing;
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    assert!(!engine.transport.sent().playing, "it waits for Play");
    let began = std::time::Instant::now();
    while !engine.setlist_ready().unwrap().done {
        assert!(began.elapsed() < std::time::Duration::from_secs(60), "every song made ready");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if played {
        engine.transport.execute(transport::TransportAction::Play).unwrap();
    }
    performer
}

/// `frames` frames rendered by `engine`, interleaved stereo.
fn render(engine: &Engine, frames: u64) -> Vec<f32> {
    let mut all = Vec::with_capacity(frames as usize * 2);
    let mut chunk = Vec::new();
    for _ in 0..frames / CHUNK {
        // `render_into` appends: each chunk on its own.
        chunk.clear();
        engine.render_into(CHUNK, &mut chunk).unwrap();
        all.extend_from_slice(&chunk);
    }
    all
}

/// What the song in `folder` renders alone, from its start, playing:
/// `frames` frames, as an engine of its own opens it.
fn alone(folder: &Path, frames: u64) -> Vec<f32> {
    let engine = playing();
    engine.open(folder).unwrap();
    render(&engine, frames)
}

/// [`offline`], playing from its first block: nothing fades in, as nothing
/// does when a setlist hands over to a song while playing.
fn playing() -> Engine {
    let config = Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    };
    studio_parts::start(Config {
        transport: super::already_playing(&config),
        ..config
    })
    .unwrap()
}

/// Where the two differ most, and at which sample (none when they null).
fn worst(heard: &[f32], expected: &[f32]) -> Option<(usize, f32, f32)> {
    assert_eq!(heard.len(), expected.len());
    heard
        .iter()
        .zip(expected)
        .enumerate()
        .filter(|(_, (a, b))| (*a - *b).abs() > 1e-6)
        .max_by(|x, y| (x.1.0 - x.1.1).abs().total_cmp(&(y.1.0 - y.1.1).abs()))
        .map(|(k, (a, b))| (k, *a, *b))
}

/// The playhead, seconds.
fn playhead(engine: &Engine) -> f64 {
    let state = engine.transport.state();
    state.rate.seconds(state.position_at(engine.transport.now())).0
}

/// Three songs made ready (two on the same track id, one on another):
/// playing renders exactly song 1, 5 s of it, as it renders alone; after
/// going to song 3, exactly song 3 from its start; then song 2 the same.
#[test]
fn only_the_current_song_of_a_set_made_ready_sounds() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = playing();
    let songs: Vec<PathBuf> = [(0.1_f32, 1_u64), (0.3, 1), (0.5, 7)]
        .iter()
        .enumerate()
        .map(|(n, ramp)| make_song(&engine, &folders.songs, n as u32 + 1, Some(*ramp), None))
        .collect();
    let performer = open_setlist(&engine, folders, 3);
    assert_eq!(engine.setlist_ready().unwrap().ready, 3, "all three made ready");

    let five = u64::from(RATE) * 5;
    let heard = render(&engine, five);
    // Play fades it in, which the song alone, playing already, isn't.
    let faded = 2 * transport::DECLICK_FRAMES as usize;
    assert_eq!(
        worst(&heard[faded..], &alone(&songs[0], five)[faded..]),
        None,
        "5 s of song 1, and nothing else: (sample, heard, song 1 alone)"
    );
    assert!((playhead(&engine) - 5.0).abs() < 0.01, "the playhead 5 s on: {}", playhead(&engine));

    // Going to a song made ready: it comes in at its start, alone; the
    // songs not open stood still meanwhile (none of them is 5 s on).
    for (entry, folder) in [(3, &songs[2]), (2, &songs[1])] {
        performer.perform(PerformAction::GoToSong { entry: EntryId(entry) }).unwrap();
        let second = u64::from(RATE);
        let heard = render(&engine, second);
        assert_eq!(
            worst(&heard, &alone(folder, second)),
            None,
            "song {entry} from its start, and nothing else: (sample, heard, song {entry} alone)"
        );
    }
}

/// The lights that leave the engine (what DMX out sends), universe 1.
fn universe(engine: &Engine) -> Vec<u8> {
    engine
        .lights()
        .and_then(|lights| lights.universe(1).map(|universe| universe.to_vec()))
        .unwrap_or_default()
}

/// The lights of the song in `folder` alone after `frames` frames playing.
fn lights_alone(folder: &Path, frames: u64) -> Vec<u8> {
    let engine = offline();
    engine.open(folder).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    render(&engine, frames);
    universe(&engine)
}

/// Two lit songs (their lights at different places) and an unlit one, all
/// made ready: only the song open's show sends DMX. Song 1's lights as
/// alone; the unlit song's, none lit; song 2's as alone, from its start.
#[test]
fn only_the_current_songs_show_sends_dmx() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = offline();
    let unlit = project::ProjectState::from(project::Parts {
        tracks: vec![track::Track::new(track::TrackId(1), "Nothing").into()],
        ..project::Parts::default()
    });
    let songs = [
        make_song(&engine, &folders.songs, 1, None, Some(follow_support::lit_song_from(0.5))),
        make_song(&engine, &folders.songs, 2, None, Some(follow_support::lit_song_from(2.0))),
        make_song(&engine, &folders.songs, 3, None, Some(unlit)),
    ];
    let performer = open_setlist(&engine, folders, 3);
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let three = u64::from(RATE) * 3;
    render(&engine, three);
    let lit = universe(&engine);
    assert!(lit.iter().any(|v| *v > 0), "song 1 lit 3 s in");
    assert_eq!(lit, lights_alone(&songs[0], three), "song 1's lights, as alone");

    performer.perform(PerformAction::GoToSong { entry: EntryId(3) }).unwrap();
    render(&engine, u64::from(RATE));
    assert!(
        universe(&engine).iter().all(|v| *v == 0),
        "the unlit song: nothing lit, {:?}",
        universe(&engine)
    );

    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    render(&engine, three);
    assert_eq!(
        universe(&engine),
        lights_alone(&songs[1], three),
        "song 2's lights from its start, as alone"
    );
}

/// The residual of `heard` against `expected`, dB below `expected`'s RMS
/// (`-inf` when they null exactly), and `expected`'s RMS, dBFS.
fn null_db(heard: &[f32], expected: &[f32]) -> (f64, f64) {
    let rms = |samples: &mut dyn Iterator<Item = f64>| {
        let (sum, n) = samples.fold((0.0, 0usize), |(sum, n), x| (sum + x * x, n + 1));
        (sum / n.max(1) as f64).sqrt()
    };
    let signal = rms(&mut expected.iter().map(|x| f64::from(*x)));
    let residual = rms(&mut heard.iter().zip(expected).map(|(a, b)| f64::from(*a) - f64::from(*b)));
    (20.0 * (residual / signal).log10(), 20.0 * signal.log10())
}

/// The recital (`RECITAL_COPY`: a copy of its data), every song made
/// ready, on the offline output: 5 s after play nulled against the first
/// song alone, then a second after going to the fifth song against it
/// alone. Prints each residual.
#[test]
#[ignore = "needs a copy of the recital's data named by RECITAL_COPY"]
fn recital_plays_only_the_song_open() {
    let root = PathBuf::from(std::env::var("RECITAL_COPY").expect("RECITAL_COPY"));
    let engine = offline();
    engine.open_setlists(Folders {
        songs: root.join("Songs"),
        setlists: root.join("Setlists"),
    });
    let performer = engine.performer().unwrap();
    performer
        .perform(PerformAction::OpenSetlist {
            setlist: SetlistId("recital".into()),
            from: None,
        })
        .unwrap();
    while !engine.setlist_ready().unwrap().done {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    eprintln!("made ready: {:?}", engine.setlist_ready().unwrap());
    let song = |engine: &Engine| engine.session_folder().unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let five = u64::from(RATE) * 5;
    let first = song(&engine);
    let heard = render(&engine, five);
    let (residual, level) = null_db(&heard, &alone(&first, five));
    eprintln!(
        "{}: 5 s after play, against it alone: residual {residual:.1} dB (the song {level:.1} dBFS)",
        first.display()
    );
    performer.perform(PerformAction::GoToSong { entry: EntryId(5) }).unwrap();
    let fifth = song(&engine);
    let second = u64::from(RATE);
    let heard = render(&engine, second);
    let (residual_5, level_5) = null_db(&heard, &alone(&fifth, second));
    eprintln!(
        "{}: a second after going to it, against it alone: residual {residual_5:.1} dB (the song {level_5:.1} dBFS)",
        fifth.display()
    );
    // What the residual is: by 100 ms, and against the song left carrying on.
    let expected = alone(&fifth, second);
    let tenth = (RATE / 10) as usize * 2;
    let by_tenth: Vec<String> = heard
        .chunks(tenth)
        .zip(expected.chunks(tenth))
        .map(|(h, e)| format!("{:.1}", null_db(h, e).0))
        .collect();
    eprintln!("  by 100 ms: {}", by_tenth.join(" "));
    let difference: Vec<f32> = heard.iter().zip(&expected).map(|(h, e)| h - e).collect();
    let left_on: Vec<f32> = alone(&first, five + second).split_off(five as usize * 2);
    eprintln!(
        "  the residual against {} carried on from 5 s: {:.1} dB",
        first.display(),
        null_db(&difference, &left_on).0
    );
    let (_, difference_level) = null_db(&vec![0.0; difference.len()], &difference);
    eprintln!("  the residual's own level {difference_level:.1} dBFS");
    assert!(residual < -60.0 && residual_5 < -60.0, "only the song open sounds");
}

/// The `transport.moved` spans made on this thread, each its fields as
/// text: a subscriber of its own (for the whole test binary; it keeps only
/// the spans of the threads that ask, so other tests are untouched).
mod moved {
    use std::collections::BTreeMap;
    use std::sync::{Mutex, OnceLock};

    use tracing::field::{Field, Visit};
    use tracing::span::{Attributes, Id, Record};

    type Fields = BTreeMap<String, String>;

    // layout:allow(static) test-only: the spans this test records, read by its own assertions
    static SPANS: Mutex<Vec<(std::thread::ThreadId, u64, Fields)>> = Mutex::new(Vec::new());

    struct Text<'a>(&'a mut Fields);

    impl Visit for Text<'_> {
        fn record_str(&mut self, field: &Field, value: &str) {
            self.0.insert(field.name().to_owned(), value.to_owned());
        }
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            self.0.insert(field.name().to_owned(), format!("{value:?}"));
        }
    }

    struct Keeping;

    impl tracing::Subscriber for Keeping {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, span: &Attributes<'_>) -> Id {
            let mut spans = SPANS.lock().unwrap();
            let id = spans.len() as u64 + 1;
            let mut fields = Fields::new();
            if span.metadata().name() == "transport.moved" {
                span.record(&mut Text(&mut fields));
                fields.insert("name".into(), span.metadata().name().into());
            }
            spans.push((std::thread::current().id(), id, fields));
            Id::from_u64(id)
        }
        fn record(&self, span: &Id, values: &Record<'_>) {
            let mut spans = SPANS.lock().unwrap();
            if let Some((_, _, fields)) = spans.get_mut(span.into_u64() as usize - 1)
                && fields.contains_key("name")
            {
                values.record(&mut Text(fields));
            }
        }
        fn record_follows_from(&self, _: &Id, _: &Id) {}
        fn event(&self, _: &tracing::Event<'_>) {}
        fn enter(&self, _: &Id) {}
        fn exit(&self, _: &Id) {}
    }

    /// From now on, every span kept.
    pub fn keep() {
        // layout:allow(static) test-only: set once by this test: the subscriber it installs
        static SET: OnceLock<()> = OnceLock::new();
        SET.get_or_init(|| {
            let _ = tracing::subscriber::set_global_default(Keeping);
        });
    }

    /// The `transport.moved` spans this thread made since `from` (a count
    /// of every span kept).
    pub fn since(from: usize) -> Vec<Fields> {
        let me = std::thread::current().id();
        SPANS
            .lock()
            .unwrap()
            .iter()
            .skip(from)
            .filter(|(thread, _, fields)| *thread == me && fields.contains_key("name"))
            .map(|(_, _, fields)| fields.clone())
            .collect()
    }

    pub fn count() -> usize {
        SPANS.lock().unwrap().len()
    }
}

/// Every play, stop and seek is a wide event (`transport.moved`): which
/// song is open, its session's document, the players sounding and the
/// songs parked ready. With three songs made ready, play tells song 1's
/// one player on one track (the two others parked), and after going to
/// song 3, its own, under another document. Two songs heard at once (the
/// owner's) would show as players on more tracks than the song has.
#[test]
fn every_play_stop_and_seek_tells_the_song_and_what_sounds() {
    moved::keep();
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = offline();
    for (n, ramp) in [(0.1_f32, 1_u64), (0.3, 1), (0.5, 7)].iter().enumerate() {
        make_song(&engine, &folders.songs, n as u32 + 1, Some(*ramp), None);
    }
    let performer = open_setlist(&engine, folders, 3);
    let from = moved::count();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    render(&engine, CHUNK * 4);
    engine
        .execute(EngineAction::Transport(TransportAction::Seek { seconds: 2.0 }))
        .unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Stop)).unwrap();
    let told = moved::since(from);
    let field = |n: usize, name: &str| told[n].get(name).cloned().unwrap_or_default();
    assert_eq!(
        told.iter().map(|fields| fields["transport.action"].clone()).collect::<Vec<_>>(),
        ["play", "seek", "stop", "seek"],
        "the stop's own seek back where play started too: {told:#?}"
    );
    for n in 0..3 {
        assert_eq!(field(n, "song.folder"), "Song 1", "{told:#?}");
        assert_eq!(
            (field(n, "mix.players"), field(n, "mix.player_tracks"), field(n, "mix.songs_ready")),
            ("1".into(), "1".into(), "2".into()),
            "{told:#?}"
        );
        assert_eq!(field(n, "outcome"), "applied");
    }
    assert_eq!(field(1, "transport.seconds"), "2.0");
    assert_eq!(field(1, "transport.was_playing"), "true");
    let first = field(0, "song.document");
    assert!(
        !first.is_empty() && told.iter().all(|fields| fields["song.document"] == first),
        "one document for song 1: {told:#?}"
    );

    performer.perform(PerformAction::GoToSong { entry: EntryId(3) }).unwrap();
    render(&engine, CHUNK);
    let from = moved::count();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let told = moved::since(from);
    let play = told.iter().find(|fields| fields["transport.action"] == "play").expect("play told");
    assert_eq!(play["song.folder"], "Song 3");
    assert_ne!(play["song.document"], first, "another song, another document");
    assert_eq!(
        (
            play["mix.players"].as_str(),
            play["mix.player_tracks"].as_str(),
            play["mix.songs_ready"].as_str()
        ),
        ("1", "1", "2"),
        "{play:#?}"
    );
}

/// A song made ready plays its stretched items by its own guide, from its
/// first moment: it sounds the same whatever file of the guide's name the
/// song open has, and not as it would with no guide.
#[test]
fn a_song_made_ready_is_phased_by_its_own_guide() {
    let second = u64::from(RATE);
    let guided = after_a_song_with_guide(97.0, true, second);
    assert!(guided.iter().any(|sample| sample.abs() > 0.05), "it plays");
    assert_eq!(
        worst(&after_a_song_with_guide(330.0, true, second), &guided),
        None,
        "(sample, after another song, after the first)"
    );
    // Its vocoder's first hop: before a guide that came late would be heard.
    let start = ..2_000;
    let plain = after_a_song_with_guide(97.0, false, second);
    assert!(worst(&guided[start], &plain[start]).is_some(), "guided from its first moment");
}

/// `frames` of song 2, gone to after a second of song 1, both made ready: a
/// stretched tone, `guided` by the song's `over.wav` or by nothing. Song
/// 1's `over.wav` is a tone of `hz`.
fn after_a_song_with_guide(hz: f32, guided: bool, frames: u64) -> Vec<f32> {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = playing();
    let audio = audio_item::AudioItem {
        guide: guided.then(|| audio_item::Guide {
            source: "Media/over.wav".into(),
            later: 0.0,
        }),
        ..audio_item::AudioItem::new("Media/ramp.wav")
    };
    let mut item = audio.item(item::ItemId(1), track::TrackId(1), 0.0, 8.0);
    (item.rate, item.preserve_pitch) = (0.8, true);
    let project = project::ProjectState::default()
        .apply_all(&[
            project::ProjectAction::Track(track::TrackAction::AddTrack {
                track: track::Track::new(track::TrackId(1), "Kick"),
            }),
            project::ProjectAction::Item(item::ItemAction::AddItem { item }),
        ])
        .unwrap();
    for (n, hz) in [(1, hz), (2, 211.0)] {
        let media = folders.songs.join(format!("Song {n}/Media"));
        let tone = |hz: f32| move |k: u32| 0.3 * (std::f32::consts::TAU * hz * k as f32 / RATE as f32).sin();
        tone_wav(&media.join("ramp.wav"), tone(130.0));
        tone_wav(&media.join("over.wav"), tone(hz));
        make_song(&engine, &folders.songs, n, None, Some(project.clone()));
    }
    let performer = open_setlist(&engine, folders, 2);
    render(&engine, u64::from(RATE));
    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    render(&engine, frames)
}

/// Ten seconds of `at`, mono.
fn tone_wav(path: &Path, at: impl Fn(u32) -> f32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    (0..RATE * 10).for_each(|k| writer.write_sample(at(k)).unwrap());
    writer.finalize().unwrap();
}

/// Two songs from one template, the pad's synth kept from one to the next.
/// Song 1 holds a chord as the set goes on: it ends there, whether or not
/// song 2 has a part for the pad.
#[test]
fn a_pad_held_as_the_set_goes_on_does_not_ring_through_the_next_song() {
    use effect_chains::{EffectsAction, Owner};
    use project::{Project as _, ProjectAction};
    use track::{Track, TrackAction, TrackId};
    let part = |at: i64, length: i64| {
        let mut part = midi_item::MidiItem::new();
        let note = midi_item::Note::new(at * midi_item::TICKS_PER_QUARTER, length * midi_item::TICKS_PER_QUARTER, 60, 100);
        part.notes.insert(midi_item::NoteId(1), note);
        ProjectAction::from(item::ItemAction::AddItem {
            item: part.item(item::ItemId(1), TrackId(1), 0.0, 60.0),
        })
    };
    // Song 2's own note is a minute away.
    for second in [None, Some(part(100, 1))] {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders {
            songs: root.path().join("Songs"),
            setlists: root.path().join("Setlists"),
        };
        let engine = playing();
        for (n, part) in [(1, Some(part(0, 100))), (2, second)] {
            engine.new_session(&folders.songs.join(format!("Song {n}"))).unwrap();
            let synth = plugin_host::PluginId::parse("fts:synth").unwrap();
            let mut actions = vec![
                ProjectAction::from(TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Pad"),
                }),
                ProjectAction::Effects(EffectsAction {
                    owner: Owner::Track(TrackId(1)),
                    action: signal::ChainAction::AddBlock {
                        layer: signal::MAIN.into(),
                        block: signal::Block::new("10", signal::BlockKind::from_processor(&synth, String::new())),
                        at: None,
                    },
                }),
            ];
            actions.extend(part);
            engine.project.execute_all(actions).unwrap();
            engine.save().unwrap();
        }
        let performer = open_setlist(&engine, folders, 2);
        let loudest = |heard: &[f32]| heard.iter().fold(0.0_f32, |most, sample| most.max(sample.abs()));
        let second = u64::from(RATE);
        assert!(loudest(&render(&engine, second)) > 0.01, "the chord sounds");
        performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
        let _ = render(&engine, 4 * second);
        let after = loudest(&render(&engine, second));
        assert!(after < 1e-3, "it rings on in song 2: {after}");
    }
}
