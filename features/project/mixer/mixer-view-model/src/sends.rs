//! A strip's sends: every way out of its track and into it, as rows
//! ([`out_of`], [`into`]), what each gesture on one asks for, and the list
//! its sends section opens ([`menu`]).
//!
//! - [`SendRow`]: one send as either end shows it: the other end's name and
//!   colour, its level, pan, mute and tap, and whether it's a key (it lands
//!   past the track's first pair, where a plug-in's sidechain listens).
//! - [`targets`]: where a new send may go, each with why it's refused: the
//!   routing's own rule asked beforehand, so a loop is dim, not an error.
//! - The gestures are one action each, as the contract has them
//!   (`routing.*`): the same an agent sends.

use project::ProjectState;
use routing::{Channels, Destination, RoutingAction, RoutingError, Send, SendId, Tap};
use track::TrackId;

use crate::list::Row;
use crate::{Edit, db_label};

/// The channels a key lands on: the second pair, REAPER's 3/4.
pub const KEY: Channels = Channels { start: 2, count: 2 };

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
    /// It lands past the track's first pair: a key, for the sidechain of an
    /// effect there.
    pub key: bool,
}

/// `Outputs 3/4`, or `Output 3` for one.
fn outputs(channels: Channels) -> String {
    if channels.count == 1 {
        format!("Output {}", channels.start + 1)
    } else {
        format!("Outputs {}/{}", channels.start + 1, channels.start + channels.count)
    }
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
        key: matches!(send.to, Destination::Track { .. }) && landing.start >= KEY.start,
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
    project
        .tracks
        .all()
        .iter()
        .filter(|track| track.id != from)
        .map(|track| {
            let add = RoutingAction::AddSend {
                send: Send::to_track(id, from, track.id),
            };
            Target {
                track: track.id,
                name: track.name.clone(),
                refused: project.routing.apply(&project.tracks, &add).err(),
            }
        })
        .collect()
}

/// An id no send has.
fn fresh(project: &ProjectState) -> SendId {
    SendId(
        project
            .routing
            .sends()
            .iter()
            .map(|send| send.id.0)
            .max()
            .map_or(1, |most| most + 1),
    )
}

/// A new send from `from` to `to`, post-fader, at unity.
#[must_use]
pub fn add(project: &ProjectState, from: TrackId, to: TrackId) -> Edit {
    RoutingAction::AddSend {
        send: Send::to_track(fresh(project), from, to),
    }
    .into()
}

/// A new send from `from` keying `to`: before the fader, onto its channels
/// 3 and 4, so its level is the key's whatever the fader does.
#[must_use]
pub fn add_key(project: &ProjectState, from: TrackId, to: TrackId) -> Edit {
    let to = Destination::Track { track: to, channels: KEY };
    RoutingAction::AddSend {
        send: Send {
            tap: Tap::PreFader,
            ..Send::new(fresh(project), from, to)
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

/// The send taken off.
#[must_use]
pub fn remove(id: SendId) -> Edit {
    RoutingAction::RemoveSend { id }.into()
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

/// One send's rows: its mute, level, pan and tap, and taking it off.
fn send_rows(row: &SendRow) -> Vec<Row> {
    let mut rows = vec![
        Row::Pick {
            label: "Muted".into(),
            checked: row.muted,
            edit: toggle_mute(row),
        },
        Row::Sub(format!("Level: {} dB", db_label(row.gain)), levels(row)),
        Row::Sub("Pan".into(), pans(row)),
        Row::Separator,
        Row::Heading("Taken".into()),
    ];
    rows.extend([Tap::PostFader, Tap::PreFader, Tap::PreFx].map(|tap| Row::Pick {
        label: tap_name(tap).into(),
        checked: row.tap == tap,
        edit: set_tap(row.id, tap),
    }));
    rows.extend([
        Row::Separator,
        Row::Pick {
            label: "Remove".into(),
            checked: false,
            edit: remove(row.id),
        },
    ]);
    rows
}

/// What a send's own line says: where it goes, its level, and what isn't
/// plain about it.
fn line(row: &SendRow) -> String {
    let mut line = format!("{}  {}", row.name, db_label(row.gain));
    if row.key {
        line.push_str("  key");
    }
    if row.muted {
        line.push_str("  muted");
    }
    line
}

/// Every track a send could go to, those the routing refuses dim, each
/// folder a list of its own (itself first, then what's in it): a song's
/// hundred tracks are a few rows at a time.
fn target_rows(project: &ProjectState, from: TrackId, edit: impl Fn(TrackId) -> Edit) -> Vec<Row> {
    fn level(project: &ProjectState, targets: &[Target], folder: Option<TrackId>, edit: &impl Fn(TrackId) -> Edit) -> Vec<Row> {
        let here = project.tracks.all().iter().filter(|track| track.parent == folder);
        here.flat_map(|track| {
            // The track the send is from is no target, but may be a folder of them.
            let own = targets.iter().find(|target| target.track == track.id).map(|target| {
                let label = target.name.clone();
                match target.refused {
                    Some(RoutingError::Feedback { .. }) => Row::Dim(format!("{label}  would feed back")),
                    Some(why) => Row::Dim(format!("{label}  {why}")),
                    None => Row::Pick {
                        label,
                        checked: false,
                        edit: edit(track.id),
                    },
                }
            });
            let inside = level(project, targets, Some(track.id), edit);
            if inside.is_empty() {
                own.into_iter().collect()
            } else {
                vec![Row::Sub(track.name.clone(), own.into_iter().chain(inside).collect())]
            }
        })
        .collect()
    }
    level(project, &targets(project, from), None, &edit)
}

/// The list strip `track`'s sends section opens: its sends, each with its
/// level, pan, mute and tap; a new one to any track that wouldn't feed back,
/// plain or as a key; and what it receives.
#[must_use]
pub fn menu(project: &ProjectState, track: TrackId) -> Vec<Row> {
    let list = |rows: Vec<SendRow>| rows.into_iter().map(|row| Row::Sub(line(&row), send_rows(&row)));
    let mut rows = vec![Row::Heading("Sends".into())];
    let sends = out_of(project, track);
    if sends.is_empty() {
        rows.push(Row::Dim("None".into()));
    }
    rows.extend(list(sends));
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
        "Key a track's sidechain".into(),
        offered(target_rows(project, track, |to| add_key(project, track, to))),
    ));
    let receives = into(project, track);
    if !receives.is_empty() {
        rows.extend([Row::Separator, Row::Heading("Receives".into())]);
        rows.extend(list(receives));
    }
    rows
}
