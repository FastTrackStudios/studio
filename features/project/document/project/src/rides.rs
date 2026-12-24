//! An item's rides stay with its sound. Its envelopes (its own volume, pan,
//! mute and pitch, and its takes' volumes) count from its start, so a cut
//! that moves its start moves them, and a second item cut from it gets its
//! own.

use automation::{Automation, AutomationAction, AutomationItemAction, Envelope, EnvelopeId, EnvelopeTime, Target};
use item::ItemId;

use crate::{ProjectError, ProjectState};

/// The item `target` is an envelope of, with the same target on another.
fn of_item(target: &Target) -> Option<(ItemId, fn(&Target, ItemId) -> Target)> {
    let on = |target: &Target, to: ItemId| match target {
        Target::ItemVolume(_) => Target::ItemVolume(to),
        Target::ItemPan(_) => Target::ItemPan(to),
        Target::ItemMute(_) => Target::ItemMute(to),
        Target::ItemPitch(_) => Target::ItemPitch(to),
        Target::TakeVolume { lane, .. } => Target::TakeVolume { item: to, lane: *lane },
        other => other.clone(),
    };
    match target {
        Target::ItemVolume(id)
        | Target::ItemPan(id)
        | Target::ItemMute(id)
        | Target::ItemPitch(id)
        | Target::TakeVolume { item: id, .. } => Some((*id, on)),
        _ => None,
    }
}

impl ProjectState {
    /// The envelopes of `id` and what each is on.
    fn rides(&self, id: ItemId) -> impl Iterator<Item = (&Envelope, Target, fn(&Target, ItemId) -> Target)> {
        self.automation.envelopes().iter().filter_map(move |envelope| {
            let target = Target::from_address(&envelope.target)?;
            let (item, on) = of_item(&target)?;
            (item == id).then_some((envelope, target, on))
        })
    }

    /// `envelope` as it plays, in seconds, with its automation items in it.
    fn as_played(&self, envelope: &Envelope) -> Envelope {
        let points = automation::flatten_in_seconds(envelope, &self.automation_items, &self.tempo);
        let same = points.len() == envelope.points.len();
        Envelope {
            points,
            // The same points at other times keep who they are.
            point_ids: if same { envelope.point_ids.clone() } else { Vec::new() },
            time: EnvelopeTime::Seconds,
            ..envelope.clone()
        }
    }

    /// `id`'s start moved `by` seconds later, its sound where it was: its
    /// rides start as much earlier. A point left before the start is kept:
    /// it is there again when the start is pulled back out.
    pub(crate) fn rides_stay(&mut self, id: ItemId, by: f64) -> Result<(), ProjectError> {
        if by == 0.0 {
            return Ok(());
        }
        let moved: Vec<Envelope> = self
            .rides(id)
            .map(|(envelope, ..)| match envelope.time {
                EnvelopeTime::Seconds => envelope.clone(),
                EnvelopeTime::Beats => self.as_played(envelope),
            })
            .collect();
        for mut envelope in moved {
            let on_it: Vec<_> = self.automation_items.on(envelope.id).copied().collect();
            let in_beats = self.automation.get(envelope.id).is_some_and(|was| was.time == EnvelopeTime::Beats);
            if in_beats {
                // Played into its points above.
                self.automation_items = self.automation_items.retain_envelopes(|other| other != envelope.id);
            } else {
                for item in on_it {
                    let action = AutomationItemAction::MoveAutomationItem {
                        id: item.id,
                        at: item.at - by,
                    };
                    self.automation_items = self.automation_items.apply(&self.automation, &action)?;
                }
            }
            for point in &mut envelope.points {
                point.at -= by;
            }
            self.automation = replaced(&self.automation, envelope)?;
        }
        Ok(())
    }

    /// `to`, cut from `from`, `starts` seconds after its start, playing on:
    /// it gets the rides of `from` from there.
    pub(crate) fn rides_go_on(&mut self, from: ItemId, to: ItemId, starts: f64) -> Result<(), ProjectError> {
        let copies: Vec<Envelope> = self
            .rides(from)
            .map(|(envelope, target, on)| Envelope {
                target: on(&target, to).into(),
                ..self.as_played(envelope)
            })
            .collect();
        let next = self.automation.envelopes().iter().map(|envelope| envelope.id.0).max().unwrap_or(0) + 1;
        for (id, mut envelope) in (next..).zip(copies) {
            envelope.id = EnvelopeId(id);
            for point in &mut envelope.points {
                point.at -= starts;
            }
            self.automation = self.automation.apply(&AutomationAction::AddEnvelope { envelope })?;
        }
        Ok(())
    }
}

/// `automation` with `envelope` in place of the one of its id.
fn replaced(automation: &Automation, envelope: Envelope) -> Result<Automation, ProjectError> {
    let without = automation.apply(&AutomationAction::RemoveEnvelope { id: envelope.id })?;
    Ok(without.apply(&AutomationAction::AddEnvelope { envelope })?)
}
