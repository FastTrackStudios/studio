//! The comments on the mix, as an agent works through them (`review.*`,
//! `review_read.*`): left and answered by bar or section, read with what was
//! playing at each, and waited for.

use std::collections::VecDeque;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use comment::{
    Comments, Writer,
    ask::{LONGEST_WAIT, ReviewAction, ReviewQuery},
};
use mix_review::Review;
use project::{ProjectAction, ProjectState};

use crate::*;

/// How many looks back an asker may still ask what's new since.
const LOOKS_KEPT: usize = 64;
/// How often a wait looks whether the song changed.
const LOOKED_EVERY: Duration = Duration::from_millis(100);

/// What the comments were each time someone looked: what's new since is
/// what they lack.
pub(crate) struct Looks {
    /// This run of the app's: another's looks are none of ours.
    run: u64,
    made: u64,
    /// The look's name, the document it was of, and its comments.
    kept: VecDeque<(String, u64, Comments)>,
}

impl Looks {
    pub(crate) fn new() -> Looks {
        Looks {
            run: session_history::fresh_peer(),
            made: 0,
            kept: VecDeque::new(),
        }
    }

    fn keep(&mut self, document: u64, comments: &Comments) -> String {
        // The same comments again are the same look.
        if let Some((name, of, last)) = self.kept.back()
            && (*of, last) == (document, comments)
        {
            return name.clone();
        }
        self.made += 1;
        let name = format!("{:x}-{}", self.run & 0xFFFF_FFFF, self.made);
        self.kept.push_back((name.clone(), document, comments.clone()));
        let over = self.kept.len().saturating_sub(LOOKS_KEPT);
        self.kept.drain(..over);
        name
    }

    /// An agent opened comment `id` again itself: that's no news to it.
    fn opened(&mut self, document: u64, id: &comment::CommentId) {
        for (_, _, comments) in self.kept.iter_mut().filter(|(_, of, _)| *of == document) {
            let open = comment::CommentAction::SetCommentDone {
                id: id.clone(),
                done: false,
                by: Writer::agent(""),
            };
            // A look from before it was said: it was open then.
            if let Ok(opened) = comments.apply(&open) {
                *comments = opened;
            }
        }
    }

    fn kept(&self, name: &str, document: u64) -> Option<Comments> {
        let found = self.kept.iter().find(|(look, of, _)| look == name && *of == document);
        found.map(|(_, _, comments)| comments.clone())
    }
}

/// A read's answer: the comments, and the look to ask from next.
fn told(review: &Review, next: String) -> serde_json::Value {
    let mut told = serde_json::to_value(review).expect("our own values serialize");
    told["next"] = next.into();
    told
}

/// What `ask` comes to on `song`, and what's answered once `after` is made
/// of it.
pub(crate) fn said(ask: &ReviewAction, song: &ProjectState) -> Result<(comment::CommentId, Vec<ProjectAction>), actions::Refusal> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX));
    let (id, actions) = mix_review::to_actions(ask, song, now).map_err(actions::Refusal::Comments)?;
    Ok((id, actions.into_iter().map(ProjectAction::Comments).collect()))
}

/// The answer to what an agent said about the mix of `song`, as it is now.
pub(crate) fn done(song: &ProjectState, id: &comment::CommentId) -> Option<serde_json::Value> {
    Some(serde_json::to_value(mix_review::Done::of(song, id)).expect("our own values serialize"))
}

impl Engine {
    /// [`run`](Self::run)'s actions on the comments: on this engine's copy.
    pub(crate) fn run_review(&self, action: &actions::Action, request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        match action {
            actions::Action::Review(ask) => {
                let id = self.review_on(ask, &*self.project)?;
                self.record(request.by, vec![action.name().to_string()], None);
                Ok(done(&self.with_sections(self.project.state()), &id))
            }
            actions::Action::ReviewRead(query) => self.read_comments(query, &*self.project, &self.session, &|| Ok(())).map(Some),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// `ask` done on `copy` of the open song, and the comment it's about.
    ///
    /// # Errors
    ///
    /// A place, a track or a comment the song hasn't, or no words.
    pub fn review_on(&self, ask: &ReviewAction, copy: &dyn project::Project) -> Result<comment::CommentId, actions::Refusal> {
        let (id, actions) = said(ask, &self.with_sections(copy.state()))?;
        copy.execute_all(actions)?;
        if let ReviewAction::MarkDone { done: false, .. } = ask {
            let mut looks = self.looks.lock().unwrap_or_else(PoisonError::into_inner);
            looks.opened(self.session.document(), &id);
        }
        Ok(id)
    }

    /// The answer to what was said on `copy` of the open song.
    pub fn reviewed(&self, copy: &dyn project::Project, id: &comment::CommentId) -> Option<serde_json::Value> {
        done(&self.with_sections(copy.state()), id)
    }

    /// The comments on `copy` (as `shared`, the same document) of the open
    /// song. A wait looks again as the song changes, until somebody other
    /// than the asker says something, its time is up, or `still_open` says
    /// the song is another by now. Never call it on a window's thread.
    ///
    /// # Errors
    ///
    /// `still_open`'s.
    pub fn read_comments(
        &self,
        query: &ReviewQuery,
        copy: &dyn project::Project,
        shared: &dyn sync::SharedDocument,
        still_open: &dyn Fn() -> Result<(), actions::Refusal>,
    ) -> Result<serde_json::Value, actions::Refusal> {
        let document = self.session.document();
        let keep = |comments: &Comments| self.looks.lock().unwrap_or_else(PoisonError::into_inner).keep(document, comments);
        let (next, within, name) = match query {
            ReviewQuery::ListComments { done, brief } => {
                let song = copy.state();
                let next = keep(&song.comments);
                return Ok(told(&Review::of(&self.with_sections(song), *done, *brief), next));
            }
            ReviewQuery::WaitForComments { next, within, name } => (next, within, name),
        };
        let asker = Writer::agent(name.as_deref().unwrap_or_default()).id;
        let until = Instant::now() + Duration::from_secs(within.unwrap_or(LONGEST_WAIT).min(LONGEST_WAIT).into());
        let mut before = next
            .as_deref()
            .and_then(|next| self.looks.lock().unwrap_or_else(PoisonError::into_inner).kept(next, document));
        let mut looked = None;
        loop {
            let version = shared.version();
            let is_over = Instant::now() >= until;
            if looked.as_ref() != Some(&version) || is_over {
                let song = copy.state();
                let fresh = match &before {
                    Some(before) => mix_review::news(before, &song.comments, &asker),
                    None => mix_review::unanswered(&song.comments, &asker),
                };
                if is_over || !fresh.is_empty() {
                    let next = keep(&song.comments);
                    let timed_out = fresh.is_empty();
                    let mut told = told(&Review::of_news(&self.with_sections(song), &fresh), next);
                    told["timed_out"] = timed_out.into();
                    return Ok(told);
                }
                // From here on, whatever comes is new.
                before.get_or_insert(song.comments);
                looked = Some(version);
            }
            std::thread::sleep(LOOKED_EVERY);
            still_open()?;
        }
    }

    /// `song` with the chart's sections where it has no regions of its own.
    pub fn with_sections(&self, song: ProjectState) -> ProjectState {
        if !song.marks.regions().is_empty() {
            return song;
        }
        let read = actions::Action::Read(actions::read::ReadAction::GetChart);
        let chart = self.run_part(engine_part::CHART, &read).ok().flatten().unwrap_or_default();
        song_place::with_chart_sections(song.clone(), &chart).map_or(song, |(laid, _)| laid)
    }
}
