//! What goes with items when time is taken out or put in: their tracks'
//! automation, and, across the whole song, its markers and regions and its
//! tempo changes.

use alloc::vec::Vec;

use automation::{AutomationAction, EnvelopeTime, ModeOwner, Span};
use item::{Item, ItemAction, Items};
use marker::MarkerAction;
use parameters::Holder;
use project::{ProjectAction, ProjectState};
use tempo_map::{TempoAction, TempoMap};
use time::Seconds;
use timebase::Timebase;
use track::TrackId;

/// Every track of the song: its markers go too.
#[must_use]
pub fn whole(project: &ProjectState, tracks: &[TrackId]) -> bool {
    project.tracks.all().iter().all(|track| tracks.contains(&track.id))
}

/// `at` seconds as `time` counts it.
fn counted(tempo: &TempoMap, time: EnvelopeTime, at: f64) -> f64 {
    match time {
        EnvelopeTime::Seconds => at,
        EnvelopeTime::Beats => tempo.beats_at(Seconds(at)).0,
    }
}

/// The envelopes that go with `tracks`: theirs, their effects' and sends', and with the whole song the
/// master's too.
fn envelopes<'a>(project: &'a ProjectState, tracks: &'a [TrackId]) -> impl Iterator<Item = &'a automation::Envelope> + 'a {
    let every = whole(project, tracks);
    project.automation.envelopes().iter().filter(
        move |envelope| match (&envelope.target.holder, project.mode_owner(&envelope.target)) {
            // Its times count from its item, which carries it.
            (Holder::Item(_) | Holder::Take { .. }, _) => false,
            (Holder::Slot(block), _) if on_item(project, *block) => false,
            (_, Some(ModeOwner::Track(track))) => tracks.contains(&track),
            _ => every,
        },
    )
}

/// Whether effect `block` is in an item's own chain.
pub(crate) fn on_item(project: &ProjectState, block: u64) -> bool {
    matches!(project.effects.block(block), Some((effect_chains::Owner::Item(_), ..)))
}

/// The stretches `taken` (in order, apart) gone from `tracks`, and closed up.
#[must_use]
pub fn closed(project: &ProjectState, tracks: &[TrackId], taken: &[(f64, f64)], items: &Items) -> Vec<ProjectAction> {
    // The last first: each leaves the ones before it where they were.
    let mut out: Vec<ProjectAction> = envelopes(project, tracks)
        .flat_map(|envelope| {
            taken.iter().rev().map(|(start, end)| {
                let span = Span {
                    from: counted(&project.tempo, envelope.time, *start),
                    to: counted(&project.tempo, envelope.time, *end),
                };
                AutomationAction::CutSpan {
                    id: envelope.id,
                    span,
                    close: true,
                }
                .into()
            })
        })
        .collect();
    if whole(project, tracks) {
        let to = |at: f64| at - taken.iter().map(|(start, end)| (at.min(*end) - start).max(0.0)).sum::<f64>();
        out.extend(marks(project, &to));
        out.extend(tempo_as(project, items, &project.tempo.closed(taken)));
    }
    out
}

/// `seconds` put in at `at` on `tracks`.
#[must_use]
pub fn opened(project: &ProjectState, tracks: &[TrackId], at: f64, seconds: f64, items: &Items) -> Vec<ProjectAction> {
    let whole = whole(project, tracks);
    let tempo = if whole {
        project.tempo.opened(at, seconds)
    } else {
        project.tempo.clone()
    };
    let mut out: Vec<ProjectAction> = envelopes(project, tracks)
        .map(|envelope| {
            let from = counted(&tempo, envelope.time, at);
            let by = counted(&tempo, envelope.time, at + seconds) - from;
            AutomationAction::ShiftSpan { id: envelope.id, from, by }.into()
        })
        .collect();
    if whole {
        out.extend(marks(project, &|place| if place >= at { place + seconds } else { place }));
        out.extend(tempo_as(project, items, &tempo));
    }
    out
}

/// The tempo map `now`, with `items` left where the edit put them: each that
/// keeps its beats is counted in time meanwhile, and then has the beats
/// where it is.
fn tempo_as(project: &ProjectState, items: &Items, now: &TempoMap) -> Vec<ProjectAction> {
    if *now == project.tempo {
        return Vec::new();
    }
    let on_beats: Vec<&Item> = items
        .all()
        .iter()
        .filter(|item| project.timebases.resolve(item.timebase, item.track).follows_beats())
        .collect();
    let timebase = |id, timebase| ProjectAction::from(ItemAction::SetItemTimebase { id, timebase });
    let lock = |locked| {
        let held = on_beats.iter().filter(|item| item.locked);
        held.map(move |item| ProjectAction::from(ItemAction::SetItemLock { id: item.id, locked }))
    };
    let map = TempoAction::ReplaceTempoMap {
        bpm: now.bpm,
        signature: now.signature,
        points: now.points().to_vec(),
    };
    lock(false)
        .chain(on_beats.iter().map(|item| timebase(item.id, Some(Timebase::Time))))
        .chain([map.into()])
        .chain(on_beats.iter().map(|item| timebase(item.id, item.timebase)))
        .chain(lock(true))
        .collect()
}

/// Every marker and region taken where `to` says; a region left with no
/// length goes.
fn marks(project: &ProjectState, to: &dyn Fn(f64) -> f64) -> Vec<ProjectAction> {
    let markers = project.marks.markers().iter().filter_map(|marker| {
        let at = to(marker.at);
        (at != marker.at).then_some(MarkerAction::MoveMarker { id: marker.id, at })
    });
    let regions = project.marks.regions().iter().filter_map(|region| {
        let (start, end) = (to(region.start), to(region.end));
        if end - start < crate::edited::SHORTEST {
            return Some(MarkerAction::RemoveRegion { id: region.id });
        }
        ((start, end) != (region.start, region.end)).then_some(MarkerAction::SetRegionBounds { id: region.id, start, end })
    });
    markers.chain(regions).map(ProjectAction::from).collect()
}
