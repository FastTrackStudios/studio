//! A strip's sends: every way out of its track and into it, as rows
//! ([`out_of`], [`into`]), what each gesture on one asks for, and the list
//! its sends section opens ([`menu`]).
//!
//! - [`SendRow`]: one send as either end shows it: the other end's name and
//!   colour, its level, pan, mute and tap, and the channels it lands on when
//!   they're past the track's first pair. What hears it there the engine
//!   decides from the track's effects (one that takes a key, a wide chain's
//!   own channels, or nothing), so a row says the channels and no more.
//! - [`targets`]: where a new send may go, each with why it's refused: the
//!   routing's own rule asked beforehand, so a loop is dim, not an error.
//! - [`finds`]: every track a send could go to, to be found by typing its
//!   name.
//! - The gestures are one action each, as the contract has them
//!   (`routing.*`): the same an agent sends.

use automation::Mode;
use parameters::{Address, Holder, ParameterId, strip};
use project::{ProjectAction, ProjectState};
use routing::{Channels, Destination, RoutingAction, RoutingError, Send, SendId, Tap};
use track::TrackId;

use crate::hit::Drag;
use crate::list::{MOST, Row, folded};
use crate::{Edit, StripSend, db_label, modes, output, rides};

/// The second pair, REAPER's 3/4: where an effect with a sidechain listens.
pub const ASIDE: Channels = Channels { start: 2, count: 2 };

/// One send, as the strip at one of its ends shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct SendRow {
    pub id: SendId,
    /// The track at its other end; none when it goes to the sound card.
    pub track: Option<TrackId>,
    /// That track's name, or the outputs it goes to (`Outputs 3/4`).
    pub name: String,
    /// `0xRRGGBB`, the other track's, or none.
    pub color: Option<u32>,
    pub gain: f64,
    pub pan: f64,
    pub muted: bool,
    pub tap: Tap,
    /// It carries sound; else MIDI alone, which has no level, pan or tap.
    pub audio: bool,
    /// The channels its sound lands on, when not the track's first pair.
    pub onto: Option<Channels>,
}

/// `Outputs 3/4`, or `Output 3` for one.
fn outputs(of: Channels) -> String {
    format!("Output{} {}", if of.count == 1 { "" } else { "s" }, channels(of))
}

fn row(project: &ProjectState, send: &Send, other: Option<TrackId>) -> SendRow {
    let landing = match send.to {
        Destination::Track { channels, .. } | Destination::Hardware { outputs: channels } => channels,
    };
    let name = match other {
        Some(track) => project.tracks.get(track).map(|track| track.name.clone()).unwrap_or_default(),
        None => outputs(landing),
    };
    SendRow {
        id: send.id,
        track: other,
        name,
        color: other.and_then(|track| project.mixer.look(track).color),
        gain: send.gain,
        pan: send.pan,
        muted: send.muted,
        tap: send.tap,
        audio: send.audio.is_some(),
        onto: (send.audio.is_some() && matches!(send.to, Destination::Track { .. }) && landing.start >= ASIDE.start).then_some(landing),
    }
}

/// The sends out of `track`, by the other end.
#[must_use]
pub fn out_of(project: &ProjectState, track: TrackId) -> Vec<SendRow> {
    project
        .routing
        .sends_from(track)
        .map(|send| row(project, send, send.to_track_id()))
        .collect()
}

/// The send `track`'s strip shows: the last one made that carries sound, its
/// way out aside (the output says that one).
#[must_use]
pub fn shown(project: &ProjectState, track: TrackId) -> Option<StripSend> {
    let way_out = match output::output(project, track) {
        output::Output::Bus { send, .. } | output::Output::Card { send, .. } => Some(send),
        output::Output::Parent | output::Output::Nowhere => None,
    };
    let own = |send: &&Send| send.audio.is_some() && Some(send.id) != way_out;
    let last = project.routing.sends_from(track).filter(own).max_by_key(|send| send.id)?;
    let SendRow { id, name, gain, muted, .. } = row(project, last, last.to_track_id());
    Some(StripSend {
        id,
        name,
        gain,
        muted,
        others: project.routing.sends_from(track).filter(own).count() - 1,
    })
}

/// Send `id` as the strip it leaves shows it; none when there's no such send.
#[must_use]
pub fn row_of(project: &ProjectState, id: SendId) -> Option<SendRow> {
    project.routing.send(id).map(|send| row(project, send, send.to_track_id()))
}

/// The sends into `track`: its receives, by where each comes from.
#[must_use]
pub fn into(project: &ProjectState, track: TrackId) -> Vec<SendRow> {
    project
        .routing
        .receives(track)
        .map(|send| row(project, send, Some(send.from)))
        .collect()
}

/// A track a new send could go to.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub track: TrackId,
    pub name: String,
    /// Why a send there would be refused, asked of the routing's own rule.
    pub refused: Option<RoutingError>,
}

/// Every other track, in order, as where a new send from `from` could go.
#[must_use]
pub fn targets(project: &ProjectState, from: TrackId) -> Vec<Target> {
    let id = fresh(project);
    others(project, from, |to| Send::to_track(id, from, to))
}

/// Every track but `than`, in order, with why the send `made` for it would
/// be refused.
pub(crate) fn others(project: &ProjectState, than: TrackId, made: impl Fn(TrackId) -> Send) -> Vec<Target> {
    let others = project.tracks.all().iter().filter(|track| track.id != than);
    others
        .map(|track| Target {
            track: track.id,
            name: track.name.clone(),
            refused: project
                .routing
                .apply(&project.tracks, &RoutingAction::AddSend { send: made(track.id) })
                .err(),
        })
        .collect()
}

/// An id no send has: past the highest, or a gap when there's none past it.
pub(crate) fn fresh(project: &ProjectState) -> SendId {
    let taken = |id: u64| project.routing.send(SendId(id)).is_some();
    let past = project
        .routing
        .sends()
        .iter()
        .map(|send| send.id.0)
        .max()
        .map_or(Some(1), |most| most.checked_add(1));
    SendId(past.or_else(|| (1..=u64::MAX).find(|id| !taken(*id))).unwrap_or_default())
}

/// Ids no send has, as many as are asked for.
pub(crate) fn free_ids(project: &ProjectState) -> impl Iterator<Item = SendId> + '_ {
    let first = fresh(project);
    let ids = (first.0..=u64::MAX).chain(1..first.0).map(SendId);
    ids.filter(|id| project.routing.send(*id).is_none())
}

/// A new send from `from` to `to`, post-fader, at unity.
#[must_use]
pub fn add(project: &ProjectState, from: TrackId, to: TrackId) -> Edit {
    RoutingAction::AddSend {
        send: Send::to_track(fresh(project), from, to).beside(),
    }
    .into()
}

/// A new send from `from` onto channels 3 and 4 of `to`, for a sidechain
/// there: before the fader, so what it's keyed by is as loud whatever the
/// fader does.
#[must_use]
pub fn add_aside(project: &ProjectState, from: TrackId, to: TrackId) -> Edit {
    let to = Destination::Track {
        track: to,
        channels: ASIDE,
    };
    RoutingAction::AddSend {
        send: Send {
            tap: Tap::PreFader,
            ..Send::new(fresh(project), from, to).beside()
        },
    }
    .into()
}

/// Send `id`'s level set to `gain`, brought into range.
#[must_use]
pub fn set_level(id: SendId, gain: f64) -> Edit {
    let gain = if gain.is_nan() { 1.0 } else { gain.clamp(0.0, routing::MAX_GAIN) };
    RoutingAction::SetSendLevel { id, gain }.into()
}

/// Send `id`'s pan set to `pan`, brought into −1 to 1.
#[must_use]
pub fn set_pan(id: SendId, pan: f64) -> Edit {
    let pan = if pan.is_nan() { 0.0 } else { pan.clamp(-1.0, 1.0) };
    RoutingAction::SetSendPan { id, pan }.into()
}

/// A send's level or pan picked or typed (`action`, its own that shows it)
/// as a ride of it while the song plays, `at` seconds in: the control, and
/// what its envelope is to say from here.
/// None where it's a change like any other: the send's track writes nothing,
/// or only while a hand holds on (Touch) and there's no automation to go
/// back to after it.
#[must_use]
pub fn ridden(project: &ProjectState, action: &ProjectAction, at: f64) -> Option<(Address, f64)> {
    let ProjectAction::Routing(action) = action else { return None };
    let (id, parameter, set) = match action {
        RoutingAction::SetSendLevel { id, gain } => (*id, strip::VOLUME, *gain),
        RoutingAction::SetSendPan { id, pan } => (*id, strip::PAN, *pan),
        _ => return None,
    };
    let address = Address::new(Holder::Send(id.0), ParameterId::from(parameter));
    let plays = project.automation.on(&address).is_some_and(|envelope| project.plays(envelope));
    if !modes::is_written(project, &address) || (project.mode_for(&address) == Mode::Touch && !plays) {
        return None;
    }
    // Heard times its envelope, which is to say as much more as its own level
    // was to go up; up from an envelope at silence, all of it. Through its own
    // at silence nothing is heard.
    let own = project.routing.send(id)?.gain;
    match parameter {
        strip::VOLUME if plays => {
            let now = rides::Rides::of(project).at(at);
            let now = now
                .iter()
                .find(|ride| ride.on.1 == Drag::Send(id))
                .map_or(1.0, |ride| ride.envelope);
            let seen = if now > 0.0 { set * now } else { set };
            (own > 0.0).then(|| (address, seen / own))
        }
        _ => Some((address, set)),
    }
}

/// The send muted, or unmuted.
#[must_use]
pub fn toggle_mute(row: &SendRow) -> Edit {
    RoutingAction::SetSendMute {
        id: row.id,
        muted: !row.muted,
    }
    .into()
}

/// The send taken where `tap` says.
#[must_use]
pub fn set_tap(id: SendId, tap: Tap) -> Edit {
    RoutingAction::SetSendTap { id, tap }.into()
}

/// The send taken off, and what only it keyed listening to itself again: a
/// gate that hears a key nothing feeds never opens.
#[must_use]
pub fn remove(project: &ProjectState, id: SendId) -> Edit {
    let let_go = crate::keying::send_gone(project, id);
    if let_go.is_empty() {
        return RoutingAction::RemoveSend { id }.into();
    }
    let removed = ProjectAction::Routing(RoutingAction::RemoveSend { id });
    Edit::Together(std::iter::once(removed).chain(let_go).collect())
}

/// What a tap is called.
#[must_use]
pub fn tap_name(tap: Tap) -> &'static str {
    match tap {
        Tap::PostFader => "After the fader",
        Tap::PreFader => "Before the fader",
        Tap::PreFx => "Before the effects",
    }
}

/// The levels a send's list offers, dB; silence is the last.
const LEVELS: [f64; 9] = [6.0, 3.0, 0.0, -3.0, -6.0, -10.0, -15.0, -20.0, f64::NEG_INFINITY];

/// The pans it offers, percent (left is minus).
const PANS: [f64; 5] = [-100.0, -50.0, 0.0, 50.0, 100.0];

fn levels(row: &SendRow) -> Vec<Row> {
    LEVELS
        .into_iter()
        .map(|db| {
            let gain = 10f64.powf(db / 20.0);
            let label = if db.is_finite() {
                format!("{db:+.0} dB").replace("+0", "0")
            } else {
                "Silent".to_owned()
            };
            Row::Pick {
                label,
                checked: db_label(gain) == db_label(row.gain),
                edit: set_level(row.id, gain),
            }
        })
        .collect()
}

fn pans(row: &SendRow) -> Vec<Row> {
    PANS.into_iter()
        .map(|percent| {
            let label = match percent {
                0.0 => "Centre".to_owned(),
                left if left < 0.0 => format!("{:.0} left", -left),
                right => format!("{right:.0} right"),
            };
            Row::Pick {
                label,
                checked: (row.pan * 100.0).round() == percent,
                edit: set_pan(row.id, percent / 100.0),
            }
        })
        .collect()
}

/// One send's rows: its mute, what its sound has (level, pan, tap), and
/// taking it off.
#[must_use]
pub fn send_rows(project: &ProjectState, row: &SendRow) -> Vec<Row> {
    let mut rows = vec![Row::Pick {
        label: "Muted".into(),
        checked: row.muted,
        edit: toggle_mute(row),
    }];
    if row.audio {
        let holder = parameters::Holder::Send(row.id.0);
        for (label, name) in [
            ("Envelope · Level", parameters::strip::VOLUME),
            ("Envelope · Pan", parameters::strip::PAN),
            ("Envelope · Mute", parameters::strip::MUTE),
        ] {
            rows.push(Row::Sub(
                label.into(),
                crate::passes::envelope_rows(project, parameters::Address::new(holder, name), None),
            ));
        }
        rows.extend([
            Row::Sub(format!("Level: {} dB", db_label(row.gain)), levels(row)),
            Row::Sub("Pan".into(), pans(row)),
            Row::Separator,
            Row::Heading("Taken".into()),
        ]);
        let taps = [Tap::PostFader, Tap::PreFader, Tap::PreFx];
        rows.extend(taps.map(|tap| Row::Pick {
            label: tap_name(tap).into(),
            checked: row.tap == tap,
            edit: set_tap(row.id, tap),
        }));
    }
    rows.extend([
        Row::Separator,
        Row::Pick {
            label: "Remove".into(),
            checked: false,
            edit: remove(project, row.id),
        },
    ]);
    rows
}

/// What a send's own line says: where it goes, its level, and what isn't
/// plain about it.
fn line(row: &SendRow) -> String {
    let level = if row.audio { db_label(row.gain) } else { "MIDI".to_owned() };
    let mut line = format!("{}  {level}", row.name);
    if let Some(onto) = row.onto {
        line.push_str(&format!("  on {}", channels(onto)));
    }
    if row.muted {
        line.push_str("  muted");
    }
    line
}

/// `3/4`, or `3` for one.
#[must_use]
pub fn channels(of: Channels) -> String {
    if of.count == 1 {
        format!("{}", of.start + 1)
    } else {
        format!("{}/{}", of.start + 1, of.start + of.count)
    }
}

/// Whether something already goes from `from` to `to`'s first pair, as a send
/// or as its folder: a second would double it.
fn goes_there(project: &ProjectState, from: TrackId, to: TrackId) -> bool {
    let parent = || project.tracks.get(from).and_then(|track| track.parent);
    project.routing.parent_send(from) && parent() == Some(to) || whole_send(project, from, to).is_some()
}

/// The send of `from`'s sound to `to`'s first pair.
fn whole_send(project: &ProjectState, from: TrackId, to: TrackId) -> Option<&Send> {
    let whole = |send: &&Send| matches!(send.to, Destination::Track { track, channels } if track == to && channels.start == 0);
    project.routing.sends_from(from).filter(whole).find(|send| send.audio.is_some())
}

/// Every track something from `from` could go to, as typing finds them: what
/// other tracks go to first (buses, returns), then folders, then the rest,
/// those that would feed back last. Of two with one name, each says its
/// folder, and the one over it where that's the same too.
pub(crate) fn findable(project: &ProjectState, from: TrackId) -> Vec<Target> {
    let mut targets = targets(project, from);
    let folders: std::collections::BTreeSet<TrackId> = project.tracks.all().iter().filter_map(|track| track.parent).collect();
    targets.sort_by_key(|target| {
        let kind = match target.track {
            bus if project.routing.receives(bus).next().is_some() => 0,
            folder if folders.contains(&folder) => 1,
            _ => 2,
        };
        (target.refused.is_some(), kind)
    });
    say_folders(project, &mut targets);
    targets
}

/// Has every one of `targets` that shares its name say the folder it's in,
/// and those still alike the folder over that, till no two are or there's no
/// folder left: `Room  in Verb, Snare`.
fn say_folders(project: &ProjectState, targets: &mut [Target]) {
    let over = |track: TrackId| project.tracks.get(track).and_then(|track| track.parent);
    let mut folders: Vec<Option<TrackId>> = targets.iter().map(|target| over(target.track)).collect();
    for join in std::iter::once("  in ").chain(std::iter::repeat(", ")) {
        let mut named = std::collections::BTreeMap::<String, u32>::new();
        for target in &*targets {
            *named.entry(target.name.clone()).or_default() += 1;
        }
        let mut said = false;
        for (target, folder) in targets.iter_mut().zip(&mut folders) {
            let alike = named[&target.name] > 1;
            if let Some(track) = folder.filter(|_| alike).and_then(|folder| project.tracks.get(folder)) {
                target.name.push_str(join);
                target.name.push_str(&track.name);
                *folder = track.parent;
                said = true;
            }
        }
        if !said {
            return;
        }
    }
}

/// The row of a track that's refused.
pub(crate) fn refused(target: &Target, why: RoutingError) -> Row {
    match why {
        RoutingError::Feedback { .. } => Row::Dim(format!("{}  would feed back", target.name)),
        why => Row::Dim(format!("{}  {why}", target.name)),
    }
}

/// What typing finds to send strip `track` to, and the tracks `picked` with
/// it: every other track ([`findable`]), ticked when it goes there already.
/// One picked is sent there after the fader at unity, as one step; what goes
/// there already stays as it is, heard again if it was muted.
#[must_use]
pub fn finds(project: &ProjectState, track: TrackId, picked: &[TrackId]) -> Vec<Row> {
    let tracks = crate::output::chosen(track, picked);
    let ids: Vec<SendId> = free_ids(project).take(tracks.len()).collect();
    let sent = |to: TrackId| {
        let actions = tracks.iter().zip(&ids).filter(|(from, _)| **from != to).filter_map(|(&from, &id)| {
            if let Some(muted) = whole_send(project, from, to).filter(|send| send.muted) {
                return Some(
                    RoutingAction::SetSendMute {
                        id: muted.id,
                        muted: false,
                    }
                    .into(),
                );
            }
            let send = || Send::to_track(id, from, to).beside();
            (!goes_there(project, from, to)).then(|| RoutingAction::AddSend { send: send() }.into())
        });
        Edit::Together(actions.collect())
    };
    let rows = findable(project, track).into_iter().map(|target| match target.refused {
        Some(why) if !goes_there(project, track, target.track) => refused(&target, why),
        _ => Row::Pick {
            checked: goes_there(project, track, target.track),
            edit: sent(target.track),
            label: target.name,
        },
    });
    std::iter::once(Row::Heading("Send to".into())).chain(rows).collect()
}

/// Every track a send could go to, as [`track_rows`] lists them.
pub(crate) fn target_rows(project: &ProjectState, from: TrackId, edit: impl Fn(TrackId) -> Edit) -> Vec<Row> {
    track_rows(project, &targets(project, from), &|to| (false, edit(to)))
}

/// `targets` as rows, each checked or not with its edit, those the routing
/// refuses dim, each folder a list of its own (itself first, then what's in
/// it), a long one folded: a song's hundred tracks are a few rows at a time.
pub(crate) fn track_rows(project: &ProjectState, targets: &[Target], pick: &impl Fn(TrackId) -> (bool, Edit)) -> Vec<Row> {
    fn level(project: &ProjectState, targets: &[Target], folder: Option<TrackId>, pick: &impl Fn(TrackId) -> (bool, Edit)) -> Vec<Row> {
        let mut rows = Vec::new();
        for track in project.tracks.all().iter().filter(|track| track.parent == folder) {
            // The track the list is of is no target, but may be a folder of them.
            let own = targets
                .iter()
                .find(|target| target.track == track.id)
                .map(|target| match target.refused {
                    Some(why) => refused(target, why),
                    None => {
                        let (checked, edit) = pick(track.id);
                        let label = target.name.clone();
                        Row::Pick { label, checked, edit }
                    }
                });
            let inside = level(project, targets, Some(track.id), pick);
            if inside.is_empty() {
                rows.extend(own);
            } else {
                rows.push(Row::Sub(track.name.clone(), folded(own.into_iter().chain(inside).collect(), MOST)));
            }
        }
        folded(rows, MOST)
    }
    level(project, targets, None, pick)
}

/// The list strip `track`'s sends section opens: its sends, each with its
/// level, pan, mute and tap; a new one to any track that wouldn't feed back,
/// onto its first pair or its channels 3 and 4; and what it receives. No
/// list in it is longer than [`MOST`] rows.
#[must_use]
pub fn menu(project: &ProjectState, track: TrackId) -> Vec<Row> {
    let list = |rows: &[SendRow]| {
        rows.iter()
            .map(|row| Row::Sub(line(row), send_rows(project, row)))
            .collect::<Vec<Row>>()
    };
    let mut rows = vec![Row::Heading("Sends".into())];
    let sends = out_of(project, track);
    if sends.is_empty() {
        rows.push(Row::Dim("None".into()));
    }
    rows.extend(folded(list(&sends), MOST / 2));
    // The common one or two sends: levels directly off the strip.
    if sends.len() <= 2 {
        for send in sends.iter().filter(|s| s.audio) {
            rows.push(Row::Sub(format!("Level · {}", send.name), levels(send)));
        }
    }
    rows.push(Row::Separator);
    let offered = |rows: Vec<Row>| {
        if rows.is_empty() {
            vec![Row::Dim("No other track".into())]
        } else {
            rows
        }
    };
    rows.push(Row::Sub(
        "Send to".into(),
        offered(target_rows(project, track, |to| add(project, track, to))),
    ));
    rows.push(Row::Sub(
        "Send to channels 3/4, for a sidechain".into(),
        offered(target_rows(project, track, |to| add_aside(project, track, to))),
    ));
    let receives = into(project, track);
    if !receives.is_empty() {
        rows.push(Row::Sub(format!("Receives: {}", receives.len()), folded(list(&receives), MOST)));
    }
    rows
}
