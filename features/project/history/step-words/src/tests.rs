use comping::{CompingAction, Lane, LaneId};
use effect_chains::{EffectsAction, Owner};
use history::ChangeKind;
use item::{Item, ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use project::{
    ProjectAction, ProjectState,
    lanes::{LaneAction, Owner as LaneOwner},
};
use routing::{RoutingAction, Send, SendId};
use signal::{Block, BlockKind, ChainAction, MAIN};
use track::{Track, TrackAction, TrackId};

use crate::{said, went_back};

const KICK: TrackId = TrackId(1);
const SNARE: TrackId = TrackId(2);

fn song() -> ProjectState {
    let names = ["Kick", "Snare", "Hat", "Tom", "Reverb"];
    let tracks = (1..).zip(names).map(|(id, name)| Track::new(TrackId(id), name));
    ProjectState::from_parts(
        tracks,
        [
            Item::new(ItemId(1), KICK, "audio", 0.0, 4.0),
            Item::new(ItemId(2), KICK, "audio", 4.0, 4.0),
        ],
    )
}

/// What `actions`, as one step on `song`, reads as.
fn words(song: &ProjectState, actions: &[ProjectAction]) -> String {
    said(song, &song.apply_all(actions).expect("the step")).map_or_else(String::new, |said| said.words)
}

/// The same song read twice shares nothing and is still the same song.
#[test]
fn a_song_read_again_has_nothing_to_say() {
    let (before, again) = (song(), song());
    assert!(!again.same_as(&before));
    assert_eq!(said(&before, &again), None);
}

fn volume(track: TrackId, gain: f64) -> ProjectAction {
    let id = StripId::Track(track);
    MixerAction::SetVolume { id, gain }.into()
}

fn mute(track: TrackId) -> ProjectAction {
    let id = StripId::Track(track);
    MixerAction::SetMute { id, muted: true }.into()
}

fn chain(action: ChainAction) -> ProjectAction {
    ProjectAction::Effects(EffectsAction {
        owner: Owner::Track(KICK),
        action,
    })
}

fn add(id: &str, effect: &str) -> ProjectAction {
    chain(ChainAction::AddBlock {
        layer: MAIN.into(),
        block: Block::new(id, BlockKind::Signal(effect.into())),
        at: None,
    })
}

#[test]
fn a_fader_says_from_where_to_where_and_on_which_track() {
    let song = song();
    assert_eq!(words(&song, &[volume(SNARE, 0.5)]), "Snare: volume 0.0 \u{2192} -6.0 dB");
    let step = said(&song, &song.apply_all(&[volume(SNARE, 0.5)]).unwrap()).unwrap();
    assert_eq!((step.kind, step.track), (ChangeKind::Mix, Some(SNARE)));
    let master = MixerAction::SetVolume {
        id: StripId::MASTER,
        gain: 0.5,
    };
    assert_eq!(words(&song, &[master.into()]), "Master: volume 0.0 \u{2192} -6.0 dB");
}

#[test]
fn nothing_changed_is_nothing_said() {
    let song = song();
    assert_eq!(said(&song, &song.clone()), None);
    assert_eq!(said(&song, &song.apply(&volume(SNARE, 1.0)).unwrap()), None);
}

#[test]
fn the_same_change_on_several_tracks_is_said_once() {
    let song = song();
    assert_eq!(words(&song, &[mute(KICK), mute(SNARE)]), "Kick and Snare: muted");
    let all: Vec<_> = (1..=5).map(|id| mute(TrackId(id))).collect();
    assert_eq!(words(&song, &all), "Kick, Snare, Hat and 2 more: muted");
    let step = said(&song, &song.apply_all(&all).unwrap()).unwrap();
    assert_eq!(step.track, None, "no one track");
}

#[test]
fn a_batch_names_two_changes_and_counts_the_rest() {
    let song = song();
    let batch = [
        volume(KICK, 0.5),
        mute(KICK),
        volume(SNARE, 0.5),
        mute(TrackId(3)),
        volume(TrackId(4), 2.0),
    ];
    assert_eq!(
        words(&song, &batch),
        "Kick and Snare: volume 0.0 \u{2192} -6.0 dB, Kick and Hat: muted and 1 more change"
    );
    // The same track isn't named twice.
    assert_eq!(words(&song, &batch[..2]), "Kick: volume 0.0 \u{2192} -6.0 dB, muted");
}

#[test]
fn effects_are_called_what_the_mixer_calls_them() {
    let song = song();
    assert_eq!(words(&song, &[add("1", "eq")]), "Kick: EQ added");
    let with = song.apply_all(&[add("1", "eq"), add("2", "gate")]).unwrap();
    let block = || ("1".to_owned(), MAIN.to_owned());
    let (id, layer) = block();
    let off = ChainAction::BypassBlock {
        layer,
        block: id,
        bypass: true,
    };
    assert_eq!(words(&with, &[chain(off)]), "Kick: EQ off");
    let (id, layer) = block();
    assert_eq!(
        words(&with, &[chain(ChainAction::RemoveBlock { layer, block: id })]),
        "Kick: EQ removed"
    );
    let set = |key: &str, value| {
        let mut blocks = with.effects.chain(Owner::Track(KICK)).expect("its chain").clone();
        blocks.lanes[0].blocks[1].params.insert(key.into(), value);
        let mut now = with.clone();
        let chains = [effect_chains::OwnedChain {
            owner: Owner::Track(KICK),
            chain: blocks,
        }];
        now.effects = effect_chains::EffectChains::from_parts(chains, |_| true);
        now
    };
    let one = set("threshold_db", -22.0);
    assert_eq!(said(&with, &one).unwrap().words, "Kick: Gate threshold db -22");
}

#[test]
fn an_eqs_band_is_said_by_its_name_and_where_it_is() {
    let song = song().apply(&add("1", "eq")).unwrap();
    let with = |from: &ProjectState, params: &[(&str, f64)]| {
        let mut blocks = from.effects.chain(Owner::Track(KICK)).expect("its chain").clone();
        blocks.lanes[0].blocks[0]
            .params
            .extend(params.iter().map(|(key, value)| ((*key).into(), *value)));
        let mut now = from.clone();
        let chains = [effect_chains::OwnedChain {
            owner: Owner::Track(KICK),
            chain: blocks,
        }];
        now.effects = effect_chains::EffectChains::from_parts(chains, |_| true);
        now
    };
    let words = |before: &ProjectState, after: &ProjectState| said(before, after).unwrap().words;
    let new = with(
        &song,
        &[("on_3", 1.0), ("freq_3", 250.0), ("gain_3", -3.5), ("q_3", 1.0), ("type_3", 0.0)],
    );
    assert_eq!(words(&song, &new), "Kick: EQ Mud added at 250 Hz, -3.5 dB");
    let dragged = with(&new, &[("freq_3", 1_240.0), ("gain_3", 2.0)]);
    assert_eq!(words(&new, &dragged), "Kick: EQ Mud moved to 1.2 kHz, 2 dB");
    assert_eq!(
        words(&dragged, &with(&dragged, &[("gain_3", 0.0)])),
        "Kick: EQ band at 1.2 kHz, 2 \u{2192} 0 dB"
    );
    assert_eq!(words(&new, &with(&new, &[("freq_3", 80.0)])), "Kick: EQ Mud 250 Hz \u{2192} 80 Hz");
    assert_eq!(words(&new, &with(&new, &[("q_3", 2.0)])), "Kick: EQ Mud at 250 Hz changed");
    assert_eq!(words(&new, &with(&new, &[("on_3", 0.0)])), "Kick: EQ Mud at 250 Hz removed");
    // Two bands at once are counted, as any two settings are.
    let two = with(&new, &[("gain_3", 0.0), ("gain_4", 1.0)]);
    assert_eq!(words(&new, &two), "Kick: EQ, 2 settings");
    // Called by hand, it is said so from then on.
    let texts = |from: &ProjectState, texts: &[(&str, &str)]| {
        let mut chain = from.effects.chain(Owner::Track(KICK)).expect("its chain").clone();
        chain.lanes[0].blocks[0].texts = texts.iter().map(|(key, text)| ((*key).into(), (*text).into())).collect();
        let mut now = from.clone();
        let owner = Owner::Track(KICK);
        now.effects = effect_chains::EffectChains::from_parts([effect_chains::OwnedChain { owner, chain }], |_| true);
        now
    };
    let beater = texts(&new, &[("name_3", "Beater")]);
    assert_eq!(words(&new, &beater), "Kick: EQ Mud at 250 Hz called Beater");
    assert_eq!(words(&beater, &new), "Kick: EQ Beater at 250 Hz called Mud");
    assert_eq!(
        words(&beater, &with(&beater, &[("gain_3", 0.0)])),
        "Kick: EQ Beater at 250 Hz, -3.5 \u{2192} 0 dB"
    );
    let snare = texts(&new, &[("profile", "snare")]);
    assert_eq!(words(&new, &snare), "Kick: EQ regions: Snare");
    assert_eq!(words(&snare, &new), "Kick: EQ regions: by the track's name");
}

#[test]
fn clips_say_what_was_done_to_them() {
    let song = song();
    let cut = ItemAction::SplitItem {
        id: ItemId(1),
        at: 2.0,
        new_id: ItemId(9),
    };
    assert_eq!(words(&song, &[cut.into()]), "Kick: 1 clip cut");
    let moved = ItemAction::MoveItem {
        id: ItemId(1),
        track: KICK,
        position: 9.0,
    };
    assert_eq!(words(&song, &[moved.into()]), "Kick: 1 clip moved 9 s later");
    let gone = [1, 2].map(|id| ItemAction::RemoveItem { id: ItemId(id) }.into());
    assert_eq!(words(&song, &gone), "Kick: 2 clips deleted");
}

/// A kit of two mics cut into `clips` each, on its edit lanes.
fn kit(clips: u64) -> ProjectState {
    let lanes = editing::EditLanes {
        source: LaneId(1),
        edit: LaneId(2),
    };
    let mut group = editing::EditGroup::new(editing::EditGroupId(1), "Drums", editing::Preset::plain());
    group.tracks = [KICK, SNARE]
        .map(|track| editing::GroupTrack {
            lanes: Some(lanes),
            ..editing::GroupTrack::new(track, [])
        })
        .to_vec();
    let clip = |track: TrackId, n: u64| Item {
        lane: Some(lanes.edit),
        ..Item::new(ItemId(track.0 * 100 + n), track, "audio", 1.0 + n as f64, 1.0)
    };
    let clips = [KICK, SNARE].into_iter().flat_map(|track| (0..clips).map(move |n| clip(track, n)));
    let song = ProjectState::from_parts([(KICK, "Kick"), (SNARE, "Snare")].map(|(id, name)| Track::new(id, name)), []);
    let made = [KICK, SNARE].into_iter().flat_map(|track| {
        [(1, "Recorded"), (2, "Edit")].map(|(id, name)| {
            ProjectAction::from(LaneAction {
                owner: LaneOwner::Track(track),
                action: CompingAction::AddLane {
                    lane: Lane::new(LaneId(id), name),
                    at: None,
                },
            })
        })
    });
    let made: Vec<_> = made.chain(clips.map(|item| ItemAction::AddItem { item }.into())).collect();
    let mut song = song.apply_all(&made).expect("the kit");
    song.editing = editing::Editing::from_groups([group]);
    song
}

/// The clips of `tracks` moved `by` seconds, all but the first `but`.
fn slid(song: &ProjectState, tracks: &[TrackId], but: usize, by: f64) -> crate::Said {
    let moves = tracks.iter().flat_map(|track| song.items.on(*track).skip(but)).map(|item| {
        ItemAction::MoveItem {
            id: item.id,
            track: item.track,
            position: item.position + by,
        }
        .into()
    });
    let moves: Vec<ProjectAction> = moves.collect();
    said(song, &song.apply_all(&moves).expect("the step")).expect("words")
}

#[test]
fn a_whole_kit_that_moved_says_so_by_its_name_and_how_far() {
    let song = kit(3);
    let all = slid(&song, &[KICK, SNARE], 0, -0.262);
    assert_eq!((all.words.as_str(), all.slid), ("Drums: 6 clips moved 262 ms earlier", true));
    // One mic of it, or one slice on every mic, is an edit like any other.
    let one = slid(&song, &[SNARE], 0, 0.0025);
    assert_eq!((one.words.as_str(), one.slid), ("Snare: 3 clips moved 2.5 ms later", false));
    let slice = slid(&song, &[KICK, SNARE], 2, 0.02);
    assert_eq!((slice.words.as_str(), slice.slid), ("Drums: 2 clips moved 20 ms later", false));
    assert!(!slid(&kit(1), &[KICK, SNARE], 0, 0.02).slid, "a kit that is one slice");
}

#[test]
fn many_clips_moved_a_little_are_told_from_an_arrangement_moved() {
    let song = kit(12);
    let some = slid(&song, &[KICK], 2, 0.03);
    assert_eq!((some.words.as_str(), some.slid), ("Kick: 10 clips moved 30 ms later", true));
    assert!(!slid(&song, &[KICK], 2, 8.0).slid, "eight seconds on is meant");
    assert!(!slid(&song, &[KICK], 6, 0.03).slid, "six are few");
}

/// A clip written again just as it was isn't named beside what was done.
#[test]
fn a_clip_left_as_it_was_is_not_named() {
    let song = song();
    let at = |position| ItemAction::MoveItem {
        id: ItemId(1),
        track: KICK,
        position,
    };
    let home = song.items.get(ItemId(1)).expect("the clip").position;
    let alone = words(&song, &[mute(KICK)]);
    assert_eq!(words(&song, &[at(9.0).into(), at(home).into(), mute(KICK)]), alone);
}

#[test]
fn a_comp_says_which_track_it_is_on() {
    let on = |owner| {
        ProjectAction::from(LaneAction {
            owner,
            action: CompingAction::AddLane {
                lane: Lane::new(LaneId(1), "Take 1"),
                at: None,
            },
        })
    };
    let song = song();
    assert_eq!(words(&song, &[on(LaneOwner::Track(SNARE))]), "Snare: comp changed");
    assert_eq!(words(&song, &[on(LaneOwner::Item(ItemId(2)))]), "Kick: comp changed");
}

#[test]
fn a_track_deleted_is_one_change_with_its_clips_and_sends() {
    let song = song();
    let send = RoutingAction::AddSend {
        send: Send::to_track(SendId(1), KICK, TrackId(5)),
    };
    assert_eq!(words(&song, &[send.clone().into()]), "Kick: send to Reverb added");
    let with = song.apply(&send.into()).unwrap();
    let gone = TrackAction::RemoveTrack { id: KICK };
    assert_eq!(words(&with, &[gone.into()]), "Kick: track deleted");
    let named = TrackAction::RenameTrack {
        id: SNARE,
        name: "Snare Top".into(),
    };
    assert_eq!(words(&song, &[named.into()]), "Snare Top: renamed from \u{201c}Snare\u{201d}");
}

/// The first ride of a fader puts the fader itself to 0 dB: its envelope has
/// the level now. "volume -6.0 \u{2192} 0.0 dB" had read as a loud mistake.
#[test]
fn a_first_ride_is_its_automation_and_no_change_of_the_fader() {
    let ridden = song().apply(&volume(KICK, 0.5)).unwrap();
    let envelope = automation::Envelope::new(automation::EnvelopeId(1), automation::Target::Volume(KICK));
    let ride = automation::AutomationAction::AddEnvelope { envelope }.into();
    let step = [ride, volume(KICK, 1.0)];
    assert_eq!(words(&ridden, &step), "Kick: Volume automation added");
    let after = ridden.apply_all(&step).unwrap();
    let gone = automation::AutomationAction::RemoveEnvelope {
        id: automation::EnvelopeId(1),
    };
    assert_eq!(words(&after, &[gone.into(), volume(KICK, 0.5)]), "Kick: Volume automation deleted");
}

#[test]
fn a_strip_put_in_touch_says_so() {
    let owner = automation::ModeOwner::Track(KICK);
    let touch = automation::AutomationAction::SetTrackMode {
        owner,
        mode: automation::Mode::Touch,
    };
    assert_eq!(words(&song(), &[touch.into()]), "Kick: automation in Touch");
}

#[test]
fn a_snapshot_stored_renamed_and_deleted_is_named() {
    use mix_snapshot::{SnapshotAction, SnapshotId};
    let id = SnapshotId(1);
    let take = |name: &str| SnapshotAction::TakeSnapshot {
        id,
        name: name.into(),
        scope: None,
        only: None,
        parent: None,
    };
    assert_eq!(words(&song(), &[take("Mix 1").into()]), "Snapshot \u{201c}Mix 1\u{201d} stored");
    let kept = song().apply(&take("Mix 1").into()).unwrap();
    let rename = SnapshotAction::RenameSnapshot { id, name: "Loud".into() };
    assert_eq!(words(&kept, &[rename.into()]), "Snapshot \u{201c}Loud\u{201d} renamed");
    let delete = SnapshotAction::DeleteSnapshot { id };
    assert_eq!(words(&kept, &[delete.into()]), "Snapshot \u{201c}Mix 1\u{201d} deleted");
}

/// Deleting one said that those taken from it were stored again; replacing
/// one said that it was deleted.
#[test]
fn a_snapshot_deleted_or_replaced_says_only_that() {
    use mix_snapshot::{SnapshotAction, SnapshotId};
    let take = |id, name: &str| {
        ProjectAction::from(SnapshotAction::TakeSnapshot {
            id: SnapshotId(id),
            name: name.into(),
            scope: None,
            only: None,
            parent: None,
        })
    };
    let delete = || ProjectAction::from(SnapshotAction::DeleteSnapshot { id: SnapshotId(1) });
    let kept = song().apply_all(&[take(1, "Mix 1"), take(2, "Mix 2")]).unwrap();
    assert_eq!(words(&kept, &[delete()]), "Snapshot \u{201c}Mix 1\u{201d} deleted");
    assert_eq!(words(&kept, &[take(3, "Mix 1")]), "Snapshot \u{201c}Mix 1\u{201d} stored again");
    let update = SnapshotAction::UpdateSnapshot { id: SnapshotId(2) };
    assert_eq!(
        words(&kept, &[volume(SNARE, 0.5), update.into()]),
        "Snare: volume 0.0 \u{2192} -6.0 dB, snapshot \u{201c}Mix 2\u{201d} stored again"
    );
    assert_eq!(
        words(&kept, &[take(3, "Mix 2"), delete()]),
        "Snapshot \u{201c}Mix 1\u{201d} deleted, snapshot \u{201c}Mix 2\u{201d} stored again"
    );
}

#[test]
fn a_comment_on_the_mix_is_named_and_an_agents_beside_it_isnt() {
    use comment::{Comment, CommentAction, Moment, Writer};
    let ada = Writer::person(7, "Ada");
    let added = Comment::new(ada.clone(), 5, Moment::at(1.0), "too loud");
    let (id, reply) = (added.id.clone(), added.reply(Writer::agent("Mixer"), 6, "turned down"));
    let add = ProjectAction::Comments(CommentAction::AddComment { comment: added });
    assert_eq!(words(&song(), std::slice::from_ref(&add)), "Comment added");
    let said_so = song().apply(&add).expect("a comment");
    let done = CommentAction::SetCommentDone { id, done: true, by: ada };
    let answer = CommentAction::AddComment { comment: reply };
    assert_eq!(words(&said_so, &[answer.into(), done.into()]), "Comment done");
}

#[test]
fn going_back_to_a_mix_says_its_name_and_what_it_left() {
    use mix_snapshot::{Category, SnapshotAction, SnapshotId};
    let id = SnapshotId(1);
    let take = SnapshotAction::TakeSnapshot {
        id,
        name: "Mix 1".into(),
        scope: None,
        only: None,
        parent: None,
    };
    let kept = song().apply_all(&[take.into(), volume(SNARE, 0.5)]).unwrap();
    let recall = |only: Option<&[Category]>| SnapshotAction::RecallSnapshot {
        id,
        scope: None,
        only: only.map(|only| only.iter().copied().collect()),
    };
    let words = |song: &ProjectState, recall: SnapshotAction| went_back(&song.apply(&recall.clone().into()).unwrap(), &recall);
    assert_eq!(words(&kept, recall(None)).unwrap(), "Back to \u{201c}Mix 1\u{201d}");
    let new = |id, name| TrackAction::AddTrack {
        track: Track::new(TrackId(id), name),
    };
    let one = kept.apply(&new(6, "Sampler").into()).unwrap();
    assert_eq!(
        words(&one, recall(None)).unwrap(),
        "Back to \u{201c}Mix 1\u{201d}, 1 newer track left as it is"
    );
    let send = RoutingAction::AddSend {
        send: Send::to_track(SendId(1), KICK, TrackId(5)).beside(),
    };
    let more = one.apply_all(&[new(7, "Hall").into(), send.into(), add("1", "eq")]).unwrap();
    assert_eq!(
        words(&more, recall(None)).unwrap(),
        "Back to \u{201c}Mix 1\u{201d}, 2 newer tracks, 1 newer send and 1 newer effect left as they are"
    );
    assert_eq!(
        words(&more, recall(Some(&[Category::Volume]))).unwrap(),
        "Part of \u{201c}Mix 1\u{201d} put back, 2 newer tracks left as they are"
    );
    assert_eq!(went_back(&more, &SnapshotAction::CompareSnapshot { id }), None);
    // A pan that follows its envelope is heard as it was.
    let ride = automation::AutomationAction::AddEnvelope {
        envelope: automation::Envelope {
            points: vec![curve::Point::new(0.0, 0.5)],
            ..automation::Envelope::new(automation::EnvelopeId(1), automation::Target::Pan(SNARE))
        },
    };
    let mode = automation::AutomationAction::SetTrackMode {
        owner: automation::ModeOwner::Track(SNARE),
        mode: automation::Mode::Read,
    };
    let ridden = kept.apply_all(&[ride.into(), mode.into()]).unwrap();
    assert_eq!(
        words(&ridden, recall(Some(&[Category::Pan]))).unwrap(),
        "Part of \u{201c}Mix 1\u{201d} put back, 1 control follows its automation"
    );
}
