//! The rig's control calls ([`Command`], `signal-rig-link`'s: the messages
//! a `LinkedRig` sends) carried out on the running rig: what the page posts
//! to the worklet (`port.postMessage`, then `abi`'s `sig_command`).

use serde_json::{Value, json};
use signal_engine::patches::PatchesControl;

use signal_rig_link::Command;

/// The reply to a load: the patches and the one playing.
#[must_use]
pub fn loaded(control: &PatchesControl) -> Value {
    json!({ "patches": control.patches(), "playing": control.playing() })
}

/// `command` on the rig's control. Load, unload and wanted are the
/// module's (they change which rig there is).
///
/// # Errors
///
/// Why the rig refused it.
pub fn control(control: &PatchesControl, command: Command) -> Result<Value, String> {
    let done = |ok: bool, why: &str| if ok { Ok(Value::Bool(true)) } else { Err(why.to_owned()) };
    match command {
        Command::Play(id) => done(control.play(&id), "no such patch"),
        Command::Set {
            patch,
            block,
            parameter,
            value,
        } => done(control.set(&patch, &block, &parameter, value), "no such block"),
        Command::Bypass { patch, block, bypass } => done(control.bypass(&patch, &block, bypass), "no such block"),
        Command::Notes { patch, layer, notes } => control
            .set_notes(&patch, &layer, &notes)
            .map(|()| Value::Bool(true))
            .map_err(|why| why.to_string()),
        Command::Tempo(bpm) => {
            control.follow_tempo(bpm);
            Ok(Value::Bool(true))
        }
        Command::Mute(muted) => {
            control.mute_input(muted);
            Ok(Value::Bool(true))
        }
        Command::Replace { id, chain } => control
            .replace_patch(&id, &chain)
            .map(|()| Value::Bool(true))
            .map_err(|why| why.to_string()),
        Command::Panic { patches } => control.panic(&patches).map(|()| Value::Bool(true)).map_err(|why| why.to_string()),
        Command::State => Ok(json!({
            "patches": control.patches(),
            "playing": control.playing(),
            "peak": control.take_peak(),
            "blocks": control.blocks(),
            // The patch's own: the page adds its device's, which only it knows.
            "round_trip_frames": control.latency(),
        })),
        Command::Heard => Ok(json!(control.heard())),
        // The page keeps its own profile.
        Command::Keep { .. } | Command::KeepProfile { .. } | Command::Save | Command::Of { .. } => Ok(Value::Bool(true)),
        Command::Load { .. } | Command::Unload | Command::Wanted { .. } => Err("the module's, not the rig's".into()),
    }
}
