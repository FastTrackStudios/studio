extern crate std;
use std::vec::Vec;

use routing::{RoutingAction, Send, SendId};
use track::Track;

use super::{MixerAction::*, *};

fn t(n: u64) -> TrackId {
    TrackId(n)
}

/// Drums (1) holds kick (2) and snare (3); bass (4) on its own; a mix
/// bus (5) the bass sends to, with the bass's parent send off.
fn tracks() -> Tracks {
    let in_drums = |n| Track {
        parent: Some(t(1)),
        ..Track::new(t(n), "t")
    };
    Tracks::from_tracks([Track::new(t(1), "Drums"), in_drums(2), in_drums(3), Track::new(t(4), "Bass"), Track::new(t(5), "Bus")])
}

fn routing() -> Routing {
    let routing = Routing::from_parts([Send::to_track(SendId(1), t(4), t(5))], [t(4)], &tracks());
    assert_eq!(routing.sends().len(), 1);
    routing
}

fn apply(mixer: &Mixer, action: MixerAction) -> Result<Mixer, MixerError> {
    mixer.apply(&tracks(), &action)
}

fn after(action: MixerAction) -> Mixer {
    apply(&Mixer::default(), action).expect("allowed")
}

#[test]
fn a_track_with_no_strip_has_the_default() {
    assert_eq!(Mixer::default().strip(t(2)), Strip::default());
    assert_eq!(Mixer::default().mix(&tracks(), &routing(), t(2)), Mix::UNITY);
    assert_eq!(Mixer::default().mix(&tracks(), &routing(), t(9)), Mix::SILENT, "no such track");
}

/// The plan's pan-law check: a mono source hard left, centred and hard
/// right gives the gains of the law (stereo balance, 0 dB at the centre).
#[test]
fn the_pan_law_is_a_zero_db_balance() {
    assert_eq!(balance(-1.0), (1.0, 0.0));
    assert_eq!(balance(0.0), (1.0, 1.0));
    assert_eq!(balance(1.0), (0.0, 1.0));
    assert_eq!(balance(0.5), (0.5, 1.0));
    assert_eq!(balance(f64::NAN), (1.0, 1.0));
    assert_eq!(Mix::of(0.5, -0.5), Mix { left: 0.5, right: 0.25 });
}

#[test]
fn set_volume_and_pan_on_a_track_or_the_master() {
    let louder = after(SetVolume { id: t(2).into(), gain: 2.0 });
    assert_eq!(louder.strip(t(2)).gain, 2.0);
    assert_eq!(louder.mix(&tracks(), &routing(), t(2)), Mix { left: 2.0, right: 2.0 });
    let master = after(SetVolume {
        id: StripId::MASTER,
        gain: 0.5,
    });
    assert_eq!(master.master_mix(), Mix { left: 0.5, right: 0.5 });
    let panned = after(SetPan { id: t(3).into(), pan: 1.0 });
    assert_eq!(panned.mix(&tracks(), &routing(), t(3)), Mix { left: 0.0, right: 1.0 });
    let master_pan = after(SetPan {
        id: StripId::MASTER,
        pan: -1.0,
    });
    assert_eq!(master_pan.master_mix(), Mix { left: 1.0, right: 0.0 });
}

#[test]
fn volume_and_pan_are_refused_out_of_range_or_for_a_missing_track() {
    let mixer = Mixer::default();
    assert_eq!(apply(&mixer, SetVolume { id: t(2).into(), gain: 4.5 }), Err(MixerError::GainOutOfRange { gain: 4.5 }));
    assert_eq!(apply(&mixer, SetVolume { id: t(9).into(), gain: 1.0 }), Err(MixerError::NoSuchTrack { id: t(9) }));
    assert_eq!(apply(&mixer, SetPan { id: t(2).into(), pan: -1.5 }), Err(MixerError::PanOutOfRange { pan: -1.5 }));
    assert_eq!(apply(&mixer, SetPan { id: t(9).into(), pan: 0.0 }), Err(MixerError::NoSuchTrack { id: t(9) }));
}

#[test]
fn mute_silences_a_strip() {
    let muted = after(SetMute { id: t(2).into(), muted: true });
    assert_eq!(muted.mix(&tracks(), &routing(), t(2)), Mix::SILENT);
    assert_eq!(muted.mix(&tracks(), &routing(), t(3)), Mix::UNITY);
    assert_eq!(
        after(SetMute {
            id: StripId::MASTER,
            muted: true
        })
        .master_mix(),
        Mix::SILENT
    );
    assert_eq!(
        apply(&Mixer::default(), SetMute { id: t(9).into(), muted: true }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn polarity_turns_the_mix_over() {
    let flipped = after(SetPolarity { id: t(2).into(), inverted: true });
    assert!(flipped.strip(t(2)).inverted);
    assert_eq!(flipped.mix(&tracks(), &routing(), t(2)), Mix { left: -1.0, right: -1.0 });
    assert_eq!(
        apply(&Mixer::default(), SetPolarity { id: t(9).into(), inverted: true }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn solo_plays_whats_soloed_and_its_way_to_the_master() {
    let soloed = after(SetSolo { id: t(2), soloed: true });
    let (tracks, routing) = (tracks(), routing());
    let pass = |n| soloed.pass(&tracks, &routing, t(n));
    assert_eq!([pass(1), pass(2), pass(3), pass(4), pass(5)], [Pass::On, Pass::On, Pass::Off, Pass::Off, Pass::Off]);
    assert_eq!(soloed.mix(&tracks, &routing, t(3)), Mix::SILENT);
    assert_eq!(soloed.mix(&tracks, &routing, t(1)), Mix::UNITY, "the folder carries it");
    assert_eq!(apply(&Mixer::default(), SetSolo { id: t(9), soloed: true }), Err(MixerError::NoSuchTrack { id: t(9) }));
}

#[test]
fn a_soloed_bus_hears_what_sends_to_it() {
    let soloed = after(SetSolo { id: t(5), soloed: true });
    let (tracks, routing) = (tracks(), routing());
    assert_eq!(soloed.pass(&tracks, &routing, t(4)), Pass::Feed);
    assert_eq!(soloed.mix(&tracks, &routing, t(4)), Mix::UNITY, "its fader feeds the send");
    let muted_send = routing.apply(&tracks, &RoutingAction::SetSendMute { id: SendId(1), muted: true }).unwrap();
    assert_eq!(soloed.pass(&tracks, &muted_send, t(4)), Pass::Off, "a muted send is no route");
}

#[test]
fn a_soloed_track_with_no_way_out_is_listened_to() {
    let lonely = after(SetSolo { id: t(4), soloed: true });
    let tracks = tracks();
    let nowhere = Routing::from_parts([], [t(4)], &tracks);
    assert_eq!(lonely.pass(&tracks, &nowhere, t(4)), Pass::Monitor);
    assert_eq!(lonely.pass(&tracks, &routing(), t(4)), Pass::On, "its send is its way out");
}

#[test]
fn solo_only_and_clear_solo() {
    let two = apply(&after(SetSolo { id: t(2), soloed: true }), SetSolo { id: t(3), soloed: true }).unwrap();
    let only = apply(&two, SoloOnly { id: t(4) }).unwrap();
    let soloed: Vec<TrackId> = only.strips().filter(|(_, strip)| strip.soloed).map(|(track, _)| track).collect();
    assert_eq!(soloed, [t(4)]);
    assert_eq!(apply(&two, SoloOnly { id: t(9) }), Err(MixerError::NoSuchTrack { id: t(9) }));
    let cleared = apply(&two, ClearSolo).unwrap();
    assert!(!cleared.soloing());
    assert_eq!(cleared, Mixer::default(), "a strip back to the default isn't stored");
}

#[test]
fn mute_all_and_unmute_all() {
    let all = after(MuteAll { muted: true });
    assert!(tracks().all().iter().all(|track| all.strip(track.id).muted));
    assert!(!all.master.muted, "not the master");
    assert_eq!(apply(&all, MuteAll { muted: false }).unwrap(), Mixer::default());
}

#[test]
fn record_arm_monitoring_and_input() {
    assert!(after(SetRecordArm { id: t(2), armed: true }).strip(t(2)).armed);
    let auto = after(SetMonitoring {
        id: t(2),
        monitoring: Monitoring::Auto,
    });
    assert_eq!(auto.strip(t(2)).monitoring, Monitoring::Auto);
    let input = Some(Input::Audio { channel: 3 });
    assert_eq!(after(SetInput { id: t(2), input }).strip(t(2)).input, input);
    let mixer = Mixer::default();
    assert_eq!(apply(&mixer, SetRecordArm { id: t(9), armed: true }), Err(MixerError::NoSuchTrack { id: t(9) }));
    assert_eq!(
        apply(
            &mixer,
            SetMonitoring {
                id: t(9),
                monitoring: Monitoring::On
            }
        ),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
    assert_eq!(apply(&mixer, SetInput { id: t(9), input: None }), Err(MixerError::NoSuchTrack { id: t(9) }));
    let bad = Input::Midi {
        device: None,
        channel: Some(0),
    };
    assert_eq!(apply(&mixer, SetInput { id: t(2), input: Some(bad) }), Err(MixerError::BadInput { input: bad }));
}

#[test]
fn from_parts_drops_and_tidies() {
    let wild = Strip {
        gain: 9.0,
        pan: f64::NAN,
        armed: true,
        ..Strip::default()
    };
    let mixer = Mixer::from_parts(wild, [(t(2), wild), (t(9), wild)], &tracks());
    assert_eq!((mixer.master.gain, mixer.master.pan, mixer.master.armed), (MAX_GAIN, 0.0, false));
    assert_eq!(mixer.strips().count(), 1);
    assert!(mixer.strip(t(2)).armed);
    assert_eq!(mixer.without_track(t(2)).strips().count(), 0);
}

#[test]
fn a_meter_holds_and_falls() {
    let hit = Levels::default().after_block(0.8, 0.5);
    assert_eq!((hit.peak_left, hit.hold_left, hit.hold_right), (0.8, 0.8, 0.5));
    let quiet = hit.after_block(0.1, 0.0);
    assert_eq!((quiet.peak_left, quiet.hold_left), (0.1, 0.8 * HOLD_DECAY));
    assert!(!quiet.clipped() && Levels::default().after_block(1.2, 0.0).clipped());
}

#[test]
fn json_keeps_step_twos_words() {
    let action: MixerAction = serde_json::from_str(r#"{"action": "set_volume", "id": 3, "gain": 0.5}"#).unwrap();
    assert_eq!(action, SetVolume { id: t(3).into(), gain: 0.5 });
    let master: MixerAction = serde_json::from_str(r#"{"action": "set_mute", "id": "master", "muted": true}"#).unwrap();
    assert_eq!(
        master,
        SetMute {
            id: StripId::MASTER,
            muted: true
        }
    );
    let mixer = after(SetPan { id: t(2).into(), pan: 0.25 });
    assert_eq!(serde_json::from_str::<Mixer>(&serde_json::to_string(&mixer).unwrap()).unwrap(), mixer);
}
