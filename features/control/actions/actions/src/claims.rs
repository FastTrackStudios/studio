//! What an edit asks of who else is working in the song
//! ([`session::claims`]): the part it changes, and whether two people may
//! change that at once.
//!
//! Most edits may meet and are merged. One at a time are the tempo, the key,
//! and taking out a whole track: a merge has no good answer for those. Two
//! bulk edits that overlap (a quantise, a transpose) aren't here: one whole
//! edit of the two stands (`features/session/sync/CONFLICTS.md`).

use alloc::vec::Vec;

use automation::{AutomationAction, EnvelopeId};
use item::{ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use parameters::{Address, Holder, strip};
use project::{ProjectAction, ProjectState, lanes};
use routing::{RoutingAction, SendId};
use session::{
    Author, Session, SessionError,
    claims::{Strength, Target},
};
use song_key::SongKeyAction;
use track::{TrackAction, TrackId};

/// The part of `project` an action changes, and how many may at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Needs {
    pub what: Target,
    pub strength: Strength,
}

fn soft(what: Target) -> Needs {
    Needs {
        what,
        strength: Strength::Soft,
    }
}

fn hard(what: Target) -> Needs {
    Needs {
        what,
        strength: Strength::Hard,
    }
}

const fn on_track(track: TrackId) -> Target {
    Target::Track { track }
}

const fn on_item(item: ItemId) -> Target {
    Target::Item { item }
}

/// The track `what` is on, in `project`.
#[must_use]
pub fn track_of(project: &ProjectState, what: Target) -> Option<TrackId> {
    match what {
        Target::Item { item } => project.items.get(item).map(|item| item.track),
        Target::Effect { block } => match project.effects.block(block)?.0 {
            effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track) => Some(track),
            effect_chains::Owner::Item(item) => track_of(project, on_item(item)),
            effect_chains::Owner::Master | effect_chains::Owner::Monitoring | effect_chains::Owner::Mastering => None,
        },
        Target::Track { track } => Some(track),
        Target::Tempo | Target::Key | Target::Session => None,
    }
}

/// What the parameter at `address` is part of.
fn part_of(project: &ProjectState, address: &Address) -> Target {
    match address.holder {
        Holder::Track(track) => on_track(TrackId(track)),
        Holder::Send(send) => sent_from(project, SendId(send)),
        Holder::Item(item) | Holder::Take { item, .. } => on_item(ItemId(item)),
        Holder::Slot(block) => Target::Effect { block },
        Holder::Master | Holder::Project | Holder::Lighting | Holder::Video => Target::Session,
    }
}

fn sent_from(project: &ProjectState, send: SendId) -> Target {
    project.routing.send(send).map_or(Target::Session, |send| on_track(send.from))
}

fn of_envelope(project: &ProjectState, id: EnvelopeId) -> Target {
    project
        .automation
        .get(id)
        .map_or(Target::Session, |envelope| part_of(project, &envelope.target))
}

const fn of_strip(id: StripId) -> Target {
    match id {
        StripId::Track(track) => on_track(track),
        StripId::Master(_) => Target::Session,
    }
}

const fn of_owner(owner: effect_chains::Owner) -> Target {
    match owner {
        effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track) => on_track(track),
        effect_chains::Owner::Item(item) => on_item(item),
        effect_chains::Owner::Master | effect_chains::Owner::Monitoring | effect_chains::Owner::Mastering => Target::Session,
    }
}

/// What `action` asks for in `project`. What has no part of its own that can
/// be claimed (a marker, a send's group) is part of the whole song.
#[must_use]
pub fn needs(project: &ProjectState, action: &ProjectAction) -> Needs {
    match action {
        ProjectAction::Tempo(_) => hard(Target::Tempo),
        ProjectAction::SongKey(
            SongKeyAction::SetKeyChange { .. } | SongKeyAction::RemoveKeyChange { .. } | SongKeyAction::ChangeSongKey { .. },
        ) => hard(Target::Key),
        ProjectAction::Track(action) => match action {
            TrackAction::RemoveTrack { id } => hard(on_track(*id)),
            TrackAction::AddTrack { .. } => soft(Target::Session),
            TrackAction::SetTrackEditLock { id, .. }
            | TrackAction::SetTrackType { id, .. }
            | TrackAction::RenameTrack { id, .. }
            | TrackAction::SetHeight { id, .. }
            | TrackAction::MoveTrack { id, .. } => soft(on_track(*id)),
        },
        ProjectAction::Item(ItemAction::AddItem { item }) => soft(on_track(item.track)),
        ProjectAction::Item(action) => soft(on_item(item_of(action))),
        ProjectAction::Mixer(action) | ProjectAction::Grouped { grouped: action } => soft(strip_of(action)),
        ProjectAction::Routing(action) => soft(match action {
            RoutingAction::AddSend { send } => on_track(send.from),
            RoutingAction::SetParentSend { track, .. } | RoutingAction::SetEarsOnly { track, .. } => on_track(*track),
            RoutingAction::SetOutputAudience { .. } => Target::Session,
            RoutingAction::RemoveSend { id }
            | RoutingAction::SetSendRoute { id, .. }
            | RoutingAction::SetSendLevel { id, .. }
            | RoutingAction::SetSendPan { id, .. }
            | RoutingAction::SetSendMute { id, .. }
            | RoutingAction::SetSendMono { id, .. }
            | RoutingAction::SetSendPolarity { id, .. }
            | RoutingAction::SetSendTap { id, .. }
            | RoutingAction::SetSendOutput { id, .. }
            | RoutingAction::SetSendChannels { id, .. }
            | RoutingAction::SetSendMidi { id, .. } => sent_from(project, *id),
        }),
        ProjectAction::Effects(action) => soft(of_owner(action.owner)),
        ProjectAction::EffectsMove(effect_chains::EffectsMove::MoveBlockToChain { owner, .. }) => soft(of_owner(*owner)),
        ProjectAction::Automation(action) => soft(automated(project, action)),
        ProjectAction::Lanes(action) => soft(match action.owner {
            lanes::Owner::Track(track) => on_track(track),
            lanes::Owner::Item(item) => on_item(item),
        }),
        ProjectAction::CompHolds(action) => soft(on_track(action.group)),
        ProjectAction::Takes(lanes::TakesAction::ExplodeTakes { item, .. }) => soft(on_item(*item)),
        ProjectAction::Takes(lanes::TakesAction::ImplodeTakes { items }) => {
            soft(items.first().map_or(Target::Session, |item| on_item(*item)))
        }
        ProjectAction::ScriptState(
            script_state::ScriptStateAction::SetScriptState { track, .. }
            | script_state::ScriptStateAction::RemoveScriptState { track, .. },
        ) => soft(track.map_or(Target::Session, on_track)),
        ProjectAction::Marker(_)
        | ProjectAction::Group(_)
        | ProjectAction::Snapshot(_)
        | ProjectAction::Fx(_)
        | ProjectAction::Recording(_)
        | ProjectAction::Timebase(_)
        | ProjectAction::Editing(_)
        | ProjectAction::Fixture(_)
        | ProjectAction::Patch(_)
        | ProjectAction::Show(_)
        | ProjectAction::TrackMarks(_)
        | ProjectAction::PointsOfInterest(_)
        | ProjectAction::MixVariants(_)
        | ProjectAction::SongChart(_)
        | ProjectAction::Safety(_)
        | ProjectAction::Palette(_)
        | ProjectAction::Desk(_)
        | ProjectAction::Levelers(_)
        | ProjectAction::AutomationItems(_)
        | ProjectAction::LiveTracks(_)
        | ProjectAction::NoteMap(_)
        | ProjectAction::ClipGrid(_)
        | ProjectAction::Declared(_)
        | ProjectAction::SeekPreroll(_)
        | ProjectAction::MidiChase(_)
        | ProjectAction::SongTracks(_)
        | ProjectAction::Comments(_)
        | ProjectAction::History(_)
        | ProjectAction::Revert(_) => soft(Target::Session),
    }
}

fn item_of(action: &ItemAction) -> ItemId {
    match action {
        ItemAction::AddItem { item } => item.id,
        ItemAction::RemoveItem { id }
        | ItemAction::MoveItem { id, .. }
        | ItemAction::PlaceItem { id, .. }
        | ItemAction::TrimItem { id, .. }
        | ItemAction::SplitItem { id, .. }
        | ItemAction::SetRate { id, .. }
        | ItemAction::SetFades { id, .. }
        | ItemAction::SlipItem { id, .. }
        | ItemAction::SetItemMute { id, .. }
        | ItemAction::SetItemData { id, .. }
        | ItemAction::SetItemLane { id, .. }
        | ItemAction::SetTake { id, .. }
        | ItemAction::ClearTake { id, .. }
        | ItemAction::RateTake { id, .. }
        | ItemAction::AddTakeMarker { id, .. }
        | ItemAction::MoveTakeMarker { id, .. }
        | ItemAction::RemoveTakeMarker { id, .. }
        | ItemAction::SetFadeShape { id, .. }
        | ItemAction::SetItemOffset { id, .. }
        | ItemAction::SetItemTimebase { id, .. }
        | ItemAction::SetItemRuler { id, .. }
        | ItemAction::SetSnapOffset { id, .. }
        | ItemAction::SetItemLock { id, .. }
        | ItemAction::SetItemGroup { id, .. }
        | ItemAction::SetLoopSource { id, .. }
        | ItemAction::SetReverse { id, .. }
        | ItemAction::SetPitch { id, .. }
        | ItemAction::SetPreservePitch { id, .. }
        | ItemAction::AddStretchMarker { id, .. }
        | ItemAction::SetStretchMarker { id, .. }
        | ItemAction::RemoveStretchMarker { id, .. }
        | ItemAction::SetItemColor { id, .. }
        | ItemAction::SetItemNotes { id, .. }
        | ItemAction::RenameItem { id, .. } => *id,
    }
}

fn strip_of(action: &MixerAction) -> Target {
    match action {
        MixerAction::SetVolume { id, .. }
        | MixerAction::SetVolumeLocked { id, .. }
        | MixerAction::SetPan { id, .. }
        | MixerAction::SetMute { id, .. }
        | MixerAction::SetPolarity { id, .. }
        | MixerAction::SetWidth { id, .. }
        | MixerAction::SetPanMode { id, .. }
        | MixerAction::SetPanLaw { id, .. }
        | MixerAction::SetDualPan { id, .. } => of_strip(*id),
        MixerAction::SetSolo { id, .. }
        | MixerAction::SoloOnly { id }
        | MixerAction::SetRecordArm { id, .. }
        | MixerAction::SetMonitoring { id, .. }
        | MixerAction::SetRecord { id, .. }
        | MixerAction::SetInput { id, .. }
        | MixerAction::SetMidiOutput { id, .. }
        | MixerAction::SetTrim { id, .. }
        | MixerAction::SetSoloSafe { id, .. }
        | MixerAction::SetParentOffset { id, .. }
        | MixerAction::SetColor { id, .. }
        | MixerAction::SetIcon { id, .. }
        | MixerAction::SetNotes { id, .. }
        | MixerAction::SetShownInArrangement { id, .. }
        | MixerAction::SetShownInMixer { id, .. } => on_track(*id),
        MixerAction::SetTrackViews { .. }
        | MixerAction::ClearSolo
        | MixerAction::MuteAll { .. }
        | MixerAction::ArmAll { .. }
        | MixerAction::SetDefaultPanning { .. }
        | MixerAction::SetSoloMode { .. }
        | MixerAction::SetExclusiveSolo { .. }
        | MixerAction::SetMasterOutputs { .. }
        | MixerAction::SetReference { .. } => Target::Session,
    }
}

fn automated(project: &ProjectState, action: &AutomationAction) -> Target {
    use AutomationAction as A;
    match action {
        A::AddEnvelope { envelope } => part_of(project, &envelope.target),
        A::Automate { address, .. }
        | A::Unautomate { address, .. }
        | A::BakeModulation { address, .. }
        | A::CopySpan { to: address, .. } => part_of(project, address),
        A::RemoveEnvelope { id }
        | A::SetEnvelopeMode { id, .. }
        | A::SetEnvelopeBypassed { id, .. }
        | A::SetEnvelopePlacement { id, .. }
        | A::SetDefaultShape { id, .. }
        | A::SetEnvelopeScaling { id, .. }
        | A::SetEnvelopeColour { id, .. }
        | A::SetEnvelopeOrder { id, .. }
        | A::SetEnvelopeTime { id, .. }
        | A::RemapEnvelope { id, .. }
        | A::ShowEnvelope { id, .. }
        | A::SetEnvelopeArmed { id, .. }
        | A::SetLaneHeight { id, .. }
        | A::AddPoint { id, .. }
        | A::PlacePoint { id, .. }
        | A::MovePoint { id, .. }
        | A::DeletePoint { id, .. }
        | A::RemovePoint { id, .. }
        | A::SetPoint { id, .. }
        | A::WritePoints { id, .. }
        | A::RampBetween { id, .. }
        | A::ThinPoints { id, .. }
        | A::SmoothSpan { id, .. }
        | A::ShiftSpan { id, .. }
        | A::CutSpan { id, .. }
        | A::PasteSpan { id, .. }
        | A::ClearEnvelope { id }
        | A::WriteAuthored { id, .. }
        | A::ClearAuthored { id, .. }
        | A::ClearPoints { id, .. } => of_envelope(project, *id),
        A::MovePoints { set, .. }
        | A::StretchPoints { set, .. }
        | A::ScalePoints { set, .. }
        | A::OffsetPoints { set, .. }
        | A::CompressPoints { set, .. }
        | A::TiltPoints { set, .. }
        | A::SetShapes { set, .. } => of_envelope(project, set.envelope),
        A::SetTrackMode { .. }
        | A::SetAutomationFollowsItems { .. }
        | A::ShowEnvelopes { .. }
        | A::ArmEnvelopes { .. }
        | A::BypassEnvelopes { .. }
        | A::RemoveEmptyEnvelopes { .. }
        | A::SetOver { .. }
        | A::AutomateBySection { .. }
        | A::CarryOver { .. } => Target::Session,
    }
}

/// The controls `action` moves that a hand can hold.
fn moved(action: &ProjectAction) -> Vec<Address> {
    let of = |id: StripId, name: &str| {
        let holder = match id {
            StripId::Track(track) => Holder::Track(track.0),
            StripId::Master(_) => Holder::Master,
        };
        alloc::vec![Address::new(holder, name)]
    };
    match action {
        ProjectAction::Mixer(action) | ProjectAction::Grouped { grouped: action } => match action {
            MixerAction::SetVolume { id, .. } => of(*id, strip::VOLUME),
            MixerAction::SetPan { id, .. } => of(*id, strip::PAN),
            MixerAction::SetWidth { id, .. } => of(*id, strip::WIDTH),
            MixerAction::SetTrim { id, .. } => of(StripId::Track(*id), mixer::INPUT_TRIM),
            _ => Vec::new(),
        },
        ProjectAction::Routing(RoutingAction::SetSendLevel { id, .. }) => alloc::vec![Address::new(Holder::Send(id.0), strip::VOLUME)],
        ProjectAction::Routing(RoutingAction::SetSendPan { id, .. }) => alloc::vec![Address::new(Holder::Send(id.0), strip::PAN)],
        _ => Vec::new(),
    }
}

/// Whether `by` may make `edits`, one step, with who else is in `session`
/// and what they're working on.
///
/// # Errors
/// The first control somebody else holds, or the first part somebody else's
/// work keeps this from.
pub fn check(session: &Session, by: Author, project: &ProjectState, edits: &[ProjectAction]) -> Result<(), SessionError> {
    // Alone, nobody is asked, however large the step.
    if session.devices().iter().all(|device| device.author.person == by.person) {
        return Ok(());
    }
    let track = |what| track_of(project, what);
    for edit in edits {
        if let Some(by) = moved(edit).iter().find_map(|address| session.holder_of(by, address)) {
            return Err(SessionError::Held { by });
        }
        let Needs { what, strength } = needs(project, edit);
        if let Some((by, theirs)) = session.in_the_way(by, what, strength, &track) {
            return Err(SessionError::Claimed { by, what: theirs.what });
        }
        // A hand on a strip is somebody working on its track.
        if let (Target::Track { track: gone }, Strength::Hard) = (what, strength) {
            let held = session
                .devices()
                .iter()
                .filter(|device| device.author.person != by.person)
                .find(|device| {
                    let mut hands = device.presence.mixer.iter();
                    hands.any(|hand| track_of(project, part_of(project, &hand.address)) == Some(gone))
                });
            if let Some(device) = held {
                return Err(SessionError::Claimed {
                    by: device.author.person,
                    what,
                });
            }
        }
    }
    Ok(())
}
