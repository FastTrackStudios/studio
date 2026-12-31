//! What this window's person has claimed, and what the others' work keeps
//! this window from ([`session::claims`]): every edit asks here first,
//! whichever way it's made.

use actions::Refusal;
use project::{Project as _, ProjectAction, ProjectState};
use session::{
    Author, Session, SessionAction, SessionError, SessionHost as _,
    claims::{Claim, Strength, Target},
};
use studio_engine::SessionHost as Host;
use telemetry::metric;

use super::Studio;

/// How long the tempo or the key stays this person's after their last change
/// of it: long enough for the next one, short enough that nobody waits.
const KEPT_FOR_MS: f64 = 4_000.0;

/// What this person has claimed, as they said it or as they work.
#[derive(Debug, Clone, Default)]
pub(super) struct Claims(Vec<(Claim, Taken)>);

/// How a claim came to be.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Taken {
    /// They said so: theirs until they release it.
    Said,
    /// By changing it: theirs for a while after the last change, at.
    Working(f64),
}

impl Claims {
    pub(super) fn said(&self) -> Vec<Claim> {
        self.0.iter().map(|(claim, _)| *claim).collect()
    }

    /// Those said by name are now `said`.
    fn says(&mut self, said: &[Claim]) {
        self.0
            .retain(|(claim, taken)| matches!(taken, Taken::Working(_)) && said.iter().any(|one| one.what == claim.what));
        for claim in said {
            if !self.0.iter().any(|(one, _)| one.what == claim.what) {
                self.0.push((*claim, Taken::Said));
            }
        }
    }

    /// `edits` were made at `now_ms`: what only one person can change at a
    /// time is this one's for a while.
    fn made(&mut self, edits: &[Target], now_ms: f64) -> bool {
        let before = self.0.len();
        for &what in edits {
            match self.0.iter_mut().find(|(claim, _)| claim.what == what) {
                Some((_, Taken::Working(last))) => *last = now_ms,
                Some((_, Taken::Said)) => {}
                None if before >= session::claims::MOST_CLAIMS => {}
                None => self.0.push((
                    Claim {
                        what,
                        strength: Strength::Hard,
                        since_ms: now_ms,
                    },
                    Taken::Working(now_ms),
                )),
            }
        }
        self.0.len() != before
    }

    /// Those worked on no longer go; whether any did.
    fn pass(&mut self, in_hand: bool, now_ms: f64) -> bool {
        let before = self.0.len();
        self.0
            .retain(|(_, taken)| !matches!(taken, Taken::Working(last) if !in_hand && now_ms - last > KEPT_FOR_MS));
        self.0.len() != before
    }

    fn end(&mut self, what: Target) -> bool {
        let before = self.0.len();
        self.0.retain(|(claim, _)| claim.what != what);
        self.0.len() != before
    }
}

/// [`allowed`], of what others are working on alone, for an edit the song has
/// been asked about. `state` is read only with somebody else here.
pub(super) fn unclaimed(host: &Host, by: Author, state: impl FnOnce() -> ProjectState, edits: &[ProjectAction]) -> Result<(), Refusal> {
    let session = host.session();
    if session.people().iter().all(|person| person.id == by.person) {
        return Ok(());
    }
    ask(&session, by, &state(), edits)
}

/// Whether `by` may make `edits`, one step: what the song itself refuses, and
/// what somebody else is working on.
pub(super) fn allowed(host: &Host, by: Author, state: &ProjectState, edits: &[ProjectAction]) -> Result<(), Refusal> {
    studio_engine::allowed(state, edits)?;
    ask(&host.session(), by, state, edits)
}

fn ask(session: &Session, by: Author, state: &ProjectState, edits: &[ProjectAction]) -> Result<(), Refusal> {
    actions::claims::check(session, by, state, edits).map_err(|why| {
        tracing::info!({ metric::SESSION_CLAIMS_REFUSED } = 1, %why, "an edit waits for somebody else's work");
        why.into()
    })
}

/// Of `edits`, what only one person can change at a time and goes on being
/// changed: a track taken out is over once it's done.
pub(super) fn one_at_a_time(edits: &[ProjectAction]) -> Vec<Target> {
    let mut found = Vec::new();
    for edit in edits {
        let what = match edit {
            ProjectAction::Tempo(_) => Target::Tempo,
            ProjectAction::SongKey(_) => Target::Key,
            _ => continue,
        };
        if !found.contains(&what) {
            found.push(what);
        }
    }
    found
}

impl Studio {
    /// Whether this person may make `edits` now, one step on their copy.
    pub(super) fn may_edit(&self, state: &ProjectState, edits: &[ProjectAction]) -> Result<(), Refusal> {
        allowed(&self.host, self.who.author, state, edits)
    }

    /// `worked` was changed just now, at `now_ms`.
    pub(super) fn has_worked_on(&mut self, worked: &[Target], now_ms: f64) {
        if self.claims.made(worked, now_ms) {
            tracing::debug!({ metric::SESSION_CLAIMS } = 1, strength = "hard", "claimed by changing it");
            self.presence_changed = true;
        }
    }

    /// Claim something, release it, or end somebody's claim.
    pub(super) fn act_on_claims(&mut self, action: SessionAction) -> Result<(), Refusal> {
        let by = self.who.author;
        if let SessionAction::Claim { what, strength, .. } = &action {
            let state = self.project.state();
            let track = |what| actions::claims::track_of(&state, what);
            if let Some((by, theirs)) = self.host.session().in_the_way(by, *what, *strength, &track) {
                return Err(SessionError::Claimed { by, what: theirs.what }.into());
            }
        }
        self.does_here(by, action.clone())?;
        match &action {
            SessionAction::Claim { what, strength, .. } => {
                let strength = match strength {
                    Strength::Soft => "soft",
                    Strength::Hard => "hard",
                };
                tracing::info!({ metric::SESSION_CLAIMS } = 1, strength, ?what, "claimed");
            }
            SessionAction::BreakClaim { person, what } => {
                tracing::info!(
                    { metric::SESSION_CLAIMS_BROKEN } = 1,
                    by = by.person.0,
                    person = person.0,
                    ?what,
                    "ended somebody's claim"
                );
            }
            _ => {}
        }
        let session = self.host.session();
        let ours = session.device(by).map(|device| device.presence.claims.clone());
        self.claims.says(&ours.unwrap_or_default());
        self.presence_changed = true;
        Ok(())
    }

    /// Our claims as they are at `now_ms`: what we're done with is anyone's
    /// again, and so is what somebody ended.
    pub(super) fn look_at_claims(&mut self, now_ms: f64) {
        let mut changed = self.claims.pass(self.in_hand(), now_ms);
        if !self.claims.0.is_empty() {
            let session = self.host.session();
            let broken = session.device(self.who.author).map(|device| device.broken.clone());
            for what in broken.unwrap_or_default() {
                changed |= self.claims.end(what);
            }
        }
        self.presence_changed |= changed;
    }

    /// `why`, for whoever sits here: with the names of who is meant.
    #[must_use]
    pub fn in_words(&self, why: &Refusal) -> String {
        let said = match why {
            Refusal::Session(why) => session_people::in_words(&self.host.session(), why),
            _ => None,
        };
        said.unwrap_or_else(|| why.to_string())
    }
}
