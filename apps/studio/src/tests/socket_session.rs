//! A session between two processes' engines over the socket carrier, and
//! the audio thread untouched by it: one engine plays through the null
//! device (its real-time clock thread watched by an allocator), and shares
//! its session on a Unix socket; another engine, on a network of its own
//! (as another process's), comes in through the door with the ticket and
//! moves a fader and an item, edit after edit, while the first plays. The
//! edits arrive, and nothing is allocated or freed on the audio thread:
//! the carrier, the relay and the session host run on threads of their own.
//! Waits are bounded and on what arrived, never a fixed sleep.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use item::{Item, ItemId};
use project::Project as _;
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackId};

// ── an allocator that keeps the first call site on the watched thread ───

/// A test's audio thread: whether it was marked, and what it did since.
struct Watch {
    marked: AtomicBool,
    found: AtomicU64,
}

impl Watch {
    const fn new() -> Watch {
        Watch {
            marked: AtomicBool::new(false),
            found: AtomicU64::new(0),
        }
    }
}

// Each test's its own: they run at once, and an engine that's gone frees
// what it held on its audio thread.
// layout:allow(static) what the watched threads did, read by their tests
static SHARED: Watch = Watch::new();
// layout:allow(static) what the watched threads did, read by their tests
static INSERTED: Watch = Watch::new();

thread_local! {
    static WATCHED: Cell<Option<&'static Watch>> = const { Cell::new(None) };
}

struct Watching;

fn called() {
    if let Ok(Some(watch)) = WATCHED.try_with(Cell::get) {
        watch.found.fetch_add(1, Relaxed);
    }
}

unsafe impl GlobalAlloc for Watching {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        called();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        called();
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        called();
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Watching = Watching;

/// The null device's clock thread, marked before its first block.
fn watch_this_thread(watch: &'static Watch) {
    WATCHED.with(|watched| watched.set(Some(watch)));
    watch.marked.store(true, Relaxed);
}

fn run(engine: &Engine, by: u64, mut body: serde_json::Value) -> Result<Option<serde_json::Value>, actions::Refusal> {
    if by != 0 {
        body["by"] = serde_json::json!({"person": by, "device": 100 + by});
    }
    let body: action_call::Value = serde_json::from_value(body).expect("a body");
    engine.run(actions::Request::from_value(body).expect("a request"))
}

/// Send what each was told and take in what arrived, until `done`, for at
/// most `bound`.
fn pump_until(engines: &[&Engine], bound: Duration, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + bound;
    while Instant::now() < until {
        for engine in engines {
            // What each was told goes out (an app's frame loop does this),
            // and what arrived comes in.
            engine.session_host().announce();
            engine.session_host().receive(0.0);
        }
        if done() {
            return true;
        }
        std::thread::yield_now();
    }
    false
}

#[test]
fn a_session_over_the_socket_carrier_never_allocates_on_the_audio_thread() {
    let runtime = tempfile::tempdir().expect("a folder");
    std::fs::set_permissions(runtime.path(), std::os::unix::fs::PermissionsExt::from_mode(0o700)).expect("private");
    // Two networks on one runtime folder, as two processes' would be: the
    // guest's knows no pass but the ticket's.
    let network = |_: ()| -> Arc<dyn carrier::Network> { studio_assembly::local_network_in(runtime.path()).network() };

    let host = crate::start_engine(Config {
        output: Output::Null,
        on_audio_thread: Some(|| watch_this_thread(&SHARED)),
        ..Config::default()
    })
    .expect("the null device opens");
    host.set_session_network(network(()));
    let song = project::ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
        [Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0)],
    );
    host.project.execute_all(song.building_actions()).expect("the song builds");
    let shared = run(&host, 0, serde_json::json!({"action": "share"}))
        .expect("shares")
        .expect("its status");
    let invite = shared["invite"].as_str().expect("an invite").to_owned();
    assert!(invite.starts_with("unix:/"), "a socket, no port: {invite}");

    let guest = crate::start_engine(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    guest.set_session_network(network(()));
    run(&guest, 0, serde_json::json!({"action": "connect", "invite": invite})).expect("comes in with the ticket");
    assert!(
        pump_until(&[&host, &guest], Duration::from_secs(30), || guest.project.state().tracks.len()
            == 2),
        "the guest has the song"
    );

    run(&host, 0, serde_json::json!({"action": "play"})).expect("plays");
    let heard = host.device_heard().expect("the null device");
    let started = heard.frames();
    for step in 1..=40u32 {
        let gain = f64::from(step) / 40.0;
        run(&guest, 0, serde_json::json!({"action": "mixer.set_volume", "id": 2, "gain": gain})).expect("the fader moves");
        run(
            &guest,
            0,
            serde_json::json!({"action": "item.move_item", "id": 10, "track": 1, "position": f64::from(step) / 10.0}),
        )
        .expect("the item moves");
        assert!(
            pump_until(&[&host, &guest], Duration::from_secs(30), || (host
                .project
                .state()
                .mixer
                .strip(TrackId(2))
                .gain
                - gain)
                .abs()
                < 1e-12),
            "edit {step} reached the host"
        );
    }
    let item = host.project.state().items.get(ItemId(10)).cloned().expect("the item");
    assert_eq!(item.position, 4.0, "the last move arrived");
    assert!(heard.frames() > started, "the host played all the while");
    assert!(SHARED.marked.load(Relaxed), "the audio thread was watched");
    assert_eq!(
        SHARED.found.load(Relaxed),
        0,
        "nothing was allocated or freed on the audio thread"
    );
}

#[test]
fn leaving_for_another_computer_frees_the_song_and_returning_advertises_the_new_relay() {
    use crate::launcher::FolderLocks;
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let folder = root.path().join("Song");
    let host = super::common::engine();
    host.new_session(&folder).unwrap();
    let ours = FolderLocks::default();
    let other = studio_assembly::local_network_in(root.path());
    let theirs = FolderLocks::default();
    let share = || {
        host.set_session_network(studio_assembly::local_network_in(root.path()).network());
        let reply = run(&host, 0, serde_json::json!({"action": "share"})).unwrap().unwrap();
        let socket = std::path::PathBuf::from(reply["invite"].as_str().unwrap().strip_prefix("unix:").unwrap());
        ours.share_on(socket.clone());
        ours.take(&folder).unwrap();
        socket
    };
    let join = |socket: &std::path::Path| {
        let holder = studio_assembly::folder_host(&folder).expect("a live local relay");
        assert_eq!(holder.socket, socket);
        let invite = carrier::Invite(format!("unix:{}", holder.socket.display()));
        other.network().connect(&invite, carrier::PeerId(42)).expect("the second app joins")
    };
    let first = share();
    let guest = join(&first);
    crate::machines::leave_local(&host, &ours).unwrap();
    drop(guest);
    assert_eq!(ours.held(), None, "the old local song must be free");
    theirs.share_on(other.ready_to_share().unwrap());
    theirs.take(&folder).expect("the other app can open the song here");
    theirs.let_go();
    other.not_sharing();
    let next = share();
    assert_ne!(first, next);
    let _guest = join(&next);
}

#[test]
fn item_insert_starts_without_allocating_on_the_audio_thread() {
    let engine = crate::start_engine(Config {
        output: Output::Null,
        tape_frames: 480000,
        block_frames: 128,
        on_audio_thread: Some(|| watch_this_thread(&INSERTED)),
        ..Config::default()
    })
    .unwrap();
    use transport::Transport as _;
    engine
        .transport
        .execute(transport::TransportAction::SetMetronome { on: false })
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tone.wav");
    audio_files::write_wav_f32(&path, 48000, &[vec![0.25; 48000]]).unwrap();
    let id = ItemId(1);
    let track = TrackId(1);
    let item = audio_item::AudioItem::new(path.display().to_string()).item(id, track, 0.1, 0.9);
    let project = project::ProjectState::from_parts([Track::new(track, "Clip")], [item]);
    engine.project.execute_all(project.building_actions()).unwrap();
    let owner = effect_chains::Owner::Item(id);
    let replace = |chain| {
        project::ProjectAction::Effects(effect_chains::EffectsAction {
            owner,
            action: signal::ChainAction::ReplaceChain { chain },
        })
    };
    let mut chain = effect_chains::new_chain(owner);
    chain.lanes[0].blocks.push(signal::Block::signal("1", "gain").param("gain", -6.));

    engine.project.execute_all(vec![replace(chain.clone())]).unwrap();
    run(&engine, 0, serde_json::json!({"action":"play"})).unwrap();
    let heard = engine.device_heard().unwrap();
    let wait = |frames| assert!(pump_until(&[&engine], Duration::from_secs(10), || heard.frames() > frames));
    wait(heard.frames() + 12000);
    let sample = |at: u64| {
        let (channels, tape) = heard.tape().unwrap();
        tape[at as usize * channels]
    };
    let wet = sample(heard.frames() - 512);
    assert!(wet.abs() > 0.01, "clip plays");
    let remove = heard.frames();
    engine.project.execute_all(vec![replace(effect_chains::new_chain(owner))]).unwrap();
    wait(remove + 4800);
    let dry = sample(remove + 2304);
    assert!(dry.abs() > wet.abs() * 1.9, "gain removed in 48 ms: {dry} vs {wet}");
    let add = heard.frames();
    engine.project.execute_all(vec![replace(chain)]).unwrap();
    wait(add + 4800);
    assert!((sample(add + 2304) - wet).abs() < 0.001, "gain restored in 48 ms");
    assert!(INSERTED.marked.load(Relaxed));
    assert_eq!(INSERTED.found.load(Relaxed), 0);
}
