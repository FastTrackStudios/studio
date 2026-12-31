//! A track's fixed lanes and comps as REAPER 7 keeps them, as the import
//! (`rpp-to-project`'s `carry::lanes`) reads them back:
//!
//! - `FREEMODE 2` and `FIXEDLANES`: the track's items are in fixed lanes
//!   (big lanes, empty ones at the bottom removed: what REAPER gives a
//!   track; how they're shown isn't kept);
//! - `LANESOLO`: the lane that plays, a bit for each lane;
//! - `LANEREC`: the lane new recordings land on;
//! - `LANENAME`: every lane's name, from the top;
//! - `ITEMLANES` and a `LINKEDLANE` line for each area of each comp: from
//!   where to where its lane sounds, from which lane it's taken, onto the
//!   comp lane named as the comp, and its crossfades;
//! - each item's lane, its `YPOS` (its lane's top and height, as fractions
//!   of the track's).
//!
//! REAPER plays the items on the playing lane: its comp lane holds the
//! items REAPER cut from the areas, read as items on that lane. A comp
//! chosen to play rather than a lane (one made here) is laid out so first
//! ([`laid_out`]), and an item that plays another of its takes, or a comp
//! of them, is written as what it plays. A comp that doesn't play and no
//! lane is named as has no such form, and is listed; with no choice at all
//! the track's lanes aren't written, and what is on them, silent here, is
//! written muted.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use automation::{AutomationAction, Envelope, EnvelopeId, EnvelopeTime, Target};
use comping::{Choice, CompId, Comping, CompingAction, Lane, LaneId};
use item::{Item, ItemAction, ItemId};
use project::lanes::{LaneAction, Owner};
use project::{ProjectAction, ProjectState};
use track::TrackId;

/// Track `track`'s comping, if it has one REAPER's lines can hold.
fn writable(project: &ProjectState, track: TrackId) -> Option<&Comping> {
    let comping = project.compings.get(Owner::Track(track))?;
    let playing = matches!(comping.active(), Some(Choice::Lane(_)));
    (playing && !comping.lanes().is_empty() && comping.lanes().len() <= MOST_LANES).then_some(comping)
}

/// The most lanes REAPER's lines hold.
const MOST_LANES: usize = 64;

/// `project` with every kit playing its edit: one heard as it was recorded is
/// only being compared.
pub(crate) fn not_compared(project: &ProjectState) -> Cow<'_, ProjectState> {
    let mut out = Cow::Borrowed(project);
    run(
        &mut out,
        &project
            .no_longer_compared()
            .into_iter()
            .map(ProjectAction::from)
            .collect::<Vec<_>>(),
    );
    out
}

/// `project` as REAPER can play it: every item that plays another take than
/// its own content, or a comp of them, made what it plays; every comp that
/// plays a lane of its own with the items it comes to, playing; an item on
/// no lane, which always sounds, on the lane that plays; and what is on
/// lanes that can't be written, or with nothing chosen, muted where it is
/// silent here.
pub(crate) fn laid_out(project: &ProjectState) -> Cow<'_, ProjectState> {
    let mut out = Cow::Borrowed(project);
    let mut new = New::of(project);
    let rides = Rides::of(project);
    let mut takes: Vec<ProjectAction> = Vec::new();
    for item in project.items.all().iter().filter(|item| item.kind == audio_item::KIND) {
        let Some(comping) = project.compings.get(Owner::Item(item.id)) else {
            continue;
        };
        // A lock isn't written, and would refuse this.
        if item.locked {
            takes.push(unlock(item.id));
        }
        takes.push(ItemAction::RemoveItem { id: item.id }.into());
        for (n, (take, piece)) in audio_item::comp::pieces_by_take(item, comping).into_iter().enumerate() {
            let id = if n == 0 { item.id } else { new.item() };
            takes.extend(new.piece(project, &rides, item, Some(take), Item { id, ..piece }));
        }
    }
    run(&mut out, &takes);
    let taken = out.clone();
    let rides = Rides::of(&taken);
    for owned in taken.compings.all() {
        let Owner::Track(track) = owned.owner else { continue };
        let actions = track_laid_out(&taken, &rides, track, &owned.comping, &mut new);
        run(&mut out, &actions);
    }
    out
}

/// An item's takes, when one of them plays whole.
pub(crate) struct Takes<'p> {
    pub item: &'p Item,
    /// Every take's lane, in order.
    pub lanes: &'p [Lane],
    pub playing: LaneId,
}

/// Audio item `id`'s takes, when REAPER can hold them beside the one that
/// plays: it plays whole (a comp is written as its pieces), and forwards (a
/// section turned round is only read as the take that plays).
pub(crate) fn takes(project: &ProjectState, id: ItemId) -> Option<Takes<'_>> {
    let item = project
        .items
        .get(id)
        .filter(|item| item.kind == audio_item::KIND && !item.reversed)?;
    let comping = project.compings.get(Owner::Item(id))?;
    let Some(Choice::Lane(playing)) = comping.active() else {
        return None;
    };
    let several = comping.lanes().len() > 1 && comping.comps().is_empty();
    // The take that plays is written from what it plays.
    let heard = audio_item::AudioItem::from_data(item.content(playing).1).is_some();
    (several && heard && comping.lane_index(playing).is_some()).then(|| Takes {
        item,
        lanes: comping.lanes(),
        playing,
    })
}

/// `actions` done to `project`; refused, it stays as it was, and only what
/// they were for is written otherwise.
fn run(project: &mut Cow<'_, ProjectState>, actions: &[ProjectAction]) {
    if actions.is_empty() {
        return;
    }
    if let Ok(next) = project.apply_all(actions) {
        *project = Cow::Owned(next);
    }
}

fn unlock(id: ItemId) -> ProjectAction {
    ItemAction::SetItemLock { id, locked: false }.into()
}

/// What lays out `track`, whose lanes are `comping`.
fn track_laid_out(project: &ProjectState, rides: &Rides<'_>, track: TrackId, comping: &Comping, new: &mut New) -> Vec<ProjectAction> {
    let on = |action| {
        let owner = Owner::Track(track);
        ProjectAction::Lanes(LaneAction { owner, action })
    };
    let on_lanes = || project.items.on(track).filter(|item| item.lane.is_some());
    let mut actions: Vec<ProjectAction> = Vec::new();
    let mut lanes = comping.lanes().len();
    let playing = match comping.active() {
        Some(Choice::Lane(lane)) => Some(lane),
        Some(Choice::Comp(id)) => {
            let lane = LaneId(comping.lanes().iter().map(|lane| lane.id.0).max().unwrap_or(0) + 1);
            let name = lane_name(comping, id);
            // The comp's areas are written onto the lane named as it is.
            actions.push(on(CompingAction::RenameComp { id, name: name.clone() }));
            actions.push(on(CompingAction::AddLane {
                lane: Lane::new(lane, name),
                at: None,
            }));
            for item in on_lanes().filter(|item| item.kind == audio_item::KIND) {
                let joined = audio_item::comp::joined(item, on_lanes().filter(|other| other.lane == item.lane && other.kind == item.kind));
                for piece in audio_item::comp::pieces_of(item, joined, comping) {
                    let laid = Item {
                        id: new.item(),
                        lane: Some(lane),
                        ..piece
                    };
                    actions.extend(new.piece(project, rides, item, None, laid));
                }
            }
            actions.push(on(CompingAction::PlayLane { lane }));
            lanes += 1;
            Some(lane)
        }
        None => None,
    };
    // Not written, every lane would sound.
    if playing.is_none() || lanes > MOST_LANES {
        let silent = on_lanes().filter(|item| item.lane != playing && !item.muted);
        actions.extend(silent.map(|item| ItemAction::SetItemMute { id: item.id, muted: true }.into()));
    }
    if playing.is_some() {
        for item in project.items.on(track).filter(|item| item.lane.is_none()) {
            let id = item.id;
            if item.locked {
                actions.push(unlock(id));
            }
            actions.push(ItemAction::SetItemLane { id, lane: playing }.into());
        }
    }
    actions
}

/// A name for the lane comp `id` is laid out on: its own, unless a lane or
/// another comp has it.
fn lane_name(comping: &Comping, id: CompId) -> String {
    let own = comping.comp(id).map_or("", |comp| comp.name.as_str());
    let taken = |name: &str| {
        name.is_empty() || comp_lane(comping, name).is_some() || comping.comps().iter().any(|comp| comp.id != id && comp.name == name)
    };
    if !taken(own) {
        return own.to_string();
    }
    let base = format!("{own} (comp)");
    let numbered = (2..).map(|n| format!("{base} {n}"));
    std::iter::once(base.trim().to_string())
        .chain(numbered)
        .find(|name| !taken(name))
        .expect("a number no lane has")
}

/// Every item's rides REAPER can hold and its takes' volumes, read once.
#[derive(Default)]
pub(crate) struct Rides<'p>(BTreeMap<ItemId, Vec<(Target, &'p Envelope)>>);

impl<'p> Rides<'p> {
    pub(crate) fn of(project: &'p ProjectState) -> Rides<'p> {
        let mut rides = Rides::default();
        for envelope in project.automation.envelopes() {
            if let Some(target) = Target::from_address(&envelope.target)
                && let Target::ItemVolume(item) | Target::ItemPan(item) | Target::ItemMute(item) | Target::TakeVolume { item, .. } = target
            {
                rides.0.entry(item).or_default().push((target, envelope));
            }
        }
        rides
    }

    fn on(&self, item: ItemId) -> &[(Target, &'p Envelope)] {
        self.0.get(&item).map_or(&[], Vec::as_slice)
    }

    /// The volume ride of `item`'s take `lane` that is heard, when it can be
    /// written as the item's own: the item has none that plays besides.
    fn take_volume(&self, item: ItemId, lane: LaneId) -> Option<&'p Envelope> {
        let on = self.on(item);
        if on
            .iter()
            .any(|(target, ride)| matches!(target, Target::ItemVolume(_)) && !ride.bypassed)
        {
            return None;
        }
        on.iter()
            .find(|(target, ride)| *target == Target::TakeVolume { item, lane } && !ride.bypassed)
            .map(|(_, ride)| *ride)
    }

    /// Whether `envelope`, a take's volume ride, is written as its item's
    /// own: its take plays, and nothing else rides the item's volume.
    pub(crate) fn written_as_the_items(&self, project: &ProjectState, envelope: &Envelope) -> bool {
        let Some(Target::TakeVolume { item, lane }) = Target::from_address(&envelope.target) else {
            return false;
        };
        let plays = project
            .compings
            .get(Owner::Item(item))
            .is_some_and(|takes| takes.segments().iter().any(|segment| segment.lane == lane));
        let audio = || project.items.get(item).is_some_and(|item| item.kind == audio_item::KIND);
        plays && self.take_volume(item, lane).is_some_and(|ride| ride.id == envelope.id) && audio()
    }
}

/// The ids of what is made.
struct New {
    item: u64,
    envelope: u64,
}

impl New {
    fn of(project: &ProjectState) -> New {
        New {
            item: project.items.all().iter().map(|item| item.id.0).max().unwrap_or(0),
            envelope: project
                .automation
                .envelopes()
                .iter()
                .map(|envelope| envelope.id.0)
                .max()
                .unwrap_or(0),
        }
    }

    fn item(&mut self) -> ItemId {
        self.item += 1;
        ItemId(self.item)
    }

    /// `piece` of `item`, playing its take `take`, added with the item's
    /// rides REAPER can hold where they were (they are timed from its
    /// start), the take's volume ride as the item's when that is what plays.
    fn piece(&mut self, project: &ProjectState, rides: &Rides<'_>, item: &Item, take: Option<LaneId>, piece: Item) -> Vec<ProjectAction> {
        let later = piece.position - item.position;
        let mut envelopes: Vec<ProjectAction> = Vec::new();
        let taken = take.and_then(|lane| rides.take_volume(item.id, lane));
        let own = rides.on(item.id).iter().filter_map(|(target, ride)| {
            let target = match target {
                // The take's is written in its place.
                Target::ItemVolume(_) if taken.is_none() => Target::ItemVolume(piece.id),
                Target::ItemPan(_) => Target::ItemPan(piece.id),
                Target::ItemMute(_) => Target::ItemMute(piece.id),
                _ => return None,
            };
            Some((target, *ride))
        });
        for (target, ride) in own.chain(taken.map(|ride| (Target::ItemVolume(piece.id), ride))) {
            let mut points = automation::flatten_in_seconds(ride, &project.automation_items, &project.tempo);
            for point in &mut points {
                point.at -= later;
            }
            self.envelope += 1;
            let envelope = Envelope {
                id: EnvelopeId(self.envelope),
                target: target.address(),
                points,
                point_ids: Vec::new(),
                authors: BTreeMap::new(),
                time: EnvelopeTime::Seconds,
                ..ride.clone()
            };
            envelopes.push(AutomationAction::AddEnvelope { envelope }.into());
        }
        let mut out = vec![ItemAction::AddItem { item: piece }.into()];
        out.extend(envelopes);
        out
    }
}

/// The comp lane named `name`: the first lane so named.
fn comp_lane(comping: &Comping, name: &str) -> Option<usize> {
    comping.lanes().iter().position(|lane| lane.name == name)
}

/// Whether track `track` has lanes and comps that aren't written.
pub(crate) fn unwritten(project: &ProjectState, track: TrackId) -> bool {
    let Some(comping) = project.compings.get(Owner::Track(track)) else {
        return false;
    };
    let on_lanes = comping.comps().iter().all(|comp| comp_lane(comping, &comp.name).is_some());
    !on_lanes || writable(project, track).is_none()
}

/// Track `track`'s fixed-lane lines, after its strip; empty when it has
/// none written.
pub(crate) fn header(project: &ProjectState, track: TrackId) -> String {
    let Some(comping) = writable(project, track) else {
        return String::new();
    };
    let mut text = String::from("    FREEMODE 2\n    FIXEDLANES 9 0 0 0 0\n");
    if let Some(Choice::Lane(lane)) = comping.active()
        && let Some(index) = comping.lane_index(lane)
    {
        let mask = 1u64 << index;
        let _ = writeln!(text, "    LANESOLO {} {} 0 0 0 0 0 0", mask & 0xffff_ffff, mask >> 32);
    }
    let record = comping
        .record_lane()
        .and_then(|lane| comping.lane_index(lane))
        .map_or(-1, |index| index as i64);
    let _ = writeln!(text, "    LANEREC {record} -1 -1 0");
    let names: Vec<String> = comping.lanes().iter().map(|lane| super::quoted(&lane.name)).collect();
    let _ = writeln!(text, "    LANENAME {}", names.join(" "));
    text
}

/// Track `track`'s `ITEMLANES` and comp areas (`LINKEDLANE`), before its
/// items; empty when it has none written.
pub(crate) fn areas(project: &ProjectState, track: TrackId) -> String {
    let Some(comping) = writable(project, track) else {
        return String::new();
    };
    let mut text = String::new();
    let _ = writeln!(text, "    ITEMLANES {}", comping.lanes().len());
    for comp in comping.comps() {
        let Some(onto) = comp_lane(comping, &comp.name) else { continue };
        for area in &comp.areas {
            let Some(from) = comping.lane_index(area.lane) else { continue };
            let _ = writeln!(
                text,
                "    LINKEDLANE {} {} {from} {onto} -1 {} {}",
                area.start, area.end, area.fade_in, area.fade_out
            );
        }
    }
    text
}

/// An item's `YPOS` on lane `lane` of track `track`, if the track's lanes
/// are written.
pub(crate) fn item_place(project: &ProjectState, track: TrackId, lane: LaneId) -> Option<String> {
    let comping = writable(project, track)?;
    let index = comping.lane_index(lane)?;
    let height = 1.0 / comping.lanes().len() as f64;
    Some(format!("      YPOS {} {height} 2\n", index as f64 * height))
}
