//! What in the mix is silent, doubled, left over or wrongly routed
//! (`mix_check.check_mix`): `mix-checking`'s rules over the song as it is,
//! and over a stretch of it listened to. Nothing in the song is changed.

#[allow(unused_imports)]
use crate::*;

use mix_check::MixCheckQuery;
use mix_checking::Report;
use render::{ListenError, Listening as _};

/// The longest stretch listened to, seconds.
const LONGEST: f64 = 120.0;

impl Engine {
    /// [`run`](Self::run)'s check of the mix.
    pub(crate) fn run_mix_check(&self, asked: &MixCheckQuery) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let report = self.check_mix(asked).map_err(actions::Refusal::MixCheck)?;
        Ok(Some(serde_json::to_value(report).expect("our own values serialize")))
    }

    fn check_mix(&self, asked: &MixCheckQuery) -> Result<Report, ListenError> {
        let MixCheckQuery::CheckMix { tracks, listen, intended } = asked;
        let project = self.project.state();
        if let Some(track) = tracks.iter().find(|track| project.tracks.get(**track).is_none()) {
            return Err(ListenError::NoSuchTrack { track: *track });
        }
        let built_ins = self.built_ins();
        let mut found = mix_checking::check(&project, &|block| effects::settings_of(block, &built_ins));
        if let Some(span) = listen {
            span.check()?;
            if span.to - span.from > LONGEST {
                return Err(ListenError::Failed {
                    why: format!("a mix check listens to {LONGEST:.0} s at most: choose a part where everything plays"),
                });
            }
            let points = mix_checking::points(&project, tracks);
            if !points.is_empty() {
                let heard = self.listening.listen(render::Listen {
                    points,
                    span: *span,
                    solo: std::collections::BTreeSet::default(),
                    fresh: false,
                    exact: false,
                    bands: render::Bands::default(),
                })?;
                found.extend(mix_checking::heard(&project, &heard));
            }
        }
        Ok(Report::of(&project, found, tracks, *intended, listen.is_some()))
    }
}
