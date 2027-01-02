//! An export is of the song as the window has it when it's asked for: an
//! edit in a history step still open, or one still on its way to the
//! engine, is in the file, and what's done after that isn't.

use std::time::Duration;

use actions::{Action, Refusal, Request};
use agent_socket::Host as _;
use audio_item::AudioItem;
use automation::{AutomationAction, Envelope, EnvelopeId, Mode, ModeOwner, Target};
use effect_chains::{EffectsAction, Owner};
use history::HistoryAction;
use item::{ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use signal::{Block, ChainAction};
use track::{Track, TrackAction, TrackId};

use super::common::{Room, Window, author, engine, run};
use crate::control::{Host, Inbox, Slot};

const TONE: TrackId = TrackId(1);
/// What the song plays at, every sample of it, with nothing changed.
const LEVEL: f32 = 0.5;

fn on_master(action: ChainAction) -> Action {
    Action::Effects(EffectsAction {
        owner: Owner::Master,
        action,
    })
}

fn bypass(bypass: bool) -> Action {
    on_master(ChainAction::BypassBlock {
        layer: signal::MAIN.into(),
        block: "4".into(),
        bypass,
    })
}

fn fader(gain: f64) -> Action {
    Action::Mixer(MixerAction::SetVolume {
        id: StripId::Track(TONE),
        gain,
    })
}

fn mute() -> Action {
    Action::Mixer(MixerAction::SetMute {
        id: StripId::Track(TONE),
        muted: true,
    })
}

/// The track's volume written to half all through.
fn automated() -> Action {
    Action::Automation(AutomationAction::AddEnvelope {
        envelope: Envelope {
            points: vec![curve::Point::new(0.0, 0.5)],
            ..Envelope::new(EnvelopeId(1), Target::Volume(TONE))
        },
    })
}

/// A song open in a window, as an agent's tools reach it: a second of a
/// steady level, and a gain of half on the master, switched off.
struct Desk {
    room: Room,
    window: Window,
    host: Host,
    slot: Slot,
    studio: std::rc::Rc<std::cell::RefCell<crate::studio::Studio>>,
    _folder: tempfile::TempDir,
}

impl Desk {
    fn new() -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        let song = folder.path().join("Song");
        let engine = engine();
        engine.new_session(&song).expect("a song");
        let media = song.join("steady.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&media, spec).expect("a file");
        for _ in 0..48_000 {
            writer.write_sample(LEVEL).expect("written");
        }
        writer.finalize().expect("finished");

        let mut room = Room::new(engine.clone(), 0);
        let studio = room.join(1, "Someone");
        room.follows(&studio);
        room.pump();
        let track = Track::new(TONE, "Tone");
        run(&studio, TrackAction::AddTrack { track }).expect("a track");
        let item = AudioItem::new(media.display().to_string()).item(ItemId(1), TONE, 0.0, 1.0);
        run(&studio, ItemAction::AddItem { item }).expect("an item");
        let block = Block::signal("4", "gain").param("gain", -6.020_6);
        run(
            &studio,
            on_master(ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block,
                at: None,
            }),
        )
        .expect("an effect");
        run(&studio, bypass(true)).expect("switched off");
        run(
            &studio,
            AutomationAction::SetTrackMode {
                owner: ModeOwner::Track(TONE),
                mode: Mode::Read,
            },
        )
        .expect("read");
        room.pump();

        let window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
        let inbox = Inbox::default();
        let host = Host {
            inbox: inbox.clone(),
            windows: 1,
            engine,
            shots: None,
            who: None,
        };
        Desk {
            room,
            window,
            host,
            slot: Slot { inbox, window: 0 },
            studio,
            _folder: folder,
        }
    }

    /// What `action` answers through the control socket. What the window
    /// sends isn't handed on: it stays on its way.
    fn ask(&mut self, action: Action) -> Result<Option<serde_json::Value>, Refusal> {
        let (host, slot) = (&self.host, &self.slot);
        let window = &mut self.window;
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| host.run(None, Request { by: author(1), action }));
            while !asked.is_finished() {
                window.does(|screen| slot.serve(screen, &screen.platform));
                std::thread::park_timeout(Duration::from_millis(1));
            }
            asked.join().expect("answered")
        })
    }

    fn begin(&mut self) {
        let name = "Trial".into();
        self.ask(Action::ProjectHistory(HistoryAction::BeginHistoryStep { name, timeout_s: None }))
            .expect("a step");
    }

    fn discard(&mut self) {
        self.ask(Action::ProjectHistory(HistoryAction::EndHistoryStep {
            name: "Trial".into(),
            unfinished: false,
            discard_if_exclusive: true,
        }))
        .expect("taken back");
    }

    fn export(&mut self) {
        let asked = serde_json::json!({ "sample": "float32", "tail_ms": 0, "tail_until_db": null });
        let asked = serde_json::from_value(asked).expect("an export");
        self.ask(Action::Listen(render::ListenAction::StartBounce(asked)))
            .expect("it starts");
    }

    /// The export's report once `is_there`.
    fn report(&mut self, is_there: impl Fn(&render::BounceReport) -> bool) -> render::BounceReport {
        loop {
            let read = self
                .ask(Action::Listen(render::ListenAction::ReadBounce { id: None, within: None }))
                .expect("one was made")
                .expect("its report");
            let report: render::BounceReport = serde_json::from_value(read).expect("a report");
            if is_there(&report) || !report.running() {
                return report;
            }
            std::thread::park_timeout(Duration::from_millis(1));
        }
    }

    /// The level in the middle of the file, once it's made.
    fn exported(&mut self) -> f32 {
        let report = self.report(|_| false);
        assert_eq!(report.phase, render::BouncePhase::Finished, "{report:?}");
        let samples = hound::WavReader::open(&report.songs[0].files[0].path)
            .expect("the file")
            .into_samples::<f32>();
        samples
            .skip(48_000)
            .step_by(2)
            .map(|sample| sample.expect("a sample"))
            .next()
            .expect("a level")
    }
}

fn is(heard: f32, expected: f32, what: &str) {
    assert!((heard - expected).abs() < 0.001, "{what}: {heard}, not {expected}");
}

/// Everything an export must have in it: what it's called, the edit, and
/// the level it leaves.
fn changes() -> [(&'static str, Action, f32); 4] {
    [
        ("an effect switched on", bypass(false), LEVEL / 2.0),
        ("a fader", fader(0.5), LEVEL / 2.0),
        ("a mute", mute(), 0.0),
        ("automation", automated(), LEVEL / 2.0),
    ]
}

#[test]
fn an_export_has_what_was_on_as_it_started_though_its_undone_at_once() {
    for (what, change, level) in changes() {
        let mut desk = Desk::new();
        desk.begin();
        desk.ask(change).expect(what);
        desk.export();
        desk.discard();
        is(desk.exported(), level, what);
        desk.export();
        is(desk.exported(), LEVEL, "taken back");
        let songs = desk.report(|_| false).songs;
        assert!(
            songs[0].revision.is_some() && songs[0].edited_since,
            "a window's edits are no step: {songs:?}"
        );
    }
}

#[test]
fn an_export_has_what_was_on_as_it_started_though_its_undone_while_it_renders() {
    for (what, change, level) in changes() {
        let mut desk = Desk::new();
        desk.begin();
        desk.ask(change).expect(what);
        desk.export();
        desk.report(|report| report.rendered_s > 0.0);
        desk.discard();
        is(desk.exported(), level, what);
    }
}

/// No step open: made and sent, and the engine hasn't read it yet.
#[test]
fn an_export_has_an_edit_still_on_its_way() {
    for (what, change, level) in changes() {
        let mut desk = Desk::new();
        desk.ask(change).expect(what);
        desk.export();
        desk.ask(Action::History(project::HistoryAction::Undo)).expect("undone");
        is(desk.exported(), level, what);
        desk.room.pump();
        assert_eq!(project::Project::state(&*desk.room.engine.project), desk.studio.borrow().state());
    }
}
