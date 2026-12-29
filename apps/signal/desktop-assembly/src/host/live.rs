//! The window's answers to agents (`signal_live.*`): each asked action
//! checked by its rule ([`signal_live::LiveAction::check`]) against what
//! the window shows, then done the way the screen and the pedal do it.
//! Answered on the window's thread, from its tick.

use std::sync::Arc;

use serde_json::{Value, json};
use signal_live::{At, Checked, LiveAction, LiveError, PatchName, Rig, Window};
use signal_pages::{RigNow, SignalHost};
use signal_performance::{KeyboardsHeard, LiveRig, PatchId, PerformAction, Profile, ProfileDocument as _, RigError, StackId, patch_id};

use signal_cues::CueEdit;

use super::{Desktop, Links, Place, State, save_sheet, sheet_to_edit};
use crate::agents::{Agents, Ask};
use signal_cues::Spot;

/// A patch of the profile: as an agent names it, and as the rig plays it.
struct Named {
    name: PatchName,
    stack: StackId,
    patch: PatchId,
}

fn named(profile: &Profile) -> Vec<Named> {
    profile
        .stacks
        .iter()
        .flat_map(|stack| {
            stack.patches.iter().map(|patch| Named {
                name: PatchName {
                    stack: stack.name.clone(),
                    id: patch_id(&stack.id.0, &patch.id.0),
                    name: patch.name.clone(),
                },
                stack: stack.id.clone(),
                patch: patch.id.clone(),
            })
        })
        .collect()
}

/// The MIDI inputs of the rig that plays, none when it has none here.
fn keyboards(state: &State) -> KeyboardsHeard {
    Desktop::live_rig(state).and_then(|rig| rig.keyboards()).unwrap_or_default()
}

fn cues_of(sheet: &signal_cues::CueSheet, title: &str) -> Vec<signal_live::Cue> {
    sheet
        .cues(title)
        .iter()
        .map(|cue| signal_live::Cue {
            section: cue.section.clone(),
            patch: cue.patch.clone(),
            alternate: cue.alternate.as_ref().map(|rule| signal_live::Alternate {
                every: rule.every,
                with: rule.with.clone(),
            }),
        })
        .collect()
}

/// Profile `profile` checked for a show: each patch's links, captures
/// playing, output level and what's wrong ([`signal_cues::check`]).
fn check_answer(profile: &Profile) -> Value {
    let patches: Vec<Value> = profile
        .stacks
        .iter()
        .flat_map(|stack| stack.patches.iter().map(move |patch| (stack, patch)))
        .map(|(stack, patch)| {
            let captures: Vec<String> = patch
                .chain
                .lanes
                .iter()
                .flat_map(|lane| &lane.blocks)
                .filter(|block| !block.bypass && block.kind == signal::BlockKind::Signal("nam".to_owned()))
                .map(|block| format!("{}: {}", block.id, block.name))
                .collect();
            json!({
                "stack": stack.name,
                "patch": patch.name,
                "links": patch.modules.iter().map(|link| format!("{}/{}", link.module, link.preset)).collect::<Vec<_>>(),
                "captures": captures,
                "gain_db": patch.chain.lanes.last().map_or(0.0, |lane| lane.gain_db),
                "problems": signal_cues::check(&patch.chain),
            })
        })
        .collect();
    let problems = patches
        .iter()
        .filter(|each| each["problems"].as_array().is_some_and(|found| !found.is_empty()))
        .count();
    json!({ "profile": profile.name, "patches": patches, "patches_with_problems": problems })
}

/// A profile with nothing in it yet, named `name`.
fn empty_profile(name: &str) -> Profile {
    Profile {
        name: name.to_owned(),
        stacks: Vec::new(),
        switches: signal_performance::SwitchBank {
            main: Default::default(),
            hold: Default::default(),
        },
        playing: signal_performance::Playing {
            stack: StackId(String::new()),
            patch: PatchId(String::new()),
        },
        tempo_bpm: 120.0,
        layout: Vec::new(),
    }
}

/// Patch `wanted` (its name, own id or `stack/patch`) of `profile`'s, its chain.
/// The colour a stack an agent makes is given when it names none.
const NEW_STACK_COLOUR: &str = "#64748b";

/// An agent's `ask` of `profile`, its stacks and patches named by name or
/// id, as the profile's edit (by ids).
fn stack_edit(profile: &Profile, ask: &signal_live::StackEdit) -> Result<signal_performance::ProfileEdit, String> {
    use signal_live::StackEdit as Wanted;
    use signal_performance::{PatchFrom, ProfileEdit as Edit};
    let stack = |name: &str| {
        stack_named(profile, name)
            .map(|s| s.id.clone())
            .ok_or_else(|| format!("no stack {name}"))
    };
    let patch = |in_stack: &str, name: &str| {
        let s = stack_named(profile, in_stack).ok_or_else(|| format!("no stack {in_stack}"))?;
        s.patches
            .iter()
            .find(|p| is_named(&p.name, &p.id.0, name))
            .map(|p| p.id.clone())
            .ok_or_else(|| format!("stack {in_stack} has no patch {name}"))
    };
    Ok(match ask {
        Wanted::RenameProfile { name } => Edit::RenameProfile { name: name.clone() },
        Wanted::NewStack { name, colour } => Edit::NewStack {
            name: name.clone(),
            colour: colour.clone().unwrap_or_else(|| NEW_STACK_COLOUR.to_owned()),
            from: PatchFrom::Empty,
        },
        Wanted::RenameStack { stack: s, name } => Edit::RenameStack {
            stack: stack(s)?,
            name: name.clone(),
        },
        Wanted::DuplicateStack { stack: s, name } => Edit::DuplicateStack {
            stack: stack(s)?,
            name: name.clone(),
        },
        Wanted::DeleteStack { stack: s } => Edit::DeleteStack { stack: stack(s)? },
        Wanted::MoveStack { stack: s, to } => Edit::MoveStack { stack: stack(s)?, to: *to },
        Wanted::NewPatch { stack: s, name, copy_of } => {
            let from = match copy_of {
                None => PatchFrom::Empty,
                Some(of) => {
                    let (in_stack, p) = of.split_once('/').unwrap_or((s.as_str(), of.as_str()));
                    PatchFrom::Copy {
                        stack: stack(in_stack)?,
                        patch: patch(in_stack, p)?,
                    }
                }
            };
            Edit::NewPatch {
                stack: stack(s)?,
                name: name.clone(),
                from,
            }
        }
        Wanted::RenamePatch { stack: s, patch: p, name } => Edit::RenamePatch {
            stack: stack(s)?,
            patch: patch(s, p)?,
            name: name.clone(),
        },
        Wanted::DeletePatch { stack: s, patch: p } => Edit::DeletePatch {
            stack: stack(s)?,
            patch: patch(s, p)?,
        },
        Wanted::MovePatch {
            stack: s,
            patch: p,
            into,
            to,
            copy,
        } => Edit::MovePatch {
            stack: stack(s)?,
            patch: patch(s, p)?,
            into: stack(into)?,
            to: *to,
            copy: *copy,
        },
        Wanted::OpensOn { stack: s, patch: p } => Edit::OpensOn {
            stack: stack(s)?,
            patch: patch(s, p)?,
        },
    })
}

/// The stack `name` names (its name or its id, case aside).
fn stack_named<'a>(profile: &'a Profile, name: &str) -> Option<&'a signal_performance::Stack> {
    profile.stacks.iter().find(|s| is_named(&s.name, &s.id.0, name))
}

fn is_named(name: &str, id: &str, wanted: &str) -> bool {
    let wanted = wanted.trim();
    name.eq_ignore_ascii_case(wanted) || id.eq_ignore_ascii_case(wanted)
}

fn find_in(profile: &Profile, wanted: &str) -> Option<signal::Chain> {
    let wanted = wanted.trim();
    profile.stacks.iter().find_map(|stack| {
        stack
            .patches
            .iter()
            .find(|patch| {
                patch.name.eq_ignore_ascii_case(wanted)
                    || patch.id.0.eq_ignore_ascii_case(wanted)
                    || patch_id(&stack.id.0, &patch.id.0).eq_ignore_ascii_case(wanted)
            })
            .map(|patch| patch.chain.clone())
    })
}

/// `text` as an id: lower case, runs of anything else a dash.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// `name` as an id none has yet (`taken`), counted on when one does;
/// `else_` for a name with no letters.
fn free_slug(name: &str, else_: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = Some(slug(name)).filter(|id| !id.is_empty()).unwrap_or_else(|| else_.to_owned());
    if !taken(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).expect("a free id")
}

/// Patch `name` playing `chain` on stack `stack` of `profile` (the stack
/// made when there's none, a patch of that name replaced).
fn put_patch(
    profile: &mut Profile,
    stack: &str,
    name: &str,
    chain: signal::Chain,
    colour: Option<&str>,
    modules: Vec<signal_performance::presets::ModuleLink>,
) {
    let at = match profile
        .stacks
        .iter()
        .position(|each| each.name.eq_ignore_ascii_case(stack) || each.id.0.eq_ignore_ascii_case(stack))
    {
        Some(at) => at,
        None => {
            let id = free_slug(stack, "stack", |id| profile.stacks.iter().any(|each| each.id.0 == id));
            profile.stacks.push(signal_performance::Stack {
                id: StackId(id),
                name: stack.to_owned(),
                colour: colour.unwrap_or("#64748b").to_owned(),
                patches: Vec::new(),
                playing_patch: 0,
            });
            profile.stacks.len() - 1
        }
    };
    let own = &mut profile.stacks[at];
    let here = own.patches.iter().position(|each| each.name.eq_ignore_ascii_case(name));
    // A replaced one keeps its id, the cues' and songs' name for it; a new
    // one's is its own: two of an id are a rig that doesn't open again.
    let id = match here {
        Some(at) => own.patches[at].id.clone(),
        None => PatchId(free_slug(name, "patch", |id| own.patches.iter().any(|each| each.id.0 == id))),
    };
    if let Some(colour) = colour {
        own.colour = colour.to_owned();
    }
    let patch = signal_performance::Patch {
        modules,
        variations: Default::default(),
        id,
        name: name.to_owned(),
        chain: signal::Chain {
            name: name.to_owned(),
            ..chain
        },
    };
    match here {
        Some(at) => own.patches[at] = patch,
        None => own.patches.push(patch),
    }
}

/// The file at `path` copied beside it before it's written over.
fn kept_beside(path: &std::path::Path) -> Result<(), LiveError> {
    std::fs::copy(path, signal_performance_store::backup(path))
        .map(|_| ())
        .map_err(|why| LiveError::NotSaved {
            why: format!("{} couldn't be kept first: {why}", path.display()),
        })
}

/// A footswitch of `profile` as words say it.
fn switch_of(profile: &Profile, words: &str) -> Result<signal_performance::Switch, LiveError> {
    use signal_live::SwitchSays;
    use signal_performance::Switch;
    Ok(match signal_live::switch_says(words)? {
        SwitchSays::Empty => Switch::Empty,
        SwitchSays::Tap => Switch::TapTempo,
        SwitchSays::Tuner => Switch::Tuner,
        SwitchSays::Song => Switch::Song,
        SwitchSays::Toggle { name, block } => Switch::Toggle { name, patch_block: block },
        SwitchSays::Stack(name) => {
            let stack = profile
                .stacks
                .iter()
                .find(|each| each.name.eq_ignore_ascii_case(&name) || each.id.0.eq_ignore_ascii_case(&name))
                .ok_or_else(|| LiveError::BadProfile {
                    why: format!(
                        "no stack {name}; its stacks: {}",
                        profile.stacks.iter().map(|each| each.name.as_str()).collect::<Vec<_>>().join(", ")
                    ),
                })?;
            Switch::Stack(stack.id.clone())
        }
    })
}

/// `profile`'s patch playing one it has (its first, when it had none).
fn settle(profile: &mut Profile) {
    let has = profile
        .stacks
        .iter()
        .any(|stack| stack.id == profile.playing.stack && stack.patches.iter().any(|patch| patch.id == profile.playing.patch));
    if !has && let Some(stack) = profile.stacks.iter().find(|stack| !stack.patches.is_empty()) {
        profile.playing = signal_performance::Playing {
            stack: stack.id.clone(),
            patch: stack.patches[0].id.clone(),
        };
    }
}

/// The tempo the synced delays play at, and where it came from.
fn tempo_words(tempo: Option<&super::TempoNow>) -> Value {
    match tempo {
        Some(tempo) => json!({ "bpm": (tempo.bpm * 100.0).round() / 100.0, "source": tempo.source }),
        None => json!({ "bpm": Value::Null, "source": "no song placed yet: the delays play their own times" }),
    }
}

fn own_alternate(rule: signal_live::Alternate) -> signal_cues::Alternate {
    signal_cues::Alternate {
        every: rule.every,
        with: rule.with,
    }
}

/// Auto patches in words: on or off, what holds the patch (`manual`: the
/// patch played by hand; `resumed`: back on, waiting for the next change
/// point), the change point's patch now.
fn auto_words(auto: &signal_cues::AutoPatches) -> Value {
    let held = match auto.held() {
        Some(signal_cues::Hold::Manual(patch)) => json!({ "held": "manual", "patch": patch }),
        Some(signal_cues::Hold::Resumed) => json!({ "held": "resumed" }),
        None => Value::Null,
    };
    json!({ "on": auto.on(), "held": held, "change_point_patch": auto.current() })
}

impl Desktop {
    /// Agents' side of the window: asked from any thread, answered on its
    /// tick.
    #[must_use]
    pub fn agents(&self) -> Agents {
        self.agents.clone()
    }

    /// Everything agents asked since the last tick, answered.
    pub(super) fn answer_agents(&self) {
        let asked: Vec<Ask> = self.asked.try_iter().collect();
        for each in asked {
            let answer = self.live_action(&each.action);
            match &answer {
                Ok(_) => tracing::info!(action = ?each.action, "signal: an agent's action"),
                Err(why) => tracing::info!(action = ?each.action, %why, "signal: an agent's action refused"),
            }
            // An agent that stopped waiting is nothing to report.
            let _ = each.answer.send(answer);
        }
    }

    fn rig_now(&self) -> Rig {
        match SignalHost::rig(self) {
            RigNow::Playing { profile, device } => Rig::Playing { profile, device },
            RigNow::Asked | RigNow::Loading { .. } => Rig::Asked,
            RigNow::None { failed } => Rig::Unloaded { failed },
        }
    }

    /// The profile playing (here or on the device), else the one Load plays.
    fn profile_now(&self) -> Profile {
        let state = self.state.borrow();
        if let Some(open) = state.tabs.active() {
            return open.copy.now();
        }
        if let Links::Controller { dial, .. } = &state.links
            && let Some((_, value)) = dial.linked()
            && let Ok(profile) = serde_json::from_value::<Profile>(value)
        {
            return profile;
        }
        drop(state);
        self.library_profile()
    }

    /// The rig that plays: this machine's, or the device's a controller holds.
    pub(super) fn live_rig(state: &State) -> Option<Arc<dyn LiveRig>> {
        if let Some(playing) = state.tabs.playing() {
            return Some(playing.rig.clone());
        }
        match &state.links {
            Links::Controller { dial, .. } => dial.linked().map(|(linked, _)| linked as Arc<dyn LiveRig>),
            Links::None | Links::Device { .. } => None,
        }
    }

    /// `action` checked and done.
    fn live_action(&self, action: &LiveAction) -> Result<Value, LiveError> {
        let profile = self.profile_now();
        let patches = named(&profile);
        let names: Vec<PatchName> = patches.iter().map(|each| each.name.clone()).collect();
        let rig = self.rig_now();
        let macros: Vec<String> = profile.playing_patch().chain.macros.iter().map(|knob| knob.name.clone()).collect();
        let interfaces: Vec<String> = match action {
            LiveAction::PlayThrough { .. } => SignalHost::interfaces(self).into_iter().map(|(name, _)| name).collect(),
            _ => Vec::new(),
        };
        let checked = {
            let state = self.state.borrow();
            let ports: Vec<String> = keyboards(&state).ports.into_iter().map(|(name, _)| name).collect();
            let songs: Vec<String> = state.songs.iter().map(|(_, title)| title.clone()).collect();
            let window = Window {
                songs: &songs,
                at: state.place.map(|at| At {
                    song: at.song,
                    cue: at.cue,
                }),
                rig: &rig,
                patches: &names,
                macros: &macros,
                ports: &ports,
                interfaces: &interfaces,
            };
            action.check(window, &|title| cues_of(&state.sheet, title))?
        };
        match checked {
            Checked::Read => {}
            Checked::Profile(None) => return Ok(self.profile_answer(&profile, &patches)),
            Checked::Profile(Some(name)) => {
                let other = self.profile_named(&name)?;
                return Ok(self.profile_answer(&other, &named(&other)));
            }
            Checked::EditProfile(edit) => return self.edit_profile(&edit),
            Checked::Rig(name) => {
                self.profile_named(&name)?;
                SignalHost::load_rig(self, &name);
            }
            Checked::Cues(song) => return Ok(self.cues_answer(song)),
            Checked::Overrides { song, scene, change } => {
                return self.song_override(song, scene.map(|at| patches[at].name.id.clone()), &change);
            }
            Checked::Changes(song) => return Ok(self.changes_answer(song)),
            Checked::Tempo => return Ok(self.tempo_answer()),
            Checked::Song(song) => self.go(Place { song, cue: 0 }),
            Checked::Section(at) => self.go(Place {
                song: at.song,
                cue: at.cue,
            }),
            Checked::Step { back } => {
                let mut state = self.state.borrow_mut();
                self.step_section(&mut state, !back);
                Self::play_place(&state);
            }
            Checked::Patch(at) => {
                let patch = &patches[at];
                self.pedal.act(PerformAction::PlayPatch {
                    stack: patch.stack.clone(),
                    patch: patch.patch.clone(),
                });
                if let Some(rig) = Self::live_rig(&self.state.borrow()) {
                    rig.play(&patch.name.id);
                }
            }
            Checked::Load => {
                SignalHost::load(self, true);
                if let Rig::Unloaded { failed: Some(why) } = self.rig_now() {
                    return Err(LiveError::RigFailed { why });
                }
            }
            Checked::Unload => SignalHost::load(self, false),
            Checked::PlayFrom { port, on } => {
                let rig = Self::live_rig(&self.state.borrow()).ok_or(LiveError::NoRig)?;
                rig.play_from(&port, on).map_err(|why| match why {
                    RigError::NotSaved { why } => LiveError::NotSaved { why },
                    other => LiveError::NotSaved { why: other.to_string() },
                })?;
                let mut state = self.state_answer();
                // The ports are opened and closed in their own time.
                for each in state["keyboards"].as_array_mut().into_iter().flatten() {
                    if each["port"] == port.as_str() {
                        each["on"] = on.into();
                    }
                }
                return Ok(state);
            }
            Checked::Interfaces => return Ok(self.interfaces_answer()),
            Checked::PlayThrough(interface) => {
                SignalHost::play_through(self, &interface).map_err(|why| LiveError::NotSaved { why })?;
                return Ok(self.interfaces_answer());
            }
            Checked::Auto { on, now } => {
                if now {
                    SignalHost::set_auto_patches(self, true, true);
                } else if let Some(on) = on {
                    SignalHost::set_auto_patches(self, on, false);
                }
                return Ok(self.auto_answer());
            }
            Checked::SetCues { song, edit, cues } => {
                self.save_song_cues(song, edit.as_ref(), cues)?;
                return Ok(self.cues_answer(song));
            }
            Checked::Macros => return Ok(Self::macros_answer(&profile)),
            Checked::Macro(at, value) => return Ok(Self::macros_answer(&self.turn_macro(profile, &macros[at], value))),
        }
        Ok(self.state_answer())
    }

    /// Module `module`'s preset `preset` from Signal's library.
    fn module_preset(&self, module: &str, preset: &str) -> Result<signal_performance::presets::ModulePreset, LiveError> {
        signal_performance_store::presets::read(&self.home.join("presets").join("modules"), module.trim(), preset.trim()).map_err(|why| {
            LiveError::BadProfile {
                why: format!("no module preset {module}/{preset} in Signal's library ({why})"),
            }
        })
    }

    /// `made` saved as module `module`'s preset `preset` (the file before
    /// kept beside it).
    fn save_module_preset(&self, module: &str, preset: &str, made: &signal_performance::presets::ModulePreset) -> Result<(), LiveError> {
        let root = self.home.join("presets").join("modules");
        let file = root.join(module).join(format!("{preset}.json"));
        if file.is_file() {
            kept_beside(&file)?;
        }
        signal_performance_store::presets::save(&root, module, preset, made).map_err(|why| LiveError::NotSaved { why: why.to_string() })?;
        tracing::info!(%module, %preset, "signal: a module preset saved by an agent");
        Ok(())
    }

    /// Rig `name`'s changes not saved, when it's closed with some.
    pub(super) fn unsaved_copy(&self, name: &str) -> Option<super::working_copy::WorkingCopy> {
        let kept = self.home.join(super::working_copy::OPEN).join(format!("{name}.json"));
        if !kept.is_file() {
            return None;
        }
        Some(super::working_copy::WorkingCopy::open(&self.home, name)).filter(|copy| copy.has_changes())
    }

    /// Profile `name` from Signal's home.
    fn profile_named(&self, name: &str) -> Result<Profile, LiveError> {
        if let Some(open) = self.state.borrow().tabs.named(name) {
            return Ok(open.copy.now());
        }
        // Closed with changes never saved: the rig is with them.
        if let Some(copy) = self.unsaved_copy(name) {
            return Ok(copy.now());
        }
        let path = signal_performance_store::profile_path_in(&self.home, name);
        let mut profile = signal_performance_store::load_profile(&path).map_err(|why| LiveError::BadProfile {
            why: format!("no profile {name} in Signal's home ({why})"),
        })?;
        // A file copied by hand still says the name of the one it was
        // copied from: an edit of it is the copy's.
        if !profile.name.eq_ignore_ascii_case(name.trim()) {
            name.trim().clone_into(&mut profile.name);
        }
        Ok(profile)
    }

    /// A profile changed as `edit` says, saved to Signal's home (the file
    /// before kept beside it once this run), the rig loaded again when it
    /// plays it. Answers the profile.
    pub(crate) fn edit_profile(&self, edit: &LiveAction) -> Result<Value, LiveError> {
        let bad = |why: String| LiveError::BadProfile { why };
        let (name, changed) = match edit {
            LiveAction::ProfilePutPatch {
                profile,
                stack,
                patch,
                from,
                modules,
                colour,
                simple,
                bypass,
            } => {
                let mut target = match self.profile_named(profile.trim()) {
                    Ok(target) => target,
                    // One that's there and doesn't read isn't one to make.
                    Err(why) if signal_performance_store::profile_path_in(&self.home, profile.trim()).exists() => return Err(why),
                    Err(_) => empty_profile(&super::library::new_name(&self.home, profile).map_err(bad)?),
                };
                let source = if from.profile.trim().eq_ignore_ascii_case(profile.trim()) {
                    target.clone()
                } else {
                    self.profile_named(&from.profile)?
                };
                let mut chain = find_in(&source, &from.patch).ok_or_else(|| bad(format!("{} has no patch {}", source.name, from.patch)))?;
                let mut links = Vec::new();
                for each in modules {
                    let link = signal_performance::presets::link_of(each)
                        .ok_or_else(|| bad(format!("{each:?}: a module preset is `<module>/<preset>`")))?;
                    // Each preset found now, so a link to nothing is refused.
                    self.module_preset(&link.module, &link.preset)?;
                    links.push(link);
                }
                let missing =
                    signal_performance::presets::compose(&mut chain, &links, &|module, preset| self.module_preset(module, preset).ok());
                debug_assert!(missing.is_empty());
                if *simple {
                    signal_cues::simplify(&mut chain);
                }
                for id in bypass {
                    let found = chain
                        .lanes
                        .iter_mut()
                        .flat_map(|lane| lane.blocks.iter_mut())
                        .filter(|block| block.id == id.trim())
                        .map(|block| block.bypass = true)
                        .count();
                    if found == 0 {
                        return Err(bad(format!("the patch has no block {id} to bypass")));
                    }
                }
                put_patch(&mut target, stack.trim(), patch.trim(), chain, colour.as_deref(), links);
                (target.name.clone(), target)
            }
            LiveAction::ProfileSimplify { profile } => {
                let mut target = self.profile_named(profile)?;
                for patch in target.stacks.iter_mut().flat_map(|stack| stack.patches.iter_mut()) {
                    signal_cues::simplify(&mut patch.chain);
                }
                (target.name.clone(), target)
            }
            LiveAction::ProfileSetLevel { profile, patch, gain_db } => {
                let mut target = self.profile_named(profile)?;
                let found = target
                    .stacks
                    .iter_mut()
                    .flat_map(|stack| stack.patches.iter_mut())
                    .find(|each| each.name.eq_ignore_ascii_case(patch.trim()) || each.id.0.eq_ignore_ascii_case(patch.trim()))
                    .ok_or_else(|| bad(format!("{} has no patch {patch}", target.name)))?;
                let lane = found.chain.lanes.last_mut().ok_or_else(|| bad(format!("{patch} has no lanes")))?;
                lane.gain_db = *gain_db as f32;
                (target.name.clone(), target)
            }
            LiveAction::ProfileCheck { profile } => {
                let target = self.profile_named(profile)?;
                return Ok(check_answer(&target));
            }
            LiveAction::ModulePresetSave {
                module,
                preset,
                from,
                blocks,
                set,
                on,
            } => {
                let source = self.profile_named(&from.profile)?;
                let chain = find_in(&source, &from.patch).ok_or_else(|| bad(format!("{} has no patch {}", source.name, from.patch)))?;
                let mut made = signal_performance::presets::ModulePreset::default();
                for id in blocks {
                    let mut block = chain
                        .lanes
                        .iter()
                        .flat_map(|lane| &lane.blocks)
                        .find(|block| block.id == id.trim())
                        .cloned()
                        .ok_or_else(|| bad(format!("{} has no block {id}", from.patch)))?;
                    if let Some(values) = set.get(&block.id) {
                        block.params.extend(values.iter().map(|(key, value)| (key.clone(), *value)));
                    }
                    if let Some(on) = on.get(&block.id) {
                        block.bypass = !on;
                    }
                    made.blocks.push(block);
                }
                self.save_module_preset(module.trim(), preset.trim(), &made)?;
                return Ok(
                    json!({ "module": module.trim(), "preset": preset.trim(), "blocks": made.blocks.iter().map(|block| json!({ "id": block.id, "kind": block.kind, "on": !block.bypass, "params": block.params })).collect::<Vec<_>>() }),
                );
            }
            LiveAction::ModulePresetRename { module, preset, to } => {
                let root = self.home.join("presets").join("modules");
                signal_performance_store::presets::rename(&root, module.trim(), preset.trim(), to.trim())
                    .map_err(|why| bad(format!("{module}/{preset} not renamed: {why}")))?;
                tracing::info!(%module, %preset, %to, "signal: a module preset renamed by an agent");
                return Ok(json!({ "module": module.trim(), "preset": to.trim(), "was": preset.trim() }));
            }
            LiveAction::ModulePresetDelete { module, preset } => {
                let root = self.home.join("presets").join("modules");
                let kept = signal_performance_store::presets::delete(&root, module.trim(), preset.trim())
                    .map_err(|why| bad(format!("{module}/{preset} not deleted: {why}")))?;
                tracing::info!(%module, %preset, kept = %kept.display(), "signal: a module preset deleted by an agent");
                return Ok(json!({ "module": module.trim(), "deleted": preset.trim(), "kept_aside": kept.display().to_string() }));
            }
            LiveAction::ProfileNew { profile, from } => {
                let name = &super::library::new_name(&self.home, profile).map_err(bad)?;
                let factory = signal_performance_store::starter_in(&self.home);
                let (from, loaded) = match from {
                    signal_live::NewProfileFrom::Factory => (signal_live_view::NewProfile::Factory, factory.clone()),
                    signal_live::NewProfileFrom::Empty => (signal_live_view::NewProfile::Empty, factory.clone()),
                    signal_live::NewProfileFrom::CopyOf { profile: of } => (signal_live_view::NewProfile::Copy, self.profile_named(of)?),
                };
                let made = signal_live_view::new_profile(from, name, &loaded, &factory);
                (made.name.clone(), made)
            }
            LiveAction::ModulePresetSet {
                module,
                preset,
                block,
                params,
                on,
            } => {
                let mut made = self.module_preset(module.trim(), preset.trim())?;
                let here = made
                    .blocks
                    .iter_mut()
                    .find(|each| each.id == block.trim())
                    .ok_or_else(|| bad(format!("{module}/{preset} has no block {block}")))?;
                here.params.extend(params.iter().map(|(key, value)| (key.clone(), *value)));
                if let Some(on) = on {
                    here.bypass = !on;
                }
                self.save_module_preset(module.trim(), preset.trim(), &made)?;
                return Ok(
                    json!({ "module": module.trim(), "preset": preset.trim(), "blocks": made.blocks.iter().map(|block| json!({ "id": block.id, "on": !block.bypass, "params": block.params })).collect::<Vec<_>>() }),
                );
            }
            LiveAction::ProfileSetSwitches { profile, main, hold } => {
                let mut target = self.profile_named(profile)?;
                let row = |words: &[String]| -> Result<[signal_performance::Switch; 5], LiveError> {
                    let mut out: [signal_performance::Switch; 5] = Default::default();
                    for (at, each) in words.iter().enumerate().take(5) {
                        out[at] = switch_of(&target, each)?;
                    }
                    Ok(out)
                };
                let (main, hold) = (row(main)?, row(hold)?);
                target.switches.main = main;
                target.switches.hold = hold;
                (target.name.clone(), target)
            }
            LiveAction::ProfileRemove { profile, stack, patch } => {
                let mut target = self.profile_named(profile)?;
                let at = target
                    .stacks
                    .iter()
                    .position(|each| each.name.eq_ignore_ascii_case(stack.trim()) || each.id.0.eq_ignore_ascii_case(stack.trim()))
                    .ok_or_else(|| bad(format!("no stack {stack}")))?;
                match patch {
                    Some(patch) => {
                        let own = &target.stacks[at];
                        let found = own
                            .patches
                            .iter()
                            .find(|each| each.name.eq_ignore_ascii_case(patch.trim()) || each.id.0.eq_ignore_ascii_case(patch.trim()))
                            .ok_or_else(|| bad(format!("stack {stack} has no patch {patch}")))?;
                        let edit = signal_performance::ProfileEdit::DeletePatch {
                            stack: own.id.clone(),
                            patch: found.id.clone(),
                        };
                        target.edit(edit).map_err(|why| bad(why.to_string()))?;
                    }
                    // Its switches with it: a switch on a stack that's gone
                    // is a rig that doesn't open again.
                    None => {
                        let edit = signal_performance::ProfileEdit::DeleteStack {
                            stack: target.stacks[at].id.clone(),
                        };
                        target.edit(edit).map_err(|why| bad(why.to_string()))?;
                    }
                }
                (target.name.clone(), target)
            }
            LiveAction::ProfileEdit { profile, edit } => {
                let mut target = self.profile_named(profile)?;
                let edit = stack_edit(&target, edit).map_err(bad)?;
                // The rig's file, its changes and the songs that name it
                // go with its name, as from the library.
                if let signal_performance::ProfileEdit::RenameProfile { name: to } = &edit {
                    let to = to.split_whitespace().collect::<Vec<_>>().join(" ");
                    if to != target.name {
                        self.move_rig(&target.name, &to).map_err(bad)?;
                    }
                    let now = self.profile_named(&to)?;
                    return Ok(self.profile_answer(&now, &named(&now)));
                }
                target.edit(edit).map_err(|why| bad(why.to_string()))?;
                (target.name.clone(), target)
            }
            _ => return Err(bad("not a profile's edit".to_owned())),
        };
        let mut changed = changed;
        settle(&mut changed);
        // A preset laid in it names its captures from Signal's home.
        signal_performance_store::Places::with_home(self.home.clone()).map_profile(&mut changed, signal_performance_store::Places::resolve);
        // One that wouldn't open again isn't saved.
        changed.validate().map_err(|why| bad(why.to_string()))?;
        let open = self.state.borrow().tabs.named(&name).map(|open| (open.id, open.copy.clone()));
        match &open {
            // Open, with changes the player hasn't saved: theirs to save,
            // this one with them.
            Some((_, copy)) if copy.has_changes() => copy.edit(&changed).map_err(|why| LiveError::NotSaved { why: why.to_string() })?,
            Some(_) => self.write_profile(&changed)?,
            None => match self.unsaved_copy(&name) {
                Some(copy) => {
                    copy.edit(&changed).map_err(|why| LiveError::NotSaved { why: why.to_string() })?;
                    copy.flush();
                }
                None => self.write_profile(&changed)?,
            },
        }
        tracing::info!(profile = %name, "signal: a profile edited by an agent");
        if let Some((id, copy)) = open {
            let mut state = self.state.borrow_mut();
            if !copy.has_changes() {
                copy.saved_as(&changed);
            }
            state.tabs.make_again(id);
            state.changed = true;
        }
        Ok(self.profile_answer(&changed, &named(&changed)))
    }

    /// `changed` over the library's file of its name, the one before kept
    /// beside it; `was`: the name it had, whose file is put aside.
    fn write_profile(&self, changed: &Profile) -> Result<(), LiveError> {
        let path = signal_performance_store::profile_path_in(&self.home, &changed.name);
        if path.is_file() {
            kept_beside(&path)?;
        }
        signal_performance_store::save_profile(&path, changed).map_err(|why| LiveError::NotSaved { why: why.to_string() })?;
        Ok(())
    }

    /// The set to `place`, its patch played.
    fn go(&self, place: Place) {
        let mut state = self.state.borrow_mut();
        state.place = Some(place);
        self.leave_stopped();
        self.cue(&mut state);
        Self::play_place(&state);
    }

    /// The patch of the place the set is at played on the rig now (the
    /// pages are handed it too, by [`Desktop::cue`], as the pedal does).
    fn play_place(state: &State) {
        let Some(at) = state.place else { return };
        let Some((_, title)) = state.songs.get(at.song) else { return };
        let Some(cue) = state.sheet.cues(title).get(at.cue) else { return };
        let Some(rig) = Self::live_rig(state) else { return };
        let Some(profile) = state
            .tabs
            .active()
            .filter(|open| open.playing.is_some())
            .map(|open| open.copy.now())
        else {
            return;
        };
        if let Some(PerformAction::PlayPatch { stack, patch }) = signal_cues::play(&profile, &cue.patch) {
            rig.play(&patch_id(&stack.0, &patch.0));
        }
    }

    /// Song `song`'s cues changed, through the sheet's one write path: an
    /// edit by [`SignalHost::edit_cues`] (`signal_cues::apply`, the shared
    /// `save_sheet` and its backups), a whole song replaced (`edit` none,
    /// `cues` as the rule checked them) by `save_sheet` too.
    fn save_song_cues(&self, song: usize, edit: Option<&signal_live::CueEdit>, cues: Vec<signal_live::Cue>) -> Result<(), LiveError> {
        let not_saved = |why: String| LiveError::NotSaved { why };
        let Some((entry, title)) = self.state.borrow().songs.get(song).cloned() else {
            return Err(LiveError::NoSetOpen);
        };
        if let Some(edit) = edit {
            // Sections from 1 on the wire, from 0 on the sheet.
            let from = |section: u32| (section as usize).saturating_sub(1);
            let edit = match edit.clone() {
                signal_live::CueEdit::SetPatch { section, patch } => CueEdit::SetPatch {
                    section: from(section),
                    patch,
                },
                signal_live::CueEdit::Rename { section, name } => CueEdit::Rename {
                    section: from(section),
                    name,
                },
                signal_live::CueEdit::Add { at, section, patch } => CueEdit::Add {
                    at: at.map_or(cues.len().saturating_sub(1), from),
                    section,
                    patch,
                },
                signal_live::CueEdit::Delete { section } => CueEdit::Delete { section: from(section) },
                signal_live::CueEdit::Move { section, to } => CueEdit::Move {
                    from: from(section),
                    to: from(to),
                },
                // As the rule checked it, from the cues it made.
                signal_live::CueEdit::Alternate { section, .. } => CueEdit::Alternate {
                    section: from(section),
                    alternate: cues.get(from(section)).and_then(|cue| cue.alternate.clone()).map(own_alternate),
                },
            };
            return SignalHost::edit_cues(self, entry, edit).map_err(not_saved);
        }
        let mut state = self.state.borrow_mut();
        // From the file, so an edit made there by hand since is kept.
        let mut sheet = sheet_to_edit(&self.home).map_err(not_saved)?;
        sheet.songs.retain(|name, _| !name.eq_ignore_ascii_case(&title));
        if !cues.is_empty() {
            let cues = cues.into_iter().map(|cue| signal_cues::Cue {
                section: cue.section,
                patch: cue.patch,
                alternate: cue.alternate.map(own_alternate),
            });
            sheet.songs.insert(title.clone(), cues.collect());
        }
        save_sheet(&self.home, &sheet).map_err(not_saved)?;
        let before = state.sheet.cues(&title).to_vec();
        state.sheet = sheet;
        if let Some(at) = state.place.filter(|at| at.song == song) {
            // The section on stays on; its patch plays if it's another now.
            let cues = state.sheet.cues(&title);
            let cue = signal_cues::same_section(&before, at.cue, cues);
            let patch = |cues: &[signal_cues::Cue], at: usize| cues.get(at).map(|cue| cue.patch.clone());
            let another = patch(cues, cue) != patch(&before, at.cue);
            state.place = Some(Place { cue, ..at });
            if another {
                self.cue(&mut state);
            } else {
                self.mark(&mut state);
            }
        }
        Ok(())
    }

    /// The patch the rig plays, as an agent names it.
    fn playing_answer(state: &State, patches: &[Named]) -> Value {
        let Some(rig) = Self::live_rig(state) else { return Value::Null };
        let id = rig.playing();
        match patches.iter().find(|each| each.name.id == id) {
            Some(each) => json!({ "id": id, "name": each.name.name, "stack": each.name.stack }),
            None => json!({ "id": id }),
        }
    }

    /// The interfaces plugged in, and the rig on the one played through.
    fn interfaces_answer(&self) -> Value {
        let interfaces: Vec<Value> = SignalHost::interfaces(self)
            .into_iter()
            .map(|(interface, on)| json!({ "interface": interface, "on": on }))
            .collect();
        json!({ "interfaces": interfaces, "rig": self.rig_now() })
    }

    /// The window now.
    fn state_answer(&self) -> Value {
        let profile = self.profile_now();
        let patches = named(&profile);
        let rig = self.rig_now();
        let state = self.state.borrow();
        let songs: Vec<Value> = state
            .songs
            .iter()
            .enumerate()
            .map(|(at, (_, title))| json!({ "number": at + 1, "title": title, "sections": state.sheet.cues(title).len() }))
            .collect();
        let at = state.place.and_then(|at| {
            let (_, title) = state.songs.get(at.song)?;
            let cues = state.sheet.cues(title);
            let section = cues
                .get(at.cue)
                .map(|cue| json!({ "number": at.cue + 1, "name": cue.section, "patch": cue.patch }));
            Some(json!({ "song": { "number": at.song + 1, "title": title }, "section": section, "sections": cues.len() }))
        });
        json!({
            "mode": self.mode.kind(),
            "songs": songs,
            "at": at,
            "shown": state.cue,
            "rig": rig,
            "profile": profile.name,
            "playing": Self::playing_answer(&state, &patches),
            "keyboards": keyboards(&state).ports.iter().map(|(port, on)| json!({ "port": port, "on": on })).collect::<Vec<_>>(),
            "auto_patches": auto_words(&state.auto),
            "tempo": tempo_words(state.tempo.as_ref()),
        })
    }

    /// The tempo, its source, and the synced delays of the patch playing
    /// with their note values and times.
    fn tempo_answer(&self) -> Value {
        let state = self.state.borrow();
        let delays: Vec<Value> = match (&state.tempo, state.tabs.playing()) {
            (Some(tempo), Some(playing)) => {
                let id = playing.rig.playing();
                self.profile_on(&state)
                    .stacks
                    .iter()
                    .flat_map(|stack| stack.patches.iter().map(move |patch| (patch_id(&stack.id.0, &patch.id.0), patch)))
                    .find(|(each, _)| *each == id)
                    .map(|(_, patch)| {
                        signal_cues::synced_times(&patch.chain, tempo.bpm)
                            .into_iter()
                            .map(|each| json!({ "block": each.block, "parameter": each.parameter, "note": each.note, "ms": (each.ms * 100.0).round() / 100.0 }))
                            .collect()
                    })
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        };
        json!({ "tempo": tempo_words(state.tempo.as_ref()), "synced_delays": delays })
    }

    /// Auto patches, as an agent reads them.
    fn auto_answer(&self) -> Value {
        auto_words(&self.state.borrow().auto)
    }

    /// The profile's stacks and patches.
    fn profile_answer(&self, profile: &Profile, patches: &[Named]) -> Value {
        let stacks: Vec<Value> = profile
            .stacks
            .iter()
            .map(|stack| {
                let own: Vec<&PatchName> = patches.iter().filter(|each| each.stack == stack.id).map(|each| &each.name).collect();
                json!({ "id": stack.id.0, "name": stack.name, "patches": own.iter().map(|patch| json!({ "id": patch.id, "name": patch.name })).collect::<Vec<_>>() })
            })
            .collect();
        let state = self.state.borrow();
        json!({
            "profile": profile.name,
            "stacks": stacks,
            "loaded": state.tabs.playing().is_some(),
            "playing": Self::playing_answer(&state, patches),
        })
    }

    /// Song `song`'s patch changes, from its session's sections and the
    /// cue sheet.
    fn changes_answer(&self, song: usize) -> Value {
        let mut state = self.state.borrow_mut();
        let Some((entry, title)) = state.songs.get(song).cloned() else {
            return Value::Null;
        };
        let Some(base) = Self::base(&mut state, entry) else {
            return json!({ "song": { "number": song + 1, "title": title }, "changes": Value::Null, "why": "the song's session doesn't read: its changes follow the show's section names alone" });
        };
        let spans = super::spans_of(&base);
        let changes: Vec<Value> = signal_cues::planned(state.sheet.cues(&title), &spans)
            .into_iter()
            .map(|each| {
                let seconds = base.tempo.seconds_at_bar(tempo_map::BarPosition { bar: each.bar, beat: 1, fraction: 0.0 }).0;
                json!({ "section": signal_cues::section_key(&each.section, each.nth), "bar": each.bar, "seconds": (seconds * 100.0).round() / 100.0, "patch": each.patch })
            })
            .collect();
        let uncued: Vec<String> = spans
            .iter()
            .filter(|span| {
                signal_cues::change_point(
                    state.sheet.cues(&title),
                    &Spot {
                        section: span.name.clone(),
                        nth: span.nth,
                        bar: 0,
                    },
                )
                .is_none()
            })
            .map(|span| signal_cues::section_key(&span.name, span.nth))
            .collect();
        json!({ "song": { "number": song + 1, "title": title }, "changes": changes, "sections_with_no_cue": uncued })
    }

    /// Macro `name` of the playing patch turned to `value`, as the bar turns
    /// it: what it moves sent to the rig playing (here or on the device),
    /// the profile saved (a controller's is the device's to save), and the
    /// screen told, so its profile follows. The profile after.
    fn turn_macro(&self, mut profile: Profile, name: &str, value: f64) -> Profile {
        let Ok(moved) = profile.set_macro(name, value) else {
            return profile;
        };
        let id = profile.playing_id();
        let state = self.state.borrow_mut();
        if let Some(rig) = Self::live_rig(&state) {
            for (block, parameter, plain) in &moved {
                rig.set(&id, block, parameter, *plain);
            }
        }
        if let Some(open) = state.tabs.active()
            && let Err(why) = open.copy.edit(&profile)
        {
            tracing::warn!(%why, "signal: a macro's turn wasn't kept");
        }
        drop(state);
        self.pedal.act(PerformAction::SetMacro {
            name: name.to_owned(),
            value,
        });
        profile
    }

    /// The playing patch's macros: each one's name, where it is and what it
    /// moves.
    fn macros_answer(profile: &Profile) -> Value {
        let patch = profile.playing_patch();
        let macros: Vec<Value> = patch
            .chain
            .macros
            .iter()
            .map(|knob| {
                let targets: Vec<Value> = knob
                    .targets
                    .iter()
                    .map(|t| json!({ "block": t.block, "parameter": t.param, "at_0": t.min, "at_1": t.max, "now": t.at(knob.value) }))
                    .collect();
                json!({ "name": knob.name, "value": knob.value.get(), "moves": targets })
            })
            .collect();
        json!({ "profile": profile.name, "patch": { "id": profile.playing_id(), "name": patch.name }, "macros": macros })
    }

    /// Song `song`'s cues, and which the set is at.
    fn cues_answer(&self, song: usize) -> Value {
        let state = self.state.borrow();
        let Some((_, title)) = state.songs.get(song) else {
            return Value::Null;
        };
        let cues: Vec<Value> = state
            .sheet
            .cues(title)
            .iter()
            .enumerate()
            .map(|(at, cue)| json!({ "number": at + 1, "section": cue.section, "patch": cue.patch }))
            .collect();
        let here = state.place.filter(|at| at.song == song).map(|at| at.cue + 1);
        json!({ "song": { "number": song + 1, "title": title }, "cues": cues, "at_section": here })
    }
}

#[cfg(test)]
mod stack_edit_tests {
    use signal_live::StackEdit;
    use signal_performance::{PatchFrom, ProfileEdit};

    use super::stack_edit;

    #[test]
    fn an_agents_edit_names_stacks_and_patches_by_name_or_id() {
        let profile = signal_performance::worship_guitar("/c");
        let stack = &profile.stacks[0];
        let patch = &stack.patches[1];
        let by_name = stack_edit(
            &profile,
            &StackEdit::RenamePatch {
                stack: stack.name.to_uppercase(),
                patch: patch.name.clone(),
                name: "X".into(),
            },
        );
        assert_eq!(
            by_name,
            Ok(ProfileEdit::RenamePatch {
                stack: stack.id.clone(),
                patch: patch.id.clone(),
                name: "X".into()
            })
        );
        let copy = stack_edit(
            &profile,
            &StackEdit::NewPatch {
                stack: stack.id.0.clone(),
                name: "Y".into(),
                copy_of: Some(format!("{}/{}", stack.name, patch.id.0)),
            },
        );
        assert_eq!(
            copy,
            Ok(ProfileEdit::NewPatch {
                stack: stack.id.clone(),
                name: "Y".into(),
                from: PatchFrom::Copy {
                    stack: stack.id.clone(),
                    patch: patch.id.clone()
                }
            })
        );
        assert!(
            matches!(stack_edit(&profile, &StackEdit::NewStack { name: "Z".into(), colour: None }), Ok(ProfileEdit::NewStack { colour, .. }) if colour == super::NEW_STACK_COLOUR)
        );
        assert_eq!(
            stack_edit(&profile, &StackEdit::DeleteStack { stack: "nowhere".into() }),
            Err("no stack nowhere".to_owned())
        );
        let first = profile.stacks[0].clone();
        assert_eq!(
            stack_edit(
                &profile,
                &StackEdit::DuplicateStack {
                    stack: first.name.clone(),
                    name: "Twin".into()
                }
            ),
            Ok(ProfileEdit::DuplicateStack {
                stack: first.id,
                name: "Twin".into()
            })
        );
    }
}
