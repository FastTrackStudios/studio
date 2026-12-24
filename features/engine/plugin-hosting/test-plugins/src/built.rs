//! What the tests need built that isn't theirs: another package's program,
//! a plug-in's library. Cargo is asked for each at most once per process,
//! and not at all when what's there is newer than what it's made from, or
//! when [`GIVEN`] says where it is: twenty tests each asking cargo queued on
//! its lock of the target folder, behind any build in the same checkout.

use std::{
    collections::BTreeSet,
    env::consts::{DLL_PREFIX, DLL_SUFFIX, EXE_SUFFIX},
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

/// The environment variable naming a folder laid out as cargo's
/// `target/<profile>`, whose programs and plug-ins are used as they are.
pub const GIVEN: &str = "FTS_TEST_BUILT";

/// One thing cargo makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Made<'a> {
    Program(&'a str),
    /// An example built as a `cdylib`.
    Example(&'a str),
    /// A package's library built as a `cdylib`.
    Library(&'a str),
}

impl Made<'_> {
    fn name(self) -> String {
        match self {
            Made::Program(name) | Made::Example(name) | Made::Library(name) => name.to_owned(),
        }
    }

    /// Where it is in `target/<profile>`.
    pub(crate) fn file(self) -> PathBuf {
        match self {
            Made::Program(name) => format!("{name}{EXE_SUFFIX}").into(),
            Made::Example(name) => Path::new("examples").join(format!("{DLL_PREFIX}{name}{DLL_SUFFIX}")),
            Made::Library(name) => format!("{DLL_PREFIX}{name}{DLL_SUFFIX}").into(),
        }
    }

    /// Cargo's list of what it was made from, beside it.
    fn sources(self) -> PathBuf {
        let listed = match self {
            Made::Program(name) => format!("{name}.d"),
            Made::Example(name) | Made::Library(name) => format!("{DLL_PREFIX}{name}.d"),
        };
        self.file().with_file_name(listed)
    }
}

/// Where each of `made` is, `cargo build <arguments>` making them if need be.
pub(crate) fn find(made: &[Made<'_>], arguments: &[&str]) -> Result<Vec<PathBuf>, String> {
    if let Some(given) = std::env::var_os(GIVEN) {
        return given_in(Path::new(&given), made);
    }
    let folder = profile_folder();
    if let Some(folder) = &folder
        && let Some(there) = current(folder, made)
    {
        return Ok(there);
    }
    let asked = SystemTime::now();
    let built = cargo_build(arguments)?;
    let found: Vec<PathBuf> = made
        .iter()
        .map(|one| {
            let name = one.name();
            let program = matches!(one, Made::Program(_));
            let found = built.iter().find(|artifact| artifact.name == name && artifact.program == program);
            found
                .map(|artifact| artifact.path.clone())
                .ok_or_else(|| format!("cargo made no {name}"))
        })
        .collect::<Result<_, _>>()?;
    if let Some(folder) = &folder {
        for one in made {
            // Unwritten, the next process asks cargo again: only slower.
            let _ = mark(folder, *one, asked);
        }
    }
    Ok(found)
}

/// Each of `made` in `folder`, as they are.
pub(crate) fn given_in(folder: &Path, made: &[Made<'_>]) -> Result<Vec<PathBuf>, String> {
    made.iter()
        .map(|one| {
            let file = folder.join(one.file());
            file.is_file()
                .then_some(file)
                .ok_or_else(|| format!("{GIVEN} is {}, with no {}", folder.display(), one.file().display()))
        })
        .collect()
}

/// `target/<profile>`, from where this test program is (in its `deps`, or
/// its `examples`).
fn profile_folder() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let folder = program.parent()?;
    let within = folder.file_name().is_some_and(|name| name == "deps" || name == "examples");
    within.then(|| folder.parent().map(Path::to_path_buf))?
}

/// Each of `made` in `folder`, when none is older than what it's made from.
pub(crate) fn current(folder: &Path, made: &[Made<'_>]) -> Option<Vec<PathBuf>> {
    made.iter()
        .map(|one| {
            let file = folder.join(one.file());
            let built = modified(&file)?;
            // Cargo leaves a file alone that is current, however new its
            // sources' dates: when it last said so counts too.
            let as_of = modified(&stamp(folder, *one)).map_or(built, |said| said.max(built));
            let sources = std::fs::read_to_string(folder.join(one.sources())).ok()?;
            let mut from = made_from(&sources);
            let manifests: BTreeSet<PathBuf> = from.iter().filter_map(|source| manifest(source)).collect();
            from.extend(manifests);
            from.extend(workspace());
            let current = !from.is_empty() && from.iter().all(|source| modified(source).is_some_and(|changed| changed <= as_of));
            current.then_some(file)
        })
        .collect()
}

/// The files a dep-info file (`made: from from …`) says its file is made
/// from; a space in a name is written `\ `.
pub(crate) fn made_from(dep_info: &str) -> Vec<PathBuf> {
    let Some((_, from)) = dep_info.lines().next().and_then(|line| line.split_once(": ")) else {
        return Vec::new();
    };
    let kept = from.replace("\\ ", "\0");
    kept.split_whitespace().map(|path| PathBuf::from(path.replace('\0', " "))).collect()
}

/// The manifest of the package `source` is in.
fn manifest(source: &Path) -> Option<PathBuf> {
    source
        .ancestors()
        .skip(1)
        .map(|folder| folder.join("Cargo.toml"))
        .find(|manifest| manifest.is_file())
}

/// What every package here is built with.
fn workspace() -> [PathBuf; 2] {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    [root.join("Cargo.toml"), root.join("Cargo.lock")]
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

/// Dated when cargo was last asked for `made`.
fn stamp(folder: &Path, made: Made<'_>) -> PathBuf {
    folder.join("test-plugins").join(".asked").join(made.name())
}

/// Cargo said `made` is current, asked at `asked`: a source changed since
/// is newer.
pub(crate) fn mark(folder: &Path, made: Made<'_>, asked: SystemTime) -> std::io::Result<()> {
    let stamp = stamp(folder, made);
    std::fs::create_dir_all(stamp.parent().unwrap_or(folder))?;
    std::fs::File::create(stamp)?.set_modified(asked)
}

/// One artifact cargo said it made.
struct Artifact {
    name: String,
    /// A program; else a `cdylib`.
    program: bool,
    path: PathBuf,
}

/// `cargo build <arguments>` in this workspace, with the profile and
/// target folder the tests were built with, and what it made.
fn cargo_build(arguments: &[&str]) -> Result<Vec<Artifact>, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["build", "--message-format=json-render-diagnostics"])
        .args(arguments)
        .output()
        .map_err(|why| format!("running cargo: {why}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(artifacts(&String::from_utf8_lossy(&output.stdout)))
}

/// The programs and `cdylib`s in cargo's messages.
fn artifacts(messages: &str) -> Vec<Artifact> {
    let mut made = Vec::new();
    for line in messages.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        let target = &message["target"];
        let name = target["name"].as_str().unwrap_or_default();
        let says = |field: &str, word: &str| target[field].as_array().is_some_and(|words| words.iter().any(|one| one == word));
        let program = says("kind", "bin")
            .then(|| message["executable"].as_str().map(PathBuf::from))
            .flatten();
        // An example's kind is `example`; what it builds is in `crate_types`.
        let files = message["filenames"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|file| file.as_str());
        let library = (says("kind", "cdylib") || says("crate_types", "cdylib"))
            .then(|| files.into_iter().find(|file| file.ends_with(DLL_SUFFIX)).map(PathBuf::from))
            .flatten();
        made.extend(program.map(|path| Artifact {
            name: name.to_owned(),
            program: true,
            path,
        }));
        made.extend(library.map(|path| Artifact {
            name: name.to_owned(),
            program: false,
            path,
        }));
    }
    made
}
