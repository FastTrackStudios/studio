//! A track's and the master's effects as REAPER keeps them: a chain block,
//! each slot a `BYPASS` line and its plug-in's block, as the import
//! (`rpp-to-project`'s `carry::chain`) reads them back.
//!
//! Written so far: a track's chain, its input chain (`<FXCHAIN_REC>`) and
//! the master's (`<MASTERFXLIST>` in the project) whose every slot is one
//! of these, each on or bypassed, online or offline, and the chain itself
//! on or off (the track's `FX` line, the project's `MASTER_FX`; an input
//! chain has no such switch):
//!
//! - **a JS effect:** `<JS path "">`, its slider line, and what its
//!   `@serialize` wrote in a `<JS_SER>` block, as REAPER saves one;
//! - **a VST3:** `<VST "name" "" 0 "" 0{class id} "">` and its state in
//!   REAPER's chunk ([`vst_chunk`]). REAPER finds a VST3 by its class id:
//!   with no file and no number it plays one alike, sample for sample (a
//!   Pro-Q 4 REAPER saved, its header's file and number taken out);
//! - **a VST2:** `<VST "name" file 0 "">` and its chunk the same way: REAPER
//!   finds it by its file (ReaEQ REAPER saved, its number and id taken out);
//! - **a CLAP:** `<CLAP "name" id "">` and its stream in a `<STATE>` block
//!   (REAPER's `CFG` and `<IN_PINS>` lines aren't needed: a Pro-Q 4 without
//!   them plays alike);
//! - **an Audio Unit:** `<AU "name" "maker: name" "" 0 0 0>` and its lines
//!   as REAPER wrote them (it finds the unit by its name: AULowpass with its
//!   type, subtype and maker numbers zeroed plays alike).
//! - **one of REAPER's own effects the import plays as Studio's** (ReaEQ,
//!   ReaComp, ReaVerbate): the block REAPER wrote, which its slot keeps
//!   ([`rpp::original`]), while its values are the ones it was converted to.
//!   Once one is changed it is Studio's own. Its parameters' envelopes go
//!   the same way, as REAPER wrote them while the lanes they became are
//!   unchanged; once one is, they're listed as not written.
//!
//! Each of those proved with REAPER rendering what it saved and what this
//! wrote from it: alike, sample for sample, every plug-in changing the
//! sound.
//!
//! **A parameter's envelope** on a VST3, VST2, CLAP or Audio Unit slot is a
//! `<PARMENV index minimum maximum default>` block after the slot's
//! plug-in, its points in the parameter's own units over the range it was
//! read with (REAPER takes them so, and reads the range from the plug-in,
//! not the header); one made here runs 0 to 1. A JS slider's envelope is
//! written the same way when it was read with its range (the slider's,
//! from REAPER's header). Either one's automation items are its
//! `POOLEDENVINST` lines, as on a track's envelope.
//!
//! **A parameter's modulation** (REAPER's LFO, audio control or link) is the
//! `<PROGRAMENV>` block REAPER wrote, which its effect keeps
//! ([`rpp::original::MODULATION`]): Studio plays the parameter unmodulated.
//!
//! **On a track wider than a pair** (REAPER's `NCHAN`, which the import
//! reads as its chains' width), each VST and CLAP is on the pins REAPER
//! gave it: a VST's every pin in its header, a CLAP's moved ones in its
//! `<IN_PINS>` and `<OUT_PINS>` blocks (`PIN 0 0 2`: pin 0 on channels 1
//! and 3). A block's key (a sidechain on channels 3 and up) is those pins,
//! as the import reads it: written with them. A key with no pins is
//! refused (the Studio EQ keyed as a Pro-Q's band was).
//!
//! Not yet, each listed: a chain holding anything else (Studio's own
//! blocks, a VST2 played as its VST3), a slot set other than through its
//! state (a parameter value), a chain that isn't a plain
//! list (lanes, a key with no pins), an item's chain, an input chain switched off
//! as one, a JS slider's envelope made here (no range read with it: the
//! slider's is the script's).
//!
//! **A slot's own bypass envelope** is `<PARMENV 0:bypass 0 1 0.5>`:
//! REAPER numbers it past the plug-in's parameters (ReaEQ's is `16:bypass`)
//! and finds it by its name, any number playing alike.

use std::fmt::Write as _;

use automation::{Envelope, EnvelopeTime, ParameterRange, SLOT_BYPASS, Target};
use base64::Engine as _;
use effect_chains::{Owner, old::Slot};
use project::ProjectState;
use rpp::original::{Original, digest};
use track::TrackId;

/// REAPER's base64 line width in a plug-in's block.
pub(crate) const LINE: usize = 128;

/// A JS effect's slider line and what its `@serialize` wrote, out of a
/// slot's state (the slider line, a zero byte, the bytes: `plugin_host`'s
/// `State::jsfx`, as the import keeps one).
fn js_state(slot: &Slot) -> Option<(String, Vec<u8>)> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(slot.state.as_deref()?).ok()?;
    let zero = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    let sliders = String::from_utf8(bytes[..zero].to_vec()).ok()?;
    Some((sliders, bytes.get(zero + 1..).unwrap_or_default().to_vec()))
}

/// A run of base64 lines, as REAPER breaks them.
fn lines(bytes: &[u8]) -> Vec<String> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    encoded
        .as_bytes()
        .chunks(LINE)
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect()
}

/// A VST3's payload in REAPER's chunk: the component's length, `1`, the
/// component, the controller's length, `0`, the controller.
fn vst3_payload(component: &[u8], controller: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(16 + component.len() + controller.len());
    for (part, flag) in [(component, 1u32), (controller, 0)] {
        payload.extend_from_slice(&u32::try_from(part.len()).unwrap_or(u32::MAX).to_le_bytes());
        payload.extend_from_slice(&flag.to_le_bytes());
        payload.extend_from_slice(part);
    }
    payload
}

/// REAPER's chunk around a VST's own bytes (a VST3's [`vst3_payload`], a
/// VST2's chunk), as base64 lines (`rpp`'s `plugin_state` reads it back),
/// for a plug-in on `pins` (none: on a stereo pair):
///
/// - a header of its own: a plug-in id (0: REAPER goes by the class id),
///   the magic `0xfeed5eee`, the input pins and their channel masks (1, 2
///   on a pair), the output pins (1, 2), the payload's size, then `1` and four zero
///   bytes more;
/// - the payload;
/// - a trailer of its own: six zero bytes (an empty program name).
///
/// Each part is its own run of lines 128 characters wide, as REAPER writes
/// them: a Pro-Q 4's chunk REAPER saved re-encodes so line for line. (A
/// VST2's header REAPER wrote has other bytes in the last eight and the
/// trailer; with these, ReaEQ plays alike.)
fn vst_chunk(payload: &[u8], pins: Option<&signal::Pins>) -> Vec<String> {
    let stereo = [(0, 1), (1, 2)];
    let (inputs, outputs) = pins.map_or((&stereo[..], &stereo[..]), |pins| (&pins.inputs[..], &pins.outputs[..]));
    let mut header = Vec::with_capacity(64);
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&0xfeed_5eee_u32.to_le_bytes());
    for pins in [inputs, outputs] {
        let masks = pin_masks(pins);
        header.extend_from_slice(&u32::try_from(masks.len()).unwrap_or(u32::MAX).to_le_bytes());
        for mask in masks {
            header.extend_from_slice(&mask.to_le_bytes());
        }
    }
    header.extend_from_slice(&u32::try_from(payload.len()).unwrap_or(u32::MAX).to_le_bytes());
    header.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0]);
    let mut all = lines(&header);
    all.extend(lines(payload));
    all.extend(lines(&[0; 6]));
    all
}

/// Every pin's channel mask, by pin number (a pin not named: on none), as
/// a VST's header lists them.
fn pin_masks(pins: &[(u32, u64)]) -> Vec<u64> {
    let count = pins.iter().map(|(pin, _)| *pin as usize + 1).max().unwrap_or(0);
    let mut masks = vec![0; count];
    for (pin, mask) in pins {
        masks[*pin as usize] = *mask;
    }
    masks
}

/// A CLAP's pins moved off their own channel, as its `<IN_PINS>` and
/// `<OUT_PINS>` blocks: `PIN 4 2 3`, pin 4 on channels 3 and 4 (counted
/// from 0); `PIN 2`, on none.
fn clap_pins(pins: &signal::Pins) -> String {
    let mut text = String::new();
    for (name, pins) in [("IN_PINS", &pins.inputs), ("OUT_PINS", &pins.outputs)] {
        if pins.is_empty() {
            continue;
        }
        let _ = writeln!(text, "        <{name}");
        for (pin, mask) in pins {
            let channels: String = (0..64)
                .filter(|channel| mask & (1 << channel) != 0)
                .map(|channel| format!(" {channel}"))
                .collect();
            let _ = writeln!(text, "          PIN {pin}{channels}");
        }
        text.push_str("        >\n");
    }
    text
}

/// A VST3 slot's block: its header naming it by class id, its state.
fn vst3_block(slot: &Slot, class: &str, pins: Option<&signal::Pins>) -> Option<String> {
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
    for line in vst_chunk(&vst3_payload(component, controller), pins) {
        let _ = writeln!(text, "        {line}");
    }
    text.push_str("      >\n");
    Some(text)
}

/// The slot's name for REAPER's header: as it is when it says its format
/// (`VST: ReaEQ (Cockos)`), else with it in front; none with a quote in it.
fn header_name(slot: &Slot, format: &str) -> Option<String> {
    if slot.name.contains('"') {
        return None;
    }
    Some(if slot.name.starts_with(&format!("{format}:")) {
        slot.name.clone()
    } else {
        format!("{format}: {}", slot.name)
    })
}

/// A slot's state as the bytes its plug-in saved (base64 in the slot).
fn state_bytes(slot: &Slot) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(slot.state.as_deref()?).ok()
}

/// A VST2 slot's block: its header naming its file, its chunk.
fn vst2_block(slot: &Slot, file: &str, pins: Option<&signal::Pins>) -> Option<String> {
    if file.is_empty() || file.contains('"') {
        return None;
    }
    let name = header_name(slot, "VST")?;
    let mut text = format!("      <VST \"{name}\" \"{file}\" 0 \"\"\n");
    for line in vst_chunk(&state_bytes(slot)?, pins) {
        let _ = writeln!(text, "        {line}");
    }
    text.push_str("      >\n");
    Some(text)
}

/// A CLAP slot's block: its header naming its id, its stream.
fn clap_block(slot: &Slot, id: &str, pins: Option<&signal::Pins>) -> Option<String> {
    if id.is_empty() || id.contains(['"', ' ']) {
        return None;
    }
    let name = header_name(slot, "CLAP")?;
    let mut text = format!(
        "      <CLAP \"{name}\" {id} \"\"\n{}        <STATE\n",
        pins.map(clap_pins).unwrap_or_default()
    );
    for line in lines(&state_bytes(slot)?) {
        let _ = writeln!(text, "          {line}");
    }
    text.push_str("        >\n      >\n");
    Some(text)
}

/// An Audio Unit slot's block: its header naming it, its lines as REAPER
/// wrote them (the import keeps them as they were).
fn au_block(slot: &Slot, id: &str) -> Option<String> {
    let state = slot.state.as_deref()?;
    if id.is_empty() || id.contains('"') || state.trim_start().starts_with('<') {
        return None;
    }
    let name = header_name(slot, "AU")?;
    let mut text = format!("      <AU \"{name}\" \"{id}\" \"\" 0 0 0\n");
    for line in state.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let _ = writeln!(text, "        {line}");
    }
    text.push_str("      >\n");
    Some(text)
}

/// A slot's block as REAPER wrote it, of an effect of REAPER's played as
/// Studio's own (one still as it was converted: [`pinned_slots`]).
fn original_block(slot: &Slot) -> Option<String> {
    let original = Original::parse(slot.state.as_deref()?)?;
    let custom = if slot.name == original.shown { "" } else { &slot.name };
    Some(original.block(custom)?.iter().map(|line| format!("      {line}\n")).collect())
}

/// Whether slot `slot`'s plug-in is one whose parameters' envelopes are
/// written: a VST3, VST2, CLAP or Audio Unit.
fn normalised(slot: &Slot) -> bool {
    slot.effect
        .0
        .split_once(':')
        .is_some_and(|(format, _)| matches!(format, "vst3" | "vst" | "clap" | "au" | "auv3"))
}

/// The parameter `envelope` is of, if it's one written with its slot `slot`:
/// timed in seconds; the slot's bypass, or on a JS slot one read with its
/// slider's range.
fn parameter_of(slot: &Slot, envelope: &Envelope) -> Option<u32> {
    let Target::Parameter { slot: of, index } = Target::from_address(&envelope.target)? else {
        return None;
    };
    let js = slot.effect.0.starts_with("js:") && envelope.range.is_some();
    let written = of == slot.id && (index == SLOT_BYPASS || normalised(slot) || js) && envelope.time == EnvelopeTime::Seconds;
    written.then_some(index)
}

/// The range a parameter envelope made here (none read with it) runs over.
const NORMALIZED: ParameterRange = ParameterRange {
    minimum: 0.0,
    maximum: 1.0,
    default: 0.5,
};

/// Slot `slot`'s parameter envelopes, each a `<PARMENV>` block, its points
/// in the parameter's own units, and its automation items (`POOLEDENVINST`,
/// numbered on from `instances`; a pool's points run 0 to 1 along the
/// range, as REAPER keeps them).
fn parameter_envelopes(project: &ProjectState, slot: &Slot, instances: &mut i32) -> String {
    let bpm = project.tempo.tempo_at(time::Seconds(0.0));
    let mut text = String::new();
    for envelope in project.automation.envelopes() {
        let Some(index) = parameter_of(slot, envelope) else { continue };
        let range = envelope.range.unwrap_or(NORMALIZED);
        let plain = Envelope {
            points: envelope
                .points
                .iter()
                .map(|point| curve::Point {
                    value: range.plain(point.value),
                    ..*point
                })
                .collect(),
            ..envelope.clone()
        };
        // REAPER numbers a slot's bypass past its plug-in's parameters
        // (`16:bypass` on ReaEQ), a count the import doesn't keep, and finds
        // it by its name: `0:bypass` plays alike.
        let parameter = if index == SLOT_BYPASS {
            "0:bypass".to_owned()
        } else {
            index.to_string()
        };
        let header = format!("PARMENV {parameter} {} {} {}", range.minimum, range.maximum, range.default);
        text.push_str(&crate::envelopes::chunk(project, &plain, &header, instances, bpm, "      "));
    }
    text
}

/// The envelopes REAPER wrote for the effect of its own that `slot` was,
/// while the lanes they became are as they were.
fn original_envelopes(project: &ProjectState, slot: &Slot, instances: &mut i32) -> Option<Vec<String>> {
    let original = Original::parse(slot.state.as_deref()?)?;
    let lanes: Vec<(u32, &Envelope)> = project
        .automation
        .envelopes()
        .iter()
        .filter_map(|envelope| match Target::from_address(&envelope.target)? {
            Target::Parameter { slot: of, index } if of == slot.id && index != SLOT_BYPASS => Some((index, envelope)),
            _ => None,
        })
        .collect();
    // An automation item put on one here plays over what REAPER's is.
    if lanes
        .iter()
        .any(|(_, envelope)| project.automation_items.on(envelope.id).next().is_some())
    {
        return None;
    }
    let lanes = lanes.into_iter().map(|(index, envelope)| (index, lane(envelope))).collect();
    let pool = |id| project.automation_items.pool(automation::PoolId(id)).map(played);
    original.envelopes(&lanes, pool, instances)
}

/// `pool`'s [`digest`], as the import took it.
fn played(pool: &automation::Pool) -> u64 {
    let points = pool
        .points
        .iter()
        .map(|point| [point.at, point.value, f64::from(point.shape.to_reaper()), point.tension]);
    digest(true, points.chain([[pool.length, 0.0, 0.0, 0.0]]))
}

/// `envelope`'s [`digest`], as the import took it.
fn lane(envelope: &Envelope) -> u64 {
    let points = envelope
        .points
        .iter()
        .map(|point| [point.at, point.value, f64::from(point.shape.to_reaper()), point.tension]);
    digest(!envelope.bypassed, points)
}

/// Whether `envelope` is written with its slot's block in a written chain.
pub(crate) fn parameter_written(project: &ProjectState, envelope: &Envelope) -> bool {
    project.effects.chains().iter().any(|owned| {
        matches!(written_chain(project, owned.owner), Some(Ok(_)))
            && pinned_slots(&owned.chain).is_ok_and(|(slots, _)| {
                slots.iter().any(|slot| {
                    parameter_of(slot, envelope).is_some()
                        || matches!(Target::from_address(&envelope.target), Some(Target::Parameter { slot: of, index }) if of == slot.id && index != SLOT_BYPASS)
                            && original_envelopes(project, slot, &mut 0).is_some()
                })
            })
    })
}

/// Slot `slot`'s block, if it's one this writes, set only through its
/// state, with its parameters' envelopes.
fn block(project: &ProjectState, slot: &Slot, kept: &Kept, instances: &mut i32) -> Option<String> {
    let pins = kept.pins.as_ref();
    if !slot.params.is_empty() {
        return None;
    }
    // REAPER writes one only when it isn't all wet.
    let wet = if slot.wet == 1.0 {
        String::new()
    } else {
        format!("      WET {} 0\n", slot.wet)
    };
    let effect = slot.effect.0.as_str();
    let (format, id) = effect.split_once(':')?;
    let plugin = match format {
        // Its pins are in the block it was read from.
        "fts" => Some(original_block(slot)),
        "vst3" => Some(vst3_block(slot, id, pins)),
        "vst" => Some(vst2_block(slot, id, pins)),
        "clap" => Some(clap_block(slot, id, pins)),
        // The import keeps no pins for these: none to write.
        _ if pins.is_some() => return None,
        "au" | "auv3" => Some(au_block(slot, id)),
        _ => None,
    };
    if let Some(plugin) = plugin {
        let plugin = plugin?;
        let mut envelopes = parameter_envelopes(project, slot, instances);
        for line in original_envelopes(project, slot, instances).into_iter().flatten() {
            let _ = writeln!(envelopes, "      {line}");
        }
        envelopes.push_str(&kept.modulation());
        return Some(format!(
            "      BYPASS {} {} 0\n{plugin}{wet}      FLOATPOS 0 0 0 0\n{envelopes}      WAK 0 0\n",
            u8::from(!slot.enabled),
            u8::from(slot.offline),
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
    text.push_str(&wet);
    let _ = writeln!(text, "      FLOATPOS 0 0 0 0");
    text.push_str(&parameter_envelopes(project, slot, instances));
    text.push_str(&kept.modulation());
    let _ = writeln!(text, "      WAK 0 0");
    Some(text)
}

/// A chain's slots and what each keeps beside them (its pins, its
/// parameters' modulation): a block keyed through its pins (a
/// sidechain on the track's channels 3 and up, as the import reads one) is
/// that plug-in on those pins, its key with them. A key with no pins is
/// refused, as everything else a slot can't hold. An effect of REAPER's
/// played as Studio's own is its original while its values are untouched.
fn pinned_slots(chain: &signal::Chain) -> Result<(Vec<Slot>, Vec<Kept>), effect_chains::slots::MappingError> {
    // A macro whose values are in its effects is written with them.
    let mut plain = chain.clone().with_running_macros();
    let mut kept = Vec::new();
    for block in plain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks) {
        if block.pins.is_some() {
            block.key = None;
        }
        kept.push(Kept {
            pins: block.pins.take(),
            modulation: block.texts.remove(rpp::original::MODULATION),
        });
        if let Some(original) = block.state.as_deref().and_then(Original::parse) {
            if original.untouched(&block.params) {
                block.params.clear();
            } else {
                block.state = None;
            }
        }
    }
    Ok((effect_chains::slots::slots_of(&plain)?, kept))
}

/// What a block keeps of REAPER's that a slot can't hold.
struct Kept {
    pins: Option<signal::Pins>,
    /// Its parameters' `<PROGRAMENV>` blocks, a line each.
    modulation: Option<String>,
}

impl Kept {
    /// The modulation at a slot's indent.
    fn modulation(&self) -> String {
        let mut text = String::new();
        for line in self.modulation.iter().flat_map(|lines| lines.lines()) {
            let deeper = if line.starts_with(['<', '>']) { "" } else { "  " };
            let _ = writeln!(text, "      {deeper}{line}");
        }
        text
    }
}

/// `owner`'s chain played as it would be with its own switch on, and its
/// slots' blocks, if it has one and every slot of it is written; `None`
/// for no chain, the slots it can't write otherwise.
fn slots_written(project: &ProjectState, owner: Owner, instances: &mut i32) -> Option<Result<(bool, String), usize>> {
    let chain = project.effects.chain(owner)?;
    // A bypassed chain is its owner's switch (`FX 0`, `MASTER_FX 0`); its
    // slots are as they'd play.
    let playing = signal::Chain {
        bypass: false,
        ..chain.clone()
    };
    let Ok((slots, kept)) = pinned_slots(&playing) else {
        return Some(Err(chain.lanes.iter().map(|lane| lane.blocks.len()).sum::<usize>().max(1)));
    };
    if slots.is_empty() {
        return None;
    }
    let blocks: Option<Vec<String>> = slots
        .iter()
        .zip(&kept)
        .map(|(slot, kept)| block(project, slot, kept, instances))
        .collect();
    let Some(blocks) = blocks else {
        return Some(Err(slots.len()));
    };
    Some(Ok((chain.bypass, blocks.concat())))
}

/// How many channels track `track` carries, when more than a pair: its
/// chains run over them (the import reads REAPER's `NCHAN` as their width).
pub(crate) fn channels(project: &ProjectState, track: TrackId) -> Option<u16> {
    [Owner::Track(track), Owner::Input(track)]
        .into_iter()
        .filter_map(|owner| project.effects.chain(owner))
        .map(|chain| chain.inputs.max(chain.outputs))
        .max()
        .filter(|channels| *channels > 2)
}

/// The chain header REAPER opens each `<FXCHAIN>`-like block with.
const HEADER: &str = "      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n";

/// Track `track`'s chain as an `FX` line and its `<FXCHAIN>`, if it has
/// one and every slot of it is written; `None` for no chain.
pub(crate) fn chain(project: &ProjectState, track: TrackId, instances: &mut i32) -> Option<Result<String, usize>> {
    Some(
        slots_written(project, Owner::Track(track), instances)?
            .map(|(bypass, blocks)| format!("    FX {}\n    <FXCHAIN\n{HEADER}{blocks}    >\n", u8::from(!bypass))),
    )
}

/// Track `track`'s input chain (what it records through) as its
/// `<FXCHAIN_REC>`, as REAPER saves one after the track's `<FXCHAIN>`.
/// REAPER has no switch for the whole input chain: a bypassed one isn't
/// written.
pub(crate) fn input_chain(project: &ProjectState, track: TrackId, instances: &mut i32) -> Option<Result<String, usize>> {
    let chain = project.effects.chain(Owner::Input(track))?;
    if chain.bypass {
        return Some(Err(
            effect_chains::slots::slots_of(&chain.clone().with_running_macros()).map_or(1, |slots| slots.len().max(1))
        ));
    }
    Some(slots_written(project, Owner::Input(track), instances)?.map(|(_, blocks)| format!("    <FXCHAIN_REC\n{HEADER}{blocks}    >\n")))
}

/// The master's chain as the project's `MASTER_FX` line and its
/// `<MASTERFXLIST>`, one level further out than a track's.
pub(crate) fn master_chain(project: &ProjectState, instances: &mut i32) -> Option<Result<String, usize>> {
    Some(slots_written(project, Owner::Master, instances)?.map(|(bypass, blocks)| {
        let inner: String = format!("{HEADER}{blocks}")
            .lines()
            .map(|line| format!("{}\n", line.strip_prefix("  ").unwrap_or(line)))
            .collect();
        format!("  MASTER_FX {}\n  <MASTERFXLIST\n{inner}  >\n", u8::from(!bypass))
    }))
}

/// `owner`'s chain as it's written, if it's one of the chains written (its
/// automation items numbered from 0: for asking, not for writing).
fn written_chain(project: &ProjectState, owner: Owner) -> Option<Result<String, usize>> {
    let instances = &mut 0;
    match owner {
        Owner::Track(track) => chain(project, track, instances),
        Owner::Input(track) => input_chain(project, track, instances),
        Owner::Master => master_chain(project, instances),
        Owner::Item(_) | Owner::Monitoring | Owner::Mastering => None,
    }
}

/// How many slots the project's chains hold that aren't written.
pub(crate) fn unwritten(project: &ProjectState) -> usize {
    project
        .effects
        .chains()
        .iter()
        .map(|owned| match owned.owner {
            Owner::Track(_) | Owner::Input(_) | Owner::Master => match written_chain(project, owned.owner) {
                Some(Err(count)) => count,
                _ => 0,
            },
            Owner::Item(_) | Owner::Monitoring | Owner::Mastering => {
                effect_chains::slots::slots_of(&owned.chain.clone().with_running_macros()).map_or(1, |slots| slots.len())
            }
        })
        .sum()
}
