//! The songs of a set held ready inside a budget of memory (#1010): a set
//! that doesn't fit, a song that doesn't read, and songs asked for by name.

use set_playback::{Prepared, SetPrepared};

use super::*;

/// What one song's recording takes decoded: half a second, one channel.
const ONE: u64 = SONG as u64 * 4;

/// A set of `count` songs opened, with room for `budget` bytes of them.
struct Set {
    engine: Engine,
    folders: Folders,
    _root: tempfile::TempDir,
}

impl Set {
    fn new(count: u32, budget: u64, before_opening: impl Fn(&Path)) -> Set {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders {
            songs: root.path().join("Songs"),
            setlists: root.path().join("Setlists"),
        };
        let maker = engine();
        for n in 1..=count {
            make_song(&maker, &folders.songs, n);
        }
        drop(maker);
        // Another computer's: it has none of the recordings in memory.
        let engine = engine();
        engine.new_session(&root.path().join("Elsewhere")).unwrap();
        engine.open_setlists(folders.clone());
        before_opening(&folders.songs);
        let set = Set {
            engine,
            folders,
            _root: root,
        };
        set.run(serde_json::json!({"action": "create_setlist", "id": "gig", "name": "Gig"}))
            .unwrap();
        for n in 1..=count {
            set.run(serde_json::json!({"action": "add_entry", "setlist": "gig", "piece": {"kind": "song", "song": format!("song-{n}")}}))
                .unwrap();
        }
        set.run(serde_json::json!({"action": "set_memory_budget", "bytes": budget}))
            .unwrap();
        set.run(serde_json::json!({"action": "open_setlist", "setlist": "gig"})).unwrap();
        set
    }

    fn run(&self, json: serde_json::Value) -> Result<Option<serde_json::Value>, actions::Refusal> {
        by_name(&self.engine, json)
    }

    fn prepared(&self) -> SetPrepared {
        let read = self.run(serde_json::json!({"action": "get_set_prepared"})).unwrap().unwrap();
        serde_json::from_value(read).unwrap()
    }

    /// Once nothing is left to do, the numbers of the songs held.
    #[track_caller]
    fn held(&self) -> Vec<u64> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !self.engine.setlist_ready().unwrap().done {
            assert!(std::time::Instant::now() < until, "still at it: {:?}", self.prepared());
            std::thread::yield_now();
        }
        let ready = |song: &&set_playback::PreparedSong| matches!(song.prepared, Prepared::Ready { .. });
        self.prepared().songs.iter().filter(ready).map(|song| song.song.0).collect()
    }

    fn state(&self, song: u64) -> Prepared {
        let prepared = self.prepared();
        prepared
            .songs
            .into_iter()
            .find(|at| at.song.0 == song)
            .expect("a song of the set")
            .prepared
    }
}

/// Six songs with room for three: played from the first into the last, each
/// comes in on its frame, and never more than three are held.
#[test]
fn a_set_too_big_for_its_budget_hands_over_on_the_sample_and_gives_the_memory_back() {
    let set = Set::new(6, 3 * ONE, |_| {});
    assert_eq!(set.held(), [1, 2, 3], "the current song and the next two");
    assert_eq!(set.state(6), Prepared::OverBudget);
    let whole = || set.engine.streamed.0.held_whole();
    assert_eq!(
        (set.prepared().used, whole()),
        (3 * ONE, 3 * ONE),
        "what it says is what's in memory"
    );

    set.run(serde_json::json!({"action": "play_setlist"})).unwrap();
    let start = set.engine.device_status().frames as usize;
    let mut samples = Vec::new();
    let mut seen = Vec::new();
    while samples.len() / 2 < SONG as usize * 11 / 2 {
        // In blocks that land on no hand-over.
        set.engine.render_into(1000, &mut samples).unwrap();
        set.engine.link_tick(set.engine.midi_now_us());
        let held = set.held();
        assert!(held.len() <= 3 && whole() <= 3 * ONE, "{held:?}, {} bytes", whole());
        if seen.last() != Some(&held) {
            seen.push(held);
        }
    }
    assert_eq!(
        seen,
        [vec![1, 2, 3], vec![2, 3, 4], vec![3, 4, 5], vec![4, 5, 6], vec![5, 6], vec![6]]
    );
    for n in 1..6 {
        let at = SONG as usize * n - start;
        let (before, after) = (left(&samples, at - 1), left(&samples, at));
        let n = n as u32;
        assert_eq!(after / before, level(n + 1) / level(n), "song {} comes in on frame {at}", n + 1);
    }
}

/// Room for the song that plays alone: nothing is ready, and every song
/// still comes in on its frame, loaded as it's gone to.
#[test]
fn with_no_room_for_the_next_song_it_still_comes_in_on_its_frame() {
    let set = Set::new(3, 1, |_| {});
    assert_eq!(set.held(), [1]);
    set.run(serde_json::json!({"action": "play_setlist"})).unwrap();
    let start = set.engine.device_status().frames as usize;
    let mut samples = Vec::new();
    while samples.len() / 2 < SONG as usize * 5 / 2 {
        set.engine.render_into(1000, &mut samples).unwrap();
        set.engine.link_tick(set.engine.midi_now_us());
    }
    assert_eq!(set.held(), [3]);
    for n in 1..3_u32 {
        let at = (SONG * n) as usize - start;
        assert_eq!(
            left(&samples, at) / left(&samples, at - 1),
            level(n + 1) / level(n),
            "song {}",
            n + 1
        );
    }
}

#[test]
fn a_song_that_cannot_be_made_ready_says_why_and_one_without_its_recording_says_so() {
    let set = Set::new(4, 1 << 30, |songs| {
        std::fs::remove_file(songs.join("Song 2/Media/song2.wav")).unwrap();
    });
    assert_eq!(set.held(), [1, 2, 3, 4]);
    assert_eq!(set.state(2), Prepared::Ready { missing: 1 });
    assert_eq!(set.state(3), Prepared::Ready { missing: 0 });

    // Song 3's session is a folder where its file should be, and the song is
    // asked for again.
    set.run(serde_json::json!({"action": "release_song", "song": 3})).unwrap();
    assert_eq!(set.held(), [1, 2, 4]);
    let session = set.folders.songs.join("Song 3");
    std::fs::remove_dir_all(&session).unwrap();
    std::fs::write(&session, "not a folder").unwrap();
    // It's still in the set as it was resolved.
    set.run(serde_json::json!({"action": "prepare_song", "song": 3})).unwrap();
    assert_eq!(set.held(), [1, 2, 4]);
    let Prepared::Failed { why } = set.state(3) else {
        panic!("it says why: {:?}", set.state(3));
    };
    assert!(!why.is_empty());
}

#[test]
fn a_song_is_held_and_let_go_by_name_and_refused_past_the_budget() {
    let set = Set::new(5, 3 * ONE, |_| {});
    assert_eq!(set.held(), [1, 2, 3]);
    // Song 5 now: held before the ones next in line.
    set.run(serde_json::json!({"action": "prepare_song", "song": 5})).unwrap();
    assert_eq!(set.held(), [1, 2, 5]);
    set.run(serde_json::json!({"action": "prepare_song", "song": 4})).unwrap();
    assert_eq!(set.held(), [1, 4, 5]);
    let refused = set.run(serde_json::json!({"action": "prepare_song", "song": 3}));
    assert!(
        matches!(refused, Err(actions::Refusal::SetPlayback(set_playback::SetError::OverBudget { needs, has })) if (needs, has) == (4 * ONE, 3 * ONE)),
        "{refused:?}"
    );
    set.run(serde_json::json!({"action": "release_song", "song": 5})).unwrap();
    assert_eq!(set.held(), [1, 2, 4]);
    assert_eq!(set.state(5), Prepared::Released);
    let refused = |song: u64| set.run(serde_json::json!({"action": "release_song", "song": song})).unwrap_err();
    assert!(matches!(
        refused(5),
        actions::Refusal::SetPlayback(set_playback::SetError::NotPrepared { .. })
    ));
    assert!(matches!(
        refused(1),
        actions::Refusal::SetPlayback(set_playback::SetError::StillSounding { .. })
    ));
}
