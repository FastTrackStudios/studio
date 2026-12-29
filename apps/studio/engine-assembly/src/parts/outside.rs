//! Requests from outside the app (an agent, the command line, HTTP): run as
//! any other, after what only the registry can tell. A chain is a
//! contract's and holds any name, so an effect that doesn't exist, or a
//! parameter one doesn't have, would be kept and do nothing; here it's
//! refused, naming what there is ([`effect_making::Vocabulary`]). The app's
//! own edits, and opening a session, never come through here.
//!
//! Part of [`Engine`] (see the crate's README for what goes where).

use actions::{Action, Refusal, Request};
use effect_chains::EffectChains;
use effect_making::{BuiltInsRef, Holds, Vocabulary};
use plugin_host::PluginHostRef;
use project::Project as _;
use signal::Block;

use crate::{
    Engine,
    effects::{BLOCKS, moves_a_hit},
    rig,
};

impl Engine {
    /// [`run`](Self::run), for a request from outside the app: refused
    /// first if it puts in an effect or a parameter that doesn't exist.
    ///
    /// # Errors
    /// What `run` refuses, and an effect or a parameter nothing here has.
    pub fn run_from_outside(&self, request: Request) -> Result<Option<serde_json::Value>, Refusal> {
        self.check_from_outside(&request.action)?;
        self.run(request)
    }

    /// [`run_from_outside`](Self::run_from_outside)'s check alone, for a
    /// host that runs the request itself (a window), on the open song.
    ///
    /// # Errors
    /// An effect or a parameter nothing here has.
    pub fn check_from_outside(&self, action: &Action) -> Result<(), Refusal> {
        if matches!(action, Action::Effects(_)) {
            self.check_effects(&self.project.state().effects, action)
        } else {
            Ok(())
        }
    }

    /// [`check_from_outside`](Self::check_from_outside) against `chains`,
    /// a window's own, which may hold edits the engine hasn't yet.
    ///
    /// # Errors
    /// An effect or a parameter nothing here has.
    pub fn check_from_outside_on(&self, chains: &EffectChains, action: &Action) -> Result<(), Refusal> {
        self.check_effects(chains, action)
    }

    /// `action` on the project's `chains`: whether the effects and parameters
    /// it adds are ones this engine has.
    pub(crate) fn check_effects(&self, chains: &EffectChains, action: &Action) -> Result<(), Refusal> {
        let Action::Effects(action) = action else { return Ok(()) };
        let host = self.plugin_host();
        with_vocabulary(&self.built_ins(), host.as_ref(), |words| words.check(chains, action)).map_err(Refusal::Effects)
    }
}

/// Each value `block` holds that nothing here takes, by its name.
pub(crate) fn unread(block: &Block, built_ins: &BuiltInsRef, host: Option<&PluginHostRef>) -> Vec<signal::SignalError> {
    let hits = project_graph::hit_group(block).is_some();
    let read_elsewhere = |why: &signal::SignalError| matches!(why, signal::SignalError::UnknownParameter { parameter, .. } if hits && moves_a_hit(parameter));
    let mut unread = with_vocabulary(built_ins, host, |words| words.unread(block));
    unread.retain(|why| !read_elsewhere(why));
    unread
}

/// `ask` of the effects this engine has.
fn with_vocabulary<T>(built_ins: &BuiltInsRef, host: Option<&PluginHostRef>, ask: impl FnOnce(&Vocabulary<'_>) -> T) -> T {
    // What the engine makes itself, beside the app's.
    let own: Vec<&str> = BLOCKS.iter().copied().chain([project_graph::effects::SIGNAL, rig::NAME]).collect();
    let hosted = |name: &str| {
        use plugin_host::{Format, PluginHost as _, PluginId};
        host.is_some_and(|host| host.find(PluginId::new(Format::BuiltIn, name.to_owned())).is_some())
    };
    ask(&Vocabulary {
        built_ins: built_ins.as_ref(),
        own: &own,
        hosted: &hosted,
        holds: &holds,
    })
}

/// What a Signal fx's state is: a rig's patches, or its one chain.
fn holds(block: &Block) -> Holds {
    if let Some(patches) = rig::patches_of(block) {
        return Holds::Patches(patches.patches);
    }
    let signal = matches!(&block.kind, signal::BlockKind::Signal(kind) if kind == project_graph::effects::SIGNAL);
    let chain = block
        .state
        .as_deref()
        .filter(|_| signal)
        .and_then(|state| serde_json::from_str(state).ok());
    chain.map_or(Holds::Nothing, Holds::Chain)
}
