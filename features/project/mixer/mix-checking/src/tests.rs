//! Each thing that's found, and beside it what looks like it and is meant.

use audio_item::AudioItem;
use automation::{Automation, AutomationAction, Envelope, EnvelopeId, Mode, ModeOwner, Target};
use curve::Point as At;
use effect_chains::EffectsAction;
use item::ItemId;
use mixer::MixerAction;
use render::{Point, Span, Tap};
use routing::{Channels, Destination, RoutingAction, Send, SendId};
use script_state::ScriptStateAction;
use signal::ChainAction;
use track::Track;

use super::*;

const DRUMS: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const SNARE: TrackId = TrackId(3);
const ROOM: TrackId = TrackId(4);

/// A Drums folder with a kick, a snare and a room, each playing its own file.
fn song() -> ProjectState {
    let inside = |id, name: &str| Track {
        parent: Some(DRUMS),
        ..Track::new(id, name)
    };
    let tracks = [
        Track::new(DRUMS, "Drums"),
        inside(KICK, "Kick"),
        inside(SNARE, "Snare"),
        inside(ROOM, "Room"),
    ];
    let items = [KICK, SNARE, ROOM].map(|id| plays(id.0, id, &format!("Media/{}.wav", id.0)));
    ProjectState::from_parts(tracks, items)
}

fn plays(id: u64, track: TrackId, file: &str) -> item::Item {
    AudioItem::new(file).item(ItemId(id), track, 0.0, 10.0)
}

fn with(song: &ProjectState, actions: impl IntoIterator<Item = ProjectAction>) -> ProjectState {
    song.apply_all(&actions.into_iter().collect::<Vec<_>>()).expect("allowed")
}

fn effect(song: &ProjectState, track: TrackId, block: Block) -> ProjectState {
    on(song, Owner::Track(track), block)
}

fn on(song: &ProjectState, owner: Owner, block: Block) -> ProjectState {
    let there = song
        .effects
        .chain(owner)
        .and_then(|chain| chain.lanes.first())
        .map(|layer| layer.name.clone());
    let layer = there.unwrap_or_else(|| signal::MAIN.into());
    let action = ChainAction::AddBlock { layer, block, at: None };
    with(song, [EffectsAction { owner, action }.into()])
}

/// What an EQ and a gain of ours hold, as the engine tells it.
fn settings(block: &Block) -> Option<Vec<(parameters::Parameter, f64)>> {
    let all = match block.kind.processor().id.as_str() {
        "eq" => eq::parameters(),
        "gain" => vec![parameters::Parameter::new(
            "gain",
            "Gain",
            parameters::Unit::Decibels,
            -60.0,
            24.0,
            0.0,
        )],
        _ => return None,
    };
    let held = |at: usize| block.held(&all, at).unwrap_or(all[at].default);
    Some((0..all.len()).map(|at| (all[at].clone(), held(at))).collect())
}

fn found(song: &ProjectState) -> Vec<Finding> {
    Report::of(song, check(song, &settings, &Kits::new()), &BTreeSet::new(), false, false).findings
}

/// What's said of `song`, and nothing else.
fn says(song: &ProjectState) -> Vec<String> {
    found(song).into_iter().map(|one| one.what).collect()
}

fn mute(id: TrackId) -> ProjectAction {
    MixerAction::SetMute {
        id: id.into(),
        muted: true,
    }
    .into()
}

fn send(id: u64, from: TrackId, to: TrackId) -> Send {
    Send::new(
        SendId(id),
        from,
        Destination::Track {
            track: to,
            channels: Channels::STEREO,
        },
    )
}

fn sent(send: Send) -> ProjectAction {
    RoutingAction::AddSend { send }.into()
}

fn rides(song: &ProjectState, target: Target, values: &[f64]) -> ProjectState {
    let mut envelope = Envelope::new(EnvelopeId(song.automation.envelopes().len() as u64 + 1), target);
    envelope.points = values.iter().enumerate().map(|(n, value)| At::new(n as f64, *value)).collect();
    let automation: Automation = song.automation.apply(&AutomationAction::AddEnvelope { envelope }).expect("allowed");
    ProjectState {
        automation,
        ..song.clone()
    }
}

#[test]
fn a_mix_with_nothing_wrong_says_nothing() {
    assert_eq!(says(&song()), Vec::<String>::new());
}

#[test]
fn audio_that_isnt_heard_says_what_stops_it() {
    let muted = with(&song(), [mute(KICK)]);
    let one = &found(&muted)[0];
    assert_eq!(
        (one.kind, one.what.as_str(), one.tracks.as_slice()),
        (Kind::NotHeard, "Kick isn't heard: it is muted. Is that meant?", &[KICK][..])
    );
    let fix = one.fix.as_ref().expect("one press");
    assert_eq!(fix.does, "Unmute Kick");
    assert_eq!(fix.actions[0]["action"], "mixer.set_mute");
    assert_eq!(muted, with(&song(), [mute(KICK)]), "nothing was changed");

    let down = with(
        &song(),
        [MixerAction::SetVolume {
            id: SNARE.into(),
            gain: 0.0,
        }
        .into()],
    );
    assert_eq!(
        says(&down),
        ["Snare isn't heard: it has its fader all the way down. Is that meant?"]
    );
    assert!(found(&down)[0].fix.is_none(), "how loud it should be nobody here knows");

    let cut = with(&song(), [RoutingAction::SetParentSend { track: ROOM, on: false }.into()]);
    assert!(says(&cut)[0].starts_with("Room isn't heard: it has no way out"), "{:?}", says(&cut));

    let held = rides(&song(), Target::Mute(KICK), &[1.0, 1.0]);
    assert_eq!(
        says(&held),
        ["Kick isn't heard: it is muted by its automation from start to end. Is that meant?"]
    );
    // One that opens somewhere is an arrangement, not a fault.
    assert_eq!(says(&rides(&song(), Target::Mute(KICK), &[1.0, 0.0])), Vec::<String>::new());
}

#[test]
fn a_muted_folder_is_one_line_for_all_in_it() {
    let all = says(&with(&song(), [mute(DRUMS)]));
    assert_eq!(all, ["3 tracks aren't heard, as Drums is muted: Kick, Snare, Room. Is that meant?"]);
}

#[test]
fn a_trigger_in_the_mix_is_said_and_a_kicks_click_isnt() {
    let named = |name: &str| {
        let mut tracks: Vec<Track> = song().tracks.all().to_vec();
        tracks.push(Track::new(TrackId(9), name));
        let items = song()
            .items
            .all()
            .iter()
            .cloned()
            .chain([plays(9, TrackId(9), "Media/9.wav")])
            .collect::<Vec<_>>();
        ProjectState::from_parts(tracks, items)
    };
    let trigger = named("Kick Trig");
    let one = &found(&trigger)[0];
    assert_eq!((one.kind, one.what.as_str()), (Kind::NotForTheMix, "Kick Trig reaches the master"));
    assert_eq!(one.fix.as_ref().expect("one press").actions[0]["action"], "routing.set_parent_send");
    // Cut off, or muted, it does what it's for.
    let cut = RoutingAction::SetParentSend {
        track: TrackId(9),
        on: false,
    };
    assert_eq!(says(&with(&trigger, [cut.into()])), Vec::<String>::new());
    assert_eq!(says(&with(&trigger, [mute(TrackId(9))])), Vec::<String>::new());
    assert_eq!(says(&named("Click")).len(), 1);
    for meant in ["Kick Click", "Rescue", "Guidelines"] {
        assert_eq!(says(&named(meant)), Vec::<String>::new(), "{meant}");
    }
}

#[test]
fn the_same_sound_by_two_ways_is_said() {
    // Sent to the folder it's already in.
    let again = with(&song(), [sent(send(1, KICK, DRUMS))]);
    assert_eq!(
        says(&again),
        ["Kick arrives twice: through its own output, and through its send to Drums"]
    );
    // A parallel bus with a compressor on it is another sound.
    let mut tracks: Vec<Track> = song().tracks.all().to_vec();
    tracks.push(Track::new(TrackId(9), "Crush"));
    let bus = ProjectState::from_parts(tracks, song().items.all().to_vec());
    let plain = with(&bus, [sent(send(1, KICK, TrackId(9)))]);
    assert_eq!(found(&plain)[0].kind, Kind::Doubled);
    assert_eq!(says(&effect(&plain, TrackId(9), Block::signal("50", "comp"))), Vec::<String>::new());
    // One output of an instrument on two tracks.
    let output = |id, to| Send {
        audio: Some(Channels { start: 4, count: 2 }),
        ..send(id, KICK, to)
    };
    let twice = says(&with(&song(), [sent(output(1, SNARE)), sent(output(2, ROOM))]));
    assert_eq!(
        twice,
        ["Kick arrives twice: its outputs 5-6 through Snare, and through its send to Room"]
    );
}

#[test]
fn one_recording_on_two_tracks_is_said_when_nothing_tells_them_apart() {
    let tracks: Vec<Track> = song().tracks.all().to_vec();
    let items = [plays(2, KICK, "Media/a.wav"), plays(3, SNARE, "Media/a.wav")];
    let twins = ProjectState::from_parts(tracks.clone(), items.clone());
    assert_eq!(says(&twins), ["Kick and Snare play the same recording at the same time"]);
    assert_eq!(says(&effect(&twins, SNARE, Block::signal("50", "comp"))), Vec::<String>::new());
    let [first, second] = items;
    let later = item::Item { position: 5.0, ..second };
    assert_eq!(
        says(&ProjectState::from_parts(tracks, [first, later])),
        Vec::<String>::new(),
        "an echo"
    );
}

/// A sampler on the kick's track with one drum, its close mic on output 1
/// into the snare's track and its room on output 2 into the room's.
fn sampled(room_plays: f64, room_arrives: f64, kit: Result<f64, &str>) -> (ProjectState, Kits) {
    let output = |id: u64, n: u32, to, gain| Send {
        audio: Some(Channels { start: 2 * n, count: 2 }),
        gain,
        ..send(id, KICK, to)
    };
    let song = with(
        &effect(&song(), KICK, Block::signal("50", "sampler")),
        [
            RoutingAction::SetParentSend { track: KICK, on: false }.into(),
            sent(output(1, 0, SNARE, 0.5)),
            sent(output(2, 1, ROOM, room_arrives)),
        ],
    );
    let mic = |port: &str, output, plays| Mic {
        port: port.into(),
        output,
        plays,
    };
    let drum = Drum {
        name: "Tom".into(),
        mics: vec![mic("close", 1, 1.0), mic("room", 2, room_plays)],
        kit: kit
            .map(|room| ("Made Up".into(), [("close".into(), 0.8), ("room".into(), room)].into()))
            .map_err(str::to_owned),
    };
    (song, [("50".to_owned(), vec![drum])].into())
}

fn of_kits((song, kits): &(ProjectState, Kits)) -> Vec<String> {
    check(song, &settings, kits).into_iter().map(|one| one.what).collect()
}

#[test]
fn a_drums_mics_are_read_against_the_kit_it_came_from() {
    // The kit has the room 12 dB under the close mic; here they're alike.
    let unity = sampled(1.0, 0.5, Ok(0.2));
    assert_eq!(
        of_kits(&unity),
        ["Tom on Kick isn't balanced as its kit has it: room +12.0 dB. Is that meant?"]
    );
    let found = check(&unity.0, &settings, &unity.1);
    assert_eq!(found[0].tracks, [KICK, ROOM]);
    assert!(found[0].why.contains("Made Up") && found[0].why.contains("close mic"));
    // At the kit's level by the preset, by the send, or near it: fine.
    for right in [
        sampled(0.25, 0.5, Ok(0.2)),
        sampled(1.0, 0.125, Ok(0.2)),
        sampled(1.0, 0.2, Ok(0.2)),
    ] {
        assert_eq!(of_kits(&right), Vec::<String>::new());
    }
    // A mic left out is a choice; one the kit keeps off isn't there by it.
    assert_eq!(of_kits(&sampled(0.0, 0.5, Ok(0.2))), Vec::<String>::new());
    assert!(of_kits(&sampled(1.0, 0.5, Ok(0.0)))[0].contains("room is heard and is off in the kit"));
}

#[test]
fn a_drum_of_an_unknown_kit_is_a_note_and_not_a_finding() {
    let unknown = sampled(1.0, 0.5, Err("2 kits have it, at different levels"));
    assert_eq!(of_kits(&unknown), Vec::<String>::new());
    let notes = notes(&unknown.0, &unknown.1);
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].starts_with("Can't tell which kit") && notes[0].contains("Tom (2 kits have it"),
        "{notes:?}"
    );
}

#[test]
fn what_is_named_as_set_aside_is_a_note_and_not_a_finding() {
    let named = |name: &str| {
        with(
            &song(),
            [
                mute(KICK),
                track::TrackAction::RenameTrack {
                    id: KICK,
                    name: name.into(),
                }
                .into(),
            ],
        )
    };
    for name in ["Kick alt", "Reference", "Kick (old)", "Bass DI"] {
        let song = named(name);
        assert_eq!(says(&song), Vec::<String>::new(), "{name}");
        assert!(notes(&song, &Kits::new())[0].ends_with(name), "{name}");
    }
    assert_eq!(says(&named("Alto")).len(), 1, "only as a word");
    assert!(notes(&song(), &Kits::new()).is_empty());
}

#[test]
fn a_master_chain_put_by_as_a_whole_is_meant() {
    let master = |blocks: &[(&str, bool)]| {
        let add = |(id, bypass): &(&str, bool)| {
            let block = Block {
                bypass: *bypass,
                ..Block::signal(*id, "comp")
            };
            let action = ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block,
                at: None,
            };
            EffectsAction {
                owner: Owner::Master,
                action,
            }
            .into()
        };
        says(&with(&song(), blocks.iter().map(add)))
    };
    assert_eq!(master(&[("50", true), ("51", true)]), Vec::<String>::new());
    assert_eq!(
        master(&[("50", true), ("51", false)]),
        ["The master has 1 bypassed effect: comp. Is it left over?"]
    );
}

#[test]
fn effects_that_do_nothing_are_said() {
    let gain = effect(&song(), KICK, Block::signal("50", "gain"));
    assert_eq!(says(&gain), ["Kick has 1 effect on that changes nothing: gain (0 dB)"]);
    let set = |block: Block, values: &[(&str, f64)]| Block {
        params: values.iter().map(|(id, value)| ((*id).to_owned(), *value)).collect(),
        ..block
    };
    assert_eq!(
        says(&effect(&song(), KICK, set(Block::signal("50", "gain"), &[("gain", 3.0)]))),
        Vec::<String>::new()
    );
    assert_eq!(found(&effect(&song(), KICK, Block::signal("50", "eq")))[0].kind, Kind::IdleEffect);
    for working in [
        &[("gain_1", 2.0)][..],
        &[("dynrange_1", -3.0)],
        &[("on_3", 1.0), ("type_3", 3.0)],
        &[("output_gain", 1.0)],
        &[("phase_invert", 1.0)],
        &[("s2_gain_1", 2.0)],
    ] {
        let eq = effect(&song(), KICK, set(Block::signal("50", "eq"), working));
        assert_eq!(says(&eq), Vec::<String>::new(), "{working:?}");
    }
    // A band that's off does nothing, whatever it's set to.
    let waiting = effect(&song(), KICK, set(Block::signal("50", "eq"), &[("gain_3", 6.0)]));
    assert_eq!(found(&waiting)[0].kind, Kind::IdleEffect);
    let dry = effect(
        &song(),
        KICK,
        Block {
            wet: 0.0,
            ..Block::signal("50", "comp")
        },
    );
    assert!(says(&dry)[0].contains("its mix is at 0 %"));
    // A compressor may or may not work: it isn't guessed at.
    assert_eq!(says(&effect(&song(), KICK, Block::signal("50", "comp"))), Vec::<String>::new());
}

#[test]
fn bypassed_effects_are_one_line_a_track_and_nothing_takes_them_out() {
    let off = |id: &str, kind| Block {
        bypass: true,
        ..Block::signal(id, kind)
    };
    let two = effect(&effect(&song(), KICK, off("50", "eq")), KICK, off("51", "comp"));
    let all = found(&two);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].what, "Kick has 2 bypassed effects: eq, comp. Are they left over?");
    assert!(all[0].fix.is_none());
}

#[test]
fn a_bypassed_effect_in_the_mastering_section_is_said_as_there() {
    let off = Block {
        bypass: true,
        ..Block::signal("50", "eq")
    };
    let put_by = on(&song(), Owner::Mastering, off);
    assert_eq!(found(&put_by), [], "the section put by as a whole");
    let all = found(&on(&put_by, Owner::Mastering, Block::signal("51", "comp")));
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].what, "The mastering section has 1 bypassed effect: eq. Is it left over?");
    assert!(all[0].tracks.is_empty());
}

#[test]
fn a_key_that_does_nothing_is_said() {
    let gate = Block {
        params: [("key".to_owned(), 1.0)].into(),
        ..Block::signal("50", "gate")
    };
    let one = &found(&effect(&song(), KICK, gate))[0];
    assert_eq!((one.kind, one.slot), (Kind::Key, Some(50)));
}

#[test]
fn automation_that_holds_a_control_elsewhere_is_said() {
    let held = rides(&song(), Target::Volume(KICK), &[0.5, 0.5]);
    assert_eq!(says(&held), ["Kick plays at -6.0 dB, and its fader shows +0.0 dB"]);
    assert_eq!(
        says(&rides(&song(), Target::Volume(KICK), &[0.5, 1.0])),
        Vec::<String>::new(),
        "a ride"
    );
    assert_eq!(says(&rides(&song(), Target::Volume(KICK), &[1.0])), Vec::<String>::new());
    // In read the fader shows what's heard.
    let owner = ModeOwner::Track(KICK);
    let read = held
        .automation
        .apply(&AutomationAction::SetTrackMode { owner, mode: Mode::Read })
        .expect("allowed");
    assert_eq!(says(&ProjectState { automation: read, ..held }), Vec::<String>::new());
    let pan = rides(&song(), Target::Pan(KICK), &[-0.3]);
    assert_eq!(says(&pan), ["Kick plays 30 % left, and its pan shows centre"]);
}

#[test]
fn one_marked_as_meant_stays_quiet() {
    let muted = with(&song(), [mute(KICK), mute(SNARE)]);
    let key = found(&muted)[0].key.clone();
    let mark = ScriptStateAction::SetScriptState {
        track: None,
        section: mix_check::INTENDED.into(),
        key,
        value: "intended".into(),
    };
    let marked = with(&muted, [mark.into()]);
    let all = check(&marked, &settings, &Kits::new());
    let report = Report::of(&marked, all.clone(), &BTreeSet::new(), false, false);
    assert_eq!((report.findings.len(), report.intended), (1, 1));
    assert_eq!(Report::of(&marked, all.clone(), &BTreeSet::new(), true, false).findings.len(), 2);
    assert!(
        Report::of(&marked, all, &[ROOM].into(), true, false).findings.is_empty(),
        "only the tracks asked for"
    );
}

#[test]
fn solo_left_on_is_said_first() {
    let solo = with(&song(), [mute(SNARE), MixerAction::SetSolo { id: KICK, soloed: true }.into()]);
    assert_eq!(says(&solo)[0], "Solo is on: Kick");
}

/// What `levels` (RMS, dBFS) at each point comes to.
fn listened(song: &ProjectState, levels: &[(TrackId, Tap, f64)]) -> Vec<Finding> {
    let asked = points(song, &BTreeSet::new());
    let levels = levels.iter().map(|(track, at, rms)| {
        let point = Point {
            track: *track,
            at: at.clone(),
        };
        assert!(asked.contains(&point), "{point:?} isn't asked for");
        (point, *rms)
    });
    heard(song, Span { from: 30.0, to: 50.0 }, &levels.collect())
}

#[test]
fn a_gate_that_never_opens_is_heard() {
    let gated = effect(&song(), KICK, Block::signal("50", "gate"));
    let shut = listened(&gated, &[(KICK, Tap::PreFx, -20.0), (KICK, Tap::PostFx, -120.0)]);
    assert_eq!(shut[0].what, "Kick isn't heard: its gate never opens");
    assert!(shut[0].why.contains("0:30.0 to 0:50.0"), "{}", shut[0].why);
    assert_eq!(listened(&gated, &[(KICK, Tap::PreFx, -20.0), (KICK, Tap::PostFx, -45.0)]), []);
    assert_eq!(
        listened(&gated, &[(KICK, Tap::PreFx, -90.0), (KICK, Tap::PostFx, -120.0)]),
        [],
        "it didn't play there"
    );
}

#[test]
fn microphones_that_cancel_are_heard() {
    let levels = |sum| {
        [(KICK, -20.0), (SNARE, -20.0), (ROOM, -120.0)]
            .map(|(id, rms)| (id, Tap::PostFader, rms))
            .into_iter()
            .chain([(DRUMS, Tap::PreFx, sum)])
            .collect::<Vec<_>>()
    };
    // Two at -20 with nothing in common are -17 together.
    assert_eq!(listened(&song(), &levels(-17.0)), []);
    assert_eq!(listened(&song(), &levels(-14.0)), []);
    let one = &listened(&song(), &levels(-26.0))[0];
    assert_eq!(
        (one.kind, one.what.as_str()),
        (Kind::Cancelling, "Tracks in Drums cancel each other: Kick, Snare")
    );
    assert!(one.why.contains("9.0 dB quieter"), "{}", one.why);
}

#[test]
fn only_whats_inside_the_tracks_asked_for_is_listened_to() {
    let gated = effect(&song(), KICK, Block::signal("50", "gate"));
    assert!(points(&gated, &[SNARE].into()).iter().all(|point| point.track == SNARE));
    assert!(points(&gated, &[DRUMS].into()).iter().any(|point| point.at == Tap::PostFx));
}
