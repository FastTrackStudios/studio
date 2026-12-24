//! The mix against a reference track (`reference.*`): which is heard, and
//! the reference's level, matched to the mix's.

#[allow(unused_imports)]
use crate::*;

use reference_compare::{Compared, ReferenceAction, Refused};
use render::{Listening as _, Span, Tap};

impl Engine {
    /// The mix against its reference, as it's set now. Never waits.
    pub fn compared(&self) -> Compared {
        *self.compared_now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// [`run`](Self::run)'s reference actions: each answers with what the
    /// comparison is set to.
    pub(crate) fn run_reference(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let actions::Action::Reference(action) = action else { unreachable!("routed here by `run`") };
        let compared = self.compare(action).map_err(actions::Refusal::Reference)?;
        Ok(Some(serde_json::to_value(compared).expect("our own values serialize")))
    }

    fn compare(&self, action: &ReferenceAction) -> Result<Compared, Refused> {
        let project = self.project.state();
        let mut next = reference_compare::after(self.compared(), &project, action)?;
        if let ReferenceAction::Match { from, to, mix_lufs } = action {
            let span = Span { from: from.unwrap_or(0.0), to: to.unwrap_or_else(|| project.end()) };
            let reference = self.reference_lufs(&project, next.track, span)?;
            let mix = mix_lufs.map_or_else(|| self.mix_lufs(span), Ok)?;
            next.db = reference_compare::matched(mix, reference)?;
        }
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).compare(next, &project);
        Ok(next)
    }

    /// How loud the reference is over `span`, as it's heard with no level
    /// of the comparison's on it: its tracks that play audio, each before
    /// its effects (a muted track is heard there too) and at its fader,
    /// summed as powers.
    fn reference_lufs(&self, project: &ProjectState, track: Option<track::TrackId>, span: Span) -> Result<f64, Refused> {
        let mut tracks = reference_compare::tracks(project, track);
        if tracks.is_empty() {
            return Err(Refused::NoReference);
        }
        tracks.retain(|id| project.items.all().iter().any(|item| item.track == *id));
        if tracks.is_empty() {
            return Err(Refused::Silent { what: "the reference".into() });
        }
        let points = tracks.into_iter().map(|track| render::Point { track, at: Tap::PreFx }).collect();
        let listen = render::Listen { points, span, solo: Default::default(), fresh: false, exact: false, bands: Default::default() };
        let heard = self.listening.listen(listen).map_err(|why| Refused::NotMeasured { why: why.to_string() })?;
        let powers = heard.points.iter().map(|point| {
            let gain = project.mixer.strip(point.point.track).gain;
            10_f64.powf(point.figures.loudness.integrated_lufs / 10.0) * gain * gain
        });
        Ok(10.0 * powers.sum::<f64>().log10())
    }

    /// How loud the mix is over `span`, rendered.
    fn mix_lufs(&self, span: Span) -> Result<f64, Refused> {
        let not = |why: String| Refused::NotMeasured { why };
        let measure = render::MeasureMix { tracks: Default::default(), span, master: true, post_fader: true, bands: Default::default(), bypass_signal: false, exact: false, full: false };
        let measured = self.listening.measure_mix(measure).map_err(|why| not(why.to_string()))?;
        measured.rows.iter().find(|row| row.track.is_none()).map(|row| row.figures.loudness.integrated_lufs).ok_or_else(|| not("the master wasn't measured".into()))
    }
}
