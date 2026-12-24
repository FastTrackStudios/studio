//! [`song_template::SongTemplate`] by the golden template: what the
//! engine's `prepare`, `regenerate_guide`, `mute_guide` and `recolour`
//! did (`studio-engine`'s `parts/template.rs` and `parts/recolour.rs`),
//! moved as they were onto the project and media they're given.

use golden_template::Golden;
use media::MediaStoreRef;
use project::{Project as _, ProjectError, ProjectRef};
use song_template::{PrepareOptions, PrepareReport, SongTemplate, TemplateError};
use track::TrackId;

/// The golden template, preparing the project it's given.
pub struct GoldenTemplate {
    project: ProjectRef,
    media: MediaStoreRef,
    /// Old Studio's golden template, read when this is made.
    golden: Golden,
}

impl GoldenTemplate {
    /// The golden template (read now) over `project`, hearing its audio
    /// from `media`.
    #[must_use]
    pub fn new(project: ProjectRef, media: MediaStoreRef) -> GoldenTemplate {
        GoldenTemplate {
            project,
            media,
            golden: golden_template::golden(),
        }
    }

    /// [`SongTemplate::prepare`]'s work, its counts recorded on `span`.
    fn prepare_measured(&self, options: &PrepareOptions, span: &tracing::Span) -> Result<PrepareReport, TemplateError> {
        let state = self.project.state();
        span.record("song.tracks", state.tracks.all().len());
        let prepared = crate::actions(&state, &self.golden, &self.media, options, &options.title).map_err(template)?;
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
}

/// The template's rule that refused, as the contract carries it.
fn template(why: golden_template::PrepareError) -> TemplateError {
    TemplateError::Template { why: why.to_string() }
}

impl SongTemplate for GoldenTemplate {
    fn prepare(&self, options: PrepareOptions) -> Result<PrepareReport, TemplateError> {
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
        let prepared = self.prepare_measured(&options, &span);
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

    fn regenerate_guide(&self) -> Result<usize, TemplateError> {
        let actions = crate::regenerate_guide(&self.project.state(), &self.golden, &self.media).map_err(template)?;
        let count = actions.len();
        if count > 0 {
            self.project.execute_all(actions)?;
        }
        Ok(count)
    }

    fn mute_guide(&self, muted: bool) -> Result<usize, TemplateError> {
        let actions = golden_template::mute_guide(&self.project.state(), muted);
        let changed = actions.len();
        if changed > 0 {
            self.project.execute_all(actions)?;
        }
        Ok(changed)
    }

    fn recolour(&self, before: Vec<(TrackId, String)>, new_too: bool) -> Result<usize, ProjectError> {
        let span = tracing::info_span!(
            "engine.recolour",
            recolour.renamed = before.len(),
            recolour.new_too = new_too,
            recolour.tracks = tracing::field::Empty
        );
        let _entered = span.enter();
        let Ok(template) = self.golden.template() else { return Ok(0) };
        let actions = track_colours::recolour(&before, &self.project.state(), &template, new_too);
        let count = actions.len();
        span.record("recolour.tracks", count);
        if count > 0 {
            self.project.execute_all(actions)?;
            tracing::info!({ telemetry::metric::TRACKS_RECOLOURED } = count as u64, "tracks recoloured");
        }
        Ok(count)
    }
}
