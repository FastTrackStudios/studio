//! The rig link over a session carrier (`docs/apps.md`, Signal's remote
//! hosting): a Signal device serving the rig it plays ([`RigServer`]) to
//! controllers on other machines ([`RigDial`]), each a [`LinkedRig`] on
//! the controller's screen.
//!
//! ```text
//!  controller: screen ─▶ LinkedRig ─▶ RigDial ──Command──▶ RigServer ─▶ the rig (LiveRig)
//!                           ▲                                  │
//!                           └────── FromRig (Rig, State) ◀─────┘
//! ```
//!
//! Loading is the device's own choice: a controller's Load arrives as
//! [`Asked::Load`] for the device's app to do (or refuse), which then says
//! what it serves ([`RigServer::serve`]). Nothing here waits or spawns;
//! each side is polled by its app's clock.

use std::sync::Arc;

use carrier::{Carrier as _, CarrierRef, Event, PeerId, To};
use serde::{Deserialize, Serialize};
use signal::Patches;
use signal_performance::{LiveRig, Profile};

use crate::{Command, LinkedRig, ParametersOf, RigState};

/// The device serving the rig: its own peer on its relay.
pub const RIG: PeerId = PeerId(1);

/// What the device says to its controllers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromRig {
    /// It plays `rig` (a profile, or patches alone) at `rate`.
    Rig {
        rig: serde_json::Value,
        rate: u32,
        /// Which of the rigs it has played ([`Command::Of`]); 0: an older
        /// device, which doesn't say.
        #[serde(default)]
        serial: u64,
    },
    /// It plays nothing; why the last Load failed, if it did.
    NoRig { failed: Option<String> },
    /// The answer to [`Command::State`].
    State(RigState),
    /// The answer to [`Command::Heard`].
    Heard(Vec<f32>),
}

/// What a controller asked the device's app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// Load this rig (a profile, or patches alone) and play it.
    Load(serde_json::Value),
    /// Stop and free the rig.
    Unload,
    /// Save the rig's profile to the library.
    Save,
    /// Patch `id` built again, with what its edits left of it: a
    /// controller's chain hasn't what was turned here, nor the song's own.
    Rebuild(String),
}

/// How many polls a patch built again waits for the edit it's of.
const EDIT_COMES: u8 = 4;

fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    // Plain values of strings and numbers: they always serialise.
    serde_json::to_vec(message).unwrap_or_default()
}

/// The patches a rig's value holds: a whole profile's, or patches alone.
#[must_use]
pub fn patches_in(rig: &serde_json::Value) -> Option<Patches> {
    if let Ok(profile) = serde_json::from_value::<Profile>(rig.clone()) {
        return Some(profile.rig_patches());
    }
    serde_json::from_value::<Patches>(rig.clone()).ok()
}

/// The device's side: the rig it plays, served to every controller.
pub struct RigServer {
    carrier: CarrierRef,
    served: Option<(Arc<dyn LiveRig>, serde_json::Value)>,
    failed: Option<String>,
    /// What controllers changed of the rig's sound, for the app to keep.
    edits: Vec<Command>,
    /// The controllers whose tuner mutes the instrument.
    muted: std::collections::BTreeSet<PeerId>,
    /// Which rig is served, by count: another profile is another.
    serial: u64,
    another: bool,
    /// The rig each controller speaks of, those that say.
    speaks_of: std::collections::BTreeMap<PeerId, u64>,
    /// Patches controllers built again, whose edit is still to come: how many
    /// polls ago.
    rebuilt: std::collections::BTreeMap<String, u8>,
}

/// Whether `a` and `b` are the same rig, edited or not: the profile's name.
fn same_rig(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    match (a.get("name"), b.get("name")) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

impl RigServer {
    /// Serving nothing yet, on `carrier` (as [`RIG`]).
    #[must_use]
    pub fn new(carrier: CarrierRef) -> RigServer {
        RigServer {
            carrier,
            served: None,
            failed: None,
            edits: Vec::new(),
            muted: std::collections::BTreeSet::new(),
            serial: 0,
            another: false,
            speaks_of: std::collections::BTreeMap::new(),
            rebuilt: std::collections::BTreeMap::new(),
        }
    }

    /// The edits controllers asked to be kept ([`Command::Keep`]) since the
    /// last call: the profile the rig is made of has them too, or they're
    /// gone when it's made again and unsaid to the next controller.
    pub fn take_edits(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.edits)
    }

    /// The controllers there now.
    #[must_use]
    pub fn controllers(&self) -> usize {
        self.carrier.peers().len()
    }

    /// What's served next is another rig, whatever it's called: what the
    /// controllers still ask of the last isn't for it.
    pub fn another(&mut self) {
        self.another = true;
    }

    /// Serve `rig` (playing the profile or patches `value`), or nothing
    /// (`failed`: why a Load didn't); every controller is told.
    pub fn serve(&mut self, rig: Option<(Arc<dyn LiveRig>, serde_json::Value)>, failed: Option<String>) {
        self.heard_again();
        let same = matches!((&self.served, &rig), (Some((_, was)), Some((_, now))) if same_rig(was, now));
        if std::mem::take(&mut self.another) || !same {
            self.serial += 1;
        }
        self.served = rig;
        self.rebuilt.clear();
        self.failed = failed;
        let said = self.said();
        let _ = self.carrier.send(To::Everyone, encode(&said));
    }

    fn said(&self) -> FromRig {
        match &self.served {
            Some((rig, value)) => FromRig::Rig {
                rig: value.clone(),
                rate: rig.rate(),
                serial: self.serial,
            },
            None => FromRig::NoRig {
                failed: self.failed.clone(),
            },
        }
    }

    /// The controllers' commands since the last poll: each played on the
    /// rig served (answered when it asks), a newcomer told what's served;
    /// Load and Unload handed back for the app to do. `now` keeps the edits
    /// it's given and says the profile as it is then, for the newcomer
    /// (none: as it was served).
    pub fn poll(&mut self, mut now: impl FnMut(Vec<Command>) -> Option<serde_json::Value>) -> Vec<Asked> {
        let mut asked = Vec::new();
        self.rebuilt.values_mut().for_each(|polls| *polls += 1);
        for event in self.carrier.receive() {
            match event {
                Event::Joined { peer } => {
                    // Back before it was missed: its tuner's word is gone.
                    self.mute(peer, false);
                    self.speaks_of.remove(&peer);
                    let edits = std::mem::take(&mut self.edits);
                    if let (Some((_, value)), Some(now)) = (&mut self.served, now(edits)) {
                        *value = now;
                    }
                    let said = self.said();
                    let _ = self.carrier.send(To::Peer(peer), encode(&said));
                }
                Event::Received { from, bytes } => {
                    let Ok(command) = serde_json::from_slice::<Command>(&bytes) else {
                        continue;
                    };
                    if let Some(answer) = self.play(from, command, &mut asked) {
                        let _ = self.carrier.send(To::Peer(from), encode(&answer));
                    }
                }
                // Gone with its tuner up: the instrument is heard again.
                Event::Left { peer } => {
                    self.mute(peer, false);
                    self.speaks_of.remove(&peer);
                }
            }
        }
        // Built once its edit is here too, or isn't coming.
        let edits = &self.edits;
        let kept = |id: &str| edits.iter().any(|edit| matches!(edit, Command::Keep { id: of, .. } if of == id));
        self.rebuilt.retain(|id, polls| {
            let ready = *polls >= EDIT_COMES || kept(id);
            if ready {
                asked.push(Asked::Rebuild(id.clone()));
            }
            !ready
        });
        asked
    }

    /// Whether what `peer` asks is of a rig it had before this one: held up
    /// on the way, it's nothing to do with the patches of that name here.
    fn is_late(&self, peer: PeerId) -> bool {
        self.speaks_of.get(&peer).is_some_and(|serial| *serial != self.serial)
    }

    /// The player plays on at the rig itself: no controller's tuner keeps the
    /// instrument muted.
    pub fn heard_again(&mut self) {
        if !std::mem::take(&mut self.muted).is_empty()
            && let Some((rig, _)) = &self.served
        {
            rig.mute_input(false);
        }
    }

    /// `peer`'s tuner up or down: the instrument is muted while any is. One
    /// that muted nothing unmutes nothing: the player may be tuning here.
    fn mute(&mut self, peer: PeerId, muted: bool) {
        let changed = if muted { self.muted.insert(peer) } else { self.muted.remove(&peer) };
        if let Some((rig, _)) = self.served.as_ref().filter(|_| changed) {
            rig.mute_input(!self.muted.is_empty());
        }
    }

    fn play(&mut self, from: PeerId, command: Command, asked: &mut Vec<Asked>) -> Option<FromRig> {
        if let Command::Of { serial } = command {
            self.speaks_of.insert(from, serial);
            return None;
        }
        if self.is_late(from) && !matches!(command, Command::Load { .. } | Command::Unload | Command::Mute(false)) {
            return None;
        }
        match command {
            Command::Load { rig } => {
                asked.push(Asked::Load(rig));
                return None;
            }
            Command::Unload => {
                asked.push(Asked::Unload);
                return None;
            }
            // A controller's own business: it fetches nothing from here.
            Command::Wanted { .. } => return None,
            Command::Mute(muted) => {
                self.mute(from, muted);
                return None;
            }
            Command::Save => {
                asked.extend(self.served.is_some().then_some(Asked::Save));
                return None;
            }
            Command::Keep { .. } | Command::KeepProfile { .. } => {
                self.edits.extend(self.served.is_some().then_some(command));
                return None;
            }
            _ => {}
        }
        let (rig, value) = self.served.as_ref()?;
        match command {
            Command::Play(id) => {
                rig.play(&id);
            }
            Command::Set {
                patch,
                block,
                parameter,
                value,
            } => {
                rig.set(&patch, &block, &parameter, value);
            }
            Command::Bypass { patch, block, bypass } => {
                rig.bypass(&patch, &block, bypass);
            }
            Command::Notes { patch, layer, notes } => {
                let _ = rig.set_notes(&patch, &layer, &notes);
            }
            Command::Tempo(bpm) => rig.follow_tempo(bpm),
            // A profile's is the app's to build, once its edit is kept;
            // patches alone nobody else has.
            Command::Replace { id, .. } if value.get("stacks").is_some() => {
                self.rebuilt.insert(id, 0);
            }
            Command::Replace { id, chain } => {
                let _ = rig.replace_patch(&id, &chain);
            }
            Command::Panic { patches } => {
                let _ = rig.panic(&patches);
            }
            Command::State => {
                return Some(FromRig::State(RigState {
                    patches: rig.patches(),
                    playing: rig.playing(),
                    peak: rig.take_peak(),
                    blocks: 0,
                    round_trip_frames: rig.health().round_trip_frames,
                }));
            }
            Command::Heard => return Some(FromRig::Heard(rig.heard())),
            Command::Load { .. }
            | Command::Unload
            | Command::Wanted { .. }
            | Command::Keep { .. }
            | Command::KeepProfile { .. }
            | Command::Save
            | Command::Of { .. }
            | Command::Mute(_) => {}
        }
        None
    }
}

/// How a controller's link to the device stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Dialled {
    /// The device isn't there (yet).
    Waiting,
    /// There, playing nothing; why its last Load failed, if it did.
    NoRig { failed: Option<String> },
    /// There, playing a rig: the screen's [`LinkedRig`] mirrors it.
    Rig,
}

/// A controller's side: the device's rig as a [`LinkedRig`].
pub struct RigDial {
    carrier: CarrierRef,
    parameters_of: ParametersOf,
    linked: Option<(Arc<LinkedRig>, serde_json::Value)>,
    state: Dialled,
}

impl RigDial {
    /// The controller on `carrier`; a block's parameters for a face from
    /// `parameters_of` (the built-ins' contracts: [`crate::builtin_parameters`]).
    #[must_use]
    pub fn new(carrier: CarrierRef, parameters_of: ParametersOf) -> RigDial {
        RigDial {
            carrier,
            parameters_of,
            linked: None,
            state: Dialled::Waiting,
        }
    }

    /// Ask the device to load `rig` (a profile, or patches alone); whether
    /// it went (not while the device isn't there).
    pub fn load(&self, rig: serde_json::Value) -> bool {
        self.there() && self.carrier.send(To::Peer(RIG), encode(&Command::Load { rig })).is_ok()
    }

    /// Ask the device to stop its rig; whether it went.
    pub fn unload(&self) -> bool {
        self.there() && self.carrier.send(To::Peer(RIG), encode(&Command::Unload)).is_ok()
    }

    fn there(&self) -> bool {
        self.carrier.peers().contains(&RIG)
    }

    /// How it stands.
    #[must_use]
    pub fn state(&self) -> &Dialled {
        &self.state
    }

    /// The device's rig as the screen reaches it, and what it plays.
    #[must_use]
    pub fn linked(&self) -> Option<(Arc<LinkedRig>, serde_json::Value)> {
        self.linked.clone()
    }

    /// The screen's calls sent; the device's answers heard. Whether what
    /// the device serves changed (a new rig, or none): the screen is made
    /// again.
    pub fn poll(&mut self) -> bool {
        if let Some((linked, _)) = &self.linked {
            for command in linked.take_outgoing() {
                let _ = self.carrier.send(To::Peer(RIG), encode(&command));
            }
        }
        let mut changed = false;
        for event in self.carrier.receive() {
            match event {
                Event::Received { from, bytes } if from == RIG => match serde_json::from_slice::<FromRig>(&bytes) {
                    Ok(FromRig::Rig { rig, rate, serial }) => {
                        if serial != 0 {
                            let _ = self.carrier.send(To::Peer(RIG), encode(&Command::Of { serial }));
                        }
                        if self.linked.as_ref().is_some_and(|(_, value)| *value == rig) {
                            continue;
                        }
                        let Some(patches) = patches_in(&rig) else { continue };
                        let linked = LinkedRig::new(&patches, rate, self.parameters_of.clone()).kept(serial != 0);
                        self.linked = Some((Arc::new(linked), rig));
                        self.state = Dialled::Rig;
                        changed = true;
                    }
                    Ok(FromRig::NoRig { failed }) => {
                        changed |= self.linked.take().is_some() || self.state != (Dialled::NoRig { failed: failed.clone() });
                        self.state = Dialled::NoRig { failed };
                    }
                    Ok(FromRig::State(state)) => {
                        if let Some((linked, _)) = &self.linked {
                            linked.heard_state(&state);
                        }
                    }
                    Ok(FromRig::Heard(frames)) => {
                        if let Some((linked, _)) = &self.linked {
                            linked.heard_frames(frames);
                        }
                    }
                    Err(_) => {}
                },
                Event::Left { peer } if peer == RIG => {
                    changed |= self.linked.take().is_some();
                    self.state = Dialled::Waiting;
                }
                Event::Received { .. } | Event::Joined { .. } | Event::Left { .. } => {}
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use carrier_fake::FakeNetwork;
    use signal::{Block, Chain};
    use signal_performance_fake::FakeRig;

    use super::*;
    use crate::builtin_parameters;

    fn patches() -> Patches {
        Patches {
            patches: vec![
                ("a/a".into(), Chain::serial("a", vec![Block::signal("eq", "eq")])),
                ("b/b".into(), Chain::serial("b", vec![])),
            ],
            playing: "a/a".into(),
        }
    }

    #[test]
    fn a_controller_loads_the_devices_rig_and_plays_it_from_afar() {
        let network = FakeNetwork::new();
        let mut server = RigServer::new(Arc::new(network.join(RIG)));
        let mut dial = RigDial::new(Arc::new(network.join(PeerId(7))), Arc::new(builtin_parameters));
        server.poll(|_| None);
        dial.poll();
        assert_eq!(*dial.state(), Dialled::NoRig { failed: None }, "the device says it plays nothing");

        let value = serde_json::to_value(patches()).unwrap();
        assert!(dial.load(value.clone()));
        assert_eq!(
            server.poll(|_| None),
            vec![Asked::Load(value.clone())],
            "loading is the device's to do"
        );
        let rig = Arc::new(FakeRig::new(&patches()));
        server.serve(Some((rig.clone(), value)), None);
        assert!(dial.poll(), "the controller hears the rig");
        let (linked, _) = dial.linked().expect("a linked rig");

        assert!(linked.play("b/b"));
        dial.poll();
        server.poll(|_| None);
        assert_eq!(rig.playing(), "b/b", "the press played on the device");

        server.serve(None, Some("no interface".into()));
        assert!(dial.poll());
        assert!(dial.linked().is_none());
        assert_eq!(
            *dial.state(),
            Dialled::NoRig {
                failed: Some("no interface".into())
            }
        );
    }

    /// A knob turned from afar is handed to the app to keep, and the next
    /// controller is told the profile as it is by then.
    #[test]
    fn what_a_controller_turns_is_kept_and_told_to_the_next() {
        let network = FakeNetwork::new();
        let mut server = RigServer::new(Arc::new(network.join(RIG)));
        let value = serde_json::to_value(patches()).unwrap();
        server.serve(Some((Arc::new(FakeRig::new(&patches())), value)), None);
        let mut dial = RigDial::new(Arc::new(network.join(PeerId(7))), Arc::new(builtin_parameters));
        server.poll(|_| None);
        dial.poll();
        let (linked, _) = dial.linked().expect("a linked rig");
        // Heard, a song's own say: nothing of the profile's.
        assert!(linked.bypass("a/a", "eq", true));
        let was = patches().patches[0].1.clone();
        let mut edited = was.clone();
        for bypass in [true, false, true] {
            edited.lanes[0].blocks[0].bypass = bypass;
            linked.keep("a/a", &was, &edited);
        }
        dial.poll();
        server.poll(|_| None);
        let edits = server.take_edits();
        assert!(
            matches!(&edits[..], [Command::Keep { id, now, .. }] if id == "a/a" && *now == edited),
            "{edits:?}"
        );
        assert!(server.take_edits().is_empty(), "once");

        let mut now = patches();
        now.playing = "b/b".into();
        let now = serde_json::to_value(now).unwrap();
        let mut late = RigDial::new(Arc::new(network.join(PeerId(9))), Arc::new(builtin_parameters));
        server.poll(|_| Some(now.clone()));
        assert!(late.poll());
        assert_eq!(late.linked().expect("a linked rig").1, now);
    }

    #[test]
    fn a_late_controller_is_told_what_plays() {
        let network = FakeNetwork::new();
        let mut server = RigServer::new(Arc::new(network.join(RIG)));
        let value = serde_json::to_value(patches()).unwrap();
        server.serve(Some((Arc::new(FakeRig::new(&patches())), value)), None);
        let mut dial = RigDial::new(Arc::new(network.join(PeerId(9))), Arc::new(builtin_parameters));
        server.poll(|_| None);
        assert!(dial.poll());
        assert_eq!(*dial.state(), Dialled::Rig);
    }

    fn profile(name: &str) -> serde_json::Value {
        let mut profile = signal_performance::worship_guitar("/made/up");
        profile.name = name.into();
        serde_json::to_value(profile).unwrap()
    }

    /// What a phone sent for the rig before this one, held up by the Wi-Fi,
    /// doesn't land on this one's patch of the same name.
    #[test]
    fn an_edit_held_up_on_the_way_doesnt_land_on_another_rig() {
        let network = FakeNetwork::new();
        let mut server = RigServer::new(Arc::new(network.join(RIG)));
        let rig = Arc::new(FakeRig::new(&patches()));
        server.serve(Some((rig.clone(), profile("first"))), None);
        let mut dial = RigDial::new(Arc::new(network.join(PeerId(7))), Arc::new(builtin_parameters));
        server.poll(|_| None);
        dial.poll();
        dial.poll();
        server.poll(|_| None);
        let (linked, _) = dial.linked().expect("a linked rig");
        assert!(linked.save_kept());
        let chain = patches().patches[0].1.clone();
        linked.keep("a/a", &chain, &Chain::serial("a", vec![]));
        // Another song's rig of the same name.
        server.another();
        server.serve(Some((rig.clone(), profile("first"))), None);
        dial.poll();
        assert!(server.poll(|_| None).is_empty(), "the save was the first rig's");
        assert!(server.take_edits().is_empty(), "so was the edit");
        dial.poll();
        let (linked, _) = dial.linked().expect("the second rig");
        linked.keep("a/a", &chain, &Chain::serial("a", vec![]));
        assert!(linked.save_kept());
        dial.poll();
        assert_eq!(server.poll(|_| None), [Asked::Save]);
        assert_eq!(server.take_edits().len(), 1);
    }

    /// A patch a phone changed the blocks of is built by the device, once
    /// the edit is there: its own turns since are in it.
    #[test]
    fn a_patch_built_from_a_phone_is_the_devices_to_build() {
        let network = FakeNetwork::new();
        let mut server = RigServer::new(Arc::new(network.join(RIG)));
        server.serve(Some((Arc::new(FakeRig::new(&patches())), profile("first"))), None);
        let phone = network.join(PeerId(7));
        let chain = patches().patches[0].1.clone();
        let say = |command: &Command| phone.send(To::Peer(RIG), encode(command)).unwrap();
        say(&Command::Replace {
            id: "a/a".into(),
            chain: chain.clone(),
        });
        assert!(server.poll(|_| None).is_empty(), "its edit isn't here yet");
        say(&Command::Keep {
            id: "a/a".into(),
            was: chain.clone(),
            now: chain,
        });
        assert_eq!(server.poll(|_| None), [Asked::Rebuild("a/a".into())]);
        assert!(server.poll(|_| None).is_empty(), "once");
    }

    /// A phone that goes with its tuner up doesn't leave the rig mute.
    #[test]
    fn a_controller_gone_with_its_tuner_up_leaves_the_rig_heard() {
        let network = FakeNetwork::new();
        let mut server = RigServer::new(Arc::new(network.join(RIG)));
        let value = serde_json::to_value(patches()).unwrap();
        let rig = Arc::new(FakeRig::new(&patches()));
        server.serve(Some((rig.clone(), value)), None);
        let mut dial = RigDial::new(Arc::new(network.join(PeerId(7))), Arc::new(builtin_parameters));
        server.poll(|_| None);
        dial.poll();
        let (linked, _) = dial.linked().expect("a linked rig");
        linked.mute_input(true);
        dial.poll();
        server.poll(|_| None);
        assert!(rig.told().muted);
        server.heard_again();
        assert!(!rig.told().muted, "the player played on at the rig");
        linked.mute_input(true);
        dial.poll();
        server.poll(|_| None);
        assert!(rig.told().muted);
        drop((linked, dial));
        server.poll(|_| None);
        assert!(!rig.told().muted);
    }
}
