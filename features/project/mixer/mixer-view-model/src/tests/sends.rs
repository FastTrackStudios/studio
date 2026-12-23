//! A strip's sends: the rows at both ends, where a new one may go, and
//! every choice of the list as the one action it is.

use project::{ProjectAction, ProjectState};
use routing::{Channels, Destination, RoutingAction, RoutingError, Send, SendId, Tap};
use track::TrackId;

use super::{BASS, DRUMS, KICK, SNARE, project};
use crate::Edit;
use crate::list::{Row, edits};
use crate::sends::{self, KEY};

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
        (out.id, out.track, out.name.as_str(), out.gain, out.tap, out.key),
        (SendId(9), Some(DRUMS), "Drums", 0.5, Tap::PostFader, false)
    );
    let [into] = &sends::into(&project, DRUMS)[..] else {
        panic!("one receive")
    };
    assert_eq!((into.id, into.track, into.name.as_str()), (SendId(9), Some(BASS), "Bass"));
    assert!(sends::out_of(&project, DRUMS).is_empty());
}

#[test]
fn a_send_past_the_first_pair_is_a_key_and_one_to_the_card_is_named_by_its_outputs() {
    let keyed = after(
        &project(),
        &RoutingAction::SetSendChannels {
            id: SendId(9),
            audio: Some(Channels::STEREO),
            to: Some(KEY),
        }
        .into(),
    );
    assert!(sends::out_of(&keyed, BASS)[0].key);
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
        (row.name.as_str(), row.track, row.key),
        ("Outputs 3/4", None, false),
        "the card's third output is no key"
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
    assert!(send(&after(&project, &pick(inside(&receives, "Bass"), "Muted")), 9).muted);
}

#[test]
fn a_new_send_goes_post_fader_at_unity_and_a_key_before_the_fader_onto_three_and_four() {
    let project = project();
    let list = sends::menu(&project, KICK);
    let plain = after(&project, &pick(inside(inside(&list, "Send to"), "Drums"), "Snare"));
    assert_eq!(send(&plain, 10), Send::to_track(SendId(10), KICK, SNARE));
    let keyed = send(&after(&project, &pick(inside(&list, "Key a track's sidechain"), "Bass")), 10);
    assert_eq!(
        (keyed.from, keyed.to, keyed.tap),
        (
            KICK,
            Destination::Track {
                track: BASS,
                channels: KEY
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
