//! How loud a kit's preset plays each mic of each drum, read from its files:
//! every cable and every module's fader on the way to an output. And which
//! kit a drum of a preset came from, where that's sure: a song's own preset
//! has drums of several kits, often with every mic at full level.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    rc::Rc,
};

use crate::{EngineSpec, ModuleSpec, PresetEngineRef, PresetSpec, RoutingRule};

/// A mic of a sound on its way to one output, as a gain: below zero turned
/// over.
#[derive(Clone, Debug, PartialEq)]
pub struct Wire {
    pub port: String,
    /// The stereo output, from 1.
    pub output: u32,
    pub gain: f64,
}

/// A preset read, its files by where they are.
#[derive(Clone, Debug)]
pub struct KitLevels {
    pub spec: PresetSpec,
    /// The level each module has, by its id; and the effects it has beside it.
    pub modules: BTreeMap<String, (f64, Vec<String>)>,
}

/// An engine or module and its port: `kick.room`.
#[must_use]
pub fn split(port: &str) -> (&str, &str) {
    port.split_once('.').unwrap_or((port, ""))
}

/// The stereo output a cable ends at, from 1; none when it's a module.
#[must_use]
pub fn output(target: &str) -> Option<u32> {
    match target {
        "master" => Some(1),
        name => name.strip_prefix("main")?.parse().ok().filter(|n| (2..=16).contains(n)),
    }
}

impl KitLevels {
    /// # Errors
    /// The file can't be read, or isn't a preset.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let mut spec = PresetSpec::from_file(path).map_err(|e| e.to_string())?;
        let root = path.parent().ok_or("Preset folder is missing")?;
        for engine in &mut spec.engines {
            engine.engine = root.join(&engine.engine).display().to_string();
        }
        let mut modules = BTreeMap::new();
        for module in &mut spec.modules {
            let file = root.join(&module.module);
            let chain = ModuleSpec::from_file(&file).map(|read| read.fx_chain).unwrap_or_default();
            let mut level = 1.;
            let mut others = vec![];
            for slot in chain.iter().filter(|slot| !slot.bypass) {
                if slot.fx_type == "balance" {
                    let gain = slot.overrides.iter().find(|value| value.param == "gain");
                    level *= gain.map_or(1., |gain| f64::from(gain.value));
                } else {
                    others.push(slot.fx_type.clone());
                }
            }
            modules.insert(module.id.clone(), (level, others));
            module.module = file.display().to_string();
        }
        Ok(Self { spec, modules })
    }

    /// Where each mic of engine `id` goes, all the way to the outputs, each
    /// pair once: paths that meet add up.
    #[must_use]
    pub fn paths(&self, id: &str) -> Vec<Wire> {
        if self.spec.routing.is_empty() {
            let port = String::new();
            return vec![Wire { port, output: 1, gain: 1. }];
        }
        let mut found: Vec<Wire> = vec![];
        for rule in &self.spec.routing {
            let (engine, port) = split(&rule.from);
            if engine != id {
                continue;
            }
            let mut ends = vec![];
            self.walk(rule, 1., &mut vec![], &mut ends);
            for (output, gain) in ends {
                match found.iter_mut().find(|path| path.port == port && path.output == output) {
                    Some(path) => path.gain += gain,
                    None => found.push(Wire {
                        port: port.to_owned(),
                        output,
                        gain,
                    }),
                }
            }
        }
        found
    }

    fn walk(&self, rule: &RoutingRule, gain: f64, seen: &mut Vec<String>, ends: &mut Vec<(u32, f64)>) {
        let sign = if rule.invert == Some(true) { -1. } else { 1. };
        let gain = gain * sign * 10f64.powf(f64::from(rule.gain_db) / 20.);
        if let Some(output) = output(&rule.to) {
            return ends.push((output, gain));
        }
        let (module, _) = split(&rule.to);
        let Some((level, _)) = self.modules.get(module) else { return };
        if seen.iter().any(|id| id == module) {
            return;
        }
        seen.push(module.to_owned());
        for next in self.spec.routing.iter().filter(|next| split(&next.from).0 == module) {
            self.walk(next, gain * level, seen, ends);
        }
        seen.pop();
    }

    /// How loud each mic of engine `id` is, whatever outputs it's on.
    #[must_use]
    pub fn mics(&self, id: &str) -> BTreeMap<String, f64> {
        let mut mics = BTreeMap::new();
        for wire in self.paths(id) {
            *mics.entry(wire.port).or_insert(0.) += wire.gain.abs();
        }
        mics
    }

    /// The engine playing the sound in `file`, as `articulation` when several
    /// do.
    fn playing(&self, file: &Path, articulation: &str) -> Option<&PresetEngineRef> {
        let of = || self.spec.engines.iter().filter(|engine| same(Path::new(&engine.engine), file));
        of().find(|engine| engine.articulation == articulation).or_else(|| of().next())
    }
}

/// Whether mics have no balance of their own: each at full level, as a
/// library's "dry returns" and a preset made by hand have them.
fn at_full_level(mics: &BTreeMap<String, f64>) -> bool {
    mics.values().all(|gain| (gain - 1.).abs() < 0.01)
}

fn same(a: &Path, b: &Path) -> bool {
    a == b || a.file_name() == b.file_name() && matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// The file whose levels a kit is played at: a library's "… - dry returns"
/// gives every mic an output at full level, and the kit beside it has them.
#[must_use]
pub fn with_levels(path: &Path) -> PathBuf {
    let whole = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.strip_suffix(" - dry returns"));
    whole
        .map(|name| path.with_file_name(format!("{name}.signalpreset")))
        .filter(|file| file.is_file())
        .unwrap_or_else(|| path.to_owned())
}

/// What a sound is called: its own file's name for it.
#[must_use]
pub fn sound_name(engine: &PresetEngineRef) -> String {
    EngineSpec::from_file(Path::new(&engine.engine)).map_or_else(|_| engine.id.clone(), |read| read.name)
}

/// The kit a drum came from, and how loud that plays its mics.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub kit: String,
    pub file: PathBuf,
    /// Each mic's gain by its port.
    pub mics: BTreeMap<String, f64>,
}

/// Why it isn't known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// No kit beside the sound has it with levels.
    NoKit,
    /// So many have it, at different levels.
    Several(usize),
}

/// The most presets looked through beside one sound.
const LOOKED_AT: usize = 400;

/// Presets read once each, for as long as one is asking.
#[derive(Default)]
pub struct Kits {
    read: HashMap<PathBuf, Option<Rc<KitLevels>>>,
    folders: HashMap<PathBuf, Rc<Vec<PathBuf>>>,
}

impl Kits {
    pub fn read(&mut self, file: &Path) -> Option<Rc<KitLevels>> {
        let read = || KitLevels::from_file(file).ok().map(Rc::new);
        self.read.entry(file.to_owned()).or_insert_with(read).clone()
    }

    /// The kit `engine`, a drum of the preset at `preset` ([`read`](Self::read),
    /// its files by where they are), came from: the one it says; else that
    /// preset, when the sound is of its own library and it balances the mics;
    /// else the one kit beside the sound that has it, or several that agree.
    ///
    /// # Errors
    /// That isn't sure.
    pub fn origin(&mut self, preset: &Path, engine: &PresetEngineRef) -> Result<Origin, Unknown> {
        let sound = PathBuf::from(&engine.engine);
        if !engine.kit.is_empty() {
            return self.of(Path::new(&engine.kit), &sound, engine).ok_or(Unknown::NoKit);
        }
        let own = with_levels(preset);
        if is_of_its_library(&own, &sound)
            && let Some(origin) = self.of(&own, &sound, engine)
        {
            return Ok(origin);
        }
        let beside = self.beside(&sound);
        let found: Vec<Origin> = beside.iter().filter_map(|file| self.of(file, &sound, engine)).collect();
        let Some(first) = found.first() else { return Err(Unknown::NoKit) };
        if found.iter().all(|other| agree(&first.mics, &other.mics)) {
            Ok(first.clone())
        } else {
            Err(Unknown::Several(found.len()))
        }
    }

    /// The file of the kit `engine` came from, to be kept with it: as
    /// [`origin`](Self::origin) has it, and else the preset at `preset` when
    /// the sound is of its own library, though every mic is at full level.
    pub fn file_of(&mut self, preset: &Path, engine: &PresetEngineRef) -> Option<PathBuf> {
        if let Ok(origin) = self.origin(preset, engine) {
            return Some(origin.file);
        }
        let own = with_levels(preset);
        (engine.kit.is_empty() && is_of_its_library(&own, Path::new(&engine.engine))).then_some(own)
    }

    /// What the kit at `file` plays `sound` at, when it has it and balances it.
    fn of(&mut self, file: &Path, sound: &Path, engine: &PresetEngineRef) -> Option<Origin> {
        let read = self.read(file)?;
        let mics = read.mics(&read.playing(sound, &engine.articulation)?.id);
        (!mics.is_empty() && !at_full_level(&mics)).then(|| Origin {
            kit: read.spec.name.clone(),
            file: file.to_owned(),
            mics,
        })
    }

    /// The presets of the library `sound` is in: beside it, in the folder
    /// above, and in that one's `Presets`.
    fn beside(&mut self, sound: &Path) -> Rc<Vec<PathBuf>> {
        let Some(folder) = sound.canonicalize().ok().and_then(|file| file.parent().map(Path::to_owned)) else {
            return Rc::default();
        };
        let found = self.folders.entry(folder).or_insert_with_key(|folder| {
            let above = folder.parent().map(Path::to_owned);
            let presets = above.as_ref().map(|above| above.join("Presets"));
            let folders = [Some(folder.clone()), above, presets];
            let files = folders
                .into_iter()
                .flatten()
                .filter_map(|folder| std::fs::read_dir(folder).ok())
                .flatten()
                .flatten();
            let mut files: Vec<PathBuf> = files
                .map(|file| file.path())
                .filter(|file| file.extension().is_some_and(|kind| kind == "signalpreset"))
                .take(LOOKED_AT)
                .collect();
            files.sort();
            Rc::new(files)
        });
        Rc::clone(found)
    }
}

/// Whether `sound` is in the library the preset is a part of: in its folder,
/// or with it under one whose `Presets` that is.
fn is_of_its_library(preset: &Path, sound: &Path) -> bool {
    let folder = preset.canonicalize().ok().and_then(|file| file.parent().map(Path::to_owned));
    let (Some(folder), Ok(sound)) = (folder, sound.canonicalize()) else {
        return false;
    };
    let library = if folder.file_name().is_some_and(|name| name.eq_ignore_ascii_case("presets")) {
        folder.parent().unwrap_or(&folder)
    } else {
        &folder
    };
    sound.starts_with(library)
}

/// Whether two kits balance a drum's mics alike, whatever its level as a
/// whole: to 1 dB.
fn agree(a: &BTreeMap<String, f64>, b: &BTreeMap<String, f64>) -> bool {
    let loudest = |mics: &BTreeMap<String, f64>| mics.values().copied().fold(1e-9, f64::max);
    let (top_a, top_b) = (loudest(a), loudest(b));
    let db = |gain: f64, top: f64| (20. * (gain / top).max(1e-3).log10()).max(-60.);
    a.len() == b.len()
        && a.iter()
            .all(|(port, gain)| b.get(port).is_some_and(|other| (db(*gain, top_a) - db(*other, top_b)).abs() <= 1.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A library of two kits with the kick `one` in both, and a full-level
    /// file beside the first; `two` is only in the second.
    fn library(folder: &Path, room_in_b: f64) {
        for name in ["Presets", "Engines", "Modules"] {
            fs::create_dir_all(folder.join(name)).unwrap();
        }
        for name in ["one", "two", "lost"] {
            fs::write(
                folder.join(format!("Engines/{name}.signalengine")),
                format!("name {name}\nblock {{ pack {name}.signalpack }}\n"),
            )
            .unwrap();
        }
        fs::write(
            folder.join("Modules/rooms.signalmodule"),
            "name Rooms\ninputs ({ id in })\noutputs ({ id out })\nfx_chain ( { fx_type balance, overrides ({ param gain, value 0.5 }) } )\n",
        )
        .unwrap();
        let kit = |name: &str, sounds: &[(&str, f64)], rooms: bool| {
            let engines: String = sounds
                .iter()
                .map(|(sound, _)| format!("{{ id {sound}, engine ../Engines/{sound}.signalengine }} "))
                .collect();
            let cables: String = sounds
                .iter()
                .map(|(sound, room)| {
                    if rooms {
                        format!("{{ from {sound}.close, to master }} {{ from {sound}.room, to rooms.in, gain_db {room} }} ")
                    } else {
                        format!("{{ from {sound}.close, to master }} {{ from {sound}.room, to main2 }} ")
                    }
                })
                .collect();
            let modules = if rooms {
                "modules ( { id rooms, module ../Modules/rooms.signalmodule } )"
            } else {
                ""
            };
            let out = if rooms { "{ from rooms.out, to master }" } else { "" };
            let text = format!("name \"{name}\"\nengines ( {engines})\nnote_routing ()\n{modules}\nrouting ( {cables}{out} )\n");
            fs::write(folder.join(format!("Presets/{name}.signalpreset")), text).unwrap();
        };
        kit("A", &[("one", -6.0206)], true);
        kit("A - dry returns", &[("one", 0.)], false);
        kit("B", &[("one", room_in_b), ("two", 0.)], true);
    }

    /// A song's own preset with `sounds` of `library`, every mic at full level.
    fn by_hand(folder: &Path, library: &Path, sounds: &[&str]) -> PathBuf {
        let engine = |sound: &&str| format!("{{ id {sound}, engine \"{}/Engines/{sound}.signalengine\" }} ", library.display());
        let engines: String = sounds.iter().map(engine).collect();
        let cable = |sound: &&str| format!("{{ from {sound}.close, to master }} {{ from {sound}.room, to main2 }} ");
        let cables: String = sounds.iter().map(cable).collect();
        let file = folder.join("Song kit.signalpreset");
        fs::write(
            &file,
            format!("name Song\nengines ( {engines})\nnote_routing ()\nrouting ( {cables})\n"),
        )
        .unwrap();
        file
    }

    fn origin(preset: &Path, sound: &str) -> Result<(String, f64), Unknown> {
        let mut kits = Kits::default();
        let read = kits.read(preset).expect("a preset");
        let engine = read.spec.engines.iter().find(|engine| engine.id == sound).unwrap();
        kits.origin(preset, engine).map(|origin| (origin.kit, origin.mics["room"]))
    }

    fn near(found: Result<(String, f64), Unknown>, kit: &str, room: f64) {
        let (name, gain) = found.unwrap();
        assert!(name == kit && (gain - room).abs() < 1e-3, "{name} {gain}");
    }

    #[test]
    fn a_full_level_file_is_read_against_the_kit_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        library(folder.path(), 0.);
        near(
            origin(&folder.path().join("Presets/A - dry returns.signalpreset"), "one"),
            "A",
            0.25,
        );
        near(origin(&folder.path().join("Presets/B.signalpreset"), "one"), "B", 0.5);
    }

    #[test]
    fn a_drum_put_in_by_hand_is_of_the_one_kit_that_has_it_or_nobody_knows() {
        let (folder, song) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        library(folder.path(), 0.);
        let preset = by_hand(song.path(), folder.path(), &["one", "two", "lost"]);
        near(origin(&preset, "two"), "B", 0.5);
        assert_eq!(origin(&preset, "one"), Err(Unknown::Several(2)), "6 dB apart in the two");
        assert_eq!(origin(&preset, "lost"), Err(Unknown::NoKit));
        // Two kits that play it the same: either.
        library(folder.path(), -6.0206);
        near(origin(&preset, "one"), "A", 0.25);
    }

    #[test]
    fn a_drum_that_says_its_kit_is_believed() {
        let (folder, song) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        library(folder.path(), 0.);
        let preset = by_hand(song.path(), folder.path(), &["one"]);
        let text = fs::read_to_string(&preset).unwrap();
        let kit = folder.path().join("Presets/B.signalpreset");
        let said = text.replace("{ id one,", &format!("{{ id one, kit \"{}\",", kit.display()));
        fs::write(&preset, said).unwrap();
        near(origin(&preset, "one"), "B", 0.5);
    }
}
