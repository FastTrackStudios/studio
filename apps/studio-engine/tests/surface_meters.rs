//! A Mackie Control surface's meters, fed from the engine's strip meters:
//! a playing track's peak lights its strip's meter (12 bars over 60 dB, as
//! the surface host counts them), no more often than the host's meter
//! frames, and a level that didn't rise sends nothing (the desk lets its
//! bars fall by themselves).

use item::{ItemAction, ItemId};
use mackie_control::mcu;
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::Project as _;
use serde_json::json;
use studio_engine::{Config, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

#[test]
fn a_playing_tracks_peak_lights_its_strips_meter() {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens");
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(0), Note::new(0, TRIGGER_LENGTH, click::BEAT, 127));
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 2.0);
    MidiRole::Click.write_into(&mut item.data);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Click"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
    let desk = serde_json::to_value(surface_host::mackie_control_profile("desk", None, None)).unwrap();
    let body: action_call::Value = serde_json::from_value(json!({"action": "control_surface.add_surface", "surface": desk})).unwrap();
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).unwrap(),
        })
        .unwrap();
    assert!(engine.surface_meters("desk", 0).is_empty(), "silent: nothing lit");

    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    engine.render_wav(512).unwrap();
    let levels = engine.levels().track(TrackId(1)).expect("track 1's meter");
    let peak = f64::from(levels.peak_left.max(levels.peak_right));
    assert!(peak > 0.0, "the click played");
    let bars = ((20.0 * peak.log10() + 60.0) / 5.0).clamp(0.0, 12.0) as u8;
    assert_eq!(
        engine.surface_meters("desk", 200_000),
        [mcu::encode_meter(0, bars).to_vec()],
        "strip 1 is track 1"
    );
    assert!(
        engine.surface_meters("desk", 250_000).is_empty(),
        "not before the host's next meter frame"
    );
    assert!(
        engine.surface_meters("desk", 400_000).is_empty(),
        "the same level again: the desk lets it fall itself"
    );
}
