//! Which face every block and algorithm wears, and what of the block its
//! controls reach: `docs/signal/blocks.md` and `blocks.json`, written from
//! the effect contracts, the faces' manifest and `block-faces`,
//! so they can't drift from them.
//!
//! - `just signal-blocks` (`UPDATE_BLOCKS=1 cargo test -p signal-app --test integration blocks::`)
//!   rewrites the two files and `docs/signal/face-gaps.txt`.
//! - Without it, a file that differs from what the code says is red, and so
//!   is a gap (an algorithm with no face, a parameter neither a face
//!   control nor the effect's Pro page reaches, a binding row whose control
//!   isn't on its face) that isn't in `face-gaps.txt`, or one listed there
//!   that is fixed. Fix a gap and take its line out; never add one to get
//!   green.
//!
//! The face a block wears is chosen here as the FX row chooses it
//! (`signal-live-view`'s `fx_row::face_editor`, through its `face_choice`):
//! `machine` names the algorithm's face, `editor_face_in` finds it in the
//! manifest, `leaves` is what of the block its controls are given.
//!
//! The gallery (`just signal-faces-gallery`) is [`gallery`].

#[path = "blocks/gallery.rs"]
mod gallery;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use face_library::{Library, Origin};
use parameters::{Parameter, Unit};
use serde_json::{Value, json};

use block_faces::{binding, choice};

/// A block kind, as the engine makes it from its contract.
pub struct Kind {
    /// Its processor id (`delay`).
    pub id: &'static str,
    pub parameters: fn() -> Vec<Parameter>,
    /// The parameter whose choices are its algorithms (profiles, models,
    /// engines), when it has one.
    pub algorithm: Option<&'static str>,
}

const fn kind(id: &'static str, parameters: fn() -> Vec<Parameter>, algorithm: Option<&'static str>) -> Kind {
    Kind { id, parameters, algorithm }
}

/// Every kind a Signal rig can hold, in `signal-rig-link`'s order
/// (`builtin_parameters`).
const KINDS: &[Kind] = &[
    kind("reverb", reverb::parameters, Some("profile")),
    kind("delay", delay::parameters, Some("profile")),
    kind("eq", eq::parameters, Some("model")),
    kind("comp", comp::parameters, Some("profile")),
    kind("gate", gate::parameters, Some("style")),
    kind("limiter", limiter::parameters, None),
    kind("saturation", saturation::parameters, Some("profile")),
    kind("modulation", modulation::parameters, Some("profile")),
    kind("pitch", pitch::parameters, Some("algo")),
    kind("unison", unison::parameters, Some("algo")),
    kind("pitch-correction", pitch_correction::parameters, None),
    kind("transient", transient::parameters, None),
    kind("drum-trigger", drum_trigger::parameters, Some("algorithm")),
    kind("nam", nam::parameters, None),
    kind("amp-sim", amp_sim::parameters, None),
];

/// Every kind a Signal rig can hold.
pub fn kinds() -> &'static [Kind] {
    KINDS
}

/// Blocks a rig can hold that this inventory doesn't reach yet: they
/// aren't made from an effect contract.
const NOT_YET: &[(&str, &str)] = &[
    ("gain", "a `plugin_processors` family (signal-dsp), not an effect contract"),
    ("drive", "a `plugin_processors` family (signal-dsp), not an effect contract"),
    (
        "cab",
        "a signal-dsp rig block (an impulse response file): it wears `54-cab-2x12`, with no contract to bind it to",
    ),
    ("mic-modeling", "Studio's alone: Signal's assemblies refuse it"),
];

/// One way a block of a kind is set up, as far as its face goes: one of
/// its algorithms, or a variant the FX row picks by the block's name or
/// its capture's file name.
pub struct Variant {
    /// Its place in the kind's algorithm parameter, for an algorithm.
    pub index: Option<usize>,
    pub name: String,
    /// The machine word an algorithm picks its face by.
    pub algorithm: Option<String>,
    /// The block's name, for a variant picked by it.
    pub block_name: String,
    /// The capture's file name, for a variant picked by it.
    pub capture: String,
    /// An EQ block with bands.
    pub bands: bool,
}

impl Variant {
    pub fn pick(&self) -> choice::Pick<'_> {
        choice::Pick {
            algorithm: self.algorithm.as_deref(),
            name: &self.block_name,
            capture: &self.capture,
            bands: self.bands,
        }
    }

    /// Whether something of its own names its face (not the kind's default).
    fn named(&self) -> bool {
        self.algorithm.is_some() || !self.block_name.is_empty() || !self.capture.is_empty()
    }
}

/// A kind's variants: an algorithm each (its algorithm parameter's choices,
/// or one), then those the FX row picks by name or capture (`faces::Pick`).
pub fn variants(kind: &Kind, parameters: &[Parameter], doc: &Value) -> Vec<Variant> {
    let plain = |index: Option<usize>, name: String| Variant {
        index,
        name,
        algorithm: None,
        block_name: String::new(),
        capture: String::new(),
        bands: kind.id == "eq",
    };
    let mut out: Vec<Variant> = algorithm_names(kind, parameters)
        .into_iter()
        .enumerate()
        .map(|(index, name)| Variant {
            algorithm: binding::machine(kind.id, None, Some(index as f64)),
            ..plain(Some(index), name)
        })
        .collect();
    match kind.id {
        "comp" => out.push(Variant {
            block_name: String::from("Post Comp"),
            ..plain(None, String::from("a block named Post Comp"))
        }),
        "nam" => {
            if let Some(first) = out.first_mut() {
                first.name = String::from("a capture no amp face names");
            }
            let amps = doc.get("amps").and_then(Value::as_array).into_iter().flatten();
            out.extend(amps.filter_map(|amp| {
                let word = amp.get("match")?.as_array()?.first()?.as_str()?.replace('+', " ");
                let name = amp.get("name").and_then(Value::as_str).map_or_else(|| word.clone(), str::to_owned);
                Some(Variant {
                    capture: word,
                    ..plain(None, format!("a {name} capture"))
                })
            }));
        }
        _ => {}
    }
    out
}

/// One variant of a kind, and the face it wears.
struct Algorithm {
    index: Option<usize>,
    name: String,
    /// The face, its namespace and its manifest entry's tiers.
    face: Option<Worn>,
    /// The face was chosen by this algorithm's own name (not the kind's
    /// default, worn because nothing names it).
    named: bool,
    /// The kind's parameters (by key) a control of the face reaches.
    bound: BTreeSet<String>,
}

struct Worn {
    file: String,
    namespace: String,
    tiers: Tiers,
}

/// A face's sizes, from its manifest entry: each the file made for it.
#[derive(Default)]
struct Tiers {
    desktop: Option<String>,
    ipad: Option<String>,
    phone: Option<String>,
    row: Option<String>,
}

struct Inventory {
    kinds: Vec<KindReport>,
}

struct KindReport {
    id: &'static str,
    web: bool,
    algorithm: Option<&'static str>,
    parameters: Vec<Parameter>,
    algorithms: Vec<Algorithm>,
    /// Binding rows whose leaf no control of the face has: `(face, leaf)`.
    dead: BTreeSet<(String, String)>,
    /// The parameters its Pro page has a control for.
    on_pro: BTreeSet<String>,
}

/// The names of a kind's algorithms: its algorithm parameter's choices, or
/// one unnamed algorithm.
pub fn algorithm_names(kind: &Kind, parameters: &[Parameter]) -> Vec<String> {
    let choices = kind
        .algorithm
        .and_then(|key| parameters.iter().find(|p| signal::parameter_key(&p.id) == key))
        .and_then(|p| match &p.unit {
            Unit::Choice(names) => Some(names.clone()),
            _ => None,
        });
    choices.unwrap_or_else(|| vec![String::from("(one)")])
}

/// The manifest entry whose face (or FX-row face) is `file`.
fn entry_of<'a>(doc: &'a Value, file: &str) -> Option<&'a Value> {
    match doc {
        Value::Object(map) => {
            let own = map.get("ns").is_some()
                && (map.get("face").and_then(Value::as_str) == Some(file)
                    || map.get("row").and_then(|r| r.get("face")).and_then(Value::as_str) == Some(file));
            if own {
                return Some(doc);
            }
            map.iter()
                .filter(|(key, _)| key.as_str() != "blocks")
                .find_map(|(_, value)| entry_of(value, file))
        }
        Value::Array(items) => items.iter().find_map(|item| entry_of(item, file)),
        _ => None,
    }
}

fn tiers_of(entry: &Value) -> Tiers {
    let file = |value: Option<&Value>| value.and_then(|v| v.get("face")).and_then(Value::as_str).map(str::to_owned);
    let tiers = entry.get("tiers");
    Tiers {
        desktop: entry.get("face").and_then(Value::as_str).map(str::to_owned),
        ipad: file(tiers.and_then(|t| t.get("ipad"))),
        phone: file(tiers.and_then(|t| t.get("phone"))),
        row: file(entry.get("row")),
    }
}

/// The face a block of `kind` set up as `variant` wears, as the FX row
/// picks it.
fn worn(doc: &Value, kind: &str, variant: &Variant) -> Option<Worn> {
    let face = choice::editor_face_in(doc, kind, variant.pick())?;
    let tiers = entry_of(doc, &face.face).map(tiers_of).unwrap_or_default();
    Some(Worn {
        file: face.face,
        namespace: face.namespace,
        tiers,
    })
}

/// The inventory: every kind's algorithms, the face each wears and what
/// of the block its controls reach. `leaves_of(face)` is the face's
/// controls' addresses (`dly/time`); `web` the kinds a browser makes.
/// `anywhere` is every control of every face (`ns/leaf`): a binding whose
/// control no face has is dead; one the worn face lacks but another face
/// of its namespace has (the tremolo's Mode, on the vibrato) is not.
fn inventory(
    doc: &Value,
    leaves_of: &dyn Fn(&str) -> BTreeSet<String>,
    anywhere: &BTreeSet<String>,
    web: &BTreeSet<String>,
    on_pro: &dyn Fn(&str) -> BTreeSet<String>,
) -> Inventory {
    let kinds = KINDS
        .iter()
        .map(|kind| {
            let parameters = (kind.parameters)();
            let mut dead = BTreeSet::new();
            let algorithms = variants(kind, &parameters, doc)
                .into_iter()
                .map(|variant| {
                    let face = worn(doc, kind.id, &variant);
                    let (index, name, named) = (variant.index, variant.name.clone(), variant.named() && face.is_some());
                    // The block as this variant has it: every parameter at its
                    // default, its algorithm parameter at its own.
                    let params: Vec<(String, f64)> = parameters
                        .iter()
                        .map(|p| {
                            let key = signal::parameter_key(&p.id);
                            let value = match (index, kind.algorithm) {
                                (Some(at), Some(algorithm)) if key == algorithm => at as f64,
                                _ => p.default,
                            };
                            (key, value)
                        })
                        .collect();
                    let bound = face.as_ref().map_or_else(BTreeSet::new, |face| {
                        let on_face = leaves_of(&face.file);
                        let mut bound = BTreeSet::new();
                        for (leaf, key) in binding::bindings(&face.namespace, &params) {
                            let address = format!("{}/{leaf}", face.namespace);
                            if on_face.contains(&address) {
                                bound.insert(key);
                            } else if !anywhere.contains(&address) {
                                dead.insert((face.file.clone(), leaf));
                            }
                        }
                        bound
                    });
                    Algorithm {
                        index,
                        name,
                        face,
                        named,
                        bound,
                    }
                })
                .collect();
            KindReport {
                id: kind.id,
                web: web.contains(kind.id),
                algorithm: kind.algorithm,
                parameters,
                algorithms,
                dead,
                on_pro: on_pro(kind.id),
            }
        })
        .collect();
    Inventory { kinds }
}

/// How an algorithm wears its face.
fn status(kind: &KindReport, algorithm: &Algorithm) -> &'static str {
    let Some(face) = &algorithm.face else { return "no face" };
    let sharing = kind
        .algorithms
        .iter()
        .filter(|other| other.face.as_ref().is_some_and(|f| f.file == face.file))
        .count();
    match (algorithm.named, sharing) {
        (false, _) if algorithm.index.is_some() && kind.algorithms.iter().any(|a| a.index.is_some() && a.named) => "fallback (not its own)",
        (false, _) => "the kind's face",
        (true, 1) => "its own",
        (true, _) => "family face",
    }
}

fn keys(kind: &KindReport) -> Vec<String> {
    kind.parameters.iter().map(|p| signal::parameter_key(&p.id)).collect()
}

/// The parameters no algorithm's face reaches.
fn never_bound(kind: &KindReport) -> Vec<String> {
    keys(kind)
        .into_iter()
        .filter(|key| !kind.algorithms.iter().any(|a| a.bound.contains(key)))
        .collect()
}

fn or_dash(file: Option<&String>) -> String {
    file.map_or_else(|| String::from("—"), |f| format!("`{f}`"))
}

/// `docs/signal/blocks.md`.
fn markdown(inventory: &Inventory) -> String {
    let mut out = String::new();
    let every = || inventory.kinds.iter().flat_map(|k| k.algorithms.iter().map(move |a| (k, a)));
    let algorithms = every().filter(|(_, a)| a.index.is_some()).count();
    let variants = every().filter(|(_, a)| a.index.is_none()).count();
    let faced = every().filter(|(_, a)| a.index.is_some() && a.face.is_some()).count();
    let own = every().filter(|(k, a)| a.index.is_some() && status(k, a) == "its own").count();
    let parameters: usize = inventory.kinds.iter().map(|k| k.parameters.len()).sum();
    let bound: usize = inventory.kinds.iter().map(|k| k.parameters.len() - never_bound(k).len()).sum();
    let _ = writeln!(out, "# Signal's blocks and their faces\n");
    let _ = writeln!(
        out,
        "Generated by `signal-app`'s `blocks` test (`apps/signal/tests/integration/blocks.rs`) from the effect contracts, the faces' manifest"
    );
    let _ = writeln!(
        out,
        "(`plugin-faces`' `rig_faces::manifest`) and the FX row's bindings (`block-faces`' `binding`). Don't edit it:"
    );
    let _ = writeln!(out, "`just signal-blocks` writes it again. The same, as data: `blocks.json`;");
    let _ = writeln!(out, "what is still missing: `face-gaps.txt`.\n");
    let _ = writeln!(out, "| | |\n|---|---|");
    let _ = writeln!(out, "| Block kinds | {} |", inventory.kinds.len());
    let _ = writeln!(out, "| Algorithms | {algorithms} |");
    let _ = writeln!(
        out,
        "| More set-ups the FX row picks a face for by the block's name or capture (`#` —) | {variants} |"
    );
    let _ = writeln!(out, "| Algorithms with a face | {faced} |");
    let _ = writeln!(out, "| Algorithms with a face of their own | {own} |");
    let _ = writeln!(out, "| Parameters a face control reaches | {bound} of {parameters} |\n");
    let _ = writeln!(
        out,
        "**How a face is drawn.** A face has versions for other rooms (the row's, the desktop's, the tall one, the"
    );
    let _ = writeln!(
        out,
        "iPad's, the phone's, an amp's other proportions: the columns below). The FX row draws whichever fills its box"
    );
    let _ = writeln!(
        out,
        "most, fitted whole, at any window size. A browser draws no face: every block is edited there by its parameter"
    );
    let _ = writeln!(
        out,
        "cards (`fx_row::face_editor` is native only). \"Web\" says whether a browser makes the block at all.\n"
    );
    let _ = writeln!(
        out,
        "**Every parameter is editable.** A parameter no face control reaches is a card on the face's More side (the"
    );
    let _ = writeln!(
        out,
        "FX row's MORE button) and, where the effect has one, a control on its Pro page, so \"not reached by any face\""
    );
    let _ = writeln!(out, "below means \"edited there, not on the face\".\n");
    let _ = writeln!(
        out,
        "**Status.** *its own*: a face only this algorithm wears. *family face*: one face for several algorithms."
    );
    let _ = writeln!(
        out,
        "*the kind's face*: one face for the whole kind. *fallback*: no face names it, so it wears the kind's default.\n"
    );
    for kind in &inventory.kinds {
        let _ = writeln!(out, "## {}\n", kind.id);
        let algorithm = kind.algorithm.map_or_else(|| String::from("none"), |a| format!("`{a}`"));
        let _ = writeln!(
            out,
            "Web: {}. Algorithm parameter: {algorithm}. Parameters: {}.\n",
            if kind.web { "yes" } else { "no" },
            kind.parameters.len()
        );
        let _ = writeln!(out, "| # | Algorithm | Status | Face (FX row) | Desktop | iPad | Phone | Bound |");
        let _ = writeln!(out, "|---|---|---|---|---|---|---|---|");
        for a in &kind.algorithms {
            let (row, desk, ipad, phone) = a.face.as_ref().map_or_else(
                || ("—".to_owned(), "—".to_owned(), "—".to_owned(), "—".to_owned()),
                |f| {
                    (
                        format!("`{}`", f.file),
                        or_dash(f.tiers.desktop.as_ref()),
                        or_dash(f.tiers.ipad.as_ref()),
                        or_dash(f.tiers.phone.as_ref()),
                    )
                },
            );
            let _ = writeln!(
                out,
                "| {} | {} | {} | {row} | {desk} | {ipad} | {phone} | {} of {} |",
                a.index.map_or_else(|| String::from("—"), |i| i.to_string()),
                a.name,
                status(kind, a),
                a.bound.len(),
                kind.parameters.len()
            );
        }
        let never = never_bound(kind);
        let reached: Vec<String> = keys(kind).into_iter().filter(|key| !never.contains(key)).collect();
        let list = |keys: &[String]| {
            if keys.is_empty() {
                String::from("none")
            } else {
                keys.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ")
            }
        };
        let _ = writeln!(out, "\nReached by a face: {}.\n", list(&reached));
        let _ = writeln!(out, "Not reached by any face: {}.\n", list(&never));
        if !kind.dead.is_empty() {
            let dead: Vec<String> = kind.dead.iter().map(|(face, leaf)| format!("`{leaf}` on `{face}`")).collect();
            let _ = writeln!(out, "Bound to a control no face has: {}.\n", dead.join(", "));
        }
    }
    let _ = writeln!(out, "## Not inventoried yet\n");
    for (id, why) in NOT_YET {
        let _ = writeln!(out, "- `{id}`: {why}.");
    }
    out
}

/// `docs/signal/blocks.json`.
fn data(inventory: &Inventory) -> String {
    let kinds: Vec<Value> = inventory
        .kinds
        .iter()
        .map(|kind| {
            let algorithms: Vec<Value> = kind
                .algorithms
                .iter()
                .map(|a| {
                    let face = a.face.as_ref().map(|f| json!({ "fx_row": f.file, "namespace": f.namespace, "desktop": f.tiers.desktop, "ipad": f.tiers.ipad, "phone": f.tiers.phone, "row": f.tiers.row }));
                    json!({ "index": a.index, "name": a.name, "status": status(kind, a), "face": face, "bound": a.bound })
                })
                .collect();
            json!({ "kind": kind.id, "web": kind.web, "algorithm_parameter": kind.algorithm, "parameters": keys(kind), "algorithms": algorithms, "never_bound": never_bound(kind) })
        })
        .collect();
    let not_yet: Vec<Value> = NOT_YET.iter().map(|(id, why)| json!({ "kind": id, "why": why })).collect();
    let mut text = serde_json::to_string_pretty(&json!({ "kinds": kinds, "not_inventoried": not_yet })).expect("json");
    text.push('\n');
    text
}

/// Every gap, one line each: what `face-gaps.txt` lists until it's fixed.
/// A parameter on the effect's Pro page is none: a hardware face shows what
/// the hardware has, and the engine has more.
fn gaps(inventory: &Inventory) -> Vec<String> {
    let mut out = Vec::new();
    for kind in &inventory.kinds {
        for a in &kind.algorithms {
            match status(kind, a) {
                "no face" => out.push(format!("{}/{}: no face", kind.id, a.name)),
                "fallback (not its own)" => out.push(format!("{}/{}: no face of its own", kind.id, a.name)),
                _ => {}
            }
        }
        for key in never_bound(kind).into_iter().filter(|key| !kind.on_pro.contains(key)) {
            out.push(format!("{}.{key}: no face control", kind.id));
        }
        for (face, leaf) in &kind.dead {
            out.push(format!("{}: bound leaf {leaf} is not on {face}", kind.id));
        }
    }
    for (id, _) in NOT_YET {
        out.push(format!("{id}: not inventoried"));
    }
    out
}

/// The parameters `effect`'s factory Pro page has a control for: all its
/// schema names, or the library would have refused the package.
fn pro_parameters(library: &Library, schemas: &[effect_face::Schema], effect: &str) -> BTreeSet<String> {
    if library.pro(effect).is_none() {
        return BTreeSet::new();
    }
    schemas
        .iter()
        .filter(|s| s.effect == effect)
        .flat_map(|s| s.ids().map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The kinds a browser makes: the web assembly's `ENGINES`, read from its
/// source (an app's crate isn't a dependency a screen may have).
fn web_kinds(root: &Path) -> BTreeSet<String> {
    let source = std::fs::read_to_string(root.join("apps/signal/web-assembly/src/effects.rs")).expect("the web assembly's effects");
    let start = source.find("pub const ENGINES").expect("ENGINES");
    let list = &source[start..];
    let list = &list[..list.find("];").expect("ENGINES ends")];
    list.split('"').skip(1).step_by(2).map(str::to_owned).collect()
}

/// Every rig face's used addresses, by file: each of its catalog's
/// params its scene uses (a control bound to it, an expression reading it,
/// a graph's handles), not those its catalog lists and nothing draws.
fn face_leaves() -> BTreeMap<String, BTreeSet<String>> {
    plugin_faces::all()
        .into_iter()
        .filter(|f| f.plugin == plugin_faces::rig_faces::PLUGIN)
        .map(|f| {
            let scene = serde_json::to_string(&f.scene).unwrap_or_default();
            let used = f
                .params
                .iter()
                .map(|p| p.addr.0.clone())
                .filter(|addr| scene.contains(&format!("\"{addr}\"")) || scene.contains(&format!("({addr})")))
                .collect();
            (f.file.to_owned(), used)
        })
        .collect()
}

fn checked(path: &Path, wanted: &str, update: bool) {
    if update {
        std::fs::write(path, wanted).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        return;
    }
    let have = std::fs::read_to_string(path).unwrap_or_default();
    assert!(have == wanted, "{} is not what the code says: just signal-blocks", path.display());
}

#[test]
fn the_inventory_is_what_the_code_says_and_every_gap_is_listed() {
    let root = root();
    let doc: Value = serde_json::from_str(&plugin_faces::rig_faces::manifest()).expect("the manifest");
    let leaves = face_leaves();
    let leaves_of = |file: &str| leaves.get(file).cloned().unwrap_or_default();
    let anywhere: BTreeSet<String> = leaves.values().flatten().cloned().collect();
    let schemas = effect_schemas::all();
    let library = Library::open(
        vec![(root.join("features/ui/plugin-ui/face-library/factory"), Origin::Factory)],
        schemas.clone(),
    );
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    let on_pro = |effect: &str| pro_parameters(&library, &schemas, effect);
    let inventory = inventory(&doc, &leaves_of, &anywhere, &web_kinds(&root), &on_pro);
    let update = std::env::var_os("UPDATE_BLOCKS").is_some();
    let docs = root.join("docs/signal");
    std::fs::create_dir_all(&docs).expect("docs/signal");
    checked(&docs.join("blocks.md"), &markdown(&inventory), update);
    checked(&docs.join("blocks.json"), &data(&inventory), update);
    let found = gaps(&inventory);
    let listed_path = docs.join("face-gaps.txt");
    if update {
        let header = "# Every block, algorithm and parameter still without a face, a binding or a place on its effect's Pro page: apps/signal/tests/integration/blocks.rs's list.\n# Fix one and delete its line; never add one to get green.\n";
        std::fs::write(&listed_path, format!("{header}{}\n", found.join("\n"))).expect("face-gaps.txt");
        return;
    }
    let listed: BTreeSet<String> = std::fs::read_to_string(&listed_path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(str::to_owned)
        .collect();
    let found: BTreeSet<String> = found.into_iter().collect();
    let new: Vec<&String> = found.difference(&listed).collect();
    let fixed: Vec<&String> = listed.difference(&found).collect();
    assert!(
        new.is_empty(),
        "gaps not in docs/signal/face-gaps.txt (give them a face or a binding): {new:#?}"
    );
    assert!(fixed.is_empty(), "fixed, so take them out of docs/signal/face-gaps.txt: {fixed:#?}");
}

#[test]
fn every_algorithm_parameter_named_is_a_choice() {
    for kind in KINDS {
        let Some(key) = kind.algorithm else { continue };
        let parameters = (kind.parameters)();
        let found = parameters.iter().find(|p| signal::parameter_key(&p.id) == key);
        assert!(
            matches!(found.map(|p| &p.unit), Some(Unit::Choice(_))),
            "{}.{key} is a choice",
            kind.id
        );
    }
}

#[test]
fn a_face_is_found_by_its_desktop_or_its_row_file() {
    let doc = json!({ "gate": { "face": "51-gate", "ns": "gate", "tiers": { "phone": { "face": "51-gate-phone" } }, "row": { "face": "51-gate-row" } } });
    let tiers = tiers_of(entry_of(&doc, "51-gate-row").expect("by its row"));
    assert_eq!(tiers.desktop.as_deref(), Some("51-gate"));
    assert_eq!(tiers.phone.as_deref(), Some("51-gate-phone"));
    assert_eq!(tiers.ipad, None);
    assert!(entry_of(&doc, "nothing").is_none());
}

/// The modulation faces' knobs by role, their families and their Engine
/// switch, as `face_binding` holds them, are the modulation contract's.
#[test]
fn the_modulation_faces_follow_the_contracts_profiles() {
    use modulation::profiles::{Character, PROFILES};
    let knobs = ["knoba", "knobb", "knobc", "knobd"];
    for (index, profile) in PROFILES.iter().enumerate() {
        let params: Vec<(String, f64)> = std::iter::once(("profile".to_string(), index as f64))
            .chain(knobs.iter().map(|k| ((*k).to_string(), 0.5)))
            .collect();
        let family = match profile.id {
            id if id.starts_with("trem") => "tremolo",
            id if id.starts_with("wah") => "wah",
            id if id.starts_with("flanger") => "flanger",
            id if id.starts_with("vibrato") => "vibrato",
            _ => "chorus",
        };
        assert_eq!(
            binding::machine("modulation", None, Some(index as f64)).as_deref(),
            Some(family),
            "{}",
            profile.id
        );
        for (role, namespace, leaf) in [
            (Character::Colour, "mod", "color"),
            (Character::Feedback, "mod", "feedback"),
            (Character::Width, "mod", "width"),
            (Character::Position, "wah", "position"),
        ] {
            let slot = profile.voicing.knobs.iter().position(|k| k.role == role);
            let bound = binding::bindings(namespace, &params)
                .into_iter()
                .find(|(l, _)| l == leaf)
                .map(|(_, key)| key);
            assert_eq!(bound, slot.map(|s| knobs[s].to_string()), "{} {role:?}", profile.id);
        }
    }
}

/// The units drawn for the blocks with no hardware face are their blocks':
/// each named for its algorithm in its contract's list, each control the
/// parameter of the same id with the same range.
#[test]
fn the_unit_faces_are_their_blocks_algorithms_and_parameters() {
    let doc: Value = serde_json::from_str(&plugin_faces::rig_faces::manifest()).expect("the manifest");
    let faces = plugin_faces::all();
    for kind in kinds()
        .iter()
        .filter(|k| ["saturation", "limiter", "pitch-correction", "transient", "drum-trigger"].contains(&k.id))
    {
        let parameters = (kind.parameters)();
        let names = algorithm_names(kind, &parameters);
        let entries = doc["units"][kind.id].as_array().unwrap_or_else(|| panic!("{} has units", kind.id));
        assert_eq!(entries.len(), names.len(), "{}: a unit for every algorithm", kind.id);
        for entry in entries {
            let index: usize = entry["match"][0].as_str().and_then(|i| i.parse().ok()).expect("an index");
            if kind.algorithm.is_some() {
                assert_eq!(entry["name"].as_str(), Some(names[index].as_str()), "{} #{index}", kind.id);
            }
            let file = entry["face"].as_str().expect("a face");
            let face = faces.iter().find(|f| f.file == file).unwrap_or_else(|| panic!("{file} is drawn"));
            for p in face.params.iter().filter(|p| !p.addr.0.ends_with("/on")) {
                let leaf = p.addr.0.split_once('/').map_or("", |(_, leaf)| leaf);
                let contract = parameters
                    .iter()
                    .find(|c| signal::parameter_key(&c.id) == leaf)
                    .unwrap_or_else(|| panic!("{file}: {leaf} is a parameter"));
                assert_eq!((p.range.min, p.range.max), (contract.min, contract.max), "{file}: {leaf}'s range");
            }
        }
    }
}
