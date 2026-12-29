//! Which view a block is shown through, and what switching does: pure
//! functions over the library and the block's values.

use std::collections::BTreeMap;
use std::sync::Arc;

use effect_face::{BYPASS, Edit, Face, Held, PackageKind};
use face_library::{Library, Package};
use frame::surface::proto::ParamAddr;
use plugin_input::controls::ControlKey;

/// A step key's move, as the kit's knobs (a wheel notch): a fiftieth of
/// the control's travel; a page key's, a tenth.
const STEP: f64 = 0.02;
const PAGE: f64 = 0.10;

/// One change a gesture on a panel asks of the block, for the host to send
/// as its chain actions (`set_block_parameter`, `bypass_block`,
/// `set_block_face`), together as one undo step.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Parameter {
        id: String,
        value: f64,
    },
    /// The block switched off (`true`) or on: `bypass_block`.
    Bypass(bool),
    /// Show the block through this package (a face, another Pro), or the
    /// effect's own Pro (`None`).
    Face(Option<String>),
    /// The block's file, its asset (a capture, an impulse response):
    /// `set_block_asset`.
    Asset(Option<String>),
    /// The block's state, as JSON (the amp simulator's files): `set_block_state`.
    State(Option<String>),
    /// One of the words the block keeps (what a band is called), or `None`
    /// for it to go: `set_block_text`.
    Word {
        key: String,
        text: Option<String>,
    },
    /// Show an equaliser's regions, or don't: on every one of this person's,
    /// not a change to the block.
    Regions(bool),
    /// A file picker's button pressed: the panel asks which file (not a
    /// change to the block; the host shows the picker).
    Pick(String),
    /// Its header asks something of the window it's in (not a change to the
    /// block; the window answers it: `window::HostHeader`).
    Ask(effect_face::host::Ask),
}

impl Change {
    /// The block's state after this change.
    pub fn apply(&self, held: &mut Held, face: &mut Option<String>) {
        match self {
            Change::Parameter { id, value } => {
                held.insert(id.clone(), *value);
            }
            Change::Bypass(bypassed) => {
                held.insert(BYPASS.into(), if *bypassed { 0.0 } else { 1.0 });
            }
            Change::Face(id) => id.clone_into(face),
            Change::Asset(_) | Change::State(_) | Change::Word { .. } | Change::Regions(_) | Change::Pick(_) | Change::Ask(_) => {}
        }
    }
}

/// A face's edits as changes: [`BYPASS`] is the block's on/off.
#[must_use]
pub fn changes(edits: Vec<Edit>) -> Vec<Change> {
    edits
        .into_iter()
        .map(|(id, value)| {
            if id == BYPASS {
                Change::Bypass(value < 0.5)
            } else {
                Change::Parameter { id, value }
            }
        })
        .collect()
}

/// The Pro each effect opens with, by the effect's id: this person's
/// choice, for every block that chose no view of its own. An effect left
/// out, or whose Pro isn't installed, opens with the factory's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Looks(pub BTreeMap<String, String>);

impl Looks {
    /// `effect`'s own Pro: what a block that chose no view is shown with.
    #[must_use]
    pub fn own<'a>(&self, library: &'a Library, effect: &str) -> Option<&'a Arc<Package>> {
        self.0
            .get(effect)
            .and_then(|id| installed(library, effect, id))
            .filter(|p| p.face.kind() == PackageKind::Pro)
            .or_else(|| library.pro(effect))
    }

    /// The package a block of `effect` set to show `face` is drawn with:
    /// that one (a face or a Pro), or the effect's own Pro when it has none
    /// or the library hasn't got it ([`is_missing`]).
    #[must_use]
    pub fn shown<'a>(&self, library: &'a Library, effect: &str, face: Option<&str>) -> Option<&'a Arc<Package>> {
        face.and_then(|id| installed(library, effect, id))
            .or_else(|| self.own(library, effect))
    }
}

/// [`Looks::shown`] where every effect opens with the factory's.
#[must_use]
pub fn shown<'a>(library: &'a Library, effect: &str, face: Option<&str>) -> Option<&'a Arc<Package>> {
    Looks::default().shown(library, effect, face)
}

/// An effect a person can choose the look of: its Pros, the factory's first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dressed {
    pub effect: String,
    /// What the factory calls the effect (`Compressor`).
    pub name: String,
    pub pros: Vec<Pro>,
}

/// One Pro an effect can open with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pro {
    pub id: String,
    pub name: String,
    pub author: String,
}

/// Every effect with more than the factory's Pro installed.
#[must_use]
pub fn dressed(library: &Library) -> Vec<Dressed> {
    let mut out: Vec<Dressed> = Vec::new();
    for package in library.packages().iter().filter(|p| p.face.kind() == PackageKind::Pro) {
        let manifest = package.face.manifest();
        if out.iter().any(|d| d.effect == manifest.effect) {
            continue;
        }
        let Some(factory) = library.pro(&manifest.effect) else { continue };
        let of = |p: &Arc<Package>| Pro {
            id: p.face.id().to_string(),
            name: p.face.manifest().name.clone(),
            author: p.face.manifest().author.clone(),
        };
        let others = library.packages().iter().filter(|p| {
            p.face.kind() == PackageKind::Pro && p.face.manifest().effect == manifest.effect && p.face.id() != factory.face.id()
        });
        let pros: Vec<Pro> = std::iter::once(factory).chain(others).map(of).collect();
        if pros.len() > 1 {
            out.push(Dressed {
                effect: manifest.effect.clone(),
                name: pros[0].name.clone(),
                pros,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn installed<'a>(library: &'a Library, effect: &str, id: &str) -> Option<&'a Arc<Package>> {
    library.find(id).filter(|p| p.face.manifest().effect == effect)
}

/// Whether the view a block of `effect` saved isn't in this library (it
/// comes from one this person doesn't have): its Pro stands in, and the
/// block keeps its choice for when it's there.
#[must_use]
pub fn is_missing(library: &Library, effect: &str, face: Option<&str>) -> bool {
    face.is_some_and(|id| installed(library, effect, id).is_none())
}

/// The changes that switch a block of `effect` holding `held` to `to` (a
/// package's id, or `None` for the effect's own Pro): the view, and the
/// algorithm a face shows when another is selected. Nothing else: what was
/// dialled anywhere is kept.
#[must_use]
pub fn switch(library: &Library, effect: &str, to: Option<&str>, held: &Held) -> Vec<Change> {
    let Some(id) = to else { return vec![Change::Face(None)] };
    let Some(package) = installed(library, effect, id) else {
        return Vec::new();
    };
    let mut out = vec![Change::Face(Some(id.to_string()))];
    out.extend(changes(package.face.enter(held)));
    out
}

/// One view a block can be switched to.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The package's id; `None` is the effect's own Pro.
    pub id: Option<String>,
    pub name: String,
    pub kind: PackageKind,
    /// The algorithm a face shows (its schema's id).
    pub algorithm: Option<String>,
    /// Whether it shows the algorithm the block runs now (a Pro shows any).
    pub fits: bool,
}

/// The views a block of `effect` holding `held` can be shown through: its
/// own Pro, every other Pro by name, then its faces (the ones for its
/// running algorithm first).
#[must_use]
pub fn choices(library: &Library, looks: &Looks, effect: &str, held: &Held) -> Vec<Choice> {
    let own = looks.own(library, effect).map(|p| p.face.id());
    let mut out: Vec<Choice> = library
        .packages()
        .iter()
        .filter(|p| p.face.manifest().effect == effect)
        .map(|p| {
            let own = own == Some(p.face.id());
            Choice {
                id: (!own).then(|| p.face.id().to_string()),
                name: view_name(library, p),
                kind: p.face.kind(),
                algorithm: p.face.manifest().algorithm.clone(),
                fits: p.face.shows(held),
            }
        })
        .collect();
    // Stable: within each, the library's order, which is by name.
    out.sort_by_key(|c| (c.id.is_some(), c.kind == PackageKind::Face, !c.fits));
    out
}

/// What the factory's Pro is called where an effect's views are listed.
const FACTORY_PRO: &str = "Pro";

/// What `package` is called among its effect's views.
fn view_name(library: &Library, package: &Package) -> String {
    let manifest = package.face.manifest();
    if library.pro(&manifest.effect).is_some_and(|p| p.face.id() == package.face.id()) {
        FACTORY_PRO.into()
    } else {
        manifest.name.clone()
    }
}

/// What a face shown on `held` marks: the Pro settings it can't show, by
/// the parameters' names. Empty on a Pro.
#[must_use]
pub fn pro_settings(face: &Face, held: &Held) -> Vec<String> {
    if face.kind() == PackageKind::Pro {
        return Vec::new();
    }
    face.pro_settings(held)
        .into_iter()
        .map(|id| face.schema().parameter(&id).map_or(id, |p| p.name.clone()))
        .collect()
}

/// The changes that clear what [`pro_settings`] marks.
#[must_use]
pub fn clear_pro_settings(face: &Face, held: &Held) -> Vec<Change> {
    changes(face.clear_pro_settings(held))
}

/// What a narrow place (a mixer strip, a rack row) says of a block's view
/// when it can't draw it all: the view's name, the algorithm it runs (its
/// label, `LA-2A`) and how many Pro settings a face is keeping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub view: String,
    pub algorithm: Option<String>,
    pub pro_settings: usize,
}

/// The [`Label`] of a block of `effect` holding `held`, shown through `face`.
#[must_use]
pub fn label(library: &Library, looks: &Looks, effect: &str, face: Option<&str>, held: &Held) -> Option<Label> {
    let package = looks.shown(library, effect, face)?;
    let schema = package.face.schema();
    let added = schema.added_algorithm(held).map(|(_, name)| name.clone());
    let algorithm = added.or_else(|| {
        let algorithms = schema.algorithm.as_ref()?;
        let parameter = schema.parameter(&algorithms.param)?;
        let parameters::Unit::Choice(names) = &parameter.unit else {
            return None;
        };
        names.get(schema.value(held, &algorithms.param).round().max(0.0) as usize).cloned()
    });
    Some(Label {
        view: view_name(library, package),
        algorithm,
        pro_settings: pro_settings(&package.face, held).len(),
    })
}

/// The block's change for `path` chosen in `face`'s picker `key` (`None`: no
/// file), on a block holding `files`.
#[must_use]
pub fn choose_file(face: &Face, key: &str, path: Option<&str>, files: &effect_face::Files) -> Option<Change> {
    Some(match face.choose(key, path, files)? {
        effect_face::FileEdit::Asset(asset) => Change::Asset(asset),
        effect_face::FileEdit::State(state) => Change::State(state),
    })
}

/// A file's name as a picker shows it: its stem (`Deluxe Reverb`).
#[must_use]
pub fn file_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\', ':']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_string()
}

/// The control a key acts on: the one last touched, or else the face's
/// first that writes the engine. Bypass and unbound controls take no key.
#[must_use]
pub fn typed_into(face: &Face, touched: Option<&str>) -> Option<String> {
    let typeable = |c: &effect_face::Control| matches!(c.role, effect_face::Role::Engine | effect_face::Role::Local);
    touched
        .and_then(|address| face.control(address))
        .filter(|c| typeable(c))
        .or_else(|| face.controls().iter().find(|c| c.role == effect_face::Role::Engine))
        .map(|c| c.address.clone())
}

/// What a key on a panel asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Keyed {
    /// Open the value entry on this control (`control.type_value`, Enter).
    Type(String),
    /// These changes: a step, a page, the ends, a reset.
    Changes(Vec<Change>),
}

/// A focused control's key (the plug-in keymap's `control.*` action) on
/// `package` holding `held`, acting on [`typed_into`]'s control. `None`
/// when there's nothing to act on, or the move changes nothing.
#[must_use]
pub fn keyed(package: &Package, held: &Held, touched: Option<&str>, key: ControlKey) -> Option<Keyed> {
    let address = typed_into(&package.face, touched)?;
    let edits = match key {
        ControlKey::TypeValue => return Some(Keyed::Type(address)),
        ControlKey::Reset => package.face.reset(&address).ok()?,
        _ => {
            let range = &package.catalog.param(&ParamAddr::new(address.clone()))?.range;
            let control = package.face.control(&address)?;
            let now = package
                .face
                .values(held)
                .into_iter()
                .find(|(at, _)| *at == address)
                .map_or(control.default, |(_, value)| value);
            let to = moved(range.to_normalized(now), key)?;
            package.face.edit(&address, range.to_real(to)).ok()?
        }
    };
    let changes = changes(crate::sync::kept(&package.face, held, edits));
    (!changes.is_empty()).then_some(Keyed::Changes(changes))
}

/// Where a move key takes a control at `at` (its travel, 0 to 1); `None`
/// for a key that isn't a move.
fn moved(at: f64, key: ControlKey) -> Option<f64> {
    let to = match key {
        ControlKey::StepUp(fineness) => at + STEP / fineness.ratio(),
        ControlKey::StepDown(fineness) => at - STEP / fineness.ratio(),
        ControlKey::PageUp => at + PAGE,
        ControlKey::PageDown => at - PAGE,
        ControlKey::ToMin => 0.0,
        ControlKey::ToMax => 1.0,
        ControlKey::Reset | ControlKey::TypeValue => return None,
    };
    Some(to.clamp(0.0, 1.0))
}
