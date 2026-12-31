//! A set's hardware synths are on the right patch (#1016): a date's own in
//! place of the song's, again after the port was away, and the next song's
//! sent before it lands; timecode says each song's own hour (#1024); and none
//! of it leaves a computer that stands by for another (#1050). The synth is
//! plugged into a computer made here
//! (`midi_ports::fake`); the songs are made up.

use super::studio_parts;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::{Config, Engine, Output};
use midi_device::{Direction, MidiDevice as _, PortId};
use midi_item::{Body, Event, EventId, Message, MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use midi_ports::{
    Clock, MidiPorts,
    fake::{Computer, Destination},
};
use mixer::{MidiOutput, MixerAction};
use project::{Project as _, ProjectAction};
use serde_json::json;
use setlist::{Details, EntryId, PatchOverride, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction};

/// What the synth heard, and when (µs of the ports' clock).
type Heard = Arc<Mutex<Vec<(u64, Vec<u8>)>>>;

struct Studio {
    engine: Engine,
    ports: Arc<MidiPorts>,
    synth: PortId,
    heard: Heard,
    /// Unplugged when it's dropped.
    _plugged: Destination,
}

/// An engine with a synth on its one MIDI output, and a set of two songs
/// at `root`: song 1's Keys on program 5, song 2's on program 7, each with
/// a note on its first beat and nothing after; another track, going
/// nowhere, plays on for five seconds.
fn studio(output: Output, clock: &Clock, root: &Path) -> Studio {
    let computer = Computer::new();
    let heard = Heard::default();
    let (keep, now) = (heard.clone(), clock.clone());
    let plugged = computer.destination("studio test synth", "Synth", move |bytes| {
        keep.lock().unwrap().push((now.now_us(), bytes.to_vec()));
    });
    let ports = match output {
        Output::Offline => computer.stepped("studio patch tests", clock.clone()),
        _ => computer.ports("studio patch tests", clock.clone()),
    };
    let ports = Arc::new(ports.unwrap());
    let synth = ports
        .state()
        .devices(Direction::Output)
        .next()
        .expect("the synth is listed")
        .id
        .clone();
    let engine = studio_parts::start(Config {
        output,
        block_frames: 480,
        ..Config::default()
    })
    .unwrap();
    engine.open_midi(ports.clone());
    let studio = Studio {
        engine,
        ports,
        synth,
        heard,
        _plugged: plugged,
    };
    studio.turn(true);
    let folders = setlist_files::Folders {
        songs: root.join("Songs"),
        setlists: root.join("Setlists"),
    };
    for (n, program) in [(1, 5), (2, 7)] {
        studio.engine.new_session(&folders.songs.join(format!("Song {n}"))).unwrap();
        studio.write_song(program);
        studio.engine.save().unwrap();
    }
    studio.engine.open_setlists(folders);
    let store = studio.engine.setlist_store().unwrap();
    store
        .execute(SetlistAction::CreateSetlist {
            id: show(),
            name: "Show".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in [1, 2] {
        store
            .execute(SetlistAction::AddEntry {
                setlist: show(),
                piece: Piece::song(song::SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    studio
}

fn show() -> SetlistId {
    SetlistId("show".into())
}

impl Studio {
    fn turn(&self, enabled: bool) {
        let port = &self.synth;
        self.run(json!({"action": "midi_device.enable_output", "port": port, "enabled": enabled}));
    }

    fn run(&self, call: serde_json::Value) {
        let action = actions::Action::from_value(serde_json::from_value(call).unwrap()).unwrap();
        let by = session::Author::LOCAL;
        self.engine.run(actions::Request { by, action }).unwrap();
    }

    fn write_song(&self, program: u8) {
        let mut content = MidiItem::new();
        content.notes.insert(NoteId(0), Note::new(0, TICKS_PER_QUARTER / 2, 60, 100));
        let body = Body::Channel {
            channel: 0,
            message: Message::Program { program },
            shape: Default::default(),
        };
        content.events.insert(EventId(0), Event { at: 0, body });
        let track = Track::new(TrackId(1), "Keys");
        let output = MidiOutput {
            device: 0,
            channel: Some(3),
        };
        let item = content.item(item::ItemId(1), TrackId(1), 0.0, 5.0);
        let mut long = MidiItem::new();
        long.notes.insert(NoteId(0), Note::new(0, 10 * TICKS_PER_QUARTER, 48, 100));
        let long = long.item(item::ItemId(2), TrackId(2), 0.0, 5.0);
        let bass = Track::new(TrackId(2), "Bass");
        let actions: Vec<ProjectAction> = vec![
            TrackAction::AddTrack { track }.into(),
            item::ItemAction::AddItem { item }.into(),
            TrackAction::AddTrack { track: bass }.into(),
            item::ItemAction::AddItem { item: long }.into(),
            ProjectAction::Mixer(MixerAction::SetMidiOutput {
                id: TrackId(1),
                output: Some(output),
                port: None,
            }),
        ];
        self.engine.project.execute_all(actions).unwrap();
    }

    fn entry(&self, n: usize) -> EntryId {
        let sets = self.engine.setlist_store().unwrap().setlists();
        sets.get(&show()).unwrap().entries[n].id
    }

    fn current(&self) -> EntryId {
        self.engine.performer().unwrap().performance().unwrap().current
    }

    /// What reached the synth since it was last asked.
    fn told(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.heard.lock().unwrap())
            .into_iter()
            .map(|(_, bytes)| bytes)
            .collect()
    }

    /// A block played offline, and everything of it sent.
    fn block(&self, clock: &Clock) -> Vec<Vec<u8>> {
        self.engine.render_into(480, &mut Vec::new()).unwrap();
        clock.set(clock.now_us() + 1_000_000);
        self.ports.send_due();
        self.told()
    }
}

#[test]
fn a_dates_own_patch_replaces_the_songs_and_comes_back_with_the_port() {
    let root = tempfile::tempdir().unwrap();
    let clock = Clock::manual(0);
    let studio = studio(Output::Offline, &clock, root.path());
    let own = PatchOverride {
        track: "keys".into(),
        channel: None,
        bank: Some(130),
        program: 12,
    };
    let store = studio.engine.setlist_store().unwrap();
    store
        .execute(SetlistAction::SetEntryPatches {
            setlist: show(),
            entry: studio.entry(1),
            patches: vec![own],
        })
        .unwrap();
    studio.told();
    let open = PerformAction::OpenSetlist {
        setlist: show(),
        from: None,
    };
    studio.engine.perform(open).unwrap();
    assert_eq!(studio.told(), [vec![0xc2, 5]], "stopped on song 1: its own, at once");
    studio.engine.perform(PerformAction::NextSong).unwrap();
    let chosen = [vec![0xb2, 0, 1], vec![0xb2, 32, 2], vec![0xc2, 12]];
    assert_eq!(studio.told(), chosen, "song 2: the date's");

    studio.engine.transport.execute(TransportAction::Play).unwrap();
    let played: Vec<_> = (0..8).flat_map(|_| studio.block(&clock)).collect();
    assert!(played.contains(&vec![0x92, 60, 100]), "{played:?}");
    assert!(!played.contains(&vec![0xc2, 7]), "never the song's: {played:?}");

    // Away and back, as after a replug: nothing of the song says it again.
    studio.turn(false);
    studio.block(&clock);
    studio.turn(true);
    studio.engine.midi_state();
    let again: Vec<_> = (0..2).flat_map(|_| studio.block(&clock)).collect();
    // What it had down when it went is let go of first.
    assert_eq!(
        again,
        [vec![vec![0x82, 60, 0]], chosen.to_vec()].concat(),
        "told again what it is on"
    );
}

/// Played in real time on the null output: the next song's patch reaches
/// the synth its lead before the song does, and once.
#[test]
fn the_next_songs_patch_is_sent_before_it_lands() {
    let root = tempfile::tempdir().unwrap();
    let clock = Clock::monotonic();
    let studio = studio(Output::Null, &clock, root.path());
    let engine = &studio.engine;
    let ms = midi_device::MOST_PATCH_LEAD_MS;
    studio.run(json!({"action": "midi_device.set_patch_lead", "port": studio.synth, "ms": ms}));
    assert_eq!(studio.ports.state().output(&studio.synth).patch_lead_ms, ms);
    let open = PerformAction::OpenSetlist {
        setlist: show(),
        from: None,
    };
    engine.perform(open).unwrap();
    engine.perform(PerformAction::SetLive { on: true }).unwrap();
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "{what}: not within a minute");
            engine.link_tick(engine.midi_now_us());
            std::thread::yield_now();
        }
    };
    until("made ready", &|| engine.setlist_ready().unwrap().done);
    let (first, second) = (studio.entry(0), studio.entry(1));
    // A busy machine may be late to the end of the song: again then.
    let early = (0..10).any(|_| {
        engine.perform(PerformAction::GoToSong { entry: first }).unwrap();
        engine.transport.execute(TransportAction::Play).unwrap();
        studio.run(json!({"action": "transport.seek", "seconds": 3.9}));
        until("away from the start", &|| engine.playhead() > 3.8);
        until("in song 1's end", &|| engine.playhead() > 3.95 || studio.current() == second);
        studio.told();
        let note = |bytes: &[u8]| bytes == [0x92, 60, 100];
        until("song 2 plays", &|| {
            studio.heard.lock().unwrap().iter().any(|(_, bytes)| note(bytes))
        });
        assert_eq!(studio.current(), second);
        let heard = std::mem::take(&mut *studio.heard.lock().unwrap());
        let programs: Vec<_> = heard.iter().filter(|(_, bytes)| bytes[0] == 0xc2).collect();
        assert_eq!(programs.len(), 1, "once: {heard:?}");
        assert_eq!(programs[0].1, [0xc2, 7]);
        let (landed, _) = heard.iter().find(|(_, bytes)| note(bytes)).unwrap();
        landed.saturating_sub(programs[0].0) >= u64::from(ms) * 1_000 / 2
    });
    assert!(early, "the patch came with the song, not before it");
}

/// Timecode led out of a set: each song from its own hour, the one before
/// keeping its own till the next lands.
#[test]
fn each_song_is_at_its_own_hour_of_the_shows_timecode() {
    let root = tempfile::tempdir().unwrap();
    let clock = Clock::manual(0);
    let studio = studio(Output::Offline, &clock, root.path());
    let store = studio.engine.setlist_store().unwrap();
    for (n, timecode) in [(0, "01:00:00:00"), (1, "02:00:00:00")] {
        store
            .execute(SetlistAction::SetEntryTimecode {
                setlist: show(),
                entry: studio.entry(n),
                timecode: Some(timecode.parse().unwrap()),
            })
            .unwrap();
    }
    let outputs = json!([{"kind": "mtc", "port": studio.synth}]);
    studio.run(json!({"action": "transport_link.lead_clock", "outputs": outputs}));
    let open = PerformAction::OpenSetlist {
        setlist: show(),
        from: None,
    };
    studio.engine.perform(open).unwrap();
    studio.engine.transport.execute(TransportAction::Play).unwrap();
    // The hours said, one for each eighth quarter frame.
    let hours = |blocks: usize| -> Vec<u8> {
        let sent: Vec<_> = (0..blocks).flat_map(|_| studio.block(&clock)).collect();
        let pieces = sent.iter().filter(|bytes| bytes[0] == 0xf1).map(|bytes| bytes[1]);
        pieces.filter(|piece| piece >> 4 == 6).map(|piece| piece & 0xf).collect()
    };
    let first = hours(100);
    assert!(first.len() > 5 && first.iter().all(|hour| *hour == 1), "{first:?}");
    // Gone to while it plays: song 1's hour till song 2 is there.
    studio.engine.perform(PerformAction::NextSong).unwrap();
    let second = hours(100);
    let lands = second.iter().take_while(|hour| **hour == 1).count();
    assert!(lands < 5 && second[lands..].iter().all(|hour| *hour == 2), "{second:?}");
    assert!(second.len() > lands + 5, "{second:?}");
}

/// Two computers on one synth: the one that stands by plays the song and
/// says nothing of it. Taking over in the middle, the synth is on the song's
/// patch, and its clock runs, though the program was said long before.
#[test]
fn standing_by_nothing_is_sent_until_it_takes_over() {
    let root = tempfile::tempdir().unwrap();
    let clock = Clock::manual(0);
    let studio = studio(Output::Offline, &clock, root.path());
    let outputs = json!([{"kind": "midi_clock", "port": studio.synth}]);
    studio.run(json!({"action": "transport_link.lead_clock", "outputs": outputs}));
    studio.told();
    studio.run(json!({"action": "standby.stand_by", "main": "stage-left"}));
    let open = PerformAction::OpenSetlist {
        setlist: show(),
        from: None,
    };
    studio.engine.perform(open).unwrap();
    studio.engine.transport.execute(TransportAction::Play).unwrap();
    let held: Vec<_> = (0..50).flat_map(|_| studio.block(&clock)).collect();
    assert_eq!(held, Vec::<Vec<u8>>::new());
    assert!(studio.engine.playhead() > 0.4, "it plays all the while");

    studio.run(json!({"action": "standby.take_over"}));
    assert_eq!(studio.told(), [vec![0xc2, 5]]);
    let after: Vec<_> = (0..50).flat_map(|_| studio.block(&clock)).collect();
    let said = |status: u8| after.iter().filter(|bytes| bytes[0] == status).count();
    assert!(said(0xf8) > 15, "a clock: {after:?}");
    assert_eq!(said(0xfb) + said(0xfa), 1, "told to go on, once: {after:?}");
    assert!(studio.engine.playhead() > 0.9, "and nothing moved");
}
