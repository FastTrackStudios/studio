//! Comp analysis (`comping`'s `comp_analysis.*`): a group's takes ranked
//! for a stretch, the comp's seams and where each is heard least, and the
//! best take for each phrase, proposed as ordinary `comping` actions for
//! the caller to apply as one undo step. Nothing here changes the song.
//!
//! - **The group**: the song's first edit group's tracks; with none, every
//!   track with two lanes or more. **A take** is a lane's name, alike on
//!   every track of the group (`comping::Take`).
//! - **A take's hits** over a stretch: each track's lane of it heard
//!   through `media`, its strokes found by `hits-dsp`'s gate, each a
//!   strike of the track's class (or its name).
//! - **Ranked** by `quantize_dsp::comp::rank` against the part as the takes
//!   play it (no written part: the grid's sixteenths say where a hit
//!   belongs); **phrases** by `comping_dsp::phrases` over the song's
//!   regions; **the take for a phrase** by `comping_dsp::stay_or_leave`,
//!   the main take held to; **seams** cleared of hits
//!   (`comping_dsp::clear_of_hits`); **a seam's best cut** by
//!   `quantize_dsp::seam::best` over the group's tracks.
//!
//! The contract has no group of its own and no service: the engine is
//! asked directly ([`EditingEngine::analyse_comps`]).
//!
//! Also here: a group's lanes set up from what its items play, the take or
//! comp chosen in each laid out first ([`set_up_lanes`]), and which older
//! item each new one plays on from ([`carried`]).

use std::{borrow::Cow, collections::BTreeMap};

use comping::{
    AUTO_COMP, Area, BestCompChoice, Choice, CompAnalysisAction, CompAnalysisAnswer, CompHolds, CompId, Comping, CompingAction, Edge, Hit,
    Lane, LaneId, Listening, Marks, NextBest, PhraseReason, SeamSurvey, SeamTrim, Stretch, StretchRanking, Take, TakeRank, Why,
};
use editing::{EditGroup, EditOutcome, RequestError, Song, service::SOURCE};
use hits_dsp::gate::{Gate, gate};
use item::{Item, ItemAction, ItemId};
use quantize_dsp::comp::{Candidate, Reference, Strike, rank, typical};
use track::TrackId;

use crate::{
    EditingEngine, Work, audio,
    cut::{self, Ids},
    judge,
};

/// How a lone mic's strokes are found: over −40 dBFS, 5 dB of crest.
const GATE: Gate = Gate {
    threshold_db: -40.0,
    crest_db: 5.0,
    retrig_secs: 0.04,
};
/// The fade at each side of a comped stretch, seconds.
const COMP_FADE: f64 = 0.005;
/// How far a trim looks for its seam from where it's asked, and for the
/// attack after the seam, seconds: a take switch's double downbeat is
/// strokes a few ms apart, near the switch.
const TRIM_SEAM_REACH: f64 = 0.5;
const TRIM_ATTACK_REACH: f64 = 0.1;

/// What a comp analysis comes to: the answer, and for a proposal the
/// comping actions that make it (each on its track), to apply as one step.
#[derive(Debug, Clone, PartialEq)]
pub struct CompAnalysis {
    pub answer: CompAnalysisAnswer,
    pub actions: Vec<(TrackId, CompingAction)>,
}

/// One track of the group and its takes' lanes, by name.
struct Member {
    track: TrackId,
    class: String,
    lanes: BTreeMap<String, LaneId>,
}

/// Each take, with what sounds on every lane of it, in the group's order.
struct Takes<'m>(BTreeMap<&'m str, Vec<(&'m Member, Vec<Item>)>>);

impl<'m> Takes<'m> {
    fn of(song: &Song, members: &'m [Member]) -> Takes<'m> {
        let mut takes = BTreeMap::<&str, Vec<_>>::new();
        for member in members {
            for (take, lane) in &member.lanes {
                let sounds = audio::chosen(song, &song.on_lane(member.track, Some(*lane)));
                takes.entry(take).or_default().push((member, sounds));
            }
        }
        Takes(takes)
    }

    /// How many lanes there are to hear.
    fn lanes(&self) -> usize {
        self.0.values().map(Vec::len).sum()
    }
}

fn lane_name(comping: &Comping, lane: LaneId) -> String {
    comping
        .lane(lane)
        .map(|l| {
            if l.name.is_empty() {
                format!("lane {}", lane.0)
            } else {
                l.name.clone()
            }
        })
        .unwrap_or_default()
}

/// The area of `comp` that ends at `seam`, by its place among them.
fn before_seam(comp: &comping::Comp, seam: f64) -> Option<usize> {
    comp.areas
        .windows(2)
        .position(|pair| (pair[0].end - seam).abs() < 1e-6 || (pair[1].start - seam).abs() < 1e-6)
}

/// The comp's seam at `seam` put at `to`, on every track of the group.
fn seam_moved(song: &Song, members: &[Member], seam: f64, to: f64) -> Vec<(TrackId, CompingAction)> {
    let moved = |member: &Member| {
        let comp = song.lanes.get(&member.track)?.active_comp()?;
        let edge = CompingAction::MoveCompAreaEdge {
            comp: comp.id,
            index: u32::try_from(before_seam(comp, seam)?).ok()?,
            edge: Edge::End,
            to,
        };
        Some((member.track, edge))
    };
    members.iter().filter_map(moved).collect()
}

/// The group comped as one: the tracks in `folder`, in folders in it too
/// (and it), with lanes;
/// with none named, the song's first edit group, else every track with two
/// lanes or more.
fn members(song: &Song, folder: Option<TrackId>) -> Vec<Member> {
    let tracks: Vec<_> = if let Some(folder) = folder {
        song.tracks
            .all()
            .iter()
            .filter(|t| song.tracks.is_within(t.id, folder))
            .filter(|t| song.lanes.get(&t.id).is_some_and(|c| !c.lanes().is_empty()))
            .map(|t| (t.id, t.name.clone()))
            .collect()
    } else {
        match song.editing.groups().first() {
            Some(group) => group
                .tracks
                .iter()
                .map(|t| {
                    let class = t.classes.first().map_or_else(
                        || song.tracks.get(t.track).map(|t| t.name.clone()).unwrap_or_default(),
                        |c| c.0.clone(),
                    );
                    (t.track, class)
                })
                .collect(),
            None => song
                .lanes
                .iter()
                .filter(|(_, comping)| comping.lanes().len() >= 2)
                .map(|(track, _)| (*track, song.tracks.get(*track).map(|t| t.name.clone()).unwrap_or_default()))
                .collect(),
        }
    };
    let display = tracks
        .iter()
        .filter_map(|(id, _)| song.lanes.get(id))
        .max_by_key(|c| c.lanes().len());
    tracks
        .into_iter()
        .filter_map(|(track, class)| {
            let comping = song.lanes.get(&track)?;
            Some(Member {
                track,
                class,
                lanes: comping
                    .lanes()
                    .iter()
                    .enumerate()
                    .filter_map(|(index, lane)| {
                        let display = display?;
                        let slot = comping::matching_pass(comping, index, display)?;
                        Some((lane_name(display, display.lanes()[slot].id), lane.id))
                    })
                    .collect(),
            })
        })
        .collect()
}

/// The lane the comp plays at `at` on a track, if any.
fn playing(comping: &Comping, at: f64) -> Option<LaneId> {
    match comping.active()? {
        Choice::Lane(lane) => Some(lane),
        Choice::Comp(_) => {
            let comp = comping.active_comp()?;
            comp.area_at(at).and_then(|k| comp.areas.get(k)).map(|area| area.lane)
        }
    }
}

/// The lanes of `group` set up ([`cut::set_up_lanes`]) from what each item
/// plays: one with a take or a comp of its own chosen (`takes`, by item) is
/// laid out as ordinary items first, and kept whole on a lane beside them.
///
/// # Errors
///
/// An item that plays backwards, which no edit cuts yet.
pub fn set_up_lanes(
    song: &Song,
    takes: &BTreeMap<ItemId, Comping>,
    group: &EditGroup,
    reset: bool,
    ids: &mut Ids,
) -> Result<EditOutcome, RequestError> {
    let mut out = takes_laid_out(song, takes, group, reset, ids);
    let made = if out.is_empty() {
        cut::set_up_lanes(song, group, reset, ids)
    } else {
        cut::set_up_lanes(&song.after(&out)?, group, reset, ids)
    };
    for action in &made.items {
        if let ItemAction::AddItem { item } = action {
            judge::forwards(item.track, std::slice::from_ref(item))?;
        }
    }
    out.comping.extend(made.comping);
    out.items.extend(made.items);
    out.editing.extend(made.editing);
    Ok(out)
}

/// `song` with the lanes of `group` set up, for listening to: what a group
/// with none yet plays is what its lanes would be cut from (the take or
/// comp chosen, the track's lane that plays), so a hit found before they are
/// set up is one that is there after. As it is when its lanes are there, or
/// can't be made.
#[must_use]
pub fn as_cut<'s>(song: &'s Song, group: &EditGroup) -> Cow<'s, Song> {
    if group.tracks.iter().all(|track| track.lanes.is_some()) {
        return Cow::Borrowed(song);
    }
    set_up_lanes(song, &song.takes, group, false, &mut Ids::of(song))
        .and_then(|made| song.after(&made))
        .map_or(Cow::Borrowed(song), Cow::Owned)
}

/// Every item the lanes will be cut from that plays another take than its
/// own content, or a comp of them, made what it plays: each piece an
/// ordinary item where it was, the item itself moved to a `Takes` lane, so
/// none of its takes is lost.
fn takes_laid_out(song: &Song, takes: &BTreeMap<ItemId, Comping>, group: &EditGroup, reset: bool, ids: &mut Ids) -> EditOutcome {
    let mut out = EditOutcome::default();
    for track in &group.tracks {
        let comping = song.lanes.get(&track.track).cloned().unwrap_or_default();
        let cut_from: Vec<LaneId> = match track.lanes {
            Some(lanes) if reset => vec![lanes.source],
            Some(_) => continue,
            None => match comping.active() {
                Some(_) => comping.segments().iter().map(|segment| segment.lane).collect(),
                None => comping.lanes().first().map(|lane| lane.id).into_iter().collect(),
            },
        };
        // What is on no lane sounds whatever plays, and is cut with the rest.
        let used = |item: &Item| item.lane.map_or(track.lanes.is_none(), |lane| cut_from.contains(&lane));
        let chosen: Vec<(ItemId, Vec<Item>)> = song
            .items
            .on(track.track)
            .filter(|item| item.kind == audio_item::KIND && used(item))
            .filter_map(|item| {
                let pieces = audio_item::comp::take_pieces(item, Some(takes.get(&item.id)?));
                (!plays_itself(item, &pieces)).then_some((item.id, pieces))
            })
            .collect();
        if chosen.is_empty() {
            continue;
        }
        let mut last = comping.lanes().iter().map(|lane| lane.id.0).max().unwrap_or(0);
        let mut fresh = |name: &str| {
            last += 1;
            let lane = Lane::new(LaneId(last), name);
            out.comping.push((track.track, CompingAction::AddLane { lane, at: None }));
            LaneId(last)
        };
        // The first lane is the one cut from.
        if comping.lanes().is_empty() {
            fresh("Source");
        }
        let kept = fresh("Takes");
        for (id, pieces) in chosen {
            out.items.push(ItemAction::SetItemLane { id, lane: Some(kept) });
            out.items.extend(pieces.into_iter().map(|piece| ItemAction::AddItem {
                item: Item { id: ids.take(), ..piece },
            }));
        }
    }
    out
}

/// Whether `pieces`, what `item`'s takes come to, is the item's own content
/// from end to end.
fn plays_itself(item: &Item, pieces: &[Item]) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    matches!(pieces, [one] if one.data == item.data
        && near(one.offset, item.offset)
        && near(one.position, item.position)
        && near(one.length, item.length))
}

/// An item an edit makes that plays on from an older one, whose envelopes
/// go with it: at `t` seconds into the new one, the older one's are read at
/// `starts + t * rate`, as far as `starts + lasts`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carried {
    pub from: ItemId,
    pub to: ItemId,
    /// Seconds after the older item's start.
    pub starts: f64,
    pub lasts: f64,
    pub rate: f64,
}

/// Every item `outcome` adds to a group's lanes, with the item of `song` it
/// is cut from: for whoever holds the project to copy that one's envelopes
/// (an envelope belongs to an item by its id, so a new item has none). One
/// that plays what no item of the track did isn't named.
///
/// # Errors
///
/// An action the document refuses.
pub fn carried(song: &Song, outcome: &EditOutcome) -> Result<Vec<Carried>, RequestError> {
    Ok(from_source(song, outcome, &song.after(outcome)?))
}

fn from_source(song: &Song, outcome: &EditOutcome, after: &Song) -> Vec<Carried> {
    if !outcome.items.iter().any(|action| matches!(action, ItemAction::AddItem { .. })) {
        return Vec::new();
    }
    let lanes: BTreeMap<_, _> = after
        .editing
        .groups()
        .iter()
        .flat_map(|group| &group.tracks)
        .filter_map(|track| Some((track.track, track.lanes?)))
        .collect();
    // Preserve the old search order. Source lanes use timeline order,
    // originals (including their takes) use document order.
    let mut source = Recordings::default();
    for item in after.items.all().iter() {
        if lanes.get(&item.track).is_some_and(|lanes| item.lane == Some(lanes.source)) {
            source.add(item, &item.data);
        }
    }
    for items in source.0.values_mut() {
        items.sort_unstable_by(|a, b| a.position.total_cmp(&b.position).then(a.id.cmp(&b.id)));
    }
    let mut originals = Recordings::default();
    for item in song.items.all().iter().filter(|item| lanes.contains_key(&item.track)) {
        originals.add(item, &item.data);
        for take in &item.takes {
            originals.add(item, &take.data);
        }
    }
    let added = outcome.items.iter().filter_map(|action| match action {
        // As the outcome leaves it: one may be trimmed once it's there.
        ItemAction::AddItem { item } => after.items.get(item.id),
        _ => None,
    });
    added
        .filter_map(|item| {
            let edit = lanes.get(&item.track)?.edit;
            if item.lane != Some(edit) {
                return older(&originals, item);
            }
            let content = item.content_time(item.position + item.length / 2.0);
            let cut_from = source
                .candidates(item)
                .map(|from| (from, from.timeline_time(content)))
                .filter(|(from, at)| from.position <= *at && *at <= from.end())
                .filter(|(from, _)| from.data.get(SOURCE) == item.data.get(SOURCE))
                .min_by(|(_, a), (_, b)| (a - item.position).abs().total_cmp(&(b - item.position).abs()))
                .map(|(from, _)| from)?;
            // The source lane's may be new too, laid out from an older one.
            let (from, starts) = if song.items.get(cut_from.id).is_some() {
                (cut_from.id, 0.0)
            } else {
                older(&originals, cut_from).map(|was| (was.from, was.starts))?
            };
            let rate = item.rate / cut_from.rate;
            Some(Carried {
                from,
                to: item.id,
                starts: starts + cut_from.timeline_time(item.offset) - cut_from.position,
                lasts: item.length * rate,
                rate,
            })
        })
        .collect()
}

/// Both the source and the previous edit for hand-drawn automation.
/// Apply the proposed cuts once so both searches see the same final trims.
///
/// # Errors
///
/// An action the document refuses.
pub fn carried_and_previous(song: &Song, outcome: &EditOutcome) -> Result<(Vec<Carried>, Vec<Carried>), RequestError> {
    let after = song.after(outcome)?;
    Ok((from_source(song, outcome, &after), from_edit(song, outcome, &after)))
}

/// Every slice `outcome` makes, with the slice of `song`'s edit lane that
/// played most of what it plays: what a hand drew on that one goes with its
/// sound, as its mute and gain do. One that no slice played half of isn't
/// named.
///
/// # Errors
///
/// An action the document refuses.
pub fn played_before(song: &Song, outcome: &EditOutcome) -> Result<Vec<Carried>, RequestError> {
    Ok(from_edit(song, outcome, &song.after(outcome)?))
}

fn from_edit(song: &Song, outcome: &EditOutcome, after: &Song) -> Vec<Carried> {
    // Each track's slices as they were, by what of the recording they start with.
    let mut had: BTreeMap<TrackId, (LaneId, Vec<(f64, f64, &Item)>)> = BTreeMap::new();
    for track in song.editing.groups().iter().flat_map(|group| &group.tracks) {
        let Some(lanes) = track.lanes else { continue };
        let mut slices: Vec<_> = song
            .items
            .on(track.track)
            .filter(|item| item.lane == Some(lanes.edit))
            .map(|item| (item.content_time(item.position), item.content_time(item.end()), item))
            .collect();
        slices.sort_by(|a, b| a.0.total_cmp(&b.0));
        had.insert(track.track, (lanes.edit, slices));
    }
    let made = outcome.items.iter().filter_map(|action| match action {
        ItemAction::AddItem { item } => after.items.get(item.id),
        _ => None,
    });
    made.filter_map(|item| {
        let (edit, slices) = had.get(&item.track)?;
        if item.lane != Some(*edit) || item.backwards() {
            return None;
        }
        let (from, to) = (item.content_time(item.position), item.content_time(item.end()));
        // In the order of the recording, one overlaps only its
        // neighbours: the few that start before this one ends.
        let near = slices.partition_point(|(start, _, _)| *start < to);
        let (shared, was) = slices[near.saturating_sub(NEIGHBOURS)..near]
            .iter()
            .filter(|(_, _, was)| was.data.get(SOURCE) == item.data.get(SOURCE))
            .map(|(start, end, was)| (end.min(to) - start.max(from), *was))
            .max_by(|(a, _), (b, _)| a.total_cmp(b))?;
        if shared < (to - from) / 2.0 {
            return None;
        }
        let rate = item.rate / was.rate;
        Some(Carried {
            from: was.id,
            to: item.id,
            starts: was.timeline_time(from) - was.position,
            lasts: item.length * rate,
            rate,
        })
    })
    .collect()
}

/// How many slices, in the order of the recording, may play one moment of
/// it: a fill copied over another place plays its own twice.
const NEIGHBOURS: usize = 16;

/// Narrow each search to one recording of one track. Non-text values
/// share a bucket and are still compared by value by both callers.
#[derive(Default)]
struct Recordings<'a>(BTreeMap<(TrackId, Option<&'a str>), Vec<&'a Item>>);

fn recording(data: &item::KindData) -> Option<&str> {
    match data.get(SOURCE) {
        Some(item::KindValue::Text(name)) => Some(name),
        _ => None,
    }
}

impl<'a> Recordings<'a> {
    fn add(&mut self, item: &'a Item, data: &'a item::KindData) {
        let items = self.0.entry((item.track, recording(data))).or_default();
        if items.last().is_none_or(|last| last.id != item.id) {
            items.push(item);
        }
    }

    fn candidates<'s>(&'s self, piece: &'s Item) -> impl Iterator<Item = &'s Item> + 's {
        self.0.get(&(piece.track, recording(&piece.data))).into_iter().flatten().copied()
    }
}

/// The original item that `piece`, laid out where it was, is a piece of.
fn older(originals: &Recordings<'_>, piece: &Item) -> Option<Carried> {
    let recording = piece.data.get(SOURCE)?;
    let middle = piece.position + piece.length / 2.0;
    let was = originals.candidates(piece).find(|was| {
        let mut contents = std::iter::once(&was.data).chain(was.takes.iter().map(|take| &take.data));
        was.position <= middle && middle < was.end() && contents.any(|data| data.get(SOURCE) == Some(recording))
    })?;
    Some(Carried {
        from: was.id,
        to: piece.id,
        starts: piece.position - was.position,
        lasts: piece.length,
        rate: 1.0,
    })
}

/// A punch may cover only part of a phrase. On a single track leave
/// the underlying comp in place wherever the proposed take has no item.
/// Overlapping items on that lane make one continuous choice.
pub(crate) fn recorded_parts(song: &Song, track: TrackId, lane: LaneId, span: Stretch) -> Vec<Stretch> {
    let mut spans: Vec<_> = song
        .items
        .on(track)
        .filter(|item| item.lane == Some(lane) && !item.muted)
        .map(|item| Stretch {
            start: span.start.max(item.position),
            end: span.end.min(item.end()),
        })
        .filter(|part| part.end > part.start)
        .collect();
    spans.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut parts: Vec<Stretch> = Vec::new();
    for part in spans {
        if let Some(last) = parts.last_mut().filter(|last| last.end >= part.start) {
            last.end = last.end.max(part.end);
        } else {
            parts.push(part);
        }
    }
    parts
}

/// A take this far from as loud as the takes are is as far as it counts, dB.
const FAR_DB: f64 = 12.0;

/// The mark of a take with no stars: three stars count for it, two against.
const UNRATED: f64 = 0.5;

/// The first stars given `take` in `stretch`, on any track of the group.
fn stars(song: &Song, members: &[Member], take: &str, stretch: Stretch) -> Option<item::Rating> {
    members.iter().find_map(|member| {
        let lane = *member.lanes.get(take)?;
        let on_it = song.items.on(member.track).filter(|item| item.lane == Some(lane));
        on_it
            .filter(|item| item.position < stretch.end && item.end() > stretch.start)
            .find_map(|item| item.take(lane)?.rating)
    })
}

/// The notes in what's `heard`: how many frames each lasts, and its pitch as
/// a MIDI number with its cents.
fn notes_of(heard: &audio::Heard) -> Vec<(usize, f64)> {
    let samples: Vec<f64> = heard.samples.iter().map(|sample| f64::from(*sample)).collect();
    let config = pitch_detection_dsp::AnalyzeConfig::default();
    let found = pitch_detection_dsp::analyze(&samples, heard.rate, config);
    found.notes.iter().map(|note| (note.len(), note.median_midi)).collect()
}

/// How in tune `notes` are, 0 to 1: how far each is from the nearest of the
/// twelve (half way to the next is 0), the longer the more. None without a
/// note.
fn in_tune(notes: &[(usize, f64)]) -> Option<f64> {
    let (off, frames) = notes.iter().fold((0.0, 0.0), |(off, frames), (length, midi)| {
        let length = *length as f64;
        (off + length * (midi - midi.round()).abs(), frames + length)
    });
    (frames > 0.0).then(|| 1.0 - 2.0 * off / frames)
}

/// Two scores nearer than this are the same.
const ALIKE: f64 = 1e-9;

/// Why `take` was chosen for `stretch` of the takes `marked` there.
fn reason(stretch: Stretch, take: &str, main: Option<&str>, marked: &[(TakeRank, Marks, f64)]) -> PhraseReason {
    let (_, marks, score) = marked.iter().find(|(t, ..)| t.take.0 == take).expect("chosen from these");
    let next = marked.iter().find(|(t, ..)| t.take.0 != take);
    let why = match next {
        None => Why::OnlyTake,
        // Held to, unless it's the best anyway.
        Some((.., best)) if main == Some(take) && best > score => Why::MainTake,
        Some((.., best)) if (best - score).abs() < ALIKE => Why::Tie,
        Some(_) => Why::Best,
    };
    PhraseReason {
        stretch,
        take: Take(take.to_owned()),
        why,
        score: *score,
        marks: *marks,
        next: next.map(|(t, marks, score)| NextBest {
            take: t.take.clone(),
            score: *score,
            marks: *marks,
        }),
    }
}

impl EditingEngine {
    /// Every take's strikes over `stretch`, and whether any of its lanes
    /// holds audio there: a step of `work` for each lane heard.
    fn candidates(
        &self,
        song: &Song,
        takes: &Takes<'_>,
        stretch: Stretch,
        work: &mut Work<'_>,
    ) -> Result<Vec<(Candidate, bool)>, RequestError> {
        let mut out = Vec::new();
        for (take, lanes) in &takes.0 {
            let mut hits = Vec::new();
            let mut sounds = false;
            for (member, items) in lanes {
                work.step()?;
                if !items.iter().any(|i| i.position < stretch.end && i.end() > stretch.start) {
                    continue;
                }
                sounds = true;
                if let Some(group) = song
                    .editing
                    .group_of(member.track)
                    .filter(|g| !g.passes.is_empty() && g.passes.iter().all(|p| p.complete))
                {
                    for item in items.iter().filter(|i| i.position < stretch.end && i.end() > stretch.start) {
                        for pass in &group.passes {
                            let Some(range) = pass.ranges.iter().find(|r| r.matches(item)) else {
                                continue;
                            };
                            hits.extend(
                                pass.waiting
                                    .iter()
                                    .chain(&group.events)
                                    .filter(|e| {
                                        range.holds(e) && e.at >= stretch.start.max(item.position) && e.at < stretch.end.min(item.end())
                                    })
                                    .map(|e| Strike {
                                        class: e.class.0.clone(),
                                        t: e.at,
                                    }),
                            );
                        }
                    }
                    continue;
                }
                let heard = audio::hear(&self.media, items, (stretch.start, stretch.end))?;
                hits.extend(gate(&heard.samples, heard.rate, &GATE).into_iter().map(|at| Strike {
                    class: member.class.clone(),
                    t: heard.time(at),
                }));
            }
            hits.sort_by(|a, b| a.t.total_cmp(&b.t));
            let take = (*take).to_owned();
            out.push((Candidate { take, hits }, sounds));
        }
        Ok(out)
    }

    /// A stretch's ranking, best first.
    fn ranking(
        &self,
        song: &Song,
        (members, takes): (&[Member], &Takes<'_>),
        holds: Option<&CompHolds>,
        stretch: Stretch,
        work: &mut Work<'_>,
    ) -> Result<StretchRanking, RequestError> {
        let candidates = self.candidates(song, takes, stretch, work)?;
        let plain: Vec<Candidate> = candidates.iter().map(|(c, _)| c.clone()).collect();
        let line_of = |t: f64| crate::lines::straight(song, 16, t);
        let mid = (stretch.start + stretch.end) / 2.0;
        let now = members
            .first()
            .and_then(|m| Some((m, song.lanes.get(&m.track)?)))
            .and_then(|(m, comping)| {
                playing(comping, mid)
                    .and_then(|lane| m.lanes.iter().find(|(_, l)| **l == lane))
                    .map(|(name, _)| name.clone())
            });
        let held_to = now.as_deref().map_or(Reference::Part, Reference::Before);
        let ranked = rank(&plain, &[], &line_of, held_to);
        let main = holds.and_then(|h| h.main()).map(|t| t.0.clone());
        let kept: Option<String> = holds.and_then(|h| h.kept().iter().find(|k| k.start <= mid && mid < k.end).map(|k| k.take.0.clone()));
        let part = typical(&plain).map_or_else(Vec::new, |c| {
            c.hits
                .iter()
                .map(|s| Hit {
                    class: s.class.clone(),
                    at: s.t,
                })
                .collect()
        });
        let takes = ranked
            .into_iter()
            .map(|r| {
                let (candidate, sounds) = candidates
                    .iter()
                    .find(|(c, _)| c.take == r.take)
                    .cloned()
                    .expect("ranked from these");
                TakeRank {
                    lane: r.take.clone(),
                    take: Take(r.take.clone()),
                    score: if sounds { r.score } else { 0.0 },
                    similar: r.similar,
                    spread_ms: r.spread_ms,
                    feel_ms: r.feel_ms,
                    coverage: r.coverage,
                    hits: r.hits as u32,
                    played: candidate
                        .hits
                        .iter()
                        .map(|s| Hit {
                            class: s.class.clone(),
                            at: s.t,
                        })
                        .collect(),
                    empty: r.empty,
                    unplayable: !sounds,
                    undetected: false,
                    current: now.as_deref() == Some(r.take.as_str()),
                    kept: kept.as_deref() == Some(r.take.as_str()),
                    main: main.as_deref() == Some(r.take.as_str()),
                    rating: stars(song, members, &r.take, stretch).map_or(0, |rating| match rating {
                        item::Rating::Up(stars) => stars.min(5) as i8,
                        item::Rating::Down => -1,
                    }),
                }
            })
            .collect::<Vec<_>>();
        let mut takes = takes;
        // A take with no audio there is ranked last, never comped from.
        takes.sort_by_key(|t| t.unplayable);
        Ok(StretchRanking {
            stretch,
            part,
            takes,
            note: String::new(),
        })
    }

    /// Each of `ranked`'s takes with its marks for what `listen` counts, and
    /// the score they come to, best first.
    fn marked(&self, takes: &Takes<'_>, ranked: StretchRanking, listen: &Listening) -> Result<Vec<(TakeRank, Marks, f64)>, RequestError> {
        let stretch = ranked.stretch;
        let hears = listen.pitch > 0.0 || listen.level > 0.0;
        let mut heard = Vec::new();
        for take in &ranked.takes {
            let lanes = takes.0.get(take.take.0.as_str()).filter(|_| hears && !take.unplayable);
            let (mut power, mut frames, mut notes) = (0.0, 0_usize, Vec::new());
            for (_, items) in lanes.into_iter().flatten() {
                let sound = audio::hear(&self.media, items, (stretch.start, stretch.end))?;
                if listen.level > 0.0 {
                    power += sound.samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>();
                    frames = frames.max(sound.samples.len());
                }
                if listen.pitch > 0.0 {
                    notes.extend(notes_of(&sound));
                }
            }
            let level = (power > 0.0).then(|| 10.0 * (power / frames as f64).log10());
            heard.push((level, in_tune(&notes)));
        }
        let mut levels: Vec<f64> = heard.iter().filter_map(|(level, _)| *level).collect();
        levels.sort_by(f64::total_cmp);
        let usual = levels.get(levels.len() / 2).zip(levels.get(levels.len().saturating_sub(1) / 2));
        let usual = usual.map(|(a, b)| f64::midpoint(*a, *b));
        let mut marked: Vec<_> = ranked
            .takes
            .into_iter()
            .zip(heard)
            .map(|(take, (level, pitch))| {
                let marks = Marks {
                    timing: (listen.timing > 0.0).then_some(take.score),
                    pitch,
                    level: level
                        .zip(usual)
                        .map(|(level, usual)| 1.0 - ((level - usual).abs() / FAR_DB).min(1.0)),
                    rating: (listen.rating > 0.0).then(|| match take.rating {
                        0 => UNRATED,
                        down if down < 0 => 0.0,
                        stars => f64::from(stars) / 5.0,
                    }),
                };
                let score = listen.score(&marks);
                (take, marks, score)
            })
            .collect();
        // As they were ranked where they score alike.
        marked.sort_by(|(a, _, one), (b, _, other)| a.unplayable.cmp(&b.unplayable).then(other.total_cmp(one)));
        Ok(marked)
    }

    /// The song's phrases over `stretches` (none: the whole song).
    fn phrases(song: &Song, members: &[Member], stretches: &[Stretch], bars: f64) -> Vec<(f64, f64)> {
        let bar = |at: f64| {
            let b = song.tempo.bar_at(time::Seconds(at));
            f64::from(b.bar) + (f64::from(b.beat) - 1.0 + b.fraction) / 4.0
        };
        let mut sections: Vec<comping_dsp::Section> = song
            .sections
            .iter()
            .map(|s| comping_dsp::Section {
                start: s.span.from,
                end: s.span.to,
                bars: (bar(s.span.to) - bar(s.span.from)).round().max(1.0) as u32,
            })
            .collect();
        // Imported takes can have no arrangement sections. In that case
        // bound the proposal by this part, not every other track in the song.
        if sections.is_empty() {
            let (start, end) = members
                .iter()
                .flat_map(|member| song.items.on(member.track))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), item| {
                    (a.min(item.position), b.max(item.end()))
                });
            if start < end {
                sections.push(comping_dsp::Section {
                    start,
                    end,
                    bars: (bar(end) - bar(start)).round().max(1.0) as u32,
                });
            }
        }
        let spans: Vec<(f64, f64)> = if stretches.is_empty() {
            sections
                .first()
                .zip(sections.last())
                .map(|(a, b)| (a.start, b.end))
                .into_iter()
                .collect()
        } else {
            stretches.iter().map(|s| (s.start, s.end)).collect()
        };
        spans
            .into_iter()
            .flat_map(|span| comping_dsp::phrases(&sections, span, bars))
            .collect()
    }

    /// The comping actions that comp `start..end` from `take` on every
    /// track of the group: its active comp (one made first where there's
    /// none) given an area of the take's lane. With `auto`, a new comp named
    /// [`AUTO_COMP`] instead (a copy of the active comp, or one made from
    /// the lane that plays), chosen; the active comp is left as it was.
    fn comp_actions(song: &Song, members: &[Member], choices: &[BestCompChoice], auto: bool) -> Vec<(TrackId, CompingAction)> {
        let mut out = Vec::new();
        for member in members {
            let Some(comping) = song.lanes.get(&member.track) else { continue };
            let comp = match comping.active() {
                Some(Choice::Comp(id)) if !auto => id,
                active => {
                    let id = CompId(comping.comps().iter().map(|c| c.id.0).max().map_or(1, |m| m + 1));
                    let name = if auto { comping.unused_comp_name(AUTO_COMP) } else { "Comp".into() };
                    if let Some(Choice::Comp(playing)) = active {
                        out.push((
                            member.track,
                            CompingAction::DuplicateComp {
                                id: playing,
                                new_id: id,
                                name,
                            },
                        ));
                    } else {
                        out.push((member.track, CompingAction::CreateComp { id, name }));
                    }
                    // A new comp plays only what it's given: the whole song from the lane that plays now first.
                    if let Some(Choice::Lane(lane)) = active {
                        let (start, end) = song
                            .items
                            .on(member.track)
                            .map(|i| (i.position, i.end()))
                            .fold((f64::INFINITY, 0.0_f64), |(a, b), (c, d)| (a.min(c), b.max(d)));
                        if start < end {
                            out.push((
                                member.track,
                                CompingAction::CompWholeLane {
                                    comp: id,
                                    lane,
                                    start,
                                    end,
                                },
                            ));
                        }
                    }
                    id
                }
            };
            for choice in choices {
                let Some(lane) = member.lanes.get(&choice.take.0) else { continue };
                out.push((
                    member.track,
                    CompingAction::AddCompArea {
                        comp,
                        area: Area {
                            start: choice.stretch.start,
                            end: choice.stretch.end,
                            lane: *lane,
                            fade_in: COMP_FADE,
                            fade_out: COMP_FADE,
                        },
                    },
                ));
            }
        }
        out
    }

    /// Answer a comp analysis against `song`, for the group `folder` (none:
    /// see [`members`]) and its holds.
    ///
    /// # Errors
    ///
    /// Media that can't be read; asked to stop.
    pub fn analyse_comps(
        &self,
        song: &Song,
        folder: Option<TrackId>,
        holds: Option<&CompHolds>,
        action: &CompAnalysisAction,
    ) -> Result<CompAnalysis, RequestError> {
        let members = members(song, folder);
        // How much there is to hear of so many stretches: every lane there.
        let work = |what: &str, takes: &Takes<'_>, stretches: usize| {
            let of = folder.and_then(|folder| song.tracks.get(folder));
            let label = of.map_or_else(|| what.to_owned(), |folder| format!("{what}, {}", folder.name));
            Work::start(self.jobs.as_ref(), label, (takes.lanes() * stretches) as u64)
        };
        match action {
            CompAnalysisAction::RankTakes { stretches } => {
                let takes = Takes::of(song, &members);
                let mut work = work("Comparing takes", &takes, stretches.len());
                let stretches = stretches
                    .iter()
                    .map(|s| self.ranking(song, (&members, &takes), holds, *s, &mut work))
                    .collect::<Result<_, _>>()?;
                work.goes_on()?;
                Ok(CompAnalysis {
                    answer: CompAnalysisAnswer::Ranking { stretches },
                    actions: Vec::new(),
                })
            }
            CompAnalysisAction::ProposeBestComp {
                stretches,
                phrase_bars,
                auto,
                listen,
            } => {
                let phrases = Self::phrases(song, &members, stretches, *phrase_bars);
                let takes = Takes::of(song, &members);
                let mut work = work("Best comp", &takes, phrases.len());
                let held = holds.map_or_else(|| phrases.clone(), |h| h.outside(&phrases));
                let main = holds.and_then(|h| h.main()).map(|t| t.0.clone());
                let mut attacks = Vec::new();
                let mut picks = Vec::new();
                let mut reasons = Vec::new();
                for (start, end) in &phrases {
                    let stretch = Stretch { start: *start, end: *end };
                    let ranking = self.ranking(song, (&members, &takes), holds, stretch, &mut work)?;
                    attacks.extend(ranking.takes.iter().flat_map(|t| t.played.iter().map(|h| h.at)));
                    if !held.iter().any(|(a, b)| a <= start && end <= b) {
                        continue;
                    }
                    let current = ranking.takes.iter().find(|t| t.current).map(|t| t.take.0.clone());
                    let mut marked = self.marked(&takes, ranking, listen)?;
                    // A take with no strokes there says nothing of its timing;
                    // a held note still has a pitch and a level.
                    marked.retain(|(t, marks, _)| !t.unplayable && (!t.empty || marks.pitch.is_some() || marks.level.is_some()));
                    let judged: Vec<comping_dsp::Judged<'_>> = marked
                        .iter()
                        .map(|(t, _, score)| comping_dsp::Judged {
                            take: &t.take.0,
                            score: *score,
                            similar: t.similar,
                        })
                        .collect();
                    if let Some(best) = comping_dsp::stay_or_leave(&judged, main.as_deref()) {
                        reasons.push(reason(stretch, best.take, main.as_deref(), &marked));
                        picks.push((
                            stretch,
                            Take(best.take.to_string()),
                            best.score,
                            current.as_deref() == Some(best.take),
                        ));
                    }
                }
                // Asked to stop while the last of them was heard.
                work.goes_on()?;
                attacks.sort_by(f64::total_cmp);
                // Seams where two picks meet, moved clear of every take's hits.
                let spans: Vec<(f64, f64)> = picks.iter().map(|(s, ..)| (s.start, s.end)).collect();
                let cleared = comping_dsp::clear_of_hits(&spans, &attacks);
                let choices: Vec<BestCompChoice> = picks
                    .iter()
                    .zip(cleared)
                    .filter(|((.., playing), _)| !playing)
                    .map(|((_, take, score, _), (start, end))| BestCompChoice {
                        stretch: Stretch { start, end },
                        take: take.clone(),
                        score: *score,
                    })
                    .collect();
                let choices = if let [member] = members.as_slice() {
                    choices
                        .into_iter()
                        .flat_map(|choice| {
                            let lane = member.lanes[&choice.take.0];
                            recorded_parts(song, member.track, lane, choice.stretch)
                                .into_iter()
                                .map(move |stretch| BestCompChoice { stretch, ..choice.clone() })
                        })
                        .collect()
                } else {
                    choices
                };
                Ok(CompAnalysis {
                    actions: Self::comp_actions(song, &members, &choices, *auto),
                    answer: CompAnalysisAnswer::Best {
                        phrases: phrases.len() as u32,
                        choices,
                        reasons,
                    },
                })
            }
            CompAnalysisAction::TrimSeam { at, before_ms } => self.trim_seam(song, &members, *at, *before_ms),
            CompAnalysisAction::SurveySeams { start, end } => {
                let Some(first) = members.first() else {
                    return Ok(CompAnalysis {
                        answer: CompAnalysisAnswer::Seams { seams: Vec::new() },
                        actions: Vec::new(),
                    });
                };
                let comping = song.lanes.get(&first.track).cloned().unwrap_or_default();
                let areas = comping.active_comp().map(|c| c.areas.clone()).unwrap_or_default();
                let span = (start.unwrap_or(f64::NEG_INFINITY), end.unwrap_or(f64::INFINITY));
                let name = |lane: LaneId| {
                    first
                        .lanes
                        .iter()
                        .find(|(_, l)| **l == lane)
                        .map_or_else(|| format!("lane {}", lane.0), |(n, _)| n.clone())
                };
                let mut seams = Vec::new();
                let mut actions = Vec::new();
                for (at, before, after) in comping_dsp::seams(&areas, span) {
                    let window = (at - 0.1, at + 0.1);
                    let mut heard_tracks = Vec::new();
                    for member in &members {
                        let (Some(b), Some(a)) = (member.lanes.get(&name(before)), member.lanes.get(&name(after))) else {
                            continue;
                        };
                        let out = audio::hear(&self.media, &audio::chosen(song, &song.on_lane(member.track, Some(*b))), window)?;
                        let incoming = audio::hear(&self.media, &audio::chosen(song, &song.on_lane(member.track, Some(*a))), window)?;
                        heard_tracks.push((out, incoming));
                    }
                    let sources: Vec<quantize_dsp::seam::Source<'_>> = heard_tracks
                        .iter()
                        .map(|(out, incoming)| quantize_dsp::seam::Source {
                            out: &out.samples,
                            incoming: &incoming.samples,
                        })
                        .collect();
                    let rate = heard_tracks.first().map_or(audio::SILENT_RATE, |(o, _)| o.rate);
                    let here = quantize_dsp::seam::heard_at(&sources, rate, 0.1);
                    let candidates: Vec<f64> = (0..=100).map(|k| 0.05 + f64::from(k) * 0.001).collect();
                    let best = quantize_dsp::seam::best(&sources, rate, &candidates, (0.1, 0.05));
                    let (best_at, heard_best) = best.map_or((at, here), |s| (window.0 + s.at, s.heard));
                    let moves = comping_dsp::moves(at, here, best_at, heard_best);
                    if moves {
                        actions.extend(seam_moved(song, &members, at, best_at));
                    }
                    seams.push(SeamSurvey {
                        at,
                        before: Take(name(before)),
                        after: Take(name(after)),
                        heard: here,
                        best_at,
                        heard_best,
                        moves,
                    });
                }
                Ok(CompAnalysis {
                    answer: CompAnalysisAnswer::Seams { seams },
                    actions,
                })
            }
        }
    }

    /// The comp's seam nearest `at` (within [`TRIM_SEAM_REACH`]) moved to
    /// `before_ms` ahead of the first attack near it in either take, on
    /// every track of the group, crossfaded over `before_ms`.
    fn trim_seam(&self, song: &Song, members: &[Member], at: f64, before_ms: f64) -> Result<CompAnalysis, RequestError> {
        let none = || CompAnalysis {
            answer: CompAnalysisAnswer::Trimmed { seam: None },
            actions: Vec::new(),
        };
        let Some(first) = members.first() else { return Ok(none()) };
        let comping = song.lanes.get(&first.track).cloned().unwrap_or_default();
        let Some(comp) = comping.active_comp() else { return Ok(none()) };
        let seam = comping_dsp::seams(&comp.areas, (at - TRIM_SEAM_REACH, at + TRIM_SEAM_REACH))
            .into_iter()
            .min_by(|a, b| (a.0 - at).abs().total_cmp(&(b.0 - at).abs()));
        let Some((seam, before, after)) = seam else { return Ok(none()) };
        let name = |lane: LaneId| {
            first
                .lanes
                .iter()
                .find(|(_, l)| **l == lane)
                .map_or_else(|| format!("lane {}", lane.0), |(n, _)| n.clone())
        };
        let (before, after) = (name(before), name(after));
        // The first attack near the seam, in either take, on any track.
        let window = (seam - TRIM_ATTACK_REACH, seam + TRIM_ATTACK_REACH);
        let mut attack: Option<f64> = None;
        for member in members {
            for take in [&before, &after] {
                let Some(lane) = member.lanes.get(take) else { continue };
                let heard = audio::hear(&self.media, &audio::chosen(song, &song.on_lane(member.track, Some(*lane))), window)?;
                for found in gate(&heard.samples, heard.rate, &GATE) {
                    let t = heard.time(found);
                    attack = Some(attack.map_or(t, |a| a.min(t)));
                }
            }
        }
        let Some(attack) = attack else { return Ok(none()) };
        let fade = before_ms / 1000.0;
        let to = attack - fade;
        let mut actions = Vec::new();
        for member in members {
            let Some(comping) = song.lanes.get(&member.track) else { continue };
            let Some(comp) = comping.active_comp() else { continue };
            let Some(k) = before_seam(comp, seam) else { continue };
            let index = u32::try_from(k).unwrap_or(u32::MAX);
            let (left, right) = (&comp.areas[k], &comp.areas[k + 1]);
            actions.push((
                member.track,
                CompingAction::MoveCompAreaEdge {
                    comp: comp.id,
                    index,
                    edge: Edge::End,
                    to,
                },
            ));
            actions.push((
                member.track,
                CompingAction::SetCompAreaFades {
                    comp: comp.id,
                    index,
                    fade_in: left.fade_in,
                    fade_out: fade,
                },
            ));
            actions.push((
                member.track,
                CompingAction::SetCompAreaFades {
                    comp: comp.id,
                    index: index + 1,
                    fade_in: fade,
                    fade_out: right.fade_out,
                },
            ));
        }
        Ok(CompAnalysis {
            answer: CompAnalysisAnswer::Trimmed {
                seam: Some(SeamTrim {
                    at: seam,
                    to,
                    attack,
                    before: Take(before),
                    after: Take(after),
                }),
            },
            actions,
        })
    }
}

#[test]
fn a_slice_visits_only_its_recording_including_original_takes_in_document_order() {
    let data = |name: String| item::KindData::from([(SOURCE.to_owned(), item::KindValue::Text(name))]);
    let originals: Vec<_> = (1..=1000)
        .map(|id| {
            let mut item = Item::new(ItemId(id), TrackId(1), "audio", 0., 3.);
            item.data = data(format!("{id}.wav"));
            if id == 4 || id == 8 {
                item.takes.push(item::Take::new(LaneId(2), 0., data("shared.wav".into())));
            }
            item
        })
        .collect();
    let mut recordings = Recordings::default();
    for item in &originals {
        recordings.add(item, &item.data);
        for take in &item.takes {
            recordings.add(item, &take.data);
        }
    }
    let mut piece = Item::new(ItemId(1001), TrackId(1), "audio", 1., 1.);
    piece.data = data("shared.wav".into());
    assert_eq!(recordings.candidates(&piece).count(), 2);
    assert_eq!(older(&recordings, &piece).unwrap().from, ItemId(4));
    piece.data = data("1000.wav".into());
    assert_eq!(recordings.candidates(&piece).count(), 1);
    assert_eq!(older(&recordings, &piece).unwrap().from, ItemId(1000));
    piece.track = TrackId(2);
    assert_eq!(recordings.candidates(&piece).count(), 0);
}
