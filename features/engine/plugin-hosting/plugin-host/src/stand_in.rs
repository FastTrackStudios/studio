//! A VST2 no host here plays, played by the VST3 of the same plug-in, or by
//! its Audio Unit where it has no VST3, with the VST2's chunk turned into
//! that one's state.
//!
//! - **Which one:** the one whose name is the VST2's, alone or after its
//!   maker (`FabFilter Pro-C 3.vst` is FabFilter's `Pro-C 3`). A VST3 before
//!   an Audio Unit.
//! - **An Audio Unit** (Neural DSP's Parallax X is installed as a VST2 and
//!   an Audio Unit, no VST3): its class info with the chunk under
//!   `jucePluginState`, where JUCE's Audio Units keep the very bytes their
//!   VST2s do, and under `vstdata`, Apple's own name for a VST2's chunk.
//!   What's done in its window is turned back ([`stand_in_chunk`]).
//! - **FabFilter's** (`FFBS`): a VST2's chunk is its values (`FFBS`, a
//!   version, a count, that many floats) and then its preset (`FC3p`,
//!   `FQ4p`…: its name, author, notes). The VST3 keeps the values as its
//!   component's state, closed by `FFpr`, 1, 0, and the preset as its
//!   controller's. Settled by the Coco mix (REAPER 7.86, macOS): Pro-C 3
//!   and Pro-Q 4 each saved as both, and all 242 FabFilter VST3s in it
//!   that keep `FFBS` close it so.
//! - **A VST2 wrapped as a VST3** (its class id is the VST2's: `VST`, the
//!   VST2's four-letter id, its name's first nine letters, as Steinberg's
//!   wrapper makes it: LiquidSonics' Seventh Heaven): the component's
//!   state is the wrapper's, `VstW` and then the chunk as a bank (`CcnK`,
//!   `FBCh`), big-endian, as the VST3 saves it itself.
//! - **What the VST3 saved itself**, its window having been used since: that,
//!   as it is.
//! - **Anything else:** the chunk as the component's state, as it is. A
//!   plug-in that refuses it starts at its defaults.

use alloc::{format, string::String, vec::Vec};

use crate::{Descriptor, Format, PluginId, State};

/// The VST3 or Audio Unit that plays a VST2, and its state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandIn {
    pub id: PluginId,
    /// The VST2's chunk as its state; none without a chunk.
    pub state: Option<State>,
}

/// The plug-in of `plugins` that stands in for VST2 `wanted`, with `chunk`
/// (its saved state) as its own: the VST3 of its name, else the Audio Unit.
/// None for anything but a VST2, or when neither is named as it is.
#[must_use]
pub fn stand_in(wanted: &PluginId, chunk: Option<&[u8]>, plugins: &[Descriptor]) -> Option<StandIn> {
    if wanted.format != Format::Vst {
        return None;
    }
    let name = squeezed(vst2_name(&wanted.id));
    let named_so = |format| {
        plugins
            .iter()
            .filter(|plugin| plugin.id.format == format)
            .find(|plugin| name == squeezed(&plugin.name) || name == squeezed(&[plugin.vendor.as_str(), plugin.name.as_str()].concat()))
    };
    let id = named_so(Format::Vst3).or_else(|| named_so(Format::Au))?.id.clone();
    Some(StandIn {
        state: chunk.map(|chunk| stand_in_state(chunk, &id)),
        id,
    })
}

/// `chunk`, a VST2's (or what its stand-in saved since), as the state of
/// `playing`, the plug-in standing in for it.
#[must_use]
pub fn stand_in_state(chunk: &[u8], playing: &PluginId) -> State {
    match playing.format {
        Format::Vst3 => vst3_state(chunk, &playing.id),
        Format::Au => au_state(chunk, &playing.id),
        Format::Clap | Format::Vst | Format::Lv2 | Format::Js | Format::BuiltIn => State(chunk.to_vec()),
    }
}

/// The VST2's chunk in `saved`, what an Audio Unit standing in for it
/// (`playing`) saved: what a song keeps, so its slot stays the VST2's, for
/// a machine that has that. None when there's none in it, or for another
/// format.
#[must_use]
pub fn stand_in_chunk(saved: &[u8], playing: &PluginId) -> Option<State> {
    (playing.format == Format::Au)
        .then(|| JUCE_STATE.iter().find_map(|key| binary_data(saved, key)))?
        .map(|chunk| State(chunk.to_vec()))
}

/// A VST2's name, from its file: `FabFilter Pro-C 3.vst` is
/// `FabFilter Pro-C 3` (`.vst`, `.dll`, `.so`, `.dylib` or `.vst.dylib`).
fn vst2_name(file: &str) -> &str {
    let file = file.rsplit(['/', '\\']).next().unwrap_or(file);
    [".vst.dylib", ".vst", ".dll", ".so", ".dylib"]
        .iter()
        .find_map(|extension| {
            file.len()
                .checked_sub(extension.len())
                .filter(|&at| file[at..].eq_ignore_ascii_case(extension))
                .map(|at| &file[..at])
        })
        .unwrap_or(file)
}

/// A name as names are compared: its letters and digits, lower case.
fn squeezed(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// `chunk`, a VST2's, as the state of VST3 class `class` (its id's hex).
/// What that VST3 saved itself is its state already, kept as it is.
#[must_use]
pub fn vst3_state(chunk: &[u8], class: &str) -> State {
    let saved = State(chunk.to_vec());
    // To the last byte: a chunk may begin with what reads as two lengths.
    if saved
        .vst3_parts()
        .is_some_and(|(component, controller)| 8 + component.len() + controller.len() == chunk.len())
    {
        return saved;
    }
    if let Some((values, preset)) = fabfilter_parts(chunk) {
        let mut component = Vec::with_capacity(values.len() + FFPR.len());
        component.extend_from_slice(values);
        component.extend_from_slice(&FFPR);
        return State::vst3(&component, preset);
    }
    match wrapped_id(class) {
        Some(id) => State::vst3(&wrapper_state(chunk, id), &[]),
        None => State::vst3(chunk, &[]),
    }
}

/// `chunk`, a VST2's, as the state of the Audio Unit of codes `id`
/// (`aumf.NPAX.NDSP`): its class info, a property list. What that Audio
/// Unit saved itself (a binary property list) is its state already.
fn au_state(chunk: &[u8], id: &str) -> State {
    if chunk.starts_with(b"bplist00") {
        return State(chunk.to_vec());
    }
    let mut info = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
         <key>name</key><string>Untitled</string><key>version</key><integer>0</integer>",
    );
    for (key, code) in ["type", "subtype", "manufacturer"].iter().zip(id.split('.')) {
        let code = code.bytes().fold(0u32, |code, byte| code << 8 | u32::from(byte));
        info.push_str(&format!("<key>{key}</key><integer>{code}</integer>"));
    }
    let data = base64(chunk);
    for key in JUCE_STATE {
        info.push_str(&format!("<key>{key}</key><data>{data}</data>"));
    }
    info.push_str("</dict></plist>");
    State(info.into_bytes())
}

/// Where an Audio Unit's class info has its VST2's chunk: JUCE's own name
/// for it, then Apple's.
const JUCE_STATE: [&str; 2] = ["jucePluginState", "vstdata"];

/// The data under `key` in `list`, a binary property list whose top is a
/// dictionary (as `CFPropertyList` writes a class info).
fn binary_data<'a>(list: &'a [u8], key: &str) -> Option<&'a [u8]> {
    let number = |at: usize, size: usize| {
        let bytes = list.get(at..at.checked_add(size)?)?;
        bytes
            .iter()
            .try_fold(0usize, |number, byte| Some(number.checked_mul(256)? + usize::from(*byte)))
    };
    // The last 32 bytes: how wide its offsets and its references are, how
    // many objects, which one is the top, and where the offsets begin.
    let trailer = list.starts_with(b"bplist00").then(|| list.len().checked_sub(32))??;
    let (offset, reference) = (number(trailer + 6, 1)?, number(trailer + 7, 1)?);
    let (top, offsets) = (number(trailer + 16, 8)?, number(trailer + 24, 8)?);
    // An object's kind, how many it holds, and where they begin.
    let object = |index: usize| {
        let at = number(offsets.checked_add(index.checked_mul(offset)?)?, offset)?;
        let marker = number(at, 1)?;
        match marker & 15 {
            15 => {
                let size = 1 << (number(at + 1, 1)? & 3);
                Some((marker >> 4, number(at + 2, size)?, at + 2 + size))
            }
            count => Some((marker >> 4, count, at + 1)),
        }
    };
    let held = |(_, count, at): (usize, usize, usize)| list.get(at..at.checked_add(count)?);
    let (0xD, count, at) = object(top)? else { return None };
    let referred = |index: usize| object(number(at.checked_add(index.checked_mul(reference)?)?, reference)?);
    let index = (0..count).find(|index| referred(*index).filter(|name| name.0 == 5).and_then(held) == Some(key.as_bytes()))?;
    referred(count.checked_add(index)?).filter(|data| data.0 == 4).and_then(held)
}

/// `bytes` as a property list's `<data>` holds them.
fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let group = (0..3).fold(0u32, |group, at| group << 8 | u32::from(three.get(at).copied().unwrap_or(0)));
        for at in 0..4 {
            let letter = LETTERS[(group >> (18 - 6 * at)) as usize & 63];
            text.push(if at <= three.len() { letter as char } else { '=' });
        }
    }
    text
}

/// What closes the values in a FabFilter VST3's component state.
const FFPR: [u8; 12] = *b"FFpr\x01\x00\x00\x00\x00\x00\x00\x00";

/// A FabFilter chunk's values (`FFBS`, version, count, that many floats)
/// and its preset after them; none for another's.
fn fabfilter_parts(chunk: &[u8]) -> Option<(&[u8], &[u8])> {
    if chunk.get(..4)? != b"FFBS" {
        return None;
    }
    let count = u32::from_le_bytes(chunk.get(8..12)?.try_into().ok()?) as usize;
    let end = count.checked_mul(4)?.checked_add(12)?;
    (end <= chunk.len()).then(|| chunk.split_at(end))
}

/// The VST2's four-letter id in a wrapped VST2's class id (`VST7H_1…` is
/// `7H_1`); none for a VST3's own.
fn wrapped_id(class: &str) -> Option<[u8; 4]> {
    let byte = |at: usize| u8::from_str_radix(class.get(at * 2..at * 2 + 2)?, 16).ok();
    let head: Option<Vec<u8>> = (0..7).map(byte).collect();
    let head = head?;
    (class.len() == 32 && head.starts_with(b"VST")).then(|| [head[3], head[4], head[5], head[6]])
}

/// Steinberg's VST2 wrapper's state: `VstW` (its header's size 8, version
/// 1, not bypassed), then `chunk` as an opaque bank of plug-in `id`.
fn wrapper_state(chunk: &[u8], id: [u8; 4]) -> Vec<u8> {
    let length = u32::try_from(chunk.len()).unwrap_or(u32::MAX);
    let mut state = Vec::with_capacity(176 + chunk.len());
    state.extend_from_slice(b"VstW");
    for word in [8u32, 1, 0] {
        state.extend_from_slice(&word.to_be_bytes());
    }
    state.extend_from_slice(b"CcnK");
    // From the bank's magic to its end: five words, 128 kept bytes, the
    // chunk's length and the chunk.
    state.extend_from_slice(&length.saturating_add(152).to_be_bytes());
    state.extend_from_slice(b"FBCh");
    state.extend_from_slice(&2u32.to_be_bytes());
    state.extend_from_slice(&id);
    // Its version (a VST2's chunk doesn't say it: 0) and its program
    // count (0, as the VST3 saves its own).
    state.extend_from_slice(&[0; 8]);
    state.extend_from_slice(&[0; 128]);
    state.extend_from_slice(&length.to_be_bytes());
    state.extend_from_slice(chunk);
    state
}
