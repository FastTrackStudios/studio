//! Step boundaries travel with Loro changes, including the inverse changes
//! made by Undo and Redo. Look back only when the live stack runs out.
//! No replay, extra project read or disk access at open.

use super::*;
use std::collections::BinaryHeap;

pub(super) struct Past {
    owner: u64,
    group: Option<i32>,
    name: Option<String>,
    replaying: bool,
    limit: usize,
    undone: usize,
    /// Steps an undo or a redo found nothing left of: passed over since.
    passed: std::collections::BTreeSet<(u64, i32)>,
}

/// A small, reversible change to a strip or a name. On a newly opened
/// snapshot Loro's first historical checkout decodes the entire item log.
/// These edits can go through the ordinary project rule instead.
fn at_value(project: &ProjectState, action: &ProjectAction) -> Option<ProjectAction> {
    use mixer::{MixerAction as M, StripId};
    let strip = |id: StripId| match id {
        StripId::Track(id) => project.mixer.strip(id),
        StripId::Master(_) => project.mixer.master,
    };
    match action {
        ProjectAction::Track(track::TrackAction::RenameTrack { id, .. }) => Some(
            track::TrackAction::RenameTrack {
                id: *id,
                name: project.tracks.get(*id)?.name.clone(),
            }
            .into(),
        ),
        ProjectAction::Mixer(action) => Some(ProjectAction::Mixer(match *action {
            M::SetVolume { id, .. } => M::SetVolume { id, gain: strip(id).gain },
            M::SetVolumeLocked { id, .. } => M::SetVolumeLocked {
                id,
                locked: strip(id).volume_locked,
                level: strip(id).locked_level,
            },
            M::SetPan { id, .. } => M::SetPan { id, pan: strip(id).pan },
            M::SetWidth { id, .. } => M::SetWidth {
                id,
                width: strip(id).width,
            },
            M::SetPolarity { id, .. } => M::SetPolarity {
                id,
                inverted: strip(id).inverted,
            },
            M::SetMute { id, .. } => M::SetMute {
                id,
                muted: strip(id).muted,
            },
            M::SetSolo { id, .. } => M::SetSolo {
                id,
                soloed: project.mixer.strip(id).soloed,
            },
            _ => return None,
        })),
        _ => None,
    }
}

fn direct(before: &ProjectState, after: &ProjectState, actions: &[ProjectAction]) -> Option<String> {
    let [action] = actions else { return None };
    if !before.items.shares(&after.items) {
        return None;
    }
    let was = at_value(before, action)?;
    let now = at_value(after, action)?;
    if was == now || validated(after, after, std::slice::from_ref(&was), false).ok()? != *before {
        return None;
    }
    let pair = serde_json::to_string(&(was, now)).ok()?;
    (pair.len() <= 1024).then_some(pair)
}

/// What a step that only moved clips along their tracks is called, when they
/// all went one way: "Move 214 items 262 ms earlier".
fn moved(before: &ProjectState, actions: &[ProjectAction]) -> Option<String> {
    let mut by = None;
    let mut items = std::collections::BTreeSet::new();
    for action in actions {
        // What goes along with them (their automation) isn't named.
        let ProjectAction::Item(action) = action else { continue };
        let item::ItemAction::MoveItem { id, track, position } = action else {
            return None;
        };
        let was = before.items.get(*id).filter(|was| was.track == *track)?;
        let went = position - was.position;
        if (went - *by.get_or_insert(went)).abs() > 0.001 {
            return None;
        }
        items.insert(*id);
    }
    let ms = by? * 1000.0;
    let way = if ms < 0.0 { "earlier" } else { "later" };
    let items = if items.len() == 1 {
        "item".to_owned()
    } else {
        format!("{} items", items.len())
    };
    Some(format!("Move {items} {} ms {way}", (ms.abs() * 10.0).round() / 10.0))
}

impl Past {
    pub(super) fn new(owner: u64) -> Self {
        Self {
            owner,
            group: None,
            name: None,
            replaying: false,
            limit: 200,
            undone: 0,
            passed: Default::default(),
        }
    }
    pub(super) fn limit(&mut self, steps: usize) {
        self.limit = steps.max(1);
    }
    pub(super) fn owner(&self) -> u64 {
        self.owner
    }

    /// Whether as many steps are undone as may be.
    pub(super) fn is_at_the_limit(&self, direction: HistoryAction) -> bool {
        direction == HistoryAction::Undo && self.undone >= self.limit
    }

    /// Nothing of `step` is left to take back.
    pub(super) fn pass(&mut self, step: project::StepId) {
        self.passed.insert((step.author, step.first));
        self.replaying = true;
    }

    /// The marker of a step undone or redone, written from `start` on.
    pub(super) fn reversal(&mut self, direction: HistoryAction, start: i32) -> String {
        self.replaying = true;
        let kind = match direction {
            HistoryAction::Undo => {
                self.undone += 1;
                "undo"
            }
            HistoryAction::Redo => {
                self.undone = self.undone.saturating_sub(1);
                "redo"
            }
        };
        format!("{kind}/{}/{start}", self.owner)
    }

    pub(super) fn end(&mut self) {
        self.group = None;
        self.name = None;
    }

    pub(super) fn mark(
        &mut self,
        doc: &LoroDoc,
        version: &VersionVector,
        grouping: bool,
        edit: (&ProjectState, &ProjectState, &[ProjectAction]),
        titled: Option<&str>,
    ) {
        let start = version.get(&doc.peer_id()).copied().unwrap_or_default();
        let first = if grouping { *self.group.get_or_insert(start) } else { start };
        let mut label = format!("step/{}/{first}", self.owner);
        if !grouping && let Some(pair) = direct(edit.0, edit.1, edit.2) {
            label.push('/');
            label.push_str(&pair);
        }
        // The first line remains the undo marker, including any JSON pair.
        // JSON escapes embedded newlines. A title can contain any punctuation.
        let of = |action: &ProjectAction| match action.undo() {
            Undo::Step(name) => Some(name),
            _ => None,
        };
        let title = titled.or_else(|| edit.2.iter().find_map(of)).unwrap_or("Edit song");
        let moved = (!grouping && titled.is_none()).then(|| moved(edit.0, edit.2)).flatten();
        let title = moved.as_deref().unwrap_or(title);
        label.push('\n');
        if grouping {
            label.push_str(self.name.get_or_insert_with(|| title.to_owned()));
        } else {
            label.push_str(title);
        }
        doc.set_next_commit_message(&label);
        self.replaying = false;
        self.undone = 0;
    }
}

/// A step in the shared document log. Its id is the writing peer and
/// the first counter of the step, independent of who reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentStep {
    pub author: u64,
    pub first: i32,
    pub when: i64,
    pub label: String,
}

impl LoroProject {
    /// Name a batch before its first edit. Nested batches join the outer one.
    pub fn begin_named_group(&mut self, name: &str) {
        if !self.grouping && !name.trim().is_empty() {
            self.past.name = Some(name.to_owned());
        }
        self.begin_group();
    }

    /// Steps gained since a sync version, oldest first. Count only the
    /// starting change, even if the rest of a group came in another packet.
    /// Untagged changes (including maintenance writes) have no known step.
    pub fn steps_since(&self, since: &[u8]) -> Result<Vec<DocumentStep>, NotAVersion> {
        let seen = VersionVector::decode(since).map_err(|_| NotAVersion)?;
        Ok(self.steps_after(&seen).into_iter().map(|(_, row)| row).collect())
    }

    /// A page of everyone's steps, newest first.
    #[must_use]
    pub fn steps(&self, offset: usize, limit: usize) -> project::SharedSteps {
        let all = self.steps_after(&VersionVector::default());
        project::SharedSteps {
            total: all.len(),
            steps: all
                .into_iter()
                .rev()
                .skip(offset)
                .take(limit)
                .map(|(owner, row)| project::SharedStep {
                    step: project::StepId {
                        author: row.author,
                        first: row.first,
                    },
                    label: row.label,
                    when: row.when,
                    yours: owner == self.past.owner,
                })
                .collect(),
        }
    }

    /// The steps begun after `seen`, oldest first, each with the window it's of.
    fn steps_after(&self, seen: &VersionVector) -> Vec<(u64, DocumentStep)> {
        let mut rows = Vec::new();
        for (&author, &end) in self.doc.oplog_vv().iter() {
            let mut cursor = end;
            let from = seen.get(&author).copied().unwrap_or_default();
            while cursor > from {
                let Some(change) = self.doc.get_change(ID::new(author, cursor - 1)) else {
                    break;
                };
                cursor = change.id.counter;
                if cursor < from {
                    break;
                }
                let (marker, title) = change.message().split_once('\n').unwrap_or((change.message(), ""));
                let mut parts = marker.split('/');
                let Some(kind) = parts.next() else { continue };
                let Some(owner) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
                    continue;
                };
                if parts.next().and_then(|s| s.parse::<i32>().ok()) != Some(cursor) {
                    continue;
                }
                let label = match kind {
                    "step" if !title.is_empty() => title,
                    "step" => "Edit song",
                    "undo" => "Undo",
                    "redo" => "Redo",
                    _ => continue,
                };
                rows.push((
                    change.lamport,
                    owner,
                    DocumentStep {
                        author,
                        first: cursor,
                        when: change.timestamp,
                        label: label.to_owned(),
                    },
                ));
            }
        }
        rows.sort_unstable_by_key(|(clock, _, row)| (*clock, row.author, row.first));
        rows.into_iter().map(|(_, owner, row)| (owner, row)).collect()
    }

    /// The same local window across launches. Its sync peer stays fresh.
    pub fn remember_as(&mut self, owner: u64) {
        self.past.owner = owner;
    }

    /// Each peer is a chain of changes. Merge just their tails in reverse
    /// causal order. A later inverse cancels an earlier step. Reversing an
    /// inverse is itself a step, so Redo works after a second restart too.
    pub(super) fn previous(&self, direction: HistoryAction) -> Option<loro::IdSpan> {
        let mut heads = BinaryHeap::new();
        let preceding = |peer, end| (end > 0).then(|| self.doc.get_change(ID::new(peer, end - 1))).flatten();
        for (&peer, &end) in self.doc.oplog_vv().iter() {
            if let Some(change) = preceding(peer, end) {
                heads.push(change)
            }
        }
        let mut skip = 0;
        while let Some(change) = heads.pop() {
            let peer = change.id.peer;
            let end = change.id.counter.checked_add(i32::try_from(change.len).ok()?)?;
            let mut start = change.id.counter;
            let mut prior = preceding(peer, start);
            let mut fields = change.message().split('/');
            let kind = fields.next()?;
            let mine = fields.next().and_then(|s| s.parse::<u64>().ok()) == Some(self.past.owner);
            if mine && kind == "step" {
                while let Some(other) = &prior {
                    if other.message() != change.message() {
                        break;
                    }
                    start = other.id.counter;
                    prior = preceding(peer, start);
                }
            }
            if let Some(other) = prior {
                heads.push(other)
            }
            if !mine {
                continue;
            }
            // Passed over where it was next in line; the other way it still
            // counts for what it did.
            let is_next = match direction {
                HistoryAction::Undo => matches!(kind, "step" | "redo"),
                HistoryAction::Redo => kind == "undo",
            };
            if is_next && self.past.passed.contains(&(peer, start)) {
                continue;
            }
            match (direction, kind) {
                (HistoryAction::Undo, "undo") | (HistoryAction::Redo, "redo") => skip += 1,
                (HistoryAction::Redo, "step") => return None,
                (HistoryAction::Undo, "step" | "redo") | (HistoryAction::Redo, "undo") => {
                    if skip == 0 {
                        return Some(loro::IdSpan::new(peer, start, end));
                    }
                    skip -= 1;
                }
                _ => {}
            }
        }
        None
    }

    fn reverse_field(&mut self, span: loro::IdSpan, kind: &str) -> Option<()> {
        let change = self.doc.get_change(ID::new(span.peer, span.counter.start))?;
        let data = change.message().lines().next()?.splitn(4, '/').nth(3)?;
        if data.len() > 1024 {
            return None;
        }
        let (was, now): (ProjectAction, ProjectAction) = serde_json::from_str(data).ok()?;
        let before = self.raw();
        if at_value(&before, &was)? != now {
            return None;
        }
        let after = validated(&before, &before, std::slice::from_ref(&was), false).ok()?;
        if !before.items.shares(&after.items) || at_value(&after, &now)? != was {
            return None;
        }
        let start = self.doc.oplog_vv().get(&self.author()).copied().unwrap_or_default();
        let inverse = serde_json::to_string(&(now, was)).ok()?;
        self.start_from_read();
        write_changed(&self.doc, &before, &after, &[]).expect("validated field edit");
        self.doc.set_next_commit_origin(UNSTEPPED);
        self.doc
            .set_next_commit_message(&format!("{kind}/{}/{start}/{inverse}", self.past.owner));
        self.doc.commit();
        *self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((self.doc.state_frontiers(), after));
        Some(())
    }

    pub(super) fn personal_step(&mut self, direction: HistoryAction) -> LoroResult<bool> {
        let back = direction == HistoryAction::Undo;
        let owner = self.past.owner;
        let kind = if back { "undo" } else { "redo" };
        let _label = self.doc.subscribe_pre_commit(Box::new(move |event| {
            if event.origin == "undo" {
                event
                    .modifier
                    .set_message(&format!("{kind}/{owner}/{}", event.change_meta.id.counter));
            }
            true
        }));
        let live = if back { self.undo.can_undo() } else { self.undo.can_redo() };
        let done = if live && !self.past.replaying {
            self.step(direction)?
        } else {
            if back && self.past.undone >= self.past.limit {
                return Ok(false);
            }
            let Some(span) = self.previous(direction) else { return Ok(false) };
            let at = self.doc.state_frontiers();
            let end = loro::Frontiers::from_id(ID::new(span.peer, span.counter.end - 1));
            let mut keep = Vec::new();
            if end == at && self.reverse_field(span, kind).is_some() {
                self.past.replaying = true;
                self.past.undone = if back {
                    self.past.undone + 1
                } else {
                    self.past.undone.saturating_sub(1)
                };
                return Ok(true);
            }
            if end != at {
                // No resident observer witnessed the intervening writes. The
                // difference since the step gives us the keys to leave alone.
                let since = self.doc.diff(&end, &at)?;
                for (cid, diff) in since.iter() {
                    let loro::event::Diff::Map(changed) = diff else { continue };
                    let Some(map) = self.doc.try_get_map(cid.clone()) else { continue };
                    if map.is_deleted() {
                        continue;
                    }
                    for key in changed.updated.keys() {
                        let value = match map.get(key) {
                            Some(loro::ValueOrContainer::Value(value)) => Some(value),
                            None => None,
                            _ => continue,
                        };
                        keep.push((map.clone(), key.to_string(), value));
                    }
                }
                let tracks = self.doc.get_map(TRACKS);
                let items = self.doc.get_map(ITEMS);
                let state = self.state();
                for track in state.tracks.all() {
                    if tracks
                        .get(&track.id.0.to_string())
                        .as_ref()
                        .and_then(rescue::made_by)
                        .is_some_and(|id| span.contains(id))
                        && state.items.on(track.id).any(|item| {
                            items
                                .get(&item.id.0.to_string())
                                .as_ref()
                                .and_then(rescue::made_by)
                                .is_some_and(|id| !span.contains(id))
                        })
                    {
                        return Ok(false);
                    }
                }
            }
            // The same dependency-aware inverse Loro uses for live steps.
            // A fresh sync peer writes it; the old one's log stays intact.
            drop(self.doc.inner().undo_internal(span, &mut Default::default(), None, &mut |_| {})?);
            self.preserve(keep)?;
            self.past.replaying = true;
            self.doc.state_frontiers() != at
        };
        if done {
            self.past.undone = if back {
                self.past.undone + 1
            } else {
                self.past.undone.saturating_sub(1)
            };
        }
        Ok(done)
    }
}
