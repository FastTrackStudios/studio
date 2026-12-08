//! What an offline block keeps: DSP that runs once over a track's whole
//! audio, like ARA, and leaves raw automation behind (`signal-dsp`'s
//! `offline` runs it; the values are here because they are saved with the
//! block).
//!
//! - an [`Analysis`]: either **lanes** (a [`Curve`] on each of the
//!   block's own parameters) or static **values** (an alignment), with
//!   what it was made from, so an edit upstream marks it stale;
//! - who plays the lanes ([`Playback`]): the host, as its own automation
//!   of the block's parameters, or Signal itself against the transport.
//!
//! Moved from `signal-dsp` (`offline/mod.rs`), as it was; reading a curve
//! at a time (`value_at`, the audio thread's cursor) stays there, because
//! it needs a fused multiply-add a contract doesn't have.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The names of Signal's offline blocks.
pub const OFFLINE_BLOCKS: [&str; 2] = ["level", "align"];

/// How a block kind runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Processes what arrives, live.
    Realtime,
    /// Analysed once; its apply stage plays the result.
    Offline,
}

impl Mode {
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Realtime => "realtime",
            Self::Offline => "offline",
        }
    }
}

/// The mode of Signal's block `name`.
#[must_use]
pub fn mode_of(name: &str) -> Mode {
    if OFFLINE_BLOCKS.contains(&name) {
        Mode::Offline
    } else {
        Mode::Realtime
    }
}

/// A span of the song, project seconds: `[from, to)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Range {
    pub from: f64,
    pub to: f64,
}

impl Range {
    #[must_use]
    pub const fn new(from: f64, to: f64) -> Self {
        Self { from, to }
    }

    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.from < other.to && other.from < self.to
    }

    /// The smallest range holding both.
    #[must_use]
    pub const fn union(&self, other: &Self) -> Self {
        Self::new(self.from.min(other.from), self.to.max(other.to))
    }
}

/// A lane: breakpoints `(seconds, plain value)`, time-sorted, ramping
/// linearly between, held before the first and after the last. A step is
/// two points a hair apart ([`EDGE_S`]), so a host's linear lane and the
/// graph's own playback draw the same thing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Curve(pub Vec<(f64, f32)>);

/// How far before a step its pre-step point sits: the dsp crate's
/// composite uses the same, so a step lands where the composite has it.
pub const EDGE_S: f64 = 1e-4;

impl Curve {
    #[must_use]
    pub fn points(&self) -> &[(f64, f32)] {
        &self.0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The first breakpoint after `t`.
    #[must_use]
    pub fn next_after(&self, t: f64) -> Option<f64> {
        let at = self.0.partition_point(|p| p.0 <= t);
        self.0.get(at).map(|p| p.0)
    }

    /// `self` with `[range)` replaced by `part`'s points there.
    #[must_use]
    pub fn spliced(&self, range: Range, part: &Self) -> Self {
        let mut out: Vec<(f64, f32)> = self
            .0
            .iter()
            .filter(|p| p.0 < range.from || p.0 >= range.to)
            .copied()
            .chain(part.0.iter().filter(|p| p.0 >= range.from && p.0 < range.to).copied())
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self(out)
    }
}

/// Where an offline block's analysis stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Never analysed: the apply stage plays its parameters' own values.
    #[default]
    None,
    /// Made from the audio as it is.
    Fresh,
    /// The audio arriving changed since (an edit upstream, a block before
    /// it): what plays is the old result until it is analysed again.
    Stale,
    /// Being analysed (or, in another DAW, captured while the song plays).
    Running,
}

impl State {
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Fresh => "fresh",
            Self::Stale => "stale",
            Self::Running => "running",
        }
    }
}

/// Who plays an offline block's lanes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Playback {
    /// The host, as its own automation of the FX's parameters
    /// (`host-automation/1`).
    Host,
    /// Signal, against the transport: a host without the extension.
    #[default]
    #[serde(rename = "self")]
    Signal,
}

impl Playback {
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Signal => "self",
        }
    }
}

/// An offline block's result and what it was made from: kept in its
/// [`Block`](crate::Block), so it saves with the preset and
/// survives a rebuild.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Analysis {
    #[serde(default)]
    pub state: State,
    /// The span analysed, project seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
    /// When, Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    /// The host's revision of the audio it was made from (Studio: the
    /// track's render fingerprint): a different one now means stale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<String>,
    #[serde(default)]
    pub playback: Playback,
    /// The block's lanes, by parameter id, in plain units.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lanes: BTreeMap<String, Curve>,
    /// Static values by parameter id (an alignment), and what an analysis
    /// keeps for a later one over part of the song (a leveler's target).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, f64>,
    /// Where the audio changed since (stale), to analyse again first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stale: Vec<Range>,
    /// Where the user redrew a lane in the host, by parameter id: kept
    /// through a new analysis unless they say otherwise.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub edited: BTreeMap<String, Vec<Range>>,
}

impl Analysis {
    /// The audio arriving changed over `range`: stale there.
    pub fn mark_stale(&mut self, range: Range) {
        if self.state == State::None {
            return;
        }
        self.state = State::Stale;
        let merged = self.stale.iter().filter(|r| r.overlaps(&range)).fold(range, |acc, r| acc.union(r));
        self.stale.retain(|r| !r.overlaps(&range));
        self.stale.push(merged);
        self.stale.sort_by(|a, b| a.from.total_cmp(&b.from));
    }

    /// The host says the audio is now at `revision`: stale over
    /// `changed` (the whole analysed range when it can't say) if that is
    /// not what it was made from.
    pub fn check_source(&mut self, revision: &str, changed: Option<Range>) {
        if self.source_revision.as_deref() == Some(revision) {
            return;
        }
        if let Some(r) = changed.or(self.range) {
            self.mark_stale(r);
        }
    }

    /// The user redrew `param` over `range`.
    pub fn mark_edited(&mut self, param: &str, range: Range) {
        let spans = self.edited.entry(param.into()).or_default();
        let merged = spans.iter().filter(|r| r.overlaps(&range)).fold(range, |acc, r| acc.union(r));
        spans.retain(|r| !r.overlaps(&range));
        spans.push(merged);
    }
}
