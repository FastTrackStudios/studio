//! Live FX by meaning (the owner's): HIT, BUILD, FILL, STOP, and the
//! ending's SWELL and FINAL hits, each played from one button that picks
//! from the effects whose tags the playing look's palette of its kind
//! selects ([`Palette`]: the desk's tags, the look's added, what carries a
//! tag it leaves out left out), or a specific one chosen by hand.
//!
//! - **Hits** vary: one quickly after another, or hits at the same spacing
//!   (a rhythm), go to a clearly different type of hit ([`HitType`]), and
//!   never the same one twice in a row when there's another ([`Hits`]).
//! - **A build** grows from 0 to full: on a fader brought up by hand, or
//!   over a length in bars set before it fires, until the fader is
//!   grabbed ([`Build`]).
//! - **A fill** plays while held.
//!
//! The picks take their randomness as a number given (`roll`, 0 to 1), so
//! they're pure and tested; the app rolls.

/// What a live FX means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum FxKind {
    Hit,
    Build,
    Fill,
    Stop,
    Final,
    Swell,
}

impl FxKind {
    pub const ALL: [FxKind; 6] = [FxKind::Hit, FxKind::Build, FxKind::Fill, FxKind::Stop, FxKind::Final, FxKind::Swell];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            FxKind::Hit => "Hit",
            FxKind::Build => "Build",
            FxKind::Fill => "Fill",
            FxKind::Stop => "Stop",
            FxKind::Final => "Final",
            FxKind::Swell => "Swell",
        }
    }

    /// Its own name as a tag: what its palette selects until the desk says.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            FxKind::Hit => "hit",
            FxKind::Build => "build",
            FxKind::Fill => "fill",
            FxKind::Stop => "stop",
            FxKind::Final => "final",
            FxKind::Swell => "swell",
        }
    }
}

/// Something that can play live, with its tags.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Tagged {
    pub item: FxItem,
    pub tags: Vec<String>,
}

/// A palette as tags: what carries one of `any` and none of `not`.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Palette {
    pub any: Vec<String>,
    pub not: Vec<String>,
}

impl Palette {
    #[must_use]
    pub fn selects(&self, tags: &[String]) -> bool {
        tags.iter().any(|tag| self.any.contains(tag)) && !tags.iter().any(|tag| self.not.contains(tag))
    }

    /// The candidates it selects, in order.
    #[must_use]
    pub fn of(&self, candidates: &[Tagged]) -> Vec<Tagged> {
        candidates.iter().filter(|each| self.selects(&each.tags)).cloned().collect()
    }
}

/// One item of a palette: the desk's entries of a name (on every group
/// that has one), or a library effect.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum FxItem {
    Entry(String),
    Effect(String),
}

impl FxItem {
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            FxItem::Entry(name) | FxItem::Effect(name) => name,
        }
    }
}

/// The types of hit, told apart by name, so a run of hits can change type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum HitType {
    /// A flash of white, full.
    White,
    /// A bump of colour.
    Colour,
    /// The audience blinders.
    Blinder,
    /// A stab of strobe.
    Strobe,
    /// The movers snapping.
    Snap,
    Other,
}

impl HitType {
    /// The type a hit's tags say, else its name.
    #[must_use]
    pub fn of(hit: &Tagged) -> HitType {
        let tagged = HitType::named(&hit.tags.join(" "));
        if tagged == HitType::Other {
            HitType::named(hit.item.name())
        } else {
            tagged
        }
    }

    /// The type words say.
    #[must_use]
    pub fn named(name: &str) -> HitType {
        let name = name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
        if has(&["blind", "audience", "molefay"]) {
            HitType::Blinder
        } else if has(&["strobe", "stab", "flicker"]) {
            HitType::Strobe
        } else if has(&["snap", "mover", "beam", "sweep", "tilt"]) {
            HitType::Snap
        } else if has(&["white", "full", "flash", "open"]) {
            HitType::White
        } else if has(&[
            "red", "blue", "green", "amber", "colour", "color", "bump", "magenta", "cyan", "pink", "purple", "orange", "uv",
        ]) {
            HitType::Colour
        } else {
            HitType::Other
        }
    }
}

/// One from `palette` by `roll` (0 to 1), not among `avoid` when the
/// palette has another; those tagged `big` twice as likely when `big`.
#[must_use]
pub fn pick(palette: &[Tagged], avoid: &[FxItem], roll: f64, big: bool) -> Option<FxItem> {
    let fresh: Vec<&Tagged> = palette.iter().filter(|each| !avoid.contains(&each.item)).collect();
    let from: Vec<&Tagged> = if fresh.is_empty() { palette.iter().collect() } else { fresh };
    let weight = |each: &Tagged| {
        if big && each.tags.iter().any(|tag| tag == "big") {
            2.0
        } else {
            1.0
        }
    };
    let total: f64 = from.iter().map(|each| weight(each)).sum();
    let mut left = roll.clamp(0.0, 0.999_999) * total;
    for each in &from {
        left -= weight(each);
        if left < 0.0 {
            return Some(each.item.clone());
        }
    }
    from.last().map(|each| each.item.clone())
}

/// Hits closer than this are a run, milliseconds.
pub const QUICK_MS: f64 = 1_200.0;
/// Gaps within this share of each other are a rhythm.
const SAME_SPACING: f64 = 0.2;
/// Hits further apart than this are never a rhythm, milliseconds.
const RHYTHM_MS: f64 = 4_000.0;
/// The hits remembered.
const KEPT: usize = 4;

/// The hits (or stops) played lately: when, which, and of what type.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Hits {
    recent: Vec<(f64, FxItem, HitType)>,
}

impl Hits {
    /// Whether a hit at `now` belongs with the ones before it: soon after
    /// the last, or at the spacing the last two had.
    #[must_use]
    pub fn related(&self, now: f64) -> bool {
        let times: Vec<f64> = self.recent.iter().map(|(at, _, _)| *at).collect();
        let Some(last) = times.last() else { return false };
        let gap = now - last;
        if gap < QUICK_MS {
            return true;
        }
        match times.as_slice() {
            [.., before, last] => {
                let was = last - before;
                gap < RHYTHM_MS && was > 0.0 && (gap - was).abs() <= was * SAME_SPACING
            }
            _ => false,
        }
    }

    /// The hit to play at `now` from `palette` (`big`: the `big` ones
    /// likelier): in a run, one of another type than the last (and none of
    /// the last two) when the palette has one; else any but the last.
    #[must_use]
    pub fn next(&self, palette: &[Tagged], now: f64, roll: f64, big: bool) -> Option<FxItem> {
        let last = self.recent.last().map(|(_, item, kind)| (item.clone(), *kind));
        if self.related(now)
            && let Some((_, kind)) = &last
        {
            let recent: Vec<FxItem> = self.recent.iter().rev().take(2).map(|(_, item, _)| item.clone()).collect();
            let other: Vec<Tagged> = palette
                .iter()
                .filter(|each| HitType::of(each) != *kind && !recent.contains(&each.item))
                .cloned()
                .collect();
            if !other.is_empty() {
                return pick(&other, &[], roll, big);
            }
        }
        pick(palette, &last.map(|(item, _)| item).into_iter().collect::<Vec<_>>(), roll, big)
    }

    /// `item` played at `at`, its type from `palette` (by name when it's
    /// not there).
    pub fn played(&mut self, item: FxItem, at: f64, palette: &[Tagged]) {
        let kind = palette
            .iter()
            .find(|each| each.item == item)
            .map_or_else(|| HitType::named(item.name()), HitType::of);
        self.recent.push((at, item, kind));
        if self.recent.len() > KEPT {
            self.recent.remove(0);
        }
    }

    /// The last hit played.
    #[must_use]
    pub fn last(&self) -> Option<&FxItem> {
        self.recent.last().map(|(_, item, _)| item)
    }
}

/// A build firing: what it plays, how strong, how it's driven.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Build {
    pub item: FxItem,
    /// 0 to 1.
    pub strength: f32,
    /// Running on its own to full over this many bars, from `started`
    /// milliseconds; none: the fader's.
    pub length: Option<f32>,
    pub started: f64,
}

/// Beats a bar, for a build's length.
pub const BEATS_A_BAR: f64 = 4.0;

impl Build {
    /// The strength it has at `now` at `bpm`: running on its own, the
    /// share of its length gone; on the fader, as set.
    #[must_use]
    pub fn strength_at(&self, now: f64, bpm: f64) -> f32 {
        match self.length {
            Some(bars) if bars > 0.0 && bpm > 0.0 => {
                let long = f64::from(bars) * BEATS_A_BAR * 60_000.0 / bpm;
                ((now - self.started) / long).clamp(0.0, 1.0) as f32
            }
            _ => self.strength,
        }
    }

    /// Running on its own (not taken by the fader).
    #[must_use]
    pub fn running(&self) -> bool {
        self.length.is_some()
    }
}

/// The lengths a build can be set to before it fires, bars.
pub const LENGTHS: [f32; 4] = [1.0, 2.0, 4.0, 8.0];

/// What a page of Ignition's asks of the app, beyond a desk press.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LightAsk {
    /// What the busk asks of the desk, in order.
    Drives(Vec<crate::busk::Drive>),
    /// A saved look made, recorded, cleared, renamed, removed, its
    /// palettes changed.
    Look(crate::looks::LookPress),
    /// Effects run (a library effect added to a column where it has none).
    Fx(Vec<crate::desk::FxRun>),
    /// An item's tags: a desk entry's (every column's of its name) or a
    /// library effect's.
    Tags { item: FxItem, tags: Vec<String> },
    /// The tags the desk's palette of `kind` selects.
    KindTags { kind: FxKind, tags: Vec<String> },
    /// The colour presets, in order: each a name and its colour palettes.
    Presets(Vec<(String, Vec<String>)>),
    /// A colour picked (a gel, a mix): its palette made where the show has
    /// none of its name, and an entry of it added to each of `columns`
    /// without one. Nothing is lit by it: the page selects the entry.
    Gel { name: String, css: String, columns: Vec<u32> },
    /// The last edit of a look or the presets taken back.
    Undo,
    /// The last edit taken back, done again.
    Redo,
    /// A look of Ignition's library on the desk (seeded from the library
    /// through the venue's roles where the desk has none of its name) and
    /// played, by its id.
    FromLibrary(String),
    /// Another of the default venues ([`VENUES`]), by its id: its rig paired
    /// and the desk made for it, the look playing on it.
    Venue(String),
    /// AUTO: its queued look now (GO in auto).
    AutoGo,
    /// AUTO: another pick for the next look.
    Reroll,
    /// The show off the lights (by hand), or back on them.
    Manual(bool),
    /// A page of Ignition's opened (the look chip opens Looks, the colour
    /// chip Colour Presets).
    Open(crate::navigation::Tab),
}

/// Tags typed as words: by commas or spaces, lowercase, each once.
#[must_use]
pub fn tags_typed(words: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in words
        .split([',', ' '])
        .map(|word| word.trim().to_lowercase())
        .filter(|word| !word.is_empty())
    {
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}

/// A roll that holds still while nothing changes (the look, the band of
/// energy, the last hit and stop): what a pad shows as its next FX is
/// what a press fires, and it moves on once something is played.
#[must_use]
pub fn steady_roll(busk: &crate::busk::Busk) -> f64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for b in bytes.iter().copied().chain([0xff]) {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(busk.look.as_deref().unwrap_or_default().as_bytes());
    mix(busk.hits.last().map_or("", FxItem::name).as_bytes());
    mix(busk.stops.last().map_or("", FxItem::name).as_bytes());
    mix(&[(busk.energy.clamp(0.0, 1.0) * 20.0) as u8]);
    hash ^= hash >> 29;
    (hash % 10_000) as f64 / 10_000.0
}

/// The FX a press of `kind` fires now from `palette` (what the pad shows):
/// hits and the ending's final hits vary from the last ([`Hits::next`]),
/// stops from the last stop, the rest any of the palette; by
/// [`steady_roll`], so showing it and firing it agree.
#[must_use]
pub fn next_fx(busk: &crate::busk::Busk, kind: FxKind, palette: &[Tagged], now: f64) -> Option<Tagged> {
    let roll = steady_roll(busk);
    let item = match kind {
        FxKind::Hit => busk.hits.next(palette, now, roll, false),
        FxKind::Final => busk.hits.next(palette, now, roll, true),
        FxKind::Stop => busk.stops.next(palette, now, roll, false),
        FxKind::Build | FxKind::Fill | FxKind::Swell => pick(palette, &[], roll, false),
    }?;
    palette.iter().find(|each| each.item == item).cloned()
}

/// The venues Ignition ships with (owner, 2026-12-15), each by the id of
/// its folder in the lighting data and the name it's shown by. The first is
/// the one a session with no venue plays on.
pub const VENUES: [(&str, &str); 3] = [
    ("room138-cbu", "The Lab"),
    ("riverside", "Gearbox Theater"),
    ("norco", "Norco Theater"),
];

/// The name a default venue is shown by, from its id.
#[must_use]
pub fn venue_name(id: &str) -> Option<&'static str> {
    VENUES.iter().find(|(venue, _)| *venue == id).map(|(_, name)| *name)
}

#[cfg(test)]
mod venues {
    use super::*;

    #[test]
    fn each_default_venue_is_named_and_the_lab_comes_first() {
        assert_eq!(VENUES[0], ("room138-cbu", "The Lab"));
        assert_eq!(venue_name("riverside"), Some("Gearbox Theater"));
        assert_eq!(venue_name("norco"), Some("Norco Theater"));
        assert_eq!(venue_name("somewhere"), None);
    }
}
