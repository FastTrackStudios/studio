//! Several items in one editor (#842): the ones the arrangement has
//! selected. One is in front and edited; the others are drawn dim behind
//! it, and edited with it when the panel's dial says together.

use alloc::{collections::BTreeSet, string::String, vec::Vec};

use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Dial, MidiView};

/// What a press on an item in the panel does ([`Dial::ItemsPress`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ItemPress {
    /// It comes to the front.
    #[default]
    Focus,
    /// The selected notes go to it.
    Move,
    /// A copy of the selected notes goes to it.
    Copy,
}

pub(crate) const PRESSES: &[&str] = &["Bring to front", "Move notes to it", "Copy notes to it"];
/// [`Dial::ItemsEdit`]: only the one in front, or all not locked.
pub(crate) const EDITS: &[&str] = &["In front", "All together"];
/// [`Dial::ItemsEnd`]: what a note past its item's end does.
pub(crate) const ENDS: &[&str] = &["Stays", "Moves"];
/// [`Dial::Bands`]: what of the song is over the roll.
pub(crate) const BANDS: &[&str] = &["All", "Chords", "Markers", "Off"];

/// What of the song is over the roll: a chord, a marker or a region.
#[derive(Debug, Clone, PartialEq)]
pub struct BandMark {
    /// Project seconds; with no end, it lasts until the next.
    pub from: f64,
    pub to: Option<f64>,
    pub name: String,
    pub colour: Option<[u8; 3]>,
    /// A chord's pitch classes, C the lowest bit; 0 when it can't be read.
    pub tones: u16,
}

/// The song's chords, and its markers and regions, each in time order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bands {
    pub chords: Vec<BandMark>,
    pub markers: Vec<BandMark>,
}

/// How the items open are shown; what isn't named is shown and editable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ItemSet {
    /// The one in front; none, or one not open: the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<ItemId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden: BTreeSet<ItemId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub locked: BTreeSet<ItemId>,
}

impl ItemSet {
    /// Which of the items `open` is in front.
    #[must_use]
    pub fn front(&self, open: &[ItemId]) -> Option<ItemId> {
        self.focus.filter(|focus| open.contains(focus)).or_else(|| open.first().copied())
    }
}

impl MidiView {
    #[must_use]
    pub fn item_press(&self) -> ItemPress {
        match self.dial(Dial::ItemsPress) as u8 {
            1 => ItemPress::Move,
            2 => ItemPress::Copy,
            _ => ItemPress::Focus,
        }
    }

    /// Those of `open` drawn behind the one in front.
    #[must_use]
    pub fn behind(&self, open: &[ItemId]) -> Vec<ItemId> {
        let front = self.items.front(open);
        let shown = |id: &ItemId| Some(*id) != front && !self.items.hidden.contains(id);
        open.iter().copied().filter(shown).collect()
    }

    /// Those of `open` edited with the one in front: none unless the
    /// panel says all together.
    #[must_use]
    pub fn with_front(&self, open: &[ItemId]) -> Vec<ItemId> {
        if self.dial(Dial::ItemsEdit) < 1.0 {
            return Vec::new();
        }
        let mut behind = self.behind(open);
        behind.retain(|id| !self.items.locked.contains(id));
        behind
    }

    /// Whether an item lasts until its last note ends.
    #[must_use]
    pub fn lengthens(&self) -> bool {
        self.dial(Dial::ItemsEnd) > 0.0
    }

    /// Whether the song's chords, and its markers, are over the roll.
    #[must_use]
    pub fn bands(&self) -> (bool, bool) {
        let shown = self.dial(Dial::Bands) as u8;
        (matches!(shown, 0 | 1), matches!(shown, 0 | 2))
    }
}
