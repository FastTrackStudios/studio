//! The song's tracks: the arrange list, each track's channel name, its mixer
//! strip (fader, pan, kind) and the plug-ins inserted on it.
//!
//! Ported from LogicProFormatWriter (see the crate's `NOTICE`):
//! `logicx.inspect` (`mixer_strips`, `tracks`, `plugins`) and the channel join
//! of `logicx.projectdata` (`_audio_track_arrange_positions`,
//! `_ocua_for_ivne`), with the layouts of `PROJECTDATA_FORMAT.md` §15, §16.2,
//! §18 and §19.
//!
//! A track is an arrange row (`karT`, the list the arrange window draws). The
//! row points at a channel (`ivnE`, which holds the name), and the channel's
//! UUID is written into its mixer strip (`OCuA`: fader, pan, kind). A region's track
//! number is the row's 1-based place in that list.

use crate::rec::{REC_HEADER_SIZE, Rec, clip};

/// The `idx` of the arrange list's rows (`karT`).
const ARRANGE_IDX: u32 = 0x0004_0000;
/// The channel the master row points at; it is not a track a region sits on.
const MASTER_CHANNEL: u32 = 0x0050_0000;

/// What a mixer strip is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripKind {
    /// An audio track.
    Audio,
    /// A software-instrument track.
    Instrument,
    /// An aux channel.
    Aux,
    /// A bus.
    Bus,
    /// An input strip.
    Input,
    /// An output strip.
    Output,
    /// The master.
    Master,
    /// A ReWire channel.
    Rewire,
}

impl StripKind {
    fn from_type(byte: u8) -> Option<Self> {
        Some(match byte {
            0x40 => Self::Audio,
            0x41 | 0x49 => Self::Input,
            0x42 => Self::Aux,
            0x43 => Self::Instrument,
            0x44 | 0x4c => Self::Output,
            0x45 => Self::Bus,
            0x46 => Self::Master,
            0x4b => Self::Rewire,
            _ => return None,
        })
    }
}

/// A mixer channel strip (`OCuA`, §15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Strip {
    /// What the strip is.
    pub kind: StripKind,
    /// The strip's name, as its 16-byte field holds it.
    pub name: String,
    /// The strip's number among the strips of its kind (0-based).
    pub ordinal: u16,
    /// The number plug-ins on this strip refer to it by (`Plugin::strip`).
    pub slot: u32,
    /// The fader, 0 to 127 (90 is Logic's default, 0 dB).
    pub fader: u8,
    /// The pan, 0 (hard left) to 127 (hard right), 64 centre.
    pub pan: u8,
}

/// A plug-in inserted on a strip (`UCuA`, §16.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    /// The strip it sits on ([`Strip::slot`]).
    pub strip: u32,
    /// Its insert slot, 0-based.
    pub slot: u16,
    /// Its display name (`Channel EQ`, `AmpliTube 5`).
    pub name: String,
    /// Built into Logic (the display name is all there is of its identity).
    pub native: bool,
    /// An Audio Unit's type, subtype and manufacturer codes (`aufx`, `Chnl`, …).
    pub audio_unit: Option<[String; 3]>,
    /// The loaded preset's file name, when there is one.
    pub preset: String,
}

/// One track of the arrange list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// The 1-based place in the arrange list: the number a region carries.
    pub number: u16,
    /// The channel's name (`Audio 1`, `Kick`).
    pub name: String,
    /// The strip, when the channel's UUID leads to one.
    pub strip: Option<Strip>,
    /// The plug-ins inserted on the strip, in slot order.
    pub plugins: Vec<Plugin>,
    /// The track's colour as an index into Logic's palette (0 is the default).
    pub color_index: u8,
}

/// The mixer strips (§15): full strips only; the 14-byte placeholders are skipped.
#[must_use]
pub fn mixer_strips(recs: &[Rec<'_>]) -> Vec<Strip> {
    recs.iter().filter(|r| r.is(b"OCuA")).filter_map(strip).collect()
}

fn strip(rec: &Rec<'_>) -> Option<Strip> {
    let pay = rec.slice(REC_HEADER_SIZE, rec.raw.len());
    if pay.len() < 0x5a || u16::from_le_bytes([pay[0x0a], pay[0x0b]]) != 0x1235 {
        return None;
    }
    let kind = StripKind::from_type(pay[0x04])?;
    Some(Strip {
        kind,
        name: c_string(clip(pay, 0x3c, 0x4c)),
        ordinal: u16::from_le_bytes([pay[0x06], pay[0x07]]),
        slot: rec.u32_at(0x0c).unwrap_or(0) >> 16,
        fader: pay[0x55],
        pan: pay[0x59],
    })
}

/// The plug-ins on every strip (§16.2), in file order.
#[must_use]
pub fn plugins(recs: &[Rec<'_>]) -> Vec<Plugin> {
    const AU_TYPES: [&[u8; 4]; 12] = [
        b"aufx", b"aumu", b"aumf", b"augn", b"aumi", b"auol", b"aupn", b"aufc", b"aumx", b"avol", b"adsp", b"aunt",
    ];
    let mut out = Vec::new();
    for rec in recs.iter().filter(|r| r.is(b"UCuA")) {
        let pay = rec.slice(REC_HEADER_SIZE, rec.raw.len());
        if pay.len() < 0x90 {
            continue;
        }
        // 'GAME' is a literal marker for a built-in plug-in; an Audio Unit's type code is stored reversed.
        let native = &pay[0x84..0x88] == b"GAME";
        let au_type = reversed(&pay[0x88..0x8c]);
        if !native && !AU_TYPES.iter().any(|t| t[..] == au_type[..]) {
            continue;
        }
        let name_bytes = c_bytes(&pay[0x78..0x84]);
        let name = if name_bytes.iter().all(|b| (0x20..0x7f).contains(b)) {
            latin1(name_bytes)
        } else {
            String::new()
        };
        out.push(Plugin {
            strip: rec.u32_at(0x0c).unwrap_or(0) >> 16,
            slot: rec.u16_at(0x12).unwrap_or(0),
            name,
            native,
            audio_unit: (!native).then(|| {
                [
                    latin1(&au_type),
                    latin1(&reversed(&pay[0x8c..0x90])),
                    latin1(&reversed(&pay[0x84..0x88])),
                ]
            }),
            preset: latin1(c_bytes(clip(pay, 0x0e, pay.len()))),
        });
    }
    out
}

/// The arrange list (§18, §19): every populated row but the master's, with its
/// channel's name and strip.
#[must_use]
pub fn arrange_tracks(recs: &[Rec<'_>]) -> Vec<Track> {
    let strips: Vec<(&Rec<'_>, Strip)> = recs.iter().filter(|r| r.is(b"OCuA")).filter_map(|r| Some((r, strip(r)?))).collect();
    let all_plugins = plugins(recs);
    let mut out = Vec::new();
    let mut number = 0u16;
    for row in recs.iter().filter(|r| r.is(b"karT") && r.u32_at(0x08) == Some(ARRANGE_IDX)) {
        // Populated rows say 0x0000 at +0x14 (empty placeholders say 0x7FFF).
        if row.u16_at(0x14) != Some(0) || row.raw.len() < 0x4c {
            continue;
        }
        let Some(channel_idx) = row.u32_at(0x2a) else { continue };
        if channel_idx == MASTER_CHANNEL {
            continue;
        }
        number += 1;
        let channel = recs.iter().find(|r| r.is(b"ivnE") && r.u32_at(0x08) == Some(channel_idx));
        // The channel's UUID is written into its strip; where in the strip depends on the strip's shape, so look for it.
        let strip = channel
            .and_then(channel_uuid)
            .and_then(|uuid| strips.iter().find(|(rec, _)| rec.raw.windows(16).any(|w| w == uuid)))
            .map(|(_, s)| s.clone());
        let mut on_strip: Vec<Plugin> = strip
            .as_ref()
            .map(|s| all_plugins.iter().filter(|p| p.strip == s.slot).cloned().collect())
            .unwrap_or_default();
        on_strip.sort_by_key(|p| p.slot);
        out.push(Track {
            number,
            name: channel.map(channel_name).unwrap_or_default(),
            strip,
            plugins: on_strip,
            color_index: row.u8_at(0x28).map_or(0, |b| b >> 2),
        });
    }
    out
}

/// A channel's display name (§19): a length at +0xc2, the name at +0xc4.
fn channel_name(channel: &Rec<'_>) -> String {
    let len = usize::from(channel.u16_at(0xc2).unwrap_or(0));
    latin1(channel.slice(0xc4, 0xc4 + len))
}

/// A channel's UUID, found from the end of its name field so a renamed channel still resolves.
fn channel_uuid(channel: &Rec<'_>) -> Option<[u8; 16]> {
    let len = usize::from(channel.u16_at(0xc2)?);
    let at = 0xc4 + len + (len & 1) + 0x11f;
    <[u8; 16]>::try_from(channel.slice(at, at + 16))
        .ok()
        .filter(|u| u.iter().any(|&b| b != 0))
}

fn reversed(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().rev().copied().collect()
}

/// The bytes up to the first NUL.
fn c_bytes(bytes: &[u8]) -> &[u8] {
    bytes.split(|&b| b == 0).next().unwrap_or(&[])
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// A fixed-size text field: up to the first NUL, trimmed.
fn c_string(bytes: &[u8]) -> String {
    latin1(c_bytes(bytes)).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `UCuA` record with the fields `plugins` reads, the way §16.2 lays them out.
    fn insert(native: bool, name: &[u8], preset: &[u8]) -> Vec<u8> {
        let mut raw = vec![0u8; REC_HEADER_SIZE + 0x90];
        raw[..4].copy_from_slice(b"UCuA");
        raw[0x0c..0x10].copy_from_slice(&(7u32 << 16).to_le_bytes());
        raw[0x12..0x14].copy_from_slice(&3u16.to_le_bytes());
        let pay = REC_HEADER_SIZE;
        raw[pay + 0x0e..pay + 0x0e + preset.len()].copy_from_slice(preset);
        raw[pay + 0x78..pay + 0x78 + name.len()].copy_from_slice(name);
        if native {
            raw[pay + 0x84..pay + 0x88].copy_from_slice(b"GAME");
        } else {
            // An Audio Unit's codes are stored reversed: manufacturer, type, subtype.
            raw[pay + 0x84..pay + 0x88].copy_from_slice(b"NAMF");
            raw[pay + 0x88..pay + 0x8c].copy_from_slice(b"xfua");
            raw[pay + 0x8c..pay + 0x90].copy_from_slice(b"lnhC");
        }
        raw
    }

    #[test]
    fn a_built_in_plugin_is_native_and_an_audio_unit_carries_its_codes() {
        let builtin = insert(true, b"Channel EQ", b"#default.pst");
        let unit = insert(false, b"AmpliTube 5", b"");
        let recs = [
            Rec {
                tag: *b"UCuA",
                raw: &builtin,
            },
            Rec { tag: *b"UCuA", raw: &unit },
        ];
        let found = plugins(&recs);
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[0].name.as_str(), found[0].native, found[0].strip, found[0].slot),
            ("Channel EQ", true, 7, 3)
        );
        assert_eq!(found[0].preset, "#default.pst");
        assert_eq!(found[0].audio_unit, None);
        assert_eq!(found[1].name, "AmpliTube 5");
        assert_eq!(found[1].audio_unit, Some(["aufx".to_owned(), "Chnl".to_owned(), "FMAN".to_owned()]));
    }

    #[test]
    fn a_record_that_is_neither_built_in_nor_an_audio_unit_is_not_a_plugin() {
        let mut raw = insert(true, b"X", b"");
        raw[REC_HEADER_SIZE + 0x84..REC_HEADER_SIZE + 0x88].copy_from_slice(b"????");
        assert!(plugins(&[Rec { tag: *b"UCuA", raw: &raw }]).is_empty());
    }
}
