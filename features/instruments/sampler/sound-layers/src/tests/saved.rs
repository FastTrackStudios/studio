use alloc::{string::String, vec};

use note_range::{Span, Strength};

use super::{CRACK, SNARE, done, kit, pack};
use crate::{Action, FORMAT, Instrument, LayerChange, LayerSettings, LayersError, Length, MicRoute, OnHits, PartChange, Saved};

/// A kit with something set everywhere.
fn set_up() -> Instrument {
    let settings = LayerSettings {
        level_db: -0.1,
        shift_ms: -39.0 / 48.0,
        length: Some(Length {
            full_ms: 80.0,
            fade_ms: 100.0 / 3.0,
        }),
        low_cut_hz: Some(123.4),
        strengths: Span {
            low: 1,
            full_low: 30,
            full_high: 100,
            high: 127,
        },
        inverted: true,
        ..LayerSettings::default()
    };
    let route = MicRoute {
        mic: "Under".into(),
        level_db: -12.0,
        on: false,
        output: 3,
    };
    let mut source = pack("crack");
    source.articulation = Some("Hit".into());
    [
        Action::SwapSource { layer: CRACK, source },
        Action::SetLayer {
            layer: CRACK,
            change: LayerChange::All(settings),
        },
        Action::SetLayer {
            layer: CRACK,
            change: LayerChange::Hits(OnHits::Only(vec!["Rim".into()])),
        },
        Action::SetPart {
            part: SNARE,
            change: PartChange::Mic(route),
        },
    ]
    .iter()
    .fold(kit(), |instrument, action| done(&instrument, action))
}

fn written(instrument: Instrument) -> String {
    serde_json::to_string(&Saved::new(instrument)).expect("plain values")
}

#[test]
fn what_is_saved_is_what_is_opened_to_the_last_bit() {
    let saved: Saved = serde_json::from_str(&written(set_up())).expect("what was written");
    assert_eq!(saved.open(), Ok(set_up()));
}

/// A file as version 1 wrote it, in full: it has to open the same for good.
#[test]
fn a_file_of_the_first_format_still_opens() {
    let text = r#"{"format":1,"instrument":{"name":"Kit","parts":[{"id":0,"name":"Snare",
        "hits":[{"name":"Head","low_key":38,"high_key":38}],
        "layers":[{"id":1,"source":{"pack":"shell"},"settings":{"level_db":-3.0}}]}],"next_id":2}}"#;
    let kit = serde_json::from_str::<Saved>(text)
        .expect("the first format")
        .open()
        .expect("a whole kit");
    let layer = &kit.parts[0].layers[0];
    assert_eq!(
        layer.settings,
        LayerSettings {
            level_db: -3.0,
            ..LayerSettings::default()
        }
    );
    assert_eq!((&layer.hits, kit.parts[0].strength), (&OnHits::Every, Strength::default()));
}

#[test]
fn a_newer_file_is_refused_and_so_is_a_broken_one() {
    let newer = written(kit()).replace("\"format\":1", "\"format\":2");
    let saved: Saved = serde_json::from_str(&newer).expect("its fields are known");
    assert_eq!(saved.open(), Err(LayersError::Newer { format: 2, newest: FORMAT }));
    let broken = written(kit()).replace("\"pan\":0.0", "\"pan\":9.0");
    let saved: Saved = serde_json::from_str(&broken).expect("numbers");
    assert!(matches!(saved.open(), Err(LayersError::OutOfRange { .. })));
}

#[test]
fn an_action_is_the_same_value_on_every_way_in() {
    let action = Action::SetLayer {
        layer: CRACK,
        change: LayerChange::ShiftMs(-0.8125),
    };
    let text = serde_json::to_string(&action).expect("plain values");
    assert_eq!(text, r#"{"action":"set_layer","layer":2,"change":{"shift_ms":-0.8125}}"#);
    assert_eq!(serde_json::from_str::<Action>(&text).expect("what was written"), action);
}
