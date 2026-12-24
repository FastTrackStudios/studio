//! How an edit stands: how far every event plays from its line
//! ([`Timing`]), the places worth a listen, worst first ([`Judged`]), and
//! what a request would come to before it is made ([`Previewed`]).

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use item::ItemAction;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{ClassLabel, EventId, Report};

/// How far some events play from their lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Timing {
    /// Events measured: those that play and move on their own (a grace
    /// note rides another).
    pub events: u32,
    /// The middle of them, late positive, ms: how far behind the lines the
    /// playing sits as a whole.
    pub lean_ms: f64,
    /// How far off, whichever way: on average, half of them within, 95 of
    /// a hundred within, and the furthest, ms.
    pub average_ms: f64,
    pub half_within_ms: f64,
    pub most_within_ms: f64,
    pub worst_ms: f64,
    /// How many are within 3 ms and within 10 ms of their lines.
    pub on_line: u32,
    pub near_line: u32,
}

impl Timing {
    /// Of each event's distance from its line, ms, late positive.
    #[must_use]
    pub fn of(off_ms: &[f64]) -> Timing {
        if off_ms.is_empty() {
            return Timing::default();
        }
        let mut signed = off_ms.to_vec();
        signed.sort_by(f64::total_cmp);
        let mut far: Vec<f64> = off_ms.iter().map(|o| o.abs()).collect();
        far.sort_by(f64::total_cmp);
        let at = |share: f64| far[((far.len() - 1) as f64 * share) as usize];
        let within = |ms: f64| u32::try_from(far.partition_point(|o| *o <= ms)).unwrap_or(u32::MAX);
        Timing {
            events: u32::try_from(far.len()).unwrap_or(u32::MAX),
            lean_ms: signed[signed.len() / 2],
            average_ms: far.iter().sum::<f64>() / far.len() as f64,
            half_within_ms: at(0.5),
            most_within_ms: at(0.95),
            worst_ms: at(1.0),
            on_line: within(3.0),
            near_line: within(10.0),
        }
    }
}

/// Why a place is worth a listen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpotKind {
    /// The edit plays nothing here while the recording does.
    Gap,
    /// An event's sound has gone.
    Lost,
    /// An event sounds twice.
    Doubled,
    /// An event plays far from its line.
    Off,
    /// Moved so far that it may have gone to the wrong line.
    FarMove,
    /// A slice drawn out or pressed together to be heard.
    Stretched,
    /// Two lines were as near: it may belong on the other.
    Choice,
    /// The detector wasn't sure this was struck.
    Unsure,
}

/// A place with no hit of its own (a gap, a slice drawn out) heard and kept
/// as it is: not listed again while it stays where it was. A hit's place is
/// accepted by approving the hit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Accepted {
    pub kind: SpotKind,
    /// Where it was heard, project seconds.
    pub at: f64,
}

impl Accepted {
    /// How far a place may have moved and still be the one heard, s.
    const NEAR: f64 = 0.005;

    /// Whether `spot` is the place accepted.
    #[must_use]
    pub fn is(&self, spot: &Spot) -> bool {
        spot.event.is_none()
            && self.same(&Accepted {
                kind: spot.kind,
                at: spot.at,
            })
    }

    /// Whether they are one place.
    #[must_use]
    pub fn same(&self, other: &Accepted) -> bool {
        self.kind == other.kind && (self.at - other.at).abs() < Accepted::NEAR
    }
}

/// One place worth a listen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Spot {
    pub kind: SpotKind,
    /// Where it is now, project seconds.
    pub at: f64,
    /// The same, as bar, beat and hundredths: `118.4.25`.
    pub count: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<EventId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<ClassLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<TrackId>,
    /// How much: ms off, moved or silent; how fast a slice plays (1: as
    /// recorded); how sure the detector was.
    pub amount: f64,
    /// How much it matters against the others, 0..1: the list's order.
    pub weight: f64,
    /// The other line it could go to, project seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<f64>,
    /// What there is to say of it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// An edit judged.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Judged {
    pub timing: Timing,
    pub classes: BTreeMap<ClassLabel, Timing>,
    /// Places worth a listen, the worst first, as many as asked for.
    pub spots: Vec<Spot>,
    /// How many of each kind there are in all.
    pub counts: BTreeMap<SpotKind, u32>,
}

/// Where an event is and where a request would have it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Moved {
    pub id: EventId,
    pub class: ClassLabel,
    /// Project seconds; none: its sound is gone.
    pub from: Option<f64>,
    pub to: Option<f64>,
}

/// What a request would come to; nothing is changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Previewed {
    pub report: Report,
    pub before: Timing,
    pub after: Timing,
    /// The events it would move, the furthest when there are more than were
    /// asked for, in the order recorded.
    pub moves: Vec<Moved>,
    /// Places worth a listen once made, the worst first.
    pub spots: Vec<Spot>,
    pub counts: BTreeMap<SpotKind, u32>,
    /// What it would do to the items, when asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemAction>,
}
