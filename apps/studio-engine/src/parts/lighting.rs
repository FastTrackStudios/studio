//! Lighting: the cue list by hand, the lights now, and where DMX goes.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s lighting actions (its arms, as they were).
    pub(crate) fn run_lighting(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // The cue list by hand: the cue the show's rule takes, played
            // over every lighting item from the next frame.
            Action::Hand(hand) => {
                let lighting = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.clone();
                let next = self.project.state().show.hand(lighting.hand(), *hand).map_err(Refusal::from)?;
                lighting.take_hand(next);
                Ok(answer(serde_json::to_value(next)))
            }
            // Where the lights go out (WIRING.md 2): refused as not served
            // when no DMX output is configured.
            Action::DmxOutput(output) => match self.dmx_out() {
                Some(out) => {
                    use dmx_out::DmxOut as _;
                    out.execute(output.clone()).map(|()| None).map_err(Refusal::from)
                }
                None => Err(Refusal::Action(actions::ActionError::NotServed { name: action.name().to_string() })),
            },
            Action::DmxOutputRead(read) => match (self.dmx_out(), read) {
                (Some(out), dmx_out::OutputRead::ListOutputs) => {
                    use dmx_out::DmxOut as _;
                    Ok(answer(serde_json::to_value(out.outputs())))
                }
                (Some(out), dmx_out::OutputRead::OutputStatus) => {
                    use dmx_out::DmxOut as _;
                    Ok(answer(serde_json::to_value(out.status())))
                }
                (None, _) => Err(Refusal::Action(actions::ActionError::NotServed { name: action.name().to_string() })),
            },
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// The cue taken by hand over the lighting items, if one is.
    pub fn hand(&self) -> Option<(show::CueListId, show::CueId)> {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.hand()
    }

    /// The lights as they leave the engine: every universe the lighting
    /// outlet last published (what DMX out sends), as the stage reads them.
    /// None when the project has no lighting.
    pub fn lights(&self) -> Option<dmx_outlet::Lights> {
        self.lights.lights()
    }

    /// Where the lighting goes from now on: an output service (the network,
    /// or an in-memory one in a test), or nowhere.
    pub fn set_dmx_out(&self, out: Option<DmxOutRef>) {
        self.dmx.set(out);
    }

    /// The DMX output the lighting goes to: its outputs listed, a universe
    /// patched to one (`dmx_out::OutputAction`).
    pub fn dmx_out(&self) -> Option<DmxOutRef> {
        self.dmx.get()
    }

    /// Offer the lighting outlet's universes to the DMX output now, stamped
    /// `at` seconds (what the forwarding thread does a few dozen times a
    /// second). Whether there was anything to offer.
    pub fn send_lights(&self, at: f64) -> bool {
        let offered = self.lights.lights().is_some() && self.dmx.get().is_some();
        dmx_outlet::forward_once(&self.lights, &self.dmx, at);
        offered
    }
}
