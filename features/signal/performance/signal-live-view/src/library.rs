//! The block library, as pure functions: a module preset or a block
//! preset put on a patch's chain (a block it has takes the values, one it
//! hasn't is added in its place in the chain), the modules in old Signal's
//! order, a preset's name split into its preset and its variation, and
//! which module a capture folder belongs to, from what plays it.

use std::collections::BTreeMap;

use signal::{Block, BlockKind, Chain, Since};
use signal_performance::Profile;
use signal_performance::macros::connect;
use signal_performance::presets::{BlockPreset, ModulePreset};

/// The guitar chain's blocks in order, by id (the importer's and the
/// worship starter's): where a block added to a patch goes.
const ORDER: [&str; 27] = [
    "input",
    "transpose",
    "gate",
    "precomp",
    "swell",
    "pitch",
    "harmonizer",
    "boost-pedal",
    "drive-1",
    "drive-2",
    "drive-3",
    "drive",
    "premod",
    "predelay",
    "premotion",
    "spring",
    "amp",
    "cab",
    "ampeq",
    "comp",
    "trem",
    "vibrato",
    "chorus",
    "flanger",
    "boost",
    "delay",
    "delay2",
];

/// Where block `id` sits in the chain; a block the order hasn't goes after
/// the time blocks and before the limiter.
fn rank(id: &str) -> usize {
    match id {
        "verb" => ORDER.len(),
        "verb2" => ORDER.len() + 1,
        "limit" => ORDER.len() + 3,
        _ => ORDER.iter().position(|o| *o == id).unwrap_or(ORDER.len() + 2),
    }
}

/// `block` put in `blocks` where its id goes.
fn insert(blocks: &mut Vec<Block>, block: Block) {
    let at = blocks.iter().position(|b| rank(&b.id) > rank(&block.id)).unwrap_or(blocks.len());
    blocks.insert(at, block);
}

/// The chain's first lane's blocks (a rig's patch has one).
fn lane(chain: &mut Chain) -> Option<&mut Vec<Block>> {
    chain.lanes.first_mut().map(|lane| &mut lane.blocks)
}

/// Module preset `preset` on `chain`: each block of it takes the place of
/// the chain's block of the same id (that block's id and place kept), and
/// one the chain hasn't is added where it goes. An amp whose preset has no
/// cabinet has it in its capture: the chain's own is bypassed. The ids
/// changed, in order.
pub fn apply_module(chain: &mut Chain, preset: &ModulePreset) -> Vec<String> {
    let mut changed = Vec::new();
    let capture = |chain: &Chain| {
        let mut blocks = chain.lanes.iter().flat_map(|lane| &lane.blocks);
        blocks.find(|block| block.id == "amp").and_then(|block| block.state.clone())
    };
    let was = capture(chain);
    for from in &preset.blocks {
        // The block of that id in whichever lane holds it (an imported
        // patch keeps its delays and reverbs in a lane of their own), else
        // a new one in the first.
        let here = chain
            .lanes
            .iter_mut()
            .find_map(|lane| lane.blocks.iter_mut().find(|b| b.id == from.id));
        match here {
            Some(here) => {
                // Where it was put is the patch's, not the preset's.
                *here = Block {
                    id: here.id.clone(),
                    module: here.module.take(),
                    phase: here.phase,
                    ..from.clone()
                };
            }
            None => match lane(chain) {
                Some(blocks) => {
                    insert(blocks, from.clone());
                    connect(chain, &from.id);
                }
                None => continue,
            },
        }
        changed.push(from.id.clone());
    }
    let sets = |id: &str| preset.blocks.iter().any(|block| block.id == id);
    // The same capture again is one kept from here, whose cabinet wasn't.
    if sets("amp") && !sets("cab") && capture(chain) != was {
        for cab in chain
            .lanes
            .iter_mut()
            .flat_map(|lane| &mut lane.blocks)
            .filter(|block| block.id == "cab")
        {
            cab.bypass = true;
        }
    }
    changed
}

/// The kind of block a block preset's kind (`delay`, `comp`…) is.
fn kind_of(kind: &str) -> BlockKind {
    BlockKind::Signal(kind.to_owned())
}

/// Block preset `preset` of kind `kind` on `chain`: on block `target` when
/// it is of that kind, else on the chain's first block of that kind, else
/// on a new block of that kind added where it goes. Its id.
///
/// # Errors
///
/// A capture's preset (`nam`) on a chain with no capture block: a
/// capture block needs its capture.
pub fn apply_block(chain: &mut Chain, kind: &str, preset: &BlockPreset, target: Option<&str>) -> Result<String, String> {
    let is = |b: &Block| b.kind == kind_of(kind);
    // In whichever lane holds it, as [`apply_module`] looks.
    let all = || chain.lanes.iter().flat_map(|lane| &lane.blocks);
    let there = all()
        .find(|b| target == Some(b.id.as_str()) && is(b))
        .or_else(|| all().find(|b| is(b)));
    let there = there.map(|b| b.id.clone());
    let is_new = there.is_none();
    let id = match there {
        Some(id) => id,
        None if kind == "nam" => return Err("no capture block in this patch: pick a capture first".to_owned()),
        None => {
            let id = free_id(chain, kind);
            let blocks = lane(chain).ok_or("the patch has no blocks")?;
            insert(blocks, Block::signal(id.clone(), kind));
            id
        }
    };
    let block = chain
        .lanes
        .iter_mut()
        .flat_map(|lane| &mut lane.blocks)
        .find(|b| b.id == id)
        .expect("the block just found or added");
    block.params = stated(kind, preset, &block.params);
    block.bypass = preset.bypass;
    if is_new {
        connect(chain, &id);
    }
    Ok(id)
}

/// Every value a block of `kind` has as `preset`: a value it doesn't say is
/// where the block rests, not what the block had before. A delay's times are
/// said either way: left out, they are the old ones. A preset that says no
/// value at all ("Delay Off") leaves the block those it had.
#[must_use]
pub fn stated(kind: &str, preset: &BlockPreset, had: &std::collections::BTreeMap<String, f64>) -> std::collections::BTreeMap<String, f64> {
    if preset.params.is_empty() {
        return had.clone();
    }
    let mut block = Block::signal(kind, kind);
    block.params.extend(preset.params.iter().map(|(key, value)| (key.clone(), *value)));
    block.state_delay_times(Since::Before);
    block.params
}

/// A block of `kind` set as `preset`, called `name`.
pub fn from_preset(kind: &str, name: &str, preset: &BlockPreset) -> Block {
    let new = Block::signal(kind, kind);
    Block {
        name: name.to_owned(),
        params: stated(kind, preset, &new.params),
        bypass: preset.bypass,
        ..new
    }
}

/// An id for a new block of `kind` no lane has: the guitar chain's own
/// for that kind when free (a delay is `delay`, a reverb `verb`), else
/// `<kind>-2`, `-3`…
fn free_id(chain: &Chain, kind: &str) -> String {
    let base = match kind {
        "reverb" => "verb",
        "modulation" => "chorus",
        "eq" => "ampeq",
        other => other,
    };
    let taken = |id: &str| chain.lanes.iter().flat_map(|lane| &lane.blocks).any(|b| b.id == id);
    if !taken(base) {
        return base.to_owned();
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).expect("a free id")
}

/// The modules in old Signal's order (Core, Amp, Drive, Time, Delay,
/// Reverb), then any other, as they come.
#[must_use]
pub fn module_order(mut modules: Vec<String>) -> Vec<String> {
    const FIRST: [&str; 6] = ["Core", "Amp", "Drive", "Time", "Delay", "Reverb"];
    modules.sort_by_key(|m| {
        (
            FIRST.iter().position(|f| f.eq_ignore_ascii_case(m)).unwrap_or(FIRST.len()),
            m.to_lowercase(),
        )
    });
    modules
}

/// A preset's name as its preset and its variation: `Ambience · Hall` is
/// `Hall` of `Ambience`; a name with no ` · ` is its own preset's only one.
#[must_use]
pub fn split_name(name: &str) -> (&str, &str) {
    name.split_once(" · ").unwrap_or((name, name))
}

/// `name` as a `data-` value a selector can name: lowercase letters and
/// digits, `-` between, no spaces.
#[must_use]
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// The module a capture block belongs to, by its id: the amp's (`amp`,
/// `amp2`) is Amp, a pedal's (`drive-1`, `boost-pedal`, `kilt`…) Drive.
fn module_of_block(id: &str) -> &'static str {
    if id.starts_with("amp") || id == "hammer" { "Amp" } else { "Drive" }
}

/// Which module each capture folder belongs to, from what plays its
/// captures: the profile's capture blocks, then the module presets'
/// (`presets`: module, preset). A folder nothing plays is `Captures`.
#[must_use]
pub fn folder_modules(profile: &Profile, presets: &[(String, ModulePreset)]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let folder = |path: &str| {
        std::path::Path::new(path)
            .parent()
            .and_then(|p| p.file_name())
            .map(|f| f.to_string_lossy().into_owned())
    };
    let captures = |b: &Block| b.kind == kind_of("nam") && b.state.is_some();
    for block in profile
        .stacks
        .iter()
        .flat_map(|s| &s.patches)
        .flat_map(|p| p.chain.lanes.iter().flat_map(|l| &l.blocks))
        .filter(|b| captures(b))
    {
        if let Some(f) = block.state.as_deref().and_then(folder) {
            out.entry(f).or_insert_with(|| module_of_block(&block.id).to_owned());
        }
    }
    for (module, preset) in presets {
        for block in preset.blocks.iter().filter(|b| captures(b)) {
            if let Some(f) = block.state.as_deref().and_then(folder) {
                out.entry(f).or_insert_with(|| {
                    if module == "Amp" || module == "Drive" {
                        module.clone()
                    } else {
                        module_of_block(&block.id).to_owned()
                    }
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(ids: &[(&str, &str)]) -> Chain {
        Chain {
            name: "p".into(),
            inputs: 2,
            outputs: 2,
            lanes: vec![signal::Layer {
                name: "Main".into(),
                input: vec![0, 1],
                blocks: ids.iter().map(|(id, kind)| Block::signal(*id, *kind)).collect(),
                ..signal::Layer::default()
            }],
            macros: Vec::new(),
            bypass: false,
            macro_set: Default::default(),
        }
    }

    fn ids(chain: &Chain) -> Vec<&str> {
        chain.lanes[0].blocks.iter().map(|b| b.id.as_str()).collect()
    }

    #[test]
    fn a_module_preset_leaves_a_block_where_it_was_put() {
        let mut moved = Block::signal("verb", "reverb");
        moved.module = Some("Drive".into());
        let mut chain = Chain::serial("Lead", vec![moved, Block::signal("amp", "nam")]);
        let mut hall = Block::signal("verb", "reverb");
        hall.params.insert("mix".into(), 0.6);
        assert_eq!(apply_module(&mut chain, &ModulePreset { blocks: vec![hall] }), ["verb"]);
        let verb = &chain.lanes[0].blocks[0];
        assert_eq!((verb.id.as_str(), verb.module.as_deref()), ("verb", Some("Drive")));
        assert_eq!(verb.params.get("mix"), Some(&0.6));
    }

    #[test]
    fn a_time_preset_sets_the_delay_and_adds_the_reverb_where_it_goes() {
        let mut patch = chain(&[("gate", "gate"), ("amp", "nam"), ("delay", "delay"), ("limit", "limiter")]);
        let mut delay = Block::signal("delay", "delay");
        delay.params.insert("mix".into(), 0.4);
        let mut verb = Block::signal("verb", "reverb");
        verb.params.insert("mix".into(), 0.3);
        verb.bypass = false;
        let time = ModulePreset { blocks: vec![delay, verb] };
        assert_eq!(apply_module(&mut patch, &time), ["delay", "verb"]);
        assert_eq!(ids(&patch), ["gate", "amp", "delay", "verb", "limit"]);
        assert_eq!(patch.lanes[0].blocks[2].params["mix"], 0.4);
        assert_eq!(patch.lanes[0].blocks[3].params["mix"], 0.3);
    }

    /// A capture with its cabinet in it doesn't play through another too.
    #[test]
    fn an_amp_with_its_cab_in_it_leaves_none_playing() {
        let mut patch = chain(&[("amp", "nam"), ("cab", "cab"), ("limit", "limiter")]);
        let mut amp = Block::signal("amp", "nam");
        apply_module(&mut patch, &ModulePreset { blocks: vec![amp.clone()] });
        assert!(!patch.lanes[0].blocks[1].bypass, "the capture it had, kept without its cab");
        amp.state = Some("/captures/combo.nam".into());
        let whole = ModulePreset { blocks: vec![amp.clone()] };
        assert_eq!(apply_module(&mut patch, &whole), ["amp"]);
        assert!(patch.lanes[0].blocks[1].bypass);
        let apart = ModulePreset {
            blocks: vec![amp, Block::signal("cab", "cab")],
        };
        apply_module(&mut patch, &apart);
        assert!(!patch.lanes[0].blocks[1].bypass, "one with a cab plays it");
    }

    #[test]
    fn a_delay_preset_added_as_a_new_block_keeps_the_times_it_leaves_out() {
        let mut patch = chain(&[("amp", "nam")]);
        let preset = BlockPreset {
            params: BTreeMap::from([("feedback".into(), 0.5)]),
            bypass: false,
        };
        assert_eq!(apply_block(&mut patch, "delay", &preset, None), Ok("delay".to_owned()));
        let delay = patch.lanes[0].blocks.iter().find(|b| b.id == "delay").expect("added");
        assert_eq!(
            (delay.params["feedback"], delay.params["time_sync"], delay.params["div_l"]),
            (0.5, 0.0, 10.0)
        );
    }

    #[test]
    fn a_block_preset_goes_on_the_picked_block_else_the_first_of_its_kind_else_a_new_one() {
        let mut patch = chain(&[("amp", "nam"), ("delay", "delay"), ("delay2", "delay"), ("limit", "limiter")]);
        let preset = BlockPreset {
            params: BTreeMap::from([("feedback".into(), 0.5)]),
            bypass: false,
        };
        assert_eq!(apply_block(&mut patch, "delay", &preset, Some("delay2")), Ok("delay2".to_owned()));
        assert_eq!(apply_block(&mut patch, "delay", &preset, Some("amp")), Ok("delay".to_owned()));
        assert_eq!(apply_block(&mut patch, "reverb", &preset, None), Ok("verb".to_owned()));
        assert_eq!(ids(&patch), ["amp", "delay", "delay2", "verb", "limit"]);
        assert_eq!(patch.lanes[0].blocks[3].params["feedback"], 0.5);
        assert_eq!(apply_block(&mut patch, "comp", &preset, None), Ok("comp".to_owned()));
        assert_eq!(ids(&patch), ["amp", "comp", "delay", "delay2", "verb", "limit"]);
        let mut bare = chain(&[("delay", "delay")]);
        assert!(
            apply_block(&mut bare, "nam", &preset, None).is_err(),
            "a capture block needs its capture"
        );
    }

    #[test]
    fn modules_names_and_folders() {
        let order = module_order(
            ["Time", "Tone", "Amp", "Core", "Delay", "Drive", "Reverb"]
                .map(String::from)
                .to_vec(),
        );
        assert_eq!(order, ["Core", "Amp", "Drive", "Time", "Delay", "Reverb", "Tone"]);
        assert_eq!(split_name("Ambience · Hall"), ("Ambience", "Hall"));
        assert_eq!(split_name("Clean"), ("Clean", "Clean"));
        assert_eq!(slug("Rhythmic · Dotted + Quarter"), "rhythmic-dotted-quarter");
        let mut profile = signal_performance::worship_guitar("/c");
        let mut pedal = Block::signal("drive-1", "nam");
        pedal.state = Some("/c/King of Tone/kot.nam".into());
        profile.stacks[0].patches[0].chain.lanes[0].blocks.push(pedal);
        let mut amp = Block::signal("amp", "nam");
        amp.state = Some("/c/Vox AC30/ac.nam".into());
        let folders = folder_modules(&profile, &[("Amp".into(), ModulePreset { blocks: vec![amp] })]);
        assert_eq!(folders["King of Tone"], "Drive");
        assert_eq!(folders["Deluxe + AC30"], "Amp");
        assert_eq!(folders["Vox AC30"], "Amp");
    }

    /// A preset is the whole block: a value it doesn't say isn't the one the
    /// block had. Found in whichever lane holds it.
    #[test]
    fn a_block_preset_leaves_nothing_of_the_one_before() {
        let mut patch = chain(&[("amp", "nam")]);
        let mut time = chain(&[("comp", "comp")]).lanes.remove(0);
        time.name = "Time".into();
        time.blocks[0].params.insert("ratio".into(), 20.0);
        patch.lanes.push(time);
        let preset = BlockPreset {
            params: BTreeMap::from([("threshold".into(), -20.0)]),
            bypass: false,
        };
        assert_eq!(apply_block(&mut patch, "comp", &preset, Some("comp")), Ok("comp".into()));
        assert_eq!(patch.lanes[0].blocks.len(), 1, "none added");
        assert_eq!(patch.lanes[1].blocks[0].params, preset.params);
    }
}
