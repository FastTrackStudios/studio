//! Writing automation by hand (automation 07): every touch, from the
//! pointer, a surface, MIDI learn or an agent, goes through the writer
//! (`automation-writer`), which runs the modes' state machine. What it says
//! for the engine is done here (a fader holds the hand's value, trims, glides
//! back, or the strip's own value is set); a finished pass is one project
//! action, so one undo step.
//!
//! Held here: a track's, a send's and the master's volume and pan (their
//! faders), and an effect's parameter, held in its slot over its envelope
//! till the pass that was written plays there instead.
//!
//! A hosted plug-in's parameter moved in its own window with no envelope
//! being written is the plug-in's own value: its whole state is kept in the
//! document when the gesture ends (or, for a plug-in that sends values
//! with no gestures, once they've been quiet for [`QUIET`]), so it's saved
//! and undone like any edit (#1638).

#[allow(unused_imports)]
use crate::*;

use automation_writer::{AutomationWriter, Written};
use automation_writing::{Effect, Transport as Moved, UnderWay, Writer as _, WritingAction};
use home_machine::desk::Hand;
use parameters::{Address, Holder, ParameterId, strip};
use strip_fader::{Held, Hold};

mod taken_back;

/// The writer, and what each fader is holding.
pub(crate) struct Writing {
    pub(crate) writer: AutomationWriter,
    holds: Mutex<BTreeMap<FaderOf, Hold>>,
    last_hand_edit: Mutex<Option<(u64, std::time::Instant)>>,
    /// Each hosted plug-in parameter its own editor holds, and its touch.
    editors: Mutex<BTreeMap<Address, automation_writing::Touch>>,
    /// The hosted instances whose editors are open: the only ones asked
    /// what changed. Asking is a round trip to a sandboxed plug-in's
    /// process, and a mix has hundreds.
    open_editors: Mutex<std::collections::BTreeSet<plugin_host::InstanceId>>,
    /// Blocks whose plug-in's window set a value of its own, not yet kept
    /// in the document, and when it last did.
    unkept: Mutex<BTreeMap<u64, std::time::Instant>>,
    /// A slow editor never starts a second read while the first is outstanding.
    pub(super) missing_states: Mutex<BTreeMap<u64, String>>,
    pub(super) reading_states: Mutex<BTreeMap<(u64, plugin_host::InstanceId), Arc<super::hosting::WindowRead>>>,
    /// Every block whose plug-in said its state changed while an envelope
    /// moves it: the envelope's doing, or a preset chosen in its window.
    /// Kept as the song is left or saved, not as it plays.
    pub(super) moved: Mutex<std::collections::BTreeSet<u64>>,
    /// Who opened each block's plug-in's own window last.
    openers: Mutex<BTreeMap<u64, session::Author>>,
    /// The states handed to a window to write, by their block, till the
    /// document has them: another edit done meanwhile waits for that.
    handed: Mutex<BTreeMap<u64, (String, std::time::Instant)>>,
    settings: automation_writing::Writing,
    /// The envelopes a touch in a writing mode writes that the document
    /// hasn't, by the control each is on: added with its first pass, as one
    /// step. Another control's may have its number by then.
    made: Mutex<BTreeMap<Address, automation::Envelope>>,
    /// Where the hosted plug-ins' parameters stand that a hand may take next.
    resting: Mutex<Resting>,
    /// The transport as the writer last heard it, and on which frame of the
    /// engine's clock.
    heard: Mutex<Option<(transport::TransportState, u64)>>,
    /// The clock a controller with no touch sense goes quiet by.
    started: std::time::Instant,
    /// Whose hand last touched each parameter.
    hands: Mutex<Vec<(Address, session::Author)>>,
    /// The windows that write their own passes, and when each last looked.
    collecting: Mutex<Vec<(session::Author, std::time::Instant)>>,
    /// The passes waiting for theirs, and since when.
    passes: Mutex<Vec<Pass>>,
    /// Held from a pass being taken from the writer, or from those waiting,
    /// till it's in the document: a song isn't left in between.
    delivering: Mutex<()>,
    /// The project's version the modes were last read at while something
    /// is written ([`Engine::follow_modes`]).
    modes_seen: Mutex<Option<sync::Version>>,
    /// The effect parameters a plug-in's own window moves: held at what it
    /// says itself.
    own_windows: Mutex<std::collections::BTreeSet<Address>>,
    /// The window consumes a gesture once. Keeping it here until the next
    /// UI tick also covers a press and release in a single audio block.
    editor_touch: Mutex<Option<Address>>,
    pub(super) faders: Mutex<BTreeMap<(String, u8), automation_writing::Touch>>,
    /// Where a hand holds an effect's parameters, for whoever shows them.
    held: Mutex<BTreeMap<Address, f64>>,
    /// The effect parameters let go of, held till what was written of them
    /// plays ([`Engine::let_go`]).
    letting_go: Mutex<Vec<LettingGo>>,
    /// The song may be on another machine: a hand here holds what's played
    /// there.
    elsewhere: Arc<elsewhere::Elsewhere>,
    /// What's held here by a hand on another machine, or since when it's
    /// let go.
    from_away: Mutex<BTreeMap<Address, Option<std::time::Instant>>>,
}

/// Where hosted plug-ins' parameters stand while no hand is on them: a hand
/// in a plug-in's own window says only where it moves one to, and what is
/// written of it starts from, and goes back to, where it was. Only those
/// with an armed lane and nothing on it yet, in an open window.
#[derive(Default)]
struct Resting {
    /// The project's version the lanes were read at.
    seen: Option<sync::Version>,
    lanes: Vec<Address>,
    /// Where each stands now, asked before what the hands did: it may be
    /// where a hand has just put it.
    asked: Vec<(Address, f64)>,
    /// Where each stood when no hand had touched it.
    known: BTreeMap<Address, f64>,
}

/// An effect's parameter let go of, still held.
struct LettingGo {
    address: Address,
    since: std::time::Instant,
    /// Its pass was left for a window to write.
    waited: bool,
}

/// A finished pass left for the window whose hand rode it: written by the
/// window, it's a step of that person's, which their undo takes back.
struct Pass {
    by: session::Author,
    of: Of,
    step: Vec<project::ProjectAction>,
    since: std::time::Instant,
}

/// What a [`Pass`] has.
enum Of {
    /// A ride of this parameter.
    Ride(Address),
    /// What was done in the own window of this block's plug-in, and so the
    /// state it holds.
    Window(u64, String),
}

/// How long a window that collects its passes may be quiet before the
/// engine writes them itself.
const COLLECTED_WITHIN: std::time::Duration = std::time::Duration::from_secs(1);

/// How long after a hand on another machine let go a control is still held:
/// what the hand wrote is on its way in the document, by another stream.
const SETTLES_WITHIN: std::time::Duration = std::time::Duration::from_millis(150);

/// How long a window's values with no gesture around them stay quiet
/// before the plug-in's state is kept.
pub(crate) const QUIET: std::time::Duration = std::time::Duration::from_millis(300);

impl Default for Writing {
    fn default() -> Writing {
        let settings = automation_writing::Writing::default();
        Writing {
            writer: AutomationWriter::new(settings),
            holds: Mutex::default(),
            last_hand_edit: Mutex::default(),
            editors: Mutex::default(),
            open_editors: Mutex::default(),
            missing_states: Mutex::default(),
            reading_states: Mutex::default(),
            unkept: Mutex::default(),
            moved: Mutex::default(),
            openers: Mutex::default(),
            handed: Mutex::default(),
            settings,
            made: Mutex::default(),
            resting: Mutex::default(),
            heard: Mutex::default(),
            started: std::time::Instant::now(),
            hands: Mutex::default(),
            collecting: Mutex::default(),
            passes: Mutex::default(),
            delivering: Mutex::default(),
            modes_seen: Mutex::default(),
            own_windows: Mutex::default(),
            editor_touch: Mutex::default(),
            faders: Mutex::default(),
            held: Mutex::default(),
            letting_go: Mutex::default(),
            elsewhere: Arc::default(),
            from_away: Mutex::default(),
        }
    }
}

impl Writing {
    /// What's held is held there while the song is `elsewhere`.
    pub(crate) fn of(elsewhere: Arc<elsewhere::Elsewhere>) -> Writing {
        Writing {
            elsewhere,
            ..Writing::default()
        }
    }

    /// `by` opened `block`'s window.
    pub(crate) fn opened_by(&self, block: u64, by: session::Author) {
        self.openers.lock().unwrap_or_else(PoisonError::into_inner).insert(block, by);
    }

    /// What was done in `block`'s window, `step` (it holds `state` now), left for the window of the
    /// person who opened it: a step of theirs, which their undo takes back.
    /// Given back where none is there to.
    pub(crate) fn left_for_opener(
        &self,
        block: u64,
        state: String,
        step: Vec<project::ProjectAction>,
    ) -> Result<(), Vec<project::ProjectAction>> {
        let now = std::time::Instant::now();
        let by = self.openers.lock().unwrap_or_else(PoisonError::into_inner).get(&block).copied();
        let by = by.filter(|by| self.collects(*by, now));
        let mut passes = self.passes.lock().unwrap_or_else(PoisonError::into_inner);
        // One not collected yet: this has all that did.
        passes.retain(|pass| !matches!(pass.of, Of::Window(before, _) if before == block));
        let Some(by) = by else { return Err(step) };
        passes.push(Pass {
            by,
            of: Of::Window(block, state),
            step,
            since: now,
        });
        Ok(())
    }

    /// The blocks (of `among`, or all) with an edit left for its window and
    /// not collected yet, which is no longer.
    pub(crate) fn take_window_edits(&self, among: Option<&[u64]>) -> Vec<u64> {
        let mut passes = self.passes.lock().unwrap_or_else(PoisonError::into_inner);
        let mut taken = Vec::new();
        passes.retain(|pass| match &pass.of {
            Of::Window(block, _) if among.is_none_or(|among| among.contains(block)) => {
                taken.push(*block);
                false
            }
            _ => true,
        });
        taken
    }

    /// The state `block`'s window is about to write: left for it, or handed
    /// to it and not in the document yet (which has `written`).
    pub(crate) fn state_on_its_way(&self, block: u64, written: Option<&str>) -> Option<String> {
        let left = self
            .passes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find_map(|pass| match &pass.of {
                Of::Window(id, state) if *id == block => Some(state.clone()),
                _ => None,
            });
        left.or_else(|| self.handed_state(block, written))
    }

    /// The state handed to `block`'s window, while the document, which has
    /// `written`, is still to get it.
    pub(crate) fn handed_state(&self, block: u64, written: Option<&str>) -> Option<String> {
        let mut handed = self.handed.lock().unwrap_or_else(PoisonError::into_inner);
        let (state, at) = handed.get(&block)?;
        // Never written (the window closed, the step refused): not waited for.
        if written == Some(state.as_str()) || at.elapsed() >= COLLECTED_WITHIN {
            handed.remove(&block);
            return None;
        }
        Some(state.clone())
    }

    /// `block`'s plug-in is asked again what it holds, a little later.
    pub(crate) fn ask_again(&self, block: u64) {
        self.unkept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(block, std::time::Instant::now());
    }

    /// Whether `by`'s window writes its own passes, now.
    fn collects(&self, by: session::Author, now: std::time::Instant) -> bool {
        let collecting = self.collecting.lock().unwrap_or_else(PoisonError::into_inner);
        collecting
            .iter()
            .any(|(who, at)| *who == by && now.duration_since(*at) < COLLECTED_WITHIN)
    }

    /// The instances whose editors are open.
    pub(crate) fn open_editors(&self) -> std::collections::BTreeSet<plugin_host::InstanceId> {
        self.open_editors.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn edits_pending(&self) -> bool {
        !self.open_editors().is_empty()
            || self
                .passes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .any(|pass| matches!(pass.of, Of::Window(..)))
            || !self.unkept.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
            || !self.moved.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
            || !self.reading_states.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    /// Every block a window changed, or may have, that isn't kept yet,
    /// forgotten here.
    pub(crate) fn take_unkept(&self) -> Vec<u64> {
        let changed = std::mem::take(&mut *self.unkept.lock().unwrap_or_else(PoisonError::into_inner));
        let moved = std::mem::take(&mut *self.moved.lock().unwrap_or_else(PoisonError::into_inner));
        changed.into_keys().chain(moved).collect()
    }

    /// The blocks to keep now: each changed whose gesture `ended`, or
    /// whose values went quiet with none of its parameters held (`held`).
    fn due(&self, ended: &[u64], held: &std::collections::BTreeSet<u64>, now: std::time::Instant) -> Vec<u64> {
        let mut unkept = self.unkept.lock().unwrap_or_else(PoisonError::into_inner);
        let due: Vec<u64> = unkept
            .iter()
            .filter(|(block, at)| !held.contains(block) && (ended.contains(block) || now.duration_since(**at) >= QUIET))
            .map(|(block, _)| *block)
            .collect();
        for block in &due {
            unkept.remove(block);
        }
        due
    }

    /// The song is left, the playhead at `at`: every ride still going ends
    /// here and is written in it, and so is every one its window hasn't
    /// collected. None is the next song's.
    pub(crate) fn end_rides(&self, project: &ProjectRef, mix: &Mutex<Mix>, at: f64) {
        self.writer.close(at);
        // Those waiting first: the ones ended now may go on an envelope of theirs.
        self.write_passes(project, None);
        // A refused write is the project's own refusal, reported there.
        let _ = self.deliver(project, mix);
        self.write_passes(project, None);
        self.let_go(project, mix);
        self.clear(project, mix);
    }

    /// The passes no window came for by `now` written here; every one, with none.
    fn write_passes(&self, project: &ProjectRef, now: Option<std::time::Instant>) {
        let _one = self.delivering.lock().unwrap_or_else(PoisonError::into_inner);
        let (late, rest): (Vec<Pass>, Vec<Pass>) = std::mem::take(&mut *self.passes.lock().unwrap_or_else(PoisonError::into_inner))
            .into_iter()
            .partition(|pass| now.is_none_or(|now| now.duration_since(pass.since) >= COLLECTED_WITHIN));
        self.passes.lock().unwrap_or_else(PoisonError::into_inner).extend(rest);
        for step in Self::as_one(project, late.into_iter().map(|pass| pass.step).collect()) {
            // A refused write is the project's own refusal, reported there.
            let _ = project.execute_all(step);
        }
    }

    /// What the writer has for the engine and the document, done: all of
    /// it, and the first refusal answered. (One track's pass refused, the
    /// next one's was lost and its fader stayed held.)
    fn deliver(&self, project: &ProjectRef, mix: &Mutex<Mix>) -> Result<(), actions::Refusal> {
        let _one = self.delivering.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut first, mut steps) = (Ok(()), Vec::new());
        for written in self.writer.take() {
            match written {
                Written::Action { address, action } => {
                    let step = self.kept_pass(project, &address, action, &steps);
                    steps.extend(step);
                }
                Written::Engine { address, effect } => first = first.and(self.held(project, mix, &address, effect)),
            }
        }
        for step in Self::as_one(project, steps) {
            first = first.and(project.execute_all(step).map_err(Into::into));
        }
        self.let_go(project, mix);
        first
    }

    /// A finished pass on the control at `address`, as the step that puts it
    /// in the document: with the envelope it's the first of, when that isn't
    /// there yet. None when it's left for the window whose hand it was, or
    /// its envelope is gone. `before` are those worked out with it, not run
    /// yet: an envelope of theirs has its number.
    fn kept_pass(
        &self,
        project: &ProjectRef,
        address: &Address,
        action: automation::AutomationAction,
        before: &[Vec<project::ProjectAction>],
    ) -> Option<Vec<project::ProjectAction>> {
        let automation::AutomationAction::WritePoints { points, .. } = action else {
            return Some(vec![action.into()]);
        };
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner).remove(address);
        let state = project.state();
        let there = state.automation.on(address);
        // The writer counts seconds; the envelope it's for may count beats.
        let points = match there {
            Some(there) => automation::timebase::convert(&points, automation::EnvelopeTime::Seconds, there.time, &state.tempo),
            None => points,
        };
        let write = |id, points| -> project::ProjectAction { automation::AutomationAction::WritePoints { id, points }.into() };
        let step = match (made, there) {
            (None, None) => return None,
            (None, Some(there)) => vec![write(there.id, points)],
            // Someone automated it in the meantime: the pass goes on theirs.
            (Some(_), Some(there)) if !nothing_on(&state, there) => vec![write(there.id, points)],
            (Some(mut envelope), there) => {
                // The strip's own level is in the envelope now, which is
                // played times the strip (or added, a pan in trim/read):
                // the strip goes back to neutral, as REAPER's does.
                let neutral = neutral(address);
                let ready: Vec<project::ProjectAction> = match there {
                    Some(there) => vec![
                        automation::AutomationAction::SetEnvelopeArmed { id: there.id, armed: true }.into(),
                        write(there.id, envelope.points.clone()),
                    ],
                    None => {
                        let there = state.automation.envelopes().iter().map(|envelope| envelope.id);
                        let taken: std::collections::BTreeSet<automation::EnvelopeId> = there.chain(self.numbers_given(before)).collect();
                        if taken.contains(&envelope.id) {
                            let last = taken.last().map_or(0, |last| last.0);
                            envelope.id = automation::EnvelopeId(last + 1);
                        }
                        vec![
                            automation::AutomationAction::AddEnvelope {
                                envelope: envelope.clone(),
                            }
                            .into(),
                        ]
                    }
                };
                let id = there.map_or(envelope.id, |there| there.id);
                ready.into_iter().chain([write(id, points)]).chain(neutral).collect()
            }
        };
        let now = std::time::Instant::now();
        let Some(by) = self.writes(address, now) else {
            return Some(step);
        };
        self.passes.lock().unwrap_or_else(PoisonError::into_inner).push(Pass {
            by,
            of: Of::Ride(address.clone()),
            step,
            since: now,
        });
        None
    }

    /// The numbers of the envelopes on their way into the document: made for
    /// a pass still being written, or by one of `steps` or of those left for
    /// a window.
    fn numbers_given(&self, steps: &[Vec<project::ProjectAction>]) -> Vec<automation::EnvelopeId> {
        let added = |action: &project::ProjectAction| match action {
            project::ProjectAction::Automation(automation::AutomationAction::AddEnvelope { envelope }) => Some(envelope.id),
            _ => None,
        };
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let mut given: Vec<automation::EnvelopeId> = made.values().map(|envelope| envelope.id).collect();
        drop(made);
        let left = self.passes.lock().unwrap_or_else(PoisonError::into_inner);
        given.extend(left.iter().flat_map(|pass| &pass.step).filter_map(added));
        given.extend(steps.iter().flatten().filter_map(added));
        given
    }

    /// `steps` finished together (the faders of a group let go of, a stop
    /// under several latched) as one: one ride is one undo. Where they
    /// can't all go together, each alone, so one refused loses no other.
    fn as_one(project: &ProjectRef, steps: Vec<Vec<project::ProjectAction>>) -> Vec<Vec<project::ProjectAction>> {
        if steps.len() < 2 {
            return steps;
        }
        let all = steps.concat();
        match project.state().apply_all(&all) {
            Ok(_) => vec![all],
            Err(_) => steps,
        }
    }

    /// One engine effect on an effect's parameter: held in its slot. What
    /// it's trimmed or set to with nothing written is the block's own edit,
    /// not the writer's.
    fn hold_effect(&self, project: &ProjectRef, mix: &Mutex<Mix>, address: &Address, effect: Effect) {
        let Holder::Slot(block) = address.holder else { return };
        let mut going = self.letting_go.lock().unwrap_or_else(PoisonError::into_inner);
        let value = match effect {
            Effect::Hold(value) => value,
            Effect::Release => {
                if !going.iter().any(|each| each.address == *address) {
                    going.push(LettingGo {
                        address: address.clone(),
                        since: std::time::Instant::now(),
                        waited: false,
                    });
                }
                return;
            }
            _ => return,
        };
        going.retain(|each| each.address != *address);
        drop(going);
        let own = self.own_windows.lock().unwrap_or_else(PoisonError::into_inner).contains(address);
        if !own {
            let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            held.insert(address.clone(), value);
        }
        self.elsewhere.hand(address, Hand::Holds(value));
        // The project is read before the mix is held.
        let state = project.state();
        let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.hold_parameter(self, &state, block, &address.parameter, Some((!own).then_some(value)));
    }

    /// The effect parameters let go of, freed once what was written of them
    /// plays: a first pass on its way through a window would leave the
    /// parameter at its own value for a moment.
    fn let_go(&self, project: &ProjectRef, mix: &Mutex<Mix>) {
        let mut going = self.letting_go.lock().unwrap_or_else(PoisonError::into_inner);
        if going.is_empty() {
            return;
        }
        let left: Vec<Address> = {
            let passes = self.passes.lock().unwrap_or_else(PoisonError::into_inner);
            passes
                .iter()
                .filter_map(|pass| match &pass.of {
                    Of::Ride(address) => Some(address.clone()),
                    Of::Window(..) => None,
                })
                .collect()
        };
        let state = project.state();
        let now = std::time::Instant::now();
        let mut free = Vec::new();
        going.retain_mut(|each| {
            if left.contains(&each.address) {
                each.waited = true;
                return true;
            }
            let plays = state.automation.on(&each.address).is_some_and(|envelope| state.plays(envelope));
            let wait = each.waited && !plays && now.duration_since(each.since) < COLLECTED_WITHIN;
            if !wait {
                free.push(each.address.clone());
            }
            wait
        });
        drop(going);
        if free.is_empty() {
            return;
        }
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|address, _| !free.contains(address));
        drop(held);
        let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
        for address in free {
            self.elsewhere.hand(&address, Hand::LetsGo);
            if let Holder::Slot(block) = address.holder {
                mix.hold_parameter(self, &state, block, &address.parameter, None);
            }
        }
    }

    /// One engine effect on the parameter at `address`.
    fn held(&self, project: &ProjectRef, mix: &Mutex<Mix>, address: &Address, effect: Effect) -> Result<(), actions::Refusal> {
        let Some((fader, which)) = fader_of(address) else {
            self.hold_effect(project, mix, address, effect);
            return Ok(());
        };
        if let Effect::SetControl(value) = effect {
            // Not playing an envelope: the strip's own value is set.
            let strip = match fader {
                FaderOf::Track(track) => mixer::StripId::Track(track),
                FaderOf::Master => mixer::StripId::MASTER,
                FaderOf::Send(_) => return Ok(()),
            };
            let action = if which == 2 {
                mixer::MixerAction::SetWidth { id: strip, width: value }
            } else if which == 3 {
                mixer::MixerAction::SetMute {
                    id: strip,
                    muted: value >= 0.5,
                }
            } else if which == 0 {
                mixer::MixerAction::SetVolume { id: strip, gain: value }
            } else {
                mixer::MixerAction::SetPan { id: strip, pan: value }
            };
            return Ok(project.execute(project::ProjectAction::Mixer(action))?);
        }
        let plays = |address: &Address| {
            let state = project.state();
            state.automation.on(address).is_some_and(|envelope| state.plays(envelope))
        };
        // The project is read before the mix is held.
        let effect = match effect {
            // The hand says the fader's value; the engine trims by the
            // difference from the strip's own, which it plays already.
            Effect::Trim(value) => match own_value(&project.state(), address) {
                // Said as it will be: the same whether home has the level
                // it's let go at yet, or not.
                Some(_) if self.elsewhere.is_on() && !plays(address) => Effect::Hold(value),
                Some(own) if which == 1 => Effect::Trim(value - own),
                Some(own) if own > 0.0 => Effect::Trim(value / own),
                _ => Effect::Hold(value),
            },
            // Over an envelope the hand says the envelope's value, played
            // times the strip's own: held at what will be heard of it.
            Effect::Hold(value) if which == 0 => {
                let state = project.state();
                let over = state.automation.on(address).is_some_and(|envelope| state.plays(envelope));
                Effect::Hold(value * if over { own_value(&state, address).unwrap_or(1.0) } else { 1.0 })
            }
            other => other,
        };
        let held = match effect {
            Effect::Hold(value) => Held::Value(value),
            Effect::Trim(by) => Held::Trim(by),
            Effect::Release => Held::Free,
            Effect::SetControl(_)
            | Effect::StartPass
            | Effect::Record(_)
            | Effect::RecordHeld
            | Effect::RecordReturn
            | Effect::EndPass { .. }
            | Effect::Punch(_) => return Ok(()),
        };
        let hand = match held {
            Held::Value(value) => Hand::Holds(value),
            Held::Trim(by) => Hand::Trims(by),
            Held::Free => Hand::LetsGo,
        };
        if !self.elsewhere.hand(address, hand) {
            self.hold_fader(mix, fader, which, held);
        }
        Ok(())
    }

    /// Touches go straight to the processor, outside the document editions.
    /// Enter the short editing window on contact and refresh it well before
    /// its 300 ms quiet timeout. Between refreshes each move still reaches
    /// the processor. The audio clock also covers faster-than-real-time play.
    pub(super) fn hand_edit(&self, mix: &Mix, role: Role, edge: bool) {
        use std::sync::atomic::Ordering;
        let Some(guard) = &mix.guard else { return };
        if !mix.ahead.contains(&role) {
            return;
        }
        let mut last = self.last_hand_edit.lock().unwrap_or_else(PoisonError::into_inner);
        let frame = mix.transport_clock.now();
        let now = std::time::Instant::now();
        if !edge
            && last.is_some_and(|(at, when)| {
                frame.saturating_sub(at) < u64::from(mix.rate.hz()) / 10 && now.duration_since(when) < std::time::Duration::from_millis(100)
            })
        {
            return;
        }
        *last = Some((frame, now));
        // Keep hand edits distinct from the next document revision.
        guard.print.fetch_add(1 << 32, Ordering::AcqRel);
        if let Some(thread) = guard.waker.get() {
            thread.unpark();
        }
    }

    fn hold_fader(&self, mix: &Mutex<Mix>, fader: FaderOf, which: usize, held: Held) {
        let mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
        let mut holds = self.holds.lock().unwrap_or_else(PoisonError::into_inner);
        let hold = holds.entry(fader).or_default();
        hold.return_frames = (self.settings.return_seconds * f64::from(mix.rate.hz())).round() as u32;
        let slot = match which {
            0 => &mut hold.volume,
            1 => &mut hold.pan,
            2 => &mut hold.width,
            _ => &mut hold.mute,
        };
        let previous = *slot;
        *slot = held;
        let hold = *hold;
        let controller = match fader {
            FaderOf::Track(track) => mix.faders.get(&track).map(|fader| &fader.controller),
            FaderOf::Master => Some(&mix.master.controller),
            FaderOf::Send(send) => mix.sends.get(&send).map(|fader| &fader.controller),
        };
        if let Some(controller) = controller {
            controller.hold(hold);
            if previous != held
                && let Some(role) = fader.role()
            {
                self.hand_edit(&mix, role, previous == Held::Free || held == Held::Free);
            }
        }
    }

    /// What a hand on another machine does to a control of the song played
    /// here.
    fn hand_from_away(&self, project: &ProjectRef, mix: &Mutex<Mix>, on: Address, does: Hand) {
        let mut from_away = self.from_away.lock().unwrap_or_else(PoisonError::into_inner);
        if does == Hand::LetsGo {
            if let Some(since) = from_away.get_mut(&on) {
                since.get_or_insert_with(std::time::Instant::now);
            }
            return;
        }
        from_away.insert(on.clone(), None);
        drop(from_away);
        self.hold_as(project, mix, &on, does);
    }

    fn hold_as(&self, project: &ProjectRef, mix: &Mutex<Mix>, on: &Address, does: Hand) {
        match (fader_of(on), does) {
            (Some((fader, which)), Hand::Holds(value)) => self.hold_fader(mix, fader, which, Held::Value(value)),
            (Some((fader, which)), Hand::Trims(by)) => self.hold_fader(mix, fader, which, Held::Trim(by)),
            (Some((fader, which)), Hand::LetsGo) => self.hold_fader(mix, fader, which, Held::Free),
            (None, Hand::Holds(value)) => self.hold_effect(project, mix, on, Effect::Hold(value)),
            (None, Hand::LetsGo) => self.hold_effect(project, mix, on, Effect::Release),
            (None, Hand::Trims(_)) => {}
        }
    }

    /// Those let go of on another machine, freed once what was written there
    /// has had the time to come.
    fn settle_away(&self, project: &ProjectRef, mix: &Mutex<Mix>, now: std::time::Instant) {
        let mut free = Vec::new();
        self.from_away.lock().unwrap_or_else(PoisonError::into_inner).retain(|on, since| {
            let settled = since.is_some_and(|since| now.saturating_duration_since(since) >= SETTLES_WITHIN);
            if settled {
                free.push(on.clone());
            }
            !settled
        });
        for on in free {
            self.hold_as(project, mix, &on, Hand::LetsGo);
        }
    }

    /// What hosted plug-ins' own editors did to their parameters, told to the
    /// writer with the playhead at `at`, and each block whose state is worth
    /// keeping noted. Only instances with an open editor are asked. The
    /// blocks a gesture ended on, and those a hand still holds.
    pub(crate) fn hear_editors(
        &self,
        project: &ProjectRef,
        mix: &Mutex<Mix>,
        at: f64,
        now: std::time::Instant,
    ) -> (Vec<u64>, std::collections::BTreeSet<u64>) {
        let shown = self.open_editors();
        let changed = if shown.is_empty() {
            Vec::new()
        } else {
            editors_changes(mix, &shown)
        };
        self.start_from_rest(project, &changed);
        if !changed.is_empty() {
            self.follow(project);
        }
        let writer = &self.writer;
        let clock = self.clock();
        let mut editing = self.editors.lock().unwrap_or_else(PoisonError::into_inner);
        let mut ended = Vec::new();
        // A value set in a window with no envelope written: the plug-in's
        // own, its state kept once its gesture ends (or it goes quiet).
        let mut written = writer.writing();
        written.retain(|address| writer.records(address));
        // Told by a plug-in whose parameters an envelope moves, a changed
        // state may be the envelope's doing: kept as the song is left.
        let told = |changes: &[plugin_host::ParameterChange]| changes.contains(&plugin_host::ParameterChange::State);
        let automated: std::collections::BTreeSet<u64> = if changed.iter().any(|(_, changes)| told(changes)) {
            let state = project.state();
            let slots = state
                .automation
                .envelopes()
                .iter()
                .filter_map(|envelope| match envelope.target.holder {
                    Holder::Slot(block) => Some(block),
                    _ => None,
                });
            slots.collect()
        } else {
            std::collections::BTreeSet::new()
        };
        for (block, changes) in &changed {
            let own = changes.iter().any(|change| match change {
                plugin_host::ParameterChange::Value { parameter, .. } => {
                    !written.contains(&Address::new(Holder::Slot(*block), parameter.clone()))
                }
                // A preset or a sample chosen in it, or its window closed.
                plugin_host::ParameterChange::State => {
                    !automated.contains(block) && !written.iter().any(|address| address.holder == Holder::Slot(*block))
                }
                _ => false,
            });
            if told(changes) && automated.contains(block) {
                self.moved.lock().unwrap_or_else(PoisonError::into_inner).insert(*block);
            }
            if own {
                self.unkept.lock().unwrap_or_else(PoisonError::into_inner).insert(*block, now);
            }
        }
        self.own_windows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(changed.iter().flat_map(|(block, changes)| {
                changes.iter().filter_map(|change| match change {
                    plugin_host::ParameterChange::Begin { parameter }
                    | plugin_host::ParameterChange::Value { parameter, .. }
                    | plugin_host::ParameterChange::End { parameter } => Some(Address::new(Holder::Slot(*block), parameter.clone())),
                    plugin_host::ParameterChange::State => None,
                })
            }));
        for (block, changes) in changed {
            if let Some(parameter) = changes.iter().rev().find_map(|change| match change {
                plugin_host::ParameterChange::Begin { parameter } | plugin_host::ParameterChange::Value { parameter, .. } => {
                    Some(parameter.clone())
                }
                _ => None,
            }) {
                *self.editor_touch.lock().unwrap_or_else(PoisonError::into_inner) = Some(Address::new(Holder::Slot(block), parameter));
            }
            if editor_changes(writer, &mut editing, block, changes, at, clock) {
                ended.push(block);
            }
        }
        let held: std::collections::BTreeSet<u64> = editing
            .keys()
            .filter_map(|address| match address.holder {
                Holder::Slot(block) => Some(block),
                _ => None,
            })
            .collect();
        drop(editing);
        (ended, held)
    }

    /// Where the hosted parameters a hand may take next stand now
    /// ([`Resting`]), asked before what their windows did is. `version` is
    /// the project's: it's read again only when that changed, a copy of it
    /// each time.
    fn ask_resting(&self, project: &ProjectRef, mix: &Mutex<Mix>, version: impl FnOnce() -> sync::Version) {
        let shown = self.open_editors();
        let mut resting = self.resting.lock().unwrap_or_else(PoisonError::into_inner);
        if shown.is_empty() {
            *resting = Resting::default();
            return;
        }
        let version = version();
        if resting.seen.as_ref() != Some(&version) {
            let state = project.state();
            let bare = state.automation.envelopes().iter().filter(|envelope| is_bare(&state, envelope));
            let lanes: Vec<Address> = bare.map(|envelope| envelope.target.clone()).collect();
            resting.known.retain(|address, _| lanes.contains(address));
            resting.lanes = lanes;
            resting.seen = Some(version);
        }
        let lanes = resting.lanes.iter().filter(|address| !self.writer.is_open_on(address));
        let asked: Vec<(Address, f64)> = lanes
            .filter_map(|address| Some((address.clone(), hosted_value(mix, address, Some(&shown))?)))
            .collect();
        resting.asked = asked;
    }

    /// Where the hosted parameters stand ([`Self::ask_resting`]), kept of
    /// those no hand is on; and the lane of each that a hand takes with
    /// `changed` made ready to be written from where it stood. One whose
    /// value isn't known isn't written.
    fn start_from_rest(&self, project: &ProjectRef, changed: &[(u64, Vec<plugin_host::ParameterChange>)]) {
        use plugin_host::ParameterChange;
        let touched: std::collections::BTreeSet<Address> = changed
            .iter()
            .flat_map(|(block, changes)| {
                changes.iter().filter_map(|change| match change {
                    ParameterChange::Begin { parameter } | ParameterChange::Value { parameter, .. } => {
                        Some(Address::new(Holder::Slot(*block), parameter.clone()))
                    }
                    ParameterChange::End { .. } | ParameterChange::State => None,
                })
            })
            .collect();
        let mut resting = self.resting.lock().unwrap_or_else(PoisonError::into_inner);
        for (address, value) in std::mem::take(&mut resting.asked) {
            if !touched.contains(&address) && !self.writer.is_open_on(&address) {
                resting.known.insert(address, value);
            }
        }
        let taken = touched
            .iter()
            .filter(|address| resting.lanes.contains(address) && !self.writer.is_open_on(address));
        let taken: Vec<&Address> = taken.collect();
        if taken.is_empty() {
            return;
        }
        let state = project.state();
        for address in taken {
            match resting.known.get(address) {
                Some(value) if self.mode_writes(&state, address) => self.make(&state, address, *value),
                _ => {
                    self.made.lock().unwrap_or_else(PoisonError::into_inner).remove(address);
                }
            }
        }
    }

    /// Whether the control at `address` is in a mode that writes: a person's
    /// override, or its track's.
    fn mode_writes(&self, state: &project::ProjectState, address: &Address) -> bool {
        matches!(
            self.writer.overriding().unwrap_or_else(|| state.mode_for(address)),
            automation::Mode::Touch | automation::Mode::Latch | automation::Mode::LatchPreview | automation::Mode::Write
        )
    }

    /// The control at `address` made ready to be written, from `value`: an
    /// envelope of its own, or the one shown with nothing on it yet. The
    /// document has it with its first pass.
    fn make(&self, state: &project::ProjectState, address: &Address, value: f64) {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let points = vec![curve::Point::new(0.0, value)];
        // One made for a touch that wrote nothing, or whose pass is latched:
        // the same one, from the value now.
        if let Some(envelope) = made.get_mut(address) {
            envelope.points = points;
            return;
        }
        let envelope = state.automation.on(address).cloned().unwrap_or_else(|| {
            let last = last_number(state.automation.envelopes().iter().chain(made.values()));
            automation::Envelope::new(automation::EnvelopeId(last + 1), address.clone())
        });
        made.insert(
            address.clone(),
            automation::Envelope {
                points,
                point_ids: Vec::new(),
                armed: true,
                visible: true,
                ..envelope
            },
        );
    }

    /// The writer follows the project: its envelopes (armed, as they are
    /// before a pass) and each one's mode in force.
    fn follow(&self, project: &ProjectRef) {
        let state = project.state();
        let mut automation = state.automation.clone();
        for envelope in self.made.lock().unwrap_or_else(PoisonError::into_inner).values_mut() {
            match automation.on(&envelope.target) {
                // The document has one there by now, which is written instead.
                Some(there) if !nothing_on(&state, there) => continue,
                // One with nothing on it yet: this one in its place.
                Some(there) => {
                    envelope.id = there.id;
                    if let Ok(without) = automation.apply(&automation::AutomationAction::RemoveEnvelope { id: envelope.id }) {
                        automation = without;
                    }
                }
                // Another control's may have its number by now.
                None if automation.get(envelope.id).is_some() => {
                    envelope.id = automation::EnvelopeId(last_number(automation.envelopes()) + 1);
                }
                None => {}
            }
            if let Ok(with) = automation.apply(&automation::AutomationAction::AddEnvelope {
                envelope: envelope.clone(),
            }) {
                automation = with;
            }
        }
        // A hosted parameter whose value before the hand isn't known: what
        // was written of it would leave it where the hand let go.
        let bare: Vec<automation::EnvelopeId> = automation
            .envelopes()
            .iter()
            .filter(|envelope| is_bare(&state, envelope))
            .map(|envelope| envelope.id)
            .collect();
        for id in bare {
            if let Ok(with) = automation.apply(&automation::AutomationAction::SetEnvelopeArmed { id, armed: false }) {
                automation = with;
            }
        }
        // Written in the time it's played in, whatever each counts.
        let beats = automation
            .envelopes()
            .iter()
            .filter(|envelope| envelope.time == automation::EnvelopeTime::Beats);
        for id in beats.map(|envelope| envelope.id).collect::<Vec<_>>() {
            let seconds = automation::AutomationAction::SetEnvelopeTime {
                id,
                time: automation::EnvelopeTime::Seconds,
                tempo: state.tempo.clone(),
            };
            if let Ok(with) = automation.apply(&seconds) {
                automation = with;
            }
        }
        let modes: Vec<(Address, automation::Mode)> = automation
            .envelopes()
            .iter()
            .map(|envelope| (envelope.target.clone(), state.mode_for(&envelope.target)))
            .collect();
        self.writer.follow(automation, modes);
    }

    /// Seconds on a clock that always runs.
    pub(crate) fn clock(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// What was held or half written is no song's any more.
    fn clear(&self, project: &ProjectRef, mix: &Mutex<Mix>) {
        self.made.lock().unwrap_or_else(PoisonError::into_inner).clear();
        *self.resting.lock().unwrap_or_else(PoisonError::into_inner) = Resting::default();
        self.editors.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.hands.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.held.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.letting_go.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.from_away.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.own_windows.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.faders.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.editor_touch.lock().unwrap_or_else(PoisonError::into_inner).take();
        self.openers.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.handed.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let holds = std::mem::take(&mut *self.holds.lock().unwrap_or_else(PoisonError::into_inner));
        // The project is read before the mix is held.
        let state = project.state();
        let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.free_parameters(&state);
        // The next song's track of that number has this one's fader: at its
        // own level from the first block, not gliding there from the hand's.
        let free = Hold {
            return_frames: 1,
            ..Hold::default()
        };
        for fader in holds.into_keys() {
            let controller = match fader {
                FaderOf::Track(track) => mix.faders.get(&track).map(|fader| &fader.controller),
                FaderOf::Master => Some(&mix.master.controller),
                FaderOf::Send(send) => mix.sends.get(&send).map(|fader| &fader.controller),
            };
            if let Some(controller) = controller {
                controller.hold(free);
                if let Some(role) = fader.role() {
                    self.hand_edit(&mix, role, true);
                }
            }
        }
    }

    /// `by`'s hand is on `address`.
    fn touched_by(&self, address: &Address, by: session::Author) {
        self.own_windows.lock().unwrap_or_else(PoisonError::into_inner).remove(address);
        let mut hands = self.hands.lock().unwrap_or_else(PoisonError::into_inner);
        hands.retain(|(held, _)| held != address);
        hands.push((address.clone(), by));
    }

    /// Who writes a pass on `address`: the window whose hand it was, while
    /// it collects; else none (the engine itself).
    fn writes(&self, address: &Address, now: std::time::Instant) -> Option<session::Author> {
        let by = self
            .hands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(held, _)| held == address)?
            .1;
        self.collects(by, now).then_some(by)
    }

    /// `instance`'s editor opened (`true`) or closed: whether its changes
    /// are asked for.
    pub(crate) fn editor_shown(&self, instance: plugin_host::InstanceId, open: bool) {
        let mut shown = self.open_editors.lock().unwrap_or_else(PoisonError::into_inner);
        if open {
            shown.insert(instance);
        } else {
            shown.remove(&instance);
        }
    }
}

/// What the transport did between two looks at it (`before` on frame `from`
/// of the engine's clock, `after` on frame `until`), and where on the
/// timeline that was: a stop or a jump is where the playhead had got to.
/// After a jump, where it landed too.
fn moved(
    before: &transport::TransportState,
    from: u64,
    after: &transport::TransportState,
    until: u64,
) -> Option<(Moved, f64, Option<f64>)> {
    let was = |clock: u64| before.rate.seconds(before.position_at(clock)).0;
    match (before.playing, after.playing) {
        (false, true) => Some((Moved::Play, after.rate.seconds(after.position_at(until)).0, None)),
        (true, false) => Some((Moved::Stop, was(from), None)),
        (false, false) => None,
        (true, true) => {
            if let Some(jump) = before.loop_jump_in(from, until) {
                return Some((Moved::Wrap, was(jump.saturating_sub(1)), Some(was(jump))));
            }
            // Where it would have been by now, had nothing moved it. A new
            // play rate or tempo carries on from where it was, to the sample.
            let off = before.position_at(until).0.abs_diff(after.position_at(until).0);
            let ran = until.saturating_sub(from);
            (before != after && off > ran.max(2)).then(|| (Moved::Locate, was(from), Some(after.rate.seconds(after.position_at(until)).0)))
        }
    }
}

/// Whose fader a held parameter is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FaderOf {
    Track(TrackId),
    Master,
    Send(routing::SendId),
}

impl FaderOf {
    fn role(self) -> Option<Role> {
        match self {
            Self::Track(track) => Some(Role::Fader(track)),
            Self::Send(send) => Some(Role::Send(send)),
            Self::Master => None,
        }
    }
}

/// What a hosted plug-in's own editor did to block `block`'s parameters,
/// to the writer at `at`: a gesture's begin and end bracket a touch on the
/// parameter (by its stable id); a value outside a gesture is a value with
/// no touch sense. A refused touch (someone else holds it) leaves the
/// plug-in's own value as it is. Whether a gesture ended.
fn editor_changes(
    writer: &AutomationWriter,
    editing: &mut BTreeMap<Address, automation_writing::Touch>,
    block: u64,
    changes: Vec<plugin_host::ParameterChange>,
    at: f64,
    clock: f64,
) -> bool {
    use plugin_host::ParameterChange;
    let ended = changes.iter().any(|change| matches!(change, ParameterChange::End { .. }));
    for change in changes {
        let _ = match change {
            ParameterChange::Begin { parameter } => {
                let address = Address::new(Holder::Slot(block), parameter);
                writer.begin(address.clone(), at).map(|touch| {
                    editing.insert(address, touch);
                })
            }
            ParameterChange::Value { parameter, value } => {
                let address = Address::new(Holder::Slot(block), parameter);
                match editing.get(&address) {
                    Some(touch) => writer.value(*touch, value.get(), at),
                    None => writer.untouched(address, value.get(), at, clock),
                }
            }
            ParameterChange::End { parameter } => match editing.remove(&Address::new(Holder::Slot(block), parameter)) {
                Some(touch) => writer.end(touch, at),
                None => Ok(()),
            },
            // No parameter's: nothing to write.
            ParameterChange::State => Ok(()),
        };
    }
    ended
}

/// What each block whose instance is in `shown` changed by its editor.
fn editors_changes(
    mix: &Mutex<Mix>,
    shown: &std::collections::BTreeSet<plugin_host::InstanceId>,
) -> Vec<(u64, Vec<plugin_host::ParameterChange>)> {
    use plugin_host::PluginHost as _;
    let guard = mix.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(hosting) = guard.hosting.as_deref() else {
        return Vec::new();
    };
    let host = Arc::clone(&hosting.host);
    let instances: Vec<_> = guard
        .effects
        .iter()
        .filter_map(|(effect, node)| match (effect, node.instance) {
            (project_graph::Effect::Block(block), Some(instance)) if shown.contains(&instance) => Some((*block, instance)),
            _ => None,
        })
        .collect();
    drop(guard);
    instances
        .into_iter()
        .filter_map(|(block, instance)| {
            let changes = host.changes(instance).ok()?;
            if changes.is_empty() {
                return None;
            }
            let mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
            (mix.effects.get(&project_graph::Effect::Block(block))?.instance == Some(instance)).then_some((block, changes))
        })
        .collect()
}

/// Where the hosted parameter at `address` stands, asked of its plug-in (a
/// round trip to a sandboxed one's process): one whose instance is in
/// `shown`, or any.
fn hosted_value(mix: &Mutex<Mix>, address: &Address, shown: Option<&std::collections::BTreeSet<plugin_host::InstanceId>>) -> Option<f64> {
    use plugin_host::PluginHost as _;
    let Holder::Slot(block) = address.holder else { return None };
    let guard = mix.lock().unwrap_or_else(PoisonError::into_inner);
    let instance = guard.effects.get(&project_graph::Effect::Block(block))?.instance?;
    let host = Arc::clone(&guard.hosting.as_deref()?.host);
    drop(guard);
    if shown.is_some_and(|shown| !shown.contains(&instance)) {
        return None;
    }
    Some(host.value(instance, address.parameter.clone()).ok()?.get())
}

/// The fader and which hold (volume 0, pan 1, width 2, mute 3) `address` is.
fn fader_of(address: &Address) -> Option<(FaderOf, usize)> {
    let ParameterId::Name(name) = &address.parameter else { return None };
    let which = match name.as_str() {
        strip::VOLUME => 0,
        strip::PAN => 1,
        strip::WIDTH if !matches!(address.holder, Holder::Send(_)) => 2,
        strip::MUTE if !matches!(address.holder, Holder::Send(_)) => 3,
        _ => return None,
    };
    let fader = match address.holder {
        Holder::Track(track) => FaderOf::Track(TrackId(track)),
        Holder::Master => FaderOf::Master,
        Holder::Send(send) => FaderOf::Send(routing::SendId(send)),
        Holder::Item(_) | Holder::Take { .. } | Holder::Slot(_) | Holder::Project | Holder::Lighting | Holder::Video => return None,
    };
    Some((fader, which))
}

/// The value a strip's own control holds: what a new envelope on it starts from.
fn own_value(state: &project::ProjectState, address: &Address) -> Option<f64> {
    let (fader, which) = fader_of(address)?;
    let (gain, pan) = match fader {
        FaderOf::Track(track) => {
            let strip = state.mixer.strip(track);
            if which == 2 {
                return Some(strip.width);
            }
            if which == 3 {
                return Some(f64::from(strip.muted));
            }
            (strip.gain, strip.pan)
        }
        FaderOf::Master => {
            let master = &state.mixer.master;
            if which == 2 {
                return Some(master.width);
            }
            if which == 3 {
                return Some(f64::from(master.muted));
            }
            (master.gain, master.pan)
        }
        FaderOf::Send(send) => {
            let send = state.routing.send(send)?;
            (send.gain, send.pan)
        }
    };
    Some(if which == 0 { gain } else { pan })
}

/// The control `address` is, put where it changes nothing of its envelope's.
fn neutral(address: &Address) -> Option<project::ProjectAction> {
    let (fader, which) = fader_of(address)?;
    let strip = match fader {
        FaderOf::Track(track) => mixer::StripId::Track(track),
        FaderOf::Master => mixer::StripId::MASTER,
        FaderOf::Send(id) if which == 0 => return Some(routing::RoutingAction::SetSendLevel { id, gain: 1.0 }.into()),
        FaderOf::Send(id) => return Some(routing::RoutingAction::SetSendPan { id, pan: 0.0 }.into()),
    };
    Some(
        if which == 2 {
            mixer::MixerAction::SetWidth { id: strip, width: 1.0 }
        } else if which == 3 {
            mixer::MixerAction::SetMute { id: strip, muted: false }
        } else if which == 0 {
            mixer::MixerAction::SetVolume { id: strip, gain: 1.0 }
        } else {
            mixer::MixerAction::SetPan { id: strip, pan: 0.0 }
        }
        .into(),
    )
}

impl Engine {
    /// Whether a strip's control at `address`, moved now, is written on its
    /// envelope: while the song plays, in a mode that writes, its envelope
    /// armed or with nothing on it yet.
    pub(super) fn is_written(&self, state: &project::ProjectState, address: &Address) -> bool {
        let ready = |lane: &automation::Envelope| lane.armed || nothing_on(state, lane);
        self.transport.sent().playing && self.writing.mode_writes(state, address) && state.automation.on(address).is_none_or(ready)
    }

    pub(super) fn begin_surface_ride(&self, address: Address) -> Result<Option<automation_writing::Touch>, actions::Refusal> {
        if !self.is_written(&self.project.state(), &address) {
            return Ok(None);
        }
        let at = self.hear_transport();
        self.writing.touched_by(&address, session::Author::LOCAL);
        self.make_ready(&address);
        self.follow_writer();
        let touch = self.writing.writer.begin(address, at)?;
        self.deliver_writing()?;
        Ok(Some(touch))
    }

    /// The latest parameter reported by an open plug-in editor since the
    /// last UI tick. Reading it leaves the writer and its undo passes alone.
    pub fn take_editor_touch(&self) -> Option<Address> {
        self.writing.editor_touch.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// [`run`](Self::run)'s automation-writing actions.
    pub(crate) fn run_writing(&self, action: &actions::Action, asked: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let actions::Action::AutomationWriting(action) = action else {
            unreachable!("routed here by `run`")
        };
        let heard = self.hear_transport();
        let now = |at: Option<f64>| at.unwrap_or(heard);
        let writer = &self.writing.writer;
        let answer = match action {
            WritingAction::BeginTouch { address, at } => {
                self.writing.touched_by(address, asked.by);
                self.make_ready(address);
                self.follow_writer();
                let touch = writer.begin(address.clone(), now(*at))?;
                Some(serde_json::to_value(touch).expect("our own values serialize"))
            }
            WritingAction::TouchValue { touch, value, at } => {
                writer.value(*touch, *value, now(*at))?;
                None
            }
            WritingAction::UntouchedValue { address, value, at } => {
                self.writing.touched_by(address, asked.by);
                self.make_ready(address);
                self.follow_writer();
                writer.untouched(address.clone(), *value, now(*at), self.writing.clock())?;
                None
            }
            WritingAction::EndTouch { touch, at } => {
                writer.end(*touch, now(*at))?;
                None
            }
            WritingAction::PunchPreview { address, at } => {
                self.follow_writer();
                writer.punch(address.clone(), now(*at))?;
                None
            }
            WritingAction::SetModeOverride { mode } => {
                writer.set_override(*mode);
                None
            }
        };
        self.deliver_writing()?;
        Ok(answer)
    }

    /// Once every few milliseconds, from the app's control loop (through
    /// `surface_tick`): what hosted plug-ins' own editors did to their
    /// parameters (each gesture a touch on that block's parameter, by its
    /// stable id), and the quiet touches of controllers without touch
    /// sense ended. Only instances with an open editor are asked.
    pub fn writing_tick(&self) {
        use sync::SharedDocument as _;
        let at = self.hear_transport();
        self.follow_modes(at);
        let now = std::time::Instant::now();
        let document = self.session.document();
        self.writing.ask_resting(&self.project, &self.mix, || self.session.version());
        let (ended, held) = self.writing.hear_editors(&self.project, &self.mix, at, now);
        self.writing.writer.expire(at, self.writing.clock());
        self.writing.write_passes(&self.project, Some(now));
        self.writing.settle_away(&self.project, &self.mix, now);
        // A refused write is the project's own refusal, reported there.
        let _ = self.deliver_writing();
        // What a window set as the plug-in's own, kept in the document.
        let due = self.writing.due(&ended, &held, now);
        self.keep_window_edits_in(document, &due);
    }

    /// What the transport did since the writer last looked, told to it (a
    /// pass ends at a stop, a locate or a loop's end; write mode starts on
    /// play). Read from the transport itself: a window, the setlist or an
    /// outside player moves it without an action of the engine's.
    pub(crate) fn hear_transport(&self) -> f64 {
        use transport::Transport as _;
        let state = self.transport.sent();
        // Map the audio clock back before resolving a wrap. Subtracting
        // seconds from a wrapped song position can put a ride before zero.
        let delay = self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.latency();
        let clock = self.transport.now().saturating_sub(u64::from(delay));
        let heard = state.rate.seconds(state.position_at(clock)).0;
        let before = self
            .writing
            .heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace((state, clock));
        let (before, from) = before.unwrap_or((transport::TransportState { playing: false, ..state }, clock));
        let Some((moved, at, landed)) = moved(&before, from, &state, clock) else {
            return heard;
        };
        if moved == Moved::Play {
            self.follow_writer();
        }
        self.writing.writer.transport(moved, at);
        if let Some(at) = landed {
            self.writing.writer.landed(at);
        }
        // A refused write is the project's own refusal, already reported there.
        let _ = self.deliver_writing();
        heard
    }

    /// A pass being written whose track's mode a person changed ends there.
    /// Looked at only while something is written and the project changed:
    /// this is asked every few milliseconds, and the project read whole is
    /// a copy of it.
    fn follow_modes(&self, at: f64) {
        use sync::SharedDocument as _;
        let mut seen = self.writing.modes_seen.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.writing.writer.is_open() {
            *seen = None;
            return;
        }
        let version = self.session.version();
        if seen.as_ref() == Some(&version) {
            return;
        }
        let state = self.project.state();
        self.writing.writer.modes_now(|address| state.mode_for(address), at);
        *seen = Some(version);
    }

    fn follow_writer(&self) {
        self.writing.follow(&self.project);
    }

    /// The value one of our own effects' parameters is set to, as its
    /// envelope holds it (normalized). A hosted plug-in's is its own.
    fn own_parameter(&self, state: &project::ProjectState, address: &Address) -> Option<f64> {
        let Holder::Slot(block) = address.holder else { return None };
        let (_, _, block) = state.effects.block(block)?;
        let listed = effects::parameters_of(block, &self.built_ins())?;
        let place = automate::place_of(&address.parameter, &listed.iter().map(|has| has.id.clone()).collect::<Vec<_>>())?;
        if place == effect_slot::BYPASS_LANE {
            return Some(f64::from(u8::from(block.bypass)));
        }
        let has = listed.get(place as usize)?;
        let set = block.held(&listed, place as usize);
        Some(has.normalize(set.unwrap_or(has.default)).get())
    }

    /// A strip's volume or pan, or an effect's parameter, about to be touched in a writing mode with
    /// no envelope, or one shown with nothing on it yet: one made ready to
    /// be written, from the strip's own value, as every console and DAW
    /// writes a fader never automated.
    fn make_ready(&self, address: &Address) {
        let state = self.project.state();
        let written = |envelope: &automation::Envelope| !nothing_on(&state, envelope);
        if !self.writing.mode_writes(&state, address) || state.automation.on(address).is_some_and(written) {
            return;
        }
        let value = own_value(&state, address)
            .or_else(|| self.own_parameter(&state, address))
            .or_else(|| self.hosted_at_rest(&state, address));
        if let Some(value) = value {
            self.writing.make(&state, address, value);
        }
    }

    /// Where the hosted parameter at `address` stands, for its armed lane to
    /// start from. None while it's ridden: it stands where the hand has it.
    fn hosted_at_rest(&self, state: &project::ProjectState, address: &Address) -> Option<f64> {
        let lane = state.automation.on(address)?;
        if !is_bare(state, lane) || self.writing.writer.is_open_on(address) {
            return None;
        }
        hosted_value(&self.mix, address, None)
    }

    /// The passes `by`'s hands finished since they last looked, one step
    /// for their own copy of the project to run: theirs to undo. Asked
    /// each frame by a window; one that stops asking has them written here.
    pub fn take_passes(&self, by: session::Author) -> Vec<Vec<project::ProjectAction>> {
        let now = std::time::Instant::now();
        {
            let mut collecting = self.writing.collecting.lock().unwrap_or_else(PoisonError::into_inner);
            collecting.retain(|(who, at)| *who != by && now.duration_since(*at) < COLLECTED_WITHIN);
            collecting.push((by, now));
        }
        let mut passes = self.writing.passes.lock().unwrap_or_else(PoisonError::into_inner);
        let (theirs, rest): (Vec<Pass>, Vec<Pass>) = std::mem::take(&mut *passes).into_iter().partition(|pass: &Pass| pass.by == by);
        *passes = rest;
        drop(passes);
        {
            let mut handed = self.writing.handed.lock().unwrap_or_else(PoisonError::into_inner);
            handed.extend(theirs.iter().filter_map(|pass| match &pass.of {
                Of::Window(block, state) => Some((*block, (state.clone(), now))),
                Of::Ride(_) => None,
            }));
        }
        Writing::as_one(&self.project, theirs.into_iter().map(|pass: Pass| pass.step).collect())
    }

    /// A hand on another machine, on a control of the song played here:
    /// heard while it moves.
    pub fn hand_from_away(&self, on: Address, does: Hand) {
        self.writing.hand_from_away(&self.project, &self.mix, on, does);
    }

    /// Whoever's hands were on it from another machine is gone.
    pub fn away_hands_off(&self) {
        let mut from_away = self.writing.from_away.lock().unwrap_or_else(PoisonError::into_inner);
        for since in from_away.values_mut() {
            since.get_or_insert_with(std::time::Instant::now);
        }
    }

    /// Whether a value of the effect parameter at `address`, turned now, is
    /// written on its envelope and heard: one of our own effects', a knob
    /// ([`project::ProjectState::unwritten`], which the menus ask too), while
    /// the song plays on a track that writes.
    pub fn rides(&self, address: &Address) -> bool {
        let Holder::Slot(block) = address.holder else { return false };
        if !self.transport.sent().playing {
            return false;
        }
        let state = self.project.state();
        let ready = |envelope: &automation::Envelope| envelope.armed || nothing_on(&state, envelope);
        if !self.writing.mode_writes(&state, address) || !state.automation.on(address).is_none_or(ready) {
            return false;
        }
        let Some((_, _, on)) = state.effects.block(block) else {
            return false;
        };
        let Some(listed) = effects::parameters_of(on, &self.built_ins()) else {
            return false;
        };
        let ids: Vec<ParameterId> = listed.iter().map(|has| has.id.clone()).collect();
        let place = automate::place_of(&address.parameter, &ids);
        let knob = place.and_then(|place| listed.get(place as usize));
        if state.unwritten(address, knob).is_some() {
            return false;
        }
        if self.is_elsewhere() {
            return true;
        }
        // One that couldn't be made has no slot to hold it.
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.effects
            .get(&project_graph::Effect::Block(block))
            .is_some_and(|node| node.controller.is_some())
    }

    /// Where a hand holds `block`'s parameters now (normalized): what's
    /// heard of them, before it's written.
    pub fn held_on(&self, block: u64) -> Vec<(ParameterId, f64)> {
        let held = self.writing.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.iter()
            .filter(|(address, _)| address.holder == Holder::Slot(block))
            .map(|(address, value)| (address.parameter.clone(), *value))
            .collect()
    }

    /// Where each of `block`'s parameters its modulation swings is: what it's
    /// set or automated to, and how far below and above that it was heard
    /// over the last block (all 0 to 1). What a control draws its ring from.
    pub fn rings_on(&self, block: u64) -> Vec<(ParameterId, effect_slot::Ring)> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(node) = mix.effects.get(&project_graph::Effect::Block(block)) else {
            return Vec::new();
        };
        let rings = node.controller.as_ref().map(|slot| slot.rings()).unwrap_or_default();
        let named = |ring: effect_slot::Ring| Some((node.ids.get(ring.place as usize)?.clone(), ring));
        rings.into_iter().filter_map(named).collect()
    }

    /// What hands ride now, in `seen` as it was last asked (only what's new of
    /// each pass is added: asked every frame), and the envelopes made ready
    /// for those the song has none of. None when nothing changed.
    pub fn riding(&self, seen: &mut Vec<UnderWay>) -> Option<Vec<automation::Envelope>> {
        self.writing.writer.under_way(seen).then(|| {
            let made = self.writing.made.lock().unwrap_or_else(PoisonError::into_inner);
            let ridden = |envelope: &&automation::Envelope| seen.iter().any(|one| one.pass.is_some() && one.address == envelope.target);
            made.values().filter(ridden).cloned().collect()
        })
    }

    /// Whether [`Engine::riding`] has anything `seen` hasn't.
    pub fn rides_on(&self, seen: &[UnderWay]) -> bool {
        self.writing.writer.is_news(seen)
    }

    /// Latch previews that can be punched now, including a first ride
    /// that has no envelope in the document yet.
    pub fn previews(&self) -> Vec<Address> {
        self.writing.writer.previews()
    }

    /// This song is left ([`Writing::end_rides`]).
    pub(crate) fn end_rides(&self) {
        let heard = self.hear_transport();
        self.writing.end_rides(&self.project, &self.mix, heard);
    }

    fn deliver_writing(&self) -> Result<(), actions::Refusal> {
        self.writing.deliver(&self.project, &self.mix)
    }

    /// Another song is open, and nothing left the one before it (a set
    /// going on by itself): a ride that was going was of that one.
    pub(crate) fn forget_rides(&self) {
        self.writing.writer.close(self.playhead());
        let going = self
            .writing
            .writer
            .take()
            .iter()
            .any(|written| matches!(written, Written::Action { .. }));
        let waiting = std::mem::take(&mut *self.writing.passes.lock().unwrap_or_else(PoisonError::into_inner));
        self.writing.unkept.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.writing.moved.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.writing.clear(&self.project, &self.mix);
        if going || !waiting.is_empty() {
            self.tell("The song changed while automation was being written: that ride wasn't kept.".into());
        }
    }
}

/// Whether `envelope` plays nothing yet: no points, and no automation items.
fn nothing_on(state: &project::ProjectState, envelope: &automation::Envelope) -> bool {
    envelope.points.is_empty() && state.automation_items.on(envelope.id).next().is_none()
}

/// Whether `envelope` is a hosted plug-in's parameter's, armed with nothing
/// on it yet: the document doesn't know where the parameter stands.
fn is_bare(state: &project::ProjectState, envelope: &automation::Envelope) -> bool {
    let Holder::Slot(block) = envelope.target.holder else {
        return false;
    };
    let on = state.effects.block(block);
    let hosted = on.is_some_and(|(_, _, on)| matches!(on.kind, signal::BlockKind::Plugin(_)));
    hosted && envelope.armed && nothing_on(state, envelope)
}

/// The highest number of `envelopes`, 0 with none.
fn last_number<'a>(envelopes: impl IntoIterator<Item = &'a automation::Envelope>) -> u64 {
    envelopes.into_iter().map(|envelope| envelope.id.0).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use automation::{Automation, AutomationAction, Envelope, EnvelopeId, Mode};
    use automation_writer::{AutomationWriter, Written};
    use automation_writing::{Transport, Writer as _, Writing};
    use parameters::{Address, Holder, Normalized, ParameterId};
    use plugin_host::ParameterChange;

    use super::{FaderOf, Hand, Held, editor_changes, strip};

    #[test]
    fn a_first_touch_in_the_editor_returns_to_the_last_untouched_value() {
        let engine = crate::start(crate::Config {
            output: crate::Output::Offline,
            ..Default::default()
        })
        .unwrap();
        let writing = &engine.writing;
        writing.writer.set_override(Some(Mode::Touch));
        let gain = Address::new(Holder::Slot(10), ParameterId::Number(0));
        // Two polls of the plug-in. By the second the hand has already
        // moved the knob, so the value reported then is not its starting point.
        let poll = |value| {
            let mut rest = writing.resting.lock().unwrap();
            rest.lanes = vec![gain.clone()];
            rest.asked = vec![(gain.clone(), value)];
        };
        poll(0.35);
        writing.start_from_rest(&engine.project, &[]);
        poll(0.8);
        let gesture = vec![
            ParameterChange::Begin {
                parameter: gain.parameter.clone(),
            },
            ParameterChange::Value {
                parameter: gain.parameter.clone(),
                value: Normalized::new(0.8),
            },
        ];
        writing.start_from_rest(&engine.project, &[(10, gesture.clone())]);
        let lane = writing.made.lock().unwrap().get(&gain).unwrap().clone();
        assert_eq!(lane.value_at(0.0), Some(0.35));
        let writer = &writing.writer;
        writer.follow(Automation::from_envelopes([lane]), [(gain.clone(), Mode::Touch)]);
        writer.transport(Transport::Play, 0.0);
        let mut editing = BTreeMap::new();
        editor_changes(writer, &mut editing, 10, gesture, 1.0, 20.0);
        editor_changes(
            writer,
            &mut editing,
            10,
            vec![ParameterChange::End {
                parameter: gain.parameter.clone(),
            }],
            2.0,
            21.0,
        );
        let points = writer
            .take()
            .into_iter()
            .find_map(|event| match event {
                Written::Action {
                    action: AutomationAction::WritePoints { points, .. },
                    ..
                } => Some(points),
                _ => None,
            })
            .unwrap();
        assert!(points.iter().any(|p| (p.value - 0.8).abs() < 1e-9));
        assert_eq!(points.last().unwrap().value, 0.35);
    }

    /// A plug-in's own knob, turned at its editor in touch while playing,
    /// writes its envelope: the gesture is one pass, one write_points.
    #[test]
    fn a_plug_ins_own_knob_writes_its_envelope() {
        let gain = Address::new(Holder::Slot(10), ParameterId::Number(0));
        let writer = AutomationWriter::new(Writing::default());
        let envelope = Envelope {
            points: vec![curve::Point::new(0.0, 0.5)],
            armed: true,
            ..Envelope::new(EnvelopeId(1), gain.clone())
        };
        writer.follow(Automation::from_envelopes([envelope]), [(gain.clone(), Mode::Touch)]);
        writer.transport(Transport::Play, 0.0);
        let mut editing = BTreeMap::new();
        let value = |v: f64| ParameterChange::Value {
            parameter: ParameterId::Number(0),
            value: Normalized::new(v),
        };
        editor_changes(
            &writer,
            &mut editing,
            10,
            vec![
                ParameterChange::Begin {
                    parameter: ParameterId::Number(0),
                },
                value(0.6),
            ],
            1.0,
            20.0,
        );
        editor_changes(&writer, &mut editing, 10, vec![value(0.8)], 1.5, 20.5);
        assert_eq!(writer.writing(), std::slice::from_ref(&gain), "held at its editor");
        editor_changes(
            &writer,
            &mut editing,
            10,
            vec![ParameterChange::End {
                parameter: ParameterId::Number(0),
            }],
            2.0,
            21.0,
        );
        let actions: Vec<AutomationAction> = writer
            .take()
            .into_iter()
            .filter_map(|w| match w {
                Written::Action { action, .. } => Some(action),
                Written::Engine { .. } => None,
            })
            .collect();
        let [AutomationAction::WritePoints { id, points }] = actions.as_slice() else {
            panic!("{actions:?}")
        };
        assert_eq!(*id, EnvelopeId(1));
        assert!(points.iter().any(|p| p.at == 1.5 && (p.value - 0.8).abs() < 1e-12), "{points:?}");
        assert!(editing.is_empty());
    }

    /// A value from the editor outside a gesture is a touch with no touch
    /// sense: it ends a moment after its last value.
    #[test]
    fn a_hand_on_another_machine_holds_until_what_it_wrote_is_here() {
        let engine = crate::start(crate::Config {
            output: crate::Output::Offline,
            ..crate::Config::default()
        })
        .unwrap();
        let volume = Address::new(Holder::Master, strip::VOLUME);
        let writing = &engine.writing;
        let held = || writing.holds.lock().unwrap().get(&FaderOf::Master).map(|hold| hold.volume);
        let at = |ms| std::time::Instant::now() + std::time::Duration::from_millis(ms);
        engine.hand_from_away(volume.clone(), Hand::Holds(0.25));
        writing.settle_away(&engine.project, &engine.mix, at(10_000));
        assert_eq!(held(), Some(Held::Value(0.25)), "as long as the hand is on it");
        engine.hand_from_away(volume.clone(), Hand::LetsGo);
        writing.settle_away(&engine.project, &engine.mix, at(0));
        assert_eq!(held(), Some(Held::Value(0.25)));
        writing.settle_away(&engine.project, &engine.mix, at(200));
        assert_eq!(held(), Some(Held::Free));
        engine.hand_from_away(volume, Hand::Holds(0.5));
        engine.away_hands_off();
        writing.settle_away(&engine.project, &engine.mix, at(200));
        assert_eq!(held(), Some(Held::Free), "the line dropped under it");
    }

    #[test]
    fn a_value_outside_a_gesture_ends_after_the_timeout() {
        let gain = Address::new(Holder::Slot(10), ParameterId::Number(0));
        let writer = AutomationWriter::new(Writing::default());
        let mut editing = BTreeMap::new();
        editor_changes(
            &writer,
            &mut editing,
            10,
            vec![ParameterChange::Value {
                parameter: ParameterId::Number(0),
                value: Normalized::new(0.3),
            }],
            1.0,
            20.0,
        );
        assert_eq!(writer.writing(), [gain]);
        writer.expire(1.6, 20.6);
        assert!(writer.writing().is_empty());
    }
}
