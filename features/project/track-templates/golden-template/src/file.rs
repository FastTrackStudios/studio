//! The golden template as `golden.styx` says it: its vocabulary's groups,
//! its buses and its mix rules, in old Studio's words. [`Golden::template`]
//! makes the [`TrackTemplate`] of it.

use std::collections::BTreeMap;

use track_template::{Descriptor, TemplateField};

/// The whole file.
#[derive(Debug, Clone, PartialEq)]
pub struct Golden {
    pub name: String,
    /// The fields every name is read for (old Studio's `MetadataFields`).
    pub metadata: Vec<TemplateField>,
    /// The instrument groups, in the order names are tried.
    pub groups: Vec<Group>,
    pub buses: Vec<Bus>,
    pub mix: Mix,
}

/// One group of the vocabulary (old monarchy's `Group`), with the look and
/// routing the golden template gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub prefix: Option<String>,
    pub inherit_prefix: bool,
    pub blocked_prefixes: Vec<String>,
    pub patterns: Vec<String>,
    pub exclude: Vec<String>,
    pub priority: i32,
    pub requires_parent_match: bool,
    pub transparent: bool,
    pub metadata_only: bool,
    pub nest_secondary_mics: bool,
    /// `0xRRGGBB`.
    pub color: Option<u32>,
    pub icon: Option<String>,
    /// The bus it feeds when it's the outermost placed (an attachment point).
    pub bus: Option<String>,
    /// Its group-slot band.
    pub band: Option<String>,
    pub uses: Vec<String>,
    pub defaults: BTreeMap<String, String>,
    pub grouping: BTreeMap<String, String>,
    pub descriptors: BTreeMap<String, Vec<Descriptor>>,
    pub collection: Option<TemplateField>,
    pub fields: Vec<TemplateField>,
    pub groups: Vec<Group>,
}

impl Group {
    pub fn named(name: &str) -> Group {
        Group {
            name: name.into(),
            prefix: None,
            inherit_prefix: true,
            blocked_prefixes: Vec::new(),
            patterns: Vec::new(),
            exclude: Vec::new(),
            priority: 0,
            requires_parent_match: false,
            transparent: false,
            metadata_only: false,
            nest_secondary_mics: false,
            color: None,
            icon: None,
            bus: None,
            band: None,
            uses: Vec::new(),
            defaults: BTreeMap::new(),
            grouping: BTreeMap::new(),
            descriptors: BTreeMap::new(),
            collection: None,
            fields: Vec::new(),
            groups: Vec::new(),
        }
    }

    /// It and every group inside it, depth first.
    pub fn all(&self) -> Vec<&Group> {
        let mut out = vec![self];
        for group in &self.groups {
            out.extend(group.all());
        }
        out
    }
}

/// One bus of the tree: a folder of its children, feeding its parent (none:
/// the master).
#[derive(Debug, Clone, PartialEq)]
pub struct Bus {
    pub name: String,
    pub parent: Option<String>,
    /// The group paths that feed it (`Guitars/Acoustic`), most specific first.
    pub sources: Vec<String>,
    pub aliases: Vec<String>,
    pub color: Option<u32>,
}

/// One effect as old Studio set it up: its plug-in's name, whether it's on,
/// and its settings as the plug-in's own parameter names and value text.
#[derive(Debug, Clone, PartialEq)]
pub struct Fx {
    pub effect: String,
    pub on: bool,
    pub set: Vec<(String, String)>,
    /// Every numbered parameter of this pattern (`B{n} On`) after those set
    /// is turned off.
    pub rest_off: Option<String>,
    /// On only for these pieces (otherwise bypassed).
    pub on_for: Vec<String>,
    /// The rewrite has no effect for it, and why: kept, never dropped.
    pub unavailable: Option<String>,
}

impl Fx {
    pub fn new(effect: &str) -> Fx {
        Fx {
            effect: effect.into(),
            on: true,
            set: Vec::new(),
            rest_off: None,
            on_for: Vec::new(),
            unavailable: None,
        }
    }
}

/// A return: a track fed by sends, with its effects.
#[derive(Debug, Clone, PartialEq)]
pub struct Return {
    pub name: String,
    /// The folder it's found in (a return by its place).
    pub folder: Option<String>,
    /// The drum piece it's a return of.
    pub piece: Option<String>,
    pub fader_db: Option<f64>,
    pub fx: Vec<Fx>,
}

/// What preparing does past filing tracks.
#[derive(Debug, Clone, PartialEq)]
pub struct Mix {
    pub separated_record: SeparatedRecord,
    pub chains: Chains,
    pub drum_shades: Vec<(String, f64)>,
    pub gain_staging: GainStaging,
    pub kit_loudness: KitLoudness,
    pub process: Process,
    pub kit: Kit,
    pub drum_returns: Vec<Return>,
    pub returns: Vec<Return>,
    pub vox_fx: VoxFx,
    pub gates: Gates,
    pub one_note: OneNote,
    pub hidden: Hidden,
    pub triggers: Vec<String>,
    pub muted_stems: Vec<String>,
    pub order: Order,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeparatedRecord {
    pub stems: Vec<String>,
    pub at_least: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chains {
    pub tone: Vec<Fx>,
    pub mic: Fx,
    pub bus: Vec<Fx>,
    pub not_groups: Vec<String>,
    pub referenced: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GainStaging {
    pub block: u32,
    pub window_ms: f64,
    pub hit_range_db: f64,
    pub percentile: f64,
    pub most_db: f64,
    /// By role (`kick-in`, `bass-di`…), dBFS peak.
    pub targets: Vec<(String, f64)>,
    pub tom_spread: f64,
}

impl GainStaging {
    /// The target for `role`, as the file names it.
    pub fn target(&self, role: &str) -> Option<f64> {
        self.targets.iter().find(|(name, _)| name == role).map(|(_, db)| *db)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KitLoudness {
    pub lufs: f64,
    pub window_steps: u32,
    pub step_ms: f64,
    pub most_db: f64,
}

/// A folder of returns.
#[derive(Debug, Clone, PartialEq)]
pub struct Bank {
    pub folder: String,
    pub returns: Vec<Return>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessFx {
    pub folder: String,
    pub returns: Vec<Return>,
    pub verb: Bank,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub folder: String,
    pub compress: Bank,
    pub fx: ProcessFx,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OneNoteTrack {
    pub name: String,
    pub beside_sum: bool,
    /// `sum`: fed by the Sum; `sources`: by each mic.
    pub fed_by: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub name: String,
    pub one_note: OneNoteTrack,
    pub verb: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toms {
    pub count: u32,
    pub folder: String,
    pub mic: String,
    pub trigger: String,
    pub sample: String,
    pub one_note: String,
    pub verb: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Kit {
    pub sum: String,
    pub sample: String,
    pub pieces: Vec<Piece>,
    pub toms: Toms,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VoxBank {
    pub folder: Option<String>,
    pub returns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VoxStart {
    pub folder: String,
    pub name: String,
    pub level_db: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VoxFx {
    pub folder: String,
    pub banks: Vec<VoxBank>,
    pub start: Vec<VoxStart>,
    pub quiet_db: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gates {
    pub key_start: u32,
    pub key_count: u32,
    pub under_hits_db: f64,
    pub over_floor_db: f64,
    pub dead_trigger_db: f64,
    pub floor_percentile: f64,
    pub default_threshold_db: f64,
    pub snare: Fx,
    pub other: Fx,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NoteRange {
    pub piece: String,
    pub low: f64,
    pub high: f64,
    pub q: String,
    pub release: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fundamental {
    pub rate: f64,
    pub window: u32,
    pub onset_rate: f64,
    pub hit_under_db: f64,
    pub refractory_ms: f64,
    pub after_attack_ms: f64,
    pub most_hits: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OneNote {
    pub fader_db: f64,
    pub ranges: Vec<NoteRange>,
    pub fundamental: Fundamental,
    pub fx: Vec<Fx>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hidden {
    pub captures: Vec<String>,
    pub buses: bool,
    pub after_order: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub first: Vec<String>,
    pub instruments: Vec<String>,
    pub last: Vec<String>,
    /// Folders shown shut when a project opens, by name, at any depth.
    pub shut: Vec<String>,
}

impl Golden {
    /// Every group, depth first.
    pub fn all_groups(&self) -> Vec<&Group> {
        self.groups.iter().flat_map(Group::all).collect()
    }

    /// Every effect the file sets up, where it is, for checking and mapping.
    pub fn all_fx(&self) -> Vec<(String, &Fx)> {
        let mix = &self.mix;
        let mut out: Vec<(String, &Fx)> = Vec::new();
        for fx in &mix.chains.tone {
            out.push(("chains/tone".into(), fx));
        }
        out.push(("chains/mic".into(), &mix.chains.mic));
        for fx in &mix.chains.bus {
            out.push(("chains/bus".into(), fx));
        }
        let returns = mix
            .process
            .compress
            .returns
            .iter()
            .chain(&mix.process.fx.returns)
            .chain(&mix.process.fx.verb.returns)
            .chain(&mix.drum_returns)
            .chain(&mix.returns);
        for each in returns {
            for fx in &each.fx {
                out.push((format!("return {}", each.name), fx));
            }
        }
        out.push(("gates/snare".into(), &mix.gates.snare));
        out.push(("gates/other".into(), &mix.gates.other));
        for fx in &mix.one_note.fx {
            out.push(("one-note".into(), fx));
        }
        out
    }
}
