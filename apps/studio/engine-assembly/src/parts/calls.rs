//! The cue line: what the music director calls, and what the set has
//! queued, on every screen of the session ([`call`]). It's kept with the
//! session's people ([`session_host::Host::calls`]), never in the song.
//! Here it's looked after from the loop [`Engine::link_tick`] runs on: the
//! set's own moves are called, a call is taken off once it has happened,
//! and one spoken is said by the song's guide, where only the players hear
//! it.

use crate::*;

use ::call::{Call, CallAction, CallError, CallKind, CallNow, Here, bars_on, bars_to_go};
use effect_chains::Owner;
use midi_conventions::Cue;
use session::SessionHost as _;

/// The guide's own track, and its instrument.
const GUIDE: &str = "Guide";
const INSTRUMENT: &str = "fts:guide";

/// What the set has coming: its entry, where its queued move goes and
/// lands, and the section it goes round in.
type Coming = (u64, Option<(setlist::MoveTo, f64)>, Option<u64>);

/// The cue line as last looked at.
#[derive(Default)]
pub(crate) struct CallsHere {
    coming: Option<Coming>,
    /// Where the song was, seconds.
    before: f64,
    standing: Option<Call>,
    /// The call standing was spoken here, or couldn't be.
    said: bool,
    unsaid: Option<String>,
}

/// The guide's word for `call`, if it has one.
fn cue_of(call: &Call) -> Option<Cue> {
    let section = |name: &str| guide::sections::Section::named(0.0, 0.0, name).cue();
    match call.kind {
        CallKind::Vamp => Some(Cue::Vamp),
        CallKind::Out => Some(Cue::Outro),
        CallKind::Bridge => Some(Cue::Bridge),
        CallKind::Down => Some(Cue::Breakdown),
        CallKind::End => Some(Cue::Ending),
        CallKind::Again => section(call.text.strip_suffix(" again").unwrap_or(&call.text)),
        CallKind::Custom => section(&call.text),
        CallKind::Build | CallKind::LastTime => None,
    }
}

/// The block of the guide that speaks to the players alone, or why there's
/// none.
fn guide_in(project: &project::ProjectState) -> Result<u64, &'static str> {
    let found = project
        .tracks
        .all()
        .iter()
        .filter(|track| track.name.trim().eq_ignore_ascii_case(GUIDE))
        .find_map(|track| {
            let chain = project.effects.chain(Owner::Track(track.id))?;
            let blocks = chain.lanes.iter().flat_map(|lane| &lane.blocks);
            let slot = blocks
                .filter_map(|block| effect_chains::slots::slot_of(block).ok())
                .find(|slot| slot.effect.0 == INSTRUMENT)?;
            Some((track.id, slot))
        });
    match found {
        None => Err("the song has no Guide track to speak on"),
        Some((track, _)) if !project.routing.ears().tracks.contains(&track) => {
            Err("the Guide track isn't the players' alone: the house would hear it")
        }
        // Without its recordings it has clicks and counts and no words.
        Some((_, slot)) if slot.state.as_deref().is_none_or(|folder| !Path::new(folder).is_dir()) => {
            Err("the guide's voice isn't on this computer")
        }
        Some((_, slot)) => Ok(slot.id.0),
    }
}

impl Engine {
    pub(crate) fn run_call(&self, action: &actions::Action, by: session::Author) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        match action {
            Action::Call(action) => self.do_call(action, by).map(|()| None).map_err(actions::Refusal::Call),
            Action::Read(ReadAction::GetCall) => {
                let now = serde_json::to_value(self.call_now());
                Ok(Some(now.expect("our own values serialize")))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// `action` on the cue line of every screen, by `by`.
    ///
    /// # Errors
    /// It isn't done: why.
    pub fn do_call(&self, action: &CallAction, by: session::Author) -> Result<(), CallError> {
        let heard = self.heard_now();
        let project = self.project.state();
        let session = self.session_host.session();
        let name = session.person(by.person).map(|person| person.name.as_str());
        // The song that plays out isn't the project any more.
        let section = (!heard.plays_out).then(|| section_at(&project, heard.seconds)).flatten();
        let here = Here {
            at: self.session_host.peer(),
            by: name.unwrap_or_default(),
            entry: heard.performance.as_ref().map(|performance| performance.current.0),
            now: heard.seconds,
            section: section.map(|region| (region.name.as_str(), region.end)),
            tempo: &project.tempo,
        };
        self.session_host.call(|calls| calls.apply(action, &here))
    }

    /// What's called on every screen, and the bars left until it happens:
    /// never waits, for a window's frame.
    pub fn call_now(&self) -> CallNow {
        let calls = self.session_host.calls();
        let to_go = calls.standing.as_ref().and_then(|call| {
            let heard = self.heard_now();
            (!heard.plays_out).then(|| bars_to_go(call, heard.seconds, &self.project.latest().project.tempo))?
        });
        CallNow {
            bars_to_go: to_go,
            unsaid: calls.spoken.then(|| self.calls_here().unsaid.clone()).flatten(),
            calls,
        }
    }

    fn calls_here(&self) -> std::sync::MutexGuard<'_, CallsHere> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The set and the song looked at, a few times in a block's length.
    pub(crate) fn follow_calls(&self) {
        let heard = self.heard_now();
        if heard.plays_out {
            return;
        }
        let mut here = self.calls_here();
        let peer = self.session_host.peer();
        let coming = heard.performance.as_ref().map(|performance| {
            let queued = performance.queued.as_ref().map(|queued| (queued.to.clone(), queued.lands_at));
            (performance.current.0, queued, performance.vamping)
        });
        if coming != here.coming {
            let project = self.project.state();
            let section = section_at(&project, heard.seconds).map(|region| region.id.0);
            let next = heard
                .performance
                .as_ref()
                .and_then(|performance| set_performance::called::of_the_set(performance, section, peer));
            here.coming = coming;
            let theirs = self.session_host.calls().standing;
            match next {
                Some(call) => self.change_calls(|calls| calls.with(call, peer)),
                // One somebody said since stays.
                None if theirs.is_some_and(|call| call.queued && call.at == peer) => self.change_calls(|calls| calls.cleared(peer)),
                None => {}
            }
        }
        let mut calls = self.session_host.calls();
        let entry = heard.performance.as_ref().map(|performance| performance.current.0);
        let over = |call: &Call| call.at == peer && call.is_over(entry, here.before, heard.seconds);
        if calls.standing.as_ref().is_some_and(over) {
            self.change_calls(|calls| calls.cleared(peer));
            calls.standing = None;
        }
        here.before = heard.seconds;
        if calls.standing != here.standing {
            here.standing = calls.standing.clone();
            here.said = false;
            if let Some(call) = &calls.standing {
                here.unsaid = None;
                self.say_in_log(show_log::Kind::Call {
                    text: call.text.clone(),
                    by: call.by.clone(),
                });
            }
        }
        if let Some(call) = calls.standing.filter(|_| calls.spoken && heard.playing && !here.said) {
            let project = self.project.state();
            // A bar before it happens, or at once.
            let due = call
                .lands_at
                .is_none_or(|lands| heard.seconds >= bars_on(&project.tempo, lands, -1));
            if due {
                here.said = true;
                // Not held while it waits for the mix: screens read it.
                drop(here);
                let unsaid = self
                    .speak(&call, &project)
                    .err()
                    .map(|why| format!("\"{}\" wasn't spoken: {why}.", call.text));
                self.calls_here().unsaid = unsaid;
            }
        }
    }

    fn change_calls(&self, change: impl FnOnce(&::call::Calls) -> ::call::Calls) {
        let Ok(()) = self.session_host.call(|calls| Ok::<_, std::convert::Infallible>(change(calls)));
    }

    /// `call` said by the song's guide.
    fn speak(&self, call: &Call, project: &project::ProjectState) -> Result<(), &'static str> {
        let cue = cue_of(call).ok_or("the guide has no word for it")?;
        let block = guide_in(project)?;
        if self.strike(block, cue.note(), Cue::VELOCITY) {
            Ok(())
        } else {
            Err("the guide isn't loaded")
        }
    }
}

/// The section of the song at `seconds`.
fn section_at(project: &project::ProjectState, seconds: f64) -> Option<&marker::Region> {
    let sections = song_base::sections(&project.marks);
    sections
        .into_iter()
        .rev()
        .find(|region| (region.start..region.end).contains(&(seconds + 1e-6)))
}
