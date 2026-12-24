//! What can be done to a video item, and the rule that turns each action
//! into ordinary item actions, run together as one step
//! (`Project::execute_all`): the project has one way to change an item, and
//! the document names no kind.

use alloc::{vec, vec::Vec};

use item::{Item, ItemAction, ItemId, Items};
use media::MediaId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{
    Crop, FadeTo, Fit, KIND, Orientation, VideoInfo, VideoItem,
    timing::{is_frame_start, start_of_frame_at},
};

/// Everything anyone can do to a video item beyond what any item allows.
/// Those that move time move its linked sound with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum VideoItemAction {
    /// Play other media in a video item; `info` is what it is, if known.
    SetVideoSource {
        id: ItemId,
        source: MediaId,
        info: Option<VideoInfo>,
    },
    /// Move a video item, and its sound by the same amount, in seconds.
    MoveVideo { id: ItemId, track: TrackId, position: f64 },
    /// Move a video item's edges to `start` and `end` seconds; its sound's edges move as far.
    TrimVideo { id: ItemId, start: f64, end: f64 },
    /// Slide a video item's picture (and sound) under its edges by `by` seconds; positive shows later picture.
    SlipVideo { id: ItemId, by: f64 },
    /// Cut a video item in two at `at` seconds, where one of its frames starts; its sound is cut there too, the second part of it getting `new_audio_id`.
    SplitVideo {
        id: ItemId,
        at: f64,
        new_id: ItemId,
        new_audio_id: Option<ItemId>,
    },
    /// Set how fast a video item (and its sound) plays: 1 as recorded.
    SetVideoRate { id: ItemId, rate: f64 },
    /// Set a video item's fades, in seconds, and whether they fade to black or to transparent.
    SetVideoFades {
        id: ItemId,
        fade_in: f64,
        fade_out: f64,
        to: FadeTo,
    },
    /// Set how opaque a video item is: 1 opaque, 0 not seen.
    SetOpacity { id: ItemId, opacity: f64 },
    /// Cut shares of the picture off each side: 0 none, each pair less than 1 together.
    SetCrop { id: ItemId, crop: Crop },
    /// Fit the picture in the frame, fill the frame with it, or stretch it to the frame.
    SetFit { id: ItemId, fit: Fit },
    /// Flip the picture, and turn it by 0 to 3 quarter turns clockwise.
    SetOrientation { id: ItemId, orientation: Orientation },
    /// Make an audio item a video item's sound: they move together from now on.
    LinkAudio { id: ItemId, audio: ItemId },
    /// Let a video item and its sound move apart.
    UnlinkAudio { id: ItemId },
}

/// Why a video item action was refused. (The item actions it becomes can
/// still be refused by `item`'s rule: a trim off the timeline, a split in
/// a fade.)
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum VideoItemError {
    #[error("there's no item {}", id.0)]
    NoSuchItem { id: ItemId },
    #[error("item {} isn't a video item", id.0)]
    NotVideo { id: ItemId },
    #[error("item {} isn't an audio item", id.0)]
    NotAudio { id: ItemId },
    #[error("a video item needs a source")]
    NoSource,
    #[error("that isn't media anything can play: no frames, no size or no rate")]
    BadInfo,
    #[error("item {}'s media hasn't been looked at yet, so where its frames are isn't known", id.0)]
    NotProbed { id: ItemId },
    #[error("{at} s isn't where one of item {}'s frames starts: the frame showing then starts at {frame_starts} s", id.0)]
    NotOnAFrame { id: ItemId, at: f64, frame_starts: f64 },
    #[error("item {} has its sound linked, so cutting it needs an id for the second part of the sound", id.0)]
    NeedsAnIdForItsSound { id: ItemId },
    #[error("an opacity of {opacity} is outside 0 to 1")]
    OpacityOutOfRange { opacity: f64 },
    #[error("a crop must leave some of the picture")]
    CropOutOfRange,
    #[error("a picture turns by 0 to 3 quarter turns")]
    TooManyTurns,
    #[error("audio item {} is already video item {}'s sound", audio.0, video.0)]
    AlreadyLinked { audio: ItemId, video: ItemId },
    #[error("item {} has no sound linked", id.0)]
    NotLinked { id: ItemId },
}

impl VideoItemAction {
    pub fn id(&self) -> ItemId {
        use VideoItemAction::*;
        match self {
            SetVideoSource { id, .. }
            | MoveVideo { id, .. }
            | TrimVideo { id, .. }
            | SlipVideo { id, .. }
            | SplitVideo { id, .. }
            | SetVideoRate { id, .. }
            | SetVideoFades { id, .. }
            | SetOpacity { id, .. }
            | SetCrop { id, .. }
            | SetFit { id, .. }
            | SetOrientation { id, .. }
            | LinkAudio { id, .. }
            | UnlinkAudio { id } => *id,
        }
    }

    /// What this comes to as item actions, to run as one step, or why it's
    /// refused.
    pub fn to_item_actions(&self, items: &Items) -> Result<Vec<ItemAction>, VideoItemError> {
        use VideoItemAction::*;
        let id = self.id();
        let item = items.get(id).ok_or(VideoItemError::NoSuchItem { id })?;
        let mut video = VideoItem::of(item).ok_or(VideoItemError::NotVideo { id })?;
        let set = |video: VideoItem| vec![ItemAction::SetItemData { id, data: video.to_data() }];
        Ok(match self {
            SetVideoSource { source, info, .. } => {
                if source.0.is_empty() {
                    return Err(VideoItemError::NoSource);
                }
                if info.is_some_and(|info| !info.is_valid()) {
                    return Err(VideoItemError::BadInfo);
                }
                (video.source, video.info) = (source.clone(), *info);
                set(video)
            }
            MoveVideo { track, position, .. } => keep_linked(
                items,
                &ItemAction::MoveItem {
                    id,
                    track: *track,
                    position: *position,
                },
            ),
            TrimVideo { start, end, .. } => keep_linked(
                items,
                &ItemAction::TrimItem {
                    id,
                    start: *start,
                    end: *end,
                },
            ),
            SlipVideo { by, .. } => keep_linked(items, &ItemAction::SlipItem { id, by: *by }),
            SetVideoRate { rate, .. } => keep_linked(items, &ItemAction::SetRate { id, rate: *rate }),
            SplitVideo {
                at, new_id, new_audio_id, ..
            } => split(items, item, &video, *at, *new_id, *new_audio_id)?,
            SetVideoFades { fade_in, fade_out, to, .. } => {
                video.fade_to = *to;
                let mut actions = set(video);
                actions.push(ItemAction::SetFades {
                    id,
                    fade_in: *fade_in,
                    fade_out: *fade_out,
                });
                actions
            }
            SetOpacity { opacity, .. } => {
                if !(0.0..=1.0).contains(opacity) {
                    return Err(VideoItemError::OpacityOutOfRange { opacity: *opacity });
                }
                video.opacity = *opacity;
                set(video)
            }
            SetCrop { crop, .. } => {
                if !crop.is_valid() {
                    return Err(VideoItemError::CropOutOfRange);
                }
                video.crop = *crop;
                set(video)
            }
            SetFit { fit, .. } => {
                video.fit = *fit;
                set(video)
            }
            SetOrientation { orientation, .. } => {
                if !orientation.is_valid() {
                    return Err(VideoItemError::TooManyTurns);
                }
                video.orientation = *orientation;
                set(video)
            }
            LinkAudio { audio, .. } => {
                let sound = items.get(*audio).ok_or(VideoItemError::NoSuchItem { id: *audio })?;
                if sound.kind != audio_item::KIND {
                    return Err(VideoItemError::NotAudio { id: *audio });
                }
                if let Some(other) = video_of(items, *audio).filter(|other| other.id != id) {
                    return Err(VideoItemError::AlreadyLinked {
                        audio: *audio,
                        video: other.id,
                    });
                }
                video.audio = Some(*audio);
                set(video)
            }
            UnlinkAudio { .. } => {
                if linked(items, item).is_none() {
                    return Err(VideoItemError::NotLinked { id });
                }
                video.audio = None;
                set(video)
            }
        })
    }
}

/// A split at a frame's start: the video, then its sound at the same
/// moment, and the second part of the picture linked to the second part
/// of the sound.
fn split(
    items: &Items,
    item: &Item,
    video: &VideoItem,
    at: f64,
    new_id: ItemId,
    new_audio_id: Option<ItemId>,
) -> Result<Vec<ItemAction>, VideoItemError> {
    let id = item.id;
    let info = video.info.ok_or(VideoItemError::NotProbed { id })?;
    if !is_frame_start(item, info.rate, at) {
        return Err(VideoItemError::NotOnAFrame {
            id,
            at,
            frame_starts: start_of_frame_at(item, info.rate, at),
        });
    }
    let mut actions = vec![ItemAction::SplitItem { id, at, new_id }];
    if let Some(sound) = linked(items, item) {
        let new_audio_id = new_audio_id.ok_or(VideoItemError::NeedsAnIdForItsSound { id })?;
        actions.push(ItemAction::SplitItem {
            id: sound.id,
            at,
            new_id: new_audio_id,
        });
        let second = VideoItem {
            audio: Some(new_audio_id),
            ..video.clone()
        };
        actions.push(ItemAction::SetItemData {
            id: new_id,
            data: second.to_data(),
        });
    }
    Ok(actions)
}

/// The audio item carrying `video`'s sound, if it's linked to one that's
/// there and is audio.
pub fn linked<'a>(items: &'a Items, video: &Item) -> Option<&'a Item> {
    let audio = VideoItem::of(video)?.audio?;
    items.get(audio).filter(|sound| sound.kind == audio_item::KIND)
}

/// The video item whose sound `audio` is, if any.
pub fn video_of(items: &Items, audio: ItemId) -> Option<&Item> {
    items
        .all()
        .iter()
        .find(|item| item.kind == KIND && VideoItem::of(item).and_then(|video| video.audio) == Some(audio))
}

/// The item linked to `id` either way: a video item's sound, or the video
/// a sound belongs to.
fn partner<'a>(items: &'a Items, item: &Item) -> Option<&'a Item> {
    linked(items, item).or_else(|| video_of(items, item.id))
}

/// `action`, and what its linked partner must do to stay in sync: moves,
/// trims, slips and rate changes move both by the same amount, whichever of
/// the two the action names. A split of a linked video leaves its new part
/// unlinked (cut both with [`VideoItemAction::SplitVideo`]); removing a
/// sound unlinks its video. Anything else, or an unlinked item, is the
/// action alone. The engine runs every item action through this.
pub fn keep_linked(items: &Items, action: &ItemAction) -> Vec<ItemAction> {
    let mut actions = vec![action.clone()];
    let named = match action {
        ItemAction::MoveItem { id, .. }
        | ItemAction::PlaceItem { id, copy: None, .. }
        | ItemAction::TrimItem { id, .. }
        | ItemAction::SlipItem { id, .. }
        | ItemAction::SetItemOffset { id, .. }
        | ItemAction::SetRate { id, .. }
        | ItemAction::SplitItem { id, .. }
        | ItemAction::RemoveItem { id } => *id,
        _ => return actions,
    };
    let Some(item) = items.get(named) else { return actions };
    let Some(other) = partner(items, item) else { return actions };
    match action {
        ItemAction::MoveItem { position, .. } | ItemAction::PlaceItem { position, .. } => actions.push(ItemAction::MoveItem {
            id: other.id,
            track: other.track,
            position: other.position + (position - item.position),
        }),
        ItemAction::TrimItem { start, end, .. } => actions.push(ItemAction::TrimItem {
            id: other.id,
            start: other.position + (start - item.position),
            end: other.end() + (end - item.end()),
        }),
        ItemAction::SlipItem { by, .. } => actions.push(ItemAction::SlipItem { id: other.id, by: *by }),
        // Set to a place in one's content: the partner slips by the same
        // timeline amount (their offsets differ, their sync doesn't).
        ItemAction::SetItemOffset { offset, .. } => actions.push(ItemAction::SlipItem {
            id: other.id,
            by: (offset - item.offset) / item.rate,
        }),
        ItemAction::SetRate { rate, .. } => {
            // The partner's start keeps its distance from this one's, in content.
            let scale = item.rate / rate;
            let position = item.position + (other.position - item.position) * scale;
            actions.push(ItemAction::SetRate { id: other.id, rate: *rate });
            if position != other.position {
                actions.push(ItemAction::MoveItem {
                    id: other.id,
                    track: other.track,
                    position,
                });
            }
        }
        ItemAction::SplitItem { new_id, .. } if item.kind == KIND => {
            let video = VideoItem::of(item).expect("a partner means a readable video item");
            actions.push(ItemAction::SetItemData {
                id: *new_id,
                data: VideoItem { audio: None, ..video }.to_data(),
            });
        }
        ItemAction::RemoveItem { .. } if item.kind != KIND => {
            let video = VideoItem::of(other).expect("a partner of a sound is a readable video item");
            actions.push(ItemAction::SetItemData {
                id: other.id,
                data: VideoItem { audio: None, ..video }.to_data(),
            });
        }
        _ => {}
    }
    actions
}

/// The JSON Schema of [`VideoItemAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(VideoItemAction)
}
