//! The preset library in folders: `signal`'s [`PresetLibrary`] over plain
//! files, as songs and setlists are kept (on any file system; the folders
//! come from `studio-config`, read in one place by the app).
//!
//! - **The user's presets**: one file each, under `<presets>/Blocks`,
//!   `Modules`, `Layers` and `Chains`, named after the preset; written,
//!   renamed and deleted here.
//! - **The factory's**: the same files in a folder shipped with the app,
//!   read and never written (a rename or delete is refused; save a copy).
//! - **A file** is readable Styx with its id inside, the preset's block,
//!   module, layer or chain written as a session writes a chain
//!   (`session_text::value_text`), so a preset and a session read alike:
//!
//!   ```text
//!   version 1
//!   id "mine.eq"
//!   name "Bright"
//!   level block
//!   block {id "tone.eq", kind {signal "eq"}, …}
//!   ```
//!
//! - **Old Studio's** block and module presets (`signal-model`'s `Preset`
//!   and `ModulePreset`, as JSON) read where they lie, turned into these by
//!   `signal_model::to_signal`; a snapshot is a preset of its own. Old
//!   Studio kept them in its signal storage database (SeaORM, SQLite); a
//!   file exported from it reads here, the database itself doesn't.
//!   Its keys rig's layer and engine presets and the rigs' presets were of
//!   fixed instruments that aren't carried, so they have nothing to become.
//!
//! A file that doesn't read is left alone and named in [`PresetFiles::unread`].
//! Without a folder ([`PresetFiles::in_memory`]) the user's presets are
//! kept in memory: what the engine starts with until the app opens its library.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use signal::{BlockPreset, Chain, ChainPreset, LayerPreset, ModulePreset, PresetAction, PresetId, PresetLibrary, Presets, SignalError};
use styx_tree::{Payload, Value};

/// The format this build writes and reads.
pub const VERSION: &str = "1";

/// Each level's folder.
const FOLDERS: [(&str, &str); 4] = [("block", "Blocks"), ("module", "Modules"), ("layer", "Layers"), ("chain", "Chains")];

#[derive(Default)]
struct Kept {
    factory: Presets,
    user: Presets,
    /// Each user's preset's file.
    files: BTreeMap<PresetId, PathBuf>,
    unread: Vec<String>,
}

/// The library.
pub struct PresetFiles {
    user: Option<PathBuf>,
    kept: Mutex<Kept>,
}

fn files_error(why: impl std::fmt::Display) -> SignalError {
    SignalError::PresetFiles { why: why.to_string() }
}

/// A name as a file name: what no file system takes made `-`.
fn file_stem(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    if stem.is_empty() { "Untitled".into() } else { stem }
}

/// One preset's file text.
fn text_of(level: &str, id: &PresetId, name: &str, body: &[(&str, String)]) -> String {
    let mut text = format!(
        "version {VERSION}\nid {}\nname {}\nlevel {level}\n",
        session_text::value_text(&id.0),
        session_text::value_text(&name.to_string())
    );
    for (key, value) in body {
        text.push_str(&format!("{key} {value}\n"));
    }
    text
}

/// A preset of any level, as one value.
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
enum One {
    Block(BlockPreset),
    Module(ModulePreset),
    Layer(LayerPreset),
    Chain(ChainPreset),
}

impl One {
    fn text(&self) -> String {
        match self {
            One::Block(p) => text_of("block", &p.id, &p.name, &[("block", session_text::value_text(&p.block))]),
            One::Module(p) => text_of(
                "module",
                &p.id,
                &p.name,
                &[
                    ("module", session_text::value_text(&p.module)),
                    ("blocks", session_text::value_text(&p.blocks)),
                ],
            ),
            One::Layer(p) => text_of("layer", &p.id, &p.name, &[("layer", session_text::value_text(&p.layer))]),
            One::Chain(p) => text_of("chain", &p.id, &p.name, &[("chain", session_text::value_text(&p.chain))]),
        }
    }

    fn level_and_name(&self) -> (&'static str, &str) {
        match self {
            One::Block(p) => ("block", &p.name),
            One::Module(p) => ("module", &p.name),
            One::Layer(p) => ("layer", &p.name),
            One::Chain(p) => ("chain", &p.name),
        }
    }

    fn into(self, presets: &mut Presets) {
        match self {
            One::Block(p) => presets.blocks.push(p),
            One::Module(p) => presets.modules.push(p),
            One::Layer(p) => presets.layers.push(p),
            One::Chain(p) => presets.chains.push(p),
        }
    }

    /// The one with `id` in `presets`.
    fn find(presets: &Presets, id: &PresetId) -> Option<One> {
        presets
            .blocks
            .iter()
            .find(|p| p.id == *id)
            .map(|p| One::Block(p.clone()))
            .or_else(|| presets.modules.iter().find(|p| p.id == *id).map(|p| One::Module(p.clone())))
            .or_else(|| presets.layers.iter().find(|p| p.id == *id).map(|p| One::Layer(p.clone())))
            .or_else(|| presets.chains.iter().find(|p| p.id == *id).map(|p| One::Chain(p.clone())))
    }
}

/// A preset file's text read.
fn read_text(text: &str) -> Result<One, String> {
    let root = styx_tree::parse(text).map_err(|why| format!("it isn't Styx: {why}"))?;
    let Some(Payload::Object(object)) = &root.payload else {
        return Err("expected fields".into());
    };
    let mut fields: BTreeMap<String, &Value> = BTreeMap::new();
    for entry in &object.entries {
        let Some(Payload::Scalar(key)) = &entry.key.payload else {
            return Err("a field without a name".into());
        };
        fields.insert(key.text.clone(), &entry.value);
    }
    let field = |name: &str| fields.get(name).copied().ok_or_else(|| format!("`{name}` is missing"));
    let word = |name: &str| -> Result<String, String> {
        match &field(name)?.payload {
            Some(Payload::Scalar(scalar)) => Ok(scalar.text.clone()),
            _ => Err(format!("`{name}` isn't a word")),
        }
    };
    let version = word("version")?;
    if version != VERSION {
        return Err(format!("it's version {version}; this build reads version {VERSION}"));
    }
    let id = PresetId(session_text::value_of::<String>(field("id")?)?);
    let name: String = session_text::value_of(field("name")?)?;
    let one = match word("level")?.as_str() {
        "block" => One::Block(BlockPreset {
            id,
            name,
            block: session_text::value_of(field("block")?)?,
        }),
        "module" => One::Module(ModulePreset {
            id,
            name,
            module: session_text::value_of(field("module")?)?,
            blocks: session_text::value_of(field("blocks")?)?,
        }),
        "layer" => One::Layer(LayerPreset {
            id,
            name,
            layer: session_text::value_of(field("layer")?)?,
        }),
        "chain" => One::Chain(ChainPreset {
            id,
            name,
            chain: session_text::value_of(field("chain")?)?,
        }),
        other => return Err(format!("there's no level called `{other}` (block, module, layer, chain)")),
    };
    Ok(one)
}

/// Every file under `folder`, sorted (a folder that isn't there: none).
fn files_under(folder: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// Every preset in `folder`: its files, and old Studio's presets (JSON)
/// turned into these. What doesn't read is said in `unread`.
fn read_folder(folder: &Path, unread: &mut Vec<String>) -> (Presets, BTreeMap<PresetId, PathBuf>) {
    let mut presets = Presets::default();
    let mut files = BTreeMap::new();
    let mut old_blocks: Vec<signal_model::Preset> = Vec::new();
    let mut old_modules: Vec<(PathBuf, signal_model::ModulePreset)> = Vec::new();
    let mut add = |one: One, path: &Path, presets: &mut Presets, unread: &mut Vec<String>| {
        let id = match &one {
            One::Block(p) => p.id.clone(),
            One::Module(p) => p.id.clone(),
            One::Layer(p) => p.id.clone(),
            One::Chain(p) => p.id.clone(),
        };
        if presets.level(&id).is_some() {
            unread.push(format!("{}: preset {} is there twice", path.display(), id.0));
            return;
        }
        files.insert(id, path.to_path_buf());
        one.into(presets);
    };
    for path in files_under(folder) {
        let shown = path.display().to_string();
        let Ok(text) = fs::read_to_string(&path) else {
            unread.push(format!("{shown}: it can't be read"));
            continue;
        };
        match path.extension().and_then(|e| e.to_str()) {
            Some("styx") => match read_text(&text) {
                Ok(one) => add(one, &path, &mut presets, unread),
                Err(why) => unread.push(format!("{shown}: {why}")),
            },
            Some("json") => {
                if let Ok(old) = serde_json::from_str::<signal_model::Preset>(&text) {
                    old_blocks.push(old.clone());
                    match signal_model::to_signal::block_presets(&old) {
                        Ok(converted) => converted.into_iter().for_each(|p| add(One::Block(p), &path, &mut presets, unread)),
                        Err(why) => unread.push(format!("{shown}: {why}")),
                    }
                } else if let Ok(old) = serde_json::from_str::<signal_model::ModulePreset>(&text) {
                    old_modules.push((path.clone(), old));
                } else {
                    unread.push(format!("{shown}: not a preset this build reads"));
                }
            }
            _ => {}
        }
    }
    for (path, old) in old_modules {
        match signal_model::to_signal::module_presets(&old, &old_blocks) {
            Ok(converted) => converted.into_iter().for_each(|p| add(One::Module(p), &path, &mut presets, unread)),
            Err(why) => unread.push(format!("{}: {why}", path.display())),
        }
    }
    (presets, files)
}

impl PresetFiles {
    /// The library in `user` (the user's presets) beside `factory` (the
    /// app's, read only); either may be absent.
    #[must_use]
    pub fn open(user: Option<&Path>, factory: Option<&Path>) -> PresetFiles {
        let mut unread = Vec::new();
        let (factory, _) = factory.map_or_else(|| (Presets::default(), BTreeMap::new()), |folder| read_folder(folder, &mut unread));
        let (mut user_presets, mut files) =
            user.map_or_else(|| (Presets::default(), BTreeMap::new()), |folder| read_folder(folder, &mut unread));
        // A user's preset with a factory preset's id is the factory's.
        user_presets = user_presets.without(&factory);
        files.retain(|id, _| factory.level(id).is_none());
        PresetFiles {
            user: user.map(Path::to_path_buf),
            kept: Mutex::new(Kept {
                factory,
                user: user_presets,
                files,
                unread,
            }),
        }
    }

    /// A library with no folders: the user's presets kept in memory.
    #[must_use]
    pub fn in_memory() -> PresetFiles {
        PresetFiles::open(None, None)
    }

    /// The files that didn't read, each with why.
    pub fn unread(&self) -> Vec<String> {
        self.kept().unread.clone()
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where a new file for `one` goes: its level's folder, its name, a
    /// number after it when that's taken.
    fn new_path(&self, user: &Path, one: &One, taken: &BTreeMap<PresetId, PathBuf>) -> PathBuf {
        let (level, name) = one.level_and_name();
        let folder = user.join(FOLDERS.iter().find(|(l, _)| *l == level).map_or("Presets", |(_, f)| *f));
        let stem = file_stem(name);
        (1..)
            .map(|n| {
                folder.join(if n == 1 {
                    format!("{stem}.styx")
                } else {
                    format!("{stem} {n}.styx")
                })
            })
            .find(|path| !path.exists() && !taken.values().any(|p| p == path))
            .expect("a free name")
    }

    /// The presets that are still in old Studio's files (JSON, one of them
    /// several presets) given files of their own in `folder`, and those files
    /// kept beside as `<name>.json.old`: one preset is then changed or
    /// deleted without the others.
    fn out_of_old_files(&self, folder: &Path, kept: &mut Kept) -> Result<(), SignalError> {
        let is_old = |path: &Path| path.extension().is_some_and(|extension| extension == "json");
        let old: Vec<(PresetId, PathBuf)> = kept
            .files
            .iter()
            .filter(|(_, path)| is_old(path))
            .map(|(id, path)| (id.clone(), path.clone()))
            .collect();
        // Theirs only once the old files are out of the way: until then those are read.
        let mut files = kept.files.clone();
        for (id, _) in &old {
            if let Some(one) = One::find(&kept.user, id) {
                let path = self.new_path(folder, &one, &files);
                Self::write(&path, &one)?;
                files.insert(id.clone(), path);
            }
        }
        for path in old.into_iter().map(|(_, path)| path).collect::<BTreeSet<_>>() {
            let aside = (1..)
                .map(|n| path.with_extension(if n == 1 { "json.old".to_owned() } else { format!("json.{n}.old") }))
                .find(|aside| !aside.exists())
                .expect("a free name");
            fs::rename(&path, &aside).map_err(|why| files_error(format!("{}: {why}", path.display())))?;
        }
        kept.files = files;
        Ok(())
    }

    /// Write `one` to `path`, whole or not at all.
    fn write(path: &Path, one: &One) -> Result<(), SignalError> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|why| files_error(format!("{}: {why}", dir.display())))?;
        }
        let part = path.with_extension("styx.part");
        fs::write(&part, one.text()).map_err(|why| files_error(format!("{}: {why}", part.display())))?;
        fs::rename(&part, path).map_err(|why| files_error(format!("{}: {why}", path.display())))
    }
}

impl PresetLibrary for PresetFiles {
    fn presets(&self) -> Presets {
        let kept = self.kept();
        kept.factory.with(&kept.user)
    }

    fn apply(&self, chain: Chain, action: PresetAction) -> Result<Chain, SignalError> {
        let mut kept = self.kept();
        action.check_factory(&kept.factory)?;
        let (all, chain) = kept.factory.with(&kept.user).apply(&chain, &action)?;
        let user = all.without(&kept.factory);
        if let Some(folder) = self.user.clone() {
            if let PresetAction::RenamePreset { id, .. } | PresetAction::DeletePreset { id } = &action
                && kept
                    .files
                    .get(id)
                    .is_some_and(|path| path.extension().is_some_and(|extension| extension == "json"))
            {
                self.out_of_old_files(&folder, &mut kept)?;
            }
            match &action {
                PresetAction::SaveBlockPreset { id, .. }
                | PresetAction::SaveModulePreset { id, .. }
                | PresetAction::SaveLayerPreset { id, .. }
                | PresetAction::SaveChainPreset { id, .. } => {
                    let one = One::find(&user, id).expect("just saved");
                    let path = self.new_path(&folder, &one, &kept.files);
                    Self::write(&path, &one)?;
                    kept.files.insert(id.clone(), path);
                }
                PresetAction::RenamePreset { id, .. } => {
                    let one = One::find(&user, id).expect("just renamed");
                    let old = kept.files.get(id).cloned();
                    let path = self.new_path(&folder, &one, &kept.files);
                    Self::write(&path, &one)?;
                    if let Some(old) = old {
                        let _ = fs::remove_file(old);
                    }
                    kept.files.insert(id.clone(), path);
                }
                PresetAction::DeletePreset { id } => {
                    if let Some(old) = kept.files.remove(id) {
                        fs::remove_file(&old).map_err(|why| files_error(format!("{}: {why}", old.display())))?;
                    }
                }
                PresetAction::LoadBlockPreset { .. }
                | PresetAction::LoadModulePreset { .. }
                | PresetAction::LoadLayerPreset { .. }
                | PresetAction::LoadChainPreset { .. } => {}
            }
        }
        kept.user = user;
        Ok(chain)
    }

    fn is_factory(&self, id: PresetId) -> bool {
        self.kept().factory.level(&id).is_some()
    }
}

/// Write `presets` to `folder` as a library's files: how a factory set is
/// made (and a test's).
///
/// # Errors
///
/// A file that couldn't be written.
pub fn write_all(folder: &Path, presets: &Presets) -> Result<(), SignalError> {
    let library = PresetFiles::open(Some(folder), None);
    let mut taken = library.kept().files.clone();
    let all = presets
        .blocks
        .iter()
        .cloned()
        .map(One::Block)
        .chain(presets.modules.iter().cloned().map(One::Module))
        .chain(presets.layers.iter().cloned().map(One::Layer))
        .chain(presets.chains.iter().cloned().map(One::Chain));
    for (n, one) in all.enumerate() {
        let path = library.new_path(folder, &one, &taken);
        PresetFiles::write(&path, &one)?;
        taken.insert(PresetId(format!("written {n}")), path);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
