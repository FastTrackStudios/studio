use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use setlist::{Details, NotHere, SetlistAction, SetlistError, SetlistId};
use setlist_fake::MemoryStore;
use song::{LibraryAction, Song, SongId};
use song_key::{Key, KeyChange, SongKeyAction};

use transport::{TransportAction, TransportState};

use super::*;

const RATE: u32 = 48_000;

/// A song's session: a track holding one item `seconds` long, in `key`.
fn session(seconds: f64, key: Option<Key>) -> ProjectState {
    let text = format!(
        r#"{{"tracks": [{{"id": 1, "name": "Drums"}}],
            "items": [{{"id": 1, "track": 1, "kind": "audio", "position": 0, "length": {seconds}, "data": {{"source": "a.wav"}}}}]}}"#
    );
    let project: ProjectState = serde_json::from_str(&text).unwrap();
    match key {
        Some(key) => project
            .apply(&ProjectAction::SongKey(SongKeyAction::SetKeyChange {
                change: KeyChange { at: 0.0, key },
            }))
            .unwrap(),
        None => project,
    }
}

#[derive(Default)]
struct Room {
    /// Each folder's session, as it was saved.
    sessions: BTreeMap<String, ProjectState>,
    /// The folder open, and the project as it is now.
    open: Option<(String, ProjectState)>,
    /// Where the transport is, and whether it plays.
    at: (f64, bool),
    looping: bool,
    /// Stop is pressed while a song opens.
    stopped_opening: bool,
    log: Vec<String>,
    hearing: Hearing,
    /// Where the set stands: the folders from there on.
    coming: Vec<String>,
    holding: Holding,
    /// The transport by its own rule, on the engine's clock, when a test
    /// looks at the moves within a song.
    rolling: Option<(TransportState, u64)>,
    /// The bars counted in, and the stop's fade.
    counted: Option<(f64, f64)>,
    fade: Option<u64>,
    /// The stems over the song's mix, and what was asked of the pad.
    stems: Vec<setlist::StemMix>,
    patches: Vec<setlist::PatchOverride>,
    /// The song's timecode, and whether it waits for the song to land.
    timecode: Option<(setlist::SongTimecode, bool)>,
    pads: Vec<String>,
}

impl Room {
    fn transport(&mut self, action: TransportAction) -> Result<(), String> {
        if let Some((state, clock)) = &mut self.rolling {
            *state = state.apply(action, *clock).map_err(|why| why.to_string())?;
        }
        Ok(())
    }
}

/// The engine, in memory: a session per folder, a transport that only
/// says where it is.
#[derive(Clone, Default)]
struct FakeEngine(Arc<Mutex<Room>>);

impl FakeEngine {
    fn room(&self) -> std::sync::MutexGuard<'_, Room> {
        self.0.lock().unwrap()
    }
}

impl Engine for FakeEngine {
    fn load(&self, folder: &Path) -> Result<(), String> {
        let mut room = self.room();
        let folder = folder.display().to_string();
        let project = room
            .sessions
            .get(&folder)
            .cloned()
            .ok_or_else(|| format!("no session in {folder}"))?;
        room.log.push(format!("load {folder}"));
        // The song left is kept as it was left.
        if let Some((left, project)) = room.open.take() {
            room.sessions.insert(left, project);
        }
        room.open = Some((folder, project));
        room.at.1 &= !room.stopped_opening;
        Ok(())
    }

    fn is_open(&self, folder: &Path) -> bool {
        self.room().open.as_ref().is_some_and(|(open, _)| Path::new(open) == folder)
    }

    fn project(&self) -> ProjectState {
        self.room().open.as_ref().map(|(_, project)| project.clone()).unwrap_or_default()
    }

    fn change(&self, actions: Vec<ProjectAction>) -> Result<(), String> {
        let mut room = self.room();
        let (_, project) = room.open.as_mut().ok_or("nothing open")?;
        for action in &actions {
            *project = project.apply(action).map_err(|why| why.to_string())?;
        }
        room.log.push(format!("change {}", actions.len()));
        Ok(())
    }

    fn locate(&self, seconds: f64, play: bool) -> Result<(), String> {
        let mut room = self.room();
        room.transport(TransportAction::SeekNow { seconds })?;
        if play {
            let _ = room.transport(TransportAction::Play);
        }
        room.at = (seconds, play || room.at.1);
        room.log
            .push(format!("locate {seconds} {}", if play { "play" } else { "" }).trim_end().into());
        Ok(())
    }

    fn stop(&self) {
        let mut room = self.room();
        room.at.1 = false;
        let _ = room.transport(TransportAction::Stop);
        room.log.push("stop".into());
    }

    fn playing(&self) -> bool {
        let room = self.room();
        room.rolling
            .map_or(room.at.1, |(state, clock)| state.left_by(clock).unwrap_or(state).playing)
    }

    fn playhead(&self) -> Option<Playhead> {
        let (state, clock) = self.room().rolling?;
        let seconds = |at: time::Samples| at.0 as f64 / f64::from(RATE);
        Some(Playhead {
            clock,
            seconds: seconds(state.position_at(clock)),
            rate: state
                .locating
                .filter(|locate| clock >= locate.at)
                .and_then(|locate| locate.rate)
                .unwrap_or(state.play_rate),
            round: state
                .loop_range
                .filter(|_| state.looping)
                .map(|range| (seconds(range.start), seconds(range.end))),
            moving: state.locating.is_some_and(|locate| clock < locate.at),
            margin: 2 * transport::DECLICK_FRAMES,
        })
    }

    fn go_round(&self, stretch: Option<(f64, f64)>) -> Result<(), String> {
        let mut room = self.room();
        if let Some((start, end)) = stretch {
            room.transport(TransportAction::SetLoopRange { start, end })?;
        }
        room.transport(TransportAction::SetLooping { on: stretch.is_some() })
    }

    fn locate_at(&self, seconds: f64, at: u64) -> Result<(), String> {
        self.room().transport(TransportAction::LocateAt { seconds, at })
    }

    fn stop_at(&self, at: u64, fade: u64) -> Result<(), String> {
        let mut room = self.room();
        room.fade = Some(fade);
        room.transport(TransportAction::StopAt { at })
    }

    fn call_off(&self) {
        let _ = self.room().transport(TransportAction::CancelSeek);
    }

    fn count(&self, span: Option<(f64, f64)>) {
        self.room().counted = span;
    }

    fn mix_stems(&self, stems: &[setlist::StemMix]) {
        self.room().stems = stems.to_vec();
    }

    fn play_timecode(&self, start: Option<setlist::SongTimecode>, comes: bool) {
        self.room().timecode = start.map(|start| (start, comes));
    }

    fn play_patches(&self, patches: &[setlist::PatchOverride]) {
        self.room().patches = patches.to_vec();
    }

    fn play_pad(&self, file: &Path, at: u64, fade: u64) -> Result<(), String> {
        self.room().pads.push(format!("{} at {at} over {fade}", file.display()));
        Ok(())
    }

    fn stop_pad(&self, at: u64, fade: u64) {
        self.room().pads.push(format!("off at {at} over {fade}"));
    }

    fn set_speed(&self, rate: f64, at: u64) -> Result<(), String> {
        self.room().transport(TransportAction::SetPlayRateAt { rate, at })
    }

    fn leave_song(&self) {
        self.room().looping = false;
    }

    fn rate(&self) -> u32 {
        RATE
    }

    fn prepare(&self, folders: &[std::path::PathBuf]) {
        let folders: Vec<String> = folders.iter().map(|folder| folder.display().to_string()).collect();
        self.room().log.push(format!("prepare {}", folders.join(" ")));
    }

    fn stands_at(&self, coming: &[std::path::PathBuf]) {
        self.room().coming = coming.iter().map(|folder| folder.display().to_string()).collect();
    }

    fn prepare_song(&self, folder: &Path) -> Result<(), NoRoom> {
        let mut room = self.room();
        let has = room.holding.budget;
        if has < 10 {
            return Err(NoRoom { needs: 10, has });
        }
        room.holding.songs.push(HeldSong {
            folder: folder.to_path_buf(),
            bytes: Some(10),
            prepared: Prepared::Ready { missing: 0 },
        });
        Ok(())
    }

    fn release_song(&self, folder: &Path) {
        self.room().holding.songs.retain(|held| held.folder != folder);
    }

    fn set_memory_budget(&self, bytes: Option<u64>) {
        self.room().holding.budget = bytes.unwrap_or(100);
    }

    fn holding(&self) -> Holding {
        self.room().holding.clone()
    }

    fn prepare_more(&self, folders: &[std::path::PathBuf]) {
        let folders: Vec<String> = folders.iter().map(|folder| folder.display().to_string()).collect();
        self.room().log.push(format!("prepare more {}", folders.join(" ")));
    }

    fn hear(&self, by: Hearing) {
        let mut room = self.room();
        room.hearing = by;
        room.log.push(format!("hear {by:?}"));
    }

    fn hearing(&self) -> Hearing {
        self.room().hearing
    }
}

fn id() -> SetlistId {
    SetlistId("sunday".into())
}

/// Three songs a second, two seconds and a second long, the second in D,
/// a section first and a song not here third; the engine and the store.
fn sunday() -> (Performer<FakeEngine>, FakeEngine) {
    let store = MemoryStore::new();
    let songs = [("One", 1.0), ("Two", 2.0), ("Missing", 1.0), ("Three", 1.0)];
    let engine = FakeEngine::default();
    for (title, seconds) in songs {
        let song = Song {
            key: Some(Key::major(4)),
            ..Song::titled(title)
        };
        store.change_library(LibraryAction::PutSong { song, folder: None }).unwrap();
        if title != "Missing" {
            engine.room().sessions.insert(format!("/{title}"), session(seconds, None));
        }
    }
    store
        .execute(SetlistAction::CreateSetlist {
            id: id(),
            name: "Sunday".into(),
            details: Details::default(),
        })
        .unwrap();
    let pieces = [
        Piece::Section { name: "Top Set".into() },
        Piece::song(SongId("one".into()), ""),
        Piece::Song {
            song: SongId("two".into()),
            title: String::new(),
            artist: None,
            arrangement: None,
            key: Some(Key::major(2)),
            tempo: None,
            part: None,
            plan: setlist::SongPlan {
                capo: 2,
                ..setlist::SongPlan::default()
            },
        },
        Piece::song(SongId("missing".into()), ""),
        Piece::song(SongId("three".into()), ""),
    ];
    for piece in pieces {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id(),
                piece,
                at: None,
            })
            .unwrap();
    }
    // The missing song's library entry goes: it isn't in the library here.
    store
        .change_library(LibraryAction::RemoveSong {
            id: SongId("missing".into()),
        })
        .unwrap();
    let store: SetlistStoreRef = Arc::new(store);
    (Performer::new(engine.clone(), store), engine)
}

fn open(performer: &Performer<FakeEngine>) {
    performer.perform(PerformAction::OpenSetlist { setlist: id(), from: None }).unwrap();
}

fn current(performer: &Performer<FakeEngine>) -> u64 {
    performer.performance().unwrap().current.0
}

fn loaded(engine: &FakeEngine) -> String {
    engine.room().open.as_ref().unwrap().0.clone()
}

/// A song opened by hand while the set is open: going back to the set's
/// song loads it. Taken for still loaded, the set's key change and its
/// playback went into the song opened by hand.
#[test]
fn a_song_of_the_set_is_loaded_again_after_another_was_opened_by_hand() {
    let (performer, engine) = sunday();
    open(&performer);
    let by_hand = session(9.0, Some(Key::major(7)));
    engine.room().open = Some(("/Elsewhere".into(), by_hand));
    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    assert_eq!(loaded(&engine), "/One");
}

#[test]
fn opening_loads_the_first_song_that_is_here_and_doesnt_play() {
    let (performer, engine) = sunday();
    open(&performer);
    assert_eq!(current(&performer), 2);
    assert_eq!(loaded(&engine), "/One");
    assert!(!engine.room().at.1);
    let followed = performer.followed().unwrap();
    assert_eq!(
        (followed.entry, followed.song.0.as_str(), followed.folder.as_str()),
        (EntryId(2), "one", "/One")
    );
    assert_eq!(followed.key, Some(Key::major(4)), "the song's own key");
    assert_eq!(performer.performance().unwrap().playable, vec![EntryId(2), EntryId(3), EntryId(5)]);
}

/// Opened, the first song is loaded, then the engine is asked to make
/// every song that's here ready (a song not here is left out).
#[test]
fn opening_asks_the_engine_to_make_every_song_here_ready_after_the_first_is_loaded() {
    let (performer, engine) = sunday();
    open(&performer);
    let log = engine.room().log.clone();
    let load = log.iter().position(|line| line == "load /One").expect("the first song loaded");
    let prepare = log
        .iter()
        .position(|line| line.starts_with("prepare"))
        .expect("asked to make the songs ready");
    assert!(load < prepare, "{log:?}");
    assert_eq!(log[prepare], "prepare /One /Two /Three");
}

#[test]
fn a_song_is_played_in_its_entry_s_key() {
    let (performer, engine) = sunday();
    open(&performer);
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!(loaded(&engine), "/Two");
    // The session had no key: the song's own (E) is set, then moved to D.
    let key = engine.project().key.key().unwrap();
    assert_eq!(key.root, 2);
    assert_eq!(performer.followed().unwrap().key, Some(Key::major(2)));
    assert_eq!(
        performer.followed().unwrap().plan.capo,
        2,
        "the date's choices, for whoever serves them"
    );
}

#[test]
fn with_roll_on_the_next_song_takes_over_on_the_frame_the_first_ends() {
    let (performer, engine) = sunday();
    open(&performer);
    performer.perform(PerformAction::SetLive { on: true }).unwrap();
    performer.perform(PerformAction::PlaySetlist).unwrap();
    assert_eq!(performer.next_boundary(), Some(u64::from(RATE)), "song one is a second long");
    // Rendered in blocks that don't land on the boundary: it still does.
    let mut rendered = Vec::new();
    performer
        .render(0, 2 * u64::from(RATE), |frames| {
            rendered.push(frames);
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(rendered[0], u64::from(RATE), "the render stops on the hand-over's frame");
    let state = performer.state();
    let playing = state.playing.unwrap();
    assert_eq!(
        (playing.song, playing.since),
        (PlayingId(3), u64::from(RATE)),
        "song two since frame 48,000"
    );
    assert_eq!(current(&performer), 3);
    assert_eq!(loaded(&engine), "/Two");
    assert!(engine.room().at.1, "playing");
    // Song two is two seconds: song three (past the missing one) is queued at its end.
    assert_eq!(state.queued.map(|q| q.song), Some(PlayingId(5)));
    assert_eq!(performer.next_boundary(), Some(3 * u64::from(RATE)));
    performer
        .render(2 * u64::from(RATE), u64::from(RATE) * 3 / 2, |_| Ok::<(), ()>(()))
        .unwrap();
    assert_eq!(current(&performer), 5);
    assert_eq!(performer.state().playing.unwrap().since, 3 * u64::from(RATE));
    assert_eq!(performer.next_boundary(), None, "the last song: nothing after it");
}

#[test]
fn without_roll_on_the_song_ends_and_nothing_follows() {
    let (performer, _) = sunday();
    open(&performer);
    // On by default: turned off.
    performer.perform(PerformAction::SetLive { on: false }).unwrap();
    performer.perform(PerformAction::PlaySetlist).unwrap();
    assert_eq!(performer.next_boundary(), None);
    performer.render(0, 2 * u64::from(RATE), |_| Ok::<(), ()>(())).unwrap();
    assert_eq!(current(&performer), 2);
}

#[test]
fn a_segue_rolls_on_even_with_roll_on_off() {
    let (performer, _) = sunday();
    // Entry 2 segues into the next.
    let store = &performer.store;
    store
        .execute(SetlistAction::SetEntryTransition {
            setlist: id(),
            entry: EntryId(2),
            transition: Transition::Segue,
        })
        .unwrap();
    open(&performer);
    performer.perform(PerformAction::PlaySetlist).unwrap();
    assert_eq!(performer.next_boundary(), Some(u64::from(RATE)));
}

#[test]
fn next_previous_and_go_to_load_the_song_and_play_it_from_its_start_when_playing() {
    let (performer, engine) = sunday();
    open(&performer);
    performer.perform(PerformAction::GoToSong { entry: EntryId(5) }).unwrap();
    assert_eq!(loaded(&engine), "/Three");
    assert!(!engine.room().at.1, "not playing: only loaded");
    performer.perform(PerformAction::PlaySetlist).unwrap();
    performer.advance_to(1000).unwrap();
    performer.perform(PerformAction::PreviousSong).unwrap();
    assert_eq!(loaded(&engine), "/Two", "the missing song is stepped over");
    let playing = performer.state().playing.unwrap();
    assert_eq!((playing.song, playing.since), (PlayingId(3), 1000), "from its start, now");
    assert_eq!(engine.room().at, (0.0, true));
    assert_eq!(
        performer.perform(PerformAction::GoToSong { entry: EntryId(1) }),
        Err(PerformError::NotASong { entry: EntryId(1) })
    );
    assert_eq!(
        performer.perform(PerformAction::GoToSong { entry: EntryId(4) }),
        Err(PerformError::NotHere {
            entry: EntryId(4),
            why: NotHere::NotInLibrary
        })
    );
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!(performer.perform(PerformAction::NextSong), Err(PerformError::AtTheEnd));
}

#[test]
fn stopping_calls_off_the_hand_over_and_closing_closes() {
    let (performer, engine) = sunday();
    open(&performer);
    performer.perform(PerformAction::SetLive { on: true }).unwrap();
    performer.perform(PerformAction::PlaySetlist).unwrap();
    performer.perform(PerformAction::StopSetlist).unwrap();
    assert_eq!(performer.state(), SetState::default());
    assert!(!engine.room().at.1);
    performer.perform(PerformAction::CloseSetlist).unwrap();
    assert_eq!(performer.performance(), None);
    assert_eq!(performer.followed(), None);
    assert_eq!(performer.perform(PerformAction::NextSong), Err(PerformError::NothingOpen));
}

/// The soundcheck song left playing from the transport (never the set's
/// Play): the set opened over it doesn't come out of the speakers.
#[test]
fn a_set_opened_over_a_song_played_at_the_transport_waits_for_play() {
    let (performer, engine) = sunday();
    open(&performer);
    engine.room().at = (0.5, true);
    open(&performer);
    assert_eq!(engine.room().at, (0.0, false));
}

#[test]
fn opening_a_setlist_that_isnt_there_is_refused() {
    let (performer, _) = sunday();
    assert_eq!(
        performer.perform(PerformAction::OpenSetlist {
            setlist: SetlistId("nope".into()),
            from: None
        }),
        Err(PerformError::Setlist(SetlistError::NoSuchSetlist {
            setlist: SetlistId("nope".into())
        }))
    );
}

#[test]
fn reference_mode_is_the_engine_s_saved_with_the_setlist_and_changes_no_song() {
    let (performer, engine) = sunday();
    open(&performer);
    let song = engine.project();
    engine.room().log.clear();
    performer.perform(PerformAction::Hear { by: Hearing::Reference }).unwrap();
    assert_eq!(
        engine.room().log,
        ["hear Reference", "prepare /One /Two /Three"],
        "heard, and every song made ready again"
    );
    assert_eq!(engine.project(), song, "no step in the song's history");
    assert_eq!(performer.performance().unwrap().hearing, Hearing::Reference);
    let saved = performer.store.setlists().get(&id()).map(|setlist| setlist.details.hear);
    assert_eq!(saved, Some(Hearing::Reference), "saved with the setlist");
    engine.room().log.clear();
    performer.perform(PerformAction::Hear { by: Hearing::Reference }).unwrap();
    assert!(engine.room().log.is_empty(), "already so: nothing made again");
    // Reopened (another Studio, or after a restart): it opens in it.
    let fresh = Performer::new(FakeEngine::default(), performer.store.clone());
    fresh.engine().room().sessions = engine.room().sessions.clone();
    open(&fresh);
    assert_eq!(
        (fresh.performance().unwrap().hearing, fresh.engine().hearing()),
        (Hearing::Reference, Hearing::Reference)
    );
    // Switched back: as each session says, and saved so.
    performer.perform(PerformAction::Hear { by: Hearing::Stems }).unwrap();
    assert_eq!(
        (
            engine.hearing(),
            performer.store.setlists().get(&id()).map(|setlist| setlist.details.hear)
        ),
        (Hearing::Stems, Some(Hearing::Stems))
    );
}

#[test]
fn how_a_set_is_heard_is_saved_with_what_was_changed_since_it_was_opened_kept() {
    let (performer, _) = sunday();
    open(&performer);
    let mut details = performer.store.setlists().get(&id()).unwrap().details.clone();
    details.venue = "Main hall".into();
    let changed = SetlistAction::SetDetails { setlist: id(), details };
    performer.store.execute(changed).unwrap();
    performer.perform(PerformAction::Hear { by: Hearing::Reference }).unwrap();
    let kept = performer.store.setlists().get(&id()).unwrap().details.clone();
    assert_eq!((kept.venue.as_str(), kept.hear), ("Main hall", Hearing::Reference));
}

#[test]
fn a_song_twice_in_a_set_is_in_its_own_key_again_where_the_set_names_none() {
    let (performer, engine) = sunday();
    let again = SetlistAction::AddEntry {
        setlist: id(),
        piece: Piece::song(SongId("two".into()), ""),
        at: Some(3),
    };
    performer.store.execute(again).unwrap();
    open(&performer);
    let key = || engine.project().key.key().unwrap().root;
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!((loaded(&engine).as_str(), key()), ("/Two", 2), "as the set has it");
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!((loaded(&engine).as_str(), key()), ("/Two", 4), "its own");
    performer.perform(PerformAction::PreviousSong).unwrap();
    assert_eq!(key(), 2);
}

#[test]
fn a_setlist_opened_while_the_engine_hears_references_is_heard_so() {
    let (performer, engine) = sunday();
    engine.hear(Hearing::Reference);
    open(&performer);
    assert_eq!(
        performer.performance().unwrap().hearing,
        Hearing::Reference,
        "the launch flag's reference mode kept"
    );
    assert_eq!(engine.hearing(), Hearing::Reference);
}

#[test]
fn a_song_come_back_to_is_in_its_own_key_where_the_set_names_none() {
    let (performer, engine) = sunday();
    let again = SetlistAction::AddEntry {
        setlist: id(),
        piece: Piece::song(SongId("two".into()), ""),
        at: Some(4),
    };
    performer.store.execute(again).unwrap();
    open(&performer);
    let key = || engine.project().key.key().unwrap().root;
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!((loaded(&engine).as_str(), key()), ("/Two", 2), "as the set has it");
    let three = performer.performance().unwrap().playable[3];
    performer.perform(PerformAction::GoToSong { entry: three }).unwrap();
    assert_eq!(loaded(&engine), "/Three");
    performer.perform(PerformAction::PreviousSong).unwrap();
    assert_eq!((loaded(&engine).as_str(), key()), ("/Two", 4), "its own, with another song between");
}

#[test]
fn a_key_changed_in_the_set_reaches_the_song_open_unless_it_plays() {
    let (performer, engine) = sunday();
    open(&performer);
    performer.perform(PerformAction::NextSong).unwrap();
    let key = || engine.project().key.key().unwrap().root;
    let name = |key: Option<Key>| {
        let entry = performer.performance().unwrap().current;
        let setlist = id();
        performer.store.execute(SetlistAction::SetEntryKey { setlist, entry, key }).unwrap();
        performer.take_edits().unwrap();
    };
    assert_eq!(key(), 2, "as the set had it");
    name(Some(Key::major(5)));
    assert_eq!(key(), 5, "as the set has it now");
    name(None);
    assert_eq!(key(), 4, "the song's own again");
    performer.perform(PerformAction::PlaySetlist).unwrap();
    name(Some(Key::major(7)));
    assert_eq!(key(), 4, "never while the band plays");
    performer.perform(PerformAction::StopSetlist).unwrap();
    assert!(performer.is_edited());
    performer.take_edits().unwrap();
    assert_eq!((key(), performer.is_edited()), (7, false));
}

#[test]
fn a_set_deleted_while_it_plays_plays_on() {
    let (performer, engine) = sunday();
    open(&performer);
    performer.perform(PerformAction::PlaySetlist).unwrap();
    performer.store.execute(SetlistAction::DeleteSetlist { setlist: id() }).unwrap();
    assert_eq!(performer.next_folder(), Some("/Two".into()));
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!(loaded(&engine), "/Two");
}

#[test]
fn a_song_put_in_the_place_of_the_one_playing_is_next_and_made_ready() {
    let (performer, engine) = sunday();
    let song = Song::titled("New");
    performer
        .store
        .change_library(LibraryAction::PutSong { song, folder: None })
        .unwrap();
    engine.room().sessions.insert("/New".into(), session(1.0, None));
    open(&performer);
    performer.perform(PerformAction::PlaySetlist).unwrap();
    let playing = performer.performance().unwrap().current;
    let edit = |action| {
        performer.store.execute(action).unwrap();
        performer.take_edits().unwrap();
    };
    edit(SetlistAction::RemoveEntry {
        setlist: id(),
        entry: playing,
    });
    edit(SetlistAction::AddEntry {
        setlist: id(),
        piece: Piece::song(SongId("new".into()), ""),
        at: Some(1),
    });
    // Edited again, asked for once.
    performer.take_edits().unwrap();
    let readied = || engine.room().log.iter().filter(|line| *line == "prepare more /New").count();
    assert_eq!((readied(), performer.is_edited()), (1, false));
    assert_eq!(performer.next_folder(), Some("/New".into()));
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!(loaded(&engine), "/New");
}

#[test]
fn a_song_twice_in_two_keys_says_the_second_moves_it() {
    let (performer, _) = sunday();
    let again = |key| SetlistAction::AddEntry {
        setlist: id(),
        piece: Piece::Song {
            song: SongId("three".into()),
            title: String::new(),
            artist: None,
            arrangement: None,
            key,
            tempo: None,
            part: None,
            plan: setlist::SongPlan::default(),
        },
        at: None,
    };
    performer.store.execute(again(Some(Key::major(7)))).unwrap();
    open(&performer);
    assert!(!performer.next_moves_the_key(), "another session");
    let three = performer.performance().unwrap().playable[2];
    performer.perform(PerformAction::GoToSong { entry: three }).unwrap();
    assert!(performer.next_moves_the_key());
    performer.perform(PerformAction::NextSong).unwrap();
    assert!(!performer.next_moves_the_key(), "the last");
}

#[test]
fn a_set_opened_again_after_another_project_loads_its_song() {
    let (performer, engine) = sunday();
    open(&performer);
    performer.perform(PerformAction::CloseSetlist).unwrap();
    engine.load(Path::new("/Three")).unwrap();
    open(&performer);
    assert_eq!(loaded(&engine), "/One");
}

#[test]
fn a_song_s_loop_ends_with_it() {
    let (performer, engine) = sunday();
    open(&performer);
    engine.room().looping = true;
    performer.perform(PerformAction::PlaySetlist).unwrap();
    assert!(engine.room().looping, "the same song: its loop stays");
    performer.perform(PerformAction::NextSong).unwrap();
    assert!(!engine.room().looping);
}

#[test]
fn next_after_the_transport_was_stopped_starts_nothing() {
    let (performer, engine) = sunday();
    open(&performer);
    performer.perform(PerformAction::PlaySetlist).unwrap();
    engine.stop();
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!((loaded(&engine).as_str(), engine.playing()), ("/Two", false));
    performer.perform(PerformAction::PlaySetlist).unwrap();
    assert!(engine.playing(), "and the set plays again when asked");
}

#[test]
fn next_goes_past_a_song_that_wont_open() {
    let (performer, engine) = sunday();
    engine.room().sessions.remove("/Two");
    open(&performer);
    assert!(matches!(
        performer.perform(PerformAction::NextSong),
        Err(PerformError::Stage { .. })
    ));
    assert_eq!(loaded(&engine), "/One", "said once, the song open stays");
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!(loaded(&engine), "/Three");

    // Opened again, its session there now: nothing is held against it.
    performer.perform(PerformAction::PreviousSong).unwrap_err();
    engine.room().sessions.insert("/Two".into(), session(1.0, None));
    open(&performer);
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!(loaded(&engine), "/Two");
}

#[test]
fn with_the_song_playing_taken_out_next_is_the_one_after_it() {
    let (performer, engine) = sunday();
    open(&performer);
    let remove = |entry| {
        performer
            .store
            .execute(SetlistAction::RemoveEntry { setlist: id(), entry })
            .unwrap();
    };
    remove(EntryId(2));
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!(loaded(&engine), "/Two", "not the one after that");
    performer.perform(PerformAction::NextSong).unwrap();
    remove(EntryId(5));
    assert_eq!(performer.perform(PerformAction::NextSong), Err(PerformError::AtTheEnd));
}

// ── set playback's promises, kept by the performer ──────────────────────

fn bare() -> Performer<FakeEngine> {
    Performer::new(FakeEngine::default(), Arc::new(MemoryStore::new()))
}

set_playback_conformance::suite!(bare, |performer: &Performer<FakeEngine>, frames: u64| {
    let now = SetPlayback::now(performer);
    performer.advance_to(now + frames).unwrap();
});

// ── songs held ready ────────────────────────────────────────────────────

#[test]
fn the_engine_is_told_where_the_set_stands_as_it_goes_on() {
    let (performer, engine) = sunday();
    open(&performer);
    let all = engine.room().coming.clone();
    assert_eq!(
        all.first().map(String::as_str),
        Some(loaded(&engine).as_str()),
        "from the song open"
    );
    performer.perform(PerformAction::NextSong).unwrap();
    assert_eq!(engine.room().coming, all[1..], "from the next");
}

#[test]
fn a_song_is_held_and_let_go_by_name_inside_the_budget() {
    let (performer, engine) = sunday();
    open(&performer);
    let two = PlayingId(3);
    let ready = |performer: &Performer<FakeEngine>| {
        let prepared = performer.prepared();
        prepared
            .songs
            .iter()
            .find(|song| song.song == two)
            .cloned()
            .expect("a song of the set")
            .prepared
    };
    performer.execute(SetAction::SetMemoryBudget { bytes: Some(5) }).unwrap();
    assert_eq!(
        performer.execute(SetAction::PrepareSong { song: two }),
        Err(SetError::OverBudget { needs: 10, has: 5 })
    );
    assert_eq!(ready(&performer), Prepared::Waiting);
    assert_eq!(
        performer.execute(SetAction::ReleaseSong { song: two }),
        Err(SetError::NotPrepared { song: two })
    );
    performer.execute(SetAction::SetMemoryBudget { bytes: None }).unwrap();
    performer.execute(SetAction::PrepareSong { song: two }).unwrap();
    assert_eq!(ready(&performer), Prepared::Ready { missing: 0 });
    performer.execute(SetAction::ReleaseSong { song: two }).unwrap();
    assert_eq!(ready(&performer), Prepared::Waiting);

    // The song open plays: it isn't let go.
    let one = PlayingId(current(&performer));
    assert_eq!(
        performer.execute(SetAction::ReleaseSong { song: one }),
        Err(SetError::StillSounding { song: one })
    );
    assert!(engine.room().holding.songs.is_empty());
}

// ── set playback's actions, done in the engine ──────────────────────────

#[test]
fn set_actions_load_play_queue_and_stop_the_setlist_s_songs() {
    let (performer, engine) = sunday();
    open(&performer);
    performer
        .execute(SetAction::PlaySong {
            song: PlayingId(3),
            from: 0.5,
        })
        .unwrap();
    assert_eq!(loaded(&engine), "/Two", "the entry's song loaded");
    assert_eq!(engine.room().at, (0.5, true), "playing from where it was asked");
    assert_eq!(current(&performer), 3, "the performance follows");
    assert_eq!(
        engine.room().open.as_ref().unwrap().1.key.key().map(|key| key.root),
        Some(Key::major(2).root),
        "in its entry's key"
    );
    // Song two is two seconds: from 0.5 s it ends 1.5 s on.
    performer
        .execute(SetAction::QueueSong {
            song: PlayingId(5),
            at: 2.0,
        })
        .unwrap();
    performer.render(0, 2 * u64::from(RATE), |_| Ok::<(), ()>(())).unwrap();
    assert_eq!(loaded(&engine), "/Three", "handed over");
    assert_eq!(
        performer.state().playing.map(|playing| playing.since),
        Some(u64::from(RATE) * 3 / 2)
    );
    performer.execute(SetAction::StopSong).unwrap();
    assert!(!engine.room().at.1, "stopped");
    assert_eq!(performer.state(), SetState::default());
}

#[test]
fn a_song_the_set_cant_load_is_refused_and_nothing_plays() {
    let (performer, engine) = sunday();
    open(&performer);
    for song in [1, 4, 99] {
        assert_eq!(
            performer.execute(SetAction::PlaySong {
                song: PlayingId(song),
                from: 0.0
            }),
            Err(SetError::NotHere { song: PlayingId(song) }),
            "entry {song}"
        );
    }
    assert_eq!(performer.state(), SetState::default());
    assert!(!engine.room().at.1);
    assert_eq!(current(&performer), 2, "still on the first song");
}

#[test]
fn with_no_setlist_the_song_is_the_project_open() {
    let performer = bare();
    performer
        .execute(SetAction::PlaySong {
            song: PlayingId(7),
            from: 1.0,
        })
        .unwrap();
    assert_eq!(performer.engine().room().at, (1.0, true));
    performer
        .execute(SetAction::QueueSong {
            song: PlayingId(8),
            at: 1.5,
        })
        .unwrap();
    performer.advance_to(u64::from(RATE)).unwrap();
    assert_eq!(
        performer.engine().room().at,
        (0.0, true),
        "the hand-over plays it again from its start"
    );
    performer.execute(SetAction::StopSong).unwrap();
    assert!(!performer.engine().room().at.1);
}

/// A show kept as one session (an hour long), its songs entries of the
/// show's song with their parts.
fn show() -> (Performer<FakeEngine>, FakeEngine) {
    let store = MemoryStore::new();
    let engine = FakeEngine::default();
    store
        .change_library(LibraryAction::PutSong {
            song: Song::titled("Show"),
            folder: None,
        })
        .unwrap();
    engine.room().sessions.insert("/Show".into(), session(3600.0, None));
    store
        .execute(SetlistAction::CreateSetlist {
            id: id(),
            name: "Recital".into(),
            details: Details::default(),
        })
        .unwrap();
    for (title, start, end) in [("Intro", 0.0, 120.0), ("Drive", 123.0, 320.0)] {
        let piece = Piece::Song {
            song: SongId("show".into()),
            title: title.into(),
            artist: None,
            arrangement: None,
            key: None,
            tempo: None,
            part: Some(setlist::Part { start, end }),
            plan: setlist::SongPlan::default(),
        };
        store
            .execute(SetlistAction::AddEntry {
                setlist: id(),
                piece,
                at: None,
            })
            .unwrap();
    }
    let store: SetlistStoreRef = Arc::new(store);
    (Performer::new(engine.clone(), store), engine)
}

#[test]
fn a_part_of_a_show_is_loaded_once_and_played_from_its_start() {
    let (performer, engine) = show();
    performer.perform(PerformAction::OpenSetlist { setlist: id(), from: None }).unwrap();
    assert_eq!(engine.room().at.0, 0.0);
    engine.room().log.clear();
    performer.perform(PerformAction::NextSong).unwrap();
    let log = engine.room().log.clone();
    assert!(
        !log.iter().any(|line| line.starts_with("load")),
        "the show is loaded already: {log:?}"
    );
    assert_eq!(engine.room().at.0, 123.0, "from its part's start");
}

#[test]
fn a_part_of_a_show_hands_over_at_its_end() {
    let (performer, engine) = show();
    performer.perform(PerformAction::OpenSetlist { setlist: id(), from: None }).unwrap();
    performer.perform(PerformAction::SetLive { on: true }).unwrap();
    performer.perform(PerformAction::PlaySetlist).unwrap();
    // Queued at the first part's end (120 s), not the session's (3600 s).
    let boundary = performer.next_boundary().expect("the next song queued");
    assert_eq!(boundary, 120 * u64::from(RATE));
    performer.advance_to(boundary).unwrap();
    assert_eq!(engine.room().at, (123.0, true), "the next part, playing from its start");
}

#[test]
fn the_performance_is_read_while_a_change_holds_the_performer() {
    let (performer, _engine) = sunday();
    open(&performer);
    // A change under way (a song switch reads files and opens a session
    // while it holds the performer): a window asking every frame isn't held up.
    let held = performer.lock();
    assert_eq!(
        performer.performance().map(|performance| performance.current.0),
        Some(2),
        "read from what was published, not waiting"
    );
    drop(held);
    // What a change leaves is what's published once it lets go.
    performer.perform(PerformAction::NextSong).unwrap();
    assert_ne!(current(&performer), 2);
}

mod live;
mod setlist_conformance;
mod within;

#[test]
fn a_stop_pressed_while_the_next_song_opens_stays() {
    let (performer, engine) = sunday();
    open(&performer);
    performer.perform(PerformAction::PlaySetlist).unwrap();
    engine.room().stopped_opening = true;
    performer.perform(PerformAction::NextSong).unwrap();
    assert!(!engine.playing());
    engine.room().stopped_opening = false;
    performer.perform(PerformAction::PlaySetlist).unwrap();
    assert!(engine.playing(), "Play again plays it");
}
