//! Patch changes mapped to the track's own Signal fx (#1145): the track
//! whose fx holds a loaded Signal profile answers a sound with its patch of
//! that name, the parameter being the fx block's `patch` (its first), the
//! value the patch's place. Only an assembly depends on it.
//!
//! What knows numbers, not names, is asked by program change: a hosted
//! plug-in (Signal as a CLAP) or hardware on the track's MIDI output. The
//! track's note names say which program each sound is
//! ([`note_map::ProgramName`]), so one song's "Verse clean" is program 3 on
//! one rig and bank 2, program 40 on another; [`as_program`] makes the item
//! the MIDI the track's instrument is sent, played, read ahead and caught up
//! with as any other.
//!
//! The values an item sets (`value.<name>`) turn the track's macro knobs of
//! those names from its start ([`knob_points`]).

use item::Item;
use midi_item::{Body, Event, EventId, Message, MidiItem};
use parameters::{Address, Holder, ParameterId};
use patch_change::{PatchChange, Resolved, SoundTarget, place_value, resolve_in_profile, sounds_in_profile};
use signal_performance::Profile;
use track::TrackId;

/// A track's Signal fx and the profile it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalRig {
    /// The fx block's number in the project.
    pub block: u64,
    pub profile: Profile,
}

/// A Signal fx state read as a whole profile, if it is one (valid).
#[must_use]
pub fn profile_in_state(state: &str) -> Option<Profile> {
    let profile: Profile = serde_json::from_str(state).ok()?;
    profile.validate().ok().map(|()| profile)
}

impl LocalRig {
    /// The rig on `track` in `project`: the first Signal fx of its chain
    /// that holds a profile. None when it holds none.
    #[must_use]
    pub fn on_track(project: &project::ProjectState, track: TrackId) -> Option<LocalRig> {
        let chain = project.effects.chain(effect_chains::Owner::Track(track))?;
        chain.lanes.iter().flat_map(|lane| &lane.blocks).find_map(|block| {
            let signal = matches!(&block.kind, signal::BlockKind::Signal(kind) if kind == "signal" || kind == "rig");
            let profile = signal.then(|| profile_in_state(block.state.as_deref()?)).flatten()?;
            Some(LocalRig {
                block: block.id.parse().ok()?,
                profile,
            })
        })
    }

    fn address(&self) -> Address {
        Address::new(Holder::Slot(self.block), ParameterId::Number(0))
    }
}

impl SoundTarget for LocalRig {
    fn resolve(&self, sound: &str) -> Option<Resolved> {
        let (place, name, colour) = resolve_in_profile(&self.profile, sound)?;
        Some(Resolved {
            address: self.address(),
            value: place_value(place),
            name,
            colour,
        })
    }

    fn sounds(&self) -> Vec<(String, Resolved)> {
        sounds_in_profile(&self.profile)
            .into_iter()
            .map(|(name, place, colour)| {
                (
                    name.clone(),
                    Resolved {
                        address: self.address(),
                        value: place_value(place),
                        name,
                        colour,
                    },
                )
            })
            .collect()
    }

    /// The patch the profile opens on (its playing one).
    fn opening(&self) -> Option<Resolved> {
        self.resolve(&self.profile.playing_id())
    }
}

/// The patch change `item` as MIDI: the program its track names so, on the
/// program's channel, its bank first. `None` when it isn't one, when the
/// track names no such program, or when the track's own Signal fx has the
/// sound (it plays it itself).
#[must_use]
pub fn as_program(project: &project::ProjectState, item: &Item) -> Option<Item> {
    let change = PatchChange::from_data(&item.data).filter(|_| item.kind == patch_change::KIND)?;
    let program = project.note_maps.programs(item.track).iter().find(|each| each.name == change.sound)?;
    if LocalRig::on_track(project, item.track).is_some_and(|rig| rig.resolve(&change.sound).is_some()) {
        return None;
    }
    let bank = program.bank.map(|bank| [(0, bank >> 7), (32, bank & 0x7f)]);
    let messages = bank
        .into_iter()
        .flatten()
        .map(|(controller, value)| Message::Controller {
            controller,
            value: value as u8,
        })
        .chain([Message::Program {
            program: program.program,
        }]);
    let mut content = MidiItem::new();
    for (id, message) in (0..).zip(messages) {
        let body = Body::Channel {
            channel: program.channel.unwrap_or(0),
            message,
            shape: midi_item::CurveShape::default(),
        };
        content.events.insert(EventId(id), Event { at: 0, body });
    }
    // From its start, wherever a cut left its offset.
    let made = content.item(item.id, item.track, item.position, item.length);
    Some(Item {
        muted: item.muted,
        ..made
    })
}

/// Where `items` (one track's) turn its macro knob called `knob`: a step at
/// each patch change that sets it, held to the next that does; before the
/// first, where the knob `stands`. Empty when none sets it.
#[must_use]
pub fn knob_points<'a>(items: impl IntoIterator<Item = &'a Item>, knob: &str, stands: f64) -> Vec<curve::Point> {
    let step = |at, value: f64| curve::Point {
        at,
        value: value.clamp(0.0, 1.0),
        shape: curve::Shape::Square,
        tension: 0.0,
    };
    let mut points: Vec<curve::Point> = items
        .into_iter()
        .filter(|item| item.kind == patch_change::KIND && !item.muted)
        .filter_map(|item| {
            let change = PatchChange::from_data(&item.data)?;
            let (_, value) = change.values.iter().find(|(name, _)| name == knob)?;
            Some(step(item.position, *value))
        })
        .collect();
    points.sort_by(|a, b| a.at.total_cmp(&b.at));
    if points.first().is_some_and(|first| first.at > 0.0) {
        points.insert(0, step(0.0, stands));
    }
    points
}

#[cfg(test)]
mod tests;
