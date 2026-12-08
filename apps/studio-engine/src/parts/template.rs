//! Preparing a song by the golden template, and its guide track.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// Prepare the project open now with the golden template, as old Studio
    /// did on opening a song (`engine_core::prepare`, organize on): its
    /// tracks filed into the template's folders and buses, their chains,
    /// the kit's and vocals' returns, the levels it finds by listening, its
    /// guide; as one step, so one undo takes it back. A project prepared
    /// already takes no step. No chart: [`prepare_with`](Self::prepare_with)
    /// lays one.
    pub fn prepare(&self) -> Result<PrepareReport, PrepareFailed> {
        self.prepare_with(PrepareOptions::default())
    }

    /// [`prepare`](Self::prepare), as `options` say: the song's chart laid
    /// over it first (its tempo map, sections, key and song markers, then
    /// the guide over its sections; `PrepareOptions::beside` for the `.kf`
    /// beside the file opened), the guide with the options given.
    pub fn prepare_with(&self, options: PrepareOptions) -> Result<PrepareReport, PrepareFailed> {
        // The operation's one wide event: what it found and did, how it
        // ended, how long it took.
        let span = tracing::info_span!(
            "engine.prepare",
            song.tracks = tracing::field::Empty,
            prepare.actions = tracing::field::Empty,
            prepare.notes = tracing::field::Empty,
            outcome = tracing::field::Empty,
            error.reason = tracing::field::Empty,
            duration_ms = tracing::field::Empty,
        );
        let _entered = span.enter();
        let began = std::time::Instant::now();
        let prepared = self.prepare_measured(options, &span);
        let ms = began.elapsed().as_secs_f64() * 1e3;
        let outcome = match &prepared {
            Ok(report) if report.actions > 0 => "prepared",
            Ok(_) => "unchanged",
            Err(_) => "failed",
        };
        span.record("outcome", outcome).record("duration_ms", ms);
        if let Err(why) = &prepared {
            span.record("error.reason", why.reason());
        }
        tracing::info!(
            { telemetry::metric::SONG_PREPARES } = 1_u64,
            { telemetry::metric::SONG_PREPARE_MS } = ms,
            outcome,
            "song prepared"
        );
        prepared
    }

    /// [`prepare_with`](Self::prepare_with)'s work, its counts recorded on `span`.
    fn prepare_measured(&self, options: PrepareOptions, span: &tracing::Span) -> Result<PrepareReport, PrepareFailed> {
        let state = self.project.state();
        span.record("song.tracks", state.tracks.all().len());
        let prepared = prepare::actions(&state, &self.golden, &self.media, &options, &self.song_title())?;
        let actions = prepared.actions.len();
        span.record("prepare.actions", actions)
            .record("prepare.notes", prepared.notes.len());
        if actions > 0 {
            self.project.execute_all(prepared.actions)?;
        }
        Ok(PrepareReport {
            actions,
            chart: prepared.chart,
            notes: prepared.notes,
        })
    }

    /// The guide's generated tracks muted, or heard again, as one step:
    /// how many changed. Old Studio's prepare with its guide muted is what
    /// the references' prepared set rendered.
    pub fn mute_guide(&self, muted: bool) -> Result<usize, PrepareFailed> {
        let actions = golden_template::mute_guide(&self.project.state(), muted);
        let changed = actions.len();
        if changed > 0 {
            self.project.execute_all(actions)?;
        }
        Ok(changed)
    }

    /// The guide written again for the song as it is now (after its
    /// sections or tempo changed), as one step: never by itself. How many
    /// actions it took.
    pub fn regenerate_guide(&self) -> Result<usize, PrepareFailed> {
        let actions = prepare::regenerate_guide(&self.project.state(), &self.golden, &self.media)?;
        let count = actions.len();
        if count > 0 {
            self.project.execute_all(actions)?;
        }
        Ok(count)
    }
}

/// Why preparing failed: the template's rule, or the project refusing a step.
#[derive(Debug, thiserror::Error)]
pub enum PrepareFailed {
    #[error(transparent)]
    Template(#[from] golden_template::PrepareError),
    #[error(transparent)]
    Refused(#[from] ProjectError),
}

impl PrepareFailed {
    /// Why, as a span's and a metric's field: which rule refused.
    #[must_use]
    pub(crate) const fn reason(&self) -> &'static str {
        match self {
            PrepareFailed::Template(_) => "template",
            PrepareFailed::Refused(_) => "project_refused",
        }
    }
}

impl From<PrepareFailed> for EngineError {
    fn from(why: PrepareFailed) -> EngineError {
        match why {
            PrepareFailed::Refused(refused) => EngineError::Project(refused),
            other => EngineError::Project(ProjectError::Project(ProjectRefusal::Unreadable { why: other.to_string() })),
        }
    }
}
