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
    pub(crate) fn run_lighting(&self, action: &actions::Action, request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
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
            // The lights read back (#1151): from the bytes the outlet last
            // published and the patch, so what the rig got.
            Action::LightsRead(read) => {
                lights::check(read).map_err(Refusal::from)?;
                Ok(answer(serde_json::to_value(self.lights_read(*read))))
            }
            // A press on the show's desk (#1149): the contract's rule over what's
            // pressed now, by whoever pressed it; the lights have it from
            // the next frame (the desk is played as one more item).
            Action::Playback(press) => {
                let lighting = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.clone();
                let desk = self.project.state().show.desk.clone();
                let by = playback::Owner::Hand { by: format!("person {}", request.by.person.0) };
                let next = self.live_now(&lighting).apply(&desk, press, &by, self.playhead()).map_err(Refusal::Playback)?;
                lighting.set_live(next.clone());
                Ok(answer(serde_json::to_value(next)))
            }
            // What's pressed on the desk now, the holds that have ended
            // dropped.
            Action::PlaybackRead(playback::PlaybackRead::DeskState) => {
                let lighting = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.clone();
                Ok(answer(serde_json::to_value(self.live_now(&lighting))))
            }
            // What a lighting item plays that no press of the desk could.
            Action::LightingItemRead(lighting_item::LightingItemRead::Unreachable { item }) => {
                let project = self.project.state();
                let found = project.items.get(*item).ok_or(Refusal::LightingItem(lighting_item::LightingItemError::NoSuchItem { id: *item }))?;
                let lights = (found.kind == lighting_item::KIND)
                    .then(|| lighting_item::LightingItem::from_data(&found.data))
                    .flatten()
                    .ok_or(Refusal::LightingItem(lighting_item::LightingItemError::NotLighting { id: *item }))?;
                Ok(answer(serde_json::to_value(desk_items::unreachable(&lights, &project.show.desk))))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// The desk live at the playhead: a hold whose column's next clip has
    /// come (or whose bars have run out) dropped, and the desk kept so
    /// (#1149 step 5), so what's read and what's pressed next agree with
    /// what plays.
    fn live_now(&self, lighting: &lighting_item_player::LightingSource) -> playback::Live {
        let project = self.project.state();
        let items: Vec<item::Item> = project.items.all().iter().filter(|item| item.kind == lighting_item::KIND).cloned().collect();
        let live = lighting.live();
        let now = desk_items::expire(&live, &items, &project.tempo, self.playhead());
        if now != live {
            lighting.set_live(now.clone());
        }
        now
    }

    /// `read` answered from the lights the outlet last published: none
    /// when the project has no lighting (no universe published).
    fn lights_read(&self, read: lights::LightsRead) -> Option<serde_json::Value> {
        let sent = self.lights()?;
        let project = self.project.state();
        let answer = |value: Result<serde_json::Value, serde_json::Error>| value.expect("our own values serialize");
        match read {
            lights::LightsRead::Frame { universe, bytes } => {
                let readings = stage_picture::readings(&project.patch, &project.fixtures, |n| sent.universe(n));
                let groups = project.patch.groups();
                let fixtures = readings
                    .into_iter()
                    .filter(|reading| universe.is_none_or(|u| reading.address.is_some_and(|(at, _)| at == u)))
                    .map(|reading| lights::FixtureLight {
                        chan: reading.fixture.chan,
                        groups: groups.iter().filter(|group| group.chans.contains(&reading.fixture.chan)).map(|group| group.name.clone()).collect(),
                        address: reading.address,
                        place: reading.placed.then_some((reading.fixture.x, reading.fixture.y)),
                        level: reading.fixture.intensity,
                        colour: reading.fixture.colour.map(|c| f32::from(c) / 255.0),
                        pan: reading.fixture.pan,
                        tilt: reading.fixture.tilt,
                        strobe: reading.strobe,
                        name: reading.fixture.name,
                    })
                    .collect();
                let universes = if bytes {
                    sent.numbers.iter().zip(&sent.levels).filter(|(n, _)| **n != 0 && universe.is_none_or(|u| u == **n)).map(|(n, levels)| lights::UniverseBytes { universe: *n, bytes: levels.to_vec() }).collect()
                } else {
                    Vec::new()
                };
                Some(answer(serde_json::to_value(lights::LightsFrame { fixtures, universes })))
            }
            lights::LightsRead::Picture { width, height } => {
                use base64::Engine as _;
                let picture = stage_picture::picture(&project.patch, &project.fixtures, |n| sent.universe(n));
                let png = stage_picture::png(&picture, (width, height));
                Some(answer(serde_json::to_value(lights::StagePng { width, height, png_base64: base64::engine::general_purpose::STANDARD.encode(png) })))
            }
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
