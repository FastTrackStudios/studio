//! Another song sent into the session's: by a Session from before a copy was
//! told so, by one whose own copy went wrong, from elsewhere (through the
//! door) and on this computer (beside it). Home's song stays its own, on disk
//! and in every window and device; whoever sent it ends with home's song.

use std::sync::Arc;

use carrier::{Carrier as _, CarrierRef, ConnectionAction, Event, Invite, Network, PeerId, To};
use carrier_fake::FakeNetwork;
use project::Project as _;
use session_link::{
    door::Door,
    frame::{Frame, decode_tagged, encode_for},
    link::Link,
};
use sync::SharedDocument as _;
use track::{Track, TrackAction, TrackId};

use super::common;
use super::two_studios::{Lines, Running, run_on, settle};

/// The session's network as a device elsewhere has it: through home's door.
struct Elsewhere(FakeNetwork, Door);

impl Network for Elsewhere {
    fn share(&self, _: PeerId) -> Result<carrier::Shared, carrier::CarrierError> {
        unreachable!("the session is home's")
    }

    fn connect(&self, _: &Invite, me: PeerId) -> Result<CarrierRef, carrier::CarrierError> {
        Ok(self.1.through(Arc::new(self.0.join(me))))
    }
}

/// How a device gets to home's session.
fn lines(network: &FakeNetwork, home: &Running, from_elsewhere: bool) -> Lines {
    if from_elsewhere {
        Arc::new(Elsewhere(network.clone(), home.engine.door()))
    } else {
        Arc::new(network.clone())
    }
}

fn connect() -> ConnectionAction {
    ConnectionAction::Connect {
        invite: Invite::loopback(4100),
    }
}

/// Two songs in folders, each with a track, made on another day.
fn songs(root: &std::path::Path) -> [std::path::PathBuf; 2] {
    ["A", "B"].map(|name| {
        let folder = root.join(name);
        let engine = common::engine();
        engine.new_session(&folder).expect("a song");
        run_on(
            &engine,
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), format!("{name}1")),
            },
        );
        engine.finish();
        folder
    })
}

/// What a song's folder holds, read anew.
fn on_disk(home: &Running, folder: &std::path::Path) -> Vec<String> {
    home.engine.finish();
    let read = common::engine();
    read.open(folder).expect("the song opens");
    let project = project::Project::state(&*read.project);
    project.tracks.all().iter().map(|track| track.name.clone()).collect()
}

/// A device's Session up to 26.12.3, as far as it matters: its copy, renamed
/// once with the last song in it as home opens the next.
struct Old {
    link: Link,
    peers: u64,
    goes_wrong: bool,
}

impl Old {
    fn on(lines: &Lines) -> Old {
        let carrier = lines.connect(&Invite::loopback(4100), PeerId(77)).unwrap();
        let mut old = Old {
            link: Link::new(studio_assembly::copy(7_700).shared, carrier),
            peers: 7_700,
            goes_wrong: true,
        };
        old.link.say_version();
        old
    }

    fn tracks(&self) -> bool {
        self.link.shared.updates_since(sync::Version::NOTHING).unwrap().is_some()
    }

    fn frame(&mut self) -> usize {
        let events = self.link.carrier.receive();
        let count = events.len();
        for event in events {
            let Event::Received { from, bytes } = event else { continue };
            let Some((tag, frame)) = decode_tagged(&bytes) else { continue };
            let is_ours = tag.is_none() || tag == self.link.document;
            match frame {
                Frame::Document(document) if self.link.document != Some(document) => {
                    let is_kept = std::mem::take(&mut self.goes_wrong) && self.tracks();
                    self.goes_wrong |= !is_kept && self.goes_wrong_yet();
                    if !is_kept {
                        self.peers += 1;
                        self.link.shared = studio_assembly::copy(self.peers).shared;
                    }
                    self.link.document = Some(document);
                    self.link.say_version();
                }
                Frame::Update(update) if is_ours => self.link.shared.receive(vec![update]).unwrap(),
                Frame::Version(version) if is_ours => {
                    if let Ok(Some(missing)) = self.link.shared.updates_since(version) {
                        self.link.send(To::Peer(from), &Frame::Update(missing));
                    }
                }
                _ => {}
            }
        }
        count
    }

    /// It has had no song to go wrong with so far.
    fn goes_wrong_yet(&self) -> bool {
        self.peers == 7_700
    }

    /// The song's names, by a copy that has all of it.
    fn names(&self) -> Vec<String> {
        let copy = studio_assembly::copy(1);
        let all = self.link.shared.updates_since(sync::Version::NOTHING).unwrap();
        copy.shared.receive(all.into_iter().collect()).unwrap();
        copy.project.state().tracks.all().iter().map(|track| track.name.clone()).collect()
    }
}

fn settle_with(studios: &mut [&mut Running], old: &mut Old) {
    for _ in 0..8 {
        for _ in 0..12 {
            for studio in studios.iter_mut() {
                studio.frame();
            }
            old.frame();
        }
        for studio in studios.iter_mut() {
            studio.heartbeat();
        }
        old.link.say_version();
    }
}

/// A device that still has the last song under the next one's name, another
/// device beside it, and home opening the next song: whether it comes from
/// elsewhere or is a Session on this computer.
fn an_old_session_sends_the_last_song_into_the_next(from_elsewhere: bool) {
    let root = tempfile::tempdir().unwrap();
    let [a, b] = songs(root.path());
    let network = FakeNetwork::new();
    let mut home = Running::on(Arc::new(network.clone()), common::engine(), 1, ConnectionAction::Share);
    home.engine.open(&a).unwrap();
    settle(&mut [&mut home]);
    let ways = lines(&network, &home, from_elsewhere);
    let mut guest = Running::on(ways.clone(), kept_in(&root.path().join("guest")), 2, connect());
    let mut old = Old::on(&ways);
    settle_with(&mut [&mut home, &mut guest], &mut old);
    assert_eq!(old.names(), ["A1"]);
    assert_eq!(guest.tracks(), [["A1"], ["A1"]]);

    home.engine.open(&b).unwrap();
    // What the other device did just before is in the song it was made in.
    guest.add(2, "A2");
    settle_with(&mut [&mut home, &mut guest], &mut old);
    let everywhere: Vec<_> = home.tracks().into_iter().chain(guest.tracks()).chain([old.names()]).collect();
    // Home's windows and engine, the other device's, and the old one's.
    assert_eq!(everywhere, [["B1"]; 5], "the next song is its own, everywhere");
    assert_eq!(home.engine.take_told(), None, "nothing home's person has to know");
    assert_eq!(on_disk(&home, &b), ["B1"]);
    // Sent the other one again and again until the old one let go of it, the
    // device kept it once, and said so once.
    let times = usize::from(!from_elsewhere);
    let (kept, said) = kept_and_said(&guest, &root.path().join("guest"));
    assert_eq!((kept, said.len()), (times, times), "{said:?}");

    // It's heard again, in the song it has now.
    let device = studio_assembly::copy(8_000);
    let all = old.link.shared.updates_since(sync::Version::NOTHING).unwrap().unwrap();
    device.shared.receive(vec![all]).unwrap();
    let before = device.shared.version();
    let track = Track::new(TrackId(5), "B2");
    device.project.execute(TrackAction::AddTrack { track }.into()).unwrap();
    let edit = device.shared.updates_since(before).unwrap().unwrap();
    old.link.shared.receive(vec![edit.clone()]).unwrap();
    old.link.send(To::Everyone, &Frame::Update(edit));
    settle_with(&mut [&mut home, &mut guest], &mut old);
    for tracks in home.tracks().into_iter().chain(guest.tracks()) {
        assert_eq!(tracks, ["B1", "B2"]);
    }
    assert_eq!(on_disk(&home, &a), ["A1", "A2"]);
}

#[test]
fn an_old_device_elsewhere_sends_the_last_song_into_the_next() {
    an_old_session_sends_the_last_song_into_the_next(true);
}

#[test]
fn an_old_session_on_this_computer_sends_the_last_song_into_the_next() {
    an_old_session_sends_the_last_song_into_the_next(false);
}

/// An engine that keeps songs with no folder in `root`, as the app does.
fn kept_in(root: &std::path::Path) -> Arc<studio_engine::Engine> {
    let engine = common::engine();
    let root = root.to_path_buf();
    engine.keep_untitled_in(studio_engine::UntitledHome {
        folder: Box::new(move |name| launcher_home::new_project_folder(&root, name)),
        claim: Box::new(|_| Ok(())),
        saved: Box::new(|_| {}),
    });
    engine
}

/// The engine's own clockwork, as the app runs it beside the frames.
fn tick(studios: &mut [&mut Running]) {
    for studio in studios {
        studio.engine.link_tick(studio.engine.midi_now_us());
        studio.frame();
    }
}

/// Home is started again while a device's copy is still empty, and goes on
/// to its next song: that song stays alone. (How two were mixed.)
fn home_started_again_and_going_on_to_the_next_song(from_elsewhere: bool) {
    let root = tempfile::tempdir().unwrap();
    let [a, b] = songs(root.path());
    let network = FakeNetwork::new();
    let start = |song: &std::path::Path| {
        let engine = common::engine();
        engine.open(song).unwrap();
        Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share)
    };
    // From each moment of the device's coming in.
    for after in 0..8 {
        let mut home = start(&a);
        let guest_home = root.path().join(format!("guest {after}"));
        let mut guest = Running::on(lines(&network, &home, from_elsewhere), kept_in(&guest_home), 2, connect());
        for _ in 0..after {
            tick(&mut [&mut guest, &mut home]);
        }
        drop(home);
        tick(&mut [&mut guest]);
        tick(&mut [&mut guest]);
        let mut home = start(&a);
        // Its line comes back by itself: into the session that's there now.
        let mut guest = if from_elsewhere {
            drop(guest);
            Running::on(lines(&network, &home, true), kept_in(&guest_home), 2, connect())
        } else {
            guest
        };
        for _ in 0..6 {
            for _ in 0..12 {
                tick(&mut [&mut home, &mut guest]);
            }
            home.heartbeat();
            guest.heartbeat();
        }
        assert_eq!(guest.tracks(), [["A1"], ["A1"]], "after {after}");
        home.engine.open(&b).unwrap();
        for _ in 0..6 {
            for _ in 0..12 {
                tick(&mut [&mut home, &mut guest]);
            }
            home.heartbeat();
            guest.heartbeat();
        }
        for tracks in home.tracks().into_iter().chain(guest.tracks()) {
            assert_eq!(tracks, ["B1"], "after {after}");
        }
    }
    let home = start(&a);
    assert_eq!((on_disk(&home, &a), on_disk(&home, &b)), (vec!["A1".into()], vec!["B1".into()]));
}

#[test]
fn home_started_again_beside_a_device_elsewhere_keeps_its_songs_apart() {
    home_started_again_and_going_on_to_the_next_song(true);
}

#[test]
fn a_session_started_again_beside_another_on_this_computer_keeps_its_songs_apart() {
    home_started_again_and_going_on_to_the_next_song(false);
}

/// A small other song, a track `name`, sent to whoever is in the session but
/// wasn't `before`: their copies hold it before home's song reaches them.
fn mix_into(network: &FakeNetwork, before: &[PeerId], name: &str) {
    let stranger = network.join(PeerId(78));
    let song = Frame::Update(small(600, name));
    for peer in stranger.peers().into_iter().filter(|peer| !before.contains(peer)) {
        stranger.send(To::Peer(peer), encode_for(&song, None)).unwrap();
    }
}

/// An agent's track on `studio`'s engine.
fn add_by_agent(studio: &Running, id: u64, name: &str) {
    add_by_agent_on(&studio.engine, id, name);
}

fn add_by_agent_on(engine: &studio_engine::Engine, id: u64, name: &str) {
    let track = Track::new(TrackId(id), name);
    run_on(engine, TrackAction::AddTrack { track });
}

/// What an agent does on a device before home's song has come there is in the
/// song, whether that was made just now or on another day: the device says
/// that it was done in its copy.
#[test]
fn what_an_agent_did_before_the_song_came_is_in_it() {
    for (is_new, from_elsewhere) in [(false, true), (true, true), (false, false), (true, false)] {
        let root = tempfile::tempdir().unwrap();
        let [a, _] = songs(root.path());
        let network = FakeNetwork::new();
        let engine = common::engine();
        if is_new {
            engine.new_session(&root.path().join("made")).unwrap();
            add_by_agent_on(&engine, 1, "A1");
        } else {
            engine.open(&a).unwrap();
        }
        let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
        settle(&mut [&mut home]);
        let guest_home = root.path().join("guest");
        let mut guest = Running::on(lines(&network, &home, from_elsewhere), kept_in(&guest_home), 2, connect());
        add_by_agent(&guest, 3, "mine");
        for _ in 0..4 {
            settle(&mut [&mut home, &mut guest]);
        }
        for mut tracks in home.tracks().into_iter().chain(guest.tracks()) {
            tracks.sort();
            assert_eq!(tracks, ["A1", "mine"], "new: {is_new}, from elsewhere: {from_elsewhere}");
        }
        assert_eq!(kept_and_said(&guest, &guest_home), (0, vec![]));
    }
}

/// Home makes a song and nothing is in it yet: a person and an agent on the
/// device, and home's person, all begin in it before any heard of the others.
#[test]
fn everybody_may_begin_in_a_song_just_made() {
    for from_elsewhere in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let network = FakeNetwork::new();
        let engine = common::engine();
        engine.new_session(&root.path().join("made")).unwrap();
        let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
        let guest_home = root.path().join("guest");
        let mut guest = Running::on(lines(&network, &home, from_elsewhere), kept_in(&guest_home), 2, connect());
        settle(&mut [&mut home, &mut guest]);
        home.add(1, "1 home");
        guest.add(2, "2 device");
        add_by_agent(&guest, 3, "3 its agent");
        settle(&mut [&mut home, &mut guest]);
        for mut tracks in home.tracks().into_iter().chain(guest.tracks()) {
            tracks.sort();
            assert_eq!(tracks, ["1 home", "2 device", "3 its agent"], "from elsewhere: {from_elsewhere}");
        }
        assert_eq!(kept_and_said(&guest, &guest_home), (0, vec![]));
    }
}

/// A copy that came in right, and has the song by now, passes on a small
/// other one: a song made just now takes it no more than an older one does,
/// nor what's done to it later. A device from before it could say who did
/// what is refused as well.
#[test]
fn a_small_other_song_never_gets_into_one_just_made() {
    for (from_elsewhere, is_empty) in [(true, false), (false, false), (true, true), (false, true)] {
        let root = tempfile::tempdir().unwrap();
        let network = FakeNetwork::new();
        let engine = common::engine();
        let made = root.path().join("made");
        engine.new_session(&made).unwrap();
        let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
        if !is_empty {
            home.add(1, "B1");
        }
        settle(&mut [&mut home]);
        let ways = lines(&network, &home, from_elsewhere);
        let mut old = Old::on(&ways);
        settle_with(&mut [&mut home], &mut old);
        old.goes_wrong = false;
        let song = small(600, "A1");
        old.link.shared.receive(vec![song.clone()]).unwrap();
        old.link.send(To::Everyone, &Frame::Update(song.clone()));
        settle_with(&mut [&mut home], &mut old);
        let grown = studio_assembly::copy(601);
        grown.shared.receive(vec![song]).unwrap();
        let track = Track::new(TrackId(12), "A2");
        grown.project.execute(TrackAction::AddTrack { track }.into()).unwrap();
        let all = grown.shared.updates_since(sync::Version::NOTHING).unwrap().unwrap();
        old.link.send(To::Everyone, &Frame::Update(all));
        settle_with(&mut [&mut home], &mut old);
        let song: &[&str] = if is_empty { &[] } else { &["B1"] };
        assert_eq!(home.tracks(), [song, song], "from elsewhere: {from_elsewhere}");
        assert_eq!(on_disk(&home, &made), song);
    }
}

/// A person begins in a song just made with a whole template, and home has
/// gone on to another by the time it comes: it's in the song it was made in,
/// however much it is.
#[test]
fn a_template_on_its_way_as_the_song_is_left_is_in_it() {
    for from_elsewhere in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let [a, _] = songs(root.path());
        let network = FakeNetwork::new();
        let engine = common::engine();
        let made = root.path().join("made");
        engine.new_session(&made).unwrap();
        let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
        let guest_home = root.path().join("guest");
        let mut guest = Running::on(lines(&network, &home, from_elsewhere), kept_in(&guest_home), 2, connect());
        settle(&mut [&mut home, &mut guest]);
        home.engine.open(&a).unwrap();
        // One step, of more than a small song has.
        let template = (100..200).map(|id| {
            let track = Track::new(TrackId(id), "track");
            TrackAction::AddTrack { track }.into()
        });
        let mut person = guest.person.borrow_mut();
        let by = person.who().author;
        person.execute_all(by, template.collect(), 0.0).unwrap();
        drop(person);
        settle(&mut [&mut home, &mut guest]);
        assert_eq!(home.tracks(), [["A1"], ["A1"]], "from elsewhere: {from_elsewhere}");
        assert_eq!(home.engine.take_told(), None);
        assert_eq!(on_disk(&home, &made).len(), 100);
    }
}

/// A small other song that comes for a song just left isn't taken into it,
/// and home's person is told, once.
#[test]
fn what_isnt_taken_into_a_song_just_left_is_said() {
    let root = tempfile::tempdir().unwrap();
    let [a, _] = songs(root.path());
    let network = FakeNetwork::new();
    let engine = common::engine();
    let made = root.path().join("made");
    engine.new_session(&made).unwrap();
    let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
    settle(&mut [&mut home]);
    let left = home.engine.session_document().1;
    home.engine.open(&a).unwrap();
    let old = network.join(PeerId(77));
    for name in ["small", "again"] {
        let song = Frame::Update(small(600, name));
        old.send(To::Everyone, encode_for(&song, left)).unwrap();
        settle(&mut [&mut home]);
    }
    let said: Vec<_> = std::iter::from_fn(|| home.engine.take_told()).collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(crate::status::urgent_message(&said[0]), Some("Changes not taken"));
    assert!(said[0].contains(&made.display().to_string()));
    assert!(on_disk(&home, &made).is_empty());
}

/// What a device had before home's song came and wasn't done in it is
/// another song's: home takes none of it, it's kept on the device and said,
/// and the song comes.
#[test]
fn another_song_there_before_the_song_came_is_kept_on_the_device() {
    let root = tempfile::tempdir().unwrap();
    let [a, _] = songs(root.path());
    let network = FakeNetwork::new();
    let engine = common::engine();
    engine.open(&a).unwrap();
    let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
    settle(&mut [&mut home]);
    let guest_home = root.path().join("guest");
    let before = network.join(PeerId(79)).peers();
    let mut guest = Running::on(lines(&network, &home, true), kept_in(&guest_home), 2, connect());
    mix_into(&network, &before, "mine");
    for _ in 0..4 {
        settle(&mut [&mut home, &mut guest]);
    }
    for tracks in home.tracks().into_iter().chain(guest.tracks()) {
        assert_eq!(tracks, ["A1"]);
    }
    let said: Vec<_> = std::iter::from_fn(|| guest.engine.take_told()).collect();
    // It opens the list, on a phone too.
    assert!(
        said.iter()
            .any(|said| crate::status::urgent_message(said) == Some("Changes not taken")),
        "{said:?}"
    );
    let said = said.join(" ");
    let kept = guest_home.join("Not taken in");
    assert!(said.contains(&kept.display().to_string()), "{said}");
    assert!(on_disk(&guest, &kept).contains(&"mine".to_owned()));
    guest.add(4, "A2");
    settle(&mut [&mut home, &mut guest]);
    assert_eq!(home.tracks()[1], ["A1", "A2"]);
}

/// The song home goes on to is made there, in the same run: it's nobody
/// else's either, though others may begin in it.
fn an_old_session_sends_the_last_song_into_one_just_made(from_elsewhere: bool) {
    let root = tempfile::tempdir().unwrap();
    let [a, _] = songs(root.path());
    let network = FakeNetwork::new();
    let engine = common::engine();
    engine.open(&a).unwrap();
    for id in 100..160 {
        let track = Track::new(TrackId(id), "A");
        run_on(&engine, TrackAction::AddTrack { track });
    }
    let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
    settle(&mut [&mut home]);
    let ways = lines(&network, &home, from_elsewhere);
    let mut old = Old::on(&ways);
    settle_with(&mut [&mut home], &mut old);
    assert_eq!(old.names().len(), 61);

    let made = root.path().join("made");
    home.engine.new_session(&made).unwrap();
    // While nothing is in it, too.
    settle_with(&mut [&mut home], &mut old);
    assert_eq!(home.tracks(), [const { Vec::<String>::new() }; 2]);
    home.add(1, "B1");
    settle_with(&mut [&mut home], &mut old);
    assert_eq!(
        (home.tracks(), old.names()),
        ([["B1"], ["B1"]].map(|t| t.map(String::from).to_vec()), vec!["B1".to_owned()])
    );
    assert_eq!(on_disk(&home, &made), ["B1"]);
}

#[test]
fn an_old_device_elsewhere_sends_the_last_song_into_one_just_made() {
    an_old_session_sends_the_last_song_into_one_just_made(true);
}

#[test]
fn an_old_session_on_this_computer_sends_the_last_song_into_one_just_made() {
    an_old_session_sends_the_last_song_into_one_just_made(false);
}

/// What a person does in a window as the song changes, before the next one
/// has reached it, is in the next one: at home, on a device elsewhere, and
/// when the change's author begins in a song that was there already.
#[test]
fn an_edit_made_before_the_song_reached_the_window_is_in_it() {
    for from_elsewhere in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let [a, b] = songs(root.path());
        let network = FakeNetwork::new();
        let engine = common::engine();
        engine.open(&a).unwrap();
        let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
        settle(&mut [&mut home]);
        let mut guest = Running::on(
            lines(&network, &home, from_elsewhere),
            kept_in(&root.path().join("guest")),
            2,
            connect(),
        );
        settle(&mut [&mut home, &mut guest]);

        home.engine.open(&b).unwrap();
        home.hub.follow(0.0);
        assert!(home.tracks()[0].is_empty(), "its window has nothing of it yet");
        home.add(7, "early");
        // The device's window follows its engine, which heard of the song.
        for _ in 0..20 {
            guest.engine.link_tick(guest.engine.midi_now_us());
            guest.hub.receive(0.0);
            home.hub.receive(0.0);
            if guest.hub.follow(0.0) {
                break;
            }
        }
        guest.add(8, "early too");
        for _ in 0..4 {
            settle(&mut [&mut home, &mut guest]);
        }
        let told: Vec<_> = std::iter::from_fn(|| guest.engine.take_told()).collect();
        assert_eq!((home.engine.take_told(), told), (None, vec![]));
        for mut tracks in home.tracks().into_iter().chain(guest.tracks()) {
            tracks.sort();
            assert_eq!(tracks, ["B1", "early", "early too"], "from elsewhere: {from_elsewhere}");
        }
    }
}

/// Heartbeats with the time going on, as in the app.
pub(super) fn as_time_goes_by(studios: &mut [&mut Running]) {
    for _ in 0..8 {
        for _ in 0..12 {
            for studio in studios.iter_mut() {
                studio.now_ms += 16.0;
                studio.engine.link_tick(studio.engine.midi_now_us());
                studio.frame();
            }
        }
        for studio in studios.iter_mut() {
            studio.now_ms += 2_000.0;
            studio.heartbeat();
        }
    }
}

/// How many songs were kept in `folder`, and what was said.
fn kept_and_said(studio: &Running, folder: &std::path::Path) -> (usize, Vec<String>) {
    let kept = std::fs::read_dir(folder).map_or(0, Iterator::count);
    (kept, std::iter::from_fn(|| studio.engine.take_told()).collect())
}

/// A whole other song.
fn another() -> sync::Update {
    small(500, "A9")
}

/// One of a single track.
fn small(author: u64, name: &str) -> sync::Update {
    let other = studio_assembly::copy(author);
    let track = Track::new(TrackId(9), name);
    other.project.execute(TrackAction::AddTrack { track }.into()).unwrap();
    other.shared.updates_since(sync::Version::NOTHING).unwrap().unwrap()
}

/// Send `song` to everyone in home's session under the name of its own.
fn send_as_homes(network: &FakeNetwork, home: &Running, song: &sync::Update) {
    let document = home.engine.session_document().1;
    let old = network.join(PeerId(77));
    old.send(To::Everyone, encode_for(&Frame::Update(song.clone()), document)).unwrap();
}

/// Home with its second song open, and a whole other song on its way to
/// everyone there under that one's name.
fn home_sent_another(root: &std::path::Path) -> (Running, FakeNetwork) {
    let [a, b] = songs(root);
    let network = FakeNetwork::new();
    let engine = kept_in(&root.join("home"));
    engine.open(&a).unwrap();
    let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
    settle(&mut [&mut home]);
    home.engine.open(&b).unwrap();
    settle(&mut [&mut home]);
    send_as_homes(&network, &home, &another());
    (home, network)
}

/// Home's engine refuses what a window did and has the windows filled again,
/// whether that window was told before or not: it's kept once, and said once,
/// also when the window can't come back at the first try.
#[test]
fn what_home_refused_of_its_own_window_is_kept_once_before_it_is_filled_again() {
    for is_told_first in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (mut home, network) = home_sent_another(root.path());
        // The other song reaches the window, and its person goes on from there.
        home.person.borrow_mut().receive(0.0);
        assert_eq!(home.tracks()[0].len(), 2);
        home.add(3, "mine");
        let failing = std::cell::Cell::new(3);
        home.hub.rejoin_with(Box::new(move |peer| {
            if failing.get() == 0 {
                let carrier: CarrierRef = Arc::new(network.join(PeerId(peer)));
                return Ok((carrier, Invite::loopback(4100)));
            }
            failing.set(failing.get() - 1);
            Err("not now".into())
        }));
        home.hub.receive(0.0);
        if is_told_first {
            home.hub.heartbeat(0.0);
            home.person.borrow_mut().receive(0.0);
            home.hub.receive(0.0);
            home.person.borrow_mut().receive(0.0);
            assert!(home.person.borrow().is_refused());
        }
        as_time_goes_by(&mut [&mut home]);
        assert_eq!(home.tracks(), [["B1"], ["B1"]]);
        let (kept, said) = kept_and_said(&home, &root.path().join("home"));
        assert_eq!((kept, said.len()), (1, 1), "told first: {is_told_first}, {said:?}");
        assert_eq!(crate::status::urgent_message(&said[0]), Some("Changes not taken"));
        let kept = root.path().join("home").join("Not taken in");
        assert!(on_disk(&home, &kept).contains(&"mine".to_owned()));
    }
}

/// The other song comes twice, and each time the person goes on from it: both
/// are kept, though the second counts its steps from where the first did.
#[test]
fn what_is_refused_after_the_window_was_filled_again_is_kept_as_well() {
    let another = another();
    for is_at_home in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let [a, _] = songs(root.path());
        let network = FakeNetwork::new();
        let engine = kept_in(&root.path().join("home"));
        engine.open(&a).unwrap();
        let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
        let engine = kept_in(&root.path().join("guest"));
        let mut guest = Running::on(Arc::new(network.clone()), engine, 2, connect());
        as_time_goes_by(&mut [&mut home, &mut guest]);
        for (id, name) in [(3, "mine"), (4, "your")] {
            send_as_homes(&network, &home, &another);
            let person = if is_at_home { &home } else { &guest };
            person.person.borrow_mut().receive(person.now_ms);
            assert_eq!(person.tracks()[0].len(), 2);
            person.add(id, name);
            as_time_goes_by(&mut [&mut home, &mut guest]);
            for tracks in home.tracks().into_iter().chain(guest.tracks()) {
                assert_eq!(tracks, ["A1"], "at home: {is_at_home}, {name}");
            }
        }
        let (person, folder) = if is_at_home { (&home, "home") } else { (&guest, "guest") };
        let folder = root.path().join(folder);
        let (kept, said) = kept_and_said(person, &folder);
        assert_eq!((kept, said.len()), (2, 2), "at home: {is_at_home}, {said:?}");
        assert!(on_disk(person, &folder.join("Not taken in")).contains(&"mine".to_owned()));
        assert!(on_disk(person, &folder.join("Not taken in 2")).contains(&"your".to_owned()));
    }
}

/// A device refused before it heard which song it's in, whose song takes long
/// to come: it has it in the end.
#[test]
fn a_device_refused_before_the_song_has_come_gets_it() {
    let root = tempfile::tempdir().unwrap();
    let network = FakeNetwork::new();
    let engine = kept_in(&root.path().join("guest"));
    let mut guest = Running::on(Arc::new(network.clone()), engine, 2, connect());
    add_by_agent(&guest, 3, "mine");
    let home = network.join(PeerId(9));
    let say = |frame: &Frame| home.send(To::Everyone, encode_for(frame, Some(5_000))).unwrap();
    say(&Frame::Refused(5_000));
    say(&Frame::Document(5_000));
    as_time_goes_by(&mut [&mut guest]);
    assert!(!guest.engine.is_refused_there(), "kept, and asked for");
    say(&Frame::Document(5_000));
    as_time_goes_by(&mut [&mut guest]);
    say(&Frame::Update(another()));
    as_time_goes_by(&mut [&mut guest]);
    assert_eq!(guest.tracks(), [["A9"], ["A9"]]);
    assert_eq!(kept_and_said(&guest, &root.path().join("guest")).0, 1);
}

/// What home's person does while the engine looks at another song is only on
/// its way: it's in the song, and nothing is kept or said.
#[test]
fn an_edit_behind_a_refused_song_is_in_the_song() {
    let root = tempfile::tempdir().unwrap();
    let (mut home, _network) = home_sent_another(root.path());
    home.hub.receive(0.0);
    home.add(3, "mine");
    assert!(!home.hub.follow(0.0), "not before the edit is there");
    home.hub.receive(16.0);
    assert!(home.hub.follow(16.0));
    as_time_goes_by(&mut [&mut home]);
    assert_eq!(home.tracks(), [["B1", "mine"], ["B1", "mine"]]);
    assert_eq!(kept_and_said(&home, &root.path().join("home")), (0, vec![]));
}

/// What home refused can't be kept on the device, and its person saves it
/// themselves: it stays there, and the device goes on with home's song, or
/// with one of its own.
#[test]
fn a_refused_copy_saved_by_its_person_is_let_go_of() {
    for opens_its_own in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let [a, b] = songs(root.path());
        let network = FakeNetwork::new();
        let engine = common::engine();
        engine.open(&a).unwrap();
        let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
        settle(&mut [&mut home]);
        let guest_engine = common::engine();
        // A file is where the folder would go.
        let beside = root.path().join("beside");
        std::fs::write(&beside, "").unwrap();
        guest_engine.keep_refused_in(move |name| beside.join(name));
        let before = network.join(PeerId(79)).peers();
        let mut guest = Running::on(lines(&network, &home, true), guest_engine, 2, connect());
        mix_into(&network, &before, "mine");
        as_time_goes_by(&mut [&mut home, &mut guest]);
        assert!(guest.engine.is_refused_there(), "nothing is let go of until it's kept");
        assert!(guest.tracks()[1].contains(&"mine".to_owned()));

        let saved = root.path().join("saved");
        let to = Some(saved.display().to_string());
        run_on(&guest.engine, project_file::ProjectFileAction::SaveSession { to });
        if opens_its_own {
            let own = root.path().join("own");
            guest.engine.new_session(&own).unwrap();
            add_by_agent(&guest, 1, "C1");
            as_time_goes_by(&mut [&mut home, &mut guest]);
            assert_eq!(guest.tracks(), [["C1"], ["C1"]], "its window shows it");
        } else {
            as_time_goes_by(&mut [&mut home, &mut guest]);
            assert_eq!(guest.tracks(), [["A1"], ["A1"]]);
        }
        assert!(!guest.engine.is_refused_there());
        home.engine.open(&b).unwrap();
        as_time_goes_by(&mut [&mut home, &mut guest]);
        for tracks in home.tracks().into_iter().chain(guest.tracks()) {
            assert_eq!(tracks, ["B1"], "opens its own: {opens_its_own}");
        }
        assert!(on_disk(&guest, &saved).contains(&"mine".to_owned()));
        assert_eq!((on_disk(&home, &a), on_disk(&home, &b)), (vec!["A1".into()], vec!["B1".into()]));
    }
}

/// An app that keeps no songs of its own (a second window on somebody's
/// session) keeps what's refused too, and gets the song.
#[test]
fn a_window_that_only_joins_keeps_what_was_refused() {
    let root = tempfile::tempdir().unwrap();
    let [a, _] = songs(root.path());
    let network = FakeNetwork::new();
    let engine = common::engine();
    engine.open(&a).unwrap();
    let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
    settle(&mut [&mut home]);
    let guest_engine = common::engine();
    let beside = root.path().join("beside");
    guest_engine.keep_refused_in({
        let beside = beside.clone();
        move |name| launcher_home::new_project_folder(&beside, Some(name))
    });
    let before = network.join(PeerId(79)).peers();
    let mut guest = Running::on(lines(&network, &home, true), guest_engine, 2, connect());
    mix_into(&network, &before, "mine");
    for _ in 0..4 {
        settle(&mut [&mut home, &mut guest]);
    }
    for tracks in home.tracks().into_iter().chain(guest.tracks()) {
        assert_eq!(tracks, ["A1"]);
    }
    assert!(on_disk(&guest, &beside.join("Not taken in")).contains(&"mine".to_owned()));
}

/// A page in a browser: home opens the next song, and is started again. It
/// says its copy is over, and nothing of the last song gets into the next.
#[test]
fn a_page_whose_song_was_opened_anew_has_a_copy_to_let_go_of() {
    use elsewhere_view::Song;
    use timeline_view_model::Edit;
    use timeline_view_model::source::Source as _;

    struct Silent;
    impl elsewhere_view::Way for Silent {
        fn say(&self, _: home_machine::desk::Say) -> bool {
            true
        }
        fn heard(&self) -> (Option<sound_stream::Moment>, u64) {
            (None, 0)
        }
        fn rate(&self) -> time::SampleRate {
            time::SampleRate::constant(48_000)
        }
        fn may(
            &self,
            session: &session::Session,
            by: session::Author,
            project: &project::ProjectState,
            edits: &[project::ProjectAction],
        ) -> Result<(), session::SessionError> {
            actions::claims::check(session, by, project, edits)
        }
    }

    let root = tempfile::tempdir().unwrap();
    let [a, b] = songs(root.path());
    let network = FakeNetwork::new();
    let engine = common::engine();
    engine.open(&a).unwrap();
    let mut home = Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share);
    settle(&mut [&mut home]);
    let ways = lines(&network, &home, true);
    let page = |person: u64| {
        let author = common::author(person);
        let copy = studio_assembly::copy(author.peer());
        let carrier = ways.connect(&Invite::loopback(4100), PeerId(author.peer())).unwrap();
        let who = (author, format!("Person {person}"), session::DeviceKind::Browser);
        Song::new(who, (copy.project, copy.shared), carrier, std::rc::Rc::new(Silent), 0.0)
    };
    let mut now = 0.0;
    let mut pass = |home: &mut Running, pages: &mut [&mut Song]| {
        for _ in 0..4 {
            for _ in 0..12 {
                now += 200.0;
                home.frame();
                pages.iter_mut().for_each(|page| page.tick(now));
            }
            home.heartbeat();
        }
    };
    let names = |song: &Song| {
        song.project()
            .tracks
            .all()
            .iter()
            .map(|track| track.name.clone())
            .collect::<Vec<_>>()
    };
    let add = |song: &mut Song, id: u64, name: &str| {
        let track = Track::new(TrackId(id), name);
        song.execute(Edit::Project(TrackAction::AddTrack { track }.into()), 0.0).unwrap();
    };
    let mut first = page(11);
    pass(&mut home, &mut [&mut first]);
    add(&mut first, 2, "A2");
    pass(&mut home, &mut [&mut first]);
    assert_eq!((names(&first).len(), first.is_over(), home.tracks()[1].len()), (2, false, 2));

    home.engine.open(&b).unwrap();
    // On its way as the song changes: it's in the one it was made in.
    add(&mut first, 3, "A3");
    pass(&mut home, &mut [&mut first]);
    assert!(first.is_over(), "home has another song open");
    add(&mut first, 4, "A4");
    pass(&mut home, &mut [&mut first]);
    assert_eq!(home.tracks(), [["B1"], ["B1"]]);
    let mut next = page(12);
    pass(&mut home, &mut [&mut next, &mut first]);
    assert_eq!((names(&next), next.is_over()), (vec!["B1".to_owned()], false));
    add(&mut next, 2, "B2");
    pass(&mut home, &mut [&mut next, &mut first]);
    assert_eq!(home.tracks()[1], ["B1", "B2"]);
    assert_eq!(on_disk(&home, &a), ["A1", "A2", "A3", "A4"]);
    assert_eq!(on_disk(&home, &b), ["B1", "B2"]);
}

/// The line to a home that goes away and comes back: all a device has goes
/// over it, its engine's and its window's, and with it down each is alone.
#[derive(Clone)]
struct Far {
    network: FakeNetwork,
    /// Home's door, while home is there, and how often it has come.
    home: Arc<std::sync::Mutex<(u64, Option<Arc<Door>>)>>,
}

impl Far {
    fn to(network: &FakeNetwork) -> Far {
        Far {
            network: network.clone(),
            home: Arc::default(),
        }
    }

    /// Home is there: its `door`, one for as long as it runs.
    fn comes(&self, door: &Arc<Door>) {
        let mut now = self.home.lock().unwrap();
        *now = (now.0 + 1, Some(Arc::clone(door)));
    }

    fn goes(&self) {
        self.home.lock().unwrap().1 = None;
    }
}

impl Network for Far {
    fn share(&self, _: PeerId) -> Result<carrier::Shared, carrier::CarrierError> {
        unreachable!("the session is home's")
    }

    fn connect(&self, _: &Invite, me: PeerId) -> Result<CarrierRef, carrier::CarrierError> {
        Ok(Arc::new(FarLine {
            far: self.clone(),
            me,
            now: std::sync::Mutex::default(),
        }))
    }
}

struct FarLine {
    far: Far,
    me: PeerId,
    /// Which coming of home's it's to, the way in there, and who is.
    now: std::sync::Mutex<(u64, Option<CarrierRef>, std::collections::BTreeSet<PeerId>)>,
}

impl FarLine {
    /// The way in now; with it gone, whoever was there goes into `left`.
    fn inside(&self, left: &mut Vec<Event>) -> Option<CarrierRef> {
        let home = self.far.home.lock().unwrap();
        let mut now = self.now.lock().unwrap();
        if now.1.is_some() && (home.1.is_none() || home.0 != now.0) {
            now.1 = None;
            left.extend(std::mem::take(&mut now.2).into_iter().map(|peer| Event::Left { peer }));
        }
        if let (None, Some(door)) = (&now.1, &home.1) {
            let me = PeerId(self.me.0 ^ (home.0 << 56));
            (now.0, now.1) = (home.0, Some(door.through(Arc::new(self.far.network.join(me)))));
        }
        now.1.clone()
    }
}

impl carrier::Carrier for FarLine {
    fn me(&self) -> PeerId {
        self.me
    }

    fn peers(&self) -> Vec<PeerId> {
        self.now.lock().unwrap().2.iter().copied().collect()
    }

    fn max_message(&self) -> usize {
        carrier::SMALLEST_MAX_MESSAGE
    }

    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), carrier::CarrierError> {
        // Who left is said at the next look.
        let is_up = self.far.home.lock().unwrap().1.is_some();
        let inside = self.now.lock().unwrap().1.clone().filter(|_| is_up);
        inside.ok_or(carrier::CarrierError::Closed)?.send(to, bytes)
    }

    fn receive(&self) -> Vec<Event> {
        let mut events = Vec::new();
        let inside = self.inside(&mut events);
        for event in inside.map(|inside| inside.receive()).unwrap_or_default() {
            let mut now = self.now.lock().unwrap();
            match &event {
                Event::Joined { peer } => _ = now.2.insert(*peer),
                Event::Left { peer } => _ = now.2.remove(peer),
                Event::Received { .. } => {}
            }
            events.push(event);
        }
        events
    }
}

/// Home, with `song` open.
fn home_at(network: &FakeNetwork, song: &std::path::Path) -> Running {
    let engine = common::engine();
    engine.open(song).unwrap();
    Running::on(Arc::new(network.clone()), engine, 1, ConnectionAction::Share)
}

/// A device's engine with its own songs, or one that keeps none (no window,
/// or a window that only joins); what's kept beside goes in `folder` too.
pub(super) fn device(folder: &std::path::Path, keeps_songs: bool) -> Arc<studio_engine::Engine> {
    if keeps_songs {
        return kept_in(folder);
    }
    let engine = common::engine();
    let beside = folder.to_path_buf();
    engine.keep_refused_in(move |name| launcher_home::new_project_folder(&beside, Some(name)));
    engine
}

/// What a device has with home started again, `alone` done while it's away.
fn with_home_started_again(keeps_songs: bool, alone: impl Fn(&mut Running, &Far)) -> ([Vec<String>; 2], Vec<Vec<String>>, Vec<String>) {
    let root = tempfile::tempdir().unwrap();
    let [a, _] = songs(root.path());
    let network = FakeNetwork::new();
    let far = Far::to(&network);
    let folder = root.path().join("device");
    let mut home = home_at(&network, &a);
    far.comes(&Arc::new(home.engine.door()));
    let mut guest = Running::on(Arc::new(far.clone()), device(&folder, keeps_songs), 2, connect());
    as_time_goes_by(&mut [&mut home, &mut guest]);
    assert_eq!(guest.tracks(), [["A1"], ["A1"]]);
    alone(&mut guest, &far);
    drop(home);
    let mut home = home_at(&network, &a);
    far.comes(&Arc::new(home.engine.door()));
    as_time_goes_by(&mut [&mut home, &mut guest]);
    assert_eq!(home.tracks(), [["A1"], ["A1"]]);
    let (_, said) = kept_and_said(&guest, &folder);
    let kept = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .map(|kept| on_disk(&home, &kept.unwrap().path()));
    (guest.tracks(), kept.collect(), said)
}

/// Home is started again, and a device in its song goes on in it, whether
/// or not it keeps songs of its own: nothing was done there, so nothing is
/// kept, and nothing said. (One with no window stayed on its copy.)
#[test]
fn a_device_goes_on_with_home_started_again() {
    for keeps_songs in [true, false] {
        let (tracks, kept, said) = with_home_started_again(keeps_songs, |guest, far| {
            far.goes();
            as_time_goes_by(&mut [guest]);
        });
        assert_eq!(tracks, [["A1"], ["A1"]], "keeps songs: {keeps_songs}");
        assert_eq!((kept, said), (vec![], vec![]), "keeps songs: {keeps_songs}");
    }
}

/// What was done on the device as home went, or while it was away, isn't in
/// home's song: it's kept with the song it was done to, and said, once.
#[test]
fn what_is_done_while_home_is_away_is_kept_and_said() {
    type Alone = fn(&mut Running, &Far);
    let cases: [(&str, Alone); 4] = [
        ("in the window, alone", |guest, far| {
            far.goes();
            as_time_goes_by(&mut [&mut *guest]);
            guest.add(3, "mine");
            as_time_goes_by(&mut [guest]);
        }),
        ("in the window, before the line was seen to be down", |guest, far| {
            far.goes();
            guest.add(3, "mine");
            as_time_goes_by(&mut [guest]);
        }),
        ("in the window, sent and never heard", |guest, far| {
            guest.add(3, "mine");
            guest.frame();
            far.goes();
            guest.frame();
        }),
        ("by an agent, alone", |guest, far| {
            far.goes();
            as_time_goes_by(&mut [&mut *guest]);
            add_by_agent(guest, 3, "mine");
            as_time_goes_by(&mut [guest]);
        }),
    ];
    for keeps_songs in [true, false] {
        for (case, alone) in cases {
            let case = format!("{case}, keeps songs: {keeps_songs}");
            let (tracks, kept, said) = with_home_started_again(keeps_songs, alone);
            assert_eq!(tracks, [["A1"], ["A1"]], "{case}");
            assert_eq!(kept, [["A1", "mine"]], "{case}, {said:?}");
            assert_eq!(said.len(), 1, "{case}, {said:?}");
            assert_eq!(crate::status::urgent_message(&said[0]), Some("Changes not taken"), "{case}");
        }
    }
}

/// Home is started again and opens no song by itself: a device in the last
/// one keeps it as it was (it's said there that it was closed), and follows
/// once it's opened again. What was done meanwhile is kept, and said once.
#[test]
fn a_song_closed_at_home_stays_on_the_device_until_its_open_again() {
    type Alone = fn(&mut Running);
    let nothing: Alone = |_| {};
    let cases: [(&str, Alone, Alone, usize); 4] = [
        ("nothing", nothing, nothing, 0),
        ("in the window, with home away", |guest| guest.add(3, "mine"), nothing, 1),
        ("in the window, with the song closed", nothing, |guest| guest.add(3, "mine"), 1),
        (
            "by an agent, with the song closed",
            nothing,
            |guest| add_by_agent(guest, 3, "mine"),
            1,
        ),
    ];
    for keeps_songs in [true, false] {
        for (case, away, closed, lost) in cases {
            let case = format!("{case}, keeps songs: {keeps_songs}");
            let root = tempfile::tempdir().unwrap();
            let [a, _] = songs(root.path());
            let network = FakeNetwork::new();
            let far = Far::to(&network);
            let folder = root.path().join("device");
            let mut home = home_at(&network, &a);
            far.comes(&Arc::new(home.engine.door()));
            let mut guest = Running::on(Arc::new(far.clone()), device(&folder, keeps_songs), 2, connect());
            as_time_goes_by(&mut [&mut home, &mut guest]);
            far.goes();
            away(&mut guest);
            as_time_goes_by(&mut [&mut guest]);
            drop(home);

            let mut home = Running::on(Arc::new(network.clone()), common::engine(), 1, ConnectionAction::Share);
            far.comes(&Arc::new(home.engine.door()));
            as_time_goes_by(&mut [&mut home, &mut guest]);
            closed(&mut guest);
            as_time_goes_by(&mut [&mut home, &mut guest]);
            assert!(home.tracks().iter().all(Vec::is_empty), "{case}");
            for tracks in guest.tracks() {
                assert_eq!(tracks.len(), 1 + lost, "it stays as it was, {case}: {tracks:?}");
            }

            home.engine.open(&a).unwrap();
            as_time_goes_by(&mut [&mut home, &mut guest]);
            assert_eq!(home.tracks(), [["A1"], ["A1"]], "{case}");
            assert_eq!(guest.tracks(), [["A1"], ["A1"]], "{case}");
            let (kept, said) = kept_and_said(&guest, &folder);
            assert_eq!((kept, said.len()), (lost, lost), "{case}, {said:?}");
        }
    }
}

/// Back to one's own song, or off the session alone, with the line down:
/// what was done in the window meanwhile is in no copy but the window's, and
/// is kept as that goes for the next song.
#[test]
fn what_is_done_while_the_line_is_down_is_kept_on_the_way_back() {
    for goes_back in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let [a, own] = songs(root.path());
        let network = FakeNetwork::new();
        let far = Far::to(&network);
        let mut home = home_at(&network, &a);
        far.comes(&Arc::new(home.engine.door()));
        let folder = root.path().join("device");
        let mut guest = Running::on(Arc::new(far.clone()), device(&folder, false), 2, connect());
        as_time_goes_by(&mut [&mut home, &mut guest]);
        far.goes();
        guest.add(3, "mine");
        as_time_goes_by(&mut [&mut guest]);
        run_on(&guest.engine, ConnectionAction::Disconnect);
        if goes_back {
            let here = FakeNetwork::new();
            guest.engine.set_session_network(Arc::new(here.clone()));
            run_on(&guest.engine, ConnectionAction::Share);
            let rejoin = move |peer| Ok((Arc::new(here.join(PeerId(peer))) as CarrierRef, Invite::loopback(4100)));
            guest.hub.change_session(Box::new(rejoin), guest.now_ms);
        }
        guest.frame();
        guest.engine.open(&own).unwrap();
        as_time_goes_by(&mut [&mut guest]);
        let (kept, said) = kept_and_said(&guest, &folder);
        assert_eq!((kept, said.len()), (1, 1), "goes back: {goes_back}, {said:?}");
        let kept = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap().path();
        assert_eq!(on_disk(&home, &kept), ["A1", "mine"], "goes back: {goes_back}");
        assert_eq!(on_disk(&home, &own), ["B1"], "goes back: {goes_back}");
        if goes_back {
            assert_eq!(guest.tracks(), [["B1"], ["B1"]]);
        }
    }
}

/// What can't be kept is tried again every few seconds, not at each word
/// from home, and leaves no empty folders behind.
#[test]
fn a_copy_that_cant_be_kept_is_tried_again_after_a_while() {
    let began = std::time::Instant::now();
    let root = tempfile::tempdir().unwrap();
    let [a, _] = songs(root.path());
    let network = FakeNetwork::new();
    let far = Far::to(&network);
    let mut home = home_at(&network, &a);
    far.comes(&Arc::new(home.engine.door()));
    let engine = common::engine();
    let asked = Arc::new(std::sync::atomic::AtomicU32::new(0));
    // A file where the folder should be.
    let file = root.path().join("full");
    std::fs::write(&file, "").unwrap();
    engine.keep_refused_in({
        let asked = Arc::clone(&asked);
        move |name| {
            asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            file.join(name)
        }
    });
    let mut guest = Running::on(Arc::new(far.clone()), engine, 2, connect());
    as_time_goes_by(&mut [&mut home, &mut guest]);
    far.goes();
    as_time_goes_by(&mut [&mut guest]);
    add_by_agent(&guest, 3, "mine");
    as_time_goes_by(&mut [&mut guest]);
    drop(home);
    let mut home = home_at(&network, &a);
    far.comes(&Arc::new(home.engine.door()));
    as_time_goes_by(&mut [&mut home, &mut guest]);
    assert_eq!(guest.tracks()[1], ["A1", "mine"], "nothing is let go of");
    let asked = u64::from(asked.load(std::sync::atomic::Ordering::Relaxed));
    assert!((1..=1 + began.elapsed().as_secs() / 5).contains(&asked), "asked {asked} times");
}

/// The line drops and comes back, home staying as it was: what was done
/// meanwhile gets there, and nothing is said.
#[test]
fn what_is_done_while_the_line_is_down_gets_there() {
    let root = tempfile::tempdir().unwrap();
    let [a, _] = songs(root.path());
    let network = FakeNetwork::new();
    let far = Far::to(&network);
    let mut home = home_at(&network, &a);
    let door = Arc::new(home.engine.door());
    far.comes(&door);
    let folder = root.path().join("device");
    let mut guest = Running::on(Arc::new(far.clone()), device(&folder, false), 2, connect());
    as_time_goes_by(&mut [&mut home, &mut guest]);
    assert_eq!(guest.hub.waiting(), 0);
    far.goes();
    guest.add(3, "mine");
    as_time_goes_by(&mut [&mut home, &mut guest]);
    assert_eq!(guest.hub.waiting(), 1);
    guest.add(5, "mine too");
    as_time_goes_by(&mut [&mut home, &mut guest]);
    assert_eq!(guest.hub.waiting(), 2);
    add_by_agent(&guest, 4, "agent's");
    as_time_goes_by(&mut [&mut home, &mut guest]);
    far.comes(&door);
    as_time_goes_by(&mut [&mut home, &mut guest]);
    for mut tracks in home.tracks().into_iter().chain(guest.tracks()) {
        tracks.sort();
        assert_eq!(tracks, ["A1", "agent's", "mine", "mine too"]);
    }
    assert_eq!(guest.hub.waiting(), 0, "it's there");
    // Home goes on to another song: all of the last one is known there.
    home.engine.open(&root.path().join("B")).unwrap();
    as_time_goes_by(&mut [&mut home, &mut guest]);
    assert_eq!(guest.tracks(), [["B1"], ["B1"]]);
    assert_eq!(kept_and_said(&guest, &folder), (0, vec![]));
}
