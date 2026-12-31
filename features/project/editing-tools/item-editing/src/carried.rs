//! What goes with items when time is taken out or put in: their tracks'
//! automation, and, across the whole song, its markers and regions, its key
//! changes and its tempo.

use alloc::vec::Vec;

use automation::{
    Automation, AutomationAction, AutomationItem, AutomationItemAction, AutomationItemId, AutomationItems, Carried, EnvelopeId,
    EnvelopeTime, ModeOwner, Span,
};
use item::{Item, ItemAction, Items};
use marker::MarkerAction;
use parameters::Holder;
use project::{ProjectAction, ProjectState};
use song_key::{KeyChange, SongKeyAction};
use tempo_map::{TempoAction, TempoMap};
use time::Seconds;
use timebase::Timebase;
use track::TrackId;

use crate::edited::SHORTEST;

/// Every track of the song: its markers go too.
#[must_use]
pub fn whole(project: &ProjectState, tracks: &[TrackId]) -> bool {
    project.tracks.all().iter().all(|track| tracks.contains(&track.id))
}

/// `at` seconds as `time` counts it.
fn counted(project: &ProjectState, time: EnvelopeTime, at: f64) -> f64 {
    match time {
        EnvelopeTime::Seconds => at,
        EnvelopeTime::Beats => project.tempo.beats_at(Seconds(at)).0,
    }
}

/// The envelopes that go with `tracks`: theirs, their effects' and sends', and with the whole song the
/// master's too. A section's own levels go with the song only, as its sections do.
fn envelopes<'a>(project: &'a ProjectState, tracks: &'a [TrackId], every: bool) -> impl Iterator<Item = &'a automation::Envelope> + 'a {
    project
        .automation
        .envelopes()
        .iter()
        .filter(move |envelope| match project.sections_ride(envelope) {
            Some(_) => every,
            None => !project.automation.leave_points,
        })
        .filter(
            move |envelope| match (&envelope.target.holder, project.mode_owner(&envelope.target)) {
                // Its times count from its item, which carries it.
                (Holder::Item(_) | Holder::Take { .. }, _) => false,
                (Holder::Slot(block), _) if on_item(project, *block) => false,
                (_, Some(ModeOwner::Track(track))) => tracks.contains(&track),
                _ => every,
            },
        )
}

/// The parts of a ride over sections, at `held` now.
fn carried(id: EnvelopeId, held: Vec<automation::Held>) -> ProjectAction {
    let rides = alloc::vec![Carried { id, held }];
    AutomationAction::CarryOver { rides }.into()
}

/// Whether effect `block` is in an item's own chain.
pub(crate) fn on_item(project: &ProjectState, block: u64) -> bool {
    matches!(project.effects.block(block), Some((effect_chains::Owner::Item(_), ..)))
}

/// The stretches `taken` (in order, apart) gone from `tracks`, and closed up.
/// `items` as the edit leaves them.
#[must_use]
pub fn closed(project: &ProjectState, tracks: &[TrackId], taken: &[(f64, f64)], items: &Items, carry_song: bool) -> Vec<ProjectAction> {
    let mut out: Vec<ProjectAction> = Vec::new();
    let mut placed = Placed::of(project);
    for envelope in envelopes(project, tracks, carry_song && whole(project, tracks)) {
        if let Some(mut parts) = project.sections_ride(envelope) {
            for (from, to) in taken.iter().rev() {
                parts.cut(Span { from: *from, to: *to }, true);
            }
            out.push(carried(envelope.id, parts.held));
            continue;
        }
        // The last first: each leaves the ones before it where they were.
        for (start, end) in taken.iter().rev() {
            let span = Span {
                from: counted(project, envelope.time, *start),
                to: counted(project, envelope.time, *end),
            };
            let id = envelope.id;
            out.push(AutomationAction::CutSpan { id, span, close: true }.into());
            placed.close(id, span);
        }
    }
    out.extend(placed.actions);
    if carry_song && whole(project, tracks) {
        let to = |at: f64| at - taken.iter().map(|(start, end)| (at.min(*end) - start).max(0.0)).sum::<f64>();
        out.extend(marks(project, &to));
        out.extend(project.placed_snapshots_at(|at| Some(to(at))).into_iter().map(ProjectAction::from));
        out.extend(keys(project, &to));
        out.extend(tempo_as(project, items, &project.tempo.closed(taken)));
    }
    out
}

/// `seconds` put in at `at` on `tracks`. `items` as the edit leaves them.
#[must_use]
pub fn opened(project: &ProjectState, tracks: &[TrackId], at: f64, seconds: f64, items: &Items, carry_song: bool) -> Vec<ProjectAction> {
    let song = carry_song && whole(project, tracks);
    let map = song.then(|| project.tempo.opened(at, seconds));
    let now = map.as_ref().unwrap_or(&project.tempo);
    let mut out: Vec<ProjectAction> = Vec::new();
    let mut placed = Placed::of(project);
    for envelope in envelopes(project, tracks, carry_song && whole(project, tracks)) {
        let id = envelope.id;
        if let Some(mut parts) = project.sections_ride(envelope) {
            parts.shift(at, seconds);
            out.push(carried(id, parts.held));
            continue;
        }
        let from = counted(project, envelope.time, at);
        // As many beats as the room has.
        let by = match envelope.time {
            EnvelopeTime::Seconds => seconds,
            EnvelopeTime::Beats => now.beats_at(Seconds(at + seconds)).0 - from,
        };
        out.push(AutomationAction::ShiftSpan { id, from, by }.into());
        placed.open(id, from, by);
    }
    out.extend(placed.actions);
    if song {
        let to = |place: f64| if place >= at { place + seconds } else { place };
        out.extend(marks(project, &to));
        out.extend(project.placed_snapshots_at(|at| Some(to(at))).into_iter().map(ProjectAction::from));
        out.extend(keys(project, &to));
        out.extend(tempo_as(project, items, now));
    }
    out
}

/// The automation items as they stand after each action so far, and the
/// actions: placed by what their envelopes count.
struct Placed<'a> {
    automation: &'a Automation,
    items: AutomationItems,
    actions: Vec<ProjectAction>,
}

impl<'a> Placed<'a> {
    fn of(project: &'a ProjectState) -> Placed<'a> {
        Placed {
            automation: &project.automation,
            items: project.automation_items.clone(),
            actions: Vec::new(),
        }
    }

    /// Make one action. One that is refused leaves its item where it was.
    fn make(&mut self, action: AutomationItemAction) {
        if let Ok(items) = self.items.apply(self.automation, &action) {
            self.items = items;
            self.actions.push(action.into());
        }
    }

    fn on(&self, envelope: EnvelopeId) -> Vec<AutomationItem> {
        self.items.on(envelope).copied().collect()
    }

    /// The items of `envelope` over `at` cut there.
    fn split(&mut self, envelope: EnvelopeId, at: f64) {
        for AutomationItem { id, at: start, length, .. } in self.on(envelope) {
            if start < at - SHORTEST && start + length > at + SHORTEST {
                let last = self.items.items().iter().map(|item| item.id.0).max();
                let new_id = AutomationItemId(last.unwrap_or(0) + 1);
                self.make(AutomationItemAction::SplitAutomationItem { id, at, new_id });
            }
        }
    }

    /// What is in `span` of `envelope` gone, and what follows it closed up.
    fn close(&mut self, envelope: EnvelopeId, span: Span) {
        self.split(envelope, span.to);
        self.split(envelope, span.from);
        for item in self.on(envelope) {
            let (id, middle) = (item.id, item.at + item.length / 2.0);
            if middle > span.to {
                let at = item.at - (span.to - span.from);
                self.make(AutomationItemAction::MoveAutomationItem { id, at });
            } else if middle > span.from {
                self.make(AutomationItemAction::RemoveAutomationItem { id });
            }
        }
    }

    /// What is from `from` on in `envelope` as much as `by` later.
    fn open(&mut self, envelope: EnvelopeId, from: f64, by: f64) {
        self.split(envelope, from);
        for item in self.on(envelope) {
            if item.at + item.length / 2.0 > from {
                let (id, at) = (item.id, item.at + by);
                self.make(AutomationItemAction::MoveAutomationItem { id, at });
            }
        }
    }
}

/// Every key change taken where `to` says. Of those that come together, in
/// a stretch that's gone, the last is the key of what follows.
fn keys(project: &ProjectState, to: &dyn Fn(f64) -> f64) -> Vec<ProjectAction> {
    let was = project.key.changes();
    let mut now: Vec<KeyChange> = Vec::new();
    for change in was {
        let at = to(change.at);
        match now.last_mut() {
            Some(last) if at - last.at < SHORTEST => last.key = change.key,
            _ => now.push(KeyChange { at, key: change.key }),
        }
    }
    let gone = was.iter().filter(|change| !now.iter().any(|there| there.at == change.at));
    let gone = gone.map(|change| SongKeyAction::RemoveKeyChange { at: change.at });
    let set = now.iter().filter(|change| !was.contains(change));
    let set = set.map(|change| SongKeyAction::SetKeyChange { change: *change });
    gone.chain(set).map(ProjectAction::from).collect()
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
        if end - start < SHORTEST {
            return Some(MarkerAction::RemoveRegion { id: region.id });
        }
        ((start, end) != (region.start, region.end)).then_some(MarkerAction::SetRegionBounds { id: region.id, start, end })
    });
    markers.chain(regions).map(ProjectAction::from).collect()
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
