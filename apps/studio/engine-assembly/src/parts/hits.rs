//! `listen.listen_hits` where the song is open: the hits of a drum by its
//! name and section, and the same hits before and after a change.

use crate::*;
use render::{HitsHeard, HitsOf, ListenError, ListenHits};

impl Engine {
    /// A drum's hits heard, and with a change, heard again after it.
    pub(crate) fn hits_of_a_drum(&self, mut request: ListenHits) -> Result<serde_json::Value, ListenError> {
        request.check()?;
        let answer = |heard: HitsHeard| serde_json::to_value(heard).map_err(|why| ListenError::Failed { why: why.to_string() });
        if request.change.is_empty() {
            if let Some(of) = request.of.take() {
                name_hits(&self.project.state(), &mut request, &of)?;
            }
            use render::Listening as _;
            return answer(self.listening.listen_hits(request)?);
        }
        let before = self.mixdown.as_it_is();
        if let Some(of) = request.of.take() {
            name_hits(&before.state, &mut request, &of)?;
        }
        let mut after = before.clone();
        after.state = self
            .tried_on(&before.state, std::mem::take(&mut request.change))
            .map_err(|why| ListenError::Failed { why })?;
        let engine = |mix| render_engine::RenderEngine::new(Arc::new(mix)).with_jobs(self.jobs.clone());
        answer(render_engine::before_and_after(&engine(before), &engine(after), &request)?)
    }
}

/// Strokes this close are one, heard twice, s.
const SAME_STROKE: f64 = 0.010;

/// The hits `of` names put in `request`, with the drum's others.
fn name_hits(song: &ProjectState, request: &mut ListenHits, of: &HitsOf) -> Result<(), ListenError> {
    let (hits, every) = hits_of(song, request.sum, of)?;
    request.hits = hits;
    request.others.extend(every);
    Ok(())
}

/// The hits `of` names, and every hit of that drum: seconds, in time order.
pub(crate) fn hits_of(song: &ProjectState, sum: TrackId, of: &HitsOf) -> Result<(Vec<f64>, Vec<f64>), ListenError> {
    let failed = |why: String| ListenError::Failed { why };
    let drum = match &of.drum {
        Some(drum) => drum.clone(),
        None => ::sound_path::drum_of(&song.tracks, sum)
            .ok_or_else(|| failed("the sum's name is no one drum's: name it in `of.drum`, as `Snare` or `Tom 2`".into()))?,
    };
    let (every, known) = hits_named(song, &drum);
    if every.is_empty() {
        let known: Vec<String> = known.into_iter().collect();
        return Err(failed(if known.is_empty() {
            "the song knows no drum hits: find them with `editing.detect` on the drums' edit group, or give `hits` in seconds".into()
        } else {
            format!("the song knows no hits of {drum:?}; it knows those of {}", known.join(", "))
        }));
    }
    let mut spans: Vec<(f64, f64)> = Vec::new();
    if let Some(name) = &of.section {
        let sections = song.marks.regions().iter().filter(|region| region.name == *name);
        spans.extend(sections.map(|region| (region.start, region.end)));
        if spans.is_empty() {
            return Err(failed(format!("the song has no section named {name:?}")));
        }
    }
    let range = of.range.as_ref().map(|range| super::render::span_of(song, range)).transpose()?;
    let hits: Vec<f64> = every
        .iter()
        .copied()
        .filter(|at| spans.is_empty() || spans.iter().any(|(from, to)| from <= at && at < to))
        .filter(|at| range.is_none_or(|range| range.from <= *at && *at < range.to))
        .collect();
    if hits.is_empty() {
        return Err(failed(format!("no hit of {drum:?} plays there")));
    }
    Ok((hits, every))
}

/// Every hit of `drum`, and the drums the song knows hits of: what the
/// drum edit found, where each stroke plays now; where it found none of
/// this drum, the hit items and hit markers.
fn hits_named(song: &ProjectState, drum: &str) -> (Vec<f64>, std::collections::BTreeSet<String>) {
    let mut known = std::collections::BTreeSet::new();
    let mut hits = Vec::new();
    let edited = super::project::song_of(song.clone());
    for group in edited.editing.groups() {
        known.extend(group.events.iter().map(|event| event.class.0.clone()));
        let playing = edited.playing(group);
        for event in group.events.iter().filter(|event| is_drum(drum, &event.class.0)) {
            // A take laid out twice is struck twice.
            let all = playing.plays_all(event.at, &event.class);
            if all.is_empty() {
                hits.extend(playing.plays(event));
            }
            hits.extend(all);
        }
    }
    if hits.is_empty() {
        let mapped = drum_hits::hits_with(&song.marks, song.items.all(), &song.tempo);
        for onset in mapped.sections.iter().flat_map(|section| &section.onsets).chain(&mapped.outside) {
            known.insert(onset.kind.clone());
            if is_drum(drum, &onset.kind) {
                hits.push(onset.seconds);
            }
        }
    }
    hits.sort_by(f64::total_cmp);
    hits.dedup_by(|later, kept| *later - *kept < SAME_STROKE);
    (hits, known)
}

/// Whether `named` (`Tom 1`, as a class of the drum edit, or `tom`, as a hit
/// marker) is the drum asked for. `Toms` is every tom; one tom is never
/// taken for another.
fn is_drum(asked: &str, named: &str) -> bool {
    let plain = |name: &str| -> String {
        let name: String = name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        match name.as_str() {
            "hat" | "hats" | "hihats" => "hihat".to_owned(),
            "tom" => "toms".to_owned(),
            _ => name,
        }
    };
    let (asked, named) = (plain(asked), plain(named));
    asked == named
        || (asked == "toms" && named.starts_with("tom"))
        // A tom with no number: the drum edit has those as one.
        || (named == "toms" && asked.contains("tom") && !asked.contains(|c: char| c.is_ascii_digit()))
}
