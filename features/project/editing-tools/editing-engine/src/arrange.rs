//! Editing items by hand, the edits that listen first: levels, notes,
//! silence, breaths, and a part tightened to the drums or a lead. What is
//! found comes from `vocal-cleanup-dsp` and `part-tightening-dsp`; what it
//! comes to is item actions through [`Edited`], as every other item edit.
//!
//! Items that are edited together (a guitar's amp and its DI) are heard by
//! the ones named, and cut alike. A kit is heard on every mic: what is
//! silence on one is a stroke on another.

pub(crate) mod analysis;
mod conform;
pub(crate) mod prepare;
use std::collections::BTreeMap;

use editing::{DetectSettings, EditGroupId, Song};
use hits_dsp::kit::{Piece, detect_kit};
use item::{Fade, FadeEnd, FadeShape, Item, ItemAction, ItemId, StretchMarker};
use item_editing::{
    Against, ArrangeError, ArrangeQuery, ArrangeRequest, Edited, Groups, Measure, Method, On, Outcome, Spot, Tight, Treat, from_db,
    gain_of, plan, plays, reached,
};
use media::MediaStoreRef;
use part_tightening_dsp as tightening;
use project::ProjectState;
use time::{Beats, Seconds};
use track::TrackId;
use vocal_cleanup_dsp::{self as cleanup, Found, Kind};

use crate::EditingEngine;
use crate::audio::{Heard, hear};
use crate::detect::kit_settings;

/// How far before an attack it's cut.
const BEFORE_ATTACK: f64 = 0.002;
/// The crossfade at each end of a sound turned down.
const TURNED: f64 = 0.010;
const CLICK_TURNED: f64 = 0.002;
/// How much is heard at a time looking for the next attack.
const LOOK: f64 = 6.0;

/// Two mics' attacks this close are one stroke: a room hears it later than
/// the close mic does.
const ONE_STROKE: f64 = 0.030;

/// Items cut alike: the ones that are heard, and all of them.
struct Together {
    /// Never none; one that was named first.
    heard: Vec<Item>,
    items: Vec<Item>,
    /// Whether they're the mics of a kit.
    kit: bool,
}

impl Together {
    fn first(&self) -> &Item {
        &self.heard[0]
    }

    /// What is on the first's track, in time order: a pass and the next one,
    /// when another mic ran through both.
    fn own(&self) -> Vec<&Item> {
        let mut own: Vec<&Item> = self.heard.iter().filter(|item| item.track == self.first().track).collect();
        own.sort_by(|a, b| a.position.total_cmp(&b.position));
        own
    }
}

/// `items` by what's edited together: one item group over the same stretch,
/// or one moment of a kit, on the mics that start later or ring on too.
fn together(project: &ProjectState, on: &On, mut items: Vec<Item>) -> Vec<Together> {
    items.sort_by(|a, b| a.position.total_cmp(&b.position));
    let (mut done, mut open): (Vec<Vec<Item>>, Vec<Vec<Item>>) = Default::default();
    for item in items {
        let (going, over): (Vec<_>, Vec<_>) = open.into_iter().partition(|set| set.iter().any(|one| one.end() > item.position));
        done.extend(over);
        let (same, others): (Vec<_>, Vec<_>) = going
            .into_iter()
            .partition(|set| set.iter().any(|one| cut_alike(project, one, &item)));
        open = others;
        open.push(same.into_iter().flatten().chain([item]).collect());
    }
    done.extend(open);
    done.sort_by(|a, b| a[0].position.total_cmp(&b[0].position));
    let named = |item: &Item| on.items.contains(&item.id) || on.tracks.contains(&item.track);
    done.into_iter()
        .map(|items| {
            let kit = items.iter().any(|item| project.editing.group_of(item.track).is_some());
            let mut heard: Vec<Item> = items.iter().filter(|item| kit || named(item)).cloned().collect();
            heard.sort_by_key(|item| !named(item));
            if heard.is_empty() {
                heard.push(items[0].clone());
            }
            Together { heard, items, kit }
        })
        .collect()
}

/// The set each of `sets` is the ring of, cut from it by a quantize: the
/// kit's before it, when that ends where it starts and no hit plays in it.
fn rings_on(project: &ProjectState, sets: &[Together]) -> Vec<Option<usize>> {
    let song = Song {
        editing: project.editing.clone(),
        items: project.items.clone(),
        ..Song::default()
    };
    let hits: BTreeMap<EditGroupId, Vec<f64>> = project
        .editing
        .groups()
        .iter()
        .map(|kit| {
            let playing = song.playing(kit);
            (kit.id, kit.events.iter().flat_map(|event| playing.heard(event)).collect())
        })
        .collect();
    // The kit's last set, and whether it has a hit.
    let mut before: BTreeMap<EditGroupId, (usize, bool)> = BTreeMap::new();
    let ring = |(n, set): (usize, &Together)| {
        let kit = set.items.iter().find_map(|item| project.editing.group_of(item.track))?.id;
        let (from, to) = (set.first().position, set.first().end());
        let is_in = |at: &f64| (from - BEFORE_ATTACK..to - BEFORE_ATTACK).contains(at);
        let is_hit = hits.get(&kit).is_some_and(|hits| hits.iter().any(is_in));
        let hit = before
            .get(&kit)
            .filter(|(_, was_hit)| *was_hit && !is_hit)
            .map(|(before, _)| *before);
        let hit = hit.filter(|before| sets[*before].first().end() > from - ONE_STROKE);
        before.insert(kit, (n, is_hit));
        hit
    };
    sets.iter().enumerate().map(ring).collect()
}

/// Whether two items are cut at the same places.
fn cut_alike(project: &ProjectState, one: &Item, other: &Item) -> bool {
    let ms = |t: f64| (t * 1_000.0).round() as i64;
    let same_stretch = (ms(one.position), ms(one.end())) == (ms(other.position), ms(other.end()));
    if (one.group.is_some() && one.group == other.group && same_stretch) || item_editing::media_pair(project, one, other) {
        return true;
    }
    let kit = |item: &Item| project.editing.group_of(item.track).map(|kit| kit.id);
    if one.track == other.track || kit(one).is_none() || kit(one) != kit(other) {
        return false;
    }
    let shared = one.end().min(other.end()) - one.position.max(other.position);
    same_stretch || (shared > one.length.min(other.length) / 2.0 && plays(project, one) && plays(project, other))
}

fn is_audio(item: &Item) -> bool {
    editing::service::source_of(item).is_some()
}

/// An item as recorded: at unity, its fades and mute aside.
fn as_recorded(item: &Item) -> Item {
    let mut item = Item {
        fade_in: Fade::NONE,
        fade_out: Fade::NONE,
        muted: false,
        ..item.clone()
    };
    item.data.insert("gain".into(), item::KindValue::Number(1.0));
    item
}

fn listen(media: &MediaStoreRef, items: &[Item], span: (f64, f64)) -> Result<Heard, ArrangeError> {
    hear(media, items, span).map_err(|why| ArrangeError::Media { why: why.to_string() })
}

// Interpolate between opposite signs. A run of silence is not a run of crossings.
fn crossing(heard: &Heard, at: f64, back: bool) -> Option<f64> {
    let mut hits = heard.samples.windows(2).enumerate().filter_map(|(i, pair)| {
        let (a, b) = (f64::from(pair[0]), f64::from(pair[1]));
        if a == 0.0 || a * b > 0.0 {
            return None;
        }
        let time = heard.from + (i as f64 + a / (a - b)) / heard.rate;
        (if back {
            time < at - 0.5 / heard.rate
        } else {
            time > at + 0.5 / heard.rate
        })
        .then_some(time)
    });
    if back { hits.next_back() } else { hits.next() }
}

#[test]
fn zero_crossings_pass_the_current_one_in_both_directions() {
    let heard = Heard {
        rate: 10.,
        from: 1.,
        samples: vec![1., -1., 1., -1., 0., 0.],
    };
    assert_eq!(crossing(&heard, 1.15, true), Some(1.05));
    assert_eq!(crossing(&heard, 1.15, false), Some(1.25));
    assert_eq!(crossing(&heard, 1.4, false), None);
}

// Measure each side independently. Summing before weighting loses out-of-phase stereo.
fn loudness(media: &MediaStoreRef, item: &Item) -> Result<f64, ArrangeError> {
    let db = metered(media, item)?.integrated();
    Ok(if db.is_finite() && db >= -70.0 { from_db(db) } else { 0.0 })
}

/// Its loudness and true peak, on every channel it plays.
fn levels(media: &MediaStoreRef, item: &Item) -> Result<item_editing::Levels, ArrangeError> {
    let heard = Item {
        muted: false,
        ..item.clone()
    };
    let meter = metered(media, &heard)?;
    let source = audio_item::AudioItem::from_data(&item.data)
        .ok_or_else(|| nothing("no audio to measure"))?
        .source;
    use media::MediaStore as _;
    let file = media.read(source).map_err(|why| ArrangeError::Media { why: why.to_string() })?;
    let said = |db: f64, least: f64| (db.is_finite() && db >= least).then_some(db);
    Ok(item_editing::Levels {
        true_peak_db: said(meter.true_peak_dbtp(), -150.0),
        lufs: said(meter.integrated(), -70.0),
        rate: file.rate(),
        channels: file.channels() as u32,
        seconds: file.frames() as f64 / f64::from(file.rate().max(1)),
    })
}

fn metered(media: &MediaStoreRef, item: &Item) -> Result<dsp_core::audio::loudness::LoudnessMeter, ArrangeError> {
    use audio_item::{AudioItem, ChannelMode};
    let mut audio = AudioItem::from_data(&item.data).ok_or_else(|| nothing("no audio to measure"))?;
    let normal = audio.channels == ChannelMode::Normal;
    let mut side = |mode| {
        let mut copy = item.clone();
        audio.channels = mode;
        copy.data = audio.write_into(&copy.data);
        whole(media, &copy)
    };
    let (left, right) = if normal {
        (side(ChannelMode::Left)?, Some(side(ChannelMode::Right)?))
    } else {
        (whole(media, item)?, None)
    };
    let mut meter = dsp_core::audio::loudness::LoudnessMeter::new();
    meter.update(left.rate);
    meter.process_f32(&left.samples, &right.as_ref().unwrap_or(&left).samples);
    Ok(meter)
}

fn whole(media: &MediaStoreRef, item: &Item) -> Result<Heard, ArrangeError> {
    listen(media, &[as_recorded(item)], (item.position, item.end()))
}

fn spot(track: TrackId, what: &str, (start, end): (f64, f64), sure: f64) -> Spot {
    Spot {
        track,
        what: what.into(),
        start,
        end,
        to: None,
        sure,
        db: None,
    }
}

fn nothing(why: &str) -> ArrangeError {
    ArrangeError::NothingToDo { why: why.into() }
}

impl EditingEngine {
    /// What `request` comes to against `project`: any edit of items, the
    /// ones that listen included.
    ///
    /// # Errors
    /// As [`plan`]; a recording that couldn't be read.
    #[tracing::instrument(skip_all, name = "edit.arrange", fields(changed = tracing::field::Empty, spots = tracing::field::Empty))]
    pub fn arrange(&self, project: &ProjectState, request: &ArrangeRequest) -> Result<Outcome, ArrangeError> {
        if !request.listens() {
            return plan(project, request);
        }
        let on = match request {
            ArrangeRequest::GlueItems { on } => return self.glue(project, on),
            ArrangeRequest::PrintEffects { on } => return crate::printed_notes::print_effects(project, on),
            ArrangeRequest::ConformToTempo { on, near, strength } => {
                let mut work = crate::Work::start(self.jobs.as_ref(), "Finding the beats".into(), 0);
                let mut edited = Edited::new(project);
                self.conform(project, &mut edited, on, *near, *strength)?;
                work.step().map_err(|_| ArrangeError::Stopped)?;
                return Ok(edited.outcome());
            }
            ArrangeRequest::NormalizeItems { on, .. }
            | ArrangeRequest::SplitAtAttacks { on, .. }
            | ArrangeRequest::StripSilence { on, .. }
            | ArrangeRequest::CleanUp { on, .. }
            | ArrangeRequest::Tighten { on, .. } => on,
            _ => return plan(project, request),
        };
        let items: Vec<Item> = reached(project, on)?.into_iter().filter(is_audio).collect();
        let sets = together(project, on, items);
        let mut request_engine = self.clone();
        // Register before looking up the first clip. This yields the idle
        // reader to the selection and covers uncached long takes too.
        let mut work = crate::Work::start(self.jobs.as_ref(), "Analysing audio".into(), 0);
        request_engine.prepare_missing(&project.tempo, &sets, &mut work)?;
        let mut edited = Edited::new(project);
        let to = &mut edited;
        match request {
            ArrangeRequest::NormalizeItems { db, by, together, .. } => request_engine.normalize(to, project, &sets, *db, *by, *together)?,
            ArrangeRequest::SplitAtAttacks { sensitivity, .. } => request_engine.split_at_attacks(to, on, &sets, *sensitivity)?,
            ArrangeRequest::StripSilence {
                threshold_db,
                least_silence,
                before,
                after,
                fade,
                ..
            } => {
                let settings = cleanup::Settings {
                    threshold_db: *threshold_db,
                    least_silence: *least_silence,
                    before: *before,
                    after: *after,
                    ..cleanup::Settings::default()
                };
                request_engine.strip(to, on, &sets, &settings, *fade)?;
            }
            ArrangeRequest::CleanUp {
                breaths,
                clicks,
                noise,
                sensitivity,
                leave,
                ..
            } => {
                let settings = cleanup::Settings {
                    breath_sensitivity: *sensitivity,
                    click_sensitivity: *sensitivity,
                    ..cleanup::Settings::default()
                };
                request_engine.clean_up(to, on, &sets, &settings, (*breaths, *clicks, *noise), leave)?;
            }
            ArrangeRequest::Tighten {
                to: against,
                method,
                strength,
                window,
                sensitivity,
                leave,
                ..
            } => {
                let settings = tightening::Settings {
                    strength: strength.clamp(0.0, 1.0),
                    window: window.unwrap_or_else(|| against.window()).max(0.0),
                    // What's cut is played, what's stretched is sung.
                    material: match method {
                        Method::Slice => tightening::Material::HarmonicInstrument,
                        Method::Stretch => tightening::Material::DoubleTrack,
                    },
                    ..tightening::Settings::default()
                };
                request_engine.tighten(project, to, on, &sets, against, *method, &settings, (*sensitivity, leave))?;
            }
            _ => {}
        }
        let outcome = edited.outcome();
        // Never publish a partial plan, even if the last clip was analysed
        // by the long-take fallback rather than a preparation worker.
        work.step().map_err(|_| ArrangeError::Stopped)?;
        let span = tracing::Span::current();
        span.record("changed", outcome.report.changed);
        span.record("spots", outcome.report.spots.len());
        Ok(outcome)
    }

    /// What `query` reads.
    ///
    /// # Errors
    /// As [`EditingEngine::arrange`].
    pub fn arrange_read(&self, project: &ProjectState, query: &ArrangeQuery) -> Result<serde_json::Value, ArrangeError> {
        match query {
            ArrangeQuery::PreviewEdit { request } => {
                let report = self.arrange(project, request)?.report;
                Ok(serde_json::to_value(report).expect("our own values serialize"))
            }
            ArrangeQuery::ZeroCrossing { tracks, at, back } => {
                let mut nearest: Option<f64> = None;
                for track in tracks {
                    let items: Vec<_> = project
                        .items
                        .on(*track)
                        .filter(|i| is_audio(i) && plays(project, i) && i.position <= *at && i.end() >= *at)
                        .cloned()
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    let span = if *back {
                        ((at - 1.0).max(0.0), at + 0.001)
                    } else {
                        ((at - 0.001).max(0.0), at + 1.0)
                    };
                    let heard = listen(&self.media, &items, span)?;
                    if let Some(hit) = crossing(&heard, *at, *back)
                        && nearest.is_none_or(|old| (old - at).abs() > (hit - at).abs())
                    {
                        nearest = Some(hit)
                    }
                }
                Ok(serde_json::json!({"at":nearest}))
            }
            ArrangeQuery::ItemLevels { item } => {
                let item = project
                    .items
                    .get(*item)
                    .filter(|item| is_audio(item))
                    .ok_or_else(|| nothing("no audio item there"))?;
                Ok(serde_json::to_value(levels(&self.media, item)?).expect("our own values serialize"))
            }
            ArrangeQuery::NextAttack { tracks, at, back } => {
                Ok(serde_json::json!({ "at": self.next_attack(project, tracks, *at, *back)? }))
            }
        }
    }

    fn normalize(
        &self,
        to: &mut Edited,
        project: &ProjectState,
        sets: &[Together],
        target: f64,
        by: Measure,
        all: bool,
    ) -> Result<(), ArrangeError> {
        let mut levels = Vec::new();
        for set in sets {
            let mut level = 0.0_f64;
            for item in &set.heard {
                let recorded = if let Some(level) = self.measured(item).and_then(|data| data.level(by)) {
                    level
                } else {
                    match by {
                        Measure::Peak => whole(&self.media, item)?
                            .samples
                            .iter()
                            .fold(0.0_f64, |peak, s| peak.max(f64::from(s.abs()))),
                        Measure::Average => average(&whole(&self.media, item)?),
                        Measure::Lufs => loudness(&self.media, item)?,
                    }
                };
                level = level.max(recorded * gain_of(item));
            }
            levels.push(level);
        }
        let loudest = levels.iter().copied().fold(0.0, f64::max);
        if loudest <= 0.0 {
            return Err(nothing("nothing sounds there"));
        }
        let rings = rings_on(project, sets);
        for (n, set) in sets.iter().enumerate() {
            if let Some(hit) = rings[n].filter(|hit| levels[*hit] > 0.0) {
                levels[n] = levels[hit];
            }
            let level = if all { loudest } else { levels[n] };
            if level <= 0.0 {
                to.leave(set.first().id, "it's silent");
                continue;
            }
            // Those edited together keep their balance: all by what the
            // loudest heard needs, and with `all` by what the loudest of all does.
            let ratio = from_db(target) / level;
            for item in &set.items {
                if all {
                    to.turn(item.id, ratio)?;
                } else {
                    to.gain(item.id, gain_of(item) * ratio, None)?;
                }
            }
        }
        Ok(())
    }

    fn split_at_attacks(&self, to: &mut Edited, on: &On, sets: &[Together], sensitivity: f64) -> Result<(), ArrangeError> {
        let (from, until) = on.span();
        for set in sets {
            let mut at = Vec::new();
            for (track, attack, cut) in self.attacks(&set.heard, sensitivity)? {
                if (from..until).contains(&attack) {
                    to.report.spots.push(spot(track, "attack", (attack, attack), 1.0));
                    at.push(cut);
                }
            }
            item_editing::cut(to, &set.items, &at)?;
        }
        if to.actions.is_empty() {
            Err(nothing("no note or word starts inside them"))
        } else {
            Ok(())
        }
    }

    /// Where a stroke or a note starts on any of `items`, in order: the
    /// track that hears it first, when, and the quiet place before it.
    fn attacks(&self, items: &[Item], sensitivity: f64) -> Result<Vec<(TrackId, f64, f64)>, ArrangeError> {
        let mut found = Vec::new();
        if let Some(prepared) = self.played_measurements(items).filter(|_| sensitivity == 0.5) {
            for (item, data) in prepared {
                found.extend(
                    data.attacks()
                        .map(|[attack, cut, _]| (item.track, item.position + attack, item.position + cut)),
                );
            }
        } else {
            for (item, heard) in self.played(items)? {
                found.extend(cleanup::attacks(&heard.samples, heard.rate, sensitivity).into_iter().map(|attack| {
                    let before = (attack - BEFORE_ATTACK).max(0.0);
                    let cut = cleanup::zero_near(&heard.samples, heard.rate, before, BEFORE_ATTACK / 2.0);
                    (item.track, item.position + attack, item.position + cut)
                }));
            }
        }
        found.sort_by(|(_, a, _), (_, b, _)| a.total_cmp(b));
        let mut first: Vec<(TrackId, f64, f64)> = Vec::with_capacity(found.len());
        for (track, attack, cut) in found {
            let near = first.iter().rev().take_while(|(_, before, _)| attack - before < ONE_STROKE);
            if near.clone().all(|(by, ..)| *by == track) {
                first.push((track, attack, cut));
            }
        }
        Ok(first)
    }

    fn played_measurements<'a>(&self, items: &'a [Item]) -> Option<Vec<(&'a Item, std::sync::Arc<analysis::Analysis>)>> {
        let measured = items
            .iter()
            .map(|item| Some((item, self.measured(item)?)))
            .collect::<Option<Vec<_>>>()?;
        if items.len() < 2 {
            return Some(measured);
        }
        let parts = measured
            .iter()
            .map(|(_, data)| cleanup::playing_levels(&data.levels()))
            .collect::<Vec<_>>();
        Some(
            measured
                .into_iter()
                .zip(cleanup::played_from(&parts))
                .filter_map(|(part, played)| played.then_some(part))
                .collect(),
        )
    }

    /// `items` as recorded, without the mics nobody hit: their hiss is no
    /// stroke and no sound.
    fn played<'i>(&self, items: &'i [Item]) -> Result<Vec<(&'i Item, Heard)>, ArrangeError> {
        let heard = items.iter().map(|item| Ok((item, whole(&self.media, item)?)));
        let heard: Vec<(&Item, Heard)> = heard.collect::<Result<_, ArrangeError>>()?;
        let parts: Vec<(&[f32], f64)> = heard.iter().map(|(_, heard)| (&heard.samples[..], heard.rate)).collect();
        let played = cleanup::played(&parts);
        let both = heard.into_iter().zip(played);
        Ok(both
            .filter_map(|(heard, played)| (played || items.len() == 1).then_some(heard))
            .collect())
    }

    /// The stretches of the song in which each of `items` sounds, in order,
    /// with the track it's on.
    fn sounds(&self, items: &[Item], settings: &cleanup::Settings) -> Result<Vec<(TrackId, f64, f64)>, ArrangeError> {
        let mut all = Vec::new();
        if let Some(prepared) = self.played_measurements(items) {
            for (item, data) in prepared {
                all.extend(
                    data.sounding(settings)
                        .into_iter()
                        .map(|(a, b)| (item.track, item.position + a, item.position + b)),
                );
            }
        } else {
            for (item, heard) in self.played(items)? {
                let sounding = cleanup::sounding(&heard.samples, heard.rate, settings);
                let on = item.track;
                all.extend(sounding.into_iter().map(|(a, b)| (on, item.position + a, item.position + b)));
            }
        }
        all.sort_by(|(_, a, _), (_, b, _)| a.total_cmp(b));
        Ok(all)
    }

    fn strip(&self, to: &mut Edited, on: &On, sets: &[Together], settings: &cleanup::Settings, fade: f64) -> Result<(), ArrangeError> {
        let (from, until) = on.span();
        for set in sets {
            let start = set.items.iter().map(|item| item.position).fold(f64::INFINITY, f64::min);
            let end = set.items.iter().map(Item::end).fold(start, f64::max);
            // Between two mics' sounds there may be less than a silence is.
            let least = settings.least_silence - settings.before - settings.after - 1e-6;
            let mut quiet = Vec::new();
            let mut last = start;
            for (_, a, b) in self.sounds(&set.heard, settings)? {
                if last == start || a - last >= least {
                    quiet.push((last, a));
                }
                last = last.max(b);
            }
            quiet.push((last, end));
            let quiet: Vec<(f64, f64)> = quiet
                .into_iter()
                .map(|(a, b)| (a.max(from), b.min(until)))
                .filter(|(a, b)| b - a > 0.005)
                .collect();
            for span in &quiet {
                to.report.spots.push(spot(set.first().track, "silence", *span, 1.0));
            }
            take_out(to, &set.items, &quiet, fade)?;
        }
        if to.actions.is_empty() {
            Err(nothing("there's no silence that long in them"))
        } else {
            Ok(())
        }
    }

    fn clean_up(
        &self,
        to: &mut Edited,
        on: &On,
        sets: &[Together],
        settings: &cleanup::Settings,
        treat: (Treat, Treat, Treat),
        leave: &[f64],
    ) -> Result<(), ArrangeError> {
        let (from, until) = on.span();
        let (breaths, clicks, noise) = treat;
        // Asked to do nothing with any of them: they're only shown.
        let only_shown = [breaths, clicks, noise].iter().all(|treat| *treat == Treat::Keep);
        for set in sets {
            // A kit's mics: nothing is taken from under another's stroke.
            let mut elsewhere = if set.kit { self.sounds(&set.heard, settings)? } else { Vec::new() };
            elsewhere.retain(|(track, ..)| *track != set.first().track);
            let mut found = Vec::new();
            for item in set.own() {
                let here = if *settings == cleanup::Settings::default()
                    && let Some(data) = self.measured(item)
                {
                    data.between().collect()
                } else {
                    let heard = whole(&self.media, item)?;
                    cleanup::between_phrases(&heard.samples, heard.rate, settings)
                };
                found.extend(here.into_iter().map(|found| Found {
                    start: item.position + found.start,
                    end: item.position + found.end,
                    ..found
                }));
            }
            let mut cut = Vec::new();
            let mut lower = Vec::new();
            for Found {
                kind,
                start: a,
                end: b,
                peak_db,
                sure,
            } in found
            {
                let (what, treat, joins) = match kind {
                    Kind::Breath => ("breath", breaths, TURNED),
                    Kind::Click => ("click", clicks, CLICK_TURNED),
                    Kind::Noise => ("noise", noise, TURNED),
                    Kind::Silence => continue,
                };
                if a < from || b > until || (treat == Treat::Keep && !only_shown) || leave.iter().any(|at| (a..=b).contains(at)) {
                    continue;
                }
                if elsewhere.iter().any(|(_, from, until)| *from < b && *until > a) {
                    continue;
                }
                to.report.spots.push(Spot {
                    db: Some(peak_db),
                    ..spot(set.first().track, what, (a, b), sure)
                });
                match treat {
                    Treat::Keep => {}
                    Treat::Cut => cut.push((a, b)),
                    Treat::Lower(db) => lower.push((what, (a, b), db.abs(), joins)),
                }
            }
            let mut groups = Groups::new();
            for item in &set.items {
                turn_down(to, item, &lower, &mut groups)?;
            }
            // What was turned down cut the items up: the cuts are made in the pieces.
            if !cut.is_empty() {
                let ids = pieces_of(to, &set.items);
                take_out(to, &ids, &cut, 0.005)?;
            }
        }
        if to.report.spots.is_empty() {
            Err(nothing("no breath, click or noise was found between the phrases"))
        } else {
            Ok(())
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the request's own fields, handed on")]
    fn tighten(
        &self,
        project: &ProjectState,
        to: &mut Edited,
        on: &On,
        sets: &[Together],
        against: &Against,
        method: Method,
        settings: &tightening::Settings,
        (sensitivity, leave): (f64, &[f64]),
    ) -> Result<(), ArrangeError> {
        let (from, until) = on.span();
        let mut all = Vec::new();
        for set in sets {
            let item = set.first();
            if set.items.iter().any(|item| !item.stretch_markers.is_empty()) && method == Method::Stretch {
                to.leave(item.id, "it's stretched already");
                continue;
            }
            if set.items.iter().any(|item| item.reversed) && method == Method::Slice {
                to.leave(item.id, "it plays backwards: turn it round before slicing it");
                continue;
            }
            let own = set.own();
            for item in &own {
                let span = (item.position.max(from), item.end().min(until));
                if span.1 - span.0 < 0.1 {
                    continue;
                }
                let prepared = if span == (item.position, item.end()) && sensitivity == 0.5 && !matches!(against, Against::Lead(_)) {
                    self.measured(item)
                } else {
                    None
                };
                let read = || listen(&self.media, &[as_recorded(item)], span);
                let mut part = None;
                let notes = if let Some(data) = &prepared {
                    data.notes(span.0)
                } else {
                    let audio = read()?;
                    let notes = notes_of(&audio, sensitivity)
                        .into_iter()
                        .map(|note| tightening::Note {
                            at: span.0 + note.at,
                            ..note
                        })
                        .collect();
                    part = Some(audio);
                    notes
                };
                if notes.is_empty() {
                    continue;
                }
                let moves = self.moves(project, against, part.as_ref(), &notes, span, settings, sensitivity)?;
                let moves: Vec<tightening::Move> = moves
                    .into_iter()
                    .map(|m| {
                        if leave.iter().any(|at| (at - m.from).abs() < 0.005) {
                            tightening::Move { to: m.from, ..m }
                        } else {
                            m
                        }
                    })
                    .collect();
                for m in moves.iter().filter(|m| (m.to - m.from).abs() > 1e-6) {
                    to.report.spots.push(Spot {
                        to: Some(m.to),
                        ..spot(item.track, "note", (m.from, m.from), m.sure)
                    });
                }
                let mut groups = Groups::new();
                // What the pass before this one left of a mic that ran on.
                let mut mics = set.items.clone();
                if own.len() > 1 {
                    let mostly = |mic: &Item| {
                        let shared = mic.end().min(span.1) - mic.position.max(span.0);
                        shared > mic.length.min(span.1 - span.0) / 2.0
                    };
                    mics = pieces_of(to, &set.items);
                    mics.retain(mostly);
                }
                match method {
                    Method::Slice => {
                        // A different grid, strength or excluded note can ask for
                        // a different cut. Never approximate an unmeasured gap.
                        let missing = std::cell::Cell::new(false);
                        let mut slices = tightening::pieces(
                            &moves,
                            span,
                            &|a, b| {
                                if let Some(audio) = &part {
                                    return quietest(audio, a, b);
                                }
                                prepared.as_ref().and_then(|data| data.quiet(a, b)).unwrap_or_else(|| {
                                    missing.set(true);
                                    a
                                })
                            },
                            settings,
                        );
                        if missing.get() {
                            let audio = read()?;
                            slices = tightening::pieces(&moves, span, &|a, b| quietest(&audio, a, b), settings);
                        }
                        for mic in &mics {
                            sliced(to, mic, &slices, span, &mut groups)?;
                        }
                    }
                    Method::Stretch => {
                        let markers = tightening::markers(&moves, span, settings);
                        for mic in &mics {
                            stretched(to, mic, &markers, span, &mut groups)?;
                        }
                    }
                }
                all.extend(moves);
            }
        }
        if all.is_empty() {
            // Why the first was left says more than that nothing was heard.
            let why = to.report.left.first().map_or("no note was heard in them", |left| left.why.as_str());
            return Err(nothing(why));
        }
        let tight = tightening::tightness(&all);
        to.report.tightness = Some(Tight {
            notes: tight.notes as u32,
            moved: tight.moved as u32,
            before_ms: tight.before_ms,
            after_ms: tight.after_ms,
            worst_ms: tight.worst_ms,
            unsure: tight.unsure.len() as u32,
        });
        Ok(())
    }

    /// Where each note goes, in song time.
    #[expect(clippy::too_many_arguments, reason = "what's heard and how, handed on")]
    fn moves(
        &self,
        project: &ProjectState,
        against: &Against,
        part: Option<&Heard>,
        notes: &[tightening::Note],
        span: (f64, f64),
        settings: &tightening::Settings,
        sensitivity: f64,
    ) -> Result<Vec<tightening::Move>, ArrangeError> {
        // A little either side: what a note at the edge follows may be past it.
        let around = ((span.0 - settings.window).max(0.0), span.1 + settings.window);
        Ok(match against {
            Against::Hits(tracks) => {
                let hits = self.struck(project, tracks, around, sensitivity)?;
                if hits.is_empty() {
                    return Err(nothing("nothing is struck on the tracks to follow there"));
                }
                tightening::against_hits(notes, &hits, None, settings)
            }
            Against::Lead(track) => {
                let part = part.ok_or(ArrangeError::NothingThere)?;
                let lead = self.track_heard(project, *track, span)?;
                let lead = if lead.rate == part.rate {
                    lead.samples
                } else {
                    resampled(&lead, part.rate, part.samples.len())
                };
                let shift = |by: f64| move |note: &tightening::Note| tightening::Note { at: note.at + by, ..*note };
                let here: Vec<tightening::Note> = notes.iter().map(shift(-span.0)).collect();
                tightening::against_lead(&part.samples, &lead, part.rate, &here, settings)
                    .into_iter()
                    .map(|m| tightening::Move {
                        from: m.from + span.0,
                        to: m.to + span.0,
                        against: m.against.map(|at| at + span.0),
                        ..m
                    })
                    .collect()
            }
            Against::Grid(steps) => grid_moves(&project.tempo, *steps, around, notes, settings),
        })
    }

    /// What's struck on `tracks` over `span`, in order: each close mic's own
    /// strokes, found as the drum editor finds them, the others' in it not
    /// counted and no ghost notes.
    fn struck(
        &self,
        project: &ProjectState,
        tracks: &[TrackId],
        span: (f64, f64),
        sensitivity: f64,
    ) -> Result<Vec<tightening::Note>, ArrangeError> {
        let heard = tracks
            .iter()
            .map(|track| self.track_heard(project, *track, span))
            .collect::<Result<Vec<_>, _>>()?;
        let Some(rate) = heard.first().map(|first| first.rate) else {
            return Ok(Vec::new());
        };
        let length = ((span.1 - span.0) * rate) as usize;
        let mics: Vec<Vec<f32>> = heard.iter().map(|mic| resampled(mic, rate, length)).collect();
        let pieces: Vec<Piece<'_>> = mics
            .iter()
            .map(|mic| Piece {
                mic,
                trigger: None,
                settings: None,
            })
            .collect();
        let kit = tracks.iter().find_map(|track| project.editing.group_of(*track));
        let preset = kit.map(|kit| kit.preset.clone()).unwrap_or_default();
        let settings = kit_settings(
            &preset,
            &DetectSettings {
                sensitivity_db: (sensitivity - 0.5) * 20.0,
                ..DetectSettings::default()
            },
        );
        let found = detect_kit(&pieces, &[], rate, &settings);
        let mut hits: Vec<tightening::Note> = found
            .iter()
            .flat_map(|piece| {
                let loudest = piece.hits.iter().map(|hit| hit.peak).fold(f32::MIN_POSITIVE, f32::max);
                let struck = piece.hits.iter().filter(|hit| !hit.ghost);
                struck.map(move |hit| tightening::Note {
                    at: span.0 + hit.at as f64 / rate,
                    strength: f64::from(hit.peak / loudest),
                })
            })
            .collect();
        hits.sort_by(|a, b| a.at.total_cmp(&b.at));
        Ok(hits)
    }

    /// What plays on a track over a stretch, as recorded.
    fn track_heard(&self, project: &ProjectState, track: TrackId, span: (f64, f64)) -> Result<Heard, ArrangeError> {
        if project.tracks.get(track).is_none() {
            return Err(ArrangeError::NoSuchTrack { id: track });
        }
        let items: Vec<Item> = project
            .items
            .on(track)
            .filter(|item| is_audio(item) && item.position < span.1 && item.end() > span.0 && plays(project, item))
            .cloned()
            .collect();
        listen(&self.media, &items, span)
    }

    /// The nearest note, word or item edge after `at` (or before it).
    fn next_attack(&self, project: &ProjectState, tracks: &[TrackId], at: f64, back: bool) -> Result<Option<f64>, ArrangeError> {
        const PAST: f64 = 0.004;
        let nearest = |found: &mut Option<f64>, place: f64| {
            let ahead = if back { place < at - PAST } else { place > at + PAST };
            if ahead && found.is_none_or(|best| if back { place > best } else { place < best }) {
                *found = Some(place);
            }
        };
        let mut found = None;
        for track in tracks {
            let items: Vec<Item> = project
                .items
                .on(*track)
                .filter(|item| is_audio(item) && plays(project, item))
                .cloned()
                .collect();
            for item in &items {
                nearest(&mut found, item.position);
                nearest(&mut found, item.end());
            }
            // Heard a stretch at a time, up to the nearest edge or attack so far.
            let mut look = if back { (at - LOOK, at) } else { (at, at + LOOK) };
            while let Some(edge) = found {
                if if back { edge >= look.1 } else { edge <= look.0 } {
                    break;
                }
                let inside: Vec<Item> = items
                    .iter()
                    .filter(|item| item.position < look.1 && item.end() > look.0)
                    .cloned()
                    .collect();
                if !inside.is_empty() {
                    // Some before it, so an attack at its start is heard as one.
                    let heard = listen(&self.media, &inside, ((look.0 - 0.25).max(0.0), look.1 + 0.05))?;
                    let before = found;
                    for attack in cleanup::attacks(&heard.samples, heard.rate, 0.5) {
                        nearest(&mut found, heard.from + attack);
                    }
                    if found != before {
                        break;
                    }
                }
                look = if back { (look.0 - LOOK, look.0) } else { (look.1, look.1 + LOOK) };
            }
        }
        Ok(found)
    }
}

/// The average level of what sounds: of the 50 ms stretches within 30 dB of the loudest.
fn average(heard: &Heard) -> f64 {
    let frame = ((heard.rate * 0.05) as usize).max(1);
    let powers: Vec<f64> = heard
        .samples
        .chunks(frame)
        .map(|chunk| chunk.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / chunk.len() as f64)
        .collect();
    let loudest = powers.iter().copied().fold(0.0, f64::max);
    let sounding: Vec<f64> = powers.into_iter().filter(|power| *power > loudest * 0.001).collect();
    (sounding.iter().sum::<f64>() / sounding.len().max(1) as f64).sqrt()
}

/// The notes heard, in clip time, each as strong as its first 30 ms.
fn notes_of(heard: &Heard, sensitivity: f64) -> Vec<tightening::Note> {
    let window = (heard.rate * 0.03) as usize;
    let peak = |at: f64| {
        let start = (at * heard.rate) as usize;
        heard.samples[start.min(heard.samples.len())..(start + window).min(heard.samples.len())]
            .iter()
            .fold(0.0_f64, |peak, s| peak.max(f64::from(s.abs())))
    };
    let attacks: Vec<(f64, f64)> = cleanup::attacks(&heard.samples, heard.rate, sensitivity)
        .into_iter()
        .map(|at| (at, peak(at)))
        .collect();
    let loudest = attacks.iter().map(|(_, peak)| *peak).fold(f64::MIN_POSITIVE, f64::max);
    attacks
        .into_iter()
        .map(|(at, peak)| tightening::Note {
            at,
            strength: (peak / loudest).clamp(0.0, 1.0),
        })
        .collect()
}

/// The quietest moment from `a` to `b` in song time: a zero crossing there.
fn quietest(heard: &Heard, a: f64, b: f64) -> f64 {
    let frame = ((heard.rate * 0.002) as usize).max(1);
    let (first, last) = (heard.index(a).unwrap_or(0), heard.index(b).unwrap_or(heard.samples.len()));
    let power = |start: usize| {
        heard.samples[start..(start + frame).min(last)]
            .iter()
            .map(|s| f64::from(*s).powi(2))
            .sum::<f64>()
    };
    let Some(start) = (first..last.saturating_sub(frame))
        .step_by(frame)
        .min_by(|a, b| power(*a).total_cmp(&power(*b)))
    else {
        return a;
    };
    let at = cleanup::zero_near(&heard.samples, heard.rate, (start + frame / 2) as f64 / heard.rate, 0.001);
    (heard.from + at).clamp(a, b)
}

/// `heard` at another rate, `length` samples of it, in straight lines.
fn resampled(heard: &Heard, rate: f64, length: usize) -> Vec<f32> {
    let sample = |k: usize| heard.samples.get(k).copied().unwrap_or(0.0);
    (0..length)
        .map(|i| {
            let at = i as f64 / rate * heard.rate;
            let (k, frac) = (at as usize, at.fract() as f32);
            sample(k) + (sample(k + 1) - sample(k)) * frac
        })
        .collect()
}

/// The pieces `items` are in by now: themselves and what was cut from them.
fn pieces_of(to: &Edited, items: &[Item]) -> Vec<Item> {
    let within = |piece: &Item| {
        items.iter().any(|item| {
            item.track == piece.track
                && item.lane == piece.lane
                && piece.position >= item.position - TURNED
                && piece.end() <= item.end() + TURNED
        })
    };
    let mine = |piece: &&Item| items.iter().any(|item| item.id == piece.id) || to.report.made.contains(&piece.id);
    // Only overlapping items can belong to this cut. Testing membership
    // in every preceding cut first makes a cleanup cubic in the clip count.
    to.items.all().iter().filter(|piece| within(piece)).filter(mine).cloned().collect()
}

/// Each of `spans` (in order) taken out of `items`, the ends it leaves faded.
fn take_out(to: &mut Edited, items: &[Item], spans: &[(f64, f64)], fade: f64) -> Result<(), ArrangeError> {
    if spans.is_empty() {
        return Ok(());
    }
    let at: Vec<f64> = spans.iter().flat_map(|(a, b)| [*a, *b]).collect();
    item_editing::cut(to, items, &at)?;
    let inside = |time: f64| spans.iter().any(|(a, b)| (*a..*b).contains(&time));
    let edge = |time: f64| at.iter().any(|at| (at - time).abs() < 1e-6);
    for piece in pieces_of(to, items) {
        if inside(piece.position + piece.length / 2.0) {
            to.make(ItemAction::RemoveItem { id: piece.id })?;
            to.report.made.retain(|made| *made != piece.id);
            continue;
        }
        let short = Fade {
            seconds: fade.min(piece.length / 2.0),
            ..Fade::NONE
        };
        if edge(piece.position) {
            to.fade(piece.id, FadeEnd::In, short)?;
        }
        if edge(piece.end()) {
            to.fade(piece.id, FadeEnd::Out, short)?;
        }
    }
    Ok(())
}

/// Each of `found` (in order) in `item` turned down, crossfaded into what's
/// around it. The two sides are one recording, so a straight crossfade
/// keeps the level between them.
fn turn_down(to: &mut Edited, item: &Item, found: &[(&str, (f64, f64), f64, f64)], groups: &mut Groups) -> Result<(), ArrangeError> {
    let mut rest = item.id;
    for (n, (what, (a, b), db, join)) in found.iter().enumerate() {
        let before = to.item(rest);
        let sound = cut_off(to, rest, *a, (item.group, 2 * n), groups)?.unwrap_or(rest);
        let after = cut_off(to, sound, *b, (item.group, 2 * n + 1), groups)?;
        let gain = to.item(sound).map_or(1.0, |item| gain_of(&item));
        to.gain(sound, gain * from_db(-db), Some(what))?;
        let join = join.min((b - a) / 3.0);
        if sound != rest && before.is_some() {
            to.crossfade(rest, sound, *a, join, FadeShape::Linear)?;
        }
        let Some(after) = after else { break };
        to.crossfade(sound, after, *b, join, FadeShape::Linear)?;
        rest = after;
    }
    Ok(())
}

/// Cut `id` at `at`: what's after, grouped with what the same `cut` cuts off
/// the others that were in its group.
fn cut_off(
    to: &mut Edited,
    id: ItemId,
    at: f64,
    (group, cut): (Option<u32>, usize),
    groups: &mut Groups,
) -> Result<Option<ItemId>, ArrangeError> {
    let later = to.split(id, at)?;
    if let Some(later) = later {
        to.regroup(later, group, cut, groups)?;
    }
    Ok(later)
}

/// What of `item` is in `span`, as an item of its own: what's before and
/// after stays. The cuts at its ends are the first two of the item's group.
fn inside(to: &mut Edited, item: &Item, span: (f64, f64), groups: &mut Groups) -> Result<Option<Item>, ArrangeError> {
    let mut middle = item.id;
    if span.0 > item.position {
        middle = cut_off(to, middle, span.0, (item.group, 0), groups)?.unwrap_or(middle);
    }
    cut_off(to, middle, span.1, (item.group, 1), groups)?;
    Ok(to.item(middle))
}

/// `item` made of `pieces`, each playing where it goes; what's outside `span` stays.
fn sliced(to: &mut Edited, item: &Item, pieces: &[tightening::Piece], span: (f64, f64), groups: &mut Groups) -> Result<(), ArrangeError> {
    let still = |piece: &tightening::Piece| (piece.from.0 - piece.to.0).abs() < 1e-6;
    if pieces.iter().all(still) {
        return Ok(());
    }
    let Some(whole) = inside(to, item, span, groups)? else {
        return Ok(());
    };
    let last = pieces.len() - 1;
    for (n, piece) in pieces.iter().enumerate() {
        // No further than its recording goes.
        let (before, after) = whole.room();
        let start = piece.from.0.max(whole.position - before);
        let (position, end) = (piece.to.0 + (start - piece.from.0), piece.from.1.min(whole.end() + after));
        let length = end - start;
        let fade = |seconds: f64| Fade {
            seconds: seconds.clamp(0.0, length / 2.0),
            shape: FadeShape::EqualPower,
            curve: 0.0,
        };
        if n == 0 {
            if length < 0.001 {
                to.make(ItemAction::RemoveItem { id: whole.id })?;
                to.report.made.retain(|made| *made != whole.id);
                continue;
            }
            // The first is the item itself, so it stays the one selected
            // and keeps what hangs on it.
            if n < last {
                to.fade(whole.id, FadeEnd::Out, Fade::NONE)?;
            }
            to.trim(whole.id, start, end)?;
            to.make(ItemAction::MoveItem {
                id: whole.id,
                track: whole.track,
                position,
            })?;
            if n < last {
                to.fade(whole.id, FadeEnd::Out, fade(piece.fade_out))?;
            }
            continue;
        }
        if length < 0.001 {
            continue;
        }
        let made = Item {
            id: to.fresh(),
            position,
            fade_in: fade(piece.fade_in),
            fade_out: if n == last {
                Fade {
                    seconds: whole.fade_out.seconds.min(length / 2.0),
                    ..whole.fade_out
                }
            } else {
                fade(piece.fade_out)
            },
            ..part(&whole, start - whole.position, length)
        };
        let id = made.id;
        to.copied(id, whole.id, start - whole.position);
        to.make(ItemAction::AddItem { item: made })?;
        to.regroup(id, item.group, n + 1, groups)?;
        to.report.made.push(id);
    }
    Ok(())
}

/// `whole` from `into` seconds after its start, for `length`: what it holds
/// by its start (its content, its takes', its stretch markers) moved as a
/// trim moves it.
fn part(whole: &Item, into: f64, length: f64) -> Item {
    let content = into * whole.rate;
    let mut part = Item {
        length,
        offset: (whole.offset + content).max(0.0),
        snap_offset: 0.0,
        beats: None,
        ..whole.clone()
    };
    for take in &mut part.takes {
        take.offset = (take.offset + content).max(0.0);
    }
    for marker in &mut part.stretch_markers {
        marker.position -= content;
    }
    part
}

/// `item` stretched by `markers`, given in song time.
fn stretched(
    to: &mut Edited,
    item: &Item,
    markers: &[tightening::Marker],
    span: (f64, f64),
    groups: &mut Groups,
) -> Result<(), ArrangeError> {
    if markers.iter().all(|marker| (marker.position - marker.source).abs() < 1e-6) {
        return Ok(());
    }
    let Some(whole) = inside(to, item, span, groups)? else {
        return Ok(());
    };
    for marker in markers {
        let into = if whole.backwards() {
            whole.end() - marker.position
        } else {
            marker.position - whole.position
        };
        let position = into * whole.rate;
        to.make(ItemAction::AddStretchMarker {
            id: whole.id,
            marker: StretchMarker::new(position, whole.content_time(marker.source)),
        })?;
    }
    Ok(())
}

fn grid_moves(
    tempo: &tempo_map::TempoMap,
    steps: u32,
    around: (f64, f64),
    notes: &[tightening::Note],
    settings: &tightening::Settings,
) -> Vec<tightening::Move> {
    let steps = f64::from(steps.clamp(1, 32));

    let (first, last) = (tempo.beats_at(Seconds(around.0)).0, tempo.beats_at(Seconds(around.1)).0);
    let lines: Vec<f64> = ((first * steps).floor() as i64..=(last * steps).ceil() as i64)
        .map(|n| tempo.seconds_at(Beats(n as f64 / steps)).0)
        .collect();
    tightening::against_hits(notes, &[], Some(&lines), settings)
}
