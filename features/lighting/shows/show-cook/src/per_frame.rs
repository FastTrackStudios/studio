//! Effects that play per frame (a library file's `frame` function or
//! `phaser`): no recipe the cue engine walks, but a function of the clock
//! run for every fixture every frame. The cook names no runtime for them:
//! the stage carries one ([`Stage::per_frame`](crate::Stage::per_frame)),
//! laid in where the stage is made (the effect library's), and
//! [`ItemLights`](crate::live_items::ItemLights) asks it, per playing clip
//! that names one of its effects, for that frame's values.
//!
//! A frame of one runs on the lighting tick, within the runtime's own time
//! budget. A phaser allocates nothing once warm; a Luau `frame` function
//! about what its script makes, one table a fixture (effect-library-folder
//! tests/frame_allocations.rs).

use std::collections::BTreeMap;

use fixture::{Attribute, ChanId};

/// The per-frame effects a stage can play.
pub trait PerFrameEffects: Send + Sync + std::fmt::Debug {
    /// `effect` plays per frame here.
    fn plays(&self, effect: &str) -> bool;
    /// A player of its own for one build of the lights, made on the
    /// control side, with what `clips` play and no more: each effect held
    /// is a script's whole machine, and a set keeps every song's lights.
    fn player(&self, clips: &[std::sync::Arc<PerFrameClip>]) -> Box<dyn PerFramePlayer>;
}

/// Plays per-frame effects, frame by frame.
pub trait PerFramePlayer: Send {
    /// `clip`'s values at `at`, written to `out` (emptied first). A frame
    /// that fails or runs over its budget gives the effect's last good one.
    fn frame(&mut self, clip: &PerFrameClip, at: PerFrameAt<'_>, out: &mut Vec<PerFrameValue>);
}

/// One clip playing a per-frame effect, made once when the lights are built.
#[derive(Debug, Clone, PartialEq)]
pub struct PerFrameClip {
    pub effect: String,
    /// The MAtricks preset the clip names, if it names one.
    pub matricks: Option<String>,
    /// The MAtricks set on the clip itself, over the preset (or the
    /// effect's own), if it sets any.
    pub tricks: Option<PerFrameTricks>,
    pub params: BTreeMap<String, f32>,
    /// Who it lights, in selection order.
    pub fixtures: Vec<PerFrameFixture>,
}

/// MAtricks set on a clip (its tricks and its phase along X), each over
/// what the preset or the effect has; `None` leaves that one as it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PerFrameTricks {
    pub block: Option<usize>,
    pub group: Option<usize>,
    pub wings: Option<usize>,
    /// Rows of this many (a clip's `Width`).
    pub interleave: Option<usize>,
    pub shuffle: Option<u32>,
    /// Phase across the units, degrees: the first at `.0`, the last at `.1`.
    pub phase: Option<(f32, f32)>,
}

/// One fixture a per-frame clip lights.
#[derive(Debug, Clone, PartialEq)]
pub struct PerFrameFixture {
    pub chan: ChanId,
    /// Where it hangs, metres.
    pub place: [f32; 3],
    pub groups: Vec<String>,
    pub can: Vec<Attribute>,
}

/// Where a per-frame clip is, this frame, and what the song plays there.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PerFrameAt<'a> {
    /// Since the clip started.
    pub secs: f32,
    pub beats: f32,
    pub bar_phase: f32,
    pub tempo: f32,
    /// The song around this frame: its hits, section and levels.
    pub music: MusicAt<'a>,
}

/// What a song's per-frame effects hear, worked out once when the song is
/// loaded or prepared (never per frame): each kit piece's hits, the
/// sections, and the levels by half beat. All in beats from the start of
/// the song, on its tempo map. A frame reads it with [`Music::at`], which
/// allocates nothing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Music {
    pub pieces: Vec<Piece>,
    /// In order, none overlapping.
    pub sections: Vec<SongSection>,
    pub levels: Levels,
}

/// One kit piece and its hits.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Piece {
    /// `kick`, `snare`…
    pub name: String,
    /// Each hit's beat and strength (0 to 1), sorted by beat.
    pub hits: Vec<(f64, f32)>,
}

/// One section of the song (a region).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SongSection {
    pub name: String,
    pub from: f64,
    pub to: f64,
}

/// The song's levels, 0 to 1, one a half beat from beat 0.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Levels {
    pub level: Vec<f32>,
    /// The tracks grouped by how bright each is in that half beat.
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    pub high: Vec<f32>,
    /// Each track's, by its name.
    pub tracks: Vec<(String, Vec<f32>)>,
}

/// One piece's hits around a moment: beats since the last and to the next
/// (infinite when there is none), and their strengths.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitAt {
    /// Its index in [`Music::pieces`].
    pub piece: usize,
    pub since: f32,
    /// Where the last one is, in the song's beats (0 when there is none).
    pub at: f32,
    pub strength: f32,
    pub next: f32,
    pub next_strength: f32,
}

/// The section playing at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SectionAt {
    /// Its index in [`Music::sections`].
    pub index: usize,
    /// Beats since it began, and how many it lasts.
    pub beats: f32,
    pub length: f32,
}

/// The song at one moment ([`Music::at`]): borrowed from the song's
/// [`Music`] and a frame's scratch.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MusicAt<'a> {
    pub music: Option<&'a Music>,
    pub hits: &'a [HitAt],
    pub section: Option<SectionAt>,
    pub level: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    /// Each track's level, in the order of [`Levels::tracks`].
    pub tracks: &'a [f32],
}

/// A frame's room for [`Music::at`], sized once for a song.
#[derive(Debug, Clone, Default)]
pub struct MusicScratch {
    hits: Vec<HitAt>,
    tracks: Vec<f32>,
}

impl MusicScratch {
    /// Room for `music`'s pieces and tracks.
    #[must_use]
    pub fn for_music(music: &Music) -> MusicScratch {
        MusicScratch {
            hits: Vec::with_capacity(music.pieces.len()),
            tracks: Vec::with_capacity(music.levels.tracks.len()),
        }
    }
}

impl Music {
    /// The song at `beat`: each piece's last and next hit, the section, and
    /// the levels between the half beats either side. Allocates nothing
    /// when `scratch` was made [`for_music`](MusicScratch::for_music).
    #[must_use]
    pub fn at<'a>(&'a self, beat: f64, scratch: &'a mut MusicScratch) -> MusicAt<'a> {
        scratch.hits.clear();
        for (piece, Piece { hits, .. }) in self.pieces.iter().enumerate() {
            let after = hits.partition_point(|(at, _)| *at <= beat);
            let last = after.checked_sub(1).and_then(|k| hits.get(k));
            let next = hits.get(after);
            #[expect(clippy::cast_possible_truncation, reason = "an effect counts in f32")]
            scratch.hits.push(HitAt {
                piece,
                since: last.map_or(f32::INFINITY, |(at, _)| (beat - at) as f32),
                at: last.map_or(0.0, |(at, _)| *at as f32),
                strength: last.map_or(0.0, |(_, s)| *s),
                next: next.map_or(f32::INFINITY, |(at, _)| (at - beat) as f32),
                next_strength: next.map_or(0.0, |(_, s)| *s),
            });
        }
        #[expect(clippy::cast_possible_truncation, reason = "an effect counts in f32")]
        let section = self
            .sections
            .iter()
            .position(|s| s.from <= beat && beat < s.to)
            .map(|index| SectionAt {
                index,
                beats: (beat - self.sections[index].from) as f32,
                length: (self.sections[index].to - self.sections[index].from) as f32,
            });
        let level = |curve: &[f32]| smoothed(curve, beat);
        scratch.tracks.clear();
        scratch.tracks.extend(self.levels.tracks.iter().map(|(_, curve)| level(curve)));
        MusicAt {
            music: Some(self),
            hits: &scratch.hits,
            section,
            level: level(&self.levels.level),
            low: level(&self.levels.low),
            mid: level(&self.levels.mid),
            high: level(&self.levels.high),
            tracks: &scratch.tracks,
        }
    }
}

/// `curve` (one value a half beat) at `beat`, between the half beats'
/// middles either side.
fn smoothed(curve: &[f32], beat: f64) -> f32 {
    if curve.is_empty() || !beat.is_finite() {
        return 0.0;
    }
    let x = (beat * 2.0 - 0.5).max(0.0);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a half beat of a song")]
    let k = x.floor() as usize;
    let at = |k: usize| curve.get(k.min(curve.len() - 1)).copied().unwrap_or(0.0);
    #[expect(clippy::cast_possible_truncation, reason = "an effect counts in f32")]
    let t = (x - x.floor()) as f32;
    at(k) + (at(k + 1) - at(k)) * t
}

/// One attribute a per-frame effect set.
#[derive(Debug, Clone, PartialEq)]
pub struct PerFrameValue {
    pub chan: ChanId,
    pub attr: Attribute,
    pub value: f32,
    /// Added to what is under it, rather than set.
    pub relative: bool,
}

/// A build's player and its scratch: a copy of the lights gets a player of
/// its own.
pub(crate) struct Playing {
    effects: std::sync::Arc<dyn PerFrameEffects>,
    /// The build's clips that play per frame.
    clips: std::sync::Arc<[std::sync::Arc<PerFrameClip>]>,
    pub(crate) player: Box<dyn PerFramePlayer>,
    pub(crate) values: Vec<PerFrameValue>,
    /// The frame's room for the song's music.
    pub(crate) scratch: MusicScratch,
}

impl Playing {
    pub(crate) fn new(
        effects: std::sync::Arc<dyn PerFrameEffects>,
        clips: std::sync::Arc<[std::sync::Arc<PerFrameClip>]>,
        music: Option<&Music>,
    ) -> Playing {
        let player = effects.player(&clips);
        Playing {
            effects,
            clips,
            player,
            values: Vec::with_capacity(256),
            scratch: music.map(MusicScratch::for_music).unwrap_or_default(),
        }
    }
}

impl Clone for Playing {
    fn clone(&self) -> Playing {
        Playing {
            scratch: self.scratch.clone(),
            ..Playing::new(self.effects.clone(), self.clips.clone(), None)
        }
    }
}
