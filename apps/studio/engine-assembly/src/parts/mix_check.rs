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
        let report = crate::parts::render::beside_the_sound(|| self.check_mix(asked)).map_err(actions::Refusal::MixCheck)?;
        Ok(Some(serde_json::to_value(report).expect("our own values serialize")))
    }

    fn check_mix(&self, asked: &MixCheckQuery) -> Result<Report, ListenError> {
        let MixCheckQuery::CheckMix { tracks, listen, intended } = asked;
        let project = self.project.state();
        if let Some(track) = tracks.iter().find(|track| project.tracks.get(**track).is_none()) {
            return Err(ListenError::NoSuchTrack { track: *track });
        }
        let built_ins = self.built_ins();
        let kits = kits(&project);
        let mut found = mix_checking::check(&project, &|block| effects::settings_of(block, &built_ins), &kits);
        if let Some(span) = listen {
            span.check()?;
            if span.to - span.from > LONGEST {
                return Err(ListenError::Failed {
                    why: format!("a mix check listens to {LONGEST:.0} s at most: choose a part where everything plays"),
                });
            }
            let points = mix_checking::points(&project, tracks);
            if !points.is_empty() {
                // One pass for them all; a mix that can't be heard so has
                // each rendered alone.
                let levels = match self.levels_together(points.clone(), *span)? {
                    Some(levels) => levels,
                    None => self.each_level(points, *span)?,
                };
                found.extend(mix_checking::heard(&project, *span, &levels));
            }
        }
        Ok(Report {
            notes: mix_checking::notes(&project, &kits),
            ..Report::of(&project, found, tracks, *intended, listen.is_some())
        })
    }

    /// How loud each of `points` is over `span`, in one pass: a job the app
    /// shows and can stop. Nothing when this mix can't be heard so.
    pub(crate) fn levels_together(
        &self,
        points: Vec<render::Point>,
        span: render::Span,
    ) -> Result<Option<mix_checking::Levels>, ListenError> {
        let mut work = render_engine::Work::start(Some(&self.jobs), "Listening for the mix check".into());
        work.total(mix_checking::frames(&*self.mixdown, span));
        mix_checking::levels(&*self.mixdown, points, span, &mut |frames| work.advance(frames))
    }

    /// The same, each point rendered alone.
    pub(crate) fn each_level(&self, points: Vec<render::Point>, span: render::Span) -> Result<mix_checking::Levels, ListenError> {
        let heard = self.listening.listen(render::Listen {
            points,
            span,
            solo: std::collections::BTreeSet::default(),
            fresh: false,
            exact: false,
            bands: render::Bands::default(),
        })?;
        Ok(heard.points.into_iter().map(|one| (one.point, one.figures.rms_dbfs)).collect())
    }
}

/// The drums every sampler with a `.signalpreset` plays, and the kits they
/// came from, read from their files.
fn kits(project: &project::ProjectState) -> mix_checking::Kits {
    let mut files = sampler_bank::levels::Kits::default();
    let chains = project.effects.chains().iter().flat_map(|owned| &owned.chain.lanes);
    let samplers = chains
        .flat_map(|layer| &layer.blocks)
        .filter(|block| block.kind.processor().id == "sampler");
    samplers
        .filter_map(|block| {
            let preset = std::path::Path::new(block.state.as_deref()?);
            let is_kit = preset.is_absolute() && preset.extension().is_some_and(|kind| kind == "signalpreset");
            is_kit.then(|| (block.id.clone(), drums(preset, &mut files)))
        })
        .collect()
}

fn drums(preset: &std::path::Path, files: &mut sampler_bank::levels::Kits) -> Vec<mix_checking::Drum> {
    use sampler_bank::levels::{Unknown, sound_name};
    let Some(read) = files.read(preset) else {
        let name = preset.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let kit = Err("its preset can't be read on this computer".to_owned());
        return vec![mix_checking::Drum {
            name,
            mics: Vec::new(),
            kit,
        }];
    };
    let routes = &read.spec.note_routing;
    let is_played = |id: &String| routes.is_empty() || routes.iter().any(|route| route.targets.contains(id));
    let mut drums = Vec::new();
    for engine in read.spec.engines.iter().filter(|engine| !engine.mute && is_played(&engine.id)) {
        // One mic has nothing to be balanced against.
        if read.mics(&engine.id).len() < 2 {
            continue;
        }
        let kit = files
            .origin(preset, engine)
            .map(|origin| (origin.kit, origin.mics))
            .map_err(|why| match why {
                Unknown::NoKit => "no kit with levels of its own beside them has them".to_owned(),
                Unknown::Several(count) => format!("{count} kits have it, at different levels"),
            });
        let mics = read.paths(&engine.id).into_iter().map(|wire| mix_checking::Mic {
            port: wire.port,
            output: wire.output,
            plays: wire.gain,
        });
        drums.push(mix_checking::Drum {
            name: sound_name(engine),
            mics: mics.collect(),
            kit,
        });
    }
    drums
}
