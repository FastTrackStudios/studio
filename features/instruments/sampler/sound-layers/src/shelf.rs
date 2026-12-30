//! The sounds there are to choose from, and how one plays in a part.

use alloc::string::{String, ToString};

use crate::{HitSound, Part, Source};

/// A sound pack a layer can play, as a list of them shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Sound {
    /// As a [`Source`] names it.
    pub pack: String,
    pub name: String,
    /// The library it's from.
    pub library: String,
    /// What it is there: `Kick`, `Rack Tom 1`.
    pub kind: String,
}

/// One thing a pack can play, and the keys that play it there.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Articulation {
    pub name: String,
    pub low_key: u8,
    pub high_key: u8,
}

/// What a drum struck as usual is called in a pack, the likeliest first.
const PLAIN: [&str; 9] = ["hit", "bow", "ride", "tip", "closed", "crash", "cent", "head", "edge"];

/// What is there beside it: a hand on the cymbal, a stick on the rim. Known
/// by a part of its name, which has something plain in it as often as not
/// (`Hit Wires Off`, `Tight Tip`).
const SPECIAL: [&str; 17] = [
    "choke", "mute", "buzz", "roll", "flam", "ruff", "stick", "rim", "off", "bell", "open", "tight", "loose", "pedal", "chick", "ching",
    "brush",
];

impl Articulation {
    /// Whether `key` plays it in its pack.
    #[must_use]
    pub fn under(&self, key: u8) -> bool {
        (self.low_key..=self.high_key).contains(&key)
    }

    /// Whether a pack with these is played by its keys. With several by name
    /// it isn't: one of them is playing, whichever key is struck.
    #[must_use]
    pub fn by_key(all: &[Articulation]) -> bool {
        all.windows(2).all(|pair| pair[0].name == pair[1].name)
    }

    /// How far it is from what a drum answers when `key` is struck as usual.
    fn unusual(&self, key: u8) -> (bool, bool, usize) {
        let name = self.name.to_lowercase();
        let plain = PLAIN.iter().position(|word| name.contains(word));
        (
            SPECIAL.iter().any(|word| name.contains(word)),
            !self.under(key),
            plain.unwrap_or(PLAIN.len()),
        )
    }
}

impl Source {
    /// `pack`, which has `articulations`, as `part` plays it.
    ///
    /// By the pack's own keys where it is laid out for them and has something
    /// under every key of the part; else each of the part's hits plays the
    /// one thing of the pack that is nearest to it: the plain stroke rather
    /// than a choke or a rim, and rather what the pack has under that key.
    #[must_use]
    pub fn in_part(part: &Part, pack: &str, articulations: &[Articulation]) -> Source {
        let bare = Source {
            pack: pack.to_string(),
            ..Source::default()
        };
        let under_all = part.hits.iter().all(|hit| {
            let mut keys = hit.low_key..=hit.high_key;
            keys.all(|key| articulations.iter().any(|articulation| articulation.under(key)))
        });
        if under_all && Articulation::by_key(articulations) {
            return bare;
        }
        let nearest = |key: u8| articulations.iter().min_by_key(|one| one.unusual(key));
        let first = part.hits.first();
        let Some(usual) = nearest(first.map_or(0, |hit| hit.low_key)) else {
            return bare;
        };
        // Another hit has a sound of its own where the pack has it under that
        // very key: the rim of a snare that was laid out as this one is.
        let own = part.hits.iter().skip(1).filter_map(|hit| {
            let one = articulations.iter().find(|one| one.under(hit.low_key) && *one != usual)?;
            let Source { key, articulation, .. } = Source::playing(pack, one);
            Some(HitSound {
                hit: hit.name.clone(),
                key,
                articulation,
            })
        });
        Source {
            on_hits: own.collect(),
            ..Source::playing(pack, usual)
        }
    }

    /// `pack` playing one `articulation` of it, whatever key is struck.
    #[must_use]
    pub fn playing(pack: &str, articulation: &Articulation) -> Source {
        Source {
            pack: pack.to_string(),
            articulation: Some(articulation.name.clone()).filter(|name| !name.is_empty()),
            key: Some(articulation.low_key),
            ..Source::default()
        }
    }
}
