//! The values the old `daw-proto` contract gave this crate ("the facade's
//! terms"), copied here so the reader stands alone: positions, durations,
//! fixed-lane comping, and MIDI channel mapping. (Time signatures, tempo
//! points and the tempo-map engine moved to the `tempo-map` contract.) Copied from
//! `crates/studio-core/proto/daw-proto` (FastTrackStudios/studio main) with
//! only the `facet` derives removed and the parts nothing here reaches
//! left out. The new `track`/`tempo` contracts replace them in step 2.

use std::fmt;

/// Position in seconds (can be negative for pre-roll, count-in, etc.)
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct PositionInSeconds {
    seconds: f64,
}

impl PositionInSeconds {
    /// Create a position from seconds
    pub fn from_seconds(seconds: f64) -> Self {
        Self { seconds }
    }

    /// Get the position in seconds
    pub fn as_seconds(&self) -> f64 {
        self.seconds
    }

    /// Zero position
    pub const ZERO: Self = Self { seconds: 0.0 };
}

impl Default for PositionInSeconds {
    fn default() -> Self {
        Self::ZERO
    }
}

/// Duration in seconds (must be >= 0)
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Duration {
    seconds: f64,
}

impl Duration {
    /// Create a duration from seconds
    ///
    /// # Panics
    /// Panics if seconds is negative
    pub fn from_seconds(seconds: f64) -> Self {
        assert!(seconds >= 0.0, "Duration cannot be negative: {}", seconds);
        Self { seconds }
    }

    /// Get the duration in seconds
    pub fn as_seconds(&self) -> f64 {
        self.seconds
    }
}

/// One stretch of a comp lane, taken from a source lane.
///
/// The wire form of one `LINKEDLANE` line.
#[derive(Clone, Debug, PartialEq)]
pub struct CompArea {
    /// Where the area starts, project time.
    pub start: PositionInSeconds,
    /// Where the area ends, project time.
    pub end: PositionInSeconds,
    /// The lane the audio is taken from.
    pub source_lane: u32,
    /// The comp lane the audio is placed on.
    pub comp_lane: u32,
    /// Crossfade into the area.
    pub fade_in: Duration,
    /// Crossfade out of the area.
    pub fade_out: Duration,
}

/// A track's comping state: `LANEREC` plus its comp areas.
///
/// Read with [`Tracks::comping`](super::Tracks::comping); a separate
/// getter rather than a [`Track`](super::Track) field because on the
/// REAPER backend it costs a state-chunk read, which a bulk track read
/// must never pay.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaneComping {
    /// The lane new recordings land on, when one is pinned.
    pub record_lane: Option<u32>,
    /// The comping lane — the active comp.
    pub comp_lane: Option<u32>,
    /// The comping lane before the current one.
    pub last_comp_lane: Option<u32>,
    /// Every comp area on the track, in file order.
    pub areas: Vec<CompArea>,
}

impl LaneComping {
    /// The comps this state describes, one per comp lane, ascending.
    ///
    /// A lane is a comp when an area targets it or `LANEREC` names it
    /// (current or previous comping lane). `lane_names` is the track's
    /// lane-name list; a lane past its end is named the way REAPER names
    /// an unnamed lane, by its 1-based number.
    pub fn comps(&self, lane_names: &[String]) -> Vec<Comp> {
        let mut lanes: Vec<u32> = self.areas.iter().map(|a| a.comp_lane).collect();
        lanes.extend(self.comp_lane);
        lanes.extend(self.last_comp_lane);
        lanes.sort_unstable();
        lanes.dedup();
        lanes
            .into_iter()
            .map(|lane| Comp {
                lane,
                name: lane_names.get(lane as usize).cloned().unwrap_or_else(|| (lane + 1).to_string()),
                is_active: self.comp_lane == Some(lane),
                areas: self.areas.iter().filter(|a| a.comp_lane == lane).cloned().collect(),
            })
            .collect()
    }
}

/// A named comp: a lane whose content is chosen from the other lanes.
#[derive(Clone, Debug, PartialEq)]
pub struct Comp {
    /// The comp's lane.
    pub lane: u32,
    /// The comp's name — the lane's name.
    pub name: String,
    /// Whether this is the comping lane (`LANEREC`'s second field).
    pub is_active: bool,
    /// The comp's areas, in file order.
    pub areas: Vec<CompArea>,
}

#[cfg(test)]
mod comping_tests {
    use super::*;

    fn area(comp_lane: u32, source_lane: u32) -> CompArea {
        CompArea {
            start: PositionInSeconds::from_seconds(1.0),
            end: PositionInSeconds::from_seconds(2.0),
            source_lane,
            comp_lane,
            fade_in: Duration::from_seconds(0.01),
            fade_out: Duration::from_seconds(0.01),
        }
    }

    #[test]
    fn comps_are_the_lanes_areas_point_at_plus_the_comping_lanes() {
        let comping = LaneComping {
            record_lane: None,
            comp_lane: Some(0),
            last_comp_lane: Some(1),
            areas: vec![area(0, 4), area(1, 4), area(0, 3)],
        };
        let names = vec!["Custom Lane Name".to_string(), "C1".to_string()];
        let comps = comping.comps(&names);
        assert_eq!(comps.len(), 2);
        assert_eq!(comps[0].lane, 0);
        assert_eq!(comps[0].name, "Custom Lane Name");
        assert!(comps[0].is_active);
        assert_eq!(comps[0].areas.len(), 2);
        assert_eq!(comps[1].lane, 1);
        assert_eq!(comps[1].name, "C1");
        assert!(!comps[1].is_active);
        assert_eq!(comps[1].areas, vec![area(1, 4)]);
    }

    #[test]
    fn a_fresh_comp_with_no_areas_is_still_listed_by_its_number() {
        let comping = LaneComping {
            comp_lane: Some(2),
            ..Default::default()
        };
        let comps = comping.comps(&[]);
        assert_eq!(comps.len(), 1);
        assert_eq!(comps[0].name, "3");
        assert!(comps[0].areas.is_empty());
    }
}

/// Fixed-lane display mode (REAPER 7's lane-button cycle:
/// show-one-lane → small lanes → big lanes).
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaneDisplay {
    /// All lanes visible, compact rows.
    #[default]
    Small = 0,
    /// All lanes visible, each at full item height.
    Big = 1,
    /// Only the playing lane is shown, full height.
    One = 2,
}

/// MIDI source-channel selection for a route.
#[repr(C, u8)]
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MidiSourceChannel {
    /// Forward all MIDI channels.
    #[default]
    All,
    /// Forward only a specific 1-based MIDI channel.
    Channel(u8),
}

/// MIDI destination-channel remapping for a route.
#[repr(C, u8)]
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MidiDestinationChannel {
    /// Preserve the original MIDI channel.
    #[default]
    Original,
    /// Force output to a specific 1-based MIDI channel.
    Channel(u8),
}

/// Typed MIDI channel mapping for REAPER's MIDI send flags.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MidiChannelMapping {
    /// Source MIDI channel filter.
    pub source: MidiSourceChannel,
    /// Destination MIDI channel remapping.
    pub destination: MidiDestinationChannel,
}
