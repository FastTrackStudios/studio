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
//!
//! Reading them all takes seconds, and 150 MB. [`load`] reads, on a thread
//! of its own, the packages of the effects a window asks for
//! ([`Wanted::ask`]), and the rest once something needs them all
//! ([`Wanted::ask_all`]).

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock, Weak};
use std::time::Duration;

pub mod factory;
pub mod fetched;
mod reads;

pub use reads::{Reads, Wanted};

use effect_face::{Face, Manifest, PackageKind, Place, Refusal, Schema, host, manifest, named};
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
    /// The same face drawn for other places.
    pub sizes: Vec<(Place, Arc<Package>)>,
}

impl Package {
    /// The package as it is drawn at `place` (`None` a window on a desk).
    #[must_use]
    pub fn at(self: &Arc<Self>, place: Option<Place>) -> Arc<Package> {
        let own = self.sizes.iter().find(|(p, _)| Some(*p) == place);
        Arc::clone(own.map_or(self, |(_, package)| package))
    }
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
    /// The effects with a package still to be read; `None` before the
    /// folders were looked at.
    waiting: Option<BTreeSet<String>>,
    stamp: u64,
}

/// A package's folder, its manifest read.
struct Found {
    folder: PathBuf,
    /// Which of the library's folders it is in, and whose that is.
    library: usize,
    origin: Origin,
    /// The effects it serves; none when its manifest doesn't say.
    effects: BTreeSet<String>,
    reading: Reading,
}

enum Reading {
    /// Its drawing isn't read yet.
    Manifest(Box<Manifest>),
    Done(Vec<Result<Arc<Package>, Refusal>>),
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
        let mut library = Library::unread(folders, schemas);
        library.read();
        library
    }

    /// [`open`](Self::open), with nothing read yet: for [`load`], which
    /// reads what a window asks for.
    #[must_use]
    pub fn unread(folders: Vec<(PathBuf, Origin)>, schemas: Vec<Schema>) -> Library {
        Library {
            folders,
            schemas,
            packages: Vec::new(),
            factory: BTreeSet::new(),
            refused: Vec::new(),
            waiting: None,
            stamp: 0,
        }
    }

    /// An empty library that is handed what it draws `effects` with, one
    /// by one ([`arrived`](Self::arrived)).
    #[must_use]
    pub fn awaiting(effects: impl IntoIterator<Item = String>) -> Library {
        Library {
            waiting: Some(effects.into_iter().collect()),
            ..Library::unread(Vec::new(), Vec::new())
        }
    }

    /// `effect`'s Pro is here, or won't be.
    pub fn arrived(&mut self, effect: &str, package: Result<Package, Refusal>) {
        if let Some(waiting) = &mut self.waiting {
            waiting.remove(effect);
        }
        match package {
            Ok(package) => {
                self.factory.insert(package.face.id().to_string());
                self.packages.push(Arc::new(package));
            }
            Err(refusal) => {
                tracing::debug!(target: "faces", package = %refusal.package, reasons = ?refusal.reasons, "no face to draw it with");
                self.refused.push(refusal);
            }
        }
    }

    /// Whether every package there is for `effect` was read: before, what
    /// it is drawn with isn't known.
    #[must_use]
    pub fn is_read(&self, effect: &str) -> bool {
        self.waiting.as_ref().is_some_and(|waiting| !waiting.contains(effect))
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

    /// Read every folder now.
    pub fn read(&mut self) {
        self.stamp = stamp(&self.folders);
        let mut found = self.look();
        for one in &mut found {
            one.read(&self.schemas);
        }
        self.gather(&found);
    }

    /// Every package folder, its manifest read: enough to say which
    /// effects it is for.
    fn look(&self) -> Vec<Found> {
        let folders = self.folders.iter().enumerate();
        let packages =
            folders.flat_map(|(library, (folder, origin))| package_folders(folder).into_iter().map(move |p| (p, library, *origin)));
        together(packages.collect(), |(folder, library, origin)| {
            let (effects, reading) = match manifest_of(&folder) {
                Ok(manifest) => {
                    let effects = manifest.serving().iter().map(|one| one.effect.clone()).collect();
                    (effects, Reading::Manifest(Box::new(manifest)))
                }
                Err(refusal) => (BTreeSet::new(), Reading::Done(vec![Err(refusal)])),
            };
            Found {
                folder,
                library,
                origin,
                effects,
                reading,
            }
        })
    }

    /// The packages of `found` read so far.
    fn gather(&mut self, found: &[Found]) {
        let mut by_id: BTreeMap<String, Arc<Package>> = BTreeMap::new();
        let mut refused = Vec::new();
        let mut factory = BTreeSet::new();
        let mut seen: BTreeSet<(usize, String)> = BTreeSet::new();
        for one in found {
            let Reading::Done(read) = &one.reading else { continue };
            for package in read {
                let package = match package {
                    Ok(package) => package,
                    Err(refusal) => {
                        refused.push(refusal.clone());
                        continue;
                    }
                };
                let id = package.face.id().to_string();
                if !seen.insert((one.library, id.clone())) {
                    refused.push(Refusal {
                        reasons: vec![format!(
                            "{} has the id of another package in {}",
                            one.folder.display(),
                            self.folders[one.library].0.display()
                        )],
                        package: id,
                    });
                    continue;
                }
                if one.origin == Origin::Factory {
                    factory.insert(id.clone());
                }
                by_id.insert(id, Arc::clone(package));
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
        self.waiting = Some(waiting(found));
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

    fn log_refused(&self) {
        for refusal in &self.refused {
            tracing::warn!(target: "faces", package = %refusal.package, reasons = ?refusal.reasons, "face package refused");
        }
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

/// The files with `ending` this person has put in `folder` of Studio's data
/// folder: each one's name without it, and its text, by name.
#[must_use]
pub fn own_files(folder: &str, ending: &str) -> Vec<(String, String)> {
    let Some(folder) = dirs::data_dir().map(|data| data.join("studio").join(folder)) else {
        return Vec::new();
    };
    // None there, or none at all: nobody's own.
    let Ok(files) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut own: Vec<(String, String)> = files
        .filter_map(|file| {
            let path = file.ok()?.path();
            let is_one = path.extension().is_some_and(|its| its.eq_ignore_ascii_case(ending));
            let name = path.file_stem()?.to_str()?.to_owned();
            is_one.then(|| std::fs::read_to_string(&path).ok().map(|text| (name, text)))?
        })
        .collect();
    own.sort();
    own
}

/// The environment variable naming the person's faces folder.
pub const ENV_FACES: &str = "STUDIO_FACES";

/// The library as this machine has it: the factory's packages (carried in
/// the app, unpacked into its cache; the source folder in a debug
/// build), then the person's own folder ([`ENV_FACES`], else `Faces` in the
/// data folder), checked against `schemas`. Every refusal is logged.
#[must_use]
pub fn standard(schemas: Vec<Schema>) -> Library {
    let mut library = standard_unread(schemas);
    library.read();
    library.log_refused();
    library
}

/// [`standard`], with nothing read yet: for [`load`].
#[must_use]
pub fn standard_unread(schemas: Vec<Schema>) -> Library {
    let mut folders = Vec::new();
    // The cache folder, else (a full disk, no right to write there) the
    // system's temporary one. Neither: effects show as lists of controls.
    for place in dirs::cache_dir().into_iter().chain([std::env::temp_dir()]) {
        match factory::folder(&place.join("studio")) {
            Ok(folder) => {
                folders.push((folder, Origin::Factory));
                break;
            }
            Err(why) => tracing::warn!(target: "faces", %why, "the factory faces couldn't be unpacked"),
        }
    }
    if let Some(local) = local_folder(std::env::var_os(ENV_FACES).map(PathBuf::from), dirs::data_dir()) {
        folders.push((local, Origin::Local));
    }
    Library::unread(folders, schemas)
}

/// Keep `library` current from a thread of its own, its folders looked at
/// every `every`, until it's dropped. What's returned counts the times it
/// was read again. The disk is read with nothing locked: whoever draws from
/// the library only ever waits for a finished one to be put in its place.
///
/// With no thread to be had (a browser, which has no folders either) it
/// stays as it was read.
pub fn watch(library: &Arc<RwLock<Library>>, every: Duration) -> Arc<Reads> {
    let reads = Arc::new(Reads::default());
    let (shared, counted) = (Arc::downgrade(library), reads.clone());
    let own = library.read().unwrap_or_else(PoisonError::into_inner).clone();
    on_its_thread(move || read_again(own, &shared, every, &counted));
    reads
}

/// Put the library `start` gives in `library`, from a thread of its own.
/// One that is [`Library::unread`] is read there, the effects `wanted`, each
/// put as soon as all of its packages are read. Every time is counted in
/// `reads`; its folders are watched as [`watch`] does.
pub fn load(
    start: impl FnOnce() -> Library + Send + 'static,
    library: &Arc<RwLock<Library>>,
    wanted: &Wanted,
    reads: &Arc<Reads>,
    every: Duration,
) {
    let (shared, wanted, counted) = (Arc::downgrade(library), wanted.clone(), reads.clone());
    on_its_thread(move || {
        let own = start();
        if own.waiting.is_none() {
            Reader::of(own).run(&wanted, every, |now| put(now, &shared, &counted));
        } else if put(&own, &shared, &counted) {
            read_again(own, &shared, every, &counted);
        }
    });
}

/// A library read as it's asked for.
struct Reader {
    library: Library,
    found: Vec<Found>,
}

impl Reader {
    /// `library`, which packages there are known and none of them read.
    fn of(mut library: Library) -> Reader {
        library.stamp = stamp(&library.folders);
        let found = library.look();
        library.gather(&found);
        Reader { library, found }
    }

    /// Read what's `wanted` as it's asked for, and again what was read when
    /// a file changes, each time shown to `put`, until that says no more.
    fn run(mut self, wanted: &Wanted, every: Duration, mut put: impl FnMut(&Library) -> bool) {
        let mut going = put(&self.library);
        while going {
            going = if let Some(effect) = wanted.next_of(self.library.waiting.iter().flatten()) {
                self.read(|one| one.effects.contains(&effect));
                put(&self.library)
            } else if stamp(&self.library.folders) != self.library.stamp {
                self.read_again();
                put(&self.library)
            } else {
                wanted.wait(every);
                wanted.is_shared()
            };
        }
    }

    /// Read those of the packages `which` says, a few at once.
    fn read(&mut self, which: impl Fn(&Found) -> bool) {
        let unsaid = self.library.refused.len();
        let its: Vec<&mut Found> = self.found.iter_mut().filter(|one| which(one)).collect();
        together(its, |one| one.read(&self.library.schemas));
        self.library.gather(&self.found);
        if self.library.refused.len() > unsaid {
            self.library.log_refused();
        }
    }

    /// The folders looked at again, and read again what was read.
    fn read_again(&mut self) {
        self.library.stamp = stamp(&self.library.folders);
        let waiting = self.library.waiting.take().unwrap_or_default();
        self.found = self.library.look();
        self.library.refused.clear();
        self.read(|one| !one.effects.is_subset(&waiting));
    }
}

fn on_its_thread(work: impl FnOnce() + Send + 'static) {
    if let Err(why) = std::thread::Builder::new().name("faces".into()).spawn(work) {
        tracing::debug!(target: "faces", %why, "the faces' folders aren't watched");
    }
}

/// `own` read again each time its folders change, and put in `shared`,
/// until that's dropped.
fn read_again(mut own: Library, shared: &Weak<RwLock<Library>>, every: Duration, reads: &Reads) {
    loop {
        std::thread::sleep(every);
        if shared.strong_count() == 0 {
            return;
        }
        if !own.reload_if_changed() {
            continue;
        }
        own.log_refused();
        if !put(&own, shared, reads) {
            return;
        }
    }
}

/// `own` in `shared`'s place. False: nobody has it any more.
fn put(own: &Library, shared: &Weak<RwLock<Library>>, reads: &Reads) -> bool {
    let Some(library) = shared.upgrade() else { return false };
    *library.write().unwrap_or_else(PoisonError::into_inner) = own.clone();
    reads.add();
    true
}

/// The effects with a package in `found` that isn't read yet.
fn waiting(found: &[Found]) -> BTreeSet<String> {
    let unread = found.iter().filter(|one| matches!(one.reading, Reading::Manifest(_)));
    unread.flat_map(|one| one.effects.iter().cloned()).collect()
}

/// The most packages read at once.
const AT_ONCE: usize = 4;

/// `work` done on each of `items`, a few at once, the answers in order.
fn together<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    // A browser has no threads.
    if cfg!(target_arch = "wasm32") || items.len() < 2 {
        return items.into_iter().map(work).collect();
    }
    let count = items.len();
    let queue = std::sync::Mutex::new(items.into_iter().enumerate());
    let next = || queue.lock().unwrap_or_else(PoisonError::into_inner).next();
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let run = || std::iter::from_fn(next).map(|(at, item)| (at, work(item))).collect::<Vec<_>>();
        let helpers: Vec<_> = (1..count.min(AT_ONCE)).map(|_| scope.spawn(run)).collect();
        let mut done = run();
        for helper in helpers {
            done.extend(helper.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        }
        done
    });
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, answer)| answer).collect()
}

/// One package's folder read and checked: a package for each effect it
/// serves (its own, then each of its manifest's `also`), each checked
/// against that effect. Its drawing is read once.
///
/// Each one that fails is its refusal: every reason, a panic while reading
/// it included.
pub fn read_package(folder: &Path, origin: Origin, schemas: &[Schema]) -> Vec<Result<Package, Refusal>> {
    match manifest_of(folder) {
        Ok(manifest) => drawn(&manifest, folder, origin, schemas),
        Err(refusal) => vec![Err(refusal)],
    }
}

impl Found {
    /// Read its drawing, unless it was.
    fn read(&mut self, schemas: &[Schema]) {
        if let Reading::Manifest(manifest) = &self.reading {
            let packages = drawn(manifest, &self.folder, self.origin, schemas);
            self.reading = Reading::Done(packages.into_iter().map(|one| one.map(Arc::new)).collect());
        }
    }
}

/// What a folder's package is called before its manifest says.
fn folder_name(folder: &Path) -> String {
    folder
        .file_name()
        .map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// `work`, or `folder`'s refusal where it panics.
fn guarded<T>(folder: &Path, work: impl FnOnce() -> T) -> Result<T, Refusal> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|_| Refusal {
        package: folder_name(folder),
        reasons: vec!["reading it failed unexpectedly (a panic); it was skipped".into()],
    })
}

fn manifest_of(folder: &Path) -> Result<Manifest, Refusal> {
    let read = || {
        let refuse = |why: String| Refusal {
            package: folder_name(folder),
            reasons: vec![format!("{}: {why}", manifest::FILE)],
        };
        let text = std::fs::read_to_string(folder.join(manifest::FILE)).map_err(|e| refuse(e.to_string()))?;
        effect_face::read(&text).map_err(|why| refuse(why.to_string()))
    };
    guarded(folder, read)?
}

/// The package `manifest` describes, its drawings read, as each effect it
/// serves has it.
fn drawn(manifest: &Manifest, folder: &Path, origin: Origin, schemas: &[Schema]) -> Vec<Result<Package, Refusal>> {
    let scene_of = |document: &str| {
        frame::document::io::load_surface(folder.join(document)).map_err(|e| Refusal {
            package: manifest.id.clone(),
            reasons: vec![format!("its document: {e}")],
        })
    };
    let read = || {
        let scene = scene_of(&manifest.document)?;
        let sizes = manifest.sizes.iter().map(|sized| Ok((sized, scene_of(&sized.document)?)));
        let sizes: Vec<_> = sizes.collect::<Result<_, Refusal>>()?;
        let serving = manifest.serving();
        Ok(serving
            .iter()
            .map(|one| checked(one, (&scene, &sizes), folder, origin, schemas))
            .collect())
    };
    guarded(folder, read).flatten().unwrap_or_else(|refusal| vec![Err(refusal)])
}

/// `manifest` (the package as one effect has it) checked against that
/// effect, over its drawing `scene` and those for other places.
fn checked(
    manifest: &Manifest,
    (scene, sizes): (&Scene, &[(&effect_face::Drawing, Scene)]),
    folder: &Path,
    origin: Origin,
    schemas: &[Schema],
) -> Result<Package, Refusal> {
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
    let mut issues = binding_issues(scene, &catalog, &face);
    for (sized, scene) in sizes {
        // One for a place may leave controls out; what it has is bound right.
        issues.extend(unbound(&Surface::from_scene(scene.clone()), &catalog, &sized.document));
    }
    if !issues.is_empty() {
        return Err(Refusal {
            package: face.id().into(),
            reasons: issues,
        });
    }
    let package = |face: Face, scene: &Scene, sizes| Package {
        face,
        scene: scene.clone(),
        catalog: catalog.clone(),
        folder: folder.to_path_buf(),
        origin,
        sizes,
    };
    let sizes = (sizes.iter())
        .filter_map(|(sized, scene)| {
            let face = face.sized(effect_face::dimensions(&sized.size)?);
            Some((sized.place, Arc::new(package(face, scene, Vec::new()))))
        })
        .collect();
    Ok(package(face, scene, sizes))
}

/// What is wrong with the bindings of a face's drawing `named`.
fn unbound(surface: &Surface, catalog: &Catalog, named: &str) -> Vec<String> {
    let mut issues = Vec::new();
    for control in surface.controls.values() {
        for issue in control.validate(catalog) {
            let issue = issue.to_string();
            if issue != "control is not bound to anything" {
                let issue = format!("{named}: {issue}");
                if !issues.contains(&issue) {
                    issues.push(issue);
                }
            }
        }
    }
    issues
}

/// What a face's document doesn't match in its mapping: a document control
/// bound to an address the manifest doesn't declare, and a declared control
/// or meter no document control shows.
fn binding_issues(scene: &Scene, catalog: &Catalog, face: &Face) -> Vec<String> {
    let surface = Surface::from_scene(scene.clone());
    let mut issues = unbound(&surface, catalog, "its document");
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
    // A level shown over 0 dB, which the panel tells its number.
    for (address, _) in face.meters() {
        params.push(ParamInfo::new(
            host::over(address),
            "Over 0 dB",
            Range::linear(0.0, 1.0, Unit::None),
        ));
    }
    // Each view: a param in its own units that the panel fills.
    for view in face.views() {
        let mut info = ParamInfo::new(
            view.address.clone(),
            view.address.clone(),
            Range::linear(view.range.0, view.range.1, Unit::None),
        );
        info.default = info.range.to_normalized(face.view_default(view));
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
    // What its header has of the window it's in.
    for ask in host::Ask::ALL {
        actions.push(ActionInfo {
            id: EntryId::new(ask.address()),
            name: ask.name().into(),
            group: None,
        });
    }
    for (address, name) in [
        (host::TRACK, "Track"),
        (host::PRESET, "Preset"),
        (host::HAS_BEFORE, "Has a previous effect"),
        (host::HAS_AFTER, "Has a next effect"),
        (host::HERE, "In a window"),
        (host::ON_B, "Setting B"),
        (host::LESS_MOTION, "Less motion"),
        (host::MISSING, "Not installed"),
    ] {
        let mut info = ParamInfo::new(address, name, Range::linear(0.0, 1.0, Unit::None));
        if [host::TRACK, host::PRESET].contains(&address) {
            info.kind = ParamKind::Text;
        }
        params.push(info);
    }
    if face.manifest().effect == "eq" {
        params.extend(names());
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

/// An equaliser's names ([`named`]): its instrument's regions, its bands'.
fn names() -> Vec<ParamInfo> {
    const BANDS: usize = 24;
    let is = || Range::linear(0.0, 1.0, Unit::None);
    let stepped = |last: usize| Range {
        steps: Some(last as u32 + 1),
        ..Range::linear(0.0, last as f64, Unit::None)
    };
    let text = |address: String, name: &str| ParamInfo {
        kind: ParamKind::Text,
        ..ParamInfo::new(address, name, is())
    };
    let mut out = vec![
        text(named::INSTRUMENT.into(), "Instrument"),
        ParamInfo::new(named::CHOSEN, "Instrument", stepped(named::PROFILES)),
        ParamInfo::new(named::PROFILE_COUNT, "Instruments", stepped(named::PROFILES)),
        ParamInfo::new(named::SHOWN, "Regions", is()),
    ];
    out.extend((1..=named::PROFILES).map(|n| text(named::profile(&n.to_string()), "Instrument")));
    out.extend((1..=BANDS).map(|n| text(named::band(&n.to_string()), "Band's name")));
    for n in 1..=named::REGIONS {
        out.extend(named::Of::ALL.map(|of| {
            let address = named::region(&n.to_string(), of);
            let hz = || Range::log(10.0, 24_000.0, Unit::Hz);
            match of {
                named::Of::Name => text(address, "Region"),
                named::Of::There | named::Of::Used => ParamInfo::new(address, "Region", is()),
                named::Of::Low | named::Of::High | named::Of::Middle => ParamInfo::new(address, "Region", hz()),
                named::Of::Usual => ParamInfo::new(address, "Region", stepped(named::USUAL_CUT as usize)),
                named::Of::Amount => {
                    let mut info = ParamInfo::new(address, "Region", Range::linear(-30.0, 30.0, Unit::Db)).with_default_real(0.0);
                    info.bipolar = true;
                    info
                }
            }
        }));
    }
    out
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
        // The same, finer: across a whole window, and with the song's beats.
        "input_trace" | "output_trace" => FeedKind::History {
            of: frame::feed::proto::ScalarKind::Level,
            len: TRACE,
        },
        "gain_reduction_trace" => FeedKind::gr_history(TRACE),
        "beat_trace" => FeedKind::History {
            of: frame::feed::proto::ScalarKind::Scalar {
                range: Range::linear(0.0, 2.0, Unit::None),
            },
            len: TRACE,
        },
        // A handful of places and heights in a picture, or the last seconds
        // of one.
        f if f.starts_with("motion_") => FeedKind::History {
            of: frame::feed::proto::ScalarKind::Scalar {
                range: Range::linear(-1.0, 1.0, Unit::None),
            },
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
        "tail_curve" | "tail_plain" => match FeedKind::spectrum(SPECTRUM_BINS) {
            FeedKind::Spectrum { bins, f_min, f_max, .. } => FeedKind::Spectrum {
                bins,
                f_min,
                f_max,
                floor_db: 0.0,
            },
            other => other,
        },
        // A filter's gain at each of a spectrum's frequencies.
        "loop_left" | "loop_right" => FeedKind::spectrum(SPECTRUM_BINS),
        // Rows of `delay::live`, taken whole.
        "repeats" => FeedKind::History {
            of: frame::feed::proto::ScalarKind::Scalar {
                range: Range::linear(-120.0, 24_000.0, Unit::None),
            },
            len: (delay::live::REPEATS * delay::live::ROW) as u32,
        },
        // Rows of `reverb::live`, taken whole.
        reverb::live::PAST => FeedKind::History {
            of: frame::feed::proto::ScalarKind::Scalar {
                range: Range::linear(0.0, 1.0, Unit::None),
            },
            len: (reverb::live::RIDGES * reverb::live::POINTS) as u32,
        },
        // The shortest and the longest its decay can be.
        "tail_span" => FeedKind::Scalar { range: tail_range() },
        // And one for all.
        "tail_seconds" => FeedKind::Scalar { range: tail_range() },
        "input_loudness" | "output_loudness" | "sidechain" | "auto_threshold" => FeedKind::Level { channels: 1 },
        f if f.starts_with("band_dynamics_") => FeedKind::Scalar {
            range: Range::linear(-36.0, 36.0, Unit::Db),
        },
        // How a saturator bends the sound (`saturation-engine`'s `Shape`):
        // the curve evenly from one end to the other, how far the sound goes
        // along it, and the harmonics that makes.
        f if ["transfer", "reach", "harmonics"].iter().any(|name| f.starts_with(name)) => FeedKind::History {
            of: frame::feed::proto::ScalarKind::Scalar {
                range: Range::linear(-1.0, 1.0, Unit::None),
            },
            len: match f.as_bytes()[0] {
                b't' => 65,
                b'r' => 3,
                _ => 7,
            },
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

/// How many points a trace across a whole window has.
pub const TRACE: u32 = 480;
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
