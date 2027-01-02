//! An effect keyed by its slot, and the keys that do nothing. What the
//! insert's list does with the same rule: `mixer-view-model`'s tests.

use effect_settings::SettingRefused;
use signal::ChainAction;
use track::Track;

use super::*;

const KICK: TrackId = TrackId(1);
const SNARE: TrackId = TrackId(2);
const BASS: TrackId = TrackId(3);
const EFFECT: u64 = 7;

/// A kick, a snare, and a bass through `effect`.
fn song(effect: &str) -> ProjectState {
    let tracks = [Track::new(KICK, "Kick"), Track::new(SNARE, "Snare"), Track::new(BASS, "Bass")];
    with(&ProjectState::from_parts(tracks, []), Owner::Track(BASS), EFFECT, effect)
}

fn with(song: &ProjectState, owner: Owner, slot: u64, effect: &str) -> ProjectState {
    let layer = song
        .effects
        .chain(owner)
        .and_then(|chain| chain.lanes.first())
        .map_or("Main".to_owned(), |layer| layer.name.clone());
    let block = Block::signal(slot.to_string(), effect);
    song.apply(&effects(owner, ChainAction::AddBlock { layer, block, at: None }))
        .expect("added")
}

fn set(song: &ProjectState, changes: &[(&str, f64)]) -> ProjectState {
    let (owner, layer, block) = song.effects.block(EFFECT).expect("there");
    let changes = changes.iter().map(|(id, value)| ((*id).to_owned(), *value)).collect();
    let edit = ChainAction::EditBlock {
        layer: layer.to_owned(),
        block: block.id.clone(),
        changes,
        editor: None,
    };
    song.apply(&effects(owner, edit)).expect("set")
}

fn keyed_by(song: &ProjectState, from: TrackId, band: Option<u32>) -> ProjectState {
    song.apply_all(&key_from(song, EFFECT, from, band).expect("keyed"))
        .expect("allowed")
}

fn says(song: &ProjectState) -> Vec<String> {
    faults(song, Owner::Track(BASS)).iter().map(ToString::to_string).collect()
}

fn on(song: &ProjectState) -> Vec<String> {
    let block = song.effects.block(EFFECT).expect("there").2;
    block
        .key_switches()
        .into_iter()
        .filter(|switch| switch.is_on(block))
        .map(|switch| switch.name)
        .collect()
}

#[test]
fn an_effect_is_keyed_and_let_go_by_its_slot() {
    for effect in ["gate", "comp", "de-esser"] {
        let song = song(effect);
        let keyed = keyed_by(&song, KICK, None);
        let sends = keyed.routing.sends();
        assert_eq!((sends.len(), sends[0].from, sends[0].tap), (1, KICK, Tap::PreFader), "{effect}");
        assert_eq!(keyed.effects.block(EFFECT).unwrap().2.key.as_deref(), Some("sidechain:3-4"));
        assert!(says(&keyed).is_empty(), "{effect}: {:?}", says(&keyed));
        assert!(
            key_from(&keyed, EFFECT, KICK, None).unwrap().is_empty(),
            "{effect}: keyed from there already"
        );
        let free = keyed.apply_all(&let_go(&keyed, EFFECT, None).unwrap()).unwrap();
        assert!(free.routing.sends().is_empty() && on(&free).is_empty(), "{effect}");
        assert_eq!(free.effects, song.effects, "{effect}: as it was");
    }
}

#[test]
fn another_track_takes_the_firsts_place() {
    let snare = keyed_by(&keyed_by(&song("gate"), KICK, None), SNARE, None);
    let from: Vec<TrackId> = snare.routing.sends().iter().map(|send| send.from).collect();
    assert_eq!(from, [SNARE]);
}

#[test]
fn one_band_of_an_eq_is_keyed_and_the_rest_listen_to_themselves() {
    let song = set(&song("eq"), &[("on_3", 1.0), ("dynrange_3", -4.0)]);
    let keyed = keyed_by(&song, KICK, Some(3));
    assert_eq!(on(&keyed), ["dynkey_3"]);
    assert!(says(&keyed).is_empty());
    // The same track for another band: the send there is serves both.
    let two = keyed_by(&set(&keyed, &[("on_5", 1.0), ("dynrange_5", -4.0)]), KICK, Some(5));
    assert_eq!(
        (two.routing.sends().len(), on(&two)),
        (1, vec!["dynkey_3".to_owned(), "dynkey_5".to_owned()])
    );
    // Another track would take band 3's key with it.
    let elsewhere = key_from(&keyed, EFFECT, SNARE, Some(5)).unwrap_err();
    assert!(
        matches!(&elsewhere, SettingRefused::KeyedElsewhere { bands, from, .. } if *bands == [3] && *from == [KICK.0]),
        "{elsewhere}"
    );
    // One let go, the other keeps the key; both, nothing is left.
    let one = two.apply_all(&let_go(&two, EFFECT, Some(5)).unwrap()).unwrap();
    assert_eq!((one.routing.sends().len(), on(&one)), (1, vec!["dynkey_3".to_owned()]));
    let none = one.apply_all(&let_go(&one, EFFECT, Some(3)).unwrap()).unwrap();
    assert!(none.routing.sends().is_empty() && on(&none).is_empty());
}

#[test]
fn what_cant_be_keyed_says_why() {
    let gate = song("gate");
    assert_eq!(key_from(&gate, 99, KICK, None), Err(SettingRefused::NoSuchEffect { slot: 99 }));
    assert_eq!(
        key_from(&gate, EFFECT, TrackId(9), None),
        Err(SettingRefused::NoSuchTrack { track: 9 })
    );
    assert!(matches!(
        key_from(&gate, EFFECT, KICK, Some(1)),
        Err(SettingRefused::NoSuchBand { bands: 0, .. })
    ));
    assert!(matches!(
        key_from(&song("eq"), EFFECT, KICK, Some(25)),
        Err(SettingRefused::NoSuchBand { bands: 24, .. })
    ));
    assert!(matches!(
        key_from(&song("reverb"), EFFECT, KICK, None),
        Err(SettingRefused::TakesNoKey { .. })
    ));
    let master = with(&gate, Owner::Master, 8, "gate");
    assert!(matches!(key_from(&master, 8, KICK, None), Err(SettingRefused::NotOnATrack { .. })));
    // From itself: the routing's own rule.
    assert!(gate.apply_all(&key_from(&gate, EFFECT, BASS, None).unwrap()).is_err());
}

#[test]
fn a_key_nothing_feeds_is_said() {
    let gate = set(&song("gate"), &[("key", 1.0)]);
    assert_eq!(says(&gate), ["listens to a key from another track, and nothing is sent to it"]);
    let bands = [
        ("on_2", 1.0),
        ("dynrange_2", 3.0),
        ("dynkey_2", 1.0),
        ("on_4", 1.0),
        ("dynrange_4", -3.0),
        ("dynkey_4", 1.0),
    ];
    assert_eq!(
        says(&set(&song("eq"), &bands)),
        ["bands 2, 4 listen to a key from another track, and nothing is sent to it"]
    );
    let muted = keyed_by(&song("gate"), KICK, None);
    let id = muted.routing.sends()[0].id;
    let muted = muted.apply(&RoutingAction::SetSendMute { id, muted: true }.into()).unwrap();
    assert_eq!(
        says(&muted),
        ["listens to a key from another track, and the send from Kick is muted"]
    );
    // The master can't be sent one.
    let master = with(&song("gate"), Owner::Master, 8, "gate");
    let listen = ChainAction::SetBlockParameter {
        layer: "Main".into(),
        block: "8".into(),
        parameter: "key".into(),
        value: 1.0,
    };
    let master = master.apply(&effects(Owner::Master, listen)).unwrap();
    assert_eq!(faults(&master, Owner::Master).len(), 1);
}

#[test]
fn a_key_nothing_listens_to_is_said() {
    let deaf = set(&keyed_by(&song("comp"), KICK, None), &[("scsrc", 0.0)]);
    let deaf = (1..=6).fold(deaf, |song, band| set(&song, &[(&format!("mb_scsrc_{band}"), 0.0)]));
    assert_eq!(says(&deaf), ["is sent a key from Kick, and isn't set to listen to it"]);
    let still = keyed_by(&set(&song("eq"), &[("on_3", 1.0)]), KICK, Some(3));
    assert_eq!(
        says(&still),
        ["is keyed from Kick, but band 3 that listens is off or has no dynamic range, so the key moves nothing"]
    );
    // The saturator's key is for its modulation.
    let saturation = keyed_by(&song("saturation"), KICK, None);
    assert_eq!(says(&saturation), ["is sent a key from Kick, and isn't set to listen to it"]);
    let follows = [("mod_kind_1", 2.0), ("mod_mode_1", 8.0), ("mod_src_1", 0.0), ("mod_depth_1", 0.5)];
    assert!(says(&set(&saturation, &follows)).is_empty());
}

#[test]
fn what_isnt_sure_or_does_no_harm_is_left_unsaid() {
    assert!(says(&song("gate")).is_empty(), "not keyed");
    let listening = set(&song("gate"), &[("key", 1.0)]);
    let off = ChainAction::BypassBlock {
        layer: "Main".into(),
        block: EFFECT.to_string(),
        bypass: true,
    };
    assert!(says(&listening.apply(&effects(Owner::Track(BASS), off)).unwrap()).is_empty(), "off");
    // A band that moves nothing hears nothing in vain.
    assert!(says(&set(&song("eq"), &[("dynkey_2", 1.0)])).is_empty());
    // A hosted plug-in keeps its switch to itself.
    let kind = signal::BlockKind::Plugin(signal::PluginRef {
        format: signal::PluginFormat::Clap,
        id: "a.comp".into(),
        name: "Comp".into(),
        version: None,
    });
    let hosted = Block::new("8", kind);
    let add = ChainAction::AddBlock {
        layer: "Main".into(),
        block: hosted.key("sidechain:3-4"),
        at: None,
    };
    assert!(says(&song("eq").apply(&effects(Owner::Track(BASS), add)).unwrap()).is_empty());
}

#[test]
fn the_edit_that_leaves_a_key_unfed_is_told() {
    let keyed = keyed_by(&song("gate"), KICK, None);
    let id = keyed.routing.sends()[0].id;
    let told = |actions: &[ProjectAction]| caused(&keyed, actions).iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(told(&[RoutingAction::RemoveSend { id }.into()]).len(), 1);
    assert_eq!(told(&[RoutingAction::SetSendMute { id, muted: true }.into()]).len(), 1);
    assert!(told(&[RoutingAction::SetSendLevel { id, gain: 0.5 }.into()]).is_empty());
    // One that was so before isn't this edit's.
    let unfed = set(&song("gate"), &[("key", 1.0)]);
    let add = RoutingAction::AddSend {
        send: Send::new(
            unfed.next_send(),
            KICK,
            Destination::Track {
                track: SNARE,
                channels: ASIDE,
            },
        ),
    };
    assert!(caused(&unfed, &[add.into()]).is_empty());
}
