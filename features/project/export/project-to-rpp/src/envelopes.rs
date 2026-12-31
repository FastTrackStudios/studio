//! A track's envelopes and automation items as REAPER writes them: the
//! import's table (`rpp-to-project`'s README, #1127) read backwards, so
//! what's written reads back as the same envelopes.
//!
//! - **Which chunk:** the track's volume, pan and width after its effects
//!   (`VOLENV2`, `PANENV2`, `WIDTHENV2`) and before them (`VOLENV`,
//!   `PANENV`, `WIDTHENV`), its mute (`MUTEENV`), its trim volume
//!   (`VOLENV3`), and one kept by REAPER's name (`other/<CHUNK>`) under it.
//! - **Values:** a mute and a pan turned back over (REAPER's mute 1 plays,
//!   its pan 1 is hard left); a volume's gains as they are, `VOLTYPE 1`
//!   where they're joined along the fader.
//! - **State:** `ACT` (not bypassed), `VIS`, `ARM`, `LANEHEIGHT`,
//!   `DEFSHAPE`; each point's shape and bezier tension.
//! - **Automation items:** `POOLEDENVINST` on the envelope, the pools as
//!   the project's `<POOLEDENV>` blocks (an item's place in quarter notes
//!   through the tempo map, a pool's curve in quarter notes at the first
//!   tempo, so an item where the tempo is another plays it at that one; a fader-scaled volume pool's gains as fader positions,
//!   the baseline as REAPER's centre).
//!
//! - **The master's** volume, pan, width and trim volume (`MASTERVOLENV2`,
//!   `MASTERPANENV2`, `MASTERWIDTHENV2`, `MASTERVOLENV3`, in the project,
//!   as REAPER saves them) and **an item's** volume, pan and
//!   mute (`VOLENV`, `PANENV`, `MUTEENV` in the item, timed from its start).
//!
//! - **One timed in beats** is written in seconds ([`in_seconds`]), as
//!   REAPER keeps every envelope: where its points play now. It reads back
//!   as one timed in seconds, so a later tempo change no longer moves it.
//!   Its automation items go with it, their pools' curves in quarter notes
//!   as REAPER keeps them. A pool that an envelope timed in seconds plays
//!   too can only be written one way: then it's listed.
//!
//! A send's envelopes are written with its send (`sends`), an effect
//! parameter's with its effect (`effects`).

use std::{borrow::Cow, collections::BTreeMap};

use automation::{AutomationAction, AutomationItems, Envelope, EnvelopeId, EnvelopeTime, Target};
use parameters::{Address, Holder, strip};
use project::ProjectState;
use rpp::types::RppSerialize;
use rpp::types::envelope::{AutomationItem as Placed, Envelope as Chunk, EnvelopePoint, EnvelopePointShape, PooledEnvelope};
use track::TrackId;

/// `project` with its envelopes timed in beats timed in seconds, each point
/// where the engine plays it (through the tempo map, by the contract's own
/// conversion), and the automation items on them with their pools. One whose
/// pool an envelope timed in seconds plays too stays in beats, and so is
/// listed: the pool's curve can't count both.
pub(crate) fn in_seconds(project: &ProjectState) -> Cow<'_, ProjectState> {
    let mut timed = Cow::Borrowed(project);
    let mut moved = Vec::new();
    for envelope in project.automation.envelopes() {
        if envelope.time == EnvelopeTime::Seconds || !plays_only_beats(project, envelope) {
            continue;
        }
        let action = AutomationAction::SetEnvelopeTime {
            id: envelope.id,
            time: EnvelopeTime::Seconds,
            tempo: project.tempo.clone(),
        };
        // Refused, it stays in beats: listed, never written wrong.
        if let Ok(automation) = timed.automation.apply(&action) {
            timed.to_mut().automation = automation;
            moved.push(envelope.id);
        }
    }
    if project.automation_items.items().iter().any(|item| moved.contains(&item.envelope)) {
        timed.to_mut().automation_items = items_in_seconds(project, &moved);
    }
    timed
}

/// Whether every pool `envelope`'s items play is played on beats alone.
fn plays_only_beats(project: &ProjectState, envelope: &Envelope) -> bool {
    let items = &project.automation_items;
    items.on(envelope.id).all(|item| {
        items
            .items()
            .iter()
            .filter(|other| other.pool == item.pool)
            .filter_map(|other| project.automation.get(other.envelope))
            .all(|on| on.time == EnvelopeTime::Beats)
    })
}

/// The project's automation items with those on `envelopes` (timed in
/// beats) in seconds: an item where it plays, and its pool's curve at the
/// first tempo, which is how [`pools`] turns every pool into REAPER's
/// quarter notes: a beat stays that beat.
fn items_in_seconds(project: &ProjectState, envelopes: &[EnvelopeId]) -> AutomationItems {
    let items = &project.automation_items;
    let seconds = |beats: f64| project.tempo.seconds_at(time::Beats(beats)).0;
    let bpm = project.tempo.tempo_at(time::Seconds(0.0));
    let at_first_tempo = |beats: f64| beats * 60.0 / bpm;
    let placed: Vec<_> = items
        .items()
        .iter()
        .map(|item| {
            if !envelopes.contains(&item.envelope) {
                return item.clone();
            }
            let at = seconds(item.at);
            automation::AutomationItem {
                at,
                length: seconds(item.at + item.length) - at,
                offset: at_first_tempo(item.offset),
                transition: seconds(item.at + item.transition) - at,
                ..item.clone()
            }
        })
        .collect();
    let on_beats = |pool: &automation::Pool| {
        items
            .items()
            .iter()
            .any(|item| item.pool == pool.id && envelopes.contains(&item.envelope))
    };
    let pools = items.pools().iter().map(|pool| {
        if !on_beats(pool) {
            return pool.clone();
        }
        automation::Pool {
            length: at_first_tempo(pool.length),
            points: pool
                .points
                .iter()
                .map(|point| curve::Point {
                    at: at_first_tempo(point.at),
                    ..*point
                })
                .collect(),
            ..pool.clone()
        }
    });
    AutomationItems::from_parts(pools, placed)
}

/// The chunk `envelope` is written as on track `track`, if it's one of the
/// track's own that can be.
pub(crate) fn chunk_of(track: TrackId, envelope: &Envelope) -> Option<String> {
    if envelope.time != EnvelopeTime::Seconds {
        return None;
    }
    if envelope.target == Address::new(Holder::Track(track.0), strip::TRIM_VOLUME) {
        return Some("VOLENV3".into());
    }
    if envelope.target.holder != Holder::Track(track.0) {
        return None;
    }
    Some(
        match Target::from_address(&envelope.target)? {
            Target::Volume(_) => "VOLENV2",
            Target::VolumePreFx(_) => "VOLENV",
            Target::Pan(_) => "PANENV2",
            Target::PanPreFx(_) => "PANENV",
            Target::Width(_) => "WIDTHENV2",
            Target::WidthPreFx(_) => "WIDTHENV",
            Target::Mute(_) => "MUTEENV",
            Target::Other { name, .. } => return Some(name),
            _ => return None,
        }
        .into(),
    )
}

/// The chunk the master's envelope `envelope` is written as, if it's one
/// of the master's that can be (in the project, beside its tempo map).
pub(crate) fn master_chunk_of(envelope: &Envelope) -> Option<&'static str> {
    if envelope.time != EnvelopeTime::Seconds {
        return None;
    }
    if envelope.target.holder == Holder::Master {
        if envelope.target == Address::new(Holder::Master, strip::TRIM_VOLUME) {
            return Some("MASTERVOLENV3");
        }
        if envelope.target == Address::new(Holder::Master, strip::WIDTH) {
            return Some("MASTERWIDTHENV2");
        }
    }
    match Target::from_address(&envelope.target)? {
        Target::MasterVolume => Some("MASTERVOLENV2"),
        Target::MasterPan => Some("MASTERPANENV2"),
        _ => None,
    }
}

/// The item an envelope belongs to and the chunk it's written as in that
/// item (its playing take's, as REAPER keeps them), if it's one that can be.
pub(crate) fn item_chunk_of(envelope: &Envelope) -> Option<(item::ItemId, &'static str)> {
    if envelope.time != EnvelopeTime::Seconds {
        return None;
    }
    match Target::from_address(&envelope.target)? {
        Target::ItemVolume(item) => Some((item, "VOLENV")),
        Target::ItemPan(item) => Some((item, "PANENV")),
        Target::ItemMute(item) => Some((item, "MUTEENV")),
        _ => None,
    }
}

/// Each item's envelopes that can be written, by their chunks.
pub(crate) type ItemChunks<'p> = BTreeMap<item::ItemId, Vec<(&'static str, &'p Envelope)>>;

pub(crate) fn item_chunks(project: &ProjectState) -> ItemChunks<'_> {
    let mut chunks = ItemChunks::new();
    for envelope in project.automation.envelopes() {
        if let Some((item, name)) = item_chunk_of(envelope) {
            chunks.entry(item).or_default().push((name, envelope));
        }
    }
    chunks
}

/// A point's value as REAPER's chunk `chunk` holds it: the import's
/// turn-overs undone (each is its own inverse).
fn written_value(chunk: &str, value: f64) -> f64 {
    match chunk {
        "MUTEENV" | "MUTEENV2" | "AUXMUTEENV" | "HWMUTEENV" => 1.0 - value.clamp(0.0, 1.0),
        "PANENV" | "PANENV2" | "AUXPANENV" | "HWPANENV" | "MASTERPANENV2" => -value,
        _ => value,
    }
}

fn shape(shape: curve::Shape) -> EnvelopePointShape {
    EnvelopePointShape::from(shape.to_reaper())
}

/// A point as a `PT` line holds it. A bezier tension is its seventh field,
/// so the three before it are written too, as REAPER writes them: the
/// fourth 1 (`PT 2 0.5 5 1 0 0 -0.6`, a point REAPER saved; with 0 there,
/// REAPER plays the curve differently near its point).
fn point(at: f64, value: f64, point_shape: curve::Shape, tension: f64) -> EnvelopePoint {
    let curved = tension != 0.0;
    EnvelopePoint {
        position: at,
        value,
        shape: shape(point_shape),
        time_sig: curved.then_some(1),
        selected: curved.then_some(false),
        unknown_field_6: curved.then_some(0),
        bezier_tension: curved.then_some(tension),
    }
}

/// Quarter notes from `at` seconds for `length` more, through the tempo map.
fn quarters_between(project: &ProjectState, at: f64, length: f64) -> f64 {
    let quarters = |seconds: f64| project.tempo.beats_at(time::Seconds(seconds)).0;
    quarters(at + length) - quarters(at)
}

/// Seconds as quarter notes at `bpm`, as the import reads them back.
fn quarters(seconds: f64, bpm: f64) -> f64 {
    if bpm > 0.0 { seconds * bpm / 60.0 } else { seconds }
}

/// `envelope` as chunk `name` at `indent` (a track's: four spaces), its
/// automation items with it (numbered from `first_instance`), at the
/// project's first tempo `bpm`.
pub(crate) fn chunk(project: &ProjectState, envelope: &Envelope, name: &str, first_instance: &mut i32, bpm: f64, indent: &str) -> String {
    let items = project.automation_items.on(envelope.id).map(|item| {
        *first_instance += 1;
        Placed {
            pool_index: i32::try_from(item.pool.0).unwrap_or(i32::MAX),
            position: item.at,
            length: item.length,
            start_offset: item.offset,
            play_rate: item.rate,
            selected: false,
            // Ours is the curve's bottom, REAPER's its centre.
            baseline: item.baseline + item.amplitude / 2.0,
            amplitude: item.amplitude,
            loop_enabled: item.loops,
            position_qn: quarters_between(project, 0.0, item.at),
            length_qn: quarters_between(project, item.at, item.length),
            instance_index: *first_instance,
            muted: item.muted,
            start_offset_qn: quarters(item.offset, bpm),
            transition_time: item.transition,
            volume_envelope_max: 0,
        }
    });
    let written = Chunk {
        envelope_type: name.to_owned(),
        guid: format!("{{00000000-0000-0000-0000-{:012X}}}", envelope.id.0),
        active: !envelope.bypassed,
        visible: envelope.visible,
        show_in_lane: true,
        lane_height: envelope.height.map_or(0, |height| i32::try_from(height).unwrap_or(i32::MAX)),
        armed: envelope.armed,
        default_shape: envelope.default_shape.to_reaper(),
        fader_scaled: envelope.scaling == curve::Scaling::Fader,
        points: envelope
            .points
            .iter()
            .map(|p| point(p.at, written_value(name, p.value), p.shape, p.tension))
            .collect(),
        automation_items: items.collect(),
        extension_data: Vec::new(),
        receive: None,
        hardware_output: None,
    };
    let mut text = String::new();
    written.write_rpp(&mut text, indent);
    text
}

/// The project's automation pools as `<POOLEDENV>` blocks: times in
/// quarter notes at `bpm`; a pool whose items all sit on fader-scaled
/// volume envelopes holds fader positions (0 to 1 up to +6 dB), as REAPER
/// keeps it and the import turns into gains.
pub(crate) fn pools(project: &ProjectState, bpm: f64) -> String {
    let top = curve::gain_fader(2.0);
    let mut text = String::new();
    for pool in project.automation_items.pools() {
        let mut on = project
            .automation_items
            .items()
            .iter()
            .filter(|item| item.pool == pool.id)
            .filter_map(|item| project.automation.get(item.envelope));
        let faded_volume = |envelope: &Envelope| {
            envelope.scaling == curve::Scaling::Fader && envelope.target.parameter == parameters::ParameterId::Name(strip::VOLUME.into())
        };
        let as_fader = on.next().is_some_and(|first| faded_volume(first) && on.all(faded_volume));
        let block = PooledEnvelope {
            id: i32::try_from(pool.id.0).unwrap_or(i32::MAX),
            name: String::new(),
            source_length: quarters(pool.length, bpm),
            points: pool
                .points
                .iter()
                .map(|p| {
                    let value = if as_fader && top > 0.0 {
                        curve::gain_fader(p.value) / top
                    } else {
                        p.value
                    };
                    point(quarters(p.at, bpm), value, p.shape, p.tension)
                })
                .collect(),
            other: Vec::new(),
        };
        text.push_str(&block.to_string());
    }
    text
}

/// The `AUTOMODE` number of a track's mode (the import's table, backwards);
/// none for one REAPER hasn't (`Off`: its envelopes are bypassed instead).
pub(crate) fn automode(mode: automation::Mode) -> Option<i32> {
    use automation::Mode;
    Some(match mode {
        Mode::TrimRead => 0,
        Mode::Read => 1,
        Mode::Touch => 2,
        Mode::Write => 3,
        Mode::Latch => 4,
        Mode::LatchPreview => 5,
        Mode::Off => return None,
    })
}
