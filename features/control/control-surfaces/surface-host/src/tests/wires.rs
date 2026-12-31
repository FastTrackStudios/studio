//! The surfaces that aren't Mackie Control's: HUI's bytes, OSC's packets and
//! another controller's messages reach the same strips, and are told the
//! same things back. Flip, pickup and learning, on whichever wire.

use action_call::{Call, Value};
use control_surface::{Guard, Shows, Surface, SurfaceAction, Target, Wire};
use mackie_control::{hui, mcu, taper, zones::ZoneSet};
use mixer::MixerAction;
use project::ProjectState;
use track::{Track, TrackId};

use crate::osc::{self, Argument, Message};
use crate::{SurfaceHost, profile, zones::with_zones};

const DESK: &str = "desk";

fn song() -> ProjectState {
    ProjectState::from_parts((1..=20).map(|n| Track::new(TrackId(n), format!("Track {n}"))), [])
}

/// A surface on `wire`, added as a person adds one: its controls are its wire's.
fn host(wire: Wire) -> SurfaceHost {
    let mut host = SurfaceHost::new(|name| name.contains('.'));
    let bare = Surface {
        controls: Vec::new(),
        mappings: Vec::new(),
        ..profile(wire, DESK, None, None)
    };
    host.apply(&SurfaceAction::AddSurface { surface: bare }).expect("added");
    host
}

/// `call` run, as the dispatch does.
fn run(host: &mut SurfaceHost, project: &mut ProjectState, call: &Call) {
    let (contract, action) = call.name.split_once('.').expect("named with its contract");
    let mut body = serde_json::to_value(call.to_value()).unwrap();
    body["action"] = action.into();
    match contract {
        "mixer" => {
            let action: MixerAction = serde_json::from_value(body).expect("an action of the mixer's");
            *project = project.apply(&action.into()).expect("allowed");
        }
        "control_surface" => host.apply(&serde_json::from_value(body).expect("a surface's")).expect("allowed"),
        other => panic!("{other}"),
    }
}

/// `bytes` from the surface, each call they make run.
fn hand(host: &mut SurfaceHost, project: &mut ProjectState, bytes: &[u8]) -> Vec<String> {
    let calls = host.input(DESK, bytes, project);
    for call in &calls {
        run(host, project, call);
    }
    calls.into_iter().map(|call| call.name).collect()
}

fn volume(project: &ProjectState, track: u64) -> f64 {
    project.mixer.strip(TrackId(track)).gain
}

/// A HUI button pressed, and let go.
fn press(host: &mut SurfaceHost, project: &mut ProjectState, button: &str) {
    let hui::Switch { zone, port } = hui::switch(button).expect("a button of it");
    for state in [0x40, 0] {
        hand(host, project, &[0xb0, 0x0f, zone]);
        hand(host, project, &[0xb0, 0x2f, state | port]);
    }
}

fn say(address: &str, value: impl Into<Option<f64>>) -> Vec<u8> {
    osc::encode(&Message {
        address: address.into(),
        arguments: value.into().map(Argument::Number).into_iter().collect(),
    })
}

fn told(sent: &[Vec<u8>], address: &str) -> Option<Argument> {
    let messages = sent.iter().flat_map(|packet| osc::decode(packet));
    let mut at = messages.filter(|message| message.address == address);
    at.next().map(|message| message.arguments[0].clone())
}

/// HUI's fader 1 is on the bank's first track: at the start, eight along,
/// one further by a single channel, and back; never past the last track.
#[test]
fn a_hui_fader_moves_the_track_its_bank_shows() {
    // Its displays have room for four letters.
    let tracks = (1..=20).map(|n| Track::new(TrackId(n), n.to_string()));
    let (mut host, mut project) = (host(Wire::Hui), ProjectState::from_parts(tracks, []));
    let move_first = |host: &mut SurfaceHost, project: &mut ProjectState, pos| {
        for message in hui::encode_fader(0, pos) {
            hand(host, project, &message);
        }
    };
    let bank = |host: &SurfaceHost| host.surfaces().surface(DESK).unwrap().bank;
    for (buttons, first) in [
        (&[][..], 1),
        (&["bank_right"][..], 9),
        (&["channel_right"][..], 10),
        (&["bank_right"][..], 18),
        (&["bank_right"][..], 20),
        (&["bank_right"][..], 20),
        (&["channel_left"][..], 19),
        (&["bank_left", "bank_left", "bank_left", "bank_left"][..], 1),
    ] {
        for button in buttons {
            press(&mut host, &mut project, button);
        }
        assert_eq!(u64::from(bank(&host)) + 1, first, "{buttons:?}");
        let pos = 4_000 + 100 * first as u16;
        move_first(&mut host, &mut project, pos);
        assert_eq!(volume(&project, first), taper::fader_to_volume(pos), "track {first}");
        let sent = host.feedback(DESK, &project);
        if !buttons.is_empty() && first != 20 {
            assert!(sent.contains(&hui::encode_name(0, &first.to_string())), "its name");
        }
    }
    press(&mut host, &mut project, "mute3");
    assert!(project.mixer.strip(TrackId(3)).muted);
    let lit = hui::encode_light(hui::switch("mute3").unwrap(), true);
    assert!(host.feedback(DESK, &project).ends_with(&lit));
}

/// The hand has a HUI fader while it's touched, and the surface is told
/// each second that the host is there.
#[test]
fn a_hui_fader_touched_is_left_alone_and_the_surface_hears_the_host() {
    let (mut host, mut project) = (host(Wire::Hui), song());
    host.feedback(DESK, &project);
    hand(&mut host, &mut project, &[0xb0, 0x0f, 0]);
    hand(&mut host, &mut project, &[0xb0, 0x2f, 0x40]);
    let quieter = MixerAction::SetVolume {
        id: TrackId(1).into(),
        gain: 0.5,
    };
    project = project.apply(&quieter.into()).unwrap();
    assert_eq!(host.feedback(DESK, &project), Vec::<Vec<u8>>::new());
    hand(&mut host, &mut project, &[0xb0, 0x0f, 0]);
    hand(&mut host, &mut project, &[0xb0, 0x2f, 0]);
    assert_eq!(host.feedback(DESK, &project), hui::encode_fader(0, taper::volume_to_fader(0.5)));

    let level = |_| Some(1.0);
    let first = host.meters(DESK, &project, 0, level);
    assert_eq!(
        (first.len(), first[0].clone()),
        (17, hui::PING.to_vec()),
        "both sides of eight meters"
    );
    assert_eq!(host.meters(DESK, &project, 900_000, level), Vec::<Vec<u8>>::new(), "nothing new");
    let quiet = host.meters(DESK, &project, 1_000_000, |_| Some(0.0));
    assert_eq!(
        (quiet.len(), quiet[0].clone()),
        (17, hui::PING.to_vec()),
        "a meter falls as it's told to"
    );
}

/// The network's controls are on the same strips, the bank's, and hear
/// what changes elsewhere.
#[test]
fn osc_addresses_are_the_banks_strips() {
    let (mut host, mut project) = (host(Wire::Osc), song());
    hand(&mut host, &mut project, &say("/strip/2/volume", 0.75));
    let pos = (0.75_f64 * 16_383.0).round() as u16;
    assert_eq!(volume(&project, 2), taper::fader_to_volume(pos));
    hand(&mut host, &mut project, &say("/strip/2/pan", -0.5));
    assert!((project.mixer.strip(TrackId(2)).pan + 0.5).abs() < 1e-3);
    hand(&mut host, &mut project, &say("/master/volume", 0.5));
    assert!(project.mixer.master.gain < 1.0);
    // Said twice (or once more over the network), it's still muted.
    for _ in 0..2 {
        hand(&mut host, &mut project, &say("/strip/1/mute", 1.0));
        assert!(project.mixer.strip(TrackId(1)).muted);
    }
    hand(&mut host, &mut project, &say("/strip/1/mute", None));
    assert!(!project.mixer.strip(TrackId(1)).muted, "nothing said: the other way");

    let first = host.feedback(DESK, &project);
    assert_eq!(told(&first, "/strip/1/name"), Some(Argument::Text("Track 1".into())));
    assert_eq!(
        hand(&mut host, &mut project, &say("/bank/next", 1.0)),
        ["control_surface.bank_surface"]
    );
    assert!(hand(&mut host, &mut project, &say("/bank/next", 0.0)).is_empty(), "let go");
    hand(&mut host, &mut project, &say("/strip/1/solo", 1.0));
    assert!(project.mixer.strip(TrackId(9)).soloed);
    let sent = host.feedback(DESK, &project);
    assert_eq!(told(&sent, "/strip/1/name"), Some(Argument::Text("Track 9".into())));
    assert_eq!(told(&sent, "/strip/1/solo"), Some(Argument::Number(1.0)));
    assert_eq!(told(&sent, "/master/volume"), None, "as it was");
    for not_ours in ["/strip/9/volume", "/strip/0/volume", "/strip/1/colour", "/master/pan", "/x/y/z/w"] {
        assert!(hand(&mut host, &mut project, &say(not_ours, 1.0)).is_empty(), "{not_ours}");
    }
}

/// Flipped, the faders pan and the knobs turn the volume, the motors go
/// where the pans are, and a hand on a fader rides the pan.
#[test]
fn flip_puts_the_pans_on_the_faders() {
    let (mut host, mut project) = (host(Wire::Mackie), song());
    let ride = |host: &SurfaceHost, project: &ProjectState| host.ride(DESK, "fader1", project).map(|ride| ride.what);
    assert_eq!(ride(&host, &project), Some(Shows::Volume));
    host.feedback(DESK, &project);
    let flip = [0x90, 0x32, 0x7f];
    assert_eq!(hand(&mut host, &mut project, &flip), ["control_surface.set_flip"]);
    let sent = host.feedback(DESK, &project);
    assert!(sent.contains(&mcu::encode_fader(0, 8_192).to_vec()), "in the middle");
    assert!(sent.contains(&mcu::encode_button_led(mcu::Button::Flip, true).to_vec()));
    assert_eq!(ride(&host, &project), Some(Shows::Pan));
    hand(&mut host, &mut project, &mcu::encode_fader(0, 16_383));
    assert_eq!((project.mixer.strip(TrackId(1)).pan, volume(&project, 1)), (1.0, 1.0));
    hand(&mut host, &mut project, &[0xb0, 0x10, 0x42]);
    assert!(volume(&project, 1) < 1.0, "the knob turned down");
    hand(&mut host, &mut project, &flip);
    hand(&mut host, &mut project, &mcu::encode_fader(0, 0));
    assert_eq!((project.mixer.strip(TrackId(1)).pan, volume(&project, 1)), (1.0, 0.0));
}

fn learn(track: u64) -> SurfaceAction {
    SurfaceAction::LearnControl {
        surface: None,
        target: Target::Move {
            call: Call::new("mixer.set_volume").with("id", Value::Uint(track)),
            argument: "gain".into(),
            shows: Some(Shows::Volume),
        },
        guard: Guard::Once,
    }
}

/// The next knob moved is the one learned: it does nothing as it's
/// learned, and from then on it's that track's, wherever a bank is.
#[test]
fn a_controllers_knob_is_learned_and_picks_the_volume_up() {
    let (mut host, mut project) = (host(Wire::Midi), song());
    let knob = |value| [0xb2, 21, value];
    assert!(hand(&mut host, &mut project, &knob(10)).is_empty(), "nobody knows it");
    host.apply(&learn(12)).unwrap();
    assert_eq!(hand(&mut host, &mut project, &knob(11)), ["control_surface.hear_control"]);
    assert_eq!(volume(&project, 12), 1.0);
    let surface = host.surfaces().surface(DESK).unwrap();
    assert_eq!(surface.mappings[0].control, "cc3.21");
    // Below unity, it waits; past it, it has it, with no jump.
    let unity = (taper::volume_to_fader(1.0) >> 7) as u8;
    for value in [11, 40, unity - 10] {
        assert!(hand(&mut host, &mut project, &knob(value)).is_empty(), "{value}");
    }
    assert_eq!(hand(&mut host, &mut project, &knob(unity + 1)), ["mixer.set_volume"]);
    assert_eq!(
        hand(&mut host, &mut project, &knob(20)),
        ["mixer.set_volume"],
        "all the way from there"
    );
    let now = volume(&project, 12);
    assert!(now < 0.5);
    // Moved elsewhere, it's to be caught again.
    let loud = MixerAction::SetVolume {
        id: TrackId(12).into(),
        gain: 1.0,
    };
    project = project.apply(&loud.into()).unwrap();
    assert!(hand(&mut host, &mut project, &knob(22)).is_empty());
    let shown = host.feedback(DESK, &project);
    assert_eq!(shown, [vec![0xb2, 21, unity]], "a lit ring says where it is");
}

/// A controller's button that says 127 and 0 is a button when it's learned
/// for something that switches: once a press, and lit as it is.
#[test]
fn a_controllers_button_mutes() {
    let (mut host, mut project) = (host(Wire::Midi), song());
    let button = |on: bool| [0xb0, 30, if on { 127 } else { 0 }];
    // It was a volume's before, and let go of.
    host.apply(&learn(2)).unwrap();
    hand(&mut host, &mut project, &button(true));
    let free = SurfaceAction::UnmapControl {
        surface: DESK.into(),
        control: "cc1.30".into(),
        zone: "home".into(),
        modifiers: Vec::new(),
    };
    host.apply(&free).unwrap();
    let target = Target::Toggle {
        call: Call::new("mixer.set_mute").with("id", Value::Uint(2)),
        argument: "muted".into(),
        shows: Shows::Muted,
    };
    let learn = SurfaceAction::LearnControl {
        surface: None,
        target,
        guard: Guard::Once,
    };
    host.apply(&learn).unwrap();
    assert_eq!(hand(&mut host, &mut project, &button(true)), ["control_surface.hear_control"]);
    let muted = |project: &ProjectState| project.mixer.strip(TrackId(2)).muted;
    for (on, expect) in [(false, false), (true, true), (true, true), (false, true), (true, false)] {
        hand(&mut host, &mut project, &button(on));
        assert_eq!(muted(&project), expect);
    }
    assert_eq!(host.feedback(DESK, &project), [button(false).to_vec()]);
    hand(&mut host, &mut project, &button(false));
    hand(&mut host, &mut project, &button(true));
    assert_eq!(host.feedback(DESK, &project), [button(true).to_vec()]);
    assert_eq!(volume(&project, 2), 1.0);
}

/// A bank to other tracks, and each fader with no motor is to be caught again.
#[test]
fn banking_starts_the_pickup_again() {
    let (mut host, mut project) = (host(Wire::Mackie), song());
    let mut surface = profile(Wire::Mackie, "plain", None, None);
    for control in &mut surface.controls {
        control.takeover = control_surface::Takeover::Pickup;
    }
    host.apply(&SurfaceAction::AddSurface { surface }).unwrap();
    let mut fader = |host: &mut SurfaceHost, pos| {
        let calls = host.input("plain", &mcu::encode_fader(0, pos), &project);
        for call in &calls {
            run(host, &mut project, call);
        }
        calls.len()
    };
    let unity = taper::volume_to_fader(1.0);
    assert_eq!([fader(&mut host, 100), fader(&mut host, unity), fader(&mut host, 200)], [0, 1, 1]);
    let bank = |by| SurfaceAction::BankSurface {
        surface: "plain".into(),
        by,
    };
    host.apply(&bank(8)).unwrap();
    assert_eq!([fader(&mut host, 300), fader(&mut host, unity + 200)], [0, 1], "track 9's own");
}

/// Every line of the built-in zones file's home page is what the surface
/// comes with, but for those nothing here does: each is named.
#[test]
fn the_surface_does_what_the_zones_file_says() {
    let own = profile(Wire::Mackie, DESK, None, None);
    let (zoned, without) = with_zones(own.clone(), &ZoneSet::builtin());
    let modifiers = [vec![], vec!["shift".to_owned()]];
    let mut same = 0;
    for control in &own.controls {
        for held in &modifiers {
            let (Some(has), Some(says)) = (own.target(&control.id, held), zoned.target(&control.id, held)) else {
                continue;
            };
            assert_eq!(has, says, "{} with {held:?}", control.id);
            same += 1;
        }
    }
    assert_eq!(same, 122);
    let home: Vec<&str> = without.iter().filter_map(|line| line.strip_prefix("home: ")).collect();
    let listed = home
        .iter()
        .map(|line| line.split_once('@').unwrap().1)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        listed.into_iter().collect::<Vec<_>>().join("\n"),
        include_str!("not_here.txt").trim_end()
    );
}

/// A person's own file moves a button, and its other zones are reached.
#[test]
fn a_zones_file_of_ones_own_replaces_the_buttons() {
    let text = "zones {\n home {\n strip {mute @TrackSolo, fader @TrackVolume}\n buttons {global_view @GoZone{zone pans}, flip @GoZone{zone pans}}\n }\n pans {\n strip {fader @TrackPan}\n buttons {flip @GoZone{zone home}}\n }\n}\n";
    let set = ZoneSet::parse(text).unwrap();
    let (surface, without) = with_zones(profile(Wire::Mackie, DESK, None, None), &set);
    assert_eq!(without.len(), 1, "no such button: {without:?}");
    let mut host = SurfaceHost::new(|name| name.contains('.'));
    host.apply(&SurfaceAction::AddSurface { surface }).unwrap();
    let mut project = song();
    hand(&mut host, &mut project, &[0x90, 0x10, 0x7f]);
    assert!(project.mixer.strip(TrackId(1)).soloed);
    hand(&mut host, &mut project, &[0x90, 0x32, 0x7f]);
    hand(&mut host, &mut project, &mcu::encode_fader(1, 0));
    assert_eq!(project.mixer.strip(TrackId(2)).pan, -1.0);
}
