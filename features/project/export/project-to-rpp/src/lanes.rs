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

use automation::{AutomationAction, Envelope, EnvelopeId, EnvelopeTime};
use comping::{Choice, Comping, CompingAction, Lane, LaneId};
use item::{Item, ItemAction, ItemId};
use parameters::{Address, Holder};
use project::lanes::{LaneAction, Owner};
use project::{ProjectAction, ProjectState};
use track::TrackId;

/// Track `track`'s comping, if it has one REAPER's lines can hold.
fn writable(project: &ProjectState, track: TrackId) -> Option<&Comping> {
    let comping = project.compings.get(Owner::Track(track))?;
    let playing = matches!(comping.active(), Some(Choice::Lane(_)));
    (playing && !comping.lanes().is_empty() && comping.lanes().len() <= 64).then_some(comping)
}

/// `project` as REAPER can play it: every item that plays another take than
/// its own content, or a comp of them, made what it plays; every comp that
/// plays a lane of its own with the items it comes to, playing; an item on
/// no lane, which always sounds, on the lane that plays; and with nothing
/// chosen, what is on the lanes muted.
pub(crate) fn laid_out(project: &ProjectState) -> Cow<'_, ProjectState> {
    let mut takes = Vec::new();
    let mut new = New::of(project);
    for item in project.items.all().iter().filter(|item| item.kind == audio_item::KIND) {
        let Some(comping) = project.compings.get(Owner::Item(item.id)) else {
            continue;
        };
        takes.push(ItemAction::RemoveItem { id: item.id }.into());
        for (n, piece) in audio_item::comp::take_pieces(item, Some(comping)).into_iter().enumerate() {
            let id = if n == 0 { item.id } else { new.item() };
            takes.extend(new.piece(project, item, Item { id, ..piece }));
        }
    }
    let mut out = Cow::Borrowed(project);
    // Refused, the project is written as it was: its lanes are listed.
    if !takes.is_empty()
        && let Ok(next) = project.apply_all(&takes)
    {
        out = Cow::Owned(next);
    }
    let mut new = New::of(&out);
    let mut lanes: Vec<ProjectAction> = Vec::new();
    for owned in out.compings.all() {
        let Owner::Track(track) = owned.owner else { continue };
        let comping = &owned.comping;
        let on = |action| {
            ProjectAction::Lanes(LaneAction {
                owner: owned.owner,
                action,
            })
        };
        let playing = match comping.active() {
            Some(Choice::Lane(lane)) => lane,
            Some(Choice::Comp(_)) => {
                let lane = LaneId(comping.lanes().iter().map(|lane| lane.id.0).max().unwrap_or(0) + 1);
                let name = comping.active_comp().map_or("Comp", |comp| comp.name.as_str());
                let name = if comp_lane(comping, name).is_some() || name.is_empty() {
                    format!("{name} (comp)")
                } else {
                    name.to_string()
                };
                lanes.push(on(CompingAction::AddLane {
                    lane: Lane::new(lane, name),
                    at: None,
                }));
                for item in out
                    .items
                    .on(track)
                    .filter(|item| item.lane.is_some() && item.kind == audio_item::KIND)
                {
                    for piece in audio_item::comp::pieces([item], Some(comping), |_| None) {
                        let laid = Item {
                            id: new.item(),
                            lane: Some(lane),
                            ..piece
                        };
                        lanes.extend(new.piece(&out, item, laid));
                    }
                }
                lanes.push(on(CompingAction::PlayLane { lane }));
                lane
            }
            None => {
                let silent = out.items.on(track).filter(|item| item.lane.is_some() && !item.muted);
                lanes.extend(silent.map(|item| ItemAction::SetItemMute { id: item.id, muted: true }.into()));
                continue;
            }
        };
        let loose = out.items.on(track).filter(|item| item.lane.is_none());
        lanes.extend(loose.map(|item| {
            let lane = Some(playing);
            ItemAction::SetItemLane { id: item.id, lane }.into()
        }));
    }
    if !lanes.is_empty()
        && let Ok(next) = out.apply_all(&lanes)
    {
        out = Cow::Owned(next);
    }
    out
}

/// The ids of what is made.
struct New {
    item: u64,
    envelope: u32,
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

    /// `piece` of `item` added, with the item's envelopes where they were:
    /// they are timed from its start.
    fn piece(&mut self, project: &ProjectState, item: &Item, piece: Item) -> Vec<ProjectAction> {
        let later = piece.position - item.position;
        let mut envelopes: Vec<ProjectAction> = Vec::new();
        for ride in project
            .automation
            .envelopes()
            .iter()
            .filter(|ride| ride.target.holder == Holder::Item(item.id.0))
        {
            let mut points = automation::flatten_in_seconds(ride, &project.automation_items, &project.tempo);
            for point in &mut points {
                point.at -= later;
            }
            self.envelope += 1;
            let envelope = Envelope {
                id: EnvelopeId(self.envelope),
                target: Address {
                    holder: Holder::Item(piece.id.0),
                    ..ride.target.clone()
                },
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
