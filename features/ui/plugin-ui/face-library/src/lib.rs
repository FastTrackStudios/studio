//! The faces and Pro skins a person has: packages read from library
//! folders (the factory's, shipped in the repo, then the person's own),
//! each checked against its effect's schema and its Frame document's
//! controls against its mapping, and read again when a file changes.
//!
//! A package that can't be used is refused with its reasons
//! ([`Library::refused`]) and never stops the rest: a bad manifest, a law
//! that misses its parameter, a document that doesn't parse or binds a
//! control the mapping doesn't declare, even a panic while reading it.
//!
//! A person's package with a factory package's id replaces it (a fork
//! edited in place); two of one person's with one id keep the first.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock, Weak};
use std::time::Duration;

pub mod factory;

use effect_face::{Face, PackageKind, Refusal, Schema, manifest};
use frame::document::proto::Scene;
use frame::surface::proto::{ActionInfo, Catalog, ControlKind, EntryId, FeedInfo, FeedKind, ParamInfo, ParamKind, Range, Source, Unit};
use frame::surface::runtime::Surface;

/// Where a package came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// Shipped with Studio (`features/ui/plugin-ui/faces`).
    Factory,
    /// The person's library folder.
    Local,
}

/// A package ready to draw: its checked face, its document and the
/// catalog its document is played against.
#[derive(Debug, Clone)]
pub struct Package {
    pub face: Face,
    pub scene: Scene,
    pub catalog: Catalog,
    pub folder: PathBuf,
    pub origin: Origin,
}

/// Every package in a set of folders, kept current. A clone shares its
/// packages.
#[derive(Debug, Clone)]
pub struct Library {
    folders: Vec<(PathBuf, Origin)>,
    schemas: Vec<Schema>,
    packages: Vec<Arc<Package>>,
    /// The ids the factory's packages have, whoever's package has one now.
    factory: BTreeSet<String>,
    refused: Vec<Refusal>,
    stamp: u64,
}

/// How deep under a library folder a package's folder may sit
/// (`<library>/<author>/<package>/face.styx`).
const DEPTH: usize = 3;

impl Library {
    /// The packages in `folders` (in order: a later folder's package
    /// replaces an earlier one's of the same id), checked against
    /// `schemas`. A folder that doesn't exist holds nothing.
    #[must_use]
    pub fn open(folders: Vec<(PathBuf, Origin)>, schemas: Vec<Schema>) -> Library {
        let mut library = Library {
            folders,
            schemas,
            packages: Vec::new(),
            factory: BTreeSet::new(),
            refused: Vec::new(),
            stamp: 0,
        };
        library.read();
        library
    }

    /// Read every folder again if any file in them changed since the last
    /// read; whether it did. It asks the disk about every file: never on a
    /// window's thread, which a busy disk would hold for hundreds of
    /// milliseconds ([`watch`]).
    pub fn reload_if_changed(&mut self) -> bool {
        let _span = tracing::debug_span!("faces.look").entered();
        if stamp(&self.folders) == self.stamp {
            return false;
        }
        self.read();
        true
    }

    fn read(&mut self) {
        self.stamp = stamp(&self.folders);
        let mut by_id: BTreeMap<String, Arc<Package>> = BTreeMap::new();
        let mut refused = Vec::new();
        let mut factory = BTreeSet::new();
        for (folder, origin) in &self.folders {
            let mut seen_here: Vec<String> = Vec::new();
            for package in package_folders(folder) {
                for one in read_package(&package, *origin, &self.schemas) {
                    match one {
                        Ok(read) => {
                            let id = read.face.id().to_string();
                            if seen_here.contains(&id) {
                                refused.push(Refusal {
                                    package: id,
                                    reasons: vec![format!(
                                        "{} has the id of another package in {}",
                                        package.display(),
                                        folder.display()
                                    )],
                                });
                                continue;
                            }
                            seen_here.push(id.clone());
                            if *origin == Origin::Factory {
                                factory.insert(id.clone());
                            }
                            by_id.insert(id, Arc::new(read));
                        }
                        Err(refusal) => refused.push(refusal),
                    }
                }
            }
        }
        let mut packages: Vec<Arc<Package>> = by_id.into_values().collect();
        packages.sort_by(|a, b| {
            (
                a.face.manifest().effect.as_str(),
                a.face.kind() != PackageKind::Pro,
                a.face.manifest().name.as_str(),
            )
                .cmp(&(
                    b.face.manifest().effect.as_str(),
                    b.face.kind() != PackageKind::Pro,
                    b.face.manifest().name.as_str(),
                ))
        });
        self.packages = packages;
        self.factory = factory;
        self.refused = refused;
    }

    /// Every usable package: by effect, its Pros first, then by name.
    #[must_use]
    pub fn packages(&self) -> &[Arc<Package>] {
        &self.packages
    }

    /// Every refused package and why, from the last read.
    #[must_use]
    pub fn refused(&self) -> &[Refusal] {
        &self.refused
    }

    /// The package with id `id`.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Arc<Package>> {
        self.packages.iter().find(|p| p.face.id() == id)
    }

    /// `effect`'s own Pro, what a block that chose no view is shown with:
    /// the factory's (or the person's fork of it, by its id), else the
    /// first there is. A person's other Pros are chosen by name.
    #[must_use]
    pub fn pro(&self, effect: &str) -> Option<&Arc<Package>> {
        let pros = || {
            self.packages
                .iter()
                .filter(|p| p.face.kind() == PackageKind::Pro && p.face.manifest().effect == effect)
        };
        pros().find(|p| self.factory.contains(p.face.id())).or_else(|| pros().next())
    }

    /// The faces of `effect` that show `algorithm`.
    pub fn faces<'a>(&'a self, effect: &'a str, algorithm: &'a str) -> impl Iterator<Item = &'a Arc<Package>> {
        self.packages.iter().filter(move |p| {
            p.face.kind() == PackageKind::Face
                && p.face.manifest().effect == effect
                && p.face.manifest().algorithm.as_deref() == Some(algorithm)
        })
    }
}

/// The person's library folder: `STUDIO_FACES` if set, else `Faces` in
/// Studio's data folder.
#[must_use]
pub fn local_folder(environment: Option<PathBuf>, data: Option<PathBuf>) -> Option<PathBuf> {
    environment.or_else(|| data.map(|d| d.join("studio").join("Faces")))
}

/// The environment variable naming the person's faces folder.
pub const ENV_FACES: &str = "STUDIO_FACES";

/// The library as this machine has it: the factory's packages (carried in
/// the app, unpacked into its cache; the source folder in a development
/// build), then the person's own folder ([`ENV_FACES`], else `Faces` in the
/// data folder), checked against `schemas`. Every refusal is logged.
#[must_use]
pub fn standard(schemas: Vec<Schema>) -> Library {
    let mut folders = Vec::new();
    let cache = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("studio");
    match factory::folder(&cache) {
        Ok(folder) => folders.push((folder, Origin::Factory)),
        Err(why) => tracing::warn!(target: "faces", %why, "the factory faces couldn't be unpacked"),
    }
    if let Some(local) = local_folder(std::env::var_os(ENV_FACES).map(PathBuf::from), dirs::data_dir()) {
        folders.push((local, Origin::Local));
    }
    let library = Library::open(folders, schemas);
    for refusal in library.refused() {
        tracing::warn!(target: "faces", package = %refusal.package, reasons = ?refusal.reasons, "face package refused");
    }
    library
}

/// Keep `library` current from a thread of its own, its folders looked at
/// every `every`, until it's dropped. What's returned counts the times it
/// was read again. The disk is read with nothing locked: whoever draws from
/// the library only ever waits for a finished one to be put in its place.
///
/// With no thread to be had (a browser, which has no folders either) it
/// stays as it was read.
pub fn watch(library: &Arc<RwLock<Library>>, every: Duration) -> Arc<AtomicU64> {
    let reads = Arc::new(AtomicU64::new(0));
    let (shared, counted) = (Arc::downgrade(library), reads.clone());
    let own = library.read().unwrap_or_else(PoisonError::into_inner).clone();
    on_its_thread(move || read_again(own, &shared, every, &counted));
    reads
}

/// The library `read` gives, on a thread of its own: empty until it's read
/// (the factory's is 150 MB), counted as a first reading, then watched as
/// [`watch`] does.
pub fn load(read: impl FnOnce() -> Library + Send + 'static, every: Duration) -> (Arc<RwLock<Library>>, Arc<AtomicU64>) {
    let library = Arc::new(RwLock::new(Library::open(Vec::new(), Vec::new())));
    let reads = Arc::new(AtomicU64::new(0));
    let (shared, counted) = (Arc::downgrade(&library), reads.clone());
    on_its_thread(move || {
        let own = read();
        if put(&own, &shared, &counted) {
            read_again(own, &shared, every, &counted);
        }
    });
    (library, reads)
}

fn on_its_thread(work: impl FnOnce() + Send + 'static) {
    if let Err(why) = std::thread::Builder::new().name("faces".into()).spawn(work) {
        tracing::debug!(target: "faces", %why, "the faces' folders aren't watched");
    }
}

/// `own` read again each time its folders change, and put in `shared`,
/// until that's dropped.
fn read_again(mut own: Library, shared: &Weak<RwLock<Library>>, every: Duration, reads: &AtomicU64) {
    loop {
        std::thread::sleep(every);
        if shared.strong_count() == 0 {
            return;
        }
        if !own.reload_if_changed() {
            continue;
        }
        for refusal in own.refused() {
            tracing::warn!(target: "faces", package = %refusal.package, reasons = ?refusal.reasons, "face package refused");
        }
        if !put(&own, shared, reads) {
            return;
        }
    }
}

/// `own` in `shared`'s place. False: nobody has it any more.
fn put(own: &Library, shared: &Weak<RwLock<Library>>, reads: &AtomicU64) -> bool {
    let Some(library) = shared.upgrade() else { return false };
    *library.write().unwrap_or_else(PoisonError::into_inner) = own.clone();
    reads.fetch_add(1, Ordering::Release);
    true
}

/// One package's folder read and checked: a package for each effect it
/// serves (its own, then each of its manifest's `also`), each checked
/// against that effect. Its drawing is read once.
///
/// Each one that fails is its refusal: every reason, a panic while reading
/// it included.
pub fn read_package(folder: &Path, origin: Origin, schemas: &[Schema]) -> Vec<Result<Package, Refusal>> {
    let name = folder
        .file_name()
        .map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned());
    catch_unwind(AssertUnwindSafe(|| read_unguarded(folder, origin, schemas, &name))).unwrap_or_else(|_| {
        vec![Err(Refusal {
            package: name.clone(),
            reasons: vec!["reading it failed unexpectedly (a panic); it was skipped".into()],
        })]
    })
}

fn read_unguarded(folder: &Path, origin: Origin, schemas: &[Schema], name: &str) -> Vec<Result<Package, Refusal>> {
    let refuse = |why: String| Refusal {
        package: name.to_string(),
        reasons: vec![why],
    };
    let text = match std::fs::read_to_string(folder.join(manifest::FILE)) {
        Ok(text) => text,
        Err(e) => return vec![Err(refuse(format!("{}: {e}", manifest::FILE)))],
    };
    let manifest = match effect_face::read(&text) {
        Ok(manifest) => manifest,
        Err(why) => return vec![Err(refuse(format!("{}: {why}", manifest::FILE)))],
    };
    let scene = match frame::document::io::load_surface(folder.join(&manifest.document)) {
        Ok(scene) => scene,
        Err(e) => {
            return vec![Err(Refusal {
                package: manifest.id.clone(),
                reasons: vec![format!("its document: {e}")],
            })];
        }
    };
    manifest
        .serving()
        .iter()
        .map(|one| checked(one, &scene, folder, origin, schemas))
        .collect()
}

/// `manifest` (the package as one effect has it) checked against that
/// effect, over its drawing `scene`.
fn checked(manifest: &effect_face::Manifest, scene: &Scene, folder: &Path, origin: Origin, schemas: &[Schema]) -> Result<Package, Refusal> {
    let refuse = |why: String| Refusal {
        package: manifest.id.clone(),
        reasons: vec![why],
    };
    let schema = schemas.iter().find(|s| s.effect == manifest.effect).ok_or_else(|| {
        refuse(format!(
            "it is for the effect \"{}\", which this Studio hasn't got",
            manifest.effect
        ))
    })?;
    let face = effect_face::check(manifest, schema)?;
    let catalog = catalog(&face);
    let issues = binding_issues(scene, &catalog, &face);
    if !issues.is_empty() {
        return Err(Refusal {
            package: face.id().into(),
            reasons: issues,
        });
    }
    Ok(Package {
        face,
        scene: scene.clone(),
        catalog,
        folder: folder.to_path_buf(),
        origin,
    })
}

/// What a face's document doesn't match in its mapping: a document control
/// bound to an address the manifest doesn't declare, and a declared control
/// or meter no document control shows.
fn binding_issues(scene: &Scene, catalog: &Catalog, face: &Face) -> Vec<String> {
    let surface = Surface::from_scene(scene.clone());
    let mut issues = Vec::new();
    for control in surface.controls.values() {
        for issue in control.validate(catalog) {
            let issue = issue.to_string();
            if !issues.contains(&issue) && issue != "control is not bound to anything" {
                issues.push(format!("its document: {issue}"));
            }
        }
    }
    let mut shown: Vec<String> = Vec::new();
    for control in surface.controls.values() {
        if let Some(binding) = &control.binding {
            match &binding.source {
                Source::Param { addr } => shown.push(addr.0.clone()),
                Source::Stream { id, .. } => shown.push(id.0.clone()),
                Source::Action { id } => shown.push(id.0.clone()),
                Source::Collection { .. } => {}
            }
        }
        shown.extend(control.extra_params().into_iter().map(|a| a.0.clone()));
    }
    // An address can be shown by a node's expression too (`bind:visible`).
    let text = frame::document::text::print(scene);
    // And by a template (`ControlKind::Repeat`): `eq/b{n}_freq` shows
    // `eq/b1_freq`…`eq/b24_freq`.
    let items: Vec<(u32, u32)> = surface
        .controls
        .values()
        .filter_map(|c| match c.kind {
            ControlKind::Repeat { first, count, .. } => Some((first, count)),
            _ => None,
        })
        .collect();
    let is_shown = |address: &str| shows(address, &shown, &text, &items);
    for view in face.views() {
        if !is_shown(&view.address) {
            issues.push(format!(
                "view {} is in the mapping, and nothing in the document shows it",
                view.address
            ));
        }
    }
    for (key, _) in face.files() {
        if !is_shown(key) {
            issues.push(format!("file {key} is in the mapping, and no button in the document picks it"));
        }
    }
    for c in face.controls() {
        if !is_shown(&c.address) {
            issues.push(format!(
                "control {} is in the mapping, and no control in the document shows it",
                c.address
            ));
        }
    }
    for (address, _) in face.meters() {
        if !is_shown(address) {
            issues.push(format!("meter {address} is in the mapping, and nothing in the document shows it"));
        }
    }
    issues
}

/// Whether `address` is one of `shown`, in the document's `text`, or one
/// of the items (`(first, count)`, a template's `{n}` from `first`) a
/// templated address among them names.
fn shows(address: &str, shown: &[String], text: &str, items: &[(u32, u32)]) -> bool {
    let named = |candidate: &str| shown.iter().any(|s| s == candidate) || text.contains(candidate);
    if named(address) {
        return true;
    }
    items.iter().any(|&(first, count)| {
        (first..first.saturating_add(count)).any(|n| {
            let digits = n.to_string();
            address.match_indices(&digits).any(|(at, _)| {
                // Whole numbers only: item 1 doesn't name `b12`'s 1.
                let before = address[..at].chars().next_back();
                let after = address[at + digits.len()..].chars().next();
                if before.is_some_and(|c| c.is_ascii_digit()) || after.is_some_and(|c| c.is_ascii_digit()) {
                    return false;
                }
                named(&format!("{}{{n}}{}", &address[..at], &address[at + digits.len()..]))
            })
        })
    })
}

/// The catalog a face's document is played against: each control in its
/// own units, each meter its feed.
#[must_use]
pub fn catalog(face: &Face) -> Catalog {
    let mut params: Vec<ParamInfo> = face
        .controls()
        .iter()
        .map(|c| {
            let mut range = if c.log {
                Range::log(c.range.0, c.range.1, unit(&c.unit))
            } else {
                Range::linear(c.range.0, c.range.1, unit(&c.unit))
            };
            if !c.labels.is_empty() {
                range.steps = Some(c.labels.len() as u32);
            }
            let mut info = ParamInfo::new(c.address.clone(), c.label.clone(), range).with_default_real(c.default);
            info.bipolar = c.bipolar;
            if !c.labels.is_empty() {
                info.kind = ParamKind::Choice { options: c.labels.clone() };
            }
            info
        })
        .collect();
    let streams = face
        .meters()
        .map(|(address, feed)| FeedInfo::new(address, feed, feed_kind(feed)))
        .collect();
    // Each view: a param in its own units that the panel fills.
    for view in face.views() {
        let mut info = ParamInfo::new(
            view.address.clone(),
            view.address.clone(),
            Range::linear(view.range.0, view.range.1, Unit::None),
        );
        info.default = 0.0;
        params.push(info);
    }
    // Each file picker: the action its button invokes, and the text param
    // its file's name shows in.
    let mut actions = Vec::new();
    for (key, spec) in face.files() {
        actions.push(ActionInfo {
            id: EntryId::new(key),
            name: spec.label.clone(),
            group: None,
        });
        let mut name = ParamInfo::new(format!("{key}/name"), spec.label.clone(), Range::linear(0.0, 1.0, Unit::None));
        name.kind = ParamKind::Text;
        params.push(name);
    }
    Catalog {
        id: face.id().to_string(),
        version: face.manifest().schema,
        params,
        streams,
        actions,
        ..Catalog::default()
    }
}

/// The Frame feed a schema's feed name is drawn as.
#[must_use]
pub fn feed_kind(feed: &str) -> FeedKind {
    match feed {
        "gain_reduction" => FeedKind::GainReduction,
        "gain_reduction_history" => FeedKind::gr_history(HISTORY),
        "input_history" | "output_history" | "input_mean_history" | "output_mean_history" => FeedKind::History {
            of: frame::feed::proto::ScalarKind::Level,
            len: HISTORY,
        },
        // Cents from the note, over the last seconds.
        "pitch_sung" | "pitch_played" => FeedKind::History {
            of: frame::feed::proto::ScalarKind::Scalar {
                range: Range::linear(-100.0, 100.0, Unit::None),
            },
            len: HISTORY,
        },
        "pitch_note" => FeedKind::Tuner,
        // One of the twelve notes, by its number: off, on, or the one gone to.
        f if f.starts_with("pitch_key_") => FeedKind::Scalar {
            range: Range::linear(0.0, 1.0, Unit::None),
        },
        // A note's number; below any while nobody sings.
        "note_sung" | "note_aimed" => FeedKind::Scalar {
            range: Range::linear(-1.0, 127.0, Unit::None),
        },
        // Cents.
        "pitch_pull" => FeedKind::Scalar {
            range: Range::linear(-1200.0, 1200.0, Unit::None),
        },
        // A decay time, s, at each of a spectrum's frequencies: declared as
        // one, since Frame gives only a spectrum's values a band, and a
        // curve that lets each frequency ring its own time looks them up by
        // it.
        "tail_curve" => match FeedKind::spectrum(SPECTRUM_BINS) {
            FeedKind::Spectrum { bins, f_min, f_max, .. } => FeedKind::Spectrum {
                bins,
                f_min,
                f_max,
                floor_db: 0.0,
            },
            other => other,
        },
        // And one for all.
        "tail_seconds" => FeedKind::Scalar { range: tail_range() },
        "input_loudness" | "output_loudness" | "sidechain" | "auto_threshold" => FeedKind::Level { channels: 1 },
        f if f.starts_with("band_dynamics_") => FeedKind::Scalar {
            range: Range::linear(-36.0, 36.0, Unit::Db),
        },
        f if f.starts_with("band_drive_") || f.starts_with("source_phase_") => FeedKind::Scalar {
            range: Range::linear(0.0, 1.0, Unit::None),
        },
        f if f.starts_with("band_input_") || f.starts_with("band_output_") || f.starts_with("source_input_") => {
            FeedKind::Level { channels: 1 }
        }
        f if ["source_", "slot_", "pad_"].iter().any(|name| f.starts_with(name)) => FeedKind::Scalar {
            range: Range::linear(-1.0, 1.0, Unit::None),
        },
        f if f.starts_with("band_reduction_") => FeedKind::GainReduction,
        // One band's, by its number: a moving gain, a level, a threshold.
        f if f.starts_with("band_gain_") => FeedKind::Scalar {
            range: Range::linear(-36.0, 36.0, Unit::Db),
        },
        f if f.starts_with("band_trigger_") || f.starts_with("band_threshold_") => FeedKind::Level { channels: 1 },
        f if f.starts_with("spectrum") => FeedKind::spectrum(SPECTRUM_BINS),
        _ => FeedKind::Level { channels: 2 },
    }
}

/// A decay time's scale, s; a tail that holds is drawn at its top.
fn tail_range() -> Range {
    Range::log(0.05, 120.0, Unit::Seconds)
}

/// Points in a trace, bins in a spectrum.
pub const HISTORY: u32 = 240;
pub const SPECTRUM_BINS: u16 = 128;

fn unit(text: &str) -> Unit {
    match text {
        "" => Unit::None,
        "dB" => Unit::Db,
        "Hz" => Unit::Hz,
        "ms" => Unit::Milliseconds,
        "s" => Unit::Seconds,
        "%" => Unit::Percent,
        ":1" => Unit::Ratio,
        other => Unit::Custom { suffix: other.into() },
    }
}

/// Every package folder (one with a manifest) under `root`, sorted.
fn package_folders(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(root, DEPTH, &mut found);
    found.sort();
    found
}

fn walk(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if folder.join(manifest::FILE).is_file() {
        found.push(folder.to_path_buf());
        return;
    }
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && !path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
            walk(&path, depth - 1, found);
        }
    }
}

/// Every file's name, time and length under `folders`: what changes when
/// anything in them does.
fn stamp(folders: &[(PathBuf, Origin)]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (folder, _) in folders {
        stamp_into(folder, DEPTH + 2, &mut hasher);
    }
    hasher.finish()
}

fn stamp_into(folder: &Path, depth: usize, hasher: &mut impl Hasher) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        path.hash(hasher);
        if let Ok(meta) = std::fs::metadata(&path) {
            meta.modified().ok().hash(hasher);
            meta.len().hash(hasher);
            if meta.is_dir() && depth > 0 {
                stamp_into(&path, depth - 1, hasher);
            }
        }
    }
}

#[cfg(test)]
mod tests;
