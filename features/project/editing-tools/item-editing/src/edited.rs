//! An edit being worked out: the items as they stand after each action so
//! far, and the actions. Every action goes through the item contract's own
//! rule, so what's planned is what will be done.

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use item::{Fade, FadeEnd, FadeShape, Item, ItemAction, ItemError, ItemId, Items, KindValue};
use project::{InBeats, ProjectState};
use tempo_map::TempoMap;
use track::TrackId;

use crate::{Left, Outcome, Report};

/// The shortest piece an edit leaves.
pub const SHORTEST: f64 = 0.001;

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
        self.make(ItemAction::TrimItem { id, start, end })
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
    /// `found`, marked as a sound that was found and what it was before.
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
            data.insert(String::from(crate::FOUND_GAIN), KindValue::Number(gain_of(&item)));
        }
        data.insert(String::from("gain"), KindValue::Number(gain.clamp(0.0, 1_000.0)));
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
        let made = &self.report.made;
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
        self.report.spots.sort_by(|a, b| a.start.total_cmp(&b.start));
        Outcome {
            items: self.actions,
            carried: self.carried,
            report: self.report,
        }
    }
}

fn marked(action: &ItemAction) -> Option<ItemId> {
    match action {
        ItemAction::SetItemData { id, .. } => Some(*id),
        _ => None,
    }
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
