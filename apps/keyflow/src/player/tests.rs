//! The song through Session's engine, offline: a session as Session plays it,
//! and nothing written near it. Those that need the piano are skipped where it isn't installed.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Instant, SystemTime};

use chart_playback::Plays;
use item::{Item, ItemAction, ItemId};
use keyflow_pages::chart::OpenChart;
use keyflow_pages::playback::{Heard, heard};
use keyflow_pages::practise::Practice;
use keyflow_web_assembly::recordings::{Coming, Wanted};
use mixer::MixerAction;
use project::{Project as _, ProjectState};
use studio_engine::{Config, Engine, Output};
use time::SampleRate;
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction};

use super::{
    Desk, EnginePlayer, GONE, Loading, News, Playback as _, RING_OUT, Shared, TAKEN, Theirs, lock, playing, seconds_at, tell_piano,
};

const RATE: u32 = 48_000;

fn pack() -> Option<PathBuf> {
    let pack = keyflow_desktop_assembly::piano_pack();
    if !pack.is_file() {
        eprintln!("skipped: no piano at {}", pack.display());
        return None;
    }
    Some(pack)
}

fn offline(rate: u32, block_frames: u32) -> Engine {
    let config = Config {
        output: Output::Offline,
        rate: SampleRate::constant(rate),
        block_frames,
        ..playing()
    };
    studio_engine::start_with_effects(config, studio_assembly::built_in_effects()).expect("an engine")
}

fn desk(pack: &Path) -> Desk {
    Desk::new(offline(RATE, 256), pack)
}

/// The next `seconds`, both sides, interleaved.
fn listen(engine: &Engine, rate: u32, seconds: f64) -> Vec<f32> {
    let frames = (seconds * f64::from(rate)) as u64;
    let wav = engine.render_wav(frames).expect("it renders");
    hound::WavReader::new(std::io::Cursor::new(wav))
        .expect("a WAV")
        .into_samples::<f32>()
        .map(|sample| sample.expect("a sample"))
        .collect()
}

fn loudest(sound: &[f32]) -> f32 {
    sound.iter().map(|sample| sample.abs()).fold(0.0, f32::max)
}

/// `seconds` of a tone, in `folder`'s Media.
fn tone(folder: &Path, name: &str, hz: f64, seconds: f64) {
    let media = folder.join("Media");
    std::fs::create_dir_all(&media).expect("the media folder");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = hound::WavWriter::create(media.join(name), spec).expect("a WAV");
    for n in 0..(seconds * f64::from(RATE)) as u32 {
        let at = f64::from(n) / f64::from(RATE);
        wav.write_sample(((at * hz * std::f64::consts::TAU).sin() * 0.2) as f32)
            .expect("written");
    }
    wav.finalize().expect("finished");
}

/// A song as Session saves one, in `folder`: two recordings at levels of
/// their own, a click track, and a chart. Its file.
fn session(folder: &Path) -> PathBuf {
    let laid = heard(&OpenChart::new("Song", "Song - Test\n#C 120bpm 4/4\n\nVS 2\nC\nF\n")).expect("a chart");
    let mut state = (*laid.song).clone();
    for (n, name, hz) in [(901, "Bass", 110.0), (902, "Keys", 330.0), (903, "Click", 1_000.0)] {
        tone(folder, &format!("{name}.wav"), hz, 5.0);
        let recording = audio_item::AudioItem::new(format!("Media/{name}.wav"));
        let actions = [
            TrackAction::AddTrack {
                track: Track::new(TrackId(n), name),
            }
            .into(),
            ItemAction::AddItem {
                item: recording.item(ItemId(n), TrackId(n), 0.5, 4.0),
            }
            .into(),
            MixerAction::SetVolume {
                id: TrackId(n).into(),
                gain: 0.5 + 0.1 * (n - 900) as f64,
            }
            .into(),
            MixerAction::SetPan {
                id: TrackId(n).into(),
                pan: 0.3 * (n as f64 - 902.0),
            }
            .into(),
        ];
        state = state.apply_all(&actions).expect("the song takes it");
    }
    // Named as its folder is: where Session looks.
    let name = folder.file_name().expect("a name").to_string_lossy();
    let file = folder.join(format!("{name}.session"));
    std::fs::write(&file, session_text::to_text(&state)).expect("the session is written");
    file
}

/// The song in `file`, as the app opens one.
fn opened(file: &Path) -> OpenChart {
    let state = session_text::from_text(&std::fs::read_to_string(file).expect("the file")).expect("a session");
    let mut chart = OpenChart::of_song("Song", state);
    chart.from = file.to_string_lossy().into_owned();
    chart
}

/// Every file under `folder`: its bytes and when it was written.
fn files(folder: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(folder).expect("the folder").flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let written = entry.metadata().and_then(|about| about.modified()).expect("its time");
            found.insert(path.clone(), (std::fs::read(&path).expect("the file"), written));
        }
    }
    found
}

#[test]
fn a_session_sounds_as_session_plays_it_and_nothing_is_written_near_it() {
    let (ours, sessions) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let file = session(ours.path());
    session(sessions.path());
    let before = files(ours.path());

    let engine = offline(RATE, 256);
    engine.open(sessions.path()).expect("Session opens it");
    let _ = engine.transport.execute(TransportAction::SetMetronome { on: false });
    engine.transport.execute(TransportAction::Play).expect("it plays");
    let as_session = listen(&engine, RATE, 5.0);
    assert!(loudest(&as_session) > 0.1, "it sounds");

    // The piano muted: the song's own tracks alone.
    let song = heard(&opened(&file)).expect("heard");
    assert!(song.has_tracks() && song.ends >= 4.5);
    let mut desk = desk(Path::new("no.signalpack"));
    desk.level(0.0);
    desk.follow(song.clone());
    desk.play(0.0);
    assert_eq!(listen(&desk.engine, RATE, 5.0), as_session, "sample for sample");
    assert!(desk.engine.session_folder().is_none(), "no session is opened");
    drop(desk);
    assert_eq!(files(ours.path()), before, "nothing in its folder is made, changed or touched");
}

#[test]
fn another_song_s_recording_of_the_same_name_is_its_own() {
    let folders = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let songs = folders.each_ref().map(|folder| session(folder.path()));
    // The second's bass is silence: under the same name, on the same track.
    for name in ["Bass", "Keys", "Click"] {
        tone(folders[1].path(), &format!("{name}.wav"), 0.0, 5.0);
    }
    let mut desk = desk(Path::new("no.signalpack"));
    desk.level(0.0);
    for (file, sounds) in songs.iter().zip([true, false]) {
        desk.follow(heard(&opened(file)).expect("heard"));
        desk.play(0.0);
        let loud = loudest(&listen(&desk.engine, RATE, 2.0));
        assert_eq!(loud > 0.05, sounds, "{}: {loud}", file.display());
    }
    // What the first was undone by is let go: a phone runs out of memory of it.
    let undo = || {
        desk.engine
            .project
            .execute(project::ProjectAction::History(project::HistoryAction::Undo))
    };
    assert!(undo().is_ok(), "the second's coming is one step");
    assert!(undo().is_err(), "and there's nothing before it");
}

#[test]
fn a_note_is_struck_with_nothing_written_and_only_on_the_piano() {
    let folder = tempfile::tempdir().unwrap();
    let mut song = heard(&opened(&session(folder.path()))).expect("heard");
    let armed = MixerAction::SetRecordArm {
        id: TrackId(901),
        armed: true,
    };
    song.song = std::sync::Arc::new(song.song.apply(&armed.into()).expect("armed"));
    let mut quiet = desk(Path::new("no.signalpack"));
    quiet.follow(song);
    let mixer = quiet.engine.project.state().mixer;
    assert!(mixer.strips().all(|(_, strip)| !strip.armed), "the song's own hear no keys");

    let Some(pack) = pack() else { return };
    let mut desk = desk(&pack);
    listen(&desk.engine, RATE, 0.1);
    desk.strike(vec![60]);
    assert!(loudest(&listen(&desk.engine, RATE, 0.3)) > 0.01, "struck, it sounds");
}

#[test]
fn how_the_piano_s_loading_goes_is_said() {
    let shared = std::sync::Arc::new(Shared::default());
    let player = EnginePlayer {
        asks: std::sync::mpsc::channel().0,
        shared: shared.clone(),
        theirs: None,
        wanted: Rc::default(),
    };
    let pack = Path::new("piano.signalpack");
    let tell = tell_piano(pack, &shared);
    tell(pack, Loading::Started);
    assert_eq!(player.silent().as_deref(), Some("The piano is loading"));
    tell(Path::new("another.signalpack"), Loading::Done);
    assert!(player.silent().is_some());
    tell(pack, Loading::Failed("cut short".into()));
    assert_eq!(player.silent().as_deref(), Some("The piano didn't load: cut short"));
    tell(pack, Loading::Done);
    assert_eq!(player.silent(), None);
}

/// An account's song: its session is Drive's, and its recordings come after.
#[test]
fn an_account_s_song_is_heard_whole_once_its_recordings_have_come() {
    let device = tempfile::tempdir().unwrap();
    let made = tempfile::tempdir().unwrap();
    let song = made.path().join("Tide");
    std::fs::create_dir_all(&song).unwrap();
    let file = session(&song);
    let mut theirs = opened(&file);
    theirs.from = "Studio/Songs/Tide/Tide.session".to_owned();
    let (drive, org) = (drive_access_fake::FakeDrive::new(), drive_access::OrgId("home".into()));
    drive.add_org(org.clone());
    drive.sign_in_as("someone");
    let put = |name: &str, from: &str| {
        let path = drive_access::DocPath::new(&format!("Studio/Songs/Tide/Media/{name}.wav")).unwrap();
        drive.put(&org, &path, std::fs::read(song.join(format!("Media/{from}.wav"))).unwrap());
    };
    for name in ["Bass", "Click", "Keys"] {
        put(name, name);
    }
    let account = keyflow_drive::Account::new(drive.clone(), org.clone());

    let sent = Rc::new(RefCell::new(None::<(PathBuf, Wanted)>));
    let (asks, asked) = std::sync::mpsc::channel();
    let shared = std::sync::Arc::new(Shared::default());
    let player = EnginePlayer {
        asks,
        shared: shared.clone(),
        theirs: Some(Theirs {
            folder: device.path().to_owned(),
            bring: Box::new({
                let sent = sent.clone();
                move |into, wanted| *sent.borrow_mut() = Some((into, wanted))
            }),
        }),
        wanted: Rc::default(),
    };
    let mut desk = desk(Path::new("no.signalpack"));
    let answer = |desk: &mut Desk| {
        for ask in asked.try_iter() {
            desk.answer(ask, &shared);
        }
    };
    // The second of the song from its first, from standing still.
    let second = |desk: &mut Desk| {
        desk.told(TransportAction::Stop);
        listen(&desk.engine, RATE, 0.1);
        desk.play(1.0);
        listen(&desk.engine, RATE, 1.0)
    };
    player.follow(&heard(&theirs).expect("heard"));
    let (into, wanted) = sent.borrow_mut().take().expect("they're sent for");
    let named = ["Bass", "Click", "Keys"].map(|name| format!("Studio/Songs/Tide/Media/{name}.wav"));
    assert_eq!(wanted.files, named);
    let coming = Coming {
        left: 3,
        here: 1 << 20,
        all: 5 << 20,
        ..Coming::default()
    };
    (wanted.tell)(&coming, false);
    assert_eq!(player.silent().as_deref(), Some("The recordings are coming: 1 of 5 MB"));
    answer(&mut desk);
    assert!(loudest(&second(&mut desk)) < 1e-6, "none is here yet");

    // The song edited meanwhile asks for nothing twice.
    player.follow(&heard(&theirs).expect("heard"));
    assert!(sent.borrow().is_none() && (wanted.still)());

    pollster::block_on(keyflow_web_assembly::recordings::bring(&account, &into, &wanted));
    assert_eq!(player.silent(), None);
    answer(&mut desk);
    let whole = second(&mut desk);
    let mut here = super::tests::desk(Path::new("no.signalpack"));
    here.follow(heard(&opened(&file)).expect("heard"));
    let own = second(&mut here);
    let apart = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(loudest(&own) > 0.1);
    assert!(apart(&own, &whole) < 1e-6, "{} apart from a folder's here", apart(&own, &whole));

    // Another song opened, and this one again: the first asking is over for
    // good, and a take rendered again meanwhile is the one heard.
    player.follow(&Heard::nothing());
    assert!(!(wanted.still)());
    put("Bass", "Keys");
    player.follow(&heard(&theirs).expect("heard"));
    let (into, again) = sent.borrow_mut().take().expect("asked for again");
    assert!((again.still)() && !(wanted.still)());
    pollster::block_on(keyflow_web_assembly::recordings::bring(&account, &into, &again));
    answer(&mut desk);
    let newer = second(&mut desk);
    assert!(apart(&newer, &whole) > 0.05, "the new take is heard");
}

#[test]
fn an_edit_is_heard_with_the_song_playing_on() {
    let folder = tempfile::tempdir().unwrap();
    let file = session(folder.path());
    let mut desk = desk(Path::new("no.signalpack"));
    let song = heard(&opened(&file)).expect("heard");
    desk.follow(song.clone());
    desk.play(0.0);
    listen(&desk.engine, RATE, 1.0);
    // Its bass taken away: what is left goes on from where it was.
    let mut edited = (*song.song).clone();
    edited = edited.apply(&ItemAction::RemoveItem { id: ItemId(901) }.into()).expect("removed");
    desk.follow(Heard {
        song: std::sync::Arc::new(edited.clone()),
        ..song
    });
    let at = seconds_at(&desk.engine.transport);
    assert!((at - 1.0).abs() < 0.05 && desk.engine.transport.state().playing, "at {at}");
    let state: ProjectState = desk.engine.project.state();
    assert_eq!(state.items.all(), edited.items.all());
    assert_eq!(state.mixer, edited.mixer);
}

#[test]
fn practised_slower_and_round_the_place_is_the_songs_and_it_stops_at_its_end() {
    let folder = tempfile::tempdir().unwrap();
    let file = session(folder.path());
    let song = heard(&opened(&file)).expect("heard");
    let mut desk = desk(Path::new("no.signalpack"));
    let slow = Practice::default().at(0.5);
    desk.follow(song.clone().practised(slow, None));
    desk.play(1.0);
    listen(&desk.engine, RATE, 1.0);
    let at = seconds_at(&desk.engine.transport);
    assert!((at - 1.5).abs() < 0.02, "a second at half speed is half a second of the song: {at}");

    desk.follow(song.clone().practised(Practice::default(), Some((1.0, 2.0))));
    for _ in 0..5 {
        listen(&desk.engine, RATE, 0.7);
        let at = seconds_at(&desk.engine.transport);
        assert!((0.99..=2.01).contains(&at), "round its loop: {at}");
    }
    desk.look(&Shared::default());
    assert!(desk.engine.transport.state().playing);

    desk.follow(song.clone().practised(Practice::default(), None));
    desk.play(song.ends - 0.5);
    listen(&desk.engine, RATE, 0.6 + RING_OUT);
    desk.look(&Shared::default());
    listen(&desk.engine, RATE, 0.1);
    assert!(!desk.engine.transport.state().playing, "the song ended");
}

#[test]
fn a_note_struck_sounds_for_a_moment_and_none_is_while_the_song_plays() {
    let Some(pack) = pack() else { return };
    let mut desk = desk(&pack);
    let chart = heard(&OpenChart::new("Struck", "Struck - Test\n#C 120bpm 4/4\n\nVS 1\nr\n"))
        .or_else(|_| heard(&OpenChart::new("Struck", "Struck - Test\n#C 120bpm 4/4\n\nVS 1\nC\n")))
        .expect("a chart");
    desk.follow(chart.practised(
        Practice {
            plays: Plays::Melody,
            ..Practice::default()
        },
        None,
    ));
    listen(&desk.engine, RATE, 0.1);
    desk.strike(vec![60, 64]);
    assert!(loudest(&listen(&desk.engine, RATE, 0.3)) > 0.01, "struck, it sounds");
    assert_eq!(seconds_at(&desk.engine.transport), 0.0, "the place stays");
    desk.until = Instant::now();
    desk.look(&Shared::default());
    assert!(desk.struck.is_empty(), "let go when its moment is over");
    listen(&desk.engine, RATE, 3.0);
    assert!(loudest(&listen(&desk.engine, RATE, 0.2)) < 1e-3, "and it has died away");

    desk.play(0.0);
    listen(&desk.engine, RATE, 2.5);
    desk.strike(vec![60]);
    assert!(desk.struck.is_empty(), "the song playing, nothing is struck");
}

#[test]
fn a_chart_s_recording_is_on_a_track_of_its_own_in_the_song() {
    // The recording a chart names is on a track of its own in the song played.
    let chart = OpenChart::new("Along", "Along - Test\n#C 120bpm 4/4\n\\media = \"take.wav\"\n\nVS 1\nC\n");
    let song = heard(&chart).expect("heard");
    let recordings: Vec<&Item> = song.song.items.all().iter().filter(|item| item.kind == audio_item::KIND).collect();
    assert_eq!(recordings.len(), 1);
    assert_eq!(
        song.song.tracks.get(recordings[0].track).map(|track| track.name.as_str()),
        Some("Reference")
    );
    assert!(song.ends < 10.0, "the song ends with its chart: {}", song.ends);
}

/// A song playing, one second in.
fn a_second_in() -> (Desk, Shared) {
    let mut desk = desk(Path::new("none"));
    desk.follow(heard(&OpenChart::new("Held", "Held - Test\n#G 96bpm 4/4\n\nVS 4\nG\nEm7\nCmaj7\nD\n")).expect("it plays"));
    desk.play(0.0);
    listen(&desk.engine, RATE, 1.0);
    assert!(desk.engine.transport.state().playing);
    (desk, Shared::default())
}

#[test]
fn a_call_holds_the_song_and_it_goes_on_from_there() {
    let (mut desk, shared) = a_second_in();
    desk.news(News::Taken, &shared);
    listen(&desk.engine, RATE, 0.1);
    assert!(!desk.engine.transport.state().playing);
    let held = lock(&shared.wanted).expect("the playhead stands where it was");
    assert!((held - 1.0).abs() < 0.05, "held at {held}");
    assert_eq!(lock(&shared.silent).as_deref(), Some(TAKEN));

    desk.news(News::GivenBack { resume: true }, &shared);
    listen(&desk.engine, RATE, 0.5);
    assert!(desk.engine.transport.state().playing);
    let now = seconds_at(&desk.engine.transport);
    assert!((now - held - 0.5).abs() < 0.05, "goes on at {now}");
    assert_eq!(*lock(&shared.silent), None);
}

#[test]
fn a_song_another_app_took_over_stays_stopped() {
    let (mut desk, shared) = a_second_in();
    // Taken and back between two looks.
    desk.news(News::GivenBack { resume: false }, &shared);
    listen(&desk.engine, RATE, 0.5);
    assert!(!desk.engine.transport.state().playing);
    assert_eq!(*lock(&shared.wanted), None);
    assert_eq!(*lock(&shared.silent), None);
}

#[test]
fn stopped_during_a_call_it_doesnt_go_on_after() {
    let (mut desk, shared) = a_second_in();
    desk.news(News::Taken, &shared);
    *lock(&shared.wanted) = None;
    desk.answer(super::Ask::Stop, &shared);
    desk.news(News::GivenBack { resume: true }, &shared);
    listen(&desk.engine, RATE, 0.5);
    assert!(!desk.engine.transport.state().playing);
}

#[test]
fn on_another_card_the_same_song_plays_at_the_same_level() {
    let folder = tempfile::tempdir().unwrap();
    let song = heard(&opened(&session(folder.path()))).expect("heard");
    let mut first = desk(Path::new("none"));
    first.level(0.0);
    first.follow(song);
    first.play(0.0);
    let on_the_first = listen(&first.engine, RATE, 2.0);
    assert!(loudest(&on_the_first) > 0.1, "it sounds");

    let mut next = first.moved_to(offline(RATE, 256), Path::new("none"));
    assert!(next.piano.muted && !next.cardless);
    assert!(!next.engine.transport.state().playing, "until it's asked");
    next.play(0.0);
    assert_eq!(listen(&next.engine, RATE, 2.0), on_the_first);
}

#[test]
fn a_card_that_asks_for_nothing_is_gone() {
    let (mut desk, _) = a_second_in();
    let now = Instant::now();
    assert!(!desk.lost_its_card(now), "it has just asked");
    assert!(!desk.lost_its_card(now + GONE / 2));
    listen(&desk.engine, RATE, 0.1);
    assert!(!desk.lost_its_card(now + GONE), "it asked again");
    assert!(desk.lost_its_card(now + GONE * 2));

    desk.told(TransportAction::Stop);
    listen(&desk.engine, RATE, 0.1);
    assert!(!desk.lost_its_card(now + GONE * 3));
    assert!(desk.lost_its_card(now + GONE * 4), "whether a song plays or not");

    desk.cardless = true;
    assert!(!desk.lost_its_card(now + GONE * 9), "there's none to lose");
}

/// The song every app is heard on, with all a song can have.
#[test]
fn a_song_with_all_a_song_can_have_sounds_as_session_plays_it() {
    let (ours, sessions) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let file = song_fixture::write_song(ours.path(), &song_fixture::Part::ALL);
    song_fixture::write_song(sessions.path(), &song_fixture::Part::ALL);
    let engine = offline(song_fixture::RATE, 256);
    engine.open(sessions.path()).expect("Session opens it");
    let _ = engine.transport.execute(TransportAction::SetMetronome { on: false });
    engine.transport.execute(TransportAction::Play).expect("it plays");
    let as_session = listen(&engine, song_fixture::RATE, 4.0);
    assert!(loudest(&as_session) > 0.1, "it sounds");

    let mut desk = desk(Path::new("no.signalpack"));
    desk.level(0.0);
    desk.follow(heard(&opened(&file)).expect("heard"));
    desk.play(0.0);
    let apart = listen(&desk.engine, song_fixture::RATE, 4.0)
        .iter()
        .zip(&as_session)
        .map(|(ours, session)| (ours - session).abs())
        .fold(0.0, f32::max);
    assert!(apart < 1e-6, "{apart} from Session's");
}
