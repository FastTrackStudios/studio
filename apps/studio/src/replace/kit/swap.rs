//! Another sound for drums that already have samples: one edit of the
//! sampler that follows the hits. Its tracks, sends, effects and gates are
//! not touched, so what each mic goes through stays.
//!
//! The song gets a preset of its own (`Kit-….signalpreset` beside it): the
//! sounds that stay as they were, and each new mic sent to the output the
//! old drum's same mic had, at the level the new kit's own preset gives it.
use super::{measure, *};
use dsp_core::audio::loudness::{SILENCE_LUFS, integrated_lufs};
use sampler_bank::{ModuleSpec, NoteRoute, PresetEngineRef, PresetSpec, RoutingRule, SamplerBank};
use std::path::PathBuf;

/// The strikes a loudness is measured over: a kit has several recordings of
/// a drum, each a little different.
const STRIKES: usize = 3;
/// How much of a strike is listened to, seconds.
const HEARD: f64 = 0.6;
/// The most a match turns a new sound up or down.
const MOST_DB: f64 = 24.;
/// A send turned down to nothing has no level to make up for.
const SILENT: f64 = 1e-4;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Swap {
    group: Option<u64>,
    /// One drum, by the name its hits have. The whole kit without it.
    drum: Option<String>,
    preset: String,
    /// The preset's own name for a sound, when it isn't on the drum's note.
    piece: Option<String>,
    /// The sends' levels stay on top of the new kit's. Otherwise they're
    /// made up for, and the mics are balanced as the kit has them.
    #[serde(default)]
    keep_levels: bool,
    #[serde(default = "yes")]
    match_loudness: bool,
    #[serde(default)]
    preview: bool,
}

fn yes() -> bool {
    true
}

/// What a mic hears: where it goes when the new drum has no mic of the same
/// name as the old one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mic {
    Close,
    Overhead,
    Room,
    FarRoom,
}

impl Mic {
    fn of(port: &str) -> Self {
        let port = port.to_lowercase();
        if port.contains("far") {
            Self::FarRoom
        } else if port.contains("room") || port.contains("amb") {
            Self::Room
        } else if port.contains("over") || port == "oh" {
            Self::Overhead
        } else {
            Self::Close
        }
    }

    /// The mics that stand in for this one, nearest first.
    fn or(self) -> &'static [Self] {
        match self {
            Self::Close => &[Self::Close],
            Self::Overhead => &[Self::Overhead, Self::Room],
            Self::Room => &[Self::Room, Self::FarRoom],
            Self::FarRoom => &[Self::FarRoom, Self::Room],
        }
    }
}

/// A mic of a sound on its way to one output, as a gain.
#[derive(Clone, Debug, PartialEq)]
struct Wire {
    port: String,
    output: u32,
    gain: f64,
}

/// A preset read, its files by where they are.
#[derive(Clone)]
pub(super) struct Read {
    pub spec: PresetSpec,
    /// The level each module has, by its id; and the effects it has beside it.
    modules: BTreeMap<String, (f64, Vec<String>)>,
}

impl Read {
    pub fn from(path: &Path) -> Result<Self, String> {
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
    fn paths(&self, id: &str) -> Vec<Wire> {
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
        if let Some(output) = measure::pair(&rule.to) {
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

    /// The effects `id`'s mics go through in this preset.
    fn effects(&self, id: &str) -> BTreeSet<String> {
        let mut named = BTreeSet::new();
        let mut at = vec![id.to_owned()];
        let mut seen = BTreeSet::new();
        while let Some(from) = at.pop() {
            for rule in self.spec.routing.iter().filter(|rule| split(&rule.from).0 == from) {
                let (to, _) = split(&rule.to);
                if let Some((_, others)) = self.modules.get(to)
                    && seen.insert(to.to_owned())
                {
                    named.extend(others.iter().cloned());
                    at.push(to.to_owned());
                }
            }
        }
        named
    }

    fn route(&self, note: u8) -> Option<&NoteRoute> {
        self.spec
            .note_routing
            .iter()
            .find(|route| route.note == note && !route.targets.is_empty())
    }

    /// What the sound on `note` is called.
    pub fn sound_name(&self, note: u8) -> Option<String> {
        let target = self.route(note)?.targets.first()?;
        self.spec.engines.iter().find(|engine| engine.id == *target).map(sound_name)
    }

    /// The sound for `note` by its close mics alone, on the first output as
    /// the kit balances them, and what tells it from others.
    pub fn close_mics(&self, note: u8) -> Option<(String, PresetSpec)> {
        let route = self.route(note)?.clone();
        let engine = self.spec.engines.iter().find(|engine| engine.id == route.targets[0])?.clone();
        let mut paths = self.paths(&engine.id);
        if paths.iter().any(|path| Mic::of(&path.port) == Mic::Close) {
            paths.retain(|path| Mic::of(&path.port) == Mic::Close);
        }
        let id = format!(
            "{} {} {}",
            std::fs::canonicalize(&engine.engine).ok()?.display(),
            route.articulation,
            paths
                .iter()
                .map(|path| format!("{}{:.2}", path.port, path.gain))
                .collect::<String>()
        );
        let from = |port: &str| {
            if port.is_empty() {
                engine.id.clone()
            } else {
                format!("{}.{port}", engine.id)
            }
        };
        let routing = paths.iter().map(|path| rule(from(&path.port), 1, path.gain)).collect();
        let spec = PresetSpec {
            routing,
            modules: vec![],
            note_routing: vec![NoteRoute {
                targets: vec![engine.id.clone()],
                ..route
            }],
            engines: vec![engine.clone()],
            ..self.spec.clone()
        };
        Some((id, spec))
    }

    /// The sound for `note`: the preset's own on that note, or `piece`.
    fn sound(&self, note: u8, piece: Option<&str>) -> Option<&NoteRoute> {
        let Some(piece) = piece else { return self.route(note) };
        let mut on = self
            .spec
            .note_routing
            .iter()
            .filter(|route| route.targets.iter().any(|id| id == piece));
        let first = on.clone().next();
        on.find(|route| route.note == note || route.articulation.eq_ignore_ascii_case("hit"))
            .or(first)
    }
}

fn split(port: &str) -> (&str, &str) {
    port.split_once('.').unwrap_or((port, ""))
}

/// The file whose levels a kit is played at: a library's "… - dry returns"
/// gives every mic an output at full level, and the kit beside it has them.
pub(super) fn with_levels(path: &Path) -> PathBuf {
    let whole = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.strip_suffix(" - dry returns"));
    whole
        .map(|name| path.with_file_name(format!("{name}.signalpreset")))
        .filter(|file| file.is_file())
        .unwrap_or_else(|| path.to_owned())
}

/// The sampler that plays a kit's hits.
struct Sampler<'a> {
    owner: Owner,
    layer: &'a str,
    block: &'a Block,
    now: Read,
    /// What each output's send does to it, turned over below zero.
    sends: BTreeMap<u32, f64>,
}

/// The samplers that follow `group`'s hits.
pub(super) fn samplers<'a>(song: &'a ProjectState, group: &EditGroup) -> Vec<(Owner, &'a str, &'a Block)> {
    let key = format!("hits:{}", group.id.0);
    song.effects
        .chains()
        .iter()
        .flat_map(|owned| owned.chain.lanes.iter().map(move |layer| (owned.owner, layer)))
        .flat_map(|(owner, layer)| layer.blocks.iter().map(move |block| (owner, layer.name.as_str(), block)))
        .filter(|(.., block)| block.key.as_ref() == Some(&key))
        .collect()
}

fn playing<'a>(song: &'a ProjectState, group: &EditGroup, notes: &[(String, u8)], whole: bool) -> Result<Sampler<'a>, String> {
    let mut found = vec![];
    for (owner, layer, block) in samplers(song, group) {
        let file = block.state.as_deref().map(Path::new).filter(|file| is_kit(file));
        let Some(now) = file.and_then(|file| Read::from(file).ok()) else {
            continue;
        };
        if notes.iter().any(|(_, note)| now.route(*note).is_some()) {
            found.push((owner, layer, block, now));
        }
    }
    let count = found.len();
    let Some((owner, layer, block, now)) = found.pop() else {
        return Err("No sampler plays these hits yet. Add one with mix.kit_on_hits".into());
    };
    if count > 1 {
        return Err(if whole {
            "Several samplers follow these hits. Name one drum".into()
        } else {
            "Several samplers play this drum. Take one away, or change it by hand".into()
        });
    }
    let mut sends = BTreeMap::new();
    if let Owner::Track(track) = owner {
        for send in song.routing.sends().iter().filter(|send| send.from == track) {
            if let Some(audio) = send.audio {
                let gain = if send.muted { 0. } else { send.gain };
                sends.insert(audio.start / 2 + 1, if send.inverted { -gain } else { gain });
            }
        }
    }
    if sends.is_empty() {
        sends.insert(1, 1.);
    }
    Ok(Sampler {
        owner,
        layer,
        block,
        now,
        sends,
    })
}

pub(super) fn is_kit(file: &Path) -> bool {
    file.is_absolute() && file.is_file() && file.extension().is_some_and(|kind| kind == "signalpreset")
}

/// One sound put in: its engine in the song's preset and what it goes to.
struct Placed {
    /// The note it's measured on.
    note: u8,
    id: String,
    paths: Vec<Wire>,
}

/// `old` with the sounds of `notes` taken from `new`. Nothing is levelled or
/// turned over yet: [`written`] does.
struct Merged {
    spec: PresetSpec,
    placed: Vec<Placed>,
}

/// Where the old drum's mics go, for the new one's.
fn outputs_for(port: &str, old: &[Wire], kit: &[Wire]) -> Option<u32> {
    let loudest = |paths: &[Wire], is: &dyn Fn(&Wire) -> bool| {
        let mut all: Vec<_> = paths.iter().filter(|path| is(path)).collect();
        all.sort_by(|a, b| b.gain.abs().total_cmp(&a.gain.abs()));
        all.first().map(|path| path.output)
    };
    let mic = Mic::of(port);
    loudest(old, &|path| path.port == port)
        .or_else(|| mic.or().iter().find_map(|mic| loudest(old, &|path| Mic::of(&path.port) == *mic)))
        .or_else(|| {
            // Not the drum's own, then the room the rest of the kit is in.
            let around = mic.or().iter().filter(|mic| **mic != Mic::Close);
            around.into_iter().find_map(|mic| loudest(kit, &|path| Mic::of(&path.port) == *mic))
        })
}

fn merged(
    old: &Read,
    new: &Read,
    notes: &[(String, u8)],
    piece: Option<&str>,
    whole: bool,
    lines: &mut Vec<String>,
) -> Result<Merged, String> {
    let mut spec = old.spec.clone();
    let mut wanted = notes.to_vec();
    if whole {
        // What the kit has on other keys (a hi-hat's openings) goes with it.
        for route in &new.spec.note_routing {
            if old.route(route.note).is_some() && !wanted.iter().any(|(_, note)| *note == route.note) {
                wanted.push((String::new(), route.note));
            }
        }
    }
    let kit: Vec<Wire> = old.spec.engines.iter().flat_map(|engine| old.paths(&engine.id)).collect();
    let mut taken: Vec<(String, u8, NoteRoute, Vec<String>)> = vec![];
    for (name, note) in &wanted {
        let Some(route) = new.sound(*note, piece) else {
            let has: Vec<_> = new
                .spec
                .engines
                .iter()
                .map(|engine| format!("{} ({})", engine.id, sound_name(engine)))
                .collect();
            return Err(format!(
                "{} has no sound for {name} on note {note}. Name one as piece: {}",
                new.spec.name,
                has.join(", ")
            ));
        };
        let before = old.route(*note).map(|route| route.targets.clone()).unwrap_or_default();
        taken.push((name.clone(), *note, route.clone(), before));
    }
    spec.note_routing
        .retain(|route| !wanted.iter().any(|(_, note)| *note == route.note));
    let used: BTreeSet<String> = spec.note_routing.iter().flat_map(|route| route.targets.iter().cloned()).collect();
    spec.engines.retain(|engine| used.contains(&engine.id));
    let is_engine = |id: &str| old.spec.engines.iter().any(|engine| engine.id == id);
    if old.spec.routing.is_empty() {
        spec.routing = spec.engines.iter().map(|engine| rule(engine.id.clone(), 1, 1.)).collect();
    }
    spec.routing.retain(|rule| {
        let (from, _) = split(&rule.from);
        !is_engine(from) || used.contains(from)
    });
    let mut placed: Vec<Placed> = vec![];
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for (name, note, mut route, before) in taken {
        let source = route.note;
        for target in &mut route.targets {
            if let Some(id) = ids.get(target) {
                target.clone_from(id);
                continue;
            }
            let engine = new.spec.engines.iter().find(|engine| engine.id == *target);
            let mut engine = engine.ok_or("The preset names a sound it doesn't have")?.clone();
            let mut id = engine.id.clone();
            let mut n = 2;
            while spec.engines.iter().any(|other| other.id == id) || spec.modules.iter().any(|module| module.id == id) {
                id = format!("{}_{n}", engine.id);
                n += 1;
            }
            let old_paths: Vec<Wire> = before.iter().flat_map(|engine| old.paths(engine)).collect();
            let mut paths: Vec<Wire> = vec![];
            for path in new.paths(target) {
                let Some(output) = outputs_for(&path.port, &old_paths, &kit) else {
                    lines.push(format!("{name} · its {} mic has no track in this kit, left out", path.port));
                    continue;
                };
                // Several outputs of one mic meet in one here.
                match paths.iter_mut().find(|other| other.port == path.port && other.output == output) {
                    Some(other) => other.gain += path.gain,
                    None => paths.push(Wire { output, ..path }),
                }
            }
            if paths.iter().all(|path| path.gain.abs() < SILENT) {
                return Err(format!("{}: none of its mics has an output in this kit", sound_name(&engine)));
            }
            let effects = new.effects(target);
            if !effects.is_empty() && !name.is_empty() {
                let effects = effects.into_iter().collect::<Vec<_>>().join(", ");
                lines.push(format!("{name} · the kit's own {effects} isn't taken: your tracks' effects stay"));
            }
            if !name.is_empty() {
                lines.push(format!("{name} → {} · {}", sound_name(&engine), new.spec.name));
            }
            if route.articulation.is_empty() && source != note {
                engine.transpose = engine.transpose.saturating_add((i16::from(source) - i16::from(note)) as i8);
            }
            ids.insert(target.clone(), id.clone());
            engine.id.clone_from(&id);
            target.clone_from(&id);
            spec.engines.push(engine);
            placed.push(Placed { note, id, paths });
        }
        route.note = note;
        spec.note_routing.push(route);
    }
    let kept: BTreeSet<String> = spec
        .routing
        .iter()
        .flat_map(|rule| [&rule.from, &rule.to])
        .map(|port| split(port).0.to_owned())
        .collect();
    spec.modules.retain(|module| kept.contains(&module.id));
    if whole {
        spec.name.clone_from(&new.spec.name);
    }
    Ok(Merged { spec, placed })
}

/// What a sound is called: its own file's name for it.
pub(super) fn sound_name(engine: &PresetEngineRef) -> String {
    sampler_bank::EngineSpec::from_file(Path::new(&engine.engine)).map_or_else(|_| engine.id.clone(), |read| read.name)
}

fn rule(from: String, output: u32, gain: f64) -> RoutingRule {
    let to = if output == 1 {
        "master".to_owned()
    } else {
        format!("main{output}")
    };
    RoutingRule {
        from,
        to,
        gain_db: (20. * gain.abs().max(1e-6).log10()) as f32,
        invert: (gain < 0.).then_some(true),
    }
}

/// The preset with each new sound `turned` by its gain, below zero turned
/// over. A send's own polarity is made up for, so a drum is never against
/// itself on two tracks, and its level too unless it is to be kept.
fn written(merged: &Merged, sends: &BTreeMap<u32, f64>, keep: bool, turned: &BTreeMap<String, f64>) -> PresetSpec {
    let mut spec = merged.spec.clone();
    for Placed { id, paths, .. } in &merged.placed {
        let by = turned.get(id).copied().unwrap_or(1.);
        for path in paths {
            let send = sends.get(&path.output).copied().unwrap_or(1.);
            let made_up = if keep || send.abs() < SILENT { send.signum() } else { 1. / send };
            let from = if path.port.is_empty() {
                id.clone()
            } else {
                format!("{id}.{}", path.port)
            };
            spec.routing.push(rule(from, path.output, path.gain * by * made_up));
        }
    }
    spec
}

pub(super) fn bank_of(spec: &PresetSpec) -> Result<SamplerBank, String> {
    let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = folder.path().join("Kit.signalpreset");
    std::fs::write(&file, facet_styx::to_string(spec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    measure::offline_bank(&file)
}

/// A strike of `note` as the kit's tracks get it, every output through its
/// send, as one.
fn heard(bank: &mut SamplerBank, note: u8, sends: &BTreeMap<u32, f64>) -> Vec<f32> {
    measure::strike_through(bank, note, (HEARD * measure::RATE as f64) as usize, |output| {
        sends.get(&output).copied().unwrap_or(0.) as f32
    })
}

fn loudness(bank: &mut SamplerBank, note: u8, sends: &BTreeMap<u32, f64>) -> f64 {
    let all: Vec<f64> = (0..STRIKES).flat_map(|_| heard(bank, note, sends)).map(f64::from).collect();
    integrated_lufs(&all, measure::RATE as f64)
}

/// Where a strike begins, samples.
pub(super) fn start(strike: &[f32]) -> Option<usize> {
    let peak = strike.iter().fold(0f32, |peak, s| peak.max(s.abs()));
    (peak > 1e-6).then(|| strike.iter().position(|s| s.abs() >= peak * 0.1))?
}

/// The edit that swaps them, as one step, and what it does in words.
/// Writes the song's preset into `folder`, unless it's only a preview.
pub(crate) fn plan(song: &ProjectState, args: &serde_json::Value, folder: &Path, saved: bool) -> Result<(Plan, bool), String> {
    let asked: Swap = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let group = group(song, asked.group)?;
    let notes: Vec<(String, u8)> = drums(group, asked.drum.as_deref())?;
    let whole = asked.drum.is_none();
    if whole && asked.piece.is_some() {
        return Err("A piece is for one drum. Name the drum".into());
    }
    let path = Path::new(&asked.preset);
    if !is_kit(path) {
        return Err("Choose an existing .signalpreset file by its absolute path".into());
    }
    let new = Read::from(&with_levels(path))?;
    let now = playing(song, group, &notes, whole)?;
    let notes: Vec<_> = notes.into_iter().filter(|(_, note)| now.now.route(*note).is_some()).collect();
    let mut lines = vec![];
    let merged = merged(&now.now, &new, &notes, asked.piece.as_deref(), whole, &mut lines)?;
    for engine in &merged.spec.engines {
        let file = Path::new(&engine.engine);
        let read = sampler_bank::EngineSpec::from_file(file).map_err(|e| format!("{}: {e}", engine.id))?;
        if !file.parent().unwrap_or(Path::new("")).join(read.block.pack).is_file() {
            return Err(format!("Missing sample pack for {}", read.name));
        }
    }
    let mut old_bank = bank_of(&now.now.spec)?;
    let mut new_bank = bank_of(&written(&merged, &now.sends, asked.keep_levels, &BTreeMap::new()))?;
    let mut turned = BTreeMap::new();
    let mut params: Vec<(u8, f64)> = vec![];
    for (name, note) in &notes {
        let (before, after) = (heard(&mut old_bank, *note, &now.sends), heard(&mut new_bank, *note, &now.sends));
        let old_ms = now.block.params.get(&format!("align_ms_{note}")).copied().unwrap_or_default();
        let (ms, flip, how) = if let Some((ms, flip, matches)) = measure::against_the_mic(song, group, name, folder, &after) {
            (ms, flip, format!("lined up with the recording over {matches} hits"))
        } else if let (Some(was), Some(is)) = (start(&before), start(&after)) {
            // No hit to line it up with: as the sound before it was.
            let ms = old_ms + (was as f64 - is as f64) * 1000. / measure::RATE as f64;
            let flip = measure::fit(&before, was, &after).is_some_and(|(_, flip, _)| flip);
            (
                ms,
                flip,
                "no clear match with the recording: lined up with the sound before, check by ear".into(),
            )
        } else {
            return Err(format!("{name}: the sound is silent on note {note}"));
        };
        let ms = ms.clamp(-50., 50.);
        params.push((*note, ms));
        let mut gain = 1.;
        let mut level = String::new();
        if asked.match_loudness {
            let (was, is) = (
                loudness(&mut old_bank, *note, &now.sends),
                loudness(&mut new_bank, *note, &now.sends),
            );
            if was > SILENCE_LUFS && is > SILENCE_LUFS {
                let by = (was - is).clamp(-MOST_DB, MOST_DB);
                gain = 10f64.powf(by / 20.);
                level = format!(" · {by:+.1} dB to be as loud as before");
            }
        }
        let polarity = if flip { "turned over" } else { "as recorded" };
        lines.push(format!("{name} · {ms:+.2} ms, polarity {polarity}, {how}{level}"));
        let targets = merged.placed.iter().filter(|placed| placed.note == *note);
        turned.extend(targets.map(|placed| (placed.id.clone(), if flip { -gain } else { gain })));
    }
    lines.push(if asked.keep_levels {
        "Mic levels: the kit's own, with your sends' levels on top".into()
    } else {
        "Mic levels: the kit's own. Tracks, sends, effects and gates stay".into()
    });
    let text = facet_styx::to_string(&written(&merged, &now.sends, asked.keep_levels, &turned)).map_err(|e| e.to_string())?;
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    let file = folder.join(format!("Kit-{:016x}.signalpreset", hash.finish()));
    if !asked.preview {
        if !saved {
            return Err("Save the song first: its own kit is written beside it".into());
        }
        write_whole(&file, &text)?;
    }
    let state = ChainAction::SetBlockState {
        layer: now.layer.into(),
        block: now.block.id.clone(),
        state: Some(file.display().to_string()),
    };
    let align = params.into_iter().map(|(note, value)| ChainAction::SetBlockParameter {
        layer: now.layer.into(),
        block: now.block.id.clone(),
        parameter: format!("align_ms_{note}"),
        value,
    });
    let edits: Vec<ProjectAction> = set_over(state, now.block, align)
        .into_iter()
        .map(|action| change(now.owner, action))
        .collect();
    song.apply_all(&edits).map_err(|e| format!("{e:?}"))?;
    edits.iter().for_each(|edit| format!("{edit:?}").hash(&mut hash));
    let actions = edits.into_iter().map(crate::studio::named).collect::<Option<_>>();
    let plan = Plan {
        actions: actions.ok_or("Unsupported kit edit")?,
        lines,
        prints: BTreeSet::new(),
        token: format!("{:016x}", hash.finish()),
    };
    Ok((plan, asked.preview))
}

/// A new state lets go of the values set over the old one: those that are
/// the song's (how the other drums are lined up) are set again.
fn set_over(state: ChainAction, block: &Block, align: impl Iterator<Item = ChainAction>) -> Vec<ChainAction> {
    let align: Vec<_> = align.collect();
    let ChainAction::SetBlockState { layer, block: id, .. } = &state else {
        return align;
    };
    let is_new = |name: &str| {
        align
            .iter()
            .any(|action| matches!(action, ChainAction::SetBlockParameter { parameter, .. } if parameter == name))
    };
    let kept: Vec<_> = block
        .params
        .iter()
        .filter(|(name, _)| !is_new(name))
        .map(|(name, value)| ChainAction::SetBlockParameter {
            layer: layer.clone(),
            block: id.clone(),
            parameter: name.clone(),
            value: *value,
        })
        .collect();
    std::iter::once(state).chain(kept).chain(align).collect()
}

/// Whole or not at all: a sampler may be reading it.
fn write_whole(file: &Path, text: &str) -> Result<(), String> {
    use std::io::Write as _;
    if file.is_file() {
        return Ok(());
    }
    let folder = file.parent().ok_or("Missing song folder")?;
    let mut new = tempfile::NamedTempFile::new_in(folder).map_err(|e| e.to_string())?;
    new.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    new.persist(file).map(drop).map_err(|e| e.to_string())
}

/// The drums of `group` with hits, each with its note: `drum`, or all.
pub(super) fn drums(group: &EditGroup, drum: Option<&str>) -> Result<Vec<(String, u8)>, String> {
    let all: Vec<_> = group
        .written_notes()
        .into_iter()
        .filter(|(class, _)| group.events.iter().any(|event| event.class == *class))
        .map(|(class, note)| (class.0.to_string(), note))
        .collect();
    let Some(drum) = drum else { return Ok(all) };
    let named: Vec<_> = all.iter().filter(|(name, _)| name.eq_ignore_ascii_case(drum)).cloned().collect();
    if named.is_empty() {
        let has: Vec<_> = all.into_iter().map(|(name, _)| name).collect();
        return Err(format!("No hits of {drum}. This kit has {}", has.join(", ")));
    }
    Ok(named)
}

/// The preset the sampler on these hits plays, to look for others beside.
pub(super) fn now_playing(song: &ProjectState, group: &EditGroup) -> Option<PathBuf> {
    samplers(song, group)
        .into_iter()
        .find_map(|(.., block)| block.state.as_deref().map(PathBuf::from))
        .filter(|file| is_kit(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use editing::{ClassLabel, EditGroupId, Event, EventId, GroupTrack};
    use std::fs;

    const KIT: &str = r#"name Old
engines ( { id kick, engine kick.signalengine } { id snare, engine snare.signalengine } )
note_routing ( { note 36, targets (kick) } { note 38, targets (snare) } )
modules ( { id rooms, module rooms.signalmodule } )
routing (
    { from kick.close, to master }
    { from kick.room, to rooms.in }
    { from snare.close, to main3 }
    { from snare.room, to rooms.in }
    { from rooms.out, to main2 }
)
"#;
    const OTHER: &str = r#"name New
engines ( { id kick, engine big.signalengine } { id snare, engine loud.signalengine } )
note_routing ( { note 36, targets (kick) } { note 38, targets (snare) } )
modules ( { id bus, module bus.signalmodule } { id far, module far.signalmodule } )
routing (
    { from kick.in, to bus.in }
    { from kick.out, to bus.in, gain_db -6.0206 }
    { from kick.room_far, to far.in }
    { from far.out, to bus.in }
    { from snare.top, to bus.in }
    { from bus.out, to master }
)
"#;

    fn module(gain: f64, more: &str) -> String {
        format!(
            "name Bus\ninputs ({{ id in }})\noutputs ({{ id out }})\nfx_chain ( {{ fx_type balance, overrides ({{ param gain, value {gain} }}) }} {more} )\n"
        )
    }

    /// Both kits, read.
    fn kits() -> (Read, Read) {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        fs::write(at("old.signalpreset"), KIT).unwrap();
        fs::write(at("new.signalpreset"), OTHER).unwrap();
        fs::write(at("rooms.signalmodule"), module(0.5, "")).unwrap();
        fs::write(at("bus.signalmodule"), module(0.5, "{ fx_type compressor }")).unwrap();
        fs::write(at("far.signalmodule"), module(0.25, "")).unwrap();
        (
            Read::from(&at("old.signalpreset")).unwrap(),
            Read::from(&at("new.signalpreset")).unwrap(),
        )
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_mics_level_is_every_fader_and_cable_on_its_way() {
        let (_, new) = kits();
        let paths = new.paths("kick");
        let gain = |port: &str| paths.iter().find(|path| path.port == port).unwrap().gain;
        assert!(
            near(gain("in"), 0.5) && near(gain("out"), 0.25) && near(gain("room_far"), 0.125),
            "{paths:?}"
        );
        assert!(paths.iter().all(|path| path.output == 1));
        assert!(new.effects("kick").contains("compressor"));
    }

    #[test]
    fn one_drum_is_swapped_onto_the_old_ones_outputs_and_the_rest_stays() {
        let (old, new) = kits();
        let mut lines = vec![];
        let kick = [("Kick".to_owned(), 36)];
        let merged = merged(&old, &new, &kick, None, false, &mut lines).unwrap();
        let sends = BTreeMap::from([(1, -0.5), (2, 1.), (3, 1.)]);
        let edge = |spec: &PresetSpec, from: &str| {
            let rule = spec
                .routing
                .iter()
                .find(|rule| rule.from == from)
                .unwrap_or_else(|| panic!("{from}: {spec:?}"));
            let sign = if rule.invert == Some(true) { -1. } else { 1. };
            (rule.to.clone(), sign * 10f64.powf(f64::from(rule.gain_db) / 20.))
        };
        // The send's own level and polarity are made up for.
        let spec = written(&merged, &sends, false, &BTreeMap::new());
        let (to, gain) = edge(&spec, "kick.in");
        assert!(to == "master" && near(gain, -1.), "{to} {gain}");
        let (to, gain) = edge(&spec, "kick.room_far");
        assert!(to == "main2" && near(gain, 0.125), "{to} {gain}");
        // Or kept on top, the polarity still made up for.
        let (_, gain) = edge(&written(&merged, &sends, true, &BTreeMap::new()), "kick.in");
        assert!(near(gain, -0.5), "{gain}");
        // The snare is the old one, through the old room.
        assert_eq!(edge(&spec, "snare.close").0, "main3");
        assert_eq!(edge(&spec, "snare.room").0, "rooms.in");
        assert!(
            spec.engines
                .iter()
                .any(|engine| engine.id == "snare" && engine.engine.ends_with("snare.signalengine"))
        );
        assert!(!spec.routing.iter().any(|rule| rule.from == "kick.close"));
        assert!(lines.iter().any(|line| line.contains("compressor")), "{lines:?}");
        // What's written reads back.
        let text = facet_styx::to_string(&spec).unwrap();
        assert_eq!(edge(&PresetSpec::parse(&text).unwrap(), "kick.in").1, edge(&spec, "kick.in").1);
    }

    #[test]
    fn a_full_level_file_takes_the_levels_of_the_kit_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let (dry, kit) = (
            folder.path().join("Big - dry returns.signalpreset"),
            folder.path().join("Big.signalpreset"),
        );
        assert_eq!(with_levels(&dry), dry);
        fs::write(&kit, OTHER).unwrap();
        assert_eq!(with_levels(&dry), kit);
    }

    const RATE: f64 = 48_000.;

    fn wav(file: &Path, seconds: f64, sound: impl Fn(f64) -> f64) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE as u32,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(file, spec).unwrap();
        for n in 0..(seconds * RATE) as u32 {
            writer.write_sample(sound(f64::from(n) / RATE) as f32).unwrap();
        }
        writer.finalize().unwrap();
    }

    /// A stroke `at` seconds after it was hit.
    fn stroke(at: f64) -> f64 {
        if at < 0. {
            return 0.;
        }
        let tone = |hz: f64, fade: f64| (at * hz * std::f64::consts::TAU).sin() * (-at * fade).exp();
        0.4 * tone(180., 12.) + 0.3 * tone(1300., 60.)
    }

    /// A kit called `name` of one sound, on the kick's and the snare's notes.
    fn kit(folder: &Path, name: &str, sound: impl Fn(f64) -> f64) -> PathBuf {
        let file = |kind: &str| folder.join(format!("{name}.{kind}"));
        wav(&file("wav"), 0.6, sound);
        let zones = [36, 38].map(|key| format!("{{ file {name}.wav, key_min {key}, key_max {key}, root_key {key}, articulation Hit }}\n"));
        let library = format!(
            "name {name}\narticulations ( {{ id Hit, label Hit, kind @OneShot, rr 1 }} )\nzones ( {} )\n",
            zones.concat()
        );
        fs::write(file("styx"), library).unwrap();
        sample_stream::cache::create_signal_pack(&file("signalpack"), &file("styx"), folder, std::iter::once(file("wav").as_path()))
            .unwrap();
        fs::write(file("signalengine"), format!("name {name}\nblock {{ pack {name}.signalpack }}\n")).unwrap();
        let preset = format!(
            "name {name}\nengines ( {{ id kick, engine {name}.signalengine }} {{ id snare, engine {name}.signalengine }} )\nnote_routing ( {{ note 36, targets (kick) }} {{ note 38, targets (snare) }} )\nrouting ( {{ from kick, to master }} {{ from snare, to main2 }} )\n"
        );
        fs::write(file("signalpreset"), preset).unwrap();
        file("signalpreset")
    }

    #[test]
    fn a_swap_is_one_step_lined_up_turned_over_and_as_loud() {
        use project::Project as _;
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path();
        let strikes = [0.5, 1.5, 2.5];
        wav(&folder.join("mic.wav"), 3.5, |at| strikes.iter().map(|hit| stroke(at - hit)).sum());
        let first = kit(folder, "First", stroke);
        // Against the recording, 2 ms late in its file, and half as loud.
        let second = kit(folder, "Second", |at| -0.5 * stroke(at - 0.002));
        let duller = kit(folder, "Duller", |at| {
            if at < 0. {
                0.
            } else {
                0.5 * (at * 75. * std::f64::consts::TAU).sin() * (-at * 5.).exp()
            }
        });
        let mut drums = EditGroup::new(EditGroupId(1), "Drums", edit_classes_dsp::presets::drums());
        let mut setup: Vec<ProjectAction> = vec![];
        for (id, name, note) in [(1, "Kick", 36), (2, "Snare", 38)] {
            let class = ClassLabel::new(name);
            drums.tracks.push(GroupTrack::new(TrackId(id), [class.clone()]));
            drums.note_map.insert(class.clone(), note);
            let hits = strikes
                .iter()
                .enumerate()
                .map(|(n, at)| Event::new(EventId::new(format!("{name}{n}")), class.clone(), *at));
            drums.events.extend(hits);
            let track = Track::new(TrackId(id), name);
            setup.push(TrackAction::AddTrack { track }.into());
            let item = audio_item::AudioItem::new("mic.wav").item(item::ItemId(id), TrackId(id), 0., 3.5);
            setup.push(item::ItemAction::AddItem { item }.into());
        }
        setup.push(ProjectAction::Editing(editing::EditingAction::AddEditGroup { group: drums }));
        let engine = crate::tests::common::engine();
        engine.project.execute_all(setup).unwrap();
        let run = |plan: Plan| {
            let batch = actions::Batch {
                by: session::Author::LOCAL,
                actions: plan.actions,
                label: None,
                if_revision: None,
            };
            engine.run_batch(batch).unwrap();
            engine.project.state()
        };
        let none = serde_json::json!({"preset": second, "drum": "Kick"});
        assert!(
            super::plan(&engine.project.state(), &none, folder, true)
                .err()
                .unwrap()
                .contains("kit_on_hits")
        );
        let routes = serde_json::json!([{"output": 1, "track": 1, "gain": 0.5}, {"output": 2, "track": 2}]);
        let added = serde_json::json!({"preset": first, "align_ms": {"38": 1.25}, "routes": routes});
        let before = run(build(&engine.project.state(), &added, folder).unwrap());

        let (preview, _) = super::plan(
            &before,
            &serde_json::json!({"preset": second, "drum": "Kick", "preview": true}),
            folder,
            true,
        )
        .unwrap();
        assert!(!preview.lines.is_empty());
        let own = || {
            fs::read_dir(folder)
                .unwrap()
                .flatten()
                .filter(|file| file.file_name().to_string_lossy().starts_with("Kit-"))
                .count()
        };
        assert_eq!(own(), 0, "a preview writes nothing");
        let unsaved = super::plan(&before, &serde_json::json!({"preset": second, "drum": "Kick"}), folder, false);
        assert!(unsaved.err().unwrap().contains("Save the song"));

        let (plan, _) = super::plan(&before, &serde_json::json!({"preset": second, "drum": "Kick"}), folder, true).unwrap();
        let said = plan.lines.join("\n");
        let after = run(plan);
        assert_eq!(
            (&after.tracks, &after.routing, &after.mixer, &after.editing),
            (&before.tracks, &before.routing, &before.mixer, &before.editing)
        );
        let (.., block) = samplers(&after, &after.editing.groups()[0])[0];
        assert!((block.params["align_ms_36"] + 2.).abs() < 0.1, "{said}");
        assert_eq!(block.params["align_ms_38"], 1.25, "the snare is where it was");
        let now = Path::new(block.state.as_deref().unwrap());
        let kit = PresetSpec::from_file(now).unwrap();
        let kick = kit.routing.iter().find(|rule| rule.to == "master").unwrap();
        assert_eq!(kick.invert, Some(true), "{said}");
        let sends = BTreeMap::from([(1, 0.5), (2, 1.)]);
        let mut banks = [&first, now].map(|file| measure::offline_bank(file).unwrap());
        let [was, is] = [0, 1].map(|n| loudness(&mut banks[n], 36, &sends));
        assert!((was - is).abs() < 0.3, "{was} against {is}: {said}");
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: project::HistoryAction::Undo.into(),
            })
            .unwrap();
        assert!(engine.project.state() == before, "one step");

        // The whole kit, and the same again from the kit it has now.
        let whole = serde_json::json!({"preset": second});
        let after = run(super::plan(&before, &whole, folder, true).unwrap().0);
        let (.., block) = samplers(&after, &after.editing.groups()[0])[0];
        assert!((block.params["align_ms_38"] + 2.).abs() < 0.1);
        let again = run(super::plan(&after, &serde_json::json!({"preset": first}), folder, true).unwrap().0);
        let (.., block) = samplers(&again, &again.editing.groups()[0])[0];
        assert!(block.params["align_ms_36"].abs() < 0.1);

        let (closest, heard) = suggest::closest(&before, &serde_json::json!({"drum": "Kick"}), folder).unwrap();
        assert_eq!(heard, 3);
        assert_eq!(closest.last().unwrap().preset, duller, "{closest:?}");
        assert!(closest[0].apart_db < 1., "{closest:?}");
    }
}
