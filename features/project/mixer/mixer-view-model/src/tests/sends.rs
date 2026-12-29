//! A strip's sends: the rows at both ends, where a new one may go, and
//! every choice of the list as the one action it is.

use project::{ProjectAction, ProjectState};
use routing::{Channels, Destination, RoutingAction, RoutingError, Send, SendId, Tap};
use track::TrackId;

use super::{BASS, DRUMS, KICK, SNARE, project};
use crate::Edit;
use crate::list::{MOST, Row, edits, folded};
use crate::sends::{self, ASIDE};

/// The rows inside the one called `starts…`.
fn inside<'a>(rows: &'a [Row], starts: &str) -> &'a [Row] {
    let found = rows.iter().find_map(|row| match row {
        Row::Sub(label, inside) if label.trim_start().starts_with(starts) => Some(inside.as_slice()),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("{starts} in {rows:#?}"))
}

/// What picking the row called `label` asks for.
fn pick(rows: &[Row], label: &str) -> ProjectAction {
    let found = rows.iter().find_map(|row| match row {
        Row::Pick {
            label: named,
            edit: Edit::Project(action),
            ..
        } if named.trim() == label => Some(action.clone()),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("{label} in {rows:#?}"))
}

fn ticked(rows: &[Row]) -> Vec<&str> {
    rows.iter()
        .filter_map(|row| match row {
            Row::Pick { label, checked: true, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect()
}

fn after(project: &ProjectState, action: &ProjectAction) -> ProjectState {
    project.apply(action).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

fn send(project: &ProjectState, id: u64) -> Send {
    project.routing.send(SendId(id)).expect("the send").clone()
}

#[test]
fn a_send_is_a_row_at_both_its_ends_named_for_the_other() {
    let project = after(&project(), &RoutingAction::SetSendLevel { id: SendId(9), gain: 0.5 }.into());
    let [out] = &sends::out_of(&project, BASS)[..] else {
        panic!("one send")
    };
    assert_eq!(
        (out.id, out.track, out.name.as_str(), out.gain, out.tap, out.audio, out.onto),
        (SendId(9), Some(DRUMS), "Drums", 0.5, Tap::PostFader, true, None)
    );
    let [into] = &sends::into(&project, DRUMS)[..] else {
        panic!("one receive")
    };
    assert_eq!((into.id, into.track, into.name.as_str()), (SendId(9), Some(BASS), "Bass"));
    assert!(sends::out_of(&project, DRUMS).is_empty());
}

#[test]
fn a_send_past_the_first_pair_says_its_channels_and_one_to_the_card_its_outputs() {
    let keyed = after(
        &project(),
        &RoutingAction::SetSendChannels {
            id: SendId(9),
            audio: Some(Channels::STEREO),
            to: Some(ASIDE),
        }
        .into(),
    );
    assert_eq!(sends::out_of(&keyed, BASS)[0].onto, Some(ASIDE));
    inside(&sends::menu(&keyed, BASS), "Drums  0.0  on 3/4");
    let out = Send::new(
        SendId(10),
        KICK,
        Destination::Hardware {
            outputs: Channels { start: 2, count: 2 },
        },
    );
    let out = after(&project(), &RoutingAction::AddSend { send: out }.into());
    let row = &sends::out_of(&out, KICK)[0];
    assert_eq!(
        (row.name.as_str(), row.track, row.onto),
        ("Outputs 3/4", None, None),
        "the card's third output is no channel of a track"
    );
}

/// The bass feeds the drums, so nothing in the drums' way may feed the bass:
/// said before it's picked, by the routing's own rule.
#[test]
fn a_target_that_would_feed_back_is_refused_before_the_click() {
    let project = project();
    let refused = |from| {
        sends::targets(&project, from)
            .into_iter()
            .map(|target| (target.track, target.refused))
            .collect::<Vec<(TrackId, Option<RoutingError>)>>()
    };
    let loops = |from, to| Some(RoutingError::Feedback { from, to });
    assert_eq!(
        refused(DRUMS),
        [(KICK, loops(DRUMS, KICK)), (SNARE, None), (BASS, loops(DRUMS, BASS))],
        "the snare doesn't feed its folder"
    );
    assert_eq!(refused(BASS), [(DRUMS, None), (KICK, None), (SNARE, None)]);
    let list = sends::menu(&project, DRUMS);
    let to = inside(&list, "Send to");
    assert!(to.contains(&Row::Dim("Bass  would feed back".into())), "{to:#?}");
    assert!(edits(to).iter().flatten().count() == 1, "only the snare can be picked");
}

#[test]
fn every_choice_on_a_send_is_its_one_action_and_the_one_it_has_is_ticked() {
    let project = project();
    let list = sends::menu(&project, BASS);
    assert_eq!(
        pick(inside(&list, "Level · Drums"), "-6 dB"),
        pick(inside(inside(&list, "Drums"), "Level"), "-6 dB")
    );
    let own = inside(&list, "Drums");
    assert_eq!(ticked(own), ["After the fader"]);
    assert!(send(&after(&project, &pick(own, "Muted")), 9).muted);
    assert_eq!(send(&after(&project, &pick(own, "Before the effects")), 9).tap, Tap::PreFx);
    assert!(after(&project, &pick(own, "Remove")).routing.send(SendId(9)).is_none());
    let levels = inside(own, "Level");
    assert_eq!(ticked(levels), ["0 dB"]);
    let quieter = after(&project, &pick(levels, "-6 dB"));
    assert!((send(&quieter, 9).gain - 0.501_187).abs() < 1e-6);
    assert_eq!(ticked(inside(inside(&sends::menu(&quieter, BASS), "Drums"), "Level")), ["-6 dB"]);
    assert_eq!(send(&after(&project, &pick(levels, "Silent")), 9).gain, 0.0);
    let pans = inside(own, "Pan");
    assert_eq!(ticked(pans), ["Centre"]);
    assert_eq!(send(&after(&project, &pick(pans, "50 left")), 9).pan, -0.5);
    // The same send from where it lands.
    let receives = sends::menu(&project, DRUMS);
    assert!(
        send(
            &after(&project, &pick(inside(inside(&receives, "Receives: 1"), "Bass"), "Muted")),
            9
        )
        .muted
    );
}

#[test]
fn a_new_send_goes_post_fader_at_unity_and_one_for_a_sidechain_before_the_fader_onto_three_and_four() {
    let project = project();
    let list = sends::menu(&project, KICK);
    let plain = after(&project, &pick(inside(inside(&list, "Send to"), "Drums"), "Snare"));
    let beside = Send {
        output: Some(false),
        ..Send::to_track(SendId(10), KICK, SNARE)
    };
    assert_eq!(send(&plain, 10), beside);
    let keyed = send(
        &after(&project, &pick(inside(&list, "Send to channels 3/4, for a sidechain"), "Bass")),
        10,
    );
    assert_eq!(
        (keyed.from, keyed.to, keyed.tap),
        (
            KICK,
            Destination::Track {
                track: BASS,
                channels: ASIDE
            },
            Tap::PreFader
        )
    );
}

#[test]
fn a_level_or_pan_out_of_range_is_brought_into_it() {
    assert_eq!(
        sends::set_level(SendId(9), 9.0),
        RoutingAction::SetSendLevel {
            id: SendId(9),
            gain: routing::MAX_GAIN
        }
        .into()
    );
    assert_eq!(
        sends::set_level(SendId(9), f64::NAN),
        RoutingAction::SetSendLevel { id: SendId(9), gain: 1.0 }.into()
    );
    assert_eq!(
        sends::set_pan(SendId(9), -3.0),
        RoutingAction::SetSendPan { id: SendId(9), pan: -1.0 }.into()
    );
}

/// The edits stand in the count the menu tells a pick in: the submenu's
/// own row, then its rows.
#[test]
fn a_lists_edits_are_numbered_as_its_rows_are_drawn() {
    let list = sends::menu(&project(), BASS);
    let numbered = edits(&list);
    assert_eq!(numbered[0], None, "the heading");
    assert_eq!(numbered[1], None, "the send's own line opens its rows");
    assert_eq!(
        numbered[2],
        Some(&sends::toggle_mute(&sends::out_of(&project(), BASS)[0])),
        "its first row"
    );
}

/// A send of MIDI alone has no level, pan or tap to show, and wherever its
/// sound would land it says no channels.
#[test]
fn a_midi_send_is_muted_or_taken_off_and_nothing_else() {
    let only = Send {
        audio: None,
        midi: Some(routing::MidiRoute::default()),
        ..Send::new(
            SendId(10),
            KICK,
            Destination::Track {
                track: BASS,
                channels: ASIDE,
            },
        )
    };
    let project = after(&project(), &RoutingAction::AddSend { send: only }.into());
    let row = &sends::out_of(&project, KICK)[0];
    assert_eq!((row.audio, row.onto), (false, None));
    let list = sends::menu(&project, KICK);
    let own = inside(&list, "Bass  MIDI");
    assert_eq!(own.iter().map(Row::label).collect::<Vec<_>>(), ["Muted", "", "Remove"]);
}

/// Forty tracks beside each other: every one can be reached, and no list is
/// longer than a short mixer is tall.
#[test]
fn a_long_song_is_folded_into_lists_that_fit_and_every_track_is_in_one() {
    fn longest(rows: &[Row]) -> usize {
        let inside = rows.iter().filter_map(|row| {
            if let Row::Sub(_, inside) = row {
                Some(longest(inside))
            } else {
                None
            }
        });
        inside.max().unwrap_or(0).max(rows.len())
    }
    let tracks = (1..=40).map(|n| track::Track::new(TrackId(n), format!("Track {n}")));
    let project = ProjectState::from_parts(tracks, []);
    let list = sends::menu(&project, TrackId(1));
    let to = inside(&list, "Send to");
    assert_eq!(to.iter().map(Row::label).next(), Some("Track 2 … Track 11"));
    assert_eq!(edits(to).iter().flatten().count(), 39, "every other track once");
    assert!(longest(&list) <= MOST, "{}", longest(&list));
    let last = pick(inside(to, "Track 32 … Track 40"), "Track 40");
    assert_eq!(after(&project, &last).routing.sends()[0].to_track_id(), Some(TrackId(40)));
    // Lists of lists, when even those are many.
    let many: Vec<Row> = (0..500).map(|n| Row::Dim(n.to_string())).collect();
    let folds = folded(many, MOST);
    assert!(longest(&folds) <= MOST);
    assert_eq!(edits(&folds).len(), 500 + 50 + 5, "every row, and the lists it is in");
}

#[test]
fn the_highest_id_taken_leaves_a_gap_to_use() {
    let song = [
        Send::to_track(SendId(0), BASS, KICK),
        Send::to_track(SendId(1), BASS, SNARE),
        Send::to_track(SendId(u64::MAX), BASS, DRUMS),
    ];
    let project = song.into_iter().fold(super::project(), |project, send| {
        after(&project, &RoutingAction::AddSend { send }.into())
    });
    let list = sends::menu(&project, KICK);
    let sent = after(&project, &pick(inside(inside(&list, "Send to"), "Drums"), "Snare"));
    assert_eq!(send(&sent, 2).from, KICK);
}

#[test]
fn hardware_destinations_keep_their_number_on_a_smaller_interface() {
    use crate::output::{hardware, unavailable};
    let song = project();
    let bass = mixer::StripId::Track(BASS);
    let added = after(&song, &hardware(&song, bass, 24, 1, false)[0]);
    let cue = added.routing.sends().last().unwrap().id;
    assert!(unavailable(&added, cue, 24));
    assert!(!unavailable(&added, cue, 25));
    assert!(added.routing.parent_send(BASS));
    let moved = hardware(&added, bass, 22, 2, true).iter().fold(added.clone(), |s, a| after(&s, a));
    assert!(!moved.routing.parent_send(BASS));
    assert!(moved.routing.send(cue).is_some());
    let master = mixer::StripId::MASTER;
    let both = after(&moved, &hardware(&moved, master, 22, 2, true)[0]);
    assert_eq!(both.mixer.master_outputs.len(), 2);
    assert_eq!(
        after(&both, &hardware(&both, master, 22, 2, true)[0]).mixer.master_outputs,
        moved.mixer.master_outputs
    );
}

#[test]
fn the_envelope_menu_addresses_the_send_even_from_the_receive() {
    let song = project();
    for (name, parameter, offered) in [
        ("Envelope · Level", parameters::strip::VOLUME, "Automate (track to Touch)"),
        ("Envelope · Pan", parameters::strip::PAN, "Automate (track to Touch)"),
        // A mute's presses aren't written: a lane to draw on.
        ("Envelope · Mute", parameters::strip::MUTE, "Show envelope"),
    ] {
        let address = parameters::Address::new(parameters::Holder::Send(9), parameter);
        let rows = sends::menu(&song, BASS);
        let row = inside(inside(&rows, "Drums"), name);
        assert_eq!(row.iter().map(Row::label).collect::<Vec<_>>(), [offered]);
        let step = match &row[0] {
            Row::Pick {
                edit: Edit::Together(step),
                ..
            } => step.clone(),
            Row::Pick {
                edit: Edit::Project(action),
                ..
            } => vec![action.clone()],
            other => panic!("a choice: {other:?}"),
        };
        let shown = song.apply_all(&step).unwrap();
        assert!(shown.automation.on(&address).unwrap().visible);
        let rows = sends::menu(&shown, DRUMS);
        let controls = inside(inside(inside(&rows, "Receives: 1"), "Bass"), name);
        let bypassed = after(&shown, &pick(controls, "Bypass"));
        assert!(bypassed.automation.on(&address).unwrap().bypassed);
        assert!(after(&shown, &pick(controls, "Remove envelope")).automation.on(&address).is_none());
    }
}

/// A level picked while the song plays goes where a ride of it would: on
/// Latch always, on Touch once there's automation to go back to, else it's
/// a plain change. Said as what the envelope is to say: the send is heard
/// at its own level times that.
#[test]
fn a_level_picked_is_written_where_its_track_writes() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Mode, ModeOwner};
    let set = |song: &ProjectState, mode| {
        after(
            song,
            &AutomationAction::SetTrackMode {
                owner: ModeOwner::Track(BASS),
                mode,
            }
            .into(),
        )
    };
    let address = |name: &str| parameters::Address::new(parameters::Holder::Send(9), name);
    let level: ProjectAction = RoutingAction::SetSendLevel { id: SendId(9), gain: 0.25 }.into();
    let pan: ProjectAction = RoutingAction::SetSendPan { id: SendId(9), pan: -0.5 }.into();
    let (volume, panned) = (address(parameters::strip::VOLUME), address(parameters::strip::PAN));

    let bare = after(&project(), &RoutingAction::SetSendLevel { id: SendId(9), gain: 0.5 }.into());
    assert_eq!(sends::ridden(&bare, &level, 0.0), None, "its track writes nothing");
    assert_eq!(sends::ridden(&set(&bare, Mode::Touch), &level, 0.0), None, "nothing to go back to");
    let latched = set(&bare, Mode::Latch);
    assert_eq!(sends::ridden(&latched, &level, 0.0), Some((volume.clone(), 0.25)));
    assert_eq!(sends::ridden(&latched, &pan, 0.0), Some((panned, -0.5)));
    let muted = RoutingAction::SetSendMute {
        id: SendId(9),
        muted: true,
    };
    assert_eq!(sends::ridden(&latched, &muted.into(), 0.0), None);

    let envelope = Envelope {
        points: vec![curve::Point::new(0.0, 1.0)],
        armed: true,
        ..Envelope::new(EnvelopeId(1), volume.clone())
    };
    let ridden = after(&bare, &AutomationAction::AddEnvelope { envelope }.into());
    assert_eq!(
        sends::ridden(&set(&ridden, Mode::Touch), &level, 0.0),
        Some((volume, 0.5)),
        "half of its own half"
    );
    assert_eq!(sends::ridden(&set(&ridden, Mode::Read), &level, 0.0), None);
}

/// What the strip shows is the last send made, its way out aside; its level
/// is held, reset and typed as a fader's, and one an envelope plays is set
/// in the list.
#[test]
fn a_strip_shows_the_send_made_last_and_holds_its_level() {
    use crate::hit::{Control, Drag, Entry, Menu, Press, press};
    let strip = |project: &ProjectState| {
        let strips = crate::strips(project, None);
        strips.into_iter().find(|strip| strip.id == BASS.into()).expect("the bass")
    };
    let mut project = project();
    let shown = strip(&project).send.expect("its send");
    assert_eq!(
        (shown.id, shown.name.as_str(), shown.gain, shown.others),
        (SendId(9), "Drums", 1.0, 0)
    );
    let Edit::Project(add) = sends::add(&project, BASS, SNARE) else {
        panic!("one action")
    };
    project = after(&project, &add);
    let bass = strip(&project);
    let id = SendId(10);
    let shown = bass.send.clone().expect("the new one");
    assert_eq!((shown.id, shown.name.as_str(), shown.others), (id, "Snare", 1));

    let level = Drag::Send(id);
    assert_eq!(press(Control::SendLevel, &bass), Press::Hold(level));
    let set = |gain| Edit::from(RoutingAction::SetSendLevel { id, gain });
    assert_eq!(crate::gesture::set(level, BASS.into(), 0.5), Some(set(0.5)));
    assert_eq!(crate::gesture::reset(level, &bass), Some(set(1.0)));
    assert_eq!(crate::entry::typed(Entry::Send(id), &bass, "-inf"), Ok(set(0.0)));
    assert_eq!(crate::entry::shown(Entry::Send(id), &bass), "0.0");
    // Only its own strip's: a group has other sends.
    assert_eq!(crate::gang::held(&project, BASS.into(), level, 0.5, false), [(BASS.into(), 0.5)]);

    let bare = crate::Strip { send: None, ..bass };
    assert_eq!(press(Control::SendLevel, &bare), Press::Open(Menu::Sends));
}

/// A send's level under its envelope: the strip shows what's heard, a hand
/// moves it from there, and what it says is told as the envelope's. On the
/// faders of the sends it's on two controls, and both show it.
#[test]
fn a_strips_send_rides_as_its_fader_does() {
    use crate::{gang, hit::Drag, rides::Rides};
    use automation::{AutomationAction, Envelope, EnvelopeId, Mode, ModeOwner};
    let id = SendId(9);
    let volume = parameters::Address::new(parameters::Holder::Send(9), parameters::strip::VOLUME);
    let envelope = Envelope {
        points: vec![curve::Point::new(0.0, 0.5)],
        armed: true,
        ..Envelope::new(EnvelopeId(1), volume)
    };
    let mode = |mode| AutomationAction::SetTrackMode {
        owner: ModeOwner::Track(BASS),
        mode,
    };
    let mut song = after(&project(), &RoutingAction::SetSendLevel { id, gain: 0.5 }.into());
    song = after(&song, &AutomationAction::AddEnvelope { envelope }.into());
    song = after(&song, &mode(Mode::Touch).into());
    let level = Drag::Send(id);
    let on = |rides: &[crate::rides::Ride]| rides.iter().map(|ride| (ride.on, ride.value)).collect::<Vec<_>>();
    let rides = Rides::of(&song).at(1.0);
    assert_eq!(on(&rides), [((BASS.into(), level), 0.25)], "half of its own half");
    let moved = gang::held_riding(&song, &rides, BASS.into(), level, 0.125, false);
    assert_eq!(moved.len(), 1);
    assert_eq!((moved[0].seen, moved[0].told, moved[0].own), (0.125, Some(0.25), Some(0.25)));

    // Its list says what's heard, and a level picked there is what it is then.
    let row = |song: &ProjectState| sends::row_of(song, id).expect("the send").gain;
    assert_eq!((row(&song), row(&crate::rides::sends_heard(&song, &rides))), (0.5, 0.25));
    let picked = crate::rides::typed(&rides, sends::set_level(id, 0.1));
    assert_eq!(picked, sends::set_level(id, 0.2), "its own under the half");
    let Edit::Project(picked) = picked else { panic!("one action") };
    let (_, said) = sends::ridden(&song, &picked, 1.0).expect("written in touch");
    assert!((said - 0.2).abs() < 1e-9, "0.1 through its own half: {said}");

    let to = song.routing.send(id).and_then(routing::Send::to_track_id).expect("a bus");
    let both = Rides::on(&song, Some(to)).at(1.0);
    assert_eq!(on(&both), [((BASS.into(), Drag::Volume), 0.25), ((BASS.into(), level), 0.25)]);

    let read = after(&song, &mode(Mode::Read).into());
    let kept = gang::held_riding(&read, &rides, BASS.into(), level, 0.125, false);
    assert_eq!(kept[0].own, None, "in read it goes back to its curve");
}

/// The way out is what the output says: it isn't shown as a send too.
#[test]
fn a_tracks_way_out_is_no_send_on_its_strip() {
    let own = after(&project(), &RoutingAction::SetParentSend { track: BASS, on: false }.into());
    assert_eq!(crate::output::label(&own, BASS), "Drums");
    assert_eq!(sends::shown(&own, BASS), None);
}
