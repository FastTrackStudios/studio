//! What takes long to work out: a kit's hits, a folder's best comp, a
//! vocal's notes, how loud tracks are. It listens to whole recordings, for
//! seconds or minutes, so nothing waits for it: it's worked out from the
//! song as it was when it was asked for, on a thread of its own, and lands
//! as one step when it's done. The song is edited, undone, saved and
//! exported as it is meanwhile, and an undo with nothing done since stops
//! it.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU8, Ordering},
};

use actions::Action;
use comping::BestCompChoice;
use dioxus::prelude::*;
use editing::EditGroupId;
use jobs::{Job, JobId, Jobs as _};
use project::ProjectState;
use timeline_view_model::{comp_reasons::CompReport, editing_ui};
use track::TrackId;

use super::{AskedFor, Screen};

/// One done within this, in milliseconds, is in the save or export asked for
/// right after it.
const NEARLY_DONE: f64 = 1000.;

/// What the engine calls it while it measures how loud tracks are.
const MEASURING: &str = "Measuring loudness";

/// How one of them ends: in the song or stopped, whichever comes first.
#[derive(Debug, Default)]
pub(crate) struct Long {
    ended: AtomicU8,
    /// What it's at now, on the engine's board.
    job: Mutex<Option<JobId>>,
}

const LANDS: u8 = 1;
const STOPPED: u8 = 2;

impl Long {
    /// What it came to goes into the song now: false when it was stopped.
    pub(crate) fn lands(&self) -> bool {
        self.ends(LANDS)
    }

    /// It never lands: false when it's landing already.
    fn stop(&self) -> bool {
        self.ends(STOPPED)
    }

    pub(crate) fn stopped(&self) -> bool {
        self.ended.load(Ordering::Acquire) == STOPPED
    }

    fn landing(&self) -> bool {
        self.ended.load(Ordering::Acquire) == LANDS
    }

    /// It's at `job` from here on.
    pub(crate) fn begins(&self, job: JobId) {
        *self.job.lock().unwrap_or_else(PoisonError::into_inner) = Some(job);
    }

    fn is_at(&self, job: JobId) -> bool {
        *self.job.lock().unwrap_or_else(PoisonError::into_inner) == Some(job)
    }

    fn ends(&self, how: u8) -> bool {
        self.ended.compare_exchange(0, how, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }
}

/// One under way, as the window that asked for it keeps it.
#[derive(Clone)]
pub(crate) struct UnderWay {
    pub(super) long: Arc<Long>,
    pub(super) asked: AskedFor,
    /// The song it's worked out from.
    pub(super) on: ProjectState,
    /// How many steps an undo could take back when it was asked for.
    depth: i64,
    /// On the window's clock ([`Screen::now`]).
    began: f64,
    group: Option<EditGroupId>,
}

/// Whether `action` listens to whole recordings (or cuts a whole part) before
/// it's done. One hit moved or one item split isn't: it's done at once.
pub(super) fn takes_long(action: &Action) -> bool {
    use editing::EditRequest as E;
    match action {
        Action::CompAnalysis(_) | Action::Tuner(vocal_tuning::TuningRequest::AnalyseTakes { .. }) => true,
        Action::Edit(request) => matches!(
            request,
            E::SetUpKit { .. }
                | E::SetUpLanes { .. }
                | E::Detect { .. }
                | E::Apply { .. }
                | E::Plan { .. }
                | E::QuantizeEvents { .. }
                | E::Requantize { .. }
                | E::Revert { .. }
                | E::FillGaps { .. }
                | E::Level { .. }
                | E::KeyFromEvents { .. }
                | E::Bench { .. }
        ),
        Action::Arrange(request) => request.listens(),
        _ => false,
    }
}

/// The edit group `actions` are of.
fn group_of(actions: &[Action]) -> Option<EditGroupId> {
    actions.iter().find_map(|action| match action {
        Action::Edit(request) => Some(request.group()),
        Action::Editing(action) => Some(action.group()),
        _ => None,
    })
}

impl Screen {
    /// Whether `asks`, one gesture's, take long: one of them does, or the
    /// hits they're of are still being worked out.
    pub(super) fn take_long(&self, asks: &[(Vec<Action>, AskedFor)]) -> bool {
        asks.iter().any(|(actions, _)| {
            let group = group_of(actions);
            actions.iter().any(takes_long) || group.is_some() && self.long.peek().iter().any(|each| each.group == group)
        })
    }

    /// `asked` begins: listed until it lands or is stopped.
    pub(super) fn begins(&self, actions: &[Action], asked: &AskedFor) -> Arc<Long> {
        let long = Arc::new(Long::default());
        let (on, depth) = {
            let studio = self.platform.studio.borrow();
            (studio.project(), studio.depth())
        };
        let mut under_way = self.long;
        under_way.write().push(UnderWay {
            long: long.clone(),
            asked: asked.clone(),
            on,
            depth,
            began: self.now(),
            group: group_of(actions),
        });
        long
    }

    /// The one that's `long` is over: what the window kept of it.
    pub(super) fn is_over(&self, long: &Arc<Long>) -> Option<UnderWay> {
        let at = self.long.peek().iter().position(|each| Arc::ptr_eq(&each.long, long))?;
        let mut under_way = self.long;
        let over = under_way.write().remove(at);
        Some(over)
    }

    /// Whether what one came to is going into the song this very moment.
    pub(super) fn one_lands(&self) -> bool {
        self.long.peek().iter().any(|each| each.long.landing())
    }

    /// Whether one was asked for a moment ago, and may be done in another:
    /// a save right after a short part's hits has them in it.
    pub(super) fn nearly_done(&self) -> bool {
        let now = self.now();
        self.long
            .peek()
            .iter()
            .any(|each| each.asked.changes_the_song() && now - each.began < NEARLY_DONE)
    }

    /// Whether the last thing asked for is still being worked out, and is
    /// stopped: things are taken back in the order they were asked for, so an
    /// edit made since goes first.
    pub(super) fn undo_stops_the_last(&self) -> bool {
        let depth = self.platform.studio.borrow().depth();
        let last = self.long.peek().iter().rev().find(|each| each.asked.changes_the_song()).cloned();
        last.is_some_and(|last| last.depth >= depth && self.stop(&last.long))
    }

    /// The edits asked for once the undo was deeper than `depth` are
    /// stopped: the song goes back to before them.
    pub(crate) fn stop_those_since(&self, depth: i64) {
        self.stop_where(|each| each.asked.changes_the_song() && each.depth > depth);
    }

    /// Another song is open: all of them are stopped.
    pub(super) fn stop_all(&self) {
        self.stop_where(|_| true);
    }

    fn stop_where(&self, which: impl Fn(&UnderWay) -> bool) {
        let these: Vec<_> = self.long.peek().iter().filter(|each| which(each)).cloned().collect();
        for each in these {
            self.stop(&each.long);
        }
    }

    /// The best comp of `folder` is known: made as this window's own step,
    /// of the phrases whose takes are still as they were `on` the song it
    /// was worked out from.
    pub(super) fn apply_best_comp(
        &self,
        on: Option<ProjectState>,
        folder: TrackId,
        choices: Vec<BestCompChoice>,
        reasons: Vec<comping::PhraseReason>,
    ) {
        let project = self.platform.studio.borrow().project();
        let mut report = self.comp_report;
        report.set((!reasons.is_empty()).then(|| CompReport {
            group: folder,
            reasons,
            heard: on.as_ref().unwrap_or(&project).clone(),
        }));
        let asked = choices.len();
        let choices = match &on {
            Some(before) => editing_ui::still_fit(before, &project, folder, choices),
            None => choices,
        };
        let kept = asked - choices.len();
        if (asked == 0 || !choices.is_empty())
            && let Some(edit) = editing_ui::apply_best_comp(&project, folder, &choices)
        {
            let folder = project.tracks.get(folder).map_or("", |folder| &folder.name);
            let called = if folder.is_empty() {
                "Best comp".into()
            } else {
                format!("Best comp, {folder}")
            };
            self.run_called(called, edit);
        }
        if kept == 0 {
            return;
        }
        if kept == asked {
            let mut refused = self.refused;
            refused.set(Some(
                "The best comp isn't made: the takes were changed while it was worked out".into(),
            ));
        } else {
            let mut told = self.told;
            told.set(Some(format!(
                "{kept} of {asked} places keep the take they had: it was changed while the best comp was worked out"
            )));
        }
    }

    /// What the line at the bottom shows is no longer wanted: false when
    /// that isn't one of these, such as an export.
    pub(super) fn stop_the_shown(&self) -> bool {
        self.status.stoppable().is_some_and(|job| self.stop_job(&job))
    }

    /// `job` is no longer wanted: false when it's none of these.
    pub(crate) fn stop_job(&self, job: &Job) -> bool {
        let measures = job.label == MEASURING;
        let is_it = |each: &&UnderWay| each.long.is_at(job.id) || measures && each.measures();
        let Some(this) = self.long.peek().iter().find(is_it).cloned() else {
            return false;
        };
        if !self.stop(&this.long) {
            return false;
        }
        // Its thread hears of it at its next look, and the line says so.
        if let Some(hub) = &self.platform.hub {
            let _ = hub.borrow().engine().jobs.cancel(job.id);
        }
        true
    }

    /// The loudness being measured is no longer wanted.
    pub(super) fn stop_measuring(&self) {
        let Some(hub) = &self.platform.hub else { return };
        let jobs = hub.borrow().engine().jobs.list();
        let shown = jobs.iter().rev().find(|job| job.label == MEASURING);
        if shown.is_some_and(|job| self.stop_job(job)) {
            return;
        }
        // Not begun yet.
        let measuring = self.long.peek().iter().rev().find(|each| each.measures()).cloned();
        if let Some(measuring) = measuring {
            self.stop(&measuring.long);
        }
    }

    fn stop(&self, long: &Arc<Long>) -> bool {
        if !long.stop() {
            return false;
        }
        let Some(stopped) = self.is_over(long) else { return true };
        self.answered_one(&stopped.asked);
        // Its thread is at it still: the next one asked for begins at once.
        let measures = stopped.measures();
        if !self.long.peek().iter().any(|each| each.measures() == measures) {
            let queue = if measures { &self.measurements } else { &self.computing };
            queue.take();
        }
        true
    }
}

impl UnderWay {
    pub(super) fn measures(&self) -> bool {
        matches!(self.asked, AskedFor::Staging(..))
    }
}

#[test]
fn one_lands_or_is_stopped_and_never_both() {
    let (landed, stopped) = (Long::default(), Long::default());
    assert!(landed.lands() && !landed.stop() && !landed.stopped() && landed.landing());
    assert!(stopped.stop() && !stopped.lands() && stopped.stopped() && !stopped.landing());
}
