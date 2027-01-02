//! `listen_hits`: a drum's hits at its sum and at each mic, and the same
//! hits before and after a change.

use std::time::Instant;

use render::{Answered, GroupChanged, Hears, HitGroup, HitsChanged, HitsHeard, ListenError, ListenHits, Point, SILENCE, Tap};

use crate::{RenderEngine, averages_power, db, hits, hits_span, how, ring};

/// What the first read found and a second keeps, so both are of the same
/// things: the drum's note, and which hits are the soft and the loud ones.
pub(crate) struct Held {
    note: Option<f64>,
    groups: Option<(Vec<usize>, Vec<usize>)>,
}

/// One point of the mix at the hits: a window each to average, and each
/// one's own tail.
struct Cut {
    windows: hits::Windows,
    tails: Vec<Option<ring::Tail>>,
}

impl RenderEngine {
    /// `request` (its hits given as times, its change left alone) read,
    /// with what `held` says kept.
    pub(crate) fn hits_heard(&self, request: &ListenHits, held: Option<&Held>) -> Result<(HitsHeard, Held), ListenError> {
        let started = Instant::now();
        let mut at = request.hits.clone();
        at.sort_by(f64::total_cmp);
        let (pre, post, reach) = (hits::pre_s(request), hits::post_s(&at, request.window_ms), request.reach_s());
        let mics = self.mics(request.sum, &request.mics)?;
        let span = hits_span(&at, pre.max(ring::SETTLE_S), post.max(reach));
        let rate = self.mix.rate();
        let cut = |point: Point| -> Result<Cut, ListenError> {
            let (stereo, _) = self.heard(&Hears::Point { point }, span, false)?;
            Ok(Cut {
                windows: hits::windows(&stereo, rate, span.from, &at, pre, post),
                tails: ring::tails(&stereo, rate, span.from, &at, &request.others, reach),
            })
        };
        let sum = cut(Point {
            track: request.sum,
            at: Tap::PreFx,
        })?;
        let heard: Vec<Cut> = mics
            .iter()
            .map(|mic| {
                cut(Point {
                    track: *mic,
                    at: request.at.clone(),
                })
            })
            .collect::<Result<_, _>>()?;
        let averages: Vec<Vec<f64>> = heard.iter().map(|mic| mic.windows.average()).collect();
        let reference = request.reference.and_then(|r| mics.iter().position(|m| *m == r)).unwrap_or(0);
        let figures = hits::mic_figures(&averages, reference, rate, sum.windows.pre);
        let sum_power = averages_power(&[sum.windows.average()]);
        let mics_power: f64 = averages.iter().map(|a| averages_power(std::slice::from_ref(a))).sum();
        let ms = |samples: i32| f64::from(samples) * 1000.0 / f64::from(rate);

        let note = held.map_or_else(|| ring::note(&sum.tails, rate), |held| held.note);
        let ranges = ring::ranges(note, rate);
        let peaks: Vec<f64> = sum.windows.hits.iter().map(|hit| peak_db(hit)).collect();
        let groups = held.map_or_else(|| ring::soft_and_loud(&peaks), |held| held.groups.clone());
        let group = |of: &[usize]| HitGroup {
            hits: of.iter().map(|n| at[*n]).collect(),
            peak_db: of.iter().map(|n| peaks[*n]).sum::<f64>() / of.len().max(1) as f64,
            hit: hits::averaged(&sum.windows.only(of)),
            fades: ring::fades(of.iter().filter_map(|n| sum.tails[*n].as_ref()), rate, &ranges),
        };
        let (soft, loud) = groups
            .as_ref()
            .map_or((None, None), |(soft, loud)| (Some(group(soft)), Some(group(loud))));
        let answer = HitsHeard {
            bands_hz: render::Bands::Octave.centres(),
            followed: sum.tails.iter().flatten().count() as u32,
            hits: at.clone(),
            note_hz: note,
            sum: hits::averaged(&sum.windows),
            fades: ring::fades(sum.tails.iter().flatten(), rate, &ranges),
            soft,
            loud,
            coherence: (db(sum_power), db(mics_power), db(sum_power) - db(mics_power)),
            mics: mics
                .iter()
                .zip(&heard)
                .zip(figures)
                .map(
                    |((track, mic), (lag, clear, inverted, correlation, against_rest, without_db, share))| render::MicHit {
                        track: *track,
                        hit: hits::averaged(&mic.windows),
                        fades: ring::fades(mic.tails.iter().flatten(), rate, &ranges),
                        offset_samples: lag,
                        offset_ms: ms(lag),
                        offset_clear: clear,
                        inverted,
                        correlation,
                        against_rest,
                        without_db,
                        share,
                    },
                )
                .collect(),
            rendered: how(Answered::Rendered, mics.len() as u32 + 1, 0, span.seconds(), started),
            change: None,
        };
        Ok((answer, Held { note, groups }))
    }
}

fn peak_db(hit: &[f64]) -> f64 {
    db(hit.iter().fold(0.0_f64, |most, s| most.max(s * s))).max(SILENCE)
}

/// The same hits in two mixes, `after` being `before` with a change made:
/// the answer is the first's, with what the change did in `change`. The
/// drum's note and its soft and loud hits are the first's in both.
///
/// # Errors
///
/// The request is refused, or either mix can't be rendered.
pub fn before_and_after(before: &RenderEngine, after: &RenderEngine, request: &ListenHits) -> Result<HitsHeard, ListenError> {
    request.check()?;
    let (mut was, held) = before.hits_heard(request, None)?;
    let (is, _) = after.hits_heard(request, Some(&held))?;
    let level_db = is.sum.rms_db - was.sum.rms_db;
    let bands = |is: &render::Spectrum, was: &render::Spectrum| -> Vec<f64> {
        is.bands_db.iter().zip(&was.bands_db).map(|(is, was)| is - was - level_db).collect()
    };
    let group = |is: &Option<HitGroup>, was: &Option<HitGroup>| {
        let (is, was) = (is.as_ref()?, was.as_ref()?);
        let level_db = is.hit.rms_db - was.hit.rms_db;
        Some(GroupChanged {
            level_db,
            fades: ring::changed(&was.fades, &is.fades, level_db),
        })
    };
    was.change = Some(HitsChanged {
        level_db,
        peak_db: is.sum.peak_db - was.sum.peak_db - level_db,
        attack_ms: is.sum.attack_ms - was.sum.attack_ms,
        head_db: bands(&is.sum.head, &was.sum.head),
        tail_db: bands(&is.sum.tail, &was.sum.tail),
        fades: ring::changed(&was.fades, &is.fades, level_db),
        soft: group(&is.soft, &was.soft),
        loud: group(&is.loud, &was.loud),
        after: Box::new(is),
    });
    Ok(was)
}
