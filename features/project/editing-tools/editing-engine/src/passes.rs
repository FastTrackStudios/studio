//! Hear one recording pass at a time. A comp can duplicate a recording,
//! split it across lanes, or leave one of its triggers out.
use crate::{EditingEngine, Work, audio, detect, editing_only};
use editing::{
    ClassLabel, DetectPatch, EditGroup, EditOutcome, EditingAction, RequestError, Song, Span,
    passes::{Pass, Recording},
    service::source_of,
};
use item::{Item, Items};
use std::collections::BTreeMap;

/// REAPER's recording stamp, including the sequence for repeated starts
/// in the same minute. Track prefixes differ between mics.
fn stamp(source: &str) -> Option<&str> {
    let stem = std::path::Path::new(source).file_stem()?.to_str()?;
    let start = stem
        .as_bytes()
        .windows(11)
        .rposition(|s| s[6] == b'_' && s[..6].iter().chain(&s[7..]).all(u8::is_ascii_digit))?;
    Some(&stem[start..])
}

fn recordings(song: &Song, group: &EditGroup) -> BTreeMap<String, Vec<Item>> {
    let mut out = BTreeMap::<String, Vec<Item>>::new();
    let master = group
        .tracks
        .iter()
        .filter_map(|t| song.lanes.get(&t.track))
        .max_by_key(|c| c.lanes().len());
    for mic in &group.tracks {
        let stack = song.lanes.get(&mic.track);
        for item in song
            .items
            .on(mic.track)
            .filter(|i| !i.muted && i.kind == audio_item::KIND && !mic.lanes.is_some_and(|l| Some(l.edit) == i.lane))
        {
            let slot = stack.zip(master).and_then(|(from, to)| {
                let index = from.lanes().iter().position(|l| Some(l.id) == item.lane)?;
                comping::matching_pass(from, index, to)
            });
            let mut add = |mut piece: Item, take: usize| {
                let Some(source) = source_of(&piece) else { return };
                let key = if let Some(stamp) = stamp(source) {
                    format!("recording {stamp}")
                } else if piece.lane.is_some() && slot.is_none() {
                    format!("unmatched {}", source)
                } else {
                    format!("stack {slot:?} take {take}")
                };
                piece.lane = None;
                piece.takes.clear();
                let pass = out.entry(key).or_default();
                let covers =
                    |a: &Item, b: &Item| a.position <= b.position && a.end() >= b.end() && Recording::of(a).is_some_and(|r| r.matches(b));
                if pass.iter().any(|i| covers(i, &piece)) {
                    return;
                }
                pass.retain(|i| !covers(&piece, i));
                pass.push(piece);
            };
            if let Some(takes) = song.takes.get(&item.id) {
                for (index, lane) in takes.lanes().iter().enumerate() {
                    let (offset, data) = item.content(lane.id);
                    add(
                        Item {
                            offset,
                            data: data.clone(),
                            ..item.clone()
                        },
                        index,
                    );
                }
            } else {
                add(item.clone(), 0);
            }
        }
    }
    out
}

const CHUNK: f64 = 20.;

impl EditingEngine {
    pub(super) fn every_take(
        &self,
        song: &Song,
        group: &EditGroup,
        span: Option<Span>,
        classes: &[ClassLabel],
        patch: &DetectPatch,
        work: &mut Work<'_>,
    ) -> Result<EditOutcome, RequestError> {
        let mut kit = group.clone();
        kit.events.clear();
        kit.passes.clear();
        for track in &mut kit.tracks {
            track.lanes = None;
        }
        let settings = serde_json::to_string(&(&kit.tracks, &kit.detect, &kit.class_detect, &kit.preset.name, patch, classes, span))
            .map_err(|why| RequestError::Refused { why: why.to_string() })?;
        let mut jobs = Vec::new();
        for (key, items) in recordings(song, group) {
            let ranges = items.iter().filter_map(Recording::of).collect::<Vec<_>>();
            let pass = Song {
                items: Items::from_items(items),
                ..Song::default()
            };
            let Some((mut start, mut end)) = detect::extent(&pass, &kit) else {
                continue;
            };
            if let Some(span) = span {
                start = start.max(span.from);
                end = end.min(span.to);
            }
            let cached = group.passes.iter().any(|old| old.ranges == ranges && old.settings == settings);
            let chunks = if cached { 0 } else { ((end - start) / CHUNK).ceil() as usize };
            work.total += chunks as u64;
            jobs.push((key, pass, ranges, start, end, chunks));
        }
        work.step()?;
        let playing = crate::comps::as_cut(song, group);
        let playing_group = playing.group(group.id)?;
        let mut previous = group
            .events
            .iter()
            .chain(group.passes.iter().flat_map(|p| p.waiting.iter()))
            .cloned()
            .collect::<Vec<_>>();
        for event in previous.iter_mut().filter(|e| e.take.0.is_empty() && !e.replaceable()) {
            let at = event.found_at.unwrap_or(event.at);
            if let Some(mic) = detect::source_at(&playing, playing_group, &event.class, at)
                && let Some(item) = playing.source_items(mic).into_iter().find(|i| i.position <= at && at < i.end())
                && let Some(source) = source_of(&item)
            {
                event.take.0 = source.into();
            }
        }
        let mut next = kit.clone();
        let mut notes = Vec::new();
        let mut count = 0;
        let mut pieces = BTreeMap::new();
        for (key, pass, ranges, start, end, chunks) in jobs {
            let mut keep = previous.extract_if(.., |e| ranges.iter().any(|r| r.holds(e))).collect::<Vec<_>>();
            // Found anew, each: what a hand wrote on one (how strong it
            // plays, a note) goes to the same stroke found again.
            let mut again = Vec::new();
            if chunks > 0 {
                let found_anew = |e: &editing::Event| {
                    e.replaceable() && e.at >= start && e.at < end && (classes.is_empty() || classes.contains(&e.class))
                };
                (again, keep) = keep.into_iter().partition(found_anew);
            }
            let mut found = Vec::new();
            for n in 0..chunks {
                let from = start + n as f64 * CHUNK;
                let to = (from + CHUNK).min(end);
                // The overlap gives the transient detector context at each seam.
                let region = Span::between((from - 0.25).max(start), (to + 0.25).min(end));
                let (action, warnings) = detect::analyse(&pass, &kit, Some(region), classes, patch, |items, range| {
                    work.goes_on()?;
                    if !items.iter().any(|i| i.position < range.1 && i.end() > range.0) {
                        return Ok(None);
                    }
                    audio::read(&self.media, items, range, audio::SILENT_RATE).map(Some)
                })?;
                notes.extend(warnings);
                if let EditingAction::ReplaceFound { events, .. } = action {
                    for mut e in events {
                        if e.at < from
                            || e.at >= to
                            || e.take.0.is_empty()
                            || keep.iter().any(|k| k.take == e.take && k.is_heard_at(&e.class, e.at))
                            || group.refused.iter().any(|r| {
                                (r.take.0.is_empty() || r.take == e.take)
                                    && r.class == e.class
                                    && (r.at - e.at).abs() < editing::events::SAME_STROKE
                            })
                        {
                            continue;
                        }
                        e.id.0.push_str(&format!("~{key}"));
                        if let Some(ride) = &mut e.ride {
                            ride.leader.0.push_str(&format!("~{key}"));
                        }
                        if let Some(was) = again.iter().find(|was| was.take == e.take && was.is_heard_at(&e.class, e.at)) {
                            e = e.heard_again(was);
                        }
                        found.push(e);
                    }
                }
                work.step()?;
            }
            keep.extend(found);
            keep.sort_by(|a, b| a.at.total_cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
            let available = keep.iter().map(|e| e.id.clone()).collect::<std::collections::BTreeSet<_>>();
            for e in &mut keep {
                if e.ride.as_ref().is_some_and(|r| !available.contains(&r.leader)) {
                    e.ride = None;
                }
            }
            for event in &keep {
                let (hits, unsure) = pieces.entry(event.class.clone()).or_insert((0_u32, 0_u32));
                *hits += 1;
                *unsure += u32::from(event.flags.contains(&editing::Flag::Unsure));
            }
            count += keep.len();
            next.passes.push(Pass {
                ranges,
                complete: span.is_none() && classes.is_empty(),
                settings: settings.clone(),
                waiting: keep.into(),
            });
        }
        next.events = previous.into_iter().filter(|e| !e.replaceable()).collect();
        for mic in &playing_group.tracks {
            next.select_pass(mic.track, &playing.source_items(mic), &[]);
        }
        let mut outcome = editing_only(vec![EditingAction::ReplaceFound {
            id: group.id,
            span,
            classes: classes.to_vec(),
            events: next.events,
            passes: Some(next.passes),
        }]);
        outcome.report.events = count as u32;
        notes.extend(
            pieces
                .into_iter()
                .map(|(class, (hits, unsure))| format!("{}: {hits} hits, {unsure} unsure", class.as_str())),
        );
        outcome.report.notes = notes;
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recording_stamp_keeps_the_sequence_and_drops_the_input_name() {
        assert_eq!(stamp("Media/65-In-260906_1754.wav"), stamp("Media/78-trigger-260906_1754.wav"));
        assert_eq!(stamp("Media/65-In-260907_1321-01.wav"), Some("260907_1321-01"));
        assert_eq!(stamp("take 3.wav"), None);
    }
}
