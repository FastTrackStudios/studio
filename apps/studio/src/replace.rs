//! A preview and the single document step it describes. Offline originals
//! retain their slot IDs, opaque state, automation and sidechain routing.
mod bass_enhancer;
mod delay;
mod gate;
pub(crate) mod kit;
mod room;
mod shown;
mod xml;
use base64::Engine as _;
use dioxus::prelude::*;
use effect_chains::{BlockId, EffectsAction, Owner};
use item::{ItemId, KindValue};
use mixer_view_model::inserts;
use parameters::{Holder, ParameterId};
use project::{ProjectAction, ProjectState};
use serde_json::{Value, json};
use signal::{Block, ChainAction};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
};
use track::TrackId;

#[derive(Default, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Choice {
    block: Option<u64>,
    matching: bool,
    /// Every plug-in from another maker in the song, running here or not.
    every: bool,
    pub restore: bool,
    track: Option<u64>,
    print: Option<String>,
    #[serde(skip_serializing)]
    confirm: Option<String>,
}
impl Choice {
    /// Whether it is about the inserts that don't run here, so that the
    /// engine has to say which: not when inserts are named, or all of them.
    pub fn needs_missing(&self) -> bool {
        !self.restore && !self.every && self.block.is_none()
    }
    pub fn for_insert(song: &ProjectState, id: Option<BlockId>) -> Self {
        let block = id.map(|id| id.0);
        let restore = id.is_some_and(|id| mixer_view_model::originals::of(song, id).is_some());
        Self {
            block,
            restore,
            ..Self::default()
        }
    }
}
/// Whether `insert` is one to replace with ours: a plug-in. One of ours that
/// doesn't run lacks a file, and its window is where that is chosen.
pub(crate) fn offers(song: &ProjectState, insert: BlockId) -> bool {
    let block = song.effects.block(insert.0);
    block.is_some_and(|(_, _, block)| matches!(block.kind, signal::BlockKind::Plugin(_)))
}
pub(crate) struct Plan {
    pub actions: Vec<actions::Action>,
    pub lines: Vec<String>,
    prints: BTreeSet<u64>,
    pub token: String,
}
impl Plan {
    pub fn report(&self) -> Value {
        json!({"preview":self.lines,"print_tracks":self.prints,"confirm":(!self.actions.is_empty()).then_some(&self.token),"applied":false})
    }
}
pub(crate) mod bass_channel_state;

pub(crate) fn substitute(id: &str) -> Option<&'static str> {
    Some(match id {
        "Parallax X.vst" | "Parallax X.dll" | "aumf.NPAX.NDSP" | "5653544E504158706172616C6C617878" => "bass-channel",
        "ABCDEF019182FAEB544C61624D694D6D" => "mic-modeling",
        id if bass_enhancer::matches(id) => "bass-enhancer",
        "ABCDEF019182FAEB424C5341536C6E63" => "gate",
        "ABCDEF019182FAEB5346504456787475" => "pitch-correction",
        "5653545275756D76616C68616C6C6172" | "5653547665653376616C68616C6C6176" => "reverb",
        "com.FabFilter.preset-discovery.Saturn.2" | "8D067533D8A0491DBAA36C064C6ABBFB" => "saturation",
        "com.FabFilter.Pro-Q.4" | "ED57BD725C60467EA64DD2F400758B6F" => "eq",
        "com.FabFilter.Pro-C.3" | "79F415E3C8E74807AD5DA3CF7024F618" | "B0A765D64EFE42FA8C7EFA87BF5DA0A9" => "comp",
        "com.FabFilter.preset-discovery.Pro-R.2" => "reverb",
        "com.FabFilter.preset-discovery.Timeless.3" => "delay",
        file if file.to_ascii_lowercase().starts_with("reatune.") => "pitch-correction",
        _ => return None,
    })
}

/// Whether `block` is a plug-in from outside: not one of ours, nor a script
/// that runs in our own engine.
fn from_outside(block: &Block) -> bool {
    use plugin_host::Format;
    match block.kind.processor().format {
        Format::Clap | Format::Vst | Format::Vst3 | Format::Au | Format::Lv2 => true,
        Format::Js | Format::BuiltIn => false,
    }
}

fn state(old: &Block) -> Vec<u8> {
    let bytes = old
        .state
        .as_ref()
        .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
        .unwrap_or_default();
    let component = if old.kind.processor().format == plugin_host::Format::Vst3 {
        bytes
            .first_chunk::<4>()
            .and_then(|n| bytes.get(4..)?.get(..u32::from_le_bytes(*n) as usize))
            .unwrap_or_default()
    } else {
        &bytes
    };
    component.to_vec()
}
pub(crate) fn settings(old: &Block, new: &mut Block) -> String {
    let data = state(old);
    let component = data.as_slice();
    match new.kind.processor().id.as_str() {
        "bass-channel" => bass_channel_state::carry(component, new),
        "eq" => match rpp_to_project::studio_eq_settings(component) {
            Ok(values) => {
                new.params.extend(values);
                format!("{} EQ settings carried", new.params.len())
            }
            Err(why) => format!("EQ defaults · {why}"),
        },
        "mic-modeling" => mic(component, new),
        "bass-enhancer" => bass_enhancer::carry(component, new),
        "gate" => gate::carry(component, new),
        "delay" => delay::carry(component, new),
        "reverb" | "pitch-correction" if old.kind.processor().format == plugin_host::Format::Vst3 => xml::carry(component, new),
        "reverb" => room::carry(component, new),
        "saturation" => match saturation_view::registered::saved_program(component) {
            Ok((values, report)) => {
                new.params.extend(values);
                report
            }
            Err(why) => format!("Saturation defaults · {why}"),
        },
        "comp" => {
            let (values, report) = rpp_to_project::studio_compressor_settings(&old.kind.processor().id, component);
            new.params.extend(values);
            report
        }
        _ => "Default settings · no verified mapping for saved parameters".into(),
    }
}

// These are findings from isolated insert comparisons, never a claim
// that the current signal has been measured. A missing mapping or ride
// takes precedence over any comparison of the processor itself.
fn comparison(native: &str, block: &Block, partial: bool) -> &'static str {
    if partial {
        return "Differs, listen · some settings or automation stay on the original";
    }
    if block.params.is_empty() {
        return "Differs, listen · no verified settings";
    }
    match native {
        "mic-modeling" if block.params.contains_key("type1") && block.params.get("mix") == Some(&0.) => {
            "Close in tests · level and octave bands matched with the first mic model installed"
        }
        "pitch-correction" => "Differs, listen · pitch, timing and level can change",
        "comp" => "Differs, listen · peak and automatic gain can change",
        "eq" => "Differs, listen · dynamic and spectral bands respond differently",
        "gate" => "Differs, listen · closed level tested without an external key",
        "saturation" => "Differs, listen · drive curves and harmonics change",
        "delay" => "Differs, listen · compare repeats and tail length",
        "reverb" => "Differs, listen · high frequencies and decay change",
        _ => "Differs, listen · no audio comparison",
    }
}

fn mic(component: &[u8], new: &mut Block) -> String {
    let Some(xml) = component
        .strip_prefix(b"VC2!")
        .and_then(|b| b.get(4..))
        .and_then(|b| std::str::from_utf8(b).ok())
        .filter(|s| s.starts_with("<TOWNSENDLABSSPHEREPLUGINSETTINGS PresetVersion=\"2\"") && s.matches("<PRESET ").count() == 1)
        .and_then(|s| s.split_once("<PRESET "))
        .and_then(|(_, s)| s.split_once("/>"))
        .map(|(s, _)| s)
    else {
        return "Mic defaults · unknown preset format".into();
    };
    let mut unknown = Vec::new();
    for field in xml.split_ascii_whitespace() {
        let Some((key, value)) = field.split_once('=') else { continue };
        let value = value.trim_matches('"');
        let map = match (key, value) {
            ("SourceMic", "541346904") => ("source", 0.),                                   // FourCC " DLX"
            ("M1Type", "1429485361") => ("type1", mic_modeling::DEFAULT_MIC as f64),        // U471, LD-47K
            ("M2Type", "1429616433") => ("type2", mic_modeling::DEFAULT_SECOND_MIC as f64), // U671, LD-67
            ("M1Pat", "4") => ("pattern1", mic_modeling::DEFAULT_PATTERN as f64),
            ("M2Pat", "4") => ("pattern2", mic_modeling::DEFAULT_PATTERN as f64),
            ("M1Filt", "0") => ("filter1", 0.),
            ("M2Filt", "0") => ("filter2", 0.),
            ("M1Axis", "0") => ("axis1", 0.),
            ("M2Axis", "0") => ("axis2", 0.),
            ("MicMix", "0") => ("mix", 0.),
            ("M2Dist", "0") => ("align", 0.),
            ("Prox", "0") => ("proximity", 0.),
            ("RearTrim", "0") => ("rear_trim", 0.),
            ("Output", "0") => ("output", 0.),
            ("Phase" | "Swap" | "Link" | "DualMode", "0" | "1") => (
                match key {
                    "Phase" => "phase",
                    "Swap" => "swap",
                    "Link" => "link",
                    _ => "dual",
                },
                f64::from(value == "1"),
            ),
            ("Solo", "0") => ("solo", 0.),
            ("Power", "1") | ("PresetName", _) => continue,
            _ => {
                unknown.push(key);
                continue;
            }
        };
        new.params.insert(map.0.into(), map.1);
    }
    format!(
        "{} mic settings carried · front capsule only without installed model data · defaults for {}",
        new.params.len(),
        unknown.join(", ")
    )
}

fn counterpart(old: &Block, ride: &automation::Envelope) -> Option<ParameterId> {
    match ride.target.parameter {
        ParameterId::Number(automation::SLOT_BYPASS) => Some(ride.target.parameter.clone()),
        // Both transfer functions are linear ±36 dB. Envelope points and
        // pooled curves are already normalized at import.
        ParameterId::Number(556)
            if substitute(&old.kind.processor().id) == Some("eq")
                && ride.range.is_none_or(|r| matches!(r.minimum, 0.0 | -1.0) && r.maximum == 1.) =>
        {
            Some(ParameterId::Number(1))
        }
        _ => None,
    }
}
fn change(owner: Owner, action: ChainAction) -> ProjectAction {
    EffectsAction { owner, action }.into()
}
/// Ours, `native`, in the place of `old`, at its defaults.
fn stand_in(old: &Block, native: &str, id: u64) -> Block {
    let mut block = Block::signal(id.to_string(), native);
    block.replaces = Some(old.id.clone());
    block.name = inserts::effect_name(&format!("fts:{native}")).into();
    block.wet = old.wet;
    block.bypass = old.bypass;
    block.pins = old.pins.clone();
    block.key = old.key.clone();
    block.phase = old.phase;
    block.module = old.module.clone();
    block
}
fn offline(owner: Owner, layer: &str, block: &str, unloaded: bool) -> ProjectAction {
    change(
        owner,
        ChainAction::SetBlockUnloaded {
            layer: layer.into(),
            block: block.into(),
            unloaded,
        },
    )
}

pub(crate) fn plan(engine: &studio_engine::Engine, song: &ProjectState, choice: &Choice) -> Result<Plan, String> {
    if !choice.needs_missing() {
        let packed: Vec<u64> = song
            .effects
            .chains()
            .iter()
            .flat_map(|chain| &chain.chain.lanes)
            .flat_map(|lane| &lane.blocks)
            .filter(|block| !block.unloaded && shown::wanted(&block.kind.processor().id))
            .filter_map(|block| block.id.parse().ok())
            .collect();
        return preview_running(song, &[], &engine.shown_values(&packed), choice);
    }
    let slots = engine.not_running().ok_or("Engine busy. Preview again")?;
    preview(song, &slots, choice)
}

pub(crate) fn preview(song: &ProjectState, slots: &[(u64, String)], choice: &Choice) -> Result<Plan, String> {
    preview_running(song, slots, &BTreeMap::new(), choice)
}

/// `running`: what the plug-ins that save their settings packed show
/// ([`shown`]), by slot.
fn preview_running(
    song: &ProjectState,
    slots: &[(u64, String)],
    running: &BTreeMap<u64, Vec<String>>,
    choice: &Choice,
) -> Result<Plan, String> {
    let mut lines = Vec::new();
    let mut prints = BTreeSet::new();
    let mut edits = Vec::new();
    let mut hash = DefaultHasher::new();
    let mut placed = Vec::new();
    let mut number = song.next_block();
    let selected = choice.block.map(|id| song.effects.block(id).ok_or("No such insert")).transpose()?;
    if choice.matching && selected.is_none() {
        return Err("Choose an insert to match".into());
    }
    if choice.every && (selected.is_some() || choice.print.is_some()) {
        return Err("Choose every insert, or one".into());
    }
    if choice.track.is_some() != choice.print.is_some() || choice.print.is_some() && (selected.is_some() || choice.restore) {
        return Err("Choose one track and a WAV for a print".into());
    }
    if choice.restore {
        let (owner, _, block) = selected.ok_or("Choose a replacement")?;
        let original = block
            .replaces
            .as_ref()
            .and_then(|id| song.effects.block(id.parse().ok()?))
            .filter(|(where_, _, b)| *where_ == owner && b.unloaded)
            .ok_or("Original no longer offline on this chain")?;
        // Every one of ours that stands in for it, not only the one chosen.
        let mut names = Vec::new();
        for lane in song.effects.chain(owner).map_or(&[][..], |chain| &chain.lanes) {
            for ours in lane.blocks.iter().filter(|ours| ours.replaces == block.replaces) {
                names.push(ours.name.as_str());
                edits.push(change(
                    owner,
                    ChainAction::RemoveBlock {
                        layer: lane.name.clone(),
                        block: ours.id.clone(),
                    },
                ));
            }
        }
        edits.push(offline(owner, original.1, &original.2.id, false));
        lines.push(format!(
            "Exact settings · restore {} and its automation · remove {}",
            original.2.name,
            names.join(" and ")
        ));
    } else {
        for chain in song.effects.chains() {
            let owner = chain.owner;
            let place = crate::effects_not_running::place(song, owner);
            for layer in &chain.chain.lanes {
                // Right to left keeps insertion indices valid for the whole song.
                for (at, old) in layer.blocks.iter().enumerate().rev() {
                    let Ok(id) = old.id.parse::<u64>() else { continue };
                    // Named, or every one: running or not, switched off or
                    // not. Else what's missing here and would be heard.
                    let wanted = if choice.needs_missing() {
                        !chain.chain.is_block_off(layer, old) && slots.iter().any(|(slot, _)| *slot == id)
                    } else {
                        !old.unloaded && from_outside(old)
                    };
                    if !wanted {
                        continue;
                    }
                    let processor = old.kind.processor();
                    if selected.is_some_and(|(_, _, b)| {
                        if choice.matching {
                            b.kind.processor() != processor
                        } else {
                            b.id != old.id
                        }
                    }) {
                        continue;
                    }
                    old.state.hash(&mut hash);
                    let texts = running.get(&id);
                    texts.hash(&mut hash);
                    let label = format!("{place} · #{id} {}", old.name);
                    if let Owner::Track(t) = owner {
                        if studio_engine::freeze::frozen(song, t).is_some_and(|id| song.items.get(id).is_some_and(|i| !i.muted)) {
                            continue;
                        }
                        if choice.print.is_some() && choice.track != Some(t.0) {
                            continue;
                        }
                        prints.insert(t.0);
                    }
                    if choice.print.is_some() {
                        continue;
                    }
                    // Only one effect can be mixed with the sound before it.
                    let shown = texts
                        .and_then(|texts| shown::read(&processor.id, texts))
                        .filter(|found| found.ours.len() == 1 || old.wet >= 1.);
                    let natives: Vec<&str> = match &shown {
                        Some(found) => found.ours.iter().map(|ours| ours.native).collect(),
                        None => substitute(&processor.id).into_iter().collect(),
                    };
                    if natives.is_empty() {
                        let why = match processor.id.as_str() {
                            "ABCDEF019182FAEB5374536C54524732" => {
                                xml::trigger(&state(old)).unwrap_or_else(|| "Unknown sampler settings".into())
                            }
                            "565354444C4420646576696C6C6F6364" => "Its settings can be read only while it runs".into(),
                            "56535453744C616C6974746C65616C74" => {
                                "Its settings can be read only while it runs, and only its Transpose mode has an equivalent".into()
                            }
                            id if shown::wanted(id) && texts.is_none() => "Its settings can be read only while it runs".into(),
                            _ => "no equivalent".into(),
                        };
                        lines.push(format!("{label} · Differs, listen · {why}, keep original or use a track print"));
                        continue;
                    };
                    let mut blocks: Vec<Block> = natives.iter().zip(number..).map(|(native, id)| stand_in(old, native, id)).collect();
                    number += blocks.len() as u64;
                    let mut partial = false;
                    let mut details = match &shown {
                        // What it shows while it runs has every value in it.
                        Some(found) => {
                            for (n, block) in blocks.iter_mut().enumerate() {
                                found.carry(n, block);
                            }
                            found.details.clone()
                        }
                        None => {
                            let block = &mut blocks[0];
                            let mut details = settings(old, block);
                            for (key, value) in &old.params {
                                if natives[0] == "eq" && key == "556" && (0.0..=1.0).contains(value) {
                                    let db = 72.0 * value - 36.0;
                                    block.params.insert("output_gain".into(), db);
                                    details.push_str(&format!(" · output {db:.2} dB"));
                                } else {
                                    partial = true;
                                    details.push_str(&format!(" · original only {key}={value}"));
                                }
                            }
                            details
                        }
                    };
                    // The transparent chromatic tuner leaves a stereo tail even at
                    // minimum reverb. Only a fully wet slot can take two blocks.
                    if natives[0] == "pitch-correction"
                        && old.wet == 1.
                        && old.pins.is_none()
                        && old.phase.is_none()
                        && old.key.is_none()
                        && blocks[0].params.contains_key("scale")
                    {
                        let mut tail = stand_in(old, "reverb", number);
                        number += 1;
                        tail.params.extend([
                            ("mix".into(), 0.03),
                            ("decay_mode".into(), 1.),
                            ("decay_time".into(), 2.5),
                            ("predelay".into(), 5.),
                            ("diffusion".into(), 1.),
                        ]);
                        blocks.push(tail);
                        details.push_str(" · stereo tail approximated at 3% with a 2.5 s decay");
                    }
                    for ride in song.automation.envelopes().iter().filter(|e| e.target.holder == Holder::Slot(id)) {
                        let result = if counterpart(old, ride).is_some() {
                            "copied"
                        } else {
                            partial = true;
                            "original only"
                        };
                        details.push_str(&format!(" · automation {:?} {result}", ride.target.parameter));
                    }
                    let judgment = match &shown {
                        Some(found) if !partial => found.finding,
                        _ => comparison(natives[0], &blocks[0], partial),
                    };
                    let names: Vec<String> = blocks.iter().map(|block| format!("{} #{}", block.name, block.id)).collect();
                    lines.push(format!("{label} → {} · {judgment} · {details}", names.join(" and ")));
                    edits.push(offline(owner, &layer.name, &old.id, true));
                    for (block, at) in blocks.into_iter().zip(at as u32..) {
                        placed.push((old, owner, owner, block.id.clone()));
                        edits.push(change(
                            owner,
                            ChainAction::AddBlock {
                                layer: layer.name.clone(),
                                block,
                                at: Some(at),
                            },
                        ));
                    }
                }
            }
        }
        edits.extend(inserts::mapped_rides(song, &placed, counterpart));
        if selected.is_none() {
            for item in song.items.all() {
                if let Some(KindValue::Text(names)) = item.data.get("unavailable_take_fx")
                    && studio_engine::freeze::frozen(song, item.track).is_none()
                {
                    prints.insert(item.track.0);
                    lines.push(format!(
                        "Track {} · {names} on take · Differs, listen · use a track print",
                        item.track.0
                    ));
                }
            }
        }
        if let (Some(track), Some(file)) = (choice.track, &choice.print) {
            if !prints.contains(&track) {
                return Err("Choose a track with missing inserts".into());
            }
            let (edit, length) = print(song, TrackId(track), file)?;
            let metadata = std::fs::metadata(file).map_err(|e| e.to_string())?;
            metadata.modified().ok().hash(&mut hash);
            metadata.len().hash(&mut hash);
            edits.push(edit);
            lines = vec![format!(
                "Track {track} · Unverified print, listen · play {file} from zero ({length:.3} s) instead of all sources and inserts. Keep fader and sends. Unfreeze to restore."
            )];
        }
    }
    if lines.is_empty() {
        lines.push(
            if choice.every {
                "Every insert is ours already"
            } else if selected.is_some() {
                "This insert is ours already"
            } else {
                "No active missing inserts in this selection"
            }
            .into(),
        )
    }
    serde_json::to_vec(choice).map_err(|e| e.to_string())?.hash(&mut hash);
    lines.hash(&mut hash);
    serde_json::to_vec(&edits).map_err(|e| e.to_string())?.hash(&mut hash);
    let actions = edits
        .into_iter()
        .map(crate::studio::named)
        .collect::<Option<_>>()
        .ok_or("Unsupported edit")?;
    Ok(Plan {
        actions,
        lines,
        prints,
        token: format!("{:016x}", hash.finish()),
    })
}

fn print(song: &ProjectState, track: TrackId, file: &str) -> Result<(ProjectAction, f64), String> {
    let length = crate::reference::stereo_length(file)?;
    let next = song
        .items
        .all()
        .iter()
        .map(|i| i.id.0)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("No free item ID")?;
    let action = studio_engine::freeze::supplied_print(file.into(), ItemId(next), track, length);
    Ok((action.into(), length))
}

fn current(screen: &crate::screen::Screen, choice: &Choice) -> Result<Plan, String> {
    let hub = screen.platform.hub.as_ref().ok_or("No local engine")?;
    plan(hub.borrow().engine(), &screen.project.peek(), choice)
}
pub fn restore(screen: &crate::screen::Screen, choice: Choice) {
    match current(screen, &choice) {
        Ok(plan) => screen.run_actions(plan.actions),
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why));
        }
    }
}

#[component]
pub fn Dialog(choice: Choice, mut open: Signal<Option<Choice>>) -> Element {
    let screen: crate::screen::Screen = use_context();
    crate::screen::use_dialog_keys();
    let mut browsing = use_signal(|| false);
    let mut file = use_signal(String::new);
    let mut error = use_signal(String::new);
    let mut picked = use_signal(|| {
        choice.block.and_then(|id| {
            let project = screen.project.peek();
            match project.effects.block(id)?.0 {
                Owner::Track(id) => Some(id.0),
                _ => None,
            }
        })
    });
    let mut choosing = use_signal(|| false);
    let mut review = use_signal(|| false);
    let mut expanded = use_signal(|| None::<usize>);
    let mut request = choice.clone();
    if review() {
        request = Choice {
            track: picked(),
            print: Some(file()),
            ..Default::default()
        };
    }
    let result = current(&screen, &request);
    let (lines, prints, token) = match result {
        Ok(plan) => (plan.lines, plan.prints, (!plan.actions.is_empty()).then_some(plan.token)),
        Err(why) => (vec![why], BTreeSet::new(), None),
    };
    let disabled = token.is_none();
    let file_name = std::path::Path::new(&file())
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let screen_for_names = screen.clone();
    let apply = move |_| match current(&screen, &request) {
        Ok(plan) if Some(&plan.token) == token.as_ref() => {
            screen.run_actions(plan.actions);
            open.set(None);
        }
        _ => error.set("Preview changed. Reopen and review.".into()),
    };
    let selected = choice.block;
    let (matching, every) = (choice.matching, choice.every);
    let button = "background:#323842;color:#eee;padding:7px 12px;border-radius:4px;";
    rsx! {
        div {style:"position:fixed;inset:0;background:#0009;z-index:9999;display:flex;align-items:center;justify-content:center;color:#eee;font-size:13px;",
            tabindex:"0",
            onmounted:move|e|async move{let _=e.set_focus(true).await;},
            onkeydown:move|e|{e.stop_propagation();if e.key().to_string()=="Escape"{e.prevent_default();open.set(None);}},
            crate::dialogs::Escape {close:move |()|open.set(None)}
            div {style:"background:#181a20;border:1px solid #414651;border-radius:8px;padding:20px;width:660px;max-width:90vw;max-height:84vh;display:flex;flex-direction:column;gap:12px;",
                strong{style:"font-size:17px;","Replace with ours · Preview"}
                if !review(){
                    div{style:"display:flex;gap:8px;",
                        if selected.is_some(){
                            for (all,label) in [(false,"This insert"),(true,"All matching")]{
                                button{style:button,disabled:matching==all,onclick:move |_|{picked.set(None);open.set(Some(Choice{block:selected,matching:all,..Default::default()}));},"{label}"}
                            }
                        }
                        button{style:button,disabled:selected.is_none()&&!every,onclick:move |_|{picked.set(None);open.set(Some(Choice::default()));},"Only inserts not running here"}
                        button{"data-testid":"replace-every",style:button,disabled:every,onclick:move |_|{picked.set(None);open.set(Some(Choice{every:true,..Default::default()}));},"Every plug-in from another maker"}
                    }
                }
                div{style:"overflow-y:auto;min-height:70px;max-height:44vh;",
                    for (index,line) in lines.iter().enumerate(){
                        div{style:"padding:9px 0;border-bottom:1px solid #333943;line-height:1.45;overflow-wrap:anywhere;",
                            if let Some((label,fields))=line.split_once(" · saved fields "){
                                "{label} "
                                button{style:button,onclick:move |_|{
                                    let next=(expanded()!=Some(index)).then_some(index);
                                    expanded.set(next);
                                },if expanded()==Some(index){"Hide saved fields"}else{"Saved fields"}}
                                if expanded()==Some(index){div{style:"padding-top:6px;color:#acbdd4;","{fields}"}}
                            }else{"{line}"}
                        }
                    }
                }
                if review(){
                    button{style:button,onclick:move |_|review.set(false),"Back"}
                }else{
                    div{style:"color:#acbdd4;","The originals are kept, off and out of the lists, with their settings and automation. Bring them back or delete them at the foot of a strip's effects."}
                    if !prints.is_empty(){
                        if choosing(){
                            div{style:"display:flex;flex-direction:column;max-height:125px;overflow-y:auto;",
                                for id in prints{
                                    button{style:button,onclick:move |_|{picked.set(Some(id));choosing.set(false);},
                                        "{id} · " {crate::effects_not_running::place(&screen_for_names.project.peek(), Owner::Track(TrackId(id)))}
                                    }
                                }
                            }
                        }
                        div{style:"display:flex;gap:6px;",
                            button{style:button,onclick:move |_| choosing.toggle(),if let Some(id)=picked(){"Track {id} ▾"}else{"Print track…"}}
                            button{style:"{button} flex:1;min-width:0;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;",title:"{file}",onclick:move |_|browsing.set(true),if file().is_empty(){"Choose WAV…"}else{"{file_name}"}}
                            if browsing(){crate::reference::WavePicker{open:browsing,title:"Track print",picked:move|path|file.set(path)}}
                            button{style:button,disabled:picked().is_none()||file().is_empty(),onclick:move |_|review.set(true),"Preview print"}
                        }
                    }
                }
                if !error.read().is_empty(){span{style:"color:#ffbf88;","{error}"}}
                div{style:"display:flex;gap:10px;justify-content:flex-end;",
                    button{style:button,onclick:move |_|open.set(None),"Cancel"}
                    button{style:"background:#2668d5;color:white;padding:8px 16px;border-radius:4px;",disabled,onclick:apply,if review(){"Use print"}else{"Replace with ours"}}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automation::{AutomationAction, Envelope, EnvelopeId};
    use parameters::Address;
    use plugin_host::{Format, PluginId};
    use track::Track;
    fn fixture() -> ProjectState {
        let t = TrackId(1);
        let mut song = ProjectState::from_parts([Track::new(t, "Vocal")], []);
        for (id, kind) in [
            (1, "com.FabFilter.Pro-Q.4"),
            (2, "com.FabFilter.Pro-C.3"),
            (3, "com.FabFilter.Pro-Q.4"),
            (4, "unknown"),
        ] {
            let mut block = Block::new(
                id.to_string(),
                signal::BlockKind::from_processor(&PluginId::new(Format::Clap, kind), kind),
            );
            block.state = Some("YWJj".into());
            block.wet = 0.7;
            song = song
                .apply_all(&[change(
                    Owner::Track(t),
                    ChainAction::AddBlock {
                        layer: signal::MAIN.into(),
                        block,
                        at: None,
                    },
                )])
                .unwrap();
        }
        for (id, index) in [(1, 556), (2, automation::SLOT_BYPASS), (3, 17)] {
            song = song
                .apply_all(&[AutomationAction::AddEnvelope {
                    envelope: Envelope::new(EnvelopeId(id), Address::new(Holder::Slot(1), index)),
                }
                .into()])
                .unwrap();
        }
        song
    }
    fn apply(song: &ProjectState, plan: Plan) -> ProjectState {
        song.apply_all(&plan.actions.iter().map(|a| a.project().unwrap()).collect::<Vec<_>>())
            .unwrap()
    }
    #[test]
    fn preview_matching_inserts_keeps_order_and_restore_keeps_original_and_rides() {
        let song = fixture();
        let missing = [1, 2, 3, 4].map(|id| (id, String::new()));
        let choice = Choice {
            block: Some(1),
            matching: true,
            ..Default::default()
        };
        let plan = preview(&song, &missing, &choice).unwrap();
        assert!(plan.lines.join(" ").contains("original only"));
        assert!(!song.effects.block(1).unwrap().2.unloaded);
        let mut after = apply(&song, plan);
        let blocks = &after.effects.chains()[0].chain.lanes[0].blocks;
        assert_eq!(
            blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            ["6", "1", "2", "5", "3", "4"]
        );
        assert!(blocks[1].unloaded && blocks[4].unloaded);
        assert_eq!(blocks[0].wet, 0.7);
        assert_eq!(blocks[1].state.as_deref(), Some("YWJj"));
        let rides = after
            .automation
            .envelopes()
            .iter()
            .filter(|r| r.target.holder == Holder::Slot(6))
            .map(|r| r.target.parameter.clone())
            .collect::<Vec<_>>();
        assert_eq!(rides, [ParameterId::Number(1), ParameterId::Number(automation::SLOT_BYPASS)]);
        for id in [5, 6] {
            let choice = Choice::for_insert(&after, Some(BlockId(id)));
            after = apply(&after, preview(&after, &[], &choice).unwrap());
        }
        assert_eq!(after.effects, song.effects);
        assert_eq!(after.automation, song.automation);
    }
    #[test]
    fn every_plug_in_from_outside_is_replaced_in_one_step_running_or_not() {
        let mut song = fixture();
        let owner = Owner::Track(TrackId(1));
        let mut script = Block::new(
            "8",
            signal::BlockKind::from_processor(&PluginId::new(Format::Js, "gain.jsfx"), "gain"),
        );
        script.wet = 1.;
        for block in [Block::signal("7", "eq"), script] {
            song = song
                .apply_all(&[change(
                    owner,
                    ChainAction::AddBlock {
                        layer: signal::MAIN.into(),
                        block,
                        at: None,
                    },
                )])
                .unwrap();
        }
        song = song
            .apply_all(&[change(
                owner,
                ChainAction::BypassBlock {
                    layer: signal::MAIN.into(),
                    block: "2".into(),
                    bypass: true,
                },
            )])
            .unwrap();
        let every = Choice {
            every: true,
            ..Default::default()
        };
        assert!(!every.needs_missing());
        // The engine names none as missing: they all run.
        let after = apply(&song, preview(&song, &[], &every).unwrap());
        let block = |id: u64| after.effects.block(id).unwrap().2;
        for id in [1, 2, 3] {
            let ours = after.effects.chains()[0].chain.lanes[0]
                .blocks
                .iter()
                .find(|b| b.replaces == Some(id.to_string()))
                .unwrap();
            assert!(block(id).unloaded, "{id}");
            assert_eq!(ours.bypass, id == 2, "{id}");
        }
        // One with nothing of ours to take its place stays, as do ours.
        for id in [4, 7, 8] {
            assert_eq!(block(id), song.effects.block(id).unwrap().2, "{id}");
        }
        let again = preview(&after, &[], &every).unwrap();
        assert!(again.actions.is_empty());
        assert!(again.lines[0].contains("no equivalent"), "{:?}", again.lines);
    }
    #[test]
    fn the_chromatic_tuners_stereo_tail_restores_with_it_and_skips_parallel_slots() {
        let id = "ABCDEF019182FAEB5346504456787475";
        let xml = br#"<Properties Map="4095"><PARAM id="Scale" value="0"/><PARAM id="Transparent" value="1"/><PARAM id="Modern" value="0"/><PARAM id="Amount" value=".27"/><PARAM id="Formant" value=".5"/><PARAM id="Tune" value=".4"/><PARAM id="Input" value=".5"/></Properties>"#;
        let mut chunk = b"VC2!".to_vec();
        chunk.extend((xml.len() as u32).to_le_bytes());
        chunk.extend(xml);
        let mut data = (chunk.len() as u32).to_le_bytes().to_vec();
        data.extend(chunk);
        for wet in [1., 0.5] {
            let mut block = Block::new("1", signal::BlockKind::from_processor(&PluginId::new(Format::Vst3, id), id));
            block.wet = wet;
            block.state = Some(base64::engine::general_purpose::STANDARD.encode(&data));
            let song = ProjectState::from_parts([Track::new(TrackId(1), "Vocal")], [])
                .apply_all(&[change(
                    Owner::Track(TrackId(1)),
                    ChainAction::AddBlock {
                        layer: signal::MAIN.into(),
                        block,
                        at: None,
                    },
                )])
                .unwrap();
            let plan = preview(
                &song,
                &[],
                &Choice {
                    every: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(plan.lines[0].contains("stereo tail"), wet == 1.);
            let after = apply(&song, plan);
            assert_eq!(after.effects.block(2).unwrap().2.kind.processor().id, "pitch-correction");
            if wet == 1. {
                let tail = after.effects.block(3).unwrap().2;
                assert_eq!(tail.kind.processor().id, "reverb");
                assert_eq!((tail.params["mix"], tail.params["decay_time"]), (0.03, 2.5));
                let restore = Choice::for_insert(&after, Some(BlockId(3)));
                assert_eq!(apply(&after, preview(&after, &[], &restore).unwrap()).effects, song.effects);
            } else {
                assert!(after.effects.block(3).is_none());
            }
        }
    }
    #[test]
    fn one_that_saves_its_settings_packed_is_replaced_by_what_it_shows_running() {
        let packed = "565354444C4420646576696C6C6F6364";
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Rooms")], [])
            .apply_all(&[change(
                Owner::Track(TrackId(1)),
                ChainAction::AddBlock {
                    layer: signal::MAIN.into(),
                    block: Block::new("1", signal::BlockKind::from_processor(&PluginId::new(Format::Vst3, packed), packed)),
                    at: None,
                },
            )])
            .unwrap();
        let every = Choice {
            every: true,
            ..Default::default()
        };
        let silent = preview(&song, &[], &every).unwrap();
        assert!(
            silent.actions.is_empty() && silent.lines[0].contains("only while it runs"),
            "{:?}",
            silent.lines
        );
        let texts = ["Off", "2.7", "2.4", "30.0", "20000.0", "Off"].map(String::from).to_vec();
        let plan = preview_running(&song, &[], &BTreeMap::from([(1, texts)]), &every).unwrap();
        assert!(plan.lines[0].contains("Close in two tests"), "{:?}", plan.lines);
        assert_ne!(plan.token, silent.token);
        let after = apply(&song, plan);
        assert!(after.effects.block(1).unwrap().2.unloaded);
        let ours = after.effects.block(2).unwrap().2;
        assert_eq!(ours.kind.processor().id, "saturation");
        assert_eq!(ours.params["mix"], 0.3);
    }
    #[test]
    fn a_mastering_chain_becomes_two_of_ours_and_either_brings_it_back() {
        let packed = "5653545A424F5A4F7A6F6E6500000000";
        let add = |id: &str, kind| {
            change(
                Owner::Master,
                ChainAction::AddBlock {
                    layer: signal::MAIN.into(),
                    block: Block::new(id, kind),
                    at: None,
                },
            )
        };
        let plug_in = signal::BlockKind::from_processor(&PluginId::new(Format::Vst3, packed), packed);
        let ride = AutomationAction::AddEnvelope {
            envelope: Envelope::new(EnvelopeId(1), Address::new(Holder::Slot(1), automation::SLOT_BYPASS)),
        };
        let song = ProjectState::from_parts([], [])
            .apply_all(&[add("1", plug_in), add("2", signal::BlockKind::Signal("gate".into())), ride.into()])
            .unwrap();
        let every = Choice {
            every: true,
            ..Default::default()
        };
        assert!(preview(&song, &[], &every).unwrap().lines[0].contains("only while it runs"));
        let texts = shown::mastering::shown_with_an_eq_band_and_the_limiter();
        let running = BTreeMap::from([(1, texts)]);
        let plan = preview_running(&song, &[], &running, &every).unwrap();
        assert!(plan.lines[0].contains("→ EQ #3 and Limiter #4"), "{:?}", plan.lines);
        let after = apply(&song, plan);
        let order = |song: &ProjectState| {
            let lanes = &song.effects.chain(Owner::Master).unwrap().lanes;
            let blocks = lanes[0].blocks.iter().filter(|block| !block.unloaded);
            blocks.map(|block| block.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(order(&after), ["3", "4", "2"]);
        // The ride of its bypass is on both.
        assert_eq!(after.automation.envelopes().len(), 3);
        for chosen in [3, 4] {
            let back = Choice::for_insert(&after, Some(BlockId(chosen)));
            assert!(back.restore);
            let back = apply(&after, preview(&after, &[], &back).unwrap());
            assert_eq!(order(&back), ["1", "2"]);
        }
        // Mixed with the sound before it: two in a row can't be.
        let mut mixed = song.effects.block(1).unwrap().2.clone();
        mixed.wet = 0.5;
        let song = ProjectState::from_parts([], [])
            .apply_all(&[change(
                Owner::Master,
                ChainAction::AddBlock {
                    layer: signal::MAIN.into(),
                    block: mixed,
                    at: None,
                },
            )])
            .unwrap();
        let kept = preview_running(&song, &[], &running, &every).unwrap();
        assert!(
            kept.actions.is_empty() && kept.lines[0].contains("no equivalent"),
            "{:?}",
            kept.lines
        );
    }
    #[test]
    fn an_insert_named_is_replaced_though_it_runs() {
        let song = fixture();
        let named = Choice::for_insert(&song, Some(BlockId(2)));
        let plan = preview(&song, &[], &named).unwrap();
        assert_eq!(plan.lines.len(), 1);
        let after = apply(&song, plan);
        assert!(after.effects.block(2).unwrap().2.unloaded);
        assert!(!after.effects.block(1).unwrap().2.unloaded);
    }
    #[test]
    fn grades_describe_evidence_and_only_unavailable_instances_change() {
        let song = fixture();
        let plan = preview(&song, &[(1, String::new())], &Choice::default()).unwrap();
        assert_eq!(plan.lines.len(), 1);
        assert!(plan.lines[0].contains("Differs, listen"));
        let after = apply(&song, plan);
        assert!(after.effects.block(1).unwrap().2.unloaded);
        assert_eq!(after.effects.block(3).unwrap().2, song.effects.block(3).unwrap().2);
        let restore = preview(&after, &[], &Choice::for_insert(&after, Some(BlockId(5)))).unwrap();
        assert!(restore.lines[0].contains("Exact settings"));
        let mut block = Block::signal("7", "mic-modeling");
        assert!(comparison("mic-modeling", &block, false).contains("no verified"));
        block.params.extend([("type1".into(), 0.), ("mix".into(), 0.)]);
        assert!(comparison("mic-modeling", &block, false).contains("Close in tests"));
        assert!(comparison("mic-modeling", &block, true).contains("Differs"));
    }

    /// A press on an insert that doesn't run: a plug-in is to be replaced,
    /// one of ours opens its window, where the file it lacks is chosen.
    #[test]
    fn only_a_plug_in_is_offered_ours_in_its_place() {
        let mut song = fixture();
        for (id, kind) in [("7", "nam"), ("8", "cab"), ("9", "amp-sim")] {
            let add = ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: Block::signal(id, kind),
                at: None,
            };
            song = song.apply_all(&[change(Owner::Track(TrackId(1)), add)]).unwrap();
        }
        let offered: Vec<u64> = (1..=10).filter(|id| offers(&song, BlockId(*id))).collect();
        assert_eq!(offered, [1, 2, 3, 4]);
    }

    #[test]
    fn only_missing_processors_are_offered_and_an_unknown_one_needs_a_print() {
        let song = fixture();
        let none = preview(&song, &[], &Choice::default()).unwrap();
        assert!(none.actions.is_empty());
        let offer = preview(&song, &[(4, String::new())], &Choice::default()).unwrap();
        assert!(offer.actions.is_empty() && offer.prints.contains(&1));
        assert!(print(&song, TrackId(1), "not-a-file").is_err());
        assert!(
            preview(
                &song,
                &[],
                &Choice {
                    matching: true,
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
}
