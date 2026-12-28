//! An edit being worked out: the items as they stand after each action so
//! far, and the actions. Every action goes through the item contract's own
//! rule, so what's planned is what will be done.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use item::{Fade, FadeEnd, FadeShape, Item, ItemAction, ItemError, ItemId, Items, KindValue};
use project::{InBeats, ProjectState};
use tempo_map::TempoMap;
use track::TrackId;

use crate::copied::{Origin, copies};
use crate::{CopiedFrom, Left, Outcome, Report};

/// The shortest piece an edit leaves.
pub const SHORTEST: f64 = 0.001;

/// The groups the pieces after a cut are given: by the group they were in,
/// and which cut.
pub type Groups = BTreeMap<(u32, usize), u32>;

pub struct Edited {
    pub items: Items,
    pub actions: Vec<ItemAction>,
    /// What goes with them ([`crate::carried`]).
    pub carried: Vec<project::ProjectAction>,
    /// The items that went somewhere, for the comps that play them.
    pub landed: Vec<crate::Landed>,
    pub report: Report,
    tempo: TempoMap,
    next: u64,
    next_group: u32,
    /// The project before the edit: what hangs on its items.
    project: ProjectState,
    /// The project copies are taken from, when it isn't that one, and
    /// whether that's another song.
    source: Option<(ProjectState, bool)>,
    /// What each item made was made of.
    origins: BTreeMap<ItemId, Origin>,
}

impl Edited {
    #[must_use]
    pub fn new(project: &ProjectState) -> Edited {
        let all = project.items.all();
        Edited {
            next: all.iter().map(|item| item.id.0).max().unwrap_or(0) + 1,
            next_group: all.iter().filter_map(|item| item.group).max().unwrap_or(0) + 1,
            items: project.items.clone(),
            tempo: project.tempo.clone(),
            actions: Vec::new(),
            carried: Vec::new(),
            landed: Vec::new(),
            report: Report::default(),
            project: project.clone(),
            source: None,
            origins: BTreeMap::new(),
        }
    }

    /// Make one action.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn make(&mut self, action: ItemAction) -> Result<(), ItemError> {
        InBeats(&self.tempo).apply(&mut self.items, &action)?;
        self.actions.push(action);
        Ok(())
    }

    /// Take `ids` out, all at once: one by one, each is a walk through
    /// the song's items.
    ///
    /// # Errors
    /// One that isn't there.
    pub fn remove(&mut self, ids: Vec<ItemId>) -> Result<(), ItemError> {
        self.items.remove_all(ids.iter().copied())?;
        let gone: BTreeSet<ItemId> = ids.iter().copied().collect();
        self.report.made.retain(|made| !gone.contains(made));
        self.actions.extend(ids.into_iter().map(|id| ItemAction::RemoveItem { id }));
        Ok(())
    }

    /// The rule its items counted in beats go by.
    #[must_use]
    pub fn in_beats(&self) -> InBeats<'_> {
        InBeats(&self.tempo)
    }

    /// Move `item` along its track.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn shift(&mut self, item: &Item, position: f64) -> Result<(), ItemError> {
        self.make(ItemAction::MoveItem {
            id: item.id,
            track: item.track,
            position,
        })?;
        let now = Item { position, ..item.clone() };
        self.landed.push(crate::Landed::moved(item, &now));
        Ok(())
    }

    /// Say an item was left as it was.
    pub fn leave(&mut self, item: ItemId, why: &str) {
        self.report.left.push(Left {
            item,
            why: String::from(why),
        });
    }

    /// The item as it stands.
    #[must_use]
    pub fn item(&self, id: ItemId) -> Option<Item> {
        self.items.get(id).cloned()
    }

    pub fn fresh(&mut self) -> ItemId {
        let id = ItemId(self.next);
        self.next += 1;
        id
    }

    pub fn fresh_group(&mut self) -> u32 {
        self.next_group += 1;
        self.next_group - 1
    }

    /// Take what hangs on the items copied from `source`.
    pub(crate) fn copying_from(&mut self, source: CopiedFrom<'_>) {
        self.source = Some((source.project.clone(), source.elsewhere));
    }

    /// Whether copies are taken from another song.
    pub(crate) fn is_from_elsewhere(&self) -> bool {
        self.source.as_ref().is_some_and(|(_, elsewhere)| *elsewhere)
    }

    /// The project copies are taken from.
    pub(crate) fn source(&self) -> &ProjectState {
        self.source.as_ref().map_or(&self.project, |(source, _)| source)
    }

    /// Say `made` was added as a copy of `of` from `starts` seconds into it,
    /// so that it gets `of`'s envelopes, effects and choice of take.
    pub fn copied(&mut self, made: ItemId, of: ItemId, starts: f64) {
        // Held items have the ids they had: one just made may have the same.
        let origin = if self.source.is_some() { itself(of) } else { self.origin(of) };
        let starts = origin.starts + starts;
        self.origins.insert(
            made,
            Origin {
                starts,
                added: true,
                ..origin
            },
        );
    }

    /// Where `id` comes from: itself, when it was there before the edit.
    fn origin(&self, id: ItemId) -> Origin {
        self.origins.get(&id).copied().unwrap_or(itself(id))
    }

    /// Put `later`, cut off an item that was in group `was`, in a group with
    /// what that `cut` cut off the group's others, so the two sides move
    /// apart. One in no group stays in none.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn regroup(&mut self, later: ItemId, was: Option<u32>, cut: usize, groups: &mut Groups) -> Result<(), ItemError> {
        let Some(was) = was else { return Ok(()) };
        let group = *groups.entry((was, cut)).or_insert_with(|| self.fresh_group());
        self.make(ItemAction::SetItemGroup {
            id: later,
            group: Some(group),
        })
    }

    /// Cut an item at `at`, a fade there shortened to reach it: the later
    /// piece's id, or none where `at` isn't inside it.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn split(&mut self, id: ItemId, at: f64) -> Result<Option<ItemId>, ItemError> {
        let Some(item) = self.item(id) else { return Ok(None) };
        if at <= item.position + SHORTEST || at >= item.end() - SHORTEST {
            return Ok(None);
        }
        let fade_in = item.fade_in.seconds.min(at - item.position);
        let fade_out = item.fade_out.seconds.min(item.end() - at);
        if (fade_in, fade_out) != (item.fade_in.seconds, item.fade_out.seconds) {
            self.make(ItemAction::SetFades { id, fade_in, fade_out })?;
        }
        let new_id = self.fresh();
        self.make(ItemAction::SplitItem { id, at, new_id })?;
        self.report.made.push(new_id);
        let origin = self.origin(id);
        let starts = origin.starts + (at - item.position);
        self.origins.insert(new_id, Origin { starts, ..origin });
        Ok(Some(new_id))
    }

    /// Trim, the fades shortened first when they wouldn't fit any more.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn trim(&mut self, id: ItemId, start: f64, end: f64) -> Result<(), ItemError> {
        let Some(item) = self.item(id) else {
            return Err(ItemError::NoSuchItem { id });
        };
        let length = end - start;
        let (fade_in, fade_out) = (item.fade_in.seconds, item.fade_out.seconds);
        if fade_in + fade_out > length && length > 0.0 {
            let scale = length / (fade_in + fade_out) * 0.999;
            self.make(ItemAction::SetFades {
                id,
                fade_in: fade_in * scale,
                fade_out: fade_out * scale,
            })?;
        }
        self.make(ItemAction::TrimItem { id, start, end })?;
        if let Some(origin) = self.origins.get_mut(&id) {
            origin.starts += start - item.position;
        }
        Ok(())
    }

    /// The part of an item between `start` and `end`: an end cut inside it
    /// has none of the item's fade, as an end a split leaves.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn crop(&mut self, id: ItemId, start: f64, end: f64) -> Result<Option<Item>, ItemError> {
        let Some(item) = self.item(id) else { return Ok(None) };
        if (start, end) != (item.position, item.end()) {
            let kept = |whole: bool, fade: Fade| if whole { fade.seconds } else { 0.0 };
            self.make(ItemAction::SetFades {
                id,
                fade_in: kept(start <= item.position, item.fade_in),
                fade_out: kept(end >= item.end(), item.fade_out),
            })?;
            self.trim(id, start, end)?;
        }
        Ok(self.item(id))
    }

    /// Set one end's fade, kept clear of the other.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn fade(&mut self, id: ItemId, end: FadeEnd, fade: Fade) -> Result<(), ItemError> {
        let Some(item) = self.item(id) else {
            return Err(ItemError::NoSuchItem { id });
        };
        let (was, other) = match end {
            FadeEnd::In => (item.fade_in, item.fade_out.seconds),
            FadeEnd::Out => (item.fade_out, item.fade_in.seconds),
        };
        let seconds = fade.seconds.clamp(0.0, (item.length - other).max(0.0));
        if seconds != was.seconds {
            let (fade_in, fade_out) = match end {
                FadeEnd::In => (seconds, other),
                FadeEnd::Out => (other, seconds),
            };
            self.make(ItemAction::SetFades { id, fade_in, fade_out })?;
        }
        if (fade.shape, fade.curve) != (was.shape, was.curve) {
            self.make(ItemAction::SetFadeShape {
                id,
                end,
                shape: fade.shape,
                curve: fade.curve,
            })?;
        }
        Ok(())
    }

    /// Turn an item to `gain` (1 as recorded), its other fields kept; with
    /// `found`, marked as a sound that was found and what it was before. One
    /// marked already goes back to `gain` from here on.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn gain(&mut self, id: ItemId, gain: f64, found: Option<&str>) -> Result<(), ItemError> {
        let Some(item) = self.item(id) else {
            return Err(ItemError::NoSuchItem { id });
        };
        let mut data = item.data.clone();
        if let Some(found) = found {
            data.insert(String::from(crate::FOUND), KindValue::Text(String::from(found)));
            // Turned down again, it still goes back to what it was at first.
            data.entry(String::from(crate::FOUND_GAIN))
                .or_insert_with(|| KindValue::Number(gain_of(&item)));
        } else if let Some(was) = data.get_mut(crate::FOUND_GAIN) {
            *was = KindValue::Number(in_range(gain));
        }
        data.insert(String::from("gain"), KindValue::Number(in_range(gain)));
        self.make(ItemAction::SetItemData { id, data })
    }

    /// Turn an item up or down to `ratio` of its gain, and with it the gain
    /// a found sound goes back to.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn turn(&mut self, id: ItemId, ratio: f64) -> Result<(), ItemError> {
        let Some(item) = self.item(id) else {
            return Err(ItemError::NoSuchItem { id });
        };
        let mut data = item.data.clone();
        if let Some(KindValue::Number(was)) = data.get_mut(crate::FOUND_GAIN) {
            *was = in_range(*was * ratio);
        }
        data.insert(String::from("gain"), KindValue::Number(in_range(gain_of(&item) * ratio)));
        self.make(ItemAction::SetItemData { id, data })
    }

    /// Crossfade `earlier` into `later` over `seconds` about `at`, each
    /// reaching past the cut as far as its recording goes.
    ///
    /// # Errors
    /// What the item contract refuses.
    pub fn crossfade(&mut self, earlier: ItemId, later: ItemId, at: f64, seconds: f64, shape: FadeShape) -> Result<(), ItemError> {
        let (Some(a), Some(b)) = (self.item(earlier), self.item(later)) else {
            return Ok(());
        };
        let back = (seconds / 2.0).min(self.in_beats().room(&b).0 + b.position - at).max(0.0);
        let (start, end) = ((at - back).max(0.0), at - back + seconds);
        let (start, end) = (start.max(a.position), end.min(b.end()).min(a.end() + self.in_beats().room(&a).1));
        if end - start < SHORTEST {
            return Ok(());
        }
        self.trim(earlier, a.position, end)?;
        self.trim(later, start, b.end())?;
        let fade = Fade {
            seconds: end - start,
            shape,
            curve: 0.0,
        };
        self.fade(earlier, FadeEnd::Out, fade)?;
        self.fade(later, FadeEnd::In, fade)
    }

    /// Those of `ids` still there, by track and lane, in time order.
    #[must_use]
    pub fn rows(&self, ids: impl IntoIterator<Item = ItemId>) -> Vec<Vec<Item>> {
        let mut rows: BTreeMap<(TrackId, Option<u64>), Vec<Item>> = BTreeMap::new();
        for item in ids.into_iter().filter_map(|id| self.item(id)) {
            rows.entry((item.track, item.lane.map(|lane| lane.0))).or_default().push(item);
        }
        let mut rows: Vec<Vec<Item>> = rows.into_values().collect();
        for row in &mut rows {
            row.sort_by(|a, b| a.position.total_cmp(&b.position));
        }
        rows
    }

    /// The edit, done.
    #[must_use]
    pub fn outcome(mut self) -> Outcome {
        let made: BTreeSet<_> = self.report.made.iter().copied().collect();
        let mut changed: Vec<ItemId> = self
            .actions
            .iter()
            .filter_map(ItemAction::moves_or_reshapes)
            .chain(self.actions.iter().filter_map(marked))
            .filter(|id| !made.contains(id))
            .collect();
        changed.sort_unstable();
        changed.dedup();
        self.report.changed = changed.len() as u32;
        self.report.removed = self
            .actions
            .iter()
            .filter(|action| matches!(action, ItemAction::RemoveItem { .. }))
            .count() as u32;
        // Replaying the actions allocates ids for the automation, effects and
        // takes carried by a copy. Plain audio cuts have nothing to carry.
        let source = self.source();
        if !self.origins.is_empty()
            && (!source.automation.is_empty() || !source.effects.chains().is_empty() || !source.compings.all().is_empty())
        {
            let kept: Vec<(Item, Origin)> = self
                .origins
                .iter()
                .filter_map(|(id, origin)| Some((self.items.get(*id)?.clone(), *origin)))
                .collect();
            // The ids that are new once the items are cut: a split makes envelopes.
            let actions: Vec<_> = self.actions.iter().cloned().map(project::ProjectAction::from).collect();
            let after = self.project.apply_all(&actions).unwrap_or_else(|_| self.project.clone());
            self.carried.extend(copies(&after, self.source(), &kept));
        }
        // An edit of time has said where a kit's hits are by now.
        if !self
            .carried
            .iter()
            .any(|action| matches!(action, project::ProjectAction::Editing(_)))
        {
            self.carried.extend(crate::hits_go_along(&self.project, &self.items));
        }
        self.report.spots.sort_by(|a, b| a.start.total_cmp(&b.start));
        Outcome {
            items: self.actions,
            carried: self.carried,
            report: self.report,
        }
    }
}

/// An item that is of nothing but itself.
fn itself(id: ItemId) -> Origin {
    Origin {
        from: id,
        starts: 0.0,
        added: false,
    }
}

fn marked(action: &ItemAction) -> Option<ItemId> {
    match action {
        ItemAction::SetItemData { id, .. } => Some(*id),
        _ => None,
    }
}

/// `gain` as far as an item's goes.
fn in_range(gain: f64) -> f64 {
    gain.clamp(0.0, 1_000.0)
}

/// An item's own gain.
#[must_use]
pub fn gain_of(item: &Item) -> f64 {
    match item.data.get("gain") {
        Some(KindValue::Number(gain)) => *gain,
        _ => 1.0,
    }
}

/// `db` as a gain. (Written out: a contract has no maths library.)
#[must_use]
pub fn from_db(db: f64) -> f64 {
    const LN_10_OVER_20: f64 = core::f64::consts::LN_10 / 20.0;
    // Halved until small, summed as a series, squared back.
    let mut x = db.clamp(-400.0, 60.0) * LN_10_OVER_20 / 1024.0;
    let step = x;
    let mut sum = 1.0;
    for n in 1..8 {
        sum += x;
        x *= step / f64::from(n + 1);
    }
    for _ in 0..10 {
        sum *= sum;
    }
    sum
}
