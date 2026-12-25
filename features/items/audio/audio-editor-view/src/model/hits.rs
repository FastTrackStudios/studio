//! The hits: where each plays, which is next, and what a gesture on them
//! comes to as the contract's actions.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use audio_editor::Side;
use audio_editor_canvas::Standing;
use edit_classes_dsp as classes;
use editing::service::Song;
use editing::{
    ClassLabel, ClassSpec, DetectPatch, EditGroup, EditGroupId, EditRequest, Editing, EditingAction, Event, EventId, EventMark, Flag,
    GroupTrack, Playing, Preset, Shift,
};
use item::Items;
use project::ProjectState;
use track::TrackId;

use super::Shown;
use crate::{Ask, Edit};

/// Two hits this close to where it's asked from are the one it's at, s.
const HERE: f64 = 0.0005;

/// A hit where it's drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub id: EventId,
    pub class: ClassLabel,
    /// Project seconds: where it plays, or was recorded, by the side shown.
    pub at: f64,
    pub standing: Standing,
}

/// The hits picked.
pub type Picked = BTreeSet<EventId>;

/// Whether a hand holds `event` where it is: a quantise or a search leaves it.
fn is_held(event: &Event) -> bool {
    !event.origin.replaceable() || event.placed.is_some()
}

fn standing(event: &Event) -> Standing {
    if is_held(event) {
        Standing::Locked
    } else if event.has(Flag::Unsure) || event.has(Flag::Bleed) || event.has(Flag::FalseDouble) {
        Standing::Unsure
    } else if event.has(Flag::Ghost) {
        Standing::Ghost
    } else {
        Standing::Found
    }
}

/// What says where the hits are: the edit groups, and the items that play
/// them. Apart from the rest of the project, so a fader moved finds nothing
/// again.
#[derive(Clone, PartialEq)]
pub struct Heard {
    pub editing: Editing,
    pub items: Items,
}

impl Heard {
    /// Every hit of `group`, in time order. One whose sound an edit took out
    /// plays nowhere, and isn't drawn.
    #[must_use]
    pub fn marks(&self, group: Option<EditGroupId>, side: Side) -> Rc<[Mark]> {
        let Some(group) = group.and_then(|id| self.editing.group(id)) else {
            return Rc::new([]);
        };
        let song = Song {
            editing: self.editing.clone(),
            items: self.items.clone(),
            ..Song::default()
        };
        let playing = (side == Side::Playing).then(|| Playing::of(&song, group));
        let mut out: Vec<Mark> = group
            .events
            .iter()
            .filter_map(|event| {
                let at = playing.as_ref().map_or(Some(event.at), |playing| playing.plays(event))?;
                Some(Mark {
                    id: event.id.clone(),
                    class: event.class.clone(),
                    at,
                    standing: standing(event),
                })
            })
            .collect();
        out.sort_by(|a, b| a.at.total_cmp(&b.at));
        out.into()
    }
}

/// Where each hit of `group` was recorded, in order.
#[must_use]
pub fn struck(group: &EditGroup) -> Vec<f64> {
    let mut at: Vec<f64> = group.events.iter().map(|event| event.at).collect();
    at.sort_by(f64::total_cmp);
    at
}

/// The hit after (or before) the last picked, else after the playhead.
#[must_use]
pub fn next<'a>(marks: &'a [Mark], picked: &Picked, playhead: f64, forward: bool) -> Option<&'a Mark> {
    let mut chosen = marks.iter().filter(|mark| picked.contains(&mark.id)).map(|mark| mark.at);
    let from = if forward { chosen.next_back() } else { chosen.next() }.unwrap_or(playhead);
    if forward {
        marks.iter().find(|mark| mark.at > from + HERE)
    } else {
        marks.iter().rev().find(|mark| mark.at < from - HERE)
    }
}

/// The marks from `from` to `to`, of the classes `wanted` says.
#[must_use]
pub fn within(marks: &[Mark], (from, to): (f64, f64), wanted: impl Fn(&ClassLabel) -> bool) -> Picked {
    let (from, to) = (from.min(to), from.max(to));
    marks
        .iter()
        .filter(|mark| mark.at >= from && mark.at <= to && wanted(&mark.class))
        .map(|mark| mark.id.clone())
        .collect()
}

/// `ids` moved `ms` later, each now placed by hand.
#[must_use]
pub fn moved(id: EditGroupId, ids: &Picked, ms: f64) -> Vec<EditingAction> {
    ids.iter()
        .map(|event| EditingAction::MoveEvent {
            id,
            event: event.clone(),
            to: Shift::By { ms },
        })
        .collect()
}

/// `ids` locked, or, all locked already, let go again.
#[must_use]
pub fn locked(group: &EditGroup, ids: &Picked) -> Vec<EditingAction> {
    let lock = !all_locked(group, ids);
    let mark = EditingAction::MarkEvents {
        id: group.id,
        ids: ids.iter().cloned().collect(),
        mark: EventMark {
            approve: Some(lock),
            ..EventMark::default()
        },
    };
    // Let go of, one a hand placed isn't kept there either.
    let there = |id: &&EventId| group.event(id).is_some_and(|event| event.placed.is_some());
    let placed: BTreeMap<EventId, Option<f64>> = ids.iter().filter(there).map(|id| (id.clone(), None)).collect();
    let freed = (!lock && !placed.is_empty()).then_some(EditingAction::SetPlaced { id: group.id, placed });
    [mark].into_iter().chain(freed).collect()
}

/// The hits that `after`, an edit made by hand, plays somewhere else than
/// `before`: held there, so a quantise leaves them where they were put. A
/// kit that isn't cut yet has nothing to hold: its hits are where they were
/// recorded, and went along with that.
#[must_use]
pub fn placed(before: &ProjectState, after: &ProjectState) -> Vec<EditingAction> {
    let song = |project: &ProjectState| Song {
        editing: project.editing.clone(),
        items: project.items.clone(),
        ..Song::default()
    };
    let (before, after) = (song(before), song(after));
    let went = |group: &EditGroup| {
        let earlier = before.editing.group(group.id)?;
        if group.tracks.iter().all(|mic| mic.lanes.is_none()) {
            return None;
        }
        let (was, now) = (Playing::of(&before, earlier), Playing::of(&after, group));
        let placed: BTreeMap<EventId, Option<f64>> = group
            .events
            .iter()
            .filter_map(|event| {
                let from = was.plays(earlier.event(&event.id)?)?;
                let to = now.plays(event)?;
                ((to - from).abs() > 1e-6).then(|| (event.id.clone(), Some(to.max(0.0))))
            })
            .collect();
        (!placed.is_empty()).then_some(EditingAction::SetPlaced { id: group.id, placed })
    };
    after.editing.groups().iter().filter_map(went).collect()
}

#[must_use]
pub fn removed(id: EditGroupId, ids: &Picked) -> Vec<EditingAction> {
    vec![EditingAction::RemoveEditEvents {
        id,
        ids: ids.iter().cloned().collect(),
    }]
}

/// What the delete key takes away: the markers of the hits picked, their
/// sound staying. None picked, nothing.
#[must_use]
pub fn deleted(group: Option<EditGroupId>, picked: &Picked) -> Option<Edit> {
    group
        .filter(|_| !picked.is_empty())
        .map(|group| Edit::Editing(removed(group, picked)))
}

fn next_id(project: &ProjectState) -> EditGroupId {
    EditGroupId(project.editing.groups().iter().map(|group| group.id.0).max().unwrap_or(0) + 1)
}

/// The edit group of what's shown: the one it has, or the one to make of
/// its mics, each with its drum. Percussion on its own is heard as what it
/// is; another track in no kit has hits of one class.
#[must_use]
pub fn group(project: &ProjectState, shown: &Shown) -> EditGroup {
    if let Some(group) = shown.group.and_then(|id| project.editing.group(id)) {
        return group.clone();
    }
    let alone = |track| {
        let percussion = classes::kit::is_percussion(&project.tracks, track).then(classes::presets::percussion)?;
        let made = classes::kit::group_of_folder(next_id(project), percussion, &project.tracks, track, &|_| true);
        made.tracks.iter().any(|t| !t.classes.is_empty()).then_some(made)
    };
    if let ([only], false) = (shown.mics.as_slice(), shown.is_kit())
        && let Some(made) = alone(only.track)
    {
        return made;
    }
    let preset = if let Some(folder) = shown.folder {
        classes::kit::preset_of(&project.tracks, folder)
    } else {
        Preset::plain()
    };
    let only = (!shown.is_kit())
        .then(|| preset.classes.first().map(|class: &ClassSpec| class.label.clone()))
        .flatten();
    let mut made = EditGroup::new(next_id(project), shown.name.clone(), preset);
    // Quantized as a kit the engine sets up is.
    if shown.is_kit() {
        made.settings = made.settings.with(&editing::Patch {
            target: Some(editing::Target::Planned),
            grid: Some(16),
            ..editing::Patch::default()
        });
    }
    let own = shown.folder.map(|folder| super::shown::own(project, folder));
    made.tracks = shown
        .mics
        .iter()
        .filter(|mic| own.as_ref().is_none_or(|own| own.contains(&mic.track)))
        .map(|mic| GroupTrack {
            key: mic.trigger,
            ..GroupTrack::new(mic.track, mic.class.clone().or_else(|| only.clone()))
        })
        .collect();
    made
}

/// The group shown, and what makes it one when it isn't yet: a kit set up
/// by its folder, a track on its own.
fn made(project: &ProjectState, shown: &Shown) -> (EditGroupId, Option<Ask>) {
    if let Some(id) = shown.group {
        return (id, None);
    }
    let id = next_id(project);
    let ask = match shown.folder {
        Some(folder) => Ask::Edit(EditRequest::SetUpKit {
            group: id,
            folder: Some(folder),
        }),
        None => Ask::Editing(EditingAction::AddEditGroup {
            group: group(project, shown),
        }),
    };
    (id, Some(ask))
}

/// Find the hits of `class`, or of every drum.
#[must_use]
pub fn find(project: &ProjectState, shown: &Shown, class: Option<&ClassLabel>) -> Vec<Ask> {
    let (group, made) = made(project, shown);
    let detect = EditRequest::Detect {
        group,
        span: None,
        classes: class.into_iter().cloned().collect(),
        all_takes: false,
        settings: DetectPatch::default(),
    };
    made.into_iter().chain([Ask::Edit(detect)]).collect()
}

/// `class` found again with quieter strokes let in (over 0) or fewer
/// (under): the one place that says how a class's sensitivity is kept.
#[must_use]
pub fn sensed(group: EditGroupId, class: &ClassLabel, sensitivity_db: f64) -> Vec<Ask> {
    let classes = vec![class.clone()];
    let patch = DetectPatch {
        sensitivity_db: Some(sensitivity_db),
        ..DetectPatch::default()
    };
    vec![
        Ask::Editing(EditingAction::SetDetectSettings {
            id: group,
            patch,
            classes: classes.clone(),
            reset: false,
        }),
        Ask::Edit(EditRequest::Detect {
            group,
            span: None,
            classes,
            all_takes: false,
            settings: DetectPatch::default(),
        }),
    ]
}

/// How sensitive `class` is, dB.
#[must_use]
pub fn sensitivity(group: &EditGroup, class: &ClassLabel) -> f64 {
    group.detect_for(class, &DetectPatch::default()).sensitivity_db
}

/// A hit added by hand at `at` as the side shown has it, on the attack
/// nearest.
#[must_use]
pub fn added(project: &ProjectState, shown: &Shown, side: Side, class: ClassLabel, at: f64) -> Vec<Ask> {
    let (group, made) = made(project, shown);
    let add = EditRequest::AddSnappedEvent {
        group,
        class,
        at,
        now: side == Side::Playing,
        snap: true,
        note: String::new(),
    };
    made.into_iter().chain([Ask::Edit(add)]).collect()
}

/// The classes a mic can be on.
#[must_use]
pub fn choices(group: &EditGroup) -> Vec<ClassLabel> {
    let mut specs: Vec<_> = group.preset.classes.iter().filter(|class| class.detects).collect();
    specs.sort_by_key(|class| std::cmp::Reverse(class.order));
    specs.into_iter().map(|class| class.label.clone()).collect()
}

/// `track` changed in the group shown (made, if it isn't yet).
#[must_use]
pub fn mic_changed(project: &ProjectState, shown: &Shown, track: TrackId, change: impl Fn(&mut GroupTrack)) -> Vec<EditingAction> {
    let mut group = group(project, shown);
    if !group.has(track) {
        group.tracks.push(GroupTrack::new(track, []));
    }
    for held in group.tracks.iter_mut().filter(|held| held.track == track) {
        change(held);
    }
    if project.editing.group(group.id).is_none() {
        return vec![EditingAction::AddEditGroup { group }];
    }
    vec![EditingAction::SetGroupTracks {
        id: group.id,
        tracks: group.tracks,
    }]
}

/// What the small menu over the lanes offers.
#[derive(Debug, Clone, PartialEq)]
pub enum Offer {
    /// The picked hits, locked, or let go again.
    Lock,
    Remove,
    /// Every mic cut here.
    Slice(f64),
    /// The slice playing here on this row taken out, on every mic.
    TakeOut(usize, f64),
    Add(ClassLabel, f64),
    Find(ClassLabel),
    /// This mic put on a drum, or none.
    Drum(TrackId, Option<ClassLabel>),
}

/// A menu's row: its words, whether it's ticked, what it does.
pub type Row = (String, bool, Offer);

/// The drums `track` can be put on, the one it's on ticked.
#[must_use]
pub fn drums_of(group: &EditGroup, track: TrackId, now: Option<&ClassLabel>) -> Vec<Row> {
    choices(group)
        .into_iter()
        .map(Some)
        .chain([None])
        .map(|class| {
            (
                class.as_ref().map_or_else(|| "None".to_owned(), |class| class.0.clone()),
                class.as_ref() == now,
                Offer::Drum(track, class),
            )
        })
        .collect()
}

/// The menu over `on`, a hit that's picked, else over `at` of the drum
/// there; `all_locked`, whether every picked one is; `slice`, the row of the
/// slice there that can be taken out.
#[must_use]
pub fn offers(on: Option<f64>, all_locked: bool, class: Option<&ClassLabel>, at: f64, slice: Option<usize>) -> Vec<Row> {
    if let Some(cut) = on {
        return vec![
            ("Slice at it".to_owned(), false, Offer::Slice(cut)),
            (if all_locked { "Unlock" } else { "Lock" }.to_owned(), false, Offer::Lock),
            ("Delete".to_owned(), false, Offer::Remove),
        ];
    }
    let mut rows = vec![("Slice here".to_owned(), false, Offer::Slice(at))];
    rows.extend(slice.map(|row| ("Delete slice".to_owned(), false, Offer::TakeOut(row, at))));
    if let Some(class) = class {
        rows.extend([
            (format!("Add a {} hit here", class.0), false, Offer::Add(class.clone(), at)),
            (format!("Find the {} hits", class.0), false, Offer::Find(class.clone())),
        ]);
    }
    rows
}

/// Whether every one of `ids` is kept by a search.
#[must_use]
pub fn all_locked(group: &EditGroup, ids: &Picked) -> bool {
    ids.iter().filter_map(|id| group.event(id)).all(is_held)
}
