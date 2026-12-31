//! The audio kind of item: what an audio item holds beyond what every item
//! has, and what can be done to it.
//!
//! Its fields live in [`item::Item::data`], one field per fact (`source`,
//! `gain`, `channels`), so the document stores them like any other item's
//! and two people changing two of them both keep their change.
//! [`AudioItem::from_data`] reads them; an action comes down to
//! [`item::ItemAction::SetItemData`], so the project has one way to change
//! an item and the document names no kind.
//!
//! [`comp`] is how audio is cut by comping's segments: a track's lanes and
//! an item's takes, both one `comping::Comping`.
//!
//! **Not here yet:** loop source, reverse, pitch and preserve-pitch (`stretch`), take volume
//! envelopes, declicking on jumps.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod comp;
pub mod warp;

use alloc::{
    string::{String, ToString},
    vec,
    vec::Vec,
};

use item::{Item, ItemAction, ItemId, Items, KindData, KindValue};
use media::MediaId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What the audio kind's items say they are.
pub const KIND: &str = "audio";
/// The loudest an item's own gain goes: 1,000 is +60 dB. Above a fader's
/// +12 dB: a quiet take brought up to level is often more (+20 dB on a real
/// album), and REAPER plays it.
pub const MAX_GAIN: f64 = 1_000.0;

/// The field naming the media an audio item plays.
pub const SOURCE: &str = "source";
const GAIN: &str = "gain";
const CHANNELS: &str = "channels";
const PAN: &str = "pan";
const STRETCH: &str = "stretch";
const GUIDE: &str = "guide";
const GUIDE_LATER: &str = "guide_later";

/// Which of its media's channels an item plays, onto the two sides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelMode {
    /// Each channel to its own side; a mono file to both.
    #[default]
    Normal,
    /// Every channel mixed down, to both sides.
    Mono,
    /// The first channel only, to both sides.
    Left,
    /// The second channel only (the first, if there's one), to both sides.
    Right,
}

impl ChannelMode {
    fn name(self) -> &'static str {
        match self {
            ChannelMode::Normal => "normal",
            ChannelMode::Mono => "mono",
            ChannelMode::Left => "left",
            ChannelMode::Right => "right",
        }
    }

    fn named(name: &str) -> Option<ChannelMode> {
        [ChannelMode::Normal, ChannelMode::Mono, ChannelMode::Left, ChannelMode::Right]
            .into_iter()
            .find(|mode| mode.name() == name)
    }
}

/// What a stretched item stays in phase with: one mic of the kit it is of,
/// the same for every mic. Each turns its phases as the guide's turn, so
/// what one stroke put on two mics stays as far apart as it was recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    pub source: MediaId,
    /// How much later in the guide's media what is heard with a moment of
    /// this item's is, seconds.
    pub later: f64,
}

/// Polarity is independent of the nonnegative gain and channel selection.
pub fn inverted(data: &KindData) -> bool {
    data.get("inverted") == Some(&KindValue::Flag(true))
}

/// Leave normal polarity implicit, including when resetting an older item.
pub fn set_inverted(data: &mut KindData, inverted: bool) {
    if inverted {
        data.insert("inverted".into(), KindValue::Flag(true));
    } else {
        data.remove("inverted");
    }
}

/// What an item's stretching looks after, when its pitch is kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StretchMode {
    /// A bit of both: most parts.
    #[default]
    Balanced,
    /// Attacks as they were played: drums, percussion, picked strings.
    Attacks,
    /// Long notes without a waver: pads, bowed strings, organs.
    Sustained,
}

impl StretchMode {
    pub const ALL: [StretchMode; 3] = [StretchMode::Balanced, StretchMode::Attacks, StretchMode::Sustained];

    fn name(self) -> &'static str {
        match self {
            StretchMode::Balanced => "balanced",
            StretchMode::Attacks => "attacks",
            StretchMode::Sustained => "sustained",
        }
    }
}

/// How an item is stretched. One this version doesn't know is balanced.
pub fn stretch_mode(data: &KindData) -> StretchMode {
    let Some(KindValue::Text(name)) = data.get(STRETCH) else {
        return StretchMode::default();
    };
    StretchMode::ALL.into_iter().find(|mode| mode.name() == name).unwrap_or_default()
}

/// Leave the usual mode implicit: what every item saved before it had.
pub fn set_stretch_mode(data: &mut KindData, mode: StretchMode) {
    if mode == StretchMode::default() {
        data.remove(STRETCH);
    } else {
        data.insert(STRETCH.into(), KindValue::Text(mode.name().into()));
    }
}

/// How an item plays, whatever it plays: `to` as `from` has it.
fn keep_how(from: &KindData, to: &mut KindData) {
    set_inverted(to, inverted(from));
    set_stretch_mode(to, stretch_mode(from));
}

/// An audio item's own fields.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioItem {
    /// The media it plays.
    pub source: MediaId,
    /// Its own gain: 1 unchanged, 0 silent, up to [`MAX_GAIN`].
    pub gain: f64,
    pub channels: ChannelMode,
    /// Its own pan, −1 left … 1 right, through the mixer's balance (a
    /// REAPER take's pan: the far side turned down, the near side as it
    /// is). 0 leaves both sides as they are.
    pub pan: f64,
    /// What it stays in phase with when it is stretched with its pitch
    /// kept; none: itself.
    pub guide: Option<Guide>,
}

impl AudioItem {
    /// Playing `source` at unity gain, channels as they are.
    pub fn new(source: impl Into<String>) -> AudioItem {
        AudioItem {
            source: MediaId(source.into()),
            gain: 1.0,
            channels: ChannelMode::Normal,
            pan: 0.0,
            guide: None,
        }
    }

    /// The fields, read from an item's data. `None` when there's no
    /// source, or a field is the wrong type or out of range. A missing gain
    /// is 1, missing channels are normal, a missing pan is centred.
    pub fn from_data(data: &KindData) -> Option<AudioItem> {
        let source = match data.get(SOURCE)? {
            KindValue::Text(source) if !source.is_empty() => MediaId(source.clone()),
            _ => return None,
        };
        let gain = match data.get(GAIN) {
            None => 1.0,
            Some(KindValue::Number(gain)) if (0.0..=MAX_GAIN).contains(gain) => *gain,
            Some(_) => return None,
        };
        let channels = match data.get(CHANNELS) {
            None => ChannelMode::Normal,
            Some(KindValue::Text(name)) => ChannelMode::named(name)?,
            Some(_) => return None,
        };
        let pan = match data.get(PAN) {
            None => 0.0,
            Some(KindValue::Number(pan)) if (-1.0..=1.0).contains(pan) => *pan,
            Some(_) => return None,
        };
        let guide = match (data.get(GUIDE), data.get(GUIDE_LATER)) {
            (None, _) => None,
            (Some(KindValue::Text(source)), Some(KindValue::Number(later))) if !source.is_empty() && later.is_finite() => Some(Guide {
                source: MediaId(source.clone()),
                later: *later,
            }),
            _ => return None,
        };
        Some(AudioItem {
            source,
            gain,
            channels,
            pan,
            guide,
        })
    }

    /// The fields as an item's data.
    pub fn to_data(&self) -> KindData {
        let mut data = KindData::from([
            (SOURCE.to_string(), KindValue::Text(self.source.0.clone())),
            (GAIN.to_string(), KindValue::Number(self.gain)),
            (CHANNELS.to_string(), KindValue::Text(self.channels.name().to_string())),
        ]);
        // Centred is no field at all: what every item saved before it had.
        if self.pan != 0.0 {
            data.insert(PAN.to_string(), KindValue::Number(self.pan));
        }
        if let Some(guide) = &self.guide {
            data.insert(GUIDE.to_string(), KindValue::Text(guide.source.0.clone()));
            data.insert(GUIDE_LATER.to_string(), KindValue::Number(guide.later));
        }
        data
    }

    /// `data`, playing this: these fields set, and any other field in it (a
    /// take's tuned notes) kept.
    pub fn write_into(&self, data: &KindData) -> KindData {
        let mut written = data.clone();
        // A field centred is no field: one there before goes.
        written.remove(PAN);
        for (name, value) in self.to_data().iter() {
            written.insert(name.clone(), value.clone());
        }
        written
    }

    /// An audio item playing this, on `track` at `position` for `length` seconds.
    pub fn item(&self, id: ItemId, track: track::TrackId, position: f64, length: f64) -> Item {
        Item {
            data: self.to_data(),
            ..Item::new(id, track, KIND, position, length)
        }
    }
}

/// Everything anyone can do to an audio item beyond what any item allows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AudioItemAction {
    /// Play other media in an audio item.
    SetSource { id: ItemId, source: MediaId },
    /// Set an audio item's own gain: 1 unchanged, 0 silent, at most 4.
    SetItemGain { id: ItemId, gain: f64 },
    /// Choose which channels an audio item plays: normal, mono, left or right.
    SetChannelMode { id: ItemId, channels: ChannelMode },
    /// Find media again: every audio item playing `from` (missing, moved,
    /// renamed) plays `to` instead. One step.
    Relink { from: MediaId, to: MediaId },
    /// Flip both sides without changing the gain control.
    SetItemPolarity { id: ItemId, inverted: bool },
    /// Choose what stretching an audio item looks after: balanced, attacks or sustained.
    SetStretchMode { id: ItemId, mode: StretchMode },
}

/// Why an audio item action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum AudioItemError {
    #[error("there's no item {}", id.0)]
    NoSuchItem { id: ItemId },
    #[error("item {} isn't an audio item", id.0)]
    NotAudio { id: ItemId },
    #[error("a gain of {gain} is outside 0 to {MAX_GAIN}")]
    GainOutOfRange { gain: f64 },
    #[error("an audio item needs a source")]
    NoSource,
    #[error("no audio item plays that media")]
    NothingPlays,
    #[error("a relink changes every item playing the media: ask for its item actions")]
    ManyItems,
}

/// The paths of the media `items` name, their own and their takes', by any
/// kind that names its media as an audio item does ([`SOURCE`]), and the
/// guide a stretched one keeps its phase with.
pub fn sources<'a>(items: impl IntoIterator<Item = &'a Item>) -> impl Iterator<Item = &'a str> {
    let data = |item: &'a Item| core::iter::once(&item.data).chain(item.takes.iter().map(|take| &take.data));
    let named = |data: &'a KindData| [SOURCE, GUIDE].into_iter().filter_map(move |field| data.get(field));
    items.into_iter().flat_map(data).flat_map(named).filter_map(|value| match value {
        KindValue::Text(source) => Some(source.as_str()),
        _ => None,
    })
}

/// The media one item's (or take's) `data` names, its own and its guide's,
/// each named as `change` says instead; whether any was.
pub fn change_sources(data: &mut KindData, change: impl Fn(&str) -> Option<String>) -> bool {
    let mut any = false;
    for field in [SOURCE, GUIDE] {
        let Some(KindValue::Text(source)) = data.get(field) else { continue };
        if let Some(source) = change(source) {
            data.insert(field.into(), KindValue::Text(source));
            any = true;
        }
    }
    any
}

/// `items`, each source `change` gives another for playing that instead:
/// their own and their takes', whatever kind names its media as an audio
/// item does ([`SOURCE`]), and a stretched one's guide. A locked item's
/// too, which stays locked: where its media is isn't what a lock holds
/// still, and refusing one would refuse the whole song's.
pub fn sources_changed<'a>(items: impl IntoIterator<Item = &'a Item>, change: impl Fn(&str) -> Option<String>) -> Vec<ItemAction> {
    data_changed(items, |data| {
        let mut data = data.clone();
        change_sources(&mut data, &change).then_some(data)
    })
}

/// Every audio item (and take) playing `from` playing `to` instead, another
/// recording: what was known of the old one goes, its tuned notes and its
/// guide, as [`AudioItemAction::SetSource`] has it. One kept in phase with
/// `from` is with `to`. A file only moved or renamed is an
/// [`AudioItemAction::Relink`], which keeps it all.
pub fn replaced(items: &Items, from: &MediaId, to: &MediaId) -> Vec<ItemAction> {
    data_changed(
        items.all().iter().filter(|item| item.kind == KIND),
        |data| match AudioItem::from_data(data).filter(|audio| audio.source == *from) {
            Some(audio) => {
                let other = AudioItem {
                    source: to.clone(),
                    guide: None,
                    ..audio
                };
                let mut replacement = other.to_data();
                keep_how(data, &mut replacement);
                Some(replacement)
            }
            None => {
                let mut data = data.clone();
                change_sources(&mut data, |source| (source == from.0).then(|| to.0.clone())).then_some(data)
            }
        },
    )
}

/// `items` with the fields `changed` gives in place of each one's, its own
/// and its takes'; a locked one's too ([`sources_changed`]).
fn data_changed<'a>(items: impl IntoIterator<Item = &'a Item>, changed: impl Fn(&KindData) -> Option<KindData>) -> Vec<ItemAction> {
    let of_item = |item: &'a Item| {
        let own = changed(&item.data).map(|data| ItemAction::SetItemData { id: item.id, data });
        let takes = item.takes.iter().filter_map(|take| {
            changed(&take.data).map(|data| ItemAction::SetTake {
                id: item.id,
                take: item::Take { data, ..take.clone() },
            })
        });
        let changes: Vec<ItemAction> = own.into_iter().chain(takes).collect();
        let locks = item.locked && changes.iter().any(|change| change.moves_or_reshapes().is_some());
        let lock = |locked| locks.then_some(ItemAction::SetItemLock { id: item.id, locked });
        lock(false).into_iter().chain(changes).chain(lock(true)).collect::<Vec<_>>()
    };
    items.into_iter().flat_map(of_item).collect()
}

impl AudioItemAction {
    /// What this comes to as actions on items (one each, a relink as many
    /// as play its media), or why it's refused.
    pub fn to_item_actions(&self, items: &Items) -> Result<Vec<ItemAction>, AudioItemError> {
        let AudioItemAction::Relink { from, to } = self else {
            return self.to_item_action(items).map(|action| vec![action]);
        };
        if to.0.is_empty() {
            return Err(AudioItemError::NoSource);
        }
        let relinked = sources_changed(items.all().iter().filter(|item| item.kind == KIND), |source| {
            (source == from.0).then(|| to.0.clone())
        });
        if relinked.is_empty() {
            return Err(AudioItemError::NothingPlays);
        }
        Ok(relinked)
    }

    /// What an action on one item comes to as an action on items, or why
    /// it's refused (a relink: [`to_item_actions`](Self::to_item_actions)).
    pub fn to_item_action(&self, items: &Items) -> Result<ItemAction, AudioItemError> {
        let id = match self {
            AudioItemAction::SetSource { id, .. }
            | AudioItemAction::SetItemGain { id, .. }
            | AudioItemAction::SetItemPolarity { id, .. }
            | AudioItemAction::SetStretchMode { id, .. }
            | AudioItemAction::SetChannelMode { id, .. } => *id,
            AudioItemAction::Relink { .. } => return Err(AudioItemError::ManyItems),
        };
        let item = items.get(id).ok_or(AudioItemError::NoSuchItem { id })?;
        let mut audio = (item.kind == KIND)
            .then(|| AudioItem::from_data(&item.data))
            .flatten()
            .ok_or(AudioItemError::NotAudio { id })?;
        match self {
            AudioItemAction::SetSource { source, .. } if source.0.is_empty() => return Err(AudioItemError::NoSource),
            AudioItemAction::SetSource { source, .. } => {
                audio.source.clone_from(source);
                audio.guide = None;
            }
            AudioItemAction::SetItemGain { gain, .. } if !(0.0..=MAX_GAIN).contains(gain) => {
                return Err(AudioItemError::GainOutOfRange { gain: *gain });
            }
            AudioItemAction::SetItemGain { gain, .. } => audio.gain = *gain,
            AudioItemAction::SetItemPolarity { inverted, .. } => {
                let mut data = item.data.clone();
                set_inverted(&mut data, *inverted);
                return Ok(ItemAction::SetItemData { id, data });
            }
            AudioItemAction::SetStretchMode { mode, .. } => {
                let mut data = item.data.clone();
                set_stretch_mode(&mut data, *mode);
                return Ok(ItemAction::SetItemData { id, data });
            }
            AudioItemAction::SetChannelMode { channels, .. } => audio.channels = *channels,
            AudioItemAction::Relink { .. } => return Err(AudioItemError::ManyItems),
        }
        // Other media is another recording: what was known of the old one
        // goes. Anything else changes its own field only.
        let data = match self {
            AudioItemAction::SetSource { .. } => {
                let mut data = audio.to_data();
                keep_how(&item.data, &mut data);
                data
            }
            _ => audio.write_into(&item.data),
        };
        Ok(ItemAction::SetItemData { id, data })
    }
}

/// The JSON Schema of [`AudioItemAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(AudioItemAction)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use item::Items;
    use track::TrackId;

    use super::{AudioItemAction::*, *};

    fn items() -> Items {
        Items::from_items([
            AudioItem::new("kick.wav").item(ItemId(1), TrackId(1), 0.0, 1.0),
            Item::new(ItemId(2), TrackId(1), "cue", 0.0, 1.0),
        ])
    }

    fn after(action: AudioItemAction) -> AudioItem {
        let ItemAction::SetItemData { data, .. } = action.to_item_action(&items()).unwrap() else {
            panic!("data")
        };
        AudioItem::from_data(&data).unwrap()
    }

    #[test]
    fn other_media_doesnt_keep_the_old_ones_guide() {
        let guided = AudioItem {
            guide: Some(Guide {
                source: "over.wav".into(),
                later: 0.002,
            }),
            ..AudioItem::new("kick.wav")
        };
        let items = Items::from_items([guided.item(ItemId(1), TrackId(1), 0.0, 1.0)]);
        let guide = |action: AudioItemAction| {
            let ItemAction::SetItemData { data, .. } = action.to_item_action(&items).unwrap() else {
                panic!("data")
            };
            AudioItem::from_data(&data).unwrap().guide
        };
        assert_eq!(
            guide(SetItemGain { id: ItemId(1), gain: 0.5 }),
            guided.guide,
            "its gain is no other recording"
        );
        assert_eq!(
            guide(SetSource {
                id: ItemId(1),
                source: "loop.wav".into()
            }),
            None
        );
    }

    #[test]
    fn a_stretch_mode_is_the_items_own_and_outlasts_other_media() {
        let mut items = items();
        let id = ItemId(1);
        for (action, mode) in [
            (
                SetStretchMode {
                    id,
                    mode: StretchMode::Attacks,
                },
                StretchMode::Attacks,
            ),
            (
                SetSource {
                    id,
                    source: "loop.wav".into(),
                },
                StretchMode::Attacks,
            ),
            (SetItemGain { id, gain: 0.5 }, StretchMode::Attacks),
            (
                SetStretchMode {
                    id,
                    mode: StretchMode::Balanced,
                },
                StretchMode::Balanced,
            ),
        ] {
            items = items.apply(&action.to_item_action(&items).unwrap()).unwrap();
            assert_eq!(stretch_mode(&items.get(id).unwrap().data), mode);
        }
        assert!(!items.get(id).unwrap().data.contains_key(STRETCH), "the usual mode is no field");
    }

    #[test]
    fn a_field_it_doesnt_know_is_kept_until_the_item_plays_something_else() {
        let items = items();
        let mut data = items.get(ItemId(1)).unwrap().data.clone();
        data.insert("tune:00001".to_string(), KindValue::Text("0 1 60 1".to_string()));
        let items = items.apply(&ItemAction::SetItemData { id: ItemId(1), data }).unwrap();
        let source = AudioItem::from_data(&items.get(ItemId(1)).unwrap().data).unwrap().source;
        let kept = |action: AudioItemAction| match action.to_item_actions(&items).unwrap().remove(0) {
            ItemAction::SetItemData { data, .. } => data.contains_key("tune:00001"),
            other => panic!("{other:?}"),
        };
        assert!(kept(AudioItemAction::SetItemGain { id: ItemId(1), gain: 0.5 }));
        assert!(kept(AudioItemAction::SetChannelMode {
            id: ItemId(1),
            channels: ChannelMode::Mono
        }));
        assert!(kept(AudioItemAction::Relink {
            from: source,
            to: "Media/Moved.wav".into()
        }));
        assert!(!kept(AudioItemAction::SetSource {
            id: ItemId(1),
            source: "Media/Other.wav".into()
        }));
    }

    #[test]
    fn a_replaced_recordings_tuned_notes_go_with_it_from_an_item_and_its_takes() {
        let tuned = |source: &str| {
            let mut data = AudioItem::new(source).to_data();
            data.insert("tune:1".to_string(), KindValue::Text("0 1 60 1".to_string()));
            data
        };
        let mut both = AudioItem::new("Media/One.wav").item(ItemId(1), TrackId(1), 0.0, 1.0);
        both.data = tuned("Media/One.wav");
        both.takes = alloc::vec![
            item::Take::new(comping::LaneId(1), 0.0, tuned("Media/One.wav")),
            item::Take::new(comping::LaneId(2), 0.0, tuned("Media/Two.wav")),
        ];
        let mut items = Items::from_items([both]);
        for change in replaced(&items, &"Media/One.wav".into(), &"Media/Other.wav".into()) {
            items.apply_in_place(&change).unwrap();
        }
        let after = items.get(ItemId(1)).unwrap();
        let other = AudioItem::new("Media/Other.wav").to_data();
        assert_eq!((&after.data, &after.takes[0].data), (&other, &other));
        assert_eq!(after.takes[1].data, tuned("Media/Two.wav"), "another recording's stay");
    }

    #[test]
    fn a_relink_moves_every_item_playing_the_media_and_nothing_else() {
        let items = Items::from_items([
            AudioItem::new("Media/Kick.wav").item(ItemId(1), TrackId(1), 0.0, 1.0),
            AudioItem::new("Media/Snare.wav").item(ItemId(2), TrackId(1), 1.0, 1.0),
            AudioItem::new("Media/Kick.wav").item(ItemId(3), TrackId(2), 2.0, 1.0),
            Item::new(ItemId(4), TrackId(1), "cue", 0.0, 1.0),
        ]);
        let relink = Relink {
            from: "Media/Kick.wav".into(),
            to: "Found/Kick.wav".into(),
        };
        let actions = relink.to_item_actions(&items).unwrap();
        let moved: alloc::vec::Vec<(ItemId, MediaId)> = actions
            .iter()
            .map(|action| match action {
                ItemAction::SetItemData { id, data } => (*id, AudioItem::from_data(data).unwrap().source),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(moved, [(ItemId(1), "Found/Kick.wav".into()), (ItemId(3), "Found/Kick.wav".into())]);
        assert_eq!(
            Relink {
                from: "Media/Gone.wav".into(),
                to: "x.wav".into()
            }
            .to_item_actions(&items),
            Err(AudioItemError::NothingPlays)
        );
        assert_eq!(
            Relink {
                from: "Media/Kick.wav".into(),
                to: "".into()
            }
            .to_item_actions(&items),
            Err(AudioItemError::NoSource)
        );
        assert_eq!(relink.to_item_action(&items), Err(AudioItemError::ManyItems));
        assert_eq!(SetItemGain { id: ItemId(2), gain: 0.5 }.to_item_actions(&items).unwrap().len(), 1);
    }

    #[test]
    fn a_stretched_items_guide_moves_with_its_media() {
        let mut stretched = AudioItem::new("Media/Snare.wav");
        stretched.guide = Some(Guide {
            source: "Media/Kick.wav".into(),
            later: 0.25,
        });
        let items = Items::from_items([stretched.item(ItemId(1), TrackId(1), 0.0, 1.0)]);
        assert_eq!(
            sources(items.all()).collect::<alloc::vec::Vec<_>>(),
            ["Media/Snare.wav", "Media/Kick.wav"]
        );
        let relink = Relink {
            from: "Media/Kick.wav".into(),
            to: "Found/Kick.wav".into(),
        };
        let actions = relink.to_item_actions(&items).unwrap();
        let [ItemAction::SetItemData { data, .. }] = actions.as_slice() else {
            panic!("{actions:?}")
        };
        let moved = AudioItem::from_data(data).unwrap();
        assert_eq!(moved.source, "Media/Snare.wav".into());
        assert_eq!(
            moved.guide,
            Some(Guide {
                source: "Found/Kick.wav".into(),
                later: 0.25
            })
        );
    }

    /// A lock keeps an item where it is and as it plays, wherever its files
    /// are: one refused would leave the whole song's as they were named.
    #[test]
    fn a_locked_items_takes_are_found_and_it_stays_locked() {
        let mut locked = AudioItem::new("Media/One.wav").item(ItemId(1), TrackId(1), 0.0, 1.0);
        let take = serde_json::json!({ "lane": 1, "data": AudioItem::new("Media/Two.wav").to_data() });
        locked.takes = alloc::vec![serde_json::from_value(take).unwrap()];
        locked.locked = true;
        let mut items = Items::from_items([locked]);
        for change in sources_changed(items.all(), |source| Some(alloc::format!("/Away/{source}"))) {
            items.apply_in_place(&change).unwrap();
        }
        assert_eq!(
            sources(items.all()).collect::<alloc::vec::Vec<_>>(),
            ["/Away/Media/One.wav", "/Away/Media/Two.wav"]
        );
        assert!(items.get(ItemId(1)).unwrap().locked);
    }

    #[test]
    fn each_action_changes_its_field() {
        assert_eq!(
            after(SetSource {
                id: ItemId(1),
                source: "snare.wav".into()
            })
            .source,
            MediaId::from("snare.wav")
        );
        assert_eq!(after(SetItemGain { id: ItemId(1), gain: 0.5 }).gain, 0.5);
        assert_eq!(
            after(SetChannelMode {
                id: ItemId(1),
                channels: ChannelMode::Left
            })
            .channels,
            ChannelMode::Left
        );
    }

    #[test]
    fn each_refusal_says_why() {
        let refused = |action: AudioItemAction| action.to_item_action(&items()).unwrap_err();
        assert_eq!(
            refused(SetItemGain { id: ItemId(9), gain: 1.0 }),
            AudioItemError::NoSuchItem { id: ItemId(9) }
        );
        assert_eq!(
            refused(SetItemGain { id: ItemId(2), gain: 1.0 }),
            AudioItemError::NotAudio { id: ItemId(2) }
        );
        assert_eq!(
            refused(SetItemGain {
                id: ItemId(1),
                gain: 1_001.0
            }),
            AudioItemError::GainOutOfRange { gain: 1_001.0 }
        );
        assert_eq!(
            refused(SetSource {
                id: ItemId(1),
                source: "".into()
            }),
            AudioItemError::NoSource
        );
    }

    #[test]
    fn fields_read_back_and_bad_ones_are_refused() {
        let audio = AudioItem {
            gain: 0.25,
            channels: ChannelMode::Mono,
            pan: -0.3,
            ..AudioItem::new("a.wav")
        };
        assert_eq!(AudioItem::from_data(&audio.to_data()), Some(audio));
        assert!(!AudioItem::new("a.wav").to_data().contains_key(PAN), "centred writes no pan");
        let only_source = KindData::from([(SOURCE.to_string(), KindValue::Text("a.wav".to_string()))]);
        assert_eq!(AudioItem::from_data(&only_source), Some(AudioItem::new("a.wav")), "defaults");
        let with = |key: &str, value| {
            let mut data = only_source.clone();
            data.insert(key.to_string(), value);
            AudioItem::from_data(&data)
        };
        assert_eq!(with(GAIN, KindValue::Number(-1.0)), None);
        assert_eq!(with(GAIN, KindValue::Text("loud".to_string())), None);
        assert_eq!(with(CHANNELS, KindValue::Text("surround".to_string())), None);
        assert_eq!(with(SOURCE, KindValue::Flag(true)), None);
        assert_eq!(AudioItem::from_data(&KindData::new()), None, "no source");
    }

    #[test]
    fn actions_read_as_json_and_the_schema_lists_them() {
        let action: AudioItemAction = serde_json::from_str(r#"{"action": "set_channel_mode", "id": 1, "channels": "mono"}"#).unwrap();
        assert_eq!(
            action,
            SetChannelMode {
                id: ItemId(1),
                channels: ChannelMode::Mono
            }
        );
        let flip: AudioItemAction = serde_json::from_str(r#"{"action":"set_item_polarity","id":1,"inverted":true}"#).unwrap();
        assert_eq!(
            flip,
            SetItemPolarity {
                id: ItemId(1),
                inverted: true
            }
        );
        assert_eq!(serde_json::to_value(action_schema()).unwrap()["oneOf"].as_array().unwrap().len(), 6);
    }
}
