//! A live rig reached by messages. Signal's screen holds a
//! [`LinkedRig`] (a `LiveRig`) when the rig isn't in its own process: in
//! the browser's AudioWorklet (`apps/signal/web-assembly`), or on the machine that
//! holds the Signal role (`docs/devices-and-modes.md`, Signal as a
//! controller). Each call is answered at once from a mirror of the rig
//! (its patches, which is playing, each block's bypass) and queued as a
//! [`Command`]; whoever carries the link takes the queue
//! ([`LinkedRig::take_outgoing`]) and sends it, and feeds the rig's
//! answers back ([`LinkedRig::heard_state`]).
//!
//! ```text
//!  screen ──LiveRig──▶ LinkedRig ──take_outgoing──▶ the link ──▶ the rig (Command)
//!                         ▲                                       │
//!                         └──────── heard_state(RigState) ◀───────┘
//! ```
//!
//! The link is any carrier: the worklet node's port on the page, a carrier
//! to another machine. Nothing here waits for it.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

mod carried;
mod merge;
pub use carried::{Asked, Dialled, FromRig, RIG, RigDial, RigServer, patches_in};
pub use merge::{merged, merged_profile};

use serde::{Deserialize, Serialize};
use signal::{Block, Chain, ChainAction, Notes, Patches};
use signal_performance::{DeviceHealth, LiveRig, Profile, RigError, TUNER_WINDOW};

/// One control call to a rig, as a message: `{"play": "clean/clean"}`.
/// They are `LiveRig`'s calls, plus loading and unloading the rig.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    /// Build `rig` (a profile, or patches alone) and play it; the files its
    /// blocks name must have been handed over first (`Wanted`).
    Load { rig: serde_json::Value },
    /// Stop and free the rig and its files.
    Unload,
    /// The files `rig`'s blocks name, by path: what the page fetches.
    Wanted { rig: serde_json::Value },
    /// Play patch `id` (`stack/patch`), with the switch's fade.
    Play(String),
    /// A block's value, plain.
    Set {
        patch: String,
        block: String,
        parameter: String,
        value: f64,
    },
    /// Bypass a block, or put it back.
    Bypass { patch: String, block: String, bypass: bool },
    /// The notes a layer plays, by its name.
    Notes { patch: String, layer: String, notes: Box<Notes> },
    /// A tempo tapped, for the delays that keep to it.
    Tempo(f64),
    /// Mute the instrument into the chain (the tuner's), tails ringing on.
    Mute(bool),
    /// Patch `id` built again as `chain`, swapped in with the fade.
    Replace { id: String, chain: Chain },
    /// Patch `id` edited from `was` to `now`: kept with the profile it's of.
    Keep { id: String, was: Chain, now: Chain },
    /// The profile edited from `was` to `now` in more than its chains
    /// (patches and stacks made, switches): kept by the device.
    KeepProfile { was: Box<Profile>, now: Box<Profile> },
    /// Save the profile to the device's library.
    Save,
    /// What this controller asks from now on is of the rig the device said
    /// with this serial ([`FromRig::Rig`]).
    Of { serial: u64 },
    /// Everything sounding cut off, tails too, these patches built again.
    Panic { patches: Vec<(String, Chain)> },
    /// What it plays now ([`RigState`]).
    State,
    /// The latest frames the instrument played (the tuner's).
    Heard,
}

/// What the rig says of itself (the reply to [`Command::State`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RigState {
    pub patches: Vec<String>,
    pub playing: String,
    /// The output's peak since the last read, linear.
    #[serde(default)]
    pub peak: f32,
    /// Blocks it has processed.
    #[serde(default)]
    pub blocks: u64,
    /// How late what's played is heard, frames ([`DeviceHealth`]'s).
    #[serde(default)]
    pub round_trip_frames: u32,
}

/// A block's parameters, for a face: the registry's on the rig's side.
pub type ParametersOf = Arc<dyn Fn(&Block) -> Option<Vec<parameters::Parameter>> + Send + Sync>;

/// A built-in block's parameters, its contract's list (a parameter's place
/// is its number on the block): what a face draws, with no rig on this
/// side. `None` for a plug-in or a block with no contract of its own.
#[must_use]
pub fn builtin_parameters(block: &Block) -> Option<Vec<parameters::Parameter>> {
    let id = Some(block.kind.processor()).filter(|id| id.format == plugin_host::Format::BuiltIn)?;
    Some(match id.id.as_str() {
        "reverb" => reverb::parameters(),
        "delay" => delay::parameters(),
        "eq" => eq::parameters(),
        "comp" => comp::parameters(),
        "de-esser" => deesser::parameters(),
        "gate" => gate::parameters(),
        "bass-channel" => bass_channel::parameters(),
        "limiter" => limiter::parameters(),
        "saturation" => saturation::parameters(),
        "modulation" => modulation::parameters(),
        "pitch" => pitch::parameters(),
        "unison" => unison::parameters(),
        "pitch-correction" => pitch_correction::parameters(),
        "transient" => transient::parameters(),
        "bass-enhancer" => bass_enhancer::parameters(),
        "drum-trigger" => drum_trigger::parameters(),
        "nam" => nam::parameters(),
        "amp-sim" => amp_sim::parameters(),
        "synth" => synth::parameters(),
        name => note_effects::NoteEffect::named(name)?.parameters(),
    })
}

struct Mirror {
    patches: Vec<(String, Chain)>,
    playing: String,
    bypassed: BTreeMap<(String, String), bool>,
    peak: f32,
    heard: Vec<f32>,
    health: DeviceHealth,
    outgoing: Vec<Command>,
}

/// A rig reached by messages (see the crate's docs).
pub struct LinkedRig {
    mirror: Mutex<Mirror>,
    rate: u32,
    parameters_of: ParametersOf,
    /// Whether a device on the other side keeps the profile and saves it (a
    /// rig in the page has only the page).
    keeps: bool,
}

fn lock(mirror: &Mutex<Mirror>) -> MutexGuard<'_, Mirror> {
    mirror.lock().unwrap_or_else(PoisonError::into_inner)
}

fn bypasses(id: &str, chain: &Chain) -> impl Iterator<Item = ((String, String), bool)> {
    chain
        .lanes
        .iter()
        .flat_map(|lane| &lane.blocks)
        .map(move |block| ((id.to_owned(), block.id.clone()), block.bypass))
}

impl LinkedRig {
    /// The rig playing `patches` at `rate`, as loaded on the other side.
    #[must_use]
    pub fn new(patches: &Patches, rate: u32, parameters_of: ParametersOf) -> LinkedRig {
        let playing = if patches.patches.iter().any(|(id, _)| *id == patches.playing) {
            patches.playing.clone()
        } else {
            patches.patches.first().map(|(id, _)| id.clone()).unwrap_or_default()
        };
        LinkedRig {
            mirror: Mutex::new(Mirror {
                bypassed: patches.patches.iter().flat_map(|(id, chain)| bypasses(id, chain)).collect(),
                patches: patches.patches.clone(),
                playing,
                peak: 0.0,
                heard: Vec::new(),
                health: DeviceHealth::default(),
                outgoing: Vec::new(),
            }),
            rate,
            parameters_of,
            keeps: false,
        }
    }

    /// The same, of a device that keeps the profile and saves it.
    #[must_use]
    pub fn kept(self, keeps: bool) -> LinkedRig {
        LinkedRig { keeps, ..self }
    }

    /// The calls made since the last take, in order: for the link to send.
    pub fn take_outgoing(&self) -> Vec<Command> {
        std::mem::take(&mut lock(&self.mirror).outgoing)
    }

    /// Queue `command` (asking for the rig's state, the tuner's frames).
    pub fn send(&self, command: Command) {
        lock(&self.mirror).outgoing.push(command);
    }

    /// The rig's answer to [`Command::State`]: which patch plays (another
    /// controller may have switched), its level, how late it's heard.
    pub fn heard_state(&self, state: &RigState) {
        let mut mirror = lock(&self.mirror);
        if mirror.patches.iter().any(|(id, _)| *id == state.playing) {
            mirror.playing.clone_from(&state.playing);
        }
        mirror.peak = mirror.peak.max(state.peak);
        mirror.health.round_trip_frames = state.round_trip_frames;
    }

    /// The rig's answer to [`Command::Heard`].
    pub fn heard_frames(&self, frames: Vec<f32>) {
        let start = frames.len().saturating_sub(TUNER_WINDOW);
        lock(&self.mirror).heard = frames[start..].to_vec();
    }

    /// How the device under the rig is keeping up, as its side reports.
    pub fn heard_health(&self, health: DeviceHealth) {
        lock(&self.mirror).health = health;
    }

    fn has_block(mirror: &Mirror, patch: &str, block: &str) -> bool {
        mirror.bypassed.contains_key(&(patch.to_owned(), block.to_owned()))
    }
}

impl LiveRig for LinkedRig {
    fn patches(&self) -> Vec<String> {
        lock(&self.mirror).patches.iter().map(|(id, _)| id.clone()).collect()
    }

    fn play(&self, id: &str) -> bool {
        let mut mirror = lock(&self.mirror);
        if !mirror.patches.iter().any(|(have, _)| have == id) {
            return false;
        }
        mirror.playing = id.to_owned();
        mirror.outgoing.push(Command::Play(id.to_owned()));
        true
    }

    fn playing(&self) -> String {
        lock(&self.mirror).playing.clone()
    }

    fn keep(&self, id: &str, was: &Chain, now: &Chain) {
        let mut mirror = lock(&self.mirror);
        // A knob still turning: one edit, from where it began.
        let waiting = mirror.outgoing.iter_mut().find_map(|each| match each {
            Command::Keep { id: of, now, .. } if of == id => Some(now),
            _ => None,
        });
        if let Some(waiting) = waiting {
            waiting.clone_from(now);
            return;
        }
        mirror.outgoing.push(Command::Keep {
            id: id.to_owned(),
            was: was.clone(),
            now: now.clone(),
        });
    }

    fn keep_profile(&self, was: &Profile, now: &Profile) -> bool {
        if self.keeps {
            lock(&self.mirror).outgoing.push(Command::KeepProfile {
                was: Box::new(was.clone()),
                now: Box::new(now.clone()),
            });
        }
        self.keeps
    }

    fn save_kept(&self) -> bool {
        if self.keeps {
            lock(&self.mirror).outgoing.push(Command::Save);
        }
        self.keeps
    }

    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        let mut mirror = lock(&self.mirror);
        if !Self::has_block(&mirror, patch, block) {
            return false;
        }
        mirror.outgoing.push(Command::Set {
            patch: patch.into(),
            block: block.into(),
            parameter: parameter.into(),
            value,
        });
        true
    }

    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        let mut mirror = lock(&self.mirror);
        let Some(off) = mirror.bypassed.get_mut(&(patch.to_owned(), block.to_owned())) else {
            return false;
        };
        *off = bypass;
        mirror.outgoing.push(Command::Bypass {
            patch: patch.into(),
            block: block.into(),
            bypass,
        });
        true
    }

    fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        lock(&self.mirror).bypassed.get(&(patch.to_owned(), block.to_owned())).copied()
    }

    fn set_notes(&self, patch: &str, layer: &str, notes: &Notes) -> Result<(), RigError> {
        let mut mirror = lock(&self.mirror);
        let have = mirror.patches.iter_mut().find(|(id, _)| id == patch);
        let (_, chain) = have.ok_or_else(|| RigError::NoPatch { id: patch.into() })?;
        let action = ChainAction::SetLayerNotes {
            layer: layer.into(),
            notes: notes.clone(),
        };
        *chain = chain.apply(&action).map_err(|why| RigError::Refused {
            why: format!("{patch}: {why}"),
        })?;
        // A split still dragged: only where it is now.
        let last = mirror.outgoing.last_mut().and_then(|each| match each {
            Command::Notes {
                patch: of,
                layer: at,
                notes,
            } if of == patch && at == layer => Some(notes),
            _ => None,
        });
        if let Some(last) = last {
            (**last).clone_from(notes);
            return Ok(());
        }
        mirror.outgoing.push(Command::Notes {
            patch: patch.into(),
            layer: layer.into(),
            notes: Box::new(notes.clone()),
        });
        Ok(())
    }

    fn take_peak(&self) -> f32 {
        let mut mirror = lock(&self.mirror);
        mirror.outgoing.push(Command::State);
        std::mem::take(&mut mirror.peak)
    }

    fn follow_tempo(&self, bpm: f64) {
        lock(&self.mirror).outgoing.push(Command::Tempo(bpm));
    }

    fn mute_input(&self, muted: bool) {
        lock(&self.mirror).outgoing.push(Command::Mute(muted));
    }

    fn heard(&self) -> Vec<f32> {
        let mut mirror = lock(&self.mirror);
        mirror.outgoing.push(Command::Heard);
        mirror.heard.clone()
    }

    fn panic(&self, patches: &[(String, Chain)]) -> Result<(), RigError> {
        let mut mirror = lock(&self.mirror);
        if let Some((id, _)) = patches.iter().find(|(id, _)| !mirror.patches.iter().any(|(have, _)| have == id)) {
            return Err(RigError::NoPatch { id: id.clone() });
        }
        for (id, chain) in patches {
            mirror.bypassed.retain(|(patch, _), _| patch != id);
            mirror.bypassed.extend(bypasses(id, chain).collect::<Vec<_>>());
            for have in mirror.patches.iter_mut().filter(|(have, _)| have == id) {
                have.1.clone_from(chain);
            }
        }
        mirror.outgoing.push(Command::Panic { patches: patches.to_vec() });
        Ok(())
    }

    fn replace_patch(&self, id: &str, chain: &Chain) -> Result<(), RigError> {
        let mut mirror = lock(&self.mirror);
        let Some(at) = mirror.patches.iter().position(|(have, _)| have == id) else {
            return Err(RigError::NoPatch { id: id.into() });
        };
        mirror.bypassed.retain(|(patch, _), _| patch != id);
        let fresh: Vec<_> = bypasses(id, chain).collect();
        mirror.bypassed.extend(fresh);
        mirror.patches[at].1 = chain.clone();
        mirror.outgoing.push(Command::Replace {
            id: id.into(),
            chain: chain.clone(),
        });
        Ok(())
    }

    fn parameters_of(&self, block: &Block) -> Option<Vec<parameters::Parameter>> {
        (self.parameters_of)(block)
    }

    fn health(&self) -> DeviceHealth {
        lock(&self.mirror).health
    }

    fn rate(&self) -> u32 {
        self.rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rig(patches: &Patches) -> LinkedRig {
        LinkedRig::new(patches, 48_000, Arc::new(builtin_parameters))
    }

    signal_performance_conformance::suite!(rig, rig);

    #[test]
    fn each_call_is_queued_for_the_link_in_order() {
        let patches = Patches {
            patches: vec![("a/a".into(), Chain::serial("a", vec![Block::signal("eq", "eq")]))],
            playing: "a/a".into(),
        };
        let rig = rig(&patches);
        assert!(rig.play("a/a"));
        assert!(rig.set("a/a", "eq", "output_gain", 3.0));
        assert!(!rig.set("a/a", "nope", "x", 0.0), "a refused call isn't sent");
        assert!(rig.bypass("a/a", "eq", true));
        assert_eq!(
            rig.take_outgoing(),
            vec![
                Command::Play("a/a".into()),
                Command::Set {
                    patch: "a/a".into(),
                    block: "eq".into(),
                    parameter: "output_gain".into(),
                    value: 3.0
                },
                Command::Bypass {
                    patch: "a/a".into(),
                    block: "eq".into(),
                    bypass: true
                },
            ]
        );
        assert!(rig.take_outgoing().is_empty());
    }

    #[test]
    fn the_rigs_own_state_wins_over_the_mirror() {
        let patches = Patches {
            patches: vec![
                ("a/a".into(), Chain::serial("a", vec![])),
                ("b/b".into(), Chain::serial("b", vec![])),
            ],
            playing: "a/a".into(),
        };
        let rig = rig(&patches);
        rig.heard_state(&RigState {
            playing: "b/b".into(),
            peak: 0.5,
            round_trip_frames: 335,
            ..RigState::default()
        });
        assert_eq!(rig.playing(), "b/b", "another controller switched it");
        assert_eq!(rig.take_peak(), 0.5);
        assert_eq!(rig.health().round_trip_frames, 335, "a phone shows the rig's own delay");
        rig.heard_state(&RigState {
            playing: "x/x".into(),
            ..RigState::default()
        });
        assert_eq!(rig.playing(), "b/b", "a patch it doesn't know is ignored");
    }

    #[test]
    fn a_split_dragged_sends_only_where_it_is_now() {
        let chain = Chain::serial("a", vec![Block::signal("eq", "eq")]);
        let layer = chain.lanes[0].name.clone();
        let rig = rig(&Patches {
            patches: vec![("a/a".into(), chain)],
            playing: "a/a".into(),
        });
        let up = |transpose| Notes {
            transpose,
            ..Notes::default()
        };
        let sent = |transpose| Command::Notes {
            patch: "a/a".into(),
            layer: layer.clone(),
            notes: Box::new(up(transpose)),
        };
        for semitones in [1, 2, 3] {
            assert_eq!(rig.set_notes("a/a", &layer, &up(semitones)), Ok(()));
        }
        assert!(rig.bypass("a/a", "eq", true));
        assert_eq!(rig.set_notes("a/a", &layer, &up(4)), Ok(()));
        let out = rig.take_outgoing();
        assert_eq!((out.len(), &out[0], &out[2]), (3, &sent(3), &sent(4)));
        let text = serde_json::to_string(&out[0]).unwrap();
        assert_eq!(serde_json::from_str::<Command>(&text).unwrap(), out[0]);
    }

    #[test]
    fn commands_are_plain_json() {
        let text = serde_json::to_string(&Command::Play("clean/clean".into())).unwrap();
        assert_eq!(text, r#"{"play":"clean/clean"}"#);
        assert_eq!(serde_json::from_str::<Command>(r#""unload""#).unwrap(), Command::Unload);
    }
}
