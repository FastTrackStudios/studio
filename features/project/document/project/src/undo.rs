//! What undoes an action: its inverse, worked out before it's applied.
//!
//! Part of the project document: moved out of `lib.rs` as it was.

#[allow(unused_imports)]
use super::*;

impl ProjectAction {
    /// How this action relates to undo, and what its step is called.
    pub fn undo(&self) -> Undo {
        use {
            AutomationAction as A, FxAction as F, GroupAction as G, ItemAction as I, MarkerAction as M, MixerAction as X,
            RoutingAction as R, SnapshotAction as S, TempoAction as E, TrackAction as T,
        };
        Undo::Step(match self {
            ProjectAction::History(_) => return Undo::History,
            ProjectAction::Track(action) => match action {
                T::AddTrack { .. } => "Add track",
                T::RemoveTrack { .. } => "Remove track",
                T::RenameTrack { .. } => "Rename track",
                T::SetTrackEditLock { locked, .. } => {
                    if *locked {
                        "Lock track edits"
                    } else {
                        "Unlock track edits"
                    }
                }
                T::SetTrackType { .. } => "Track type",
                T::SetHeight { .. } => "Track height",
                T::MoveTrack { .. } => "Move track",
            },
            ProjectAction::Item(action) => match action {
                I::AddItem { .. } => "Add item",
                I::RemoveItem { .. } => "Remove item",
                I::MoveItem { .. } | I::PlaceItem { copy: None, .. } => "Move item",
                I::PlaceItem { copy: Some(_), .. } => "Copy item",
                I::TrimItem { .. } => "Trim item",
                I::SplitItem { .. } => "Split item",
                I::SetRate { .. } => "Item rate",
                I::SlipItem { .. } => "Slip item",
                I::SetFades { .. } => "Item fades",
                I::SetItemMute { .. } => "Mute item",
                I::SetItemData { .. } => "Edit item",
                I::SetItemLane { .. } => "Move item to lane",
                I::SetTake { .. } | I::ClearTake { .. } => "Edit take",
                I::RateTake { .. } => "Rate take",
                I::AddTakeMarker { .. } | I::MoveTakeMarker { .. } | I::RemoveTakeMarker { .. } => "Take marker",
                I::SetFadeShape { .. } => "Fade shape",
                I::SetItemOffset { .. } => "Item offset",
                I::SetItemTimebase { .. } => "Item timebase",
                I::SetItemRuler { .. } => "Item tempo",
                I::SetSnapOffset { .. } => "Snap offset",
                I::SetItemLock { .. } => "Lock item",
                I::SetItemGroup { .. } => "Group items",
                I::SetLoopSource { .. } => "Loop source",
                I::SetReverse { .. } => "Reverse item",
                I::SetPitch { .. } | I::SetPreservePitch { .. } => "Item pitch",
                I::AddStretchMarker { .. } | I::SetStretchMarker { .. } | I::RemoveStretchMarker { .. } => "Stretch marker",
                I::SetItemColor { .. } => "Item colour",
                I::RenameItem { .. } => "Rename item",
                I::SetItemNotes { .. } => "Item notes",
            },
            ProjectAction::Tempo(action) => match action {
                E::SetTempoAt { .. } | E::SetPointTempo { .. } | E::SetSongTempo { .. } => "Tempo",
                E::AddTempoPoint { .. } => "Add tempo change",
                E::RemoveTempoPoint { .. } => "Remove tempo change",
                E::MoveTempoPoint { .. } => "Move tempo change",
                E::SetPointSignature { .. } | E::SetSongSignature { .. } => "Meter",
                E::SetPointShape { .. } => "Tempo shape",
                E::ReplaceTempoMap { .. } => "Tempo map",
            },
            ProjectAction::Marker(action) => match action {
                M::AddMarker { .. } => "Add marker",
                M::RemoveMarker { .. } => "Remove marker",
                M::MoveMarker { .. } => "Move marker",
                M::RenameMarker { .. } => "Rename marker",
                M::SetMarkerNumber { .. } | M::SetRegionNumber { .. } => "Number mark",
                M::SetMarkerColor { .. } | M::SetRegionColor { .. } => "Colour",
                M::SetMarkerLane { .. } | M::SetRegionLane { .. } => "Ruler lane",
                M::AddRegion { .. } => "Add region",
                M::RemoveRegion { .. } => "Remove region",
                M::SetRegionBounds { .. } => "Move region",
                M::RenameRegion { .. } => "Rename region",
                M::NameRulerLane { .. } => "Name ruler lane",
            },
            ProjectAction::Routing(action) => match action {
                R::AddSend { .. } => "Add send",
                R::RemoveSend { .. } => "Remove send",
                R::SetSendRoute { .. } => "Reroute send",
                R::SetSendLevel { .. } => "Send level",
                R::SetSendPan { .. } => "Send pan",
                R::SetSendMute { .. } => "Mute send",
                R::SetSendMono { .. } => "Send mono",
                R::SetSendPolarity { .. } => "Send polarity",
                R::SetSendTap { .. } => "Send tap",
                R::SetSendOutput { .. } => "Track output",
                R::SetSendChannels { .. } => "Send channels",
                R::SetSendMidi { .. } => "Send MIDI",
                R::SetParentSend { .. } => "Parent send",
                R::SetEarsOnly { .. } => "Ears only",
                R::SetOutputAudience { .. } => "Who hears an output",
            },
            ProjectAction::Mixer(action) => match action {
                X::SetVolume { .. } => "Track volume",
                X::SetVolumeLocked { .. } => "Lock volume",
                X::SetPan { .. } => "Track pan",
                X::SetMute { .. } | X::MuteAll { .. } => "Mute track",
                X::SetPolarity { .. } => "Polarity",
                X::SetSolo { .. } | X::SoloOnly { .. } | X::ClearSolo => "Solo track",
                X::SetRecordArm { .. } => "Arm track",
                X::ArmAll { armed: true } => "Arm every track",
                X::ArmAll { armed: false } => "Disarm every track",
                X::SetMonitoring { .. } => "Monitoring",
                X::SetRecord { .. } => "Track record mode",
                X::SetInput { .. } => "Track input",
                X::SetMidiOutput { .. } => "Track MIDI output",
                X::SetWidth { .. } => "Track width",
                X::SetPanMode { .. } | X::SetPanLaw { .. } | X::SetDualPan { .. } | X::SetDefaultPanning { .. } => "Pan mode",
                X::SetSoloSafe { .. } | X::SetSoloMode { .. } | X::SetExclusiveSolo { .. } => "Solo mode",
                X::SetParentOffset { .. } => "Parent channel",
                X::SetColor { .. } => "Track colour",
                X::SetIcon { .. } => "Track icon",
                X::SetTrim { .. } => "Track trim",
                X::SetNotes { .. } => "Track notes",
                X::SetShownInArrangement { .. } | X::SetShownInMixer { .. } => "Track visibility",
                X::SetMasterOutputs { .. } => "Master outputs",
                X::SetTrackViews { .. } => "Save track views",
                X::SetReference { .. } => "Reference",
            },
            ProjectAction::Grouped { grouped } => return ProjectAction::Mixer(grouped.clone()).undo(),
            ProjectAction::Group(action) => match action {
                G::CreateGroup { .. } | G::PutGroup { .. } => "Add group",
                G::DeleteGroup { .. } => "Remove group",
                G::RenameGroup { .. } => "Rename group",
                G::SetGroupEnabled { .. } | G::SetGanging { .. } => "Grouping",
                G::SetLinked { .. } | G::SetMemberRole { .. } | G::SetModifier { .. } => "Group settings",
                G::AddMember { .. } | G::RemoveMember { .. } => "Group members",
                G::AssignVca { .. } | G::UnassignVca { .. } => "VCA",
            },
            ProjectAction::Snapshot(action) => match action {
                S::TakeSnapshot { .. } | S::UpdateSnapshot { .. } | S::KeepSnapshot { .. } => "Take mix snapshot",
                S::RecallSnapshot { .. } => "Recall mix snapshot",
                S::CompareSnapshot { .. } => "Compare mix snapshot",
                S::SetRecallSafe { .. } => "Recall safe",
                S::WriteSnapshot { .. } => "Write mix snapshot",
                S::RenameSnapshot { .. } | S::MoveSnapshot { .. } => "Mix snapshots",
                S::PlaceSnapshot { .. } | S::MovePlacedSnapshot { .. } => "Place mix snapshot",
                S::RemovePlacedSnapshot { .. } => "Remove mix snapshot's place",
                S::DeleteSnapshot { .. } => "Remove mix snapshot",
            },
            ProjectAction::Fx(action) => match action {
                F::AddEffect { .. } => "Add effect",
                F::RemoveEffect { .. } => "Remove effect",
                F::MoveEffect { .. } => "Move effect",
                F::ReplaceEffect { .. } => "Replace effect",
                F::RenameEffect { .. } => "Rename effect",
                F::SetEffectEnabled { .. } => "Bypass effect",
                F::SetEffectOffline { .. } => "Effect offline",
                F::SetEffectWet { .. } => "Effect wet",
                F::SetParameter { .. } | F::RemoveParameter { .. } => "Effect parameter",
                F::SetEffectState { .. } => "Effect state",
            },
            ProjectAction::Effects(action) => effects_undo_name(&action.action),
            ProjectAction::EffectsMove(_) => "Move effect",
            ProjectAction::Lanes(action) => match lanes::undo_name(&action.action) {
                Some(name) => name,
                None => return Undo::Unstepped,
            },
            ProjectAction::Takes(TakesAction::ExplodeTakes { .. }) => "Explode takes to lanes",
            ProjectAction::Takes(TakesAction::ImplodeTakes { .. }) => "Implode lanes to takes",
            ProjectAction::Timebase(_) => "Timebase",
            ProjectAction::Fixture(action) => match action {
                FixtureAction::AddType { .. } => "Add fixture type",
                FixtureAction::ReplaceType { .. } | FixtureAction::AddAlias { .. } => "Edit fixture type",
                FixtureAction::RemoveType { .. } => "Remove fixture type",
            },
            ProjectAction::Patch(action) => match action {
                PatchAction::AddFixture { .. } | PatchAction::AddFixtures { .. } => "Add fixture",
                PatchAction::RemoveFixture { .. } => "Remove fixture",
                PatchAction::SetAddresses { .. } => "Patch fixture",
                PatchAction::SetType { .. }
                | PatchAction::RenumberFixture { .. }
                | PatchAction::SetName { .. }
                | PatchAction::SetLabel { .. }
                | PatchAction::SetGel { .. }
                | PatchAction::SetTags { .. }
                | PatchAction::SetCell { .. } => "Edit fixture",
                PatchAction::SetPlacement { .. } => "Hang fixture",
                PatchAction::AddFixtureGroup { .. }
                | PatchAction::SetFixtureGroup { .. }
                | PatchAction::RenameFixtureGroup { .. }
                | PatchAction::RemoveFixtureGroup { .. }
                | PatchAction::MoveFixtureGroup { .. } => "Fixture group",
                PatchAction::SetFocusPoint { .. } | PatchAction::RemoveFocusPoint { .. } => "Focus point",
                PatchAction::SetVenue { .. } => "Venue",
                PatchAction::SetBindings { .. } => "Role bindings",
            },
            ProjectAction::TrackMarks(action) => match action {
                TrackMarkAction::AddTrackMarker { .. } | TrackMarkAction::SetTrackMarkers { .. } => "Track markers",
                TrackMarkAction::AddTrackRegion { .. } => "Add track region",
                TrackMarkAction::RemoveTrackMarks { .. } => "Remove track marks",
                TrackMarkAction::SetTrackRegionBounds { .. }
                | TrackMarkAction::SetTrackRegionKind { .. }
                | TrackMarkAction::SetTrackRegionNote { .. }
                | TrackMarkAction::SetTrackRegionOrigin { .. } => "Edit track region",
            },
            ProjectAction::PointsOfInterest(_) => "Points of interest",
            ProjectAction::MixVariants(action) => match action {
                MixVariantAction::KeepMixVariant { .. } => "Keep mix variant",
                MixVariantAction::SwitchMixVariant { .. } => "Switch mix variant",
                _ => "Mix variants",
            },
            ProjectAction::CompHolds(_) => "Comp holds",
            ProjectAction::SongKey(action) => match action {
                SongKeyAction::ChangeSongKey { .. } => "Change key",
                SongKeyAction::SetKeyChange { .. } | SongKeyAction::RemoveKeyChange { .. } => "Key change",
            },
            ProjectAction::SongChart(_) => "Chart",
            ProjectAction::Safety(action) => match action {
                SafetyAction::Panic => "Panic",
                SafetyAction::ClearPanic => "Clear panic",
                _ => "Lighting safety",
            },
            ProjectAction::Declared(_) => "Declared findings",
            ProjectAction::SeekPreroll(_) => "Seek pre-roll",
            ProjectAction::MidiChase(_) => "MIDI chase",
            ProjectAction::SongTracks(_) => "Track template",
            // An agent writes in the window of the person it works for:
            // their undo is for what they did.
            ProjectAction::Comments(action) if action.is_an_agents() => return Undo::Unstepped,
            ProjectAction::Comments(action) => match action {
                CommentAction::AddComment { comment } if comment.is_reply() => "Reply",
                CommentAction::AddComment { .. } => "Comment",
                CommentAction::EditComment { .. } => "Edit comment",
                CommentAction::SetCommentDone { done: true, .. } => "Comment done",
                CommentAction::SetCommentDone { done: false, .. } => "Reopen comment",
                CommentAction::RemoveComment { .. } => "Remove comment",
            },
            ProjectAction::ScriptState(_) => "Script state",
            ProjectAction::ClipGrid(action) => match action {
                ClipGridAction::AddScene { .. } => "Add scene",
                ClipGridAction::RenameScene { .. } => "Rename scene",
                ClipGridAction::MoveScene { .. } => "Move scene",
                ClipGridAction::RemoveScene { .. } => "Remove scene",
                ClipGridAction::SetClip { .. } => "Set clip",
                ClipGridAction::RemoveClip { .. } => "Empty clip slot",
                ClipGridAction::SetClipFollow { .. } => "Clip goes on",
                ClipGridAction::SetQuantize { .. } => "Clip launch beat",
            },
            ProjectAction::Palette(_) => "Palettes",
            ProjectAction::Desk(_) => "Desk",
            ProjectAction::Levelers(_) => "Vocal leveling",
            ProjectAction::AutomationItems(_) => "Automation items",
            ProjectAction::Revert(_) => "Revert step",
            ProjectAction::LiveTracks(_) => "Render live",
            ProjectAction::NoteMap(_) => "Note names",
            ProjectAction::Show(action) => match action {
                ShowAction::RenameShow { .. } | ShowAction::SetProfile { .. } | ShowAction::SetShowVenue { .. } => "Show",
                ShowAction::AddList { .. } => "Add cue list",
                ShowAction::RemoveList { .. } => "Remove cue list",
                ShowAction::RenameList { .. } | ShowAction::SetListPlayback { .. } | ShowAction::SetTriggers { .. } => "Cue list",
                ShowAction::AddCue { .. } | ShowAction::CopyCue { .. } => "Add cue",
                ShowAction::DeleteCue { .. } => "Delete cue",
                ShowAction::MoveCue { .. } => "Move cue",
                ShowAction::RenumberCues { .. } | ShowAction::SetCueNumber { .. } => "Number cues",
                ShowAction::Record { .. } => "Record cue",
                ShowAction::ReplaceCues { .. } => "Replace cues",
                ShowAction::SetLibrary { .. } => "Show library",
                ShowAction::SetCueName { .. }
                | ShowAction::SetCueNote { .. }
                | ShowAction::SetCueAppearance { .. }
                | ShowAction::SetTiming { .. }
                | ShowAction::SetTrigger { .. }
                | ShowAction::SetPosition { .. }
                | ShowAction::SetMoveInBlack { .. }
                | ShowAction::SetTracking { .. }
                | ShowAction::SetRelease { .. }
                | ShowAction::SetCommands { .. }
                | ShowAction::SetValues { .. }
                | ShowAction::AddPart { .. }
                | ShowAction::ReplacePart { .. }
                | ShowAction::RemovePart { .. }
                | ShowAction::SetEffectParam { .. } => "Edit cue",
            },
            ProjectAction::Editing(action) => match action {
                EditingAction::AddEditGroup { .. } => "Add edit group",
                EditingAction::RemoveEditGroup { .. } => "Remove edit group",
                EditingAction::RenameEditGroup { .. }
                | EditingAction::SetGroupTracks { .. }
                | EditingAction::SetTrackLanes { .. }
                | EditingAction::SetTrackKind { .. }
                | EditingAction::LinkGroup { .. } => "Edit group",
                EditingAction::SetPreset { .. }
                | EditingAction::SetSettings { .. }
                | EditingAction::SetDetectSettings { .. }
                | EditingAction::SetNoteMap { .. }
                | EditingAction::SetPlan { .. } => "Edit settings",
                EditingAction::AddEvent { .. }
                | EditingAction::RemoveEditEvents { .. }
                | EditingAction::ForgetEvents { .. }
                | EditingAction::MoveEvent { .. }
                | EditingAction::MarkEvents { .. }
                | EditingAction::RenameEvents { .. }
                | EditingAction::ReplaceFound { .. }
                | EditingAction::SetPlaced { .. } => "Edit events",
                EditingAction::AcceptPlaces { .. } => "Accept places",
                EditingAction::AddZone { .. }
                | EditingAction::EditZone { .. }
                | EditingAction::RemoveZone { .. }
                | EditingAction::ReplaceFoundZones { .. } => "Edit zones",
            },
            ProjectAction::Automation(action) => match action {
                A::AddEnvelope { .. } => "Add envelope",
                A::RemoveEnvelope { .. } => "Remove envelope",
                A::SetAutomationFollowsItems { .. } => "Automation follows items",
                A::SetEnvelopeMode { .. } | A::SetTrackMode { .. } => "Automation mode",
                A::SetEnvelopeBypassed { .. } => "Bypass envelope",
                A::RemapEnvelope { .. } => "Envelope target",
                A::SetEnvelopeTime { .. } => "Envelope time base",
                A::ShowEnvelope { .. }
                | A::SetLaneHeight { .. }
                | A::SetEnvelopePlacement { .. }
                | A::SetEnvelopeColour { .. }
                | A::SetEnvelopeOrder { .. } => "Automation lane",
                A::SetDefaultShape { .. } => "Default shape",
                A::SetEnvelopeScaling { .. } => "Envelope scaling",
                A::SetEnvelopeArmed { .. } => "Arm envelope",
                A::AddPoint { .. }
                | A::RemovePoint { .. }
                | A::SetPoint { .. }
                | A::MovePoint { .. }
                | A::PlacePoint { .. }
                | A::DeletePoint { .. } => "Edit automation",
                A::WritePoints { .. } => "Write automation",
                A::MovePoints { .. } | A::StretchPoints { .. } | A::TiltPoints { .. } => "Move automation",
                A::ScalePoints { .. } | A::OffsetPoints { .. } | A::CompressPoints { .. } => "Scale automation",
                A::SetShapes { .. } | A::RampBetween { .. } => "Automation shape",
                A::ThinPoints { .. } => "Thin automation",
                A::SmoothSpan { .. } => "Smooth automation",
                A::ShiftSpan { .. } | A::CutSpan { .. } => "Cut automation",
                A::CopySpan { .. } | A::PasteSpan { .. } => "Paste automation",
                A::ClearEnvelope { .. } => "Clear automation",
                A::WriteAuthored { .. } => "Write automation",
                A::ShowEnvelopes { .. } | A::ArmEnvelopes { .. } | A::BypassEnvelopes { .. } => "Automation lanes",
                A::RemoveEmptyEnvelopes { .. } | A::Unautomate { .. } => "Remove envelopes",
                A::Automate { .. } => "Automate",
                A::AutomateBySection { .. } => "Automate sections",
                A::BakeModulation { .. } => "Modulation to automation",
                A::SetOver { .. } => "Change a section",
                A::CarryOver { .. } => "Move a section's settings",
                A::ClearAuthored { .. } => "Clear written automation",
                A::ClearPoints { .. } => "Clear automation",
            },
            ProjectAction::Recording(action) => match action {
                RecordingAction::SetRecordMode { .. } => "Record mode",
                RecordingAction::SetTakeLanePolicy { .. } => "Take lanes",
                RecordingAction::SetPreRoll { .. } | RecordingAction::DoublePreRoll | RecordingAction::HalvePreRoll => "Pre-roll",
                RecordingAction::SetPreRollOn { .. } => "Pre-roll",
                RecordingAction::SetCountIn { .. } => "Count-in",
                RecordingAction::SetPostRoll { .. } | RecordingAction::SetPostRollOn { .. } => "Post-roll",
                RecordingAction::SetRecordOffset { .. } => "Record offset",
                RecordingAction::SetMidiMerge { .. } => "MIDI recording",
                RecordingAction::SetInputQuantize { .. } => "Input quantise",
                RecordingAction::SetClickWhen { .. } => "When it clicks",
            },
        })
    }
}
