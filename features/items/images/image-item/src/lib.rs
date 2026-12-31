//! The image kind of item: a still (PNG, JPEG) or an animated picture (GIF,
//! APNG) on the timeline, shown in the arrangement as a strip of itself.
//!
//! Where it sits, how long and its fades are [`item::Item`]'s, as for every
//! kind. What's its own is in [`item::Item::data`], one field per fact: the
//! file it shows, named as an audio item names its media (`source`), so the
//! media bay, relinking and sharing a song find it; and what that file is
//! ([`ImageInfo`]), once something has looked.
//!
//! It makes no sound and no engine part plays it: an animated one goes
//! round at its own speed for as long as the item is ([`ImageItem::into_loop`]).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::{String, ToString as _};

use item::{Item, ItemId, KindData, KindValue};
use media::MediaId;
use track::TrackId;

/// What the image kind's items say they are.
pub const KIND: &str = "image";

/// How long a still is when it's put in the song, seconds.
pub const STILL_SECONDS: f64 = 4.0;

/// The files that are one, by extension (lower case).
pub const EXTENSIONS: [&str; 5] = ["png", "apng", "jpg", "jpeg", "gif"];

/// Whether `path`'s name says it's an image.
#[must_use]
pub fn is_image(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, kind)| EXTENSIONS.iter().any(|known| known.eq_ignore_ascii_case(kind)))
}

/// What an image file is, as whoever read it found it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageInfo {
    /// In pixels, as it's shown (turned as its file says).
    pub width: u32,
    pub height: u32,
    /// How long it takes to go round once, seconds; 0 for a still.
    pub seconds: f64,
}

impl ImageInfo {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.width > 0 && self.height > 0 && self.seconds.is_finite() && self.seconds >= 0.0
    }

    /// How long it is when it's put in the song: once round, or
    /// [`STILL_SECONDS`].
    #[must_use]
    pub fn length(&self) -> f64 {
        if self.seconds > 0.0 { self.seconds } else { STILL_SECONDS }
    }
}

/// An image item's own fields.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageItem {
    /// The file it shows.
    pub source: MediaId,
    /// What that file is, once known.
    pub info: Option<ImageInfo>,
}

const SOURCE: &str = "source";
const WIDTH: &str = "width";
const HEIGHT: &str = "height";
const SECONDS: &str = "seconds";

impl ImageItem {
    /// Showing `source`, not yet looked at.
    #[must_use]
    pub fn new(source: impl Into<String>) -> ImageItem {
        ImageItem {
            source: MediaId(source.into()),
            info: None,
        }
    }

    /// The fields, read from an item's data. `None` without a source, or
    /// with what the file is only partly there or out of range.
    #[must_use]
    pub fn from_data(data: &KindData) -> Option<ImageItem> {
        let Some(KindValue::Text(source)) = data.get(SOURCE) else {
            return None;
        };
        let number = |key| match data.get(key) {
            Some(KindValue::Number(n)) => Some(*n),
            _ => None,
        };
        let pixels = |n: f64| (n >= 1.0 && n <= f64::from(u32::MAX) && n == f64::from(n as u32)).then_some(n as u32);
        let info = if [WIDTH, HEIGHT, SECONDS].iter().any(|key| data.contains_key(*key)) {
            Some(ImageInfo {
                width: pixels(number(WIDTH)?)?,
                height: pixels(number(HEIGHT)?)?,
                seconds: number(SECONDS)?,
            })
        } else {
            None
        };
        (!source.is_empty() && info.is_none_or(|info| info.is_valid())).then(|| ImageItem {
            source: MediaId(source.clone()),
            info,
        })
    }

    /// The fields as an item's data.
    #[must_use]
    pub fn to_data(&self) -> KindData {
        let mut data = KindData::from([(SOURCE.to_string(), KindValue::Text(self.source.0.clone()))]);
        if let Some(info) = self.info {
            data.extend([
                (WIDTH.to_string(), KindValue::Number(f64::from(info.width))),
                (HEIGHT.to_string(), KindValue::Number(f64::from(info.height))),
                (SECONDS.to_string(), KindValue::Number(info.seconds)),
            ]);
        }
        data
    }

    /// An image item showing this, on `track` at `position` for `length` seconds.
    #[must_use]
    pub fn item(&self, id: ItemId, track: TrackId, position: f64, length: f64) -> Item {
        Item {
            data: self.to_data(),
            ..Item::new(id, track, KIND, position, length)
        }
    }

    /// The image fields of `item`, if it's a readable image item.
    #[must_use]
    pub fn of(item: &Item) -> Option<ImageItem> {
        (item.kind == KIND).then(|| ImageItem::from_data(&item.data)).flatten()
    }

    /// How far round an animated picture `seconds` long is, `into` seconds
    /// into `item` (its offset and rate counted); 0 for a still.
    #[must_use]
    pub fn into_loop(item: &Item, into: f64, seconds: f64) -> f64 {
        if seconds > 0.0 {
            let at = (item.offset + into * item.rate) % seconds;
            if at < 0.0 { at + seconds } else { at }
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn animated() -> ImageItem {
        ImageItem {
            info: Some(ImageInfo {
                width: 320,
                height: 180,
                seconds: 1.5,
            }),
            ..ImageItem::new("Media/Loop.gif")
        }
    }

    #[test]
    fn its_fields_are_read_back_and_a_broken_one_is_not() {
        for image in [ImageItem::new("Media/Cover.png"), animated()] {
            let item = image.item(ItemId(1), TrackId(1), 2.0, 4.0);
            assert_eq!(ImageItem::of(&item), Some(image));
        }
        let mut data = animated().to_data();
        data.remove(HEIGHT);
        assert_eq!(ImageItem::from_data(&data), None, "half of what the file is");
        data.insert(HEIGHT.into(), KindValue::Number(0.5));
        assert_eq!(ImageItem::from_data(&data), None);
        assert_eq!(ImageItem::from_data(&ImageItem::new("").to_data()), None);
        let sound = Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.0);
        assert_eq!(ImageItem::of(&sound), None);
    }

    #[test]
    fn a_still_has_a_length_of_its_own_and_an_animation_its_once_round() {
        let still = ImageInfo {
            seconds: 0.0,
            ..animated().info.unwrap()
        };
        assert_eq!((still.length(), animated().info.unwrap().length()), (STILL_SECONDS, 1.5));
    }

    #[test]
    fn an_animation_goes_round_from_the_items_offset_at_its_rate() {
        let item = Item {
            offset: 0.5,
            rate: 2.0,
            ..animated().item(ItemId(1), TrackId(1), 0.0, 6.0)
        };
        assert_eq!(ImageItem::into_loop(&item, 0.25, 1.5), 1.0);
        assert_eq!(ImageItem::into_loop(&item, 0.75, 1.5), 0.5, "round again");
        assert_eq!(ImageItem::into_loop(&item, 0.75, 0.0), 0.0, "a still");
    }

    #[test]
    fn a_file_is_one_by_its_name() {
        assert!(is_image("Media/Cover.PNG") && is_image("a.jpeg") && is_image("b.gif"));
        assert!(!is_image("Media/Bass.wav") && !is_image("png"));
    }
}
