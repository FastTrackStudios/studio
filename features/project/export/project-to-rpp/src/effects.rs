//! A track's effects as REAPER keeps them: its `<FXCHAIN>`, each slot a
//! `BYPASS` line and its plug-in's block, as the import (`rpp-to-project`'s
//! `carry::chain`) reads them back.
//!
//! Written so far: a track's chain whose every slot is one of these, each
//! on or bypassed, online or offline, and the chain itself on or off (the
//! track's `FX` line):
//!
//! - **a JS effect:** `<JS path "">`, its slider line, and what its
//!   `@serialize` wrote in a `<JS_SER>` block, as REAPER saves one;
//! - **a VST3:** `<VST "name" "" 0 "" 0{class id} "">` and its state in
//!   REAPER's chunk ([`vst3_chunk`]). REAPER finds a VST3 by its class id:
//!   with no file and no number it plays one alike, sample for sample (a
//!   Pro-Q 4 REAPER saved, its header's file and number taken out).
//!
//! Not yet, each listed: a chain holding anything else (CLAP, AU, VST2 and
//! Studio's own), a slot set other than through its
//! state (a parameter value, a wet below full), a chain that isn't a plain
//! list (pins, keys, lanes), an input chain, an item's, the master's, and
//! an effect parameter's envelope.

use std::fmt::Write as _;

use base64::Engine as _;
use effect_chains::{Owner, old::Slot};
use project::ProjectState;
use track::TrackId;

/// REAPER's base64 line width in a plug-in's block.
const LINE: usize = 128;

/// A JS effect's slider line and what its `@serialize` wrote, out of a
/// slot's state (the slider line, a zero byte, the bytes: `plugin_host`'s
/// `State::jsfx`, as the import keeps one).
fn js_state(slot: &Slot) -> Option<(String, Vec<u8>)> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(slot.state.as_deref()?).ok()?;
    let zero = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    let sliders = String::from_utf8(bytes[..zero].to_vec()).ok()?;
    Some((sliders, bytes.get(zero + 1..).unwrap_or_default().to_vec()))
}

/// REAPER's chunk around a VST3's component and controller state, as
/// base64 lines (`rpp`'s `plugin_state` reads it back), for a plug-in on a
/// stereo pair:
///
/// - a header of its own: a plug-in id (0: REAPER goes by the class id),
///   the magic `0xfeed5eee`, the input pins and their channel masks (1, 2),
///   the output pins (1, 2), the payload's size, then `1` and four zero
///   bytes more;
/// - the payload: the component's length, `1`, the component, the
///   controller's length, `0`, the controller;
/// - a trailer of its own: six zero bytes (an empty program name).
///
/// Each part is its own run of lines 128 characters wide, as REAPER writes
/// them: a Pro-Q 4's chunk REAPER saved re-encodes so line for line.
fn vst3_chunk(component: &[u8], controller: &[u8]) -> Vec<String> {
    let mut payload = Vec::with_capacity(16 + component.len() + controller.len());
    for (part, flag) in [(component, 1u32), (controller, 0)] {
        payload.extend_from_slice(&u32::try_from(part.len()).unwrap_or(u32::MAX).to_le_bytes());
        payload.extend_from_slice(&flag.to_le_bytes());
        payload.extend_from_slice(part);
    }
    let mut header = Vec::with_capacity(64);
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&0xfeed_5eee_u32.to_le_bytes());
    for pins in [[1u64, 2], [1, 2]] {
        header.extend_from_slice(&2u32.to_le_bytes());
        for mask in pins {
            header.extend_from_slice(&mask.to_le_bytes());
        }
    }
    header.extend_from_slice(&u32::try_from(payload.len()).unwrap_or(u32::MAX).to_le_bytes());
    header.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0]);
    let lines = |bytes: &[u8]| -> Vec<String> {
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        encoded
            .as_bytes()
            .chunks(LINE)
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect()
    };
    let mut all = lines(&header);
    all.extend(lines(&payload));
    all.extend(lines(&[0; 6]));
    all
}

/// A VST3 slot's block: its header naming it by class id, its state.
fn vst3_block(slot: &Slot, class: &str) -> Option<String> {
    if class.len() != 32 || !class.chars().all(|c| c.is_ascii_hexdigit()) || slot.name.contains('"') {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(slot.state.as_deref()?).ok()?;
    let state = plugin_host::State(bytes);
    let (component, controller) = state.vst3_parts()?;
    let name = if slot.name.starts_with("VST3:") {
        slot.name.clone()
    } else {
        format!("VST3: {}", slot.name)
    };
    let mut text = format!("      <VST \"{name}\" \"\" 0 \"\" 0{{{}}} \"\"\n", class.to_ascii_uppercase());
    for line in vst3_chunk(component, controller) {
        let _ = writeln!(text, "        {line}");
    }
    text.push_str("      >\n");
    Some(text)
}

/// Slot `slot`'s block, if it's one this writes, set only through its state.
fn block(slot: &Slot) -> Option<String> {
    if slot.wet != 1.0 || !slot.params.is_empty() {
        return None;
    }
    if let Some(class) = slot.effect.0.strip_prefix("vst3:") {
        let plugin = vst3_block(slot, class)?;
        return Some(format!(
            "      BYPASS {} {} 0\n{plugin}      FLOATPOS 0 0 0 0\n      WAK 0 0\n",
            u8::from(!slot.enabled),
            u8::from(slot.offline)
        ));
    }
    let path = slot.effect.0.strip_prefix("js:")?;
    if path.contains('"') {
        return None;
    }
    let (sliders, serialized) = js_state(slot)?;
    let mut text = String::new();
    let _ = writeln!(text, "      BYPASS {} {} 0", u8::from(!slot.enabled), u8::from(slot.offline));
    let _ = writeln!(text, "      <JS {path} \"\"\n        {sliders}\n      >");
    if !serialized.is_empty() {
        let encoded = base64::engine::general_purpose::STANDARD.encode(&serialized);
        text.push_str("      <JS_SER\n");
        for line in encoded.as_bytes().chunks(LINE) {
            let _ = writeln!(text, "        {}", String::from_utf8_lossy(line));
        }
        text.push_str("      >\n");
    }
    let _ = writeln!(text, "      FLOATPOS 0 0 0 0\n      WAK 0 0");
    Some(text)
}

/// Track `track`'s chain as an `FX` line and its `<FXCHAIN>`, if it has
/// one and every slot of it is written; `None` for no chain.
pub(crate) fn chain(project: &ProjectState, track: TrackId) -> Option<Result<String, usize>> {
    let chain = project.effects.chain(Owner::Track(track))?;
    // A bypassed chain is the track's `FX 0`; its slots are as they'd play.
    let playing = signal::Chain {
        bypass: false,
        ..chain.clone()
    };
    let Ok(slots) = effect_chains::slots::slots_of(&playing) else {
        return Some(Err(chain.lanes.iter().map(|lane| lane.blocks.len()).sum::<usize>().max(1)));
    };
    if slots.is_empty() {
        return None;
    }
    let blocks: Option<Vec<String>> = slots.iter().map(block).collect();
    let Some(blocks) = blocks else {
        return Some(Err(slots.len()));
    };
    let mut text = format!(
        "    FX {}\n    <FXCHAIN\n      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n",
        u8::from(!chain.bypass)
    );
    for block in blocks {
        text.push_str(&block);
    }
    text.push_str("    >\n");
    Some(Ok(text))
}

/// How many slots the project's chains hold that aren't written.
pub(crate) fn unwritten(project: &ProjectState) -> usize {
    project
        .effects
        .chains()
        .iter()
        .map(|owned| match owned.owner {
            Owner::Track(track) => match chain(project, track) {
                Some(Err(count)) => count,
                _ => 0,
            },
            _ => effect_chains::slots::slots_of(&owned.chain).map_or(1, |slots| slots.len()),
        })
        .sum()
}
