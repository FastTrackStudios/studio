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

use crate::said;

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
    assert_eq!(words(&song, &[moved.into()]), "Kick: 1 clip moved");
    let gone = [1, 2].map(|id| ItemAction::RemoveItem { id: ItemId(id) }.into());
    assert_eq!(words(&song, &gone), "Kick: 2 clips deleted");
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
