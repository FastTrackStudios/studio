//! Old Signal's rig (`~/.config/signal/rig/*.styx`, old Studio's
//! `signal/rigs/guitar`) as the new Signal's values: every profile with
//! its stacks and patches, the block presets, the captures they play, the
//! songs and setlists, each song's parts as cues (`signal_cues::CueSheet`)
//! and the foot controller; and a [`Report`] of everything with no
//! equivalent, listed, never silently dropped.
//!
//! Pure code: the old files' text comes in ([`OldRig`]), values go out
//! ([`Imported`]); reading, copying and writing are the caller's
//! (`signal import-old`). The same text always gives the same values.
//!
//! Each old patch is resolved as old Studio played it (its tone, its Core's
//! module picks, the Core's block presets and edits, its own picks and
//! edits) into the old chain's state, and each old block put on the new
//! block that does its job, in the same order and with the ids the worship
//! guitar starter uses (`gate`, `precomp`, `spring`, `pitch`, `amp`,
//! `ampeq`, `comp`, `chorus`, `trem`, `boost`, `delay`, `verb`, `limit`),
//! so the hold row's toggles find them.

use std::collections::BTreeMap;

use signal_cues::{Cue, CueSheet};
use signal_performance::presets::{BlockPreset, ModulePreset};
use signal_performance::setup::{Binding, Controller, Trigger};
use signal_performance::{Patch, PatchId, Playing, Profile, Stack, StackId, Switch, SwitchBank};

pub mod compose;
pub mod convert;
pub mod old;
mod report;

pub use convert::Capture;
pub use old::ParseError;
pub use report::{Report, Unmapped};

use compose::Libraries;
use old::{BlockLib, DriveLib, KeymapDef, MidiMapDef, ModuleLib, PatchDef, PresetLib, ProfileDef, SetlistLib, SongDef, SongLib, ToneLib};

/// The old rig folder's text files, by their path in it
/// (`blocks.styx`, `profiles/worship.styx`, `profiles/.default`).
#[derive(Clone, Debug, Default)]
pub struct OldRig {
    pub files: BTreeMap<String, String>,
}

impl OldRig {
    fn text(&self, name: &str) -> &str {
        self.files.get(name).map_or("", String::as_str)
    }

    fn parse<T: facet::Facet<'static> + Default>(&self, name: &str) -> Result<T, ParseError> {
        match self.files.get(name) {
            Some(text) if !text.trim().is_empty() => old::parse(name, text),
            _ => Ok(T::default()),
        }
    }
}

/// A block preset to save: its kind (`comp`, `delay`, `nam`…), its name.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedPreset {
    pub kind: String,
    pub name: String,
    pub preset: BlockPreset,
}

/// A module preset to save: its module (`Time`, `Core`…), its name.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedModulePreset {
    pub module: String,
    pub name: String,
    pub preset: ModulePreset,
}

/// Everything the old rig becomes.
#[derive(Clone, Debug)]
pub struct Imported {
    pub profiles: Vec<Profile>,
    pub presets: Vec<NamedPreset>,
    /// Every module preset's snapshots, Core and tone, as module presets.
    pub module_presets: Vec<NamedModulePreset>,
    /// Every capture and IR the profiles and presets name, and where each
    /// goes under Signal's captures folder.
    pub captures: Vec<Capture>,
    pub songs: Vec<song::Song>,
    pub setlists: Vec<setlist::Setlist>,
    /// Each song's parts and the patch each plays.
    pub cues: CueSheet,
    /// The foot controller as old `midi.styx` maps it.
    pub controller: Controller,
    pub report: Report,
}

/// The old rig `old` as the new Signal's values, its captures under
/// `captures` (Signal's captures folder, as the profiles will name them).
///
/// # Errors
///
/// An old file that doesn't parse.
pub fn import(old: &OldRig, captures: &str) -> Result<Imported, ParseError> {
    let mut report = Report::default();
    let libs = Libraries {
        modules: old.parse::<ModuleLib>("modules.styx")?.presets,
        cores: old.parse::<PresetLib>("presets.styx")?.presets,
        blocks: old.parse::<BlockLib>("blocks.styx")?.presets,
        tones: old.parse::<ToneLib>("tones.styx")?.tones,
        drives: old.parse::<DriveLib>("drive-presets.styx")?.presets,
    };
    let songs: Vec<SongDef> = old.parse::<SongLib>("songs.styx")?.songs;
    let sets = old.parse::<SetlistLib>("setlists.styx")?.setlists;
    let mut defs: Vec<ProfileDef> = Vec::new();
    for (name, _) in old.files.iter().filter(|(n, _)| n.starts_with("profiles/") && n.ends_with(".styx")) {
        defs.push(old.parse::<ProfileDef>(name)?);
    }
    let default_profile = old.text("profiles/.default").trim().to_owned();
    let mut found: Vec<Capture> = Vec::new();

    // Each song's own patches join the profile it's played with.
    let profile_of = |song: &SongDef| -> String {
        if !song.profile.is_empty() {
            return song.profile.clone();
        }
        sets.iter()
            .filter(|set| !set.profile.is_empty() && set.entries.iter().any(|e| e.song.eq_ignore_ascii_case(&song.name)))
            .map(|set| set.profile.clone())
            .next()
            .unwrap_or_else(|| default_profile.clone())
    };
    let mut profiles = Vec::new();
    // Song title → (profile, old patch name → new patch id).
    let mut song_patch_ids: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for def in &defs {
        let song_patches: Vec<(&SongDef, &PatchDef)> = songs
            .iter()
            .filter(|song| profile_of(song).eq_ignore_ascii_case(&def.name))
            .flat_map(|song| song.patches.iter().map(move |p| (song, p)))
            .collect();
        let (profile, ids) = profile(def, &song_patches, &libs, captures_root(captures), &mut found, &mut report);
        for ((song, patch), id) in song_patches.iter().zip(ids) {
            song_patch_ids.entry(song.name.clone()).or_default().insert(patch.name.clone(), id);
        }
        profiles.push(profile);
    }
    let presets = presets(&libs, &mut found, &mut report);
    let module_presets = module_presets(&libs, captures_root(captures), &mut found, &mut report);
    for (song, _) in songs.iter().filter(|s| !s.patches.is_empty()).map(|s| (s, ())) {
        if !defs.iter().any(|d| d.name.eq_ignore_ascii_case(&profile_of(song))) {
            report.add(
                format!("song {}", song.name),
                format!("{} song patches", song.patches.len()),
                format!("their profile {:?} isn't in profiles/: not imported", profile_of(song)),
            );
        }
    }
    let default = profiles
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(&default_profile))
        .or(profiles.first());
    let cues = cues(&songs, &song_patch_ids, default, &mut report);
    let (songs_out, ids) = library_songs(&songs, &mut report);
    let setlists = setlists(&sets, &songs, &ids, &mut report);
    let controller = controller(&old.parse::<MidiMapDef>("midi.styx")?, &mut report);
    for binding in old.parse::<KeymapDef>("keymap.styx")?.bindings {
        report.add(
            "keymap.styx",
            format!("{} → {}", binding.keys, binding.action),
            "the new Signal has no keyboard shortcuts of its own: not imported",
        );
    }
    last_state(old.text("last-state.styx"), &mut report);
    let mut kept_captures = found;
    kept_captures.sort();
    Ok(Imported {
        profiles,
        presets,
        module_presets,
        captures: kept_captures,
        songs: songs_out,
        setlists,
        cues,
        controller,
        report,
    })
}

fn captures_root(captures: &str) -> &str {
    captures.trim_end_matches('/')
}

/// A slug: lowercase letters and digits, `-` between; never empty.
#[must_use]
pub fn slug(text: &str) -> String {
    song::slug(text).unwrap_or_else(|| "imported".to_owned())
}

/// `base`, or `base-2`, `base-3`… whichever `taken` hasn't.
fn unique(base: String, taken: &[String]) -> String {
    if !taken.contains(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken.contains(id))
        .expect("a free id")
}

fn colour(role: &str) -> &'static str {
    match role.to_lowercase().as_str() {
        "clean" => "#3b82f6",
        "crunch" => "#f59e0b",
        "drive" => "#f97316",
        "lead" => "#ef4444",
        "ambient" => "#8b5cf6",
        _ => "#64748b",
    }
}

/// A patch resolved and put on the new blocks.
fn patch(
    libs: &Libraries,
    def: &ProfileDef,
    p: &PatchDef,
    id: String,
    (captures_root, captures): (&str, &mut Vec<Capture>),
    report: &mut Report,
    place: &str,
) -> Patch {
    let flat = compose::flatten(libs, def, p, report, place);
    let chain_state = compose::chain_state(&flat, report, place);
    let lanes = convert::lanes(&flat, &chain_state, captures_root, captures, report, place);
    let mut chain = signal::Chain {
        name: p.name.clone(),
        inputs: 2,
        outputs: 2,
        macros: Vec::new(),
        lanes,
        bypass: false,
        macro_set: Default::default(),
    };
    // Old Signal's macro bar (`signal_performance::macros`), each knob then
    // where the patch kept it: old Signal's saved offsets from rest.
    chain.macros = signal_performance::macros::chain_macros(&chain);
    for at in &flat.macros {
        let moves = chain
            .macros
            .iter()
            .any(|m| m.name.eq_ignore_ascii_case(&at.id) && !m.targets.is_empty());
        if !moves || !signal_performance::macros::set_offset(&mut chain, &at.id, f64::from(at.value)) {
            report.add(
                place,
                format!("macro position {} {:+.2}", at.id, at.value),
                "no knob of that name moves anything in this patch: left at rest",
            );
        }
    }
    Patch {
        id: PatchId(id),
        name: p.name.clone(),
        chain,
        modules: Default::default(),
        variations: Default::default(),
    }
}

/// Profile `def` with `song_patches` (each in a stack of its song's own),
/// and the new id of each song patch, in order.
fn profile(
    def: &ProfileDef,
    song_patches: &[(&SongDef, &PatchDef)],
    libs: &Libraries,
    captures_root: &str,
    captures: &mut Vec<Capture>,
    report: &mut Report,
) -> (Profile, Vec<String>) {
    let here = format!("profile {}", def.name);
    let mut stacks: Vec<Stack> = Vec::new();
    let mut placed: Vec<String> = Vec::new();
    for s in &def.stacks {
        if s.patches.is_empty() {
            report.add(
                &here,
                format!("stack {:?} (no patches)", s.name),
                "an empty stack has nothing to play: left out",
            );
            continue;
        }
        if s.momentary || s.no_rotate {
            report.add(
                &here,
                format!("stack {:?} momentary {} no_rotate {}", s.name, s.momentary, s.no_rotate),
                "switch modes have no equivalent: a press plays the stack, again steps through it",
            );
        }
        let mut patches: Vec<Patch> = Vec::new();
        for name in &s.patches {
            let Some(p) = def.patches.iter().find(|p| p.name.eq_ignore_ascii_case(name)) else {
                report.add(
                    &here,
                    format!("stack {:?} patch {name:?}", s.name),
                    "no patch of that name in the profile: left out",
                );
                continue;
            };
            let taken: Vec<String> = patches.iter().map(|p| p.id.0.clone()).collect();
            let id = unique(slug(&p.name), &taken);
            patches.push(patch(
                libs,
                def,
                p,
                id,
                (captures_root, captures),
                report,
                &format!("{here} · patch {}", p.name),
            ));
            placed.push(p.name.to_lowercase());
        }
        let taken: Vec<String> = stacks.iter().map(|s| s.id.0.clone()).collect();
        stacks.push(Stack {
            id: StackId(unique(slug(&s.name), &taken)),
            name: s.name.clone(),
            colour: colour(&s.name).into(),
            patches,
            playing_patch: 0,
        });
    }
    let loose: Vec<&PatchDef> = def.patches.iter().filter(|p| !placed.contains(&p.name.to_lowercase())).collect();
    if !loose.is_empty() {
        let mut patches: Vec<Patch> = Vec::new();
        for p in loose {
            let taken: Vec<String> = patches.iter().map(|p| p.id.0.clone()).collect();
            let id = unique(slug(&p.name), &taken);
            patches.push(patch(
                libs,
                def,
                p,
                id,
                (captures_root, captures),
                report,
                &format!("{here} · patch {}", p.name),
            ));
        }
        let taken: Vec<String> = stacks.iter().map(|s| s.id.0.clone()).collect();
        stacks.push(Stack {
            id: StackId(unique("other".into(), &taken)),
            name: "Other".into(),
            colour: colour("").into(),
            patches,
            playing_patch: 0,
        });
    }
    // Each song's own patches: a stack per song, their ids unique in the
    // whole profile (the cue sheet finds a patch by its id anywhere).
    let mut song_ids = Vec::new();
    let mut by_song: Vec<(&SongDef, Vec<Patch>)> = Vec::new();
    for (song, p) in song_patches {
        let id = format!("{}--{}", slug(&song.name), slug(&p.name));
        let taken: Vec<String> = by_song.iter().flat_map(|(_, ps)| ps.iter().map(|p| p.id.0.clone())).collect();
        let id = unique(id, &taken);
        song_ids.push(id.clone());
        let made = patch(
            libs,
            def,
            p,
            id,
            (captures_root, captures),
            report,
            &format!("song {} · patch {}", song.name, p.name),
        );
        match by_song.iter_mut().find(|(s, _)| s.name == song.name) {
            Some((_, ps)) => ps.push(made),
            None => by_song.push((song, vec![made])),
        }
    }
    for (song, patches) in by_song {
        let taken: Vec<String> = stacks.iter().map(|s| s.id.0.clone()).collect();
        stacks.push(Stack {
            id: StackId(unique(format!("song-{}", slug(&song.name)), &taken)),
            name: format!("♪ {}", song.name),
            colour: "#14b8a6".into(),
            patches,
            playing_patch: 0,
        });
    }
    let on = |i: usize| stacks.get(i).map_or(Switch::Empty, |s| Switch::Stack(s.id.clone()));
    let toggle = |name: &str, block: &str| Switch::Toggle {
        name: name.into(),
        patch_block: block.into(),
    };
    let first = stacks.iter().find(|s| !s.patches.is_empty());
    let playing = def
        .patches
        .iter()
        .find(|p| !def.default_patch.is_empty() && p.name.eq_ignore_ascii_case(&def.default_patch))
        .and_then(|p| {
            stacks
                .iter()
                .find_map(|s| s.patches.iter().find(|x| x.name == p.name).map(|x| (s, x)))
        })
        .or_else(|| first.map(|s| (s, &s.patches[0])))
        .map_or(
            Playing {
                stack: StackId(String::new()),
                patch: PatchId(String::new()),
            },
            |(s, p)| Playing {
                stack: s.id.clone(),
                patch: p.id.clone(),
            },
        );
    let mut profile = Profile {
        name: def.name.clone(),
        switches: SwitchBank {
            // Old Signal's bank (its iPad's TouchSwitches): four stacks and
            // Tap Tempo under the feet; held, the fifth stack, the time FX
            // (the delay: a toggle is one block), the set's next song, the
            // boost and the tuner.
            main: [on(0), on(1), on(2), on(3), Switch::TapTempo],
            hold: [
                on(4),
                toggle("FX Toggle", "delay"),
                Switch::Song,
                toggle("Boost", "boost"),
                Switch::Tuner,
            ],
        },
        stacks,
        playing,
        tempo_bpm: 120.0,
        // Old Signal's guitar rig: the modules its chain was built of.
        layout: signal_performance::layout::guitar(),
    };
    let _ = profile.fill_in();
    (profile, song_ids)
}

/// The old block presets, amp snapshots and pedals as new block presets.
fn presets(libs: &Libraries, captures: &mut Vec<Capture>, report: &mut Report) -> Vec<NamedPreset> {
    let mut out: Vec<NamedPreset> = Vec::new();
    let mut put = |kind: &str, name: &str, preset: BlockPreset| {
        let base = convert::folder_name(name);
        let taken: Vec<String> = out.iter().filter(|p| p.kind == kind).map(|p| p.name.clone()).collect();
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) {
            name = format!("{base} ({n})");
            n += 1;
        }
        out.push(NamedPreset {
            kind: kind.into(),
            name,
            preset,
        });
    };
    for p in &libs.blocks {
        let place = format!("blocks.styx · {} preset {:?}", p.block_type, p.name);
        let params: BTreeMap<String, f32> = p.params.iter().map(|x| (x.param.clone(), x.value)).collect();
        let edited: Vec<String> = params.keys().cloned().collect();
        let Some((kind, mut values)) = convert::values(&p.block_type, &params, &edited, report, &place) else {
            report.add(
                &place,
                format!("{} preset", p.block_type),
                "no new block of that kind: not imported",
            );
            continue;
        };
        // One that sets nothing ("Delay Off") leaves the block as it was: the
        // values an old block without any is known by are not the preset's.
        if params.is_empty() {
            values.clear();
        }
        if p.target_gr_db.abs() > 1e-3 {
            report.add(
                &place,
                format!("target gain reduction {} dB", p.target_gr_db),
                "the post comp's dialled-in target has no equivalent: its threshold is kept as written",
            );
        }
        if !p.macros.is_empty() {
            report.add(&place, "macro responses", "old macro response curves have no equivalent");
        }
        put(
            kind,
            &p.name,
            BlockPreset {
                params: values,
                bypass: p.bypass,
            },
        );
    }
    // Amps and pedals: their captures, and their levels as `nam` presets.
    for m in libs.modules.iter().filter(|m| m.module.eq_ignore_ascii_case("Amp")) {
        for s in &m.snapshots {
            for (nam, cab, level) in [(&s.nam, &s.cab, s.level_db), (&s.nam2, &s.cab2, s.level2_db)] {
                if nam.is_empty() {
                    continue;
                }
                let c = Capture::of(nam, &m.name);
                if !captures.contains(&c) {
                    captures.push(c);
                }
                if !cab.is_empty() {
                    let c = Capture::of(cab, &m.name);
                    if !captures.contains(&c) {
                        captures.push(c);
                    }
                }
                put(
                    "nam",
                    &format!("{} · {}", m.name, s.name),
                    BlockPreset {
                        params: BTreeMap::from([("input_db".into(), 0.0), ("output_db".into(), f64::from(level))]),
                        bypass: false,
                    },
                );
            }
        }
    }
    for d in &libs.drives {
        for o in &d.options {
            let c = Capture::of(&o.nam, &d.name);
            if !captures.contains(&c) {
                captures.push(c);
            }
            put(
                "nam",
                &format!("{} · {}", d.name, o.name),
                BlockPreset {
                    params: BTreeMap::from([("input_db".into(), 0.0), ("output_db".into(), f64::from(o.level_db))]),
                    bypass: false,
                },
            );
        }
    }
    out
}

/// Every module preset's snapshots, every Core's and every tone, as
/// module presets (`Time`, `Drive`, `Amp`…, `Core`, `Tone`): the blocks
/// each sets, named `<preset> · <snapshot>` (a tone by its own name).
fn module_presets(libs: &Libraries, captures_root: &str, captures: &mut Vec<Capture>, report: &mut Report) -> Vec<NamedModulePreset> {
    let mut out: Vec<NamedModulePreset> = Vec::new();
    let mut put = |module: &str, name: &str, flat: &compose::Flat, report: &mut Report, place: &str| {
        let chain = compose::chain_state(flat, report, place);
        let blocks = convert::module_blocks(flat, &chain, captures_root, captures, report, place);
        if blocks.is_empty() {
            report.add(
                place,
                format!("{module} preset {name:?}"),
                "it sets nothing a new block has: not written",
            );
            return;
        }
        let base = convert::folder_name(name);
        let taken: Vec<String> = out.iter().filter(|p| p.module == module).map(|p| p.name.clone()).collect();
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) {
            name = format!("{base} ({n})");
            n += 1;
        }
        out.push(NamedModulePreset {
            module: convert::folder_name(module),
            name,
            preset: ModulePreset { blocks },
        });
    };
    for m in &libs.modules {
        for s in &m.snapshots {
            let place = format!("modules.styx · {} {:?} · {:?}", m.module, m.name, s.name);
            let flat = compose::module_flat(libs, &m.module, &m.name, &s.name, report, &place);
            put(&m.module, &format!("{} · {}", m.name, s.name), &flat, report, &place);
        }
    }
    let none = ProfileDef::default();
    for c in &libs.cores {
        for s in &c.snapshots {
            let place = format!("presets.styx · Core {:?} · {:?}", c.name, s.name);
            let patch = PatchDef {
                name: s.name.clone(),
                rig_preset: c.name.clone(),
                snapshot: s.name.clone(),
                ..PatchDef::default()
            };
            let flat = compose::flatten(libs, &none, &patch, report, &place);
            put("Core", &format!("{} · {}", c.name, s.name), &flat, report, &place);
        }
    }
    for t in &libs.tones {
        let place = format!("tones.styx · tone {:?}", t.name);
        let patch = PatchDef {
            name: t.name.clone(),
            tone: t.name.clone(),
            ..PatchDef::default()
        };
        let flat = compose::flatten(libs, &none, &patch, report, &place);
        put("Tone", &t.name, &flat, report, &place);
    }
    out
}

/// The cue sheet: each song with parts, the patch each part recalls.
fn cues(
    songs: &[SongDef],
    song_patch_ids: &BTreeMap<String, BTreeMap<String, String>>,
    profile: Option<&Profile>,
    report: &mut Report,
) -> CueSheet {
    let mut sheet = CueSheet::default();
    for song in songs {
        let place = format!("song {}", song.name);
        let own = song_patch_ids.get(&song.name);
        let find = |name: &str| -> Option<String> {
            if name.is_empty() {
                return None;
            }
            own.and_then(|ids| ids.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, id)| id.clone()))
                .or_else(|| {
                    profile.and_then(|p| {
                        p.stacks
                            .iter()
                            .flat_map(|s| &s.patches)
                            .find(|x| x.name.eq_ignore_ascii_case(name))
                            .map(|x| x.id.0.clone())
                    })
                })
        };
        let parts: Vec<String> = if song.parts.is_empty() {
            song.part_recalls.iter().map(|r| r.part.clone()).collect()
        } else {
            song.parts.clone()
        };
        let mut list = Vec::new();
        for part in &parts {
            let recall = song.part_recalls.iter().find(|r| r.part.eq_ignore_ascii_case(part));
            let mut wanted = recall.map(|r| r.patch.clone()).unwrap_or_default();
            if let Some(of) = recall.map(|r| r.repeat_of.as_str()).filter(|r| wanted.is_empty() && !r.is_empty()) {
                wanted = song
                    .part_recalls
                    .iter()
                    .find(|r| r.part.eq_ignore_ascii_case(of))
                    .map(|r| r.patch.clone())
                    .unwrap_or_default();
            }
            if let Some(r) = recall {
                let mut extra = Vec::new();
                if !r.overrides.is_empty() {
                    extra.push(format!("{} edits", r.overrides.len()));
                }
                if !r.stack_defaults.is_empty() {
                    extra.push(format!(
                        "stack patches {:?}",
                        r.stack_defaults
                            .iter()
                            .map(|s| format!("{}: {:?}", s.stack, s.patches))
                            .collect::<Vec<_>>()
                    ));
                }
                if r.profile_switches {
                    extra.push("profile switches".into());
                }
                if !r.switch_actions.is_empty() {
                    extra.push(format!(
                        "switch actions {:?}",
                        r.switch_actions
                            .iter()
                            .map(|a| format!("{}={}", a.switch, a.action))
                            .collect::<Vec<_>>()
                    ));
                }
                if !r.preset.is_empty() {
                    extra.push(format!("preset {:?}", r.preset));
                }
                if !r.stack.is_empty() {
                    extra.push(format!("stack {:?}", r.stack));
                }
                if !extra.is_empty() {
                    report.add(
                        &place,
                        format!("part {part:?}: {}", extra.join(", ")),
                        "a part's own edits, stack layouts and switch actions have no equivalent: the part plays its patch as it is",
                    );
                }
            }
            let patch = match find(&wanted) {
                Some(id) => id,
                None if wanted.is_empty() => String::new(),
                None => {
                    report.add(
                        &place,
                        format!("part {part:?} patch {wanted:?}"),
                        "no patch of that name in the profile or the song: the cue names it, and changes nothing until one exists",
                    );
                    wanted.clone()
                }
            };
            list.push(Cue {
                section: part.clone(),
                patch,
                alternate: None,
            });
        }
        // A song with nothing recalled has no cues worth writing.
        if list.iter().any(|c| !c.patch.is_empty()) {
            sheet.songs.insert(song.name.clone(), list);
        } else if !list.is_empty() {
            report.add(
                &place,
                format!("{} parts, none recalling a patch", list.len()),
                "nothing to cue: no cue sheet entry",
            );
        }
        let mut extra = Vec::new();
        if !song.stack_defaults.is_empty() {
            extra.push(format!(
                "stack patches {:?}",
                song.stack_defaults
                    .iter()
                    .map(|s| format!(
                        "{}: {:?}",
                        s.stack,
                        if s.patches.is_empty() {
                            vec![s.patch.clone()]
                        } else {
                            s.patches.clone()
                        }
                    ))
                    .collect::<Vec<_>>()
            ));
        }
        if !song.start_part.is_empty() || !song.start_patch.is_empty() {
            extra.push(format!("starts at part {:?} patch {:?}", song.start_part, song.start_patch));
        }
        if song.stack != 0 {
            extra.push(format!("starting stack {}", song.stack));
        }
        if !song.switch_actions.is_empty() {
            extra.push(format!(
                "switch actions {:?}",
                song.switch_actions
                    .iter()
                    .map(|a| format!("{}={}", a.switch, a.action))
                    .collect::<Vec<_>>()
            ));
        }
        for o in &song.patch_overrides {
            extra.push(format!("{} edits to patch {:?}", o.overrides.len(), o.patch));
        }
        for v in &song.patch_versions {
            extra.push(format!("its own version of patch {:?} ({})", v.patch.name, v.profile));
        }
        if !extra.is_empty() {
            report.add(&place, extra.join(", "), "a song's own stack layout, start, switch actions and edits to profile patches have no equivalent: not imported (its own patches are, in its ♪ stack)");
        }
    }
    sheet
}

fn key(text: &str) -> Option<song_key::Key> {
    let t = text.trim();
    let (root, minor) = match t.strip_suffix('m') {
        Some(root) if !root.is_empty() => (root, true),
        _ => (t, false),
    };
    let (root, sharps) = song_key::Key::parse_root(root)?;
    Some(song_key::Key { root, minor, sharps })
}

/// The songs as library songs (no session: Signal's own library), and
/// each old name's new id.
fn library_songs(songs: &[SongDef], report: &mut Report) -> (Vec<song::Song>, BTreeMap<String, song::SongId>) {
    let mut out: Vec<song::Song> = Vec::new();
    let mut ids = BTreeMap::new();
    for s in songs {
        let taken: Vec<String> = out.iter().map(|x| x.id.0.clone()).collect();
        let id = song::SongId(unique(slug(&s.name), &taken));
        if !s.key.trim().is_empty() && key(&s.key).is_none() {
            report.add(format!("song {}", s.name), format!("key {:?}", s.key), "not a key: left unset");
        }
        ids.insert(s.name.to_lowercase(), id.clone());
        out.push(song::Song {
            id,
            title: s.name.clone(),
            artist: None,
            writers: Vec::new(),
            ccli: None,
            session: None,
            arrangements: Vec::new(),
            key: key(&s.key),
            tempo: (s.bpm > 0).then_some(f64::from(s.bpm)),
            length: None,
            tags: Vec::new(),
            stage: None,
            energy: 0,
            colour: None,
            notes: String::new(),
            chart: None,
            parts: Vec::new(),
        });
    }
    (out, ids)
}

fn date(text: &str) -> Option<setlist::Date> {
    let mut parts = text.trim().splitn(3, '-');
    let date = setlist::Date {
        year: parts.next()?.parse().ok()?,
        month: parts.next()?.parse().ok()?,
        day: parts.next()?.parse().ok()?,
    };
    date.is_valid().then_some(date)
}

fn setlists(
    sets: &[old::SetlistDef],
    songs: &[SongDef],
    ids: &BTreeMap<String, song::SongId>,
    report: &mut Report,
) -> Vec<setlist::Setlist> {
    let mut out: Vec<setlist::Setlist> = Vec::new();
    for set in sets {
        let place = format!("setlist {}", set.name);
        let taken: Vec<String> = out.iter().map(|s| s.id.0.clone()).collect();
        let id = setlist::SetlistId(unique(slug(&set.name), &taken));
        if !set.profile.is_empty() {
            report.add(&place, format!("profile {:?}", set.profile), "a set's own profile has no equivalent: Signal plays the profile it was opened with (its songs' patches are in that profile's ♪ stacks)");
        }
        if !set.event.is_empty() {
            report.add(
                &place,
                format!("event {:?}", set.event),
                "an old event name isn't an event file: kept in the set's notes",
            );
        }
        if !set.date.is_empty() && date(&set.date).is_none() {
            report.add(&place, format!("date {:?}", set.date), "not a date: left unset");
        }
        let mut entries = Vec::new();
        for (n, e) in set.entries.iter().enumerate() {
            let Some(song) = ids.get(&e.song.to_lowercase()) else {
                report.add(&place, format!("song {:?}", e.song), "not in songs.styx: left out of the set");
                continue;
            };
            let old = songs.iter().find(|s| s.name.eq_ignore_ascii_case(&e.song));
            let own_key = old.and_then(|s| key(&s.key));
            let own_bpm = old.map_or(0, |s| s.bpm);
            if !e.start.is_empty() {
                report.add(
                    &place,
                    format!("song {:?} starts at {:?}", e.song, e.start),
                    "an entry's start part has no equivalent",
                );
            }
            entries.push(setlist::Entry {
                id: setlist::EntryId(n as u64 + 1),
                piece: setlist::Piece::Song {
                    song: song.clone(),
                    title: old.map_or_else(|| e.song.clone(), |s| s.name.clone()),
                    artist: None,
                    arrangement: None,
                    key: key(&e.key).filter(|k| Some(*k) != own_key),
                    tempo: (e.bpm > 0 && e.bpm != own_bpm).then_some(f64::from(e.bpm)),
                    part: None,
                    plan: setlist::SongPlan::default(),
                },
                notes: String::new(),
                colour: None,
                transition: setlist::Transition::Stop,
            });
        }
        let notes = [("event", &set.event), ("title", &set.title)]
            .iter()
            .filter(|(_, v)| !v.is_empty() && **v != set.name)
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\n");
        out.push(setlist::Setlist {
            id,
            name: set.name.clone(),
            details: setlist::Details {
                date: date(&set.date),
                notes,
                ..setlist::Details::default()
            },
            entries,
        });
    }
    out
}

/// Old `midi.styx` as a controller: the tap notes and CCs press the main
/// row, the direct CCs the hold row.
fn controller(midi: &MidiMapDef, report: &mut Report) -> Controller {
    let mut bindings = Vec::new();
    let byte = |n: u32| u8::try_from(n).ok().filter(|n| *n < 128);
    for (i, n) in midi.tap_notes.iter().enumerate().filter(|(i, _)| *i < signal_performance::SWITCHES) {
        if let Some(note) = byte(*n) {
            bindings.push(Binding {
                trigger: Trigger::Note { note },
                switch: i,
                hold: false,
            });
        }
    }
    for (i, c) in midi.tap_ccs.iter().enumerate().filter(|(i, _)| *i < signal_performance::SWITCHES) {
        if let Some(cc) = byte(*c) {
            bindings.push(Binding {
                trigger: Trigger::ControlChange { cc, any: true },
                switch: i,
                hold: false,
            });
        }
    }
    for d in &midi.direct {
        match (
            byte(d.cc),
            usize::try_from(d.slot).ok().filter(|s| *s < signal_performance::SWITCHES),
        ) {
            (Some(cc), Some(switch)) => bindings.push(Binding {
                trigger: Trigger::ControlChange { cc, any: true },
                switch,
                hold: true,
            }),
            _ => report.add(
                "midi.styx",
                format!("direct CC {} → slot {}", d.cc, d.slot),
                "out of range: not imported",
            ),
        }
    }
    report.add(
        "midi.styx",
        "tap or hold told apart by timing on the tap notes and CCs",
        "the setup's controller presses a switch per message: the cue sheet's pedal (the AIRSTEP, by name) does tap and hold; the controller is written beside the report, not into setup.json",
    );
    Controller {
        port: if midi.led_output.is_empty() {
            "AIRSTEP".into()
        } else {
            midi.led_output.clone()
        },
        channel: 0,
        bindings,
    }
}

/// What old `last-state.styx` held that a setting would carry.
fn last_state(text: &str, report: &mut Report) {
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (k, v) = line.split_once(' ').unwrap_or((line, ""));
        if matches!(
            k,
            "master_trim_db" | "phones_volume" | "phones_guitar" | "phones_mix" | "main_mute" | "perform_mode" | "profile"
        ) {
            report.add(
                "last-state.styx",
                format!("{k} {v}"),
                "the old app's last state has no equivalent: not imported",
            );
        }
    }
}

/// `imported` merged into `existing` without clobbering: a song the sheet
/// already has keeps its cues unless they're what the last import
/// (`previous`) wrote; returns the sheet and the titles kept as they were.
#[must_use]
pub fn merge_cues(existing: &CueSheet, previous: Option<&CueSheet>, imported: &CueSheet) -> (CueSheet, Vec<String>) {
    let mut out = existing.clone();
    let mut kept = Vec::new();
    for (title, cues) in &imported.songs {
        match existing.songs.get(title) {
            None => {
                out.songs.insert(title.clone(), cues.clone());
            }
            Some(now) if now == cues => {}
            Some(now) if previous.and_then(|p| p.songs.get(title)) == Some(now) => {
                out.songs.insert(title.clone(), cues.clone());
            }
            Some(_) => kept.push(title.clone()),
        }
    }
    (out, kept)
}

#[cfg(test)]
mod tests;
