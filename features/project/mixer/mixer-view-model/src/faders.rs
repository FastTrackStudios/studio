//! What the mixer's faders are: the tracks' own levels, or what each track
//! sends to one of them (a reverb, a headphone mix), a console's *sends on
//! faders*. The strips then show, move and mute the sends to it as they do
//! the tracks: a drag, a typed level, a ride written.
//!
//! - [`menu`]: the choice, in a strip's sends list.
//! - [`strip`] and [`song`]: the strips so shown, and the project a gesture
//!   on them is worked out from.
//! - [`edit`]: an edit made on them, as the sends' own. A track that sends
//!   nothing there yet gets its send as its fader is raised.
//!
//! The track sent to keeps its own fader (what comes back), and so does the
//! master. Groups don't move sends.

use mixer::{MixerAction, StripId};
use parameters::{Address, Holder, ParameterId, strip as named};
use project::{ProjectAction, ProjectState};
use routing::{Channels, Destination, RoutingAction, Send};
use track::TrackId;

use crate::hit::Drag;
use crate::inserts::Ask;
use crate::list::{Row, folded};
use crate::{Edit, Strip, sends};

/// The send of `from` that's shown when the faders are the sends to `to`:
/// the one that's heard there as sound, before one to a sidechain's channels.
#[must_use]
pub fn send(project: &ProjectState, to: TrackId, from: TrackId) -> Option<&Send> {
    let onto = |send: &Send| match send.to {
        Destination::Track {
            channels: Channels { start, .. },
            ..
        }
        | Destination::Hardware {
            outputs: Channels { start, .. },
        } => start,
    };
    let there = |send: &&Send| send.audio.is_some() && send.to_track_id() == Some(to);
    project.routing.sends_from(from).filter(there).min_by_key(|send| onto(send))
}

/// The track whose send a strip shows; none for the track sent to itself and
/// for the master, which stay their own.
fn sending(to: TrackId, id: StripId) -> Option<TrackId> {
    match id {
        StripId::Track(track) if track != to => Some(track),
        StripId::Track(_) | StripId::Master(_) => None,
    }
}

/// `strip` as its send to `to`: silent where there's none.
pub fn strip(project: &ProjectState, to: TrackId, strip: &mut Strip) {
    let Some(from) = sending(to, strip.id) else { return };
    let send = send(project, to, from);
    strip.volume_locked = false;
    strip.volume = send.map_or(0.0, |send| send.gain);
    strip.pan = send.map_or(0.0, |send| send.pan);
    strip.muted = send.is_some_and(|send| send.muted);
}

/// `project` as the faders have it: every strip's level, pan and mute its
/// send's to `to`, and no groups.
#[must_use]
pub fn song(project: &ProjectState, to: TrackId) -> ProjectState {
    let strips = project.tracks.all().iter().map(|track| {
        let own = project.mixer.strip(track.id);
        if track.id == to {
            return (track.id, own);
        }
        let send = send(project, to, track.id);
        let sent = mixer::Strip {
            volume_locked: false,
            gain: send.map_or(0.0, |send| send.gain),
            pan: send.map_or(0.0, |send| send.pan),
            muted: send.is_some_and(|send| send.muted),
            ..own
        };
        (track.id, sent)
    });
    ProjectState {
        mixer: mixer::Mixer::from_parts(project.mixer.master, strips, &project.tracks),
        groups: group::Groups::default(),
        ..project.clone()
    }
}

/// Whether `edit` is of what a strip shows of its send: a level, a pan, a
/// mute. Its solo, its width and the rest stay the track's.
#[must_use]
pub fn is_of_a_send(edit: &Edit) -> bool {
    use MixerAction::{SetMute, SetPan, SetVolume};
    matches!(
        edit,
        Edit::Project(ProjectAction::Mixer(SetVolume { .. } | SetPan { .. } | SetMute { .. }))
    )
}

/// Whether strip `id` has a send to `to` to press on: a click or a double
/// click where there's none makes none.
#[must_use]
pub fn sends_there(project: &ProjectState, to: TrackId, id: StripId) -> bool {
    sending(to, id).is_none_or(|from| send(project, to, from).is_some())
}

/// Whether `drag` moves something on strip `id`: a level can be raised where
/// a send would be allowed, a pan where there is one.
#[must_use]
pub fn moves(project: &ProjectState, to: TrackId, id: StripId, drag: Drag) -> bool {
    let Some(from) = sending(to, id) else { return true };
    let new = || RoutingAction::AddSend {
        send: Send::to_track(project.next_send(), from, to),
    };
    match drag {
        Drag::Volume => sends_there(project, to, id) || project.routing.apply(&project.tracks, &new()).is_ok(),
        Drag::Pan => sends_there(project, to, id),
        Drag::Width | Drag::Trim | Drag::Send(_) => true,
    }
}

/// `edit`, made on the faders of the sends to `to`, as what it does to them.
/// Any other edit is as it was.
#[must_use]
pub fn edit(project: &ProjectState, to: TrackId, edit: Edit) -> Edit {
    let Edit::Project(ProjectAction::Mixer(action)) = &edit else {
        return edit;
    };
    let (MixerAction::SetVolume { id, .. } | MixerAction::SetPan { id, .. } | MixerAction::SetMute { id, .. }) = action else {
        return edit;
    };
    let Some(from) = sending(to, *id) else { return edit };
    let Some(sent) = send(project, to, from).map(|send| send.id) else {
        // Raised from nothing: sent there from now on. A pan or a mute of
        // no send is nothing.
        return match action {
            MixerAction::SetVolume { gain, .. } if *gain > 0.0 => {
                let send = Send {
                    gain: gain.min(routing::MAX_GAIN),
                    ..Send::to_track(project.next_send(), from, to).beside()
                };
                RoutingAction::AddSend { send }.into()
            }
            _ => Edit::Together(Vec::new()),
        };
    };
    match action {
        MixerAction::SetVolume { gain, .. } => sends::set_level(sent, *gain),
        MixerAction::SetPan { pan, .. } => sends::set_pan(sent, *pan),
        MixerAction::SetMute { muted, .. } => RoutingAction::SetSendMute { id: sent, muted: *muted }.into(),
        _ => edit,
    }
}

/// What `drag` on strip `id` holds, for the automation's writer: its volume
/// or its pan, or those of its send while the faders are the sends to `to`,
/// or the level of the send its strip shows.
#[must_use]
pub fn address(project: &ProjectState, to: Option<TrackId>, id: StripId, drag: Drag) -> Option<Address> {
    let parameter = match drag {
        Drag::Send(send) => return Some(Address::new(Holder::Send(send.0), ParameterId::from(named::VOLUME))),
        Drag::Volume => named::VOLUME,
        Drag::Pan => named::PAN,
        Drag::Width if to.is_none() => named::WIDTH,
        Drag::Width | Drag::Trim => return None,
    };
    let holder = match (to.and_then(|to| Some((to, sending(to, id)?))), id) {
        // None made yet: heard once the fader's let go, and it is.
        (Some((to, from)), _) => Holder::Send(send(project, to, from)?.id.0),
        (None, StripId::Track(track)) => Holder::Track(track.0),
        (None, StripId::Master(_)) => Holder::Master,
    };
    Some(Address::new(holder, ParameterId::from(parameter)))
}

/// What the faders may be, as `track`'s sends list offers it: the tracks'
/// own levels, or the sends to a track it sends to, or to itself when it's
/// sent to. Nothing where it has neither.
#[must_use]
pub fn menu(project: &ProjectState, track: TrackId, now: Option<TrackId>) -> Vec<Row<Ask>> {
    let itself = project.routing.receives(track).any(|send| send.audio.is_some()).then_some(track);
    let mut to: Vec<TrackId> = itself.into_iter().collect();
    for send in project.routing.sends_from(track).filter(|send| send.audio.is_some()) {
        to.extend(send.to_track_id().filter(|track| !to.contains(track)));
    }
    if to.is_empty() && now.is_none() {
        return Vec::new();
    }
    let name = |track| project.tracks.get(track).map(|track| track.name.clone()).unwrap_or_default();
    let row = |label, to| Row::Pick {
        label,
        checked: now == to,
        edit: Ask::Faders(to),
    };
    let sent = to.into_iter().map(|to| row(format!("Sends to {}", name(to)), Some(to))).collect();
    let rows = std::iter::once(row("Track levels".into(), None)).chain(folded(sent, crate::list::MOST - 1));
    vec![Row::Sub("On the faders".into(), rows.collect())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gang;
    use track::Track;

    const KICK: TrackId = TrackId(1);
    const SNARE: TrackId = TrackId(2);
    const VERB: TrackId = TrackId(3);

    /// A kick at half that sends a quarter to the reverb, a snare that
    /// sends nothing.
    fn project() -> ProjectState {
        let tracks = [Track::new(KICK, "Kick"), Track::new(SNARE, "Snare"), Track::new(VERB, "Verb")];
        let half = MixerAction::SetVolume {
            id: KICK.into(),
            gain: 0.5,
        };
        let send = Send {
            gain: 0.25,
            pan: -0.5,
            ..Send::to_track(routing::SendId(7), KICK, VERB)
        };
        ProjectState::from_parts(tracks, [])
            .apply_all(&[half.into(), RoutingAction::AddSend { send }.into()])
            .expect("a kick to a reverb")
    }

    fn done(project: &ProjectState, made: impl Into<Edit>) -> ProjectState {
        match edit(project, VERB, made.into()) {
            Edit::Project(action) => project.apply(&action).expect("allowed"),
            Edit::Together(actions) => project.apply_all(&actions).expect("allowed"),
            other => panic!("the project's: {other:?}"),
        }
    }

    #[test]
    fn the_strips_are_the_sends_and_the_reverb_its_own() {
        let project = project();
        let shown: Vec<_> = crate::strips(&project, None)
            .into_iter()
            .map(|mut each| {
                strip(&project, VERB, &mut each);
                (each.volume, each.pan)
            })
            .collect();
        assert_eq!(shown, [(0.25, -0.5), (0.0, 0.0), (1.0, 0.0)]);
        let song = song(&project, VERB);
        assert_eq!([KICK, SNARE, VERB].map(|track| song.mixer.strip(track).gain), [0.25, 0.0, 1.0]);
        let held = gang::held_riding(&song, &[], KICK.into(), Drag::Volume, 0.5, false);
        assert_eq!((held.len(), held[0].seen), (1, 0.5));
    }

    #[test]
    fn a_fader_moves_the_send_and_makes_one_where_theres_none() {
        let project = project();
        let set = |id: TrackId, gain| MixerAction::SetVolume { id: id.into(), gain };
        let moved = done(&project, set(KICK, 1.5));
        assert_eq!((moved.routing.sends()[0].gain, moved.mixer.strip(KICK).gain), (1.5, 0.5));
        let made = done(&project, set(SNARE, 0.3));
        let sent = send(&made, VERB, SNARE).expect("made");
        assert_eq!((sent.gain, sent.output, made.mixer.strip(SNARE).gain), (0.3, Some(false), 1.0));
        assert_eq!(done(&project, set(SNARE, 0.0)), project, "down from nothing: nothing");
        assert_eq!(done(&project, set(VERB, 0.3)).mixer.strip(VERB).gain, 0.3, "what comes back");
        let muted = done(
            &project,
            MixerAction::SetMute {
                id: KICK.into(),
                muted: true,
            },
        );
        assert_eq!((muted.routing.sends()[0].muted, muted.mixer.strip(KICK).muted), (true, false));
        let soloed = done(&project, MixerAction::SetSolo { id: KICK, soloed: true });
        assert!(soloed.mixer.strip(KICK).soloed, "the track's, as ever");
    }

    /// The reverb raised to itself through what it feeds is no fader to
    /// raise, a pan of no send no pan to move.
    #[test]
    fn a_strip_that_cant_send_there_doesnt_move() {
        let project = project();
        let moves = |to, id: TrackId, drag| super::moves(&project, to, id.into(), drag);
        assert!(moves(VERB, KICK, Drag::Volume) && moves(VERB, KICK, Drag::Pan));
        assert!(moves(VERB, SNARE, Drag::Volume) && !moves(VERB, SNARE, Drag::Pan));
        assert!(!moves(KICK, VERB, Drag::Volume), "it would feed back");
        assert!(moves(KICK, VERB, Drag::Width) && moves(VERB, VERB, Drag::Pan));
    }

    #[test]
    fn a_hand_writes_the_send_it_holds() {
        let project = project();
        let holder = |to, id| address(&project, to, id, Drag::Volume).map(|address| address.holder);
        assert_eq!(holder(Some(VERB), KICK.into()), Some(Holder::Send(7)));
        assert_eq!(holder(Some(VERB), SNARE.into()), None);
        assert_eq!(holder(Some(VERB), VERB.into()), Some(Holder::Track(VERB.0)));
        assert_eq!(holder(Some(VERB), StripId::MASTER), Some(Holder::Master));
        assert_eq!(holder(None, KICK.into()), Some(Holder::Track(KICK.0)));
    }

    #[test]
    fn a_track_that_sends_or_is_sent_to_offers_its_faders() {
        let project = project();
        let labels = |track, now| -> Vec<String> {
            let rows = menu(&project, track, now);
            let Some(Row::Sub(_, inside)) = rows.first() else {
                return Vec::new();
            };
            inside.iter().map(|row| row.label().to_owned()).collect()
        };
        for track in [KICK, VERB] {
            assert_eq!(labels(track, None), ["Track levels", "Sends to Verb"]);
        }
        assert_eq!(labels(SNARE, None), [""; 0]);
        assert_eq!(labels(SNARE, Some(VERB)), ["Track levels"], "the way back");
    }
}

/// Input trim is a dB control with no writer. Its presence must stay
/// distinct from the trim-volume envelope, which uses linear gain.
pub(crate) const INPUT_TRIM: &str = "input_trim_db";

pub fn held_address(project: &ProjectState, to: Option<TrackId>, id: StripId, drag: Drag) -> Option<Address> {
    if let (StripId::Track(track), Drag::Trim) = (id, drag) {
        return Some(Address::new(Holder::Track(track.0), INPUT_TRIM));
    }
    address(project, to, id, drag)
}

#[test]
fn input_trim_is_visible_to_peers_without_starting_a_write() {
    let song = ProjectState::default();
    let id = StripId::Track(TrackId(1));
    assert!(address(&song, None, id, Drag::Trim).is_none());
    let hand = automation_writing::UnderWay {
        address: held_address(&song, None, id, Drag::Trim).unwrap(),
        pass: None,
        held: Some(-4.),
        values: Vec::new(),
    };
    let shown = crate::rides::held(vec![], &song, None, &[hand]);
    assert_eq!(shown[0].on, (id, Drag::Trim));
    assert_eq!(shown[0].value, -4.);
}
