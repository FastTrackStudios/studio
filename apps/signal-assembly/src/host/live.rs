//! The window's answers to agents (`signal_live.*`): each asked action
//! checked by its rule ([`signal_live::LiveAction::check`]) against what
//! the window shows, then done the way the screen and the pedal do it.
//! Answered on the window's thread, from its tick.

use std::sync::Arc;

use serde_json::{Value, json};
use signal_live::{At, Checked, LiveAction, LiveError, PatchName, Rig, Window};
use signal_pages::{RigNow, SignalHost};
use signal_performance::{LiveRig, PatchId, PerformAction, Profile, StackId, patch_id};

use super::{CUE_SHEET, Desktop, Links, Place, State, read_sheet};
use crate::agents::{Agents, Ask};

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

fn cues_of(sheet: &signal_cues::CueSheet, title: &str) -> Vec<signal_live::Cue> {
    sheet
        .cues(title)
        .iter()
        .map(|cue| signal_live::Cue {
            section: cue.section.clone(),
            patch: cue.patch.clone(),
        })
        .collect()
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
            RigNow::Asked => Rig::Asked,
            RigNow::None { failed } => Rig::Unloaded { failed },
        }
    }

    /// The profile playing (here or on the device), else the one Load plays.
    fn profile_now(&self) -> Profile {
        let state = self.state.borrow();
        if let Some(playing) = &state.playing {
            return playing.profile.clone();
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
    fn live_rig(state: &State) -> Option<Arc<dyn LiveRig>> {
        if let Some(playing) = &state.playing {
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
        let checked = {
            let state = self.state.borrow();
            let songs: Vec<String> = state.songs.iter().map(|(_, title)| title.clone()).collect();
            let window = Window {
                songs: &songs,
                at: state.place.map(|at| At { song: at.song, cue: at.cue }),
                rig: &rig,
                patches: &names,
            };
            action.check(window, &|title| cues_of(&state.sheet, title))?
        };
        match checked {
            Checked::Read if matches!(action, LiveAction::GetProfile) => return Ok(self.profile_answer(&profile, &patches)),
            Checked::Read => {}
            Checked::Cues(song) => return Ok(self.cues_answer(song)),
            Checked::Song(song) => self.go(Place { song, cue: 0 }),
            Checked::Section(at) => self.go(Place { song: at.song, cue: at.cue }),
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
            Checked::SetCues { song, edit, cues } => {
                self.save_song_cues(song, edit.as_ref(), cues)?;
                return Ok(self.cues_answer(song));
            }
        }
        Ok(self.state_answer())
    }

    /// The set to `place`, its patch played.
    fn go(&self, place: Place) {
        let mut state = self.state.borrow_mut();
        state.place = Some(place);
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
        let profile = match &state.playing {
            Some(playing) => playing.profile.clone(),
            None => return,
        };
        if let Some(PerformAction::PlayPatch { stack, patch }) = signal_cues::play(&profile, &cue.patch) {
            rig.play(&patch_id(&stack.0, &patch.0));
        }
    }

    /// Song `song`'s cues changed by `edit` (none: replaced whole) to
    /// `cues`, as the rule worked them out, saved to the cue sheet.
    ///
    /// TODO(signal/old-setlist-sidebar): the sheet has one write path there
    /// (`signal_cues::CueEdit` and `apply`, `SignalHost::edit_cues`, the
    /// desktop's `save_sheet` with its backups). When it lands, send `edit`
    /// through `edit_cues` (as a `signal_cues::CueEdit`) and a whole-song
    /// replace through `save_sheet`, and drop [`Desktop::save_sheet_for_agents`].
    fn save_song_cues(&self, song: usize, edit: Option<&signal_live::CueEdit>, cues: Vec<signal_live::Cue>) -> Result<(), LiveError> {
        let _ = edit;
        let mut state = self.state.borrow_mut();
        let Some((_, title)) = state.songs.get(song).cloned() else {
            return Err(LiveError::NoSetOpen);
        };
        // From the file, so an edit made there by hand since is kept.
        let mut sheet = read_sheet(&self.home);
        sheet.songs.retain(|name, _| !name.eq_ignore_ascii_case(&title));
        if !cues.is_empty() {
            let cues = cues.into_iter().map(|cue| signal_cues::Cue {
                section: cue.section,
                patch: cue.patch,
            });
            sheet.songs.insert(title, cues.collect());
        }
        self.save_sheet_for_agents(&sheet)?;
        state.sheet = sheet;
        if let Some(at) = state.place.filter(|at| at.song == song) {
            let last = state.songs.get(song).map_or(0, |(_, title)| state.sheet.cues(title).len().saturating_sub(1));
            state.place = Some(Place { cue: at.cue.min(last), ..at });
            self.cue(&mut state);
        }
        Ok(())
    }

    /// The adapter until the shared `save_sheet` lands (see
    /// [`Desktop::save_song_cues`]): `sheet` written to Signal's
    /// `cues.json`, the file before kept as `cues.json.bak`.
    fn save_sheet_for_agents(&self, sheet: &signal_cues::CueSheet) -> Result<(), LiveError> {
        let not_saved = |why: std::io::Error| LiveError::NotSaved { why: why.to_string() };
        let text = serde_json::to_string_pretty(sheet).map_err(|why| LiveError::NotSaved { why: why.to_string() })?;
        let path = self.home.join(CUE_SHEET);
        std::fs::create_dir_all(&self.home).map_err(not_saved)?;
        if path.is_file() {
            std::fs::copy(&path, path.with_extension("json.bak")).map_err(not_saved)?;
        }
        let written = path.with_extension("json.new");
        std::fs::write(&written, text).map_err(not_saved)?;
        std::fs::rename(&written, &path).map_err(not_saved)?;
        tracing::info!(path = %path.display(), "signal: an agent changed the cue sheet");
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
            let section = cues.get(at.cue).map(|cue| json!({ "number": at.cue + 1, "name": cue.section, "patch": cue.patch }));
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
        })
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
            "loaded": state.playing.is_some(),
            "playing": Self::playing_answer(&state, patches),
        })
    }

    /// Song `song`'s cues, and which the set is at.
    fn cues_answer(&self, song: usize) -> Value {
        let state = self.state.borrow();
        let Some((_, title)) = state.songs.get(song) else { return Value::Null };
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
