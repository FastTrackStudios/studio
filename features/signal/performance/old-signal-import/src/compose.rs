//! Old Signal's compositions resolved, as old Studio's `compose::flatten`
//! did: a patch is its tone, its Core's module picks, the Core snapshot's
//! block presets and edits, its own picks, then its own block presets and
//! edits, each layer over the last. What comes out is the old chain's
//! state, block by block (`Flat`), ready to be put on the new blocks.

use std::collections::BTreeMap;

use crate::old::{
    BlockChoiceDef, BlockPresetDef, DrivePresetDef, DriveSlotDef, MacroValueDef, ModuleChoiceDef, ModulePresetDef, OverrideDef, PatchDef,
    ProfileDef, RigPresetDef, ToneDef,
};
use crate::report::Report;

/// The modules a Core composes, in signal order.
const MODULES: [&str; 7] = ["Dynamics", "Drive", "Amp", "Modulation", "Time", "Delay", "Reverb"];

/// Every old library, to resolve against.
#[derive(Clone, Debug, Default)]
pub struct Libraries {
    pub modules: Vec<ModulePresetDef>,
    pub cores: Vec<RigPresetDef>,
    pub blocks: Vec<BlockPresetDef>,
    pub tones: Vec<ToneDef>,
    pub drives: Vec<DrivePresetDef>,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// A snapshot by name, or the first when the name is empty or unknown.
fn snapshot<'a, T>(list: &'a [T], name: &str, name_of: impl Fn(&T) -> &str) -> Option<&'a T> {
    list.iter()
        .find(|s| !name.is_empty() && same(name_of(s), name))
        .or_else(|| list.first())
}

impl Libraries {
    fn tone(&self, name: &str) -> Option<&ToneDef> {
        self.tones.iter().find(|t| !name.is_empty() && same(&t.name, name))
    }

    pub fn module(&self, module: &str, preset: &str) -> Option<&ModulePresetDef> {
        self.modules.iter().find(|m| same(&m.module, module) && same(&m.name, preset))
    }

    fn core(&self, name: &str) -> Option<&RigPresetDef> {
        self.cores.iter().find(|p| same(&p.name, name))
    }

    pub fn block_preset(&self, name: &str) -> Option<&BlockPresetDef> {
        self.blocks.iter().find(|b| same(&b.name, name))
    }

    /// A block preset as the edits it stands for, on its block.
    fn block_overrides(&self, choice: &BlockChoiceDef, report: &mut Report, place: &str) -> Vec<OverrideDef> {
        let Some(preset) = self.block_preset(&choice.preset) else {
            report.add(
                place,
                format!("block preset {:?} on {:?}", choice.preset, choice.block),
                "no such block preset in blocks.styx: skipped",
            );
            return Vec::new();
        };
        let mut out = vec![bypass(&choice.block, preset.bypass)];
        if !preset.bypass {
            out.extend(preset.params.iter().map(|p| set(&choice.block, &p.param, p.value)));
        }
        out
    }

    /// A layer of picks with the picks their snapshots play (a Time
    /// snapshot's Delay and Reverb), except modules the layer picks itself.
    fn expand(&self, layer: &[ModuleChoiceDef]) -> Vec<ModuleChoiceDef> {
        let mut out = layer.to_vec();
        for pick in layer {
            let Some(snap) = self
                .module(&pick.module, &pick.preset)
                .and_then(|m| snapshot(&m.snapshots, &pick.snapshot, |s| &s.name))
            else {
                continue;
            };
            for sub in &snap.modules {
                if !out.iter().any(|o| same(&o.module, &sub.module)) {
                    out.push(sub.clone());
                }
            }
        }
        out
    }
}

fn set(block: &str, param: &str, value: f32) -> OverrideDef {
    OverrideDef {
        block: block.into(),
        param: param.into(),
        op: "set".into(),
        value,
        ..OverrideDef::default()
    }
}

fn bypass(block: &str, bypassed: bool) -> OverrideDef {
    OverrideDef {
        block: block.into(),
        op: "bypass".into(),
        value: if bypassed { 1.0 } else { 0.0 },
        ..OverrideDef::default()
    }
}

/// An amp stage: a capture, the cab after it, its level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Amp {
    pub nam: String,
    pub cab: String,
    pub level_db: f32,
    /// The amp module preset it came from (its captures' folder).
    pub family: String,
}

/// A drive slot's pedal, resolved: its capture and level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pedal {
    pub slot: String,
    pub pedal: String,
    pub option: String,
    pub nam: String,
    pub level_db: f32,
}

/// A patch resolved: its amps, its pedals, its edits in the order they
/// apply, its level, and the macro positions it carries.
#[derive(Clone, Debug, Default)]
pub struct Flat {
    pub amp: Option<Amp>,
    pub amp2: Option<Amp>,
    pub pedals: Vec<Pedal>,
    pub overrides: Vec<OverrideDef>,
    pub level_db: f32,
    pub trim_db: f32,
    pub boost_db: f32,
    pub macros: Vec<MacroValueDef>,
}

/// `patch` with its tone laid under it.
fn with_tone(libs: &Libraries, patch: &PatchDef, report: &mut Report, place: &str) -> PatchDef {
    let mut p = patch.clone();
    let Some(t) = libs.tone(&patch.tone) else {
        if !patch.tone.is_empty() {
            report.add(place, format!("tone {:?}", patch.tone), "no such tone in tones.styx: skipped");
        }
        return p;
    };
    if p.rig_preset.is_empty() && !t.rig_preset.is_empty() {
        p.rig_preset.clone_from(&t.rig_preset);
        p.snapshot.clone_from(&t.snapshot);
    }
    if p.preset.is_empty() {
        p.preset.clone_from(&t.preset);
    }
    if p.preset2.is_empty() {
        p.preset2.clone_from(&t.preset2);
    }
    fn under<T: Clone>(tone: &[T], own: &mut Vec<T>) {
        let mut v = tone.to_vec();
        v.append(own);
        *own = v;
    }
    under(&t.modules, &mut p.modules);
    under(&t.blocks, &mut p.blocks);
    under(&t.overrides, &mut p.overrides);
    for d in &t.drives {
        if !p.drives.iter().any(|x| same(&x.block, &d.block)) {
            p.drives.push(d.clone());
        }
    }
    for m in &t.macros {
        if !p.macros.iter().any(|x| same(&x.id, &m.id)) {
            p.macros.push(m.clone());
        }
    }
    p.level_db += t.level_db;
    p
}

fn in_signal_order(picks: &[ModuleChoiceDef]) -> Vec<&ModuleChoiceDef> {
    MODULES
        .iter()
        .filter_map(|m| picks.iter().find(|p| same(&p.module, m)))
        .chain(picks.iter().filter(|p| !MODULES.iter().any(|m| same(&p.module, m))))
        .collect()
}

fn put_drive(drives: &mut Vec<DriveSlotDef>, d: &DriveSlotDef) {
    match drives.iter_mut().find(|x| same(&x.block, &d.block)) {
        Some(x) => *x = d.clone(),
        None => drives.push(d.clone()),
    }
}

struct Building<'a> {
    libs: &'a Libraries,
    report: &'a mut Report,
    place: String,
    overrides: Vec<OverrideDef>,
    drives: Vec<DriveSlotDef>,
    amp: Option<Amp>,
    amp2: Option<Amp>,
}

impl Building<'_> {
    fn pick(&mut self, pick: &ModuleChoiceDef) {
        let Some(module) = self.libs.module(&pick.module, &pick.preset) else {
            self.report.add(
                &self.place,
                format!("{} module preset {:?}", pick.module, pick.preset),
                "no such module preset in modules.styx: skipped",
            );
            return;
        };
        let Some(snap) = snapshot(&module.snapshots, &pick.snapshot, |s| &s.name) else {
            return;
        };
        if same(&pick.module, "Amp") {
            if !snap.nam.is_empty() {
                self.amp = Some(Amp {
                    nam: snap.nam.clone(),
                    cab: snap.cab.clone(),
                    level_db: snap.level_db,
                    family: module.name.clone(),
                });
            }
            if self.amp2.is_none() && !snap.nam2.is_empty() {
                self.amp2 = Some(Amp {
                    nam: snap.nam2.clone(),
                    cab: snap.cab2.clone(),
                    level_db: snap.level2_db,
                    family: module.name.clone(),
                });
            }
        }
        for choice in &snap.blocks {
            let edits = self.libs.block_overrides(choice, self.report, &self.place);
            self.overrides.extend(edits);
        }
        for d in &snap.drives {
            put_drive(&mut self.drives, d);
        }
        self.overrides.extend(snap.overrides.iter().cloned());
        if !snap.macros.is_empty() {
            let knobs: Vec<&str> = snap.macros.iter().map(|m| m.knob.as_str()).collect();
            self.report.add(
                &self.place,
                format!("{} {:?} · {:?} macro responses {knobs:?}", pick.module, pick.preset, snap.name),
                "old macro response curves have no equivalent: the new macro bar is built from the blocks",
            );
        }
    }
}

/// Resolve `patch` of `profile` (`place` names it in the report).
#[must_use]
pub fn flatten(libs: &Libraries, profile: &ProfileDef, patch: &PatchDef, report: &mut Report, place: &str) -> Flat {
    let p = with_tone(libs, patch, report, place);
    let mut b = Building {
        libs,
        report,
        place: place.to_owned(),
        overrides: Vec::new(),
        drives: profile.drives.clone(),
        amp: pool_amp(profile, &p.preset),
        amp2: pool_amp(profile, &p.preset2),
    };
    let mut level_db = p.level_db;
    let mut macros = p.macros.clone();
    if !(p.rig_preset.is_empty() && p.modules.is_empty() && p.blocks.is_empty()) {
        let own = libs.expand(&p.modules);
        let core_snap = libs
            .core(&p.rig_preset)
            .and_then(|c| snapshot(&c.snapshots, &p.snapshot, |s| &s.name));
        if !p.rig_preset.is_empty() && core_snap.is_none() {
            b.report
                .add(place, format!("Core {:?}", p.rig_preset), "no such Core in presets.styx: skipped");
        }
        let core: Vec<ModuleChoiceDef> = libs
            .expand(&core_snap.map(|s| s.modules.clone()).unwrap_or_default())
            .into_iter()
            .filter(|c| !own.iter().any(|o| same(&o.module, &c.module)))
            .collect();
        for pick in in_signal_order(&core) {
            b.pick(pick);
        }
        if let Some(snap) = core_snap {
            for choice in &snap.blocks {
                let edits = libs.block_overrides(choice, b.report, place);
                b.overrides.extend(edits);
            }
            b.overrides.extend(snap.overrides.iter().cloned());
            level_db += snap.level_db;
            if snap.frozen && !snap.frozen_nam.is_empty() {
                b.report.add(
                    place,
                    format!("Core {:?} · {:?} frozen capture {:?}", p.rig_preset, snap.name, snap.frozen_nam),
                    "a frozen Core has no equivalent: the live Core's blocks are imported instead",
                );
            }
            for m in &snap.macros {
                if !macros.iter().any(|x| same(&x.id, &m.id)) {
                    macros.push(m.clone());
                }
            }
        }
        for pick in in_signal_order(&own) {
            b.pick(pick);
        }
        for d in &p.drives {
            put_drive(&mut b.drives, d);
        }
        for choice in &p.blocks {
            let edits = libs.block_overrides(choice, b.report, place);
            b.overrides.extend(edits);
        }
    } else {
        for d in &p.drives {
            put_drive(&mut b.drives, d);
        }
    }
    b.overrides.extend(p.overrides.iter().cloned());
    let mut overrides = b.overrides;
    overrides.iter_mut().for_each(pin_parallel_mix);
    let pedals = b
        .drives
        .iter()
        .filter_map(|slot| {
            let Some(pedal) = libs.drives.iter().find(|d| same(&d.name, &slot.preset)) else {
                if !slot.preset.is_empty() {
                    b.report.add(
                        place,
                        format!("{} pedal {:?}", slot.block, slot.preset),
                        "no such drive preset in drive-presets.styx: slot left empty",
                    );
                }
                return None;
            };
            let Some(option) = pedal.options.get(slot.option).or_else(|| pedal.options.first()) else {
                b.report.add(
                    place,
                    format!("{} pedal {:?}", slot.block, slot.preset),
                    "the pedal has no captures: slot left empty",
                );
                return None;
            };
            Some(Pedal {
                slot: slot.block.clone(),
                pedal: pedal.name.clone(),
                option: option.name.clone(),
                nam: option.nam.clone(),
                level_db: option.level_db,
            })
        })
        .collect();
    Flat {
        amp: b.amp,
        amp2: b.amp2,
        pedals,
        overrides,
        level_db,
        trim_db: p.trim_db,
        boost_db: p.boost_db,
        macros,
    }
}

fn pool_amp(profile: &ProfileDef, name: &str) -> Option<Amp> {
    profile
        .presets
        .iter()
        .find(|p| !name.is_empty() && same(&p.name, name))
        .filter(|p| !p.nam.is_empty())
        .map(|p| Amp {
            nam: p.nam.clone(),
            cab: p.cab.clone(),
            level_db: p.level_db,
            family: p.name.clone(),
        })
}

/// The chain's delays and reverbs ran fully wet, their amount a `level`
/// in dB: an old `mix` written to one is that level.
const PARALLEL_FX: [&str; 6] = ["Pre Verb", "Pre Delay", "DLY 1", "DLY 2", "VERB 1", "VERB 2"];

fn pin_parallel_mix(o: &mut OverrideDef) {
    if o.op == "set" && same(&o.param, "mix") && PARALLEL_FX.iter().any(|b| same(b, &o.block)) {
        o.param = "level".into();
        o.value = if o.value <= 0.001 {
            -60.0
        } else {
            (20.0 * o.value.log10()).max(-60.0)
        };
    }
}

/// An old chain block's state: on or off, and its values.
#[derive(Clone, Debug, PartialEq)]
pub struct OldBlock {
    pub name: &'static str,
    pub kind: &'static str,
    pub bypass: bool,
    pub params: BTreeMap<String, f32>,
    /// The params an edit set (as opposed to the chain's defaults).
    pub edited: Vec<String>,
    /// Whether any edit touched it.
    pub touched: bool,
}

/// The old standard chain, in order: each block's kind, whether it starts
/// off, and its stored values (old Studio's `build_profile_for`).
#[must_use]
pub fn old_chain() -> Vec<OldBlock> {
    let b = |name: &'static str, kind: &'static str, off: bool, params: &[(&str, f32)]| OldBlock {
        name,
        kind,
        bypass: off,
        params: params.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
        edited: Vec::new(),
        touched: false,
    };
    vec![
        b("Transpose", "pitch", true, &[("semitones", 0.0), ("cents", 0.0), ("mix", 1.0)]),
        b("Dive Bomb", "pitch", true, &[("semitones", 0.0)]),
        b(
            "Pre Comp",
            "compressor",
            true,
            &[("threshold", -30.0), ("ratio", 4.0), ("attack", 20.0), ("release", 200.0)],
        ),
        b(
            "Pitch",
            "pitch",
            true,
            &[
                ("semitones", 12.0),
                ("cents", 0.0),
                ("a_level", 0.7),
                ("b_semitones", -12.0),
                ("b_level", 0.7),
                ("dry", 1.0),
                ("mix", 0.5),
            ],
        ),
        b(
            "Harmonizer",
            "pitch",
            true,
            &[
                ("semitones", 4.0),
                ("cents", 0.0),
                ("a_level", 0.6),
                ("b_semitones", 7.0),
                ("b_level", 0.5),
                ("dry", 1.0),
                ("mix", 0.5),
            ],
        ),
        b("Filter", "filter", true, &[]),
        b("Volume Pedal", "volume", false, &[("gain_db", 0.0)]),
        b("Boost", "drive", true, &[("drive", 0.5)]),
        b("Drive 1", "drive", true, &[("drive", 0.5)]),
        b("Drive 2", "drive", true, &[("drive", 0.5)]),
        b("Drive 3", "drive", true, &[("drive", 0.5)]),
        b(
            "Pre Mod",
            "chorus",
            true,
            &[("engine", 5.0), ("rate", 0.6), ("depth", 0.4), ("mix", 0.5)],
        ),
        b(
            "Pre Delay",
            "delay",
            true,
            &[
                ("style", 0.0),
                ("tap_div_l", 7.0),
                ("tap_div_r", 7.0),
                ("time", 120.0),
                ("level", -16.5),
                ("feedback", 0.15),
            ],
        ),
        b("Pre Motion", "trem", true, &[]),
        b("Pre Verb", "reverb", true, &[("algorithm", 3.0), ("level", -16.5), ("decay", 0.35)]),
        b("Amp L", "nam", false, &[]),
        b("Cab L", "cab", false, &[]),
        b("Amp R", "nam", true, &[]),
        b("Cab R", "cab", true, &[]),
        b("Gate", "gate", false, &[("threshold", -50.0), ("attack", 1.0), ("release", 120.0)]),
        b(
            "Post Comp",
            "compressor",
            true,
            &[("threshold", -24.0), ("ratio", 3.0), ("attack", 20.0), ("release", 100.0)],
        ),
        b(
            "Amp EQ",
            "eq",
            false,
            &[
                ("b1_freq", 80.0),
                ("b2_freq", 212.0),
                ("b3_freq", 560.0),
                ("b4_freq", 1400.0),
                ("b5_freq", 5500.0),
            ],
        ),
        b("Tremolo", "trem", true, &[]),
        b("Vibrato", "vibrato", true, &[]),
        b("Rotary", "rotary", true, &[]),
        b("Chorus", "chorus", true, &[]),
        b("Flanger", "flanger", true, &[]),
        b("Phaser", "phaser", true, &[]),
        b("Patch Trim", "volume", false, &[("gain_db", 0.0)]),
        b(
            "DLY 1",
            "delay",
            false,
            &[
                ("level", -14.0),
                ("style", 0.0),
                ("time", 350.0),
                ("feedback", 0.28),
                ("tap_div_l", 0.0),
                ("tap_div_r", 0.0),
            ],
        ),
        b(
            "DLY 2",
            "delay",
            true,
            &[
                ("level", -20.0),
                ("style", 1.0),
                ("time", 600.0),
                ("feedback", 0.62),
                ("tap_div_l", 1.0),
                ("tap_div_r", 1.0),
            ],
        ),
        b(
            "VERB 1",
            "reverb",
            false,
            &[("level", -22.0), ("algorithm", 1.0), ("decay", 0.42), ("size", 0.45)],
        ),
        b(
            "VERB 2",
            "reverb",
            true,
            &[("level", -20.0), ("algorithm", 1.0), ("decay", 0.85), ("size", 0.5)],
        ),
        b("Master EQ", "eq", true, &[]),
        b(
            "Limiter",
            "compressor",
            false,
            &[
                ("threshold", -1.0),
                ("ratio", 20.0),
                ("attack", 0.1),
                ("release", 50.0),
                ("knee", 0.0),
            ],
        ),
    ]
}

/// The old chain with `flat`'s edits applied, in order; edits to a block
/// the chain hasn't are reported.
#[must_use]
pub fn chain_state(flat: &Flat, report: &mut Report, place: &str) -> Vec<OldBlock> {
    let mut chain = old_chain();
    for edit in &flat.overrides {
        // "Volume Ped" is what old files call the volume pedal.
        let name = if same(&edit.block, "Volume Ped") {
            "Volume Pedal"
        } else {
            edit.block.as_str()
        };
        let Some(block) = chain.iter_mut().find(|b| same(b.name, name)) else {
            report.add(
                place,
                format!("edit {} {:?} {} = {}", edit.op, edit.block, edit.param, edit.value),
                "the old chain has no such block: skipped",
            );
            continue;
        };
        block.touched = true;
        match edit.op.as_str() {
            "bypass" => block.bypass = edit.value >= 0.5,
            "set" => {
                block.params.insert(edit.param.clone(), edit.value);
                if !block.edited.contains(&edit.param) {
                    block.edited.push(edit.param.clone());
                }
            }
            other => report.add(
                place,
                format!("edit {other} {:?} {} {:?}", edit.block, edit.param, edit.text),
                "this kind of edit has no equivalent: skipped",
            ),
        }
    }
    chain
}

/// Module `module` preset `preset`'s snapshot `snapshot` on its own, as a
/// patch would play it: the edits it makes (its block presets and
/// overrides, after those of the modules it plays, as a Time snapshot its
/// Delay and Reverb), its amps and its pedals (old `module_overrides`).
#[must_use]
pub fn module_flat(libs: &Libraries, module: &str, preset: &str, snapshot_name: &str, report: &mut Report, place: &str) -> Flat {
    fn walk(libs: &Libraries, m: &str, p: &str, s: &str, depth: u8, b: &mut Building<'_>) {
        if depth > 4 {
            return;
        }
        let Some(snap) = libs.module(m, p).and_then(|mp| snapshot(&mp.snapshots, s, |x| &x.name)) else {
            if depth > 0 {
                b.report.add(
                    &b.place,
                    format!("{m} module preset {p:?}"),
                    "no such module preset in modules.styx: skipped",
                );
            }
            return;
        };
        for sub in &snap.modules {
            walk(libs, &sub.module, &sub.preset, &sub.snapshot, depth + 1, b);
        }
        b.pick(&ModuleChoiceDef {
            module: m.to_owned(),
            preset: p.to_owned(),
            snapshot: snap.name.clone(),
        });
    }
    let mut b = Building {
        libs,
        report,
        place: place.to_owned(),
        overrides: Vec::new(),
        drives: Vec::new(),
        amp: None,
        amp2: None,
    };
    walk(libs, module, preset, snapshot_name, 0, &mut b);
    let mut overrides = b.overrides;
    overrides.iter_mut().for_each(pin_parallel_mix);
    let pedals = b
        .drives
        .iter()
        .filter_map(|slot| {
            let pedal = libs.drives.iter().find(|d| same(&d.name, &slot.preset))?;
            let option = pedal.options.get(slot.option).or_else(|| pedal.options.first())?;
            Some(Pedal {
                slot: slot.block.clone(),
                pedal: pedal.name.clone(),
                option: option.name.clone(),
                nam: option.nam.clone(),
                level_db: option.level_db,
            })
        })
        .collect();
    Flat {
        amp: b.amp,
        amp2: b.amp2,
        pedals,
        overrides,
        ..Flat::default()
    }
}
