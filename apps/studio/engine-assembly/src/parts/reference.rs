//! The mix against a reference track (`reference.*`): which is heard, and
//! the reference's level, matched to the mix's.

#[allow(unused_imports)]
use crate::*;

use reference_compare::{Compared, ReferenceAction, Refused};
use render::{Listening as _, Span, Tap};

impl Engine {
    /// Another song is open: its mix is heard, its reference at its own
    /// level, its loudness measured from nothing.
    pub(crate) fn heard_afresh(&self) {
        let project = self.project.state();
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.compare(reference_compare::following(Compared::default(), &project), &project);
        if mix.mastering.placed().is_some() {
            mix.mastering = super::mastering::Mastered::Out;
            mix.follow(&project);
        }
        drop(mix);
        self.meters.measure_master_afresh();
    }

    /// The mix against its reference, as it's set now. Never waits.
    pub fn compared(&self) -> Compared {
        *self.compared_now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// [`run`](Self::run)'s reference actions: each answers with what the
    /// comparison is set to.
    pub(crate) fn run_reference(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let actions::Action::Reference(action) = action else {
            unreachable!("routed here by `run`")
        };
        let compared = crate::parts::render::beside_the_sound(|| self.compare(action)).map_err(actions::Refusal::Reference)?;
        Ok(Some(serde_json::to_value(compared).expect("our own values serialize")))
    }

    fn compare(&self, action: &ReferenceAction) -> Result<Compared, Refused> {
        let project = self.project.state();
        let mut next = reference_compare::after(self.compared(), &project, action)?;
        if let ReferenceAction::Choose { track } = action
            && project.mixer.reference != *track
        {
            // The song's to keep: the mix follows it as any change of it.
            self.project
                .execute(mixer::MixerAction::SetReference { track: *track }.into())
                .map_err(|why| Refused::NotKept { why: why.to_string() })?;
            return Ok(self.compared());
        }
        if let ReferenceAction::Match { from, to, mix_lufs } = action {
            let span = Span {
                from: from.unwrap_or(0.0),
                to: to.unwrap_or_else(|| project.end()),
            };
            let reference = self.reference_lufs(&project, next.track, span)?;
            let mix = mix_lufs.map_or_else(|| self.mix_lufs(span), Ok)?;
            let db = reference_compare::matched(mix, reference)?;
            // Measuring takes a while: another may have been chosen since.
            let now = self.compared();
            if now.track != next.track {
                return Ok(now);
            }
            next = Compared { db, ..now };
        }
        let project = self.project.state();
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).compare(next, &project);
        Ok(next)
    }

    /// The reference's short-term loudness all along the song, one reading
    /// a second, for a window that matches it to the mix as it's heard:
    /// `track`'s, or the song's own. Renders: never on a window's thread.
    ///
    /// # Errors
    ///
    /// There's no reference, it plays nothing, or it couldn't be rendered.
    pub fn reference_loudness(&self, track: Option<track::TrackId>) -> Result<Vec<f64>, Refused> {
        let project = self.project.state();
        let heard = self.hear_reference(
            &project,
            track,
            Span {
                from: 0.0,
                to: project.end(),
            },
        )?;
        let seconds = heard.iter().map(|(_, figures)| figures.short_term_lufs.len()).max().unwrap_or(0);
        Ok((0..seconds)
            .map(|second| {
                together(
                    heard
                        .iter()
                        .filter_map(|(gain, figures)| Some((*gain, *figures.short_term_lufs.get(second)?))),
                )
            })
            .collect())
    }

    /// How loud the reference is over `span`.
    fn reference_lufs(&self, project: &ProjectState, track: Option<track::TrackId>, span: Span) -> Result<f64, Refused> {
        let heard = self.hear_reference(project, track, span)?;
        Ok(together(
            heard.iter().map(|(gain, figures)| (*gain, figures.loudness.integrated_lufs)),
        ))
    }

    /// The reference over `span`, as it's heard with no level of the
    /// comparison's on it: each of its tracks that plays something, before
    /// its effects (a muted track is heard there too), and its faders' gain.
    fn hear_reference(
        &self,
        project: &ProjectState,
        track: Option<track::TrackId>,
        span: Span,
    ) -> Result<Vec<(f64, render::Figures)>, Refused> {
        let mut tracks = reference_compare::tracks(project, track);
        if tracks.is_empty() {
            return Err(Refused::NoReference);
        }
        tracks.retain(|id| project.items.all().iter().any(|item| item.track == *id));
        if tracks.is_empty() {
            return Err(Refused::Silent {
                what: "the reference".into(),
            });
        }
        let points = tracks.into_iter().map(|track| render::Point { track, at: Tap::PreFx }).collect();
        let listen = render::Listen {
            points,
            span,
            solo: Default::default(),
            fresh: false,
            exact: false,
            bands: Default::default(),
        };
        let heard = self
            .listening
            .listen(listen)
            .map_err(|why| Refused::NotMeasured { why: why.to_string() })?;
        Ok(heard
            .points
            .into_iter()
            .map(|point| (reference_compare::faders(project, point.point.track), point.figures))
            .collect())
    }

    /// How loud the mix is over `span`, rendered.
    fn mix_lufs(&self, span: Span) -> Result<f64, Refused> {
        let not = |why: String| Refused::NotMeasured { why };
        let measure = render::MeasureMix {
            tracks: Default::default(),
            span,
            master: true,
            post_fader: true,
            bands: Default::default(),
            bypass_signal: false,
            exact: false,
            full: false,
        };
        let measured = self.listening.measure_mix(measure).map_err(|why| not(why.to_string()))?;
        measured
            .rows
            .iter()
            .find(|row| row.track.is_none())
            .map(|row| row.figures.loudness.integrated_lufs)
            .ok_or_else(|| not("the master wasn't measured".into()))
    }
}

/// Sounds at once, each a gain and its LUFS, as one loudness: their powers
/// summed.
fn together(heard: impl Iterator<Item = (f64, f64)>) -> f64 {
    10.0 * heard
        .map(|(gain, lufs)| 10_f64.powf(lufs / 10.0) * gain * gain)
        .sum::<f64>()
        .log10()
}
