//! A person's first run, step by step, timed on the test's clock
//! (`docs/onboarding/README.md`, "The integration tests").
//!
//! A journey test drives the real app from a clean first launch to the
//! moment the person is done. It records each deliberate act as a
//! [`Journey::step`]; a step whose feature isn't built yet is a
//! [`Journey::todo`], naming the gap. [`Journey::finish`] prints one line
//! (`journey <name>: <n> steps, <t> s …`) and fails when a step is still to
//! do, when the person never reached done, or when the steps or the time ran
//! past the journey's budget. Time is the [`ManualClock`]'s, so a run is the
//! same every run.

use std::time::Duration;

use crate::ManualClock;

/// How many steps and how much time the design allows to reach done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Deliberate acts: presses, choices, typed values, files dropped.
    pub steps: usize,
    /// Time on the test's clock, reading time included.
    pub time: Duration,
}

/// One step the person took, or one still to build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Done, at this time on the clock.
    Taken { what: String, at: Duration },
    /// Not built yet; `gap` names it (the journey page's gap list).
    Todo { what: String, gap: String },
}

/// A first run being recorded.
#[derive(Debug)]
pub struct Journey {
    name: String,
    budget: Budget,
    clock: ManualClock,
    began: Duration,
    steps: Vec<Step>,
    done: Option<(String, Duration)>,
}

/// What [`Journey::finish`] measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub name: String,
    /// Steps taken (todo steps are not counted).
    pub steps: usize,
    /// From the journey's start to done (or to the last step, if not done).
    pub time: Duration,
    pub budget: Budget,
    /// The gaps still in the way, in order.
    pub todo: Vec<String>,
    /// The done moment, if reached.
    pub done: Option<String>,
}

impl Report {
    /// The one line a run prints.
    #[must_use]
    pub fn line(&self) -> String {
        let todo = if self.todo.is_empty() {
            String::new()
        } else {
            format!("; todo: {}", self.todo.join(" · "))
        };
        let done = self
            .done
            .as_deref()
            .map_or_else(|| "; not done".to_owned(), |done| format!("; done: {done}"));
        format!(
            "journey {}: {} steps, {:.1} s (budget {} steps, {:.0} s){done}{todo}",
            self.name,
            self.steps,
            self.time.as_secs_f64(),
            self.budget.steps,
            self.budget.time.as_secs_f64(),
        )
    }

    /// Whether the person reached done within the budget with nothing left to build.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.todo.is_empty() && self.done.is_some() && self.steps <= self.budget.steps && self.time <= self.budget.time
    }
}

impl Journey {
    /// A journey starting now on `clock`.
    #[must_use]
    pub fn new(name: &str, budget: Budget, clock: ManualClock) -> Journey {
        let began = clock.now();
        Journey {
            name: name.to_owned(),
            budget,
            clock,
            began,
            steps: Vec::new(),
            done: None,
        }
    }

    /// The person did `what`; the app's work for it has already run.
    pub fn step(&mut self, what: &str) {
        self.steps.push(Step::Taken {
            what: what.to_owned(),
            at: self.clock.now(),
        });
    }

    /// The person would do `what`, but `gap` isn't built: recorded, not taken.
    pub fn todo(&mut self, what: &str, gap: &str) {
        self.steps.push(Step::Todo {
            what: what.to_owned(),
            gap: gap.to_owned(),
        });
    }

    /// The person reached the journey's done moment, described as `what`.
    pub fn done(&mut self, what: &str) {
        self.done = Some((what.to_owned(), self.clock.now()));
    }

    /// Every step so far, taken and to do.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// What was measured, without judging it.
    #[must_use]
    pub fn report(&self) -> Report {
        let last = self.steps.iter().rev().find_map(|step| match step {
            Step::Taken { at, .. } => Some(*at),
            Step::Todo { .. } => None,
        });
        let end = self.done.as_ref().map(|(_, at)| *at).or(last).unwrap_or(self.began);
        Report {
            name: self.name.clone(),
            steps: self.steps.iter().filter(|step| matches!(step, Step::Taken { .. })).count(),
            time: end.saturating_sub(self.began),
            budget: self.budget,
            todo: self
                .steps
                .iter()
                .filter_map(|step| match step {
                    Step::Todo { what, gap } => Some(format!("{what} ({gap})")),
                    Step::Taken { .. } => None,
                })
                .collect(),
            done: self.done.as_ref().map(|(what, _)| what.clone()),
        }
    }

    /// Print the journey's line and fail unless it passed.
    ///
    /// # Panics
    /// When a step is still to do, done wasn't reached, or the budget was
    /// exceeded; the message is the journey's line.
    pub fn finish(self) -> Report {
        let report = self.report();
        println!("{}", report.line());
        assert!(report.passed(), "{}", report.line());
        report
    }
}
