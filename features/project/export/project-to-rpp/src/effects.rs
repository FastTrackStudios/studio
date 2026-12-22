//! A track's effects as REAPER keeps them: its `<FXCHAIN>`, each slot a
//! `BYPASS` line and its plug-in's block, as the import (`rpp-to-project`'s
//! `carry::chain`) reads them back.
//!
//! Written so far: a track's chain whose every slot is a **JS effect**
//! (`<JS path "">`, its slider line, and what its `@serialize` wrote in a
//! `<JS_SER>` block, as REAPER saves one), each on or bypassed, online or
//! offline, and the chain itself on or off (the track's `FX` line).
//!
//! Not yet, each listed: a chain holding anything but JS effects (VST3,
//! CLAP, AU, VST2 and Studio's own), a slot set other than through its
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

/// Slot `slot`'s block, if it's one this writes: a JS effect, set only
/// through its state.
fn block(slot: &Slot) -> Option<String> {
    let path = slot.effect.0.strip_prefix("js:")?;
    if slot.wet != 1.0 || !slot.params.is_empty() || path.contains('"') {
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
