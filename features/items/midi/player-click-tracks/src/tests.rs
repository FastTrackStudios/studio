use effect_chains::BlockId;
use effect_chains::old::{EffectId, Slot};
use midi_item::MidiItem;
use signal::Chain;

use super::*;

const DRUMMER: Channels = Channels { start: 2, count: 2 };
const SINGER: Channels = Channels { start: 4, count: 2 };
const HOUSE: Channels = Channels { start: 0, count: 2 };

fn t(id: u64) -> TrackId {
    TrackId(id)
}

fn run(state: ProjectState, actions: Vec<ProjectAction>) -> ProjectState {
    actions.iter().fold(state, |state, action| state.apply(action).expect("allowed"))
}

fn send(id: u64, from: u64, to: Destination, gain: f64) -> RoutingAction {
    RoutingAction::AddSend {
        send: Send {
            gain,
            ..Send::new(SendId(id), t(from), to)
        },
    }
}

/// A click (1) over four seconds, to a bus for the drummer (2) at half and
/// one for the singer (3).
fn song() -> ProjectState {
    let mut actions: Vec<ProjectAction> = Vec::new();
    for (id, name) in [(1, "Click"), (2, "Drummer"), (3, "Singer")] {
        actions.push(
            TrackAction::AddTrack {
                track: Track::new(t(id), name),
            }
            .into(),
        );
        actions.push(RoutingAction::SetParentSend { track: t(id), on: false }.into());
    }
    let click = guide::click_over(1.0, 5.0, &ProjectState::default().tempo, Every::Auto).expect("room for one");
    let slot = Slot::new(BlockId(7), EffectId::new("fts:guide"), "FTS Guide");
    let chain = Chain::serial("Click", vec![effect_chains::slots::block_of(&slot).expect("format:id")]);
    actions.push(
        ItemAction::AddItem {
            item: click.item(ItemId(1), t(1)),
        }
        .into(),
    );
    actions.push(ProjectAction::Effects(EffectsAction {
        owner: Owner::Track(t(1)),
        action: ChainAction::ReplaceChain { chain },
    }));
    for (bus, outputs) in [(2, DRUMMER), (3, SINGER)] {
        actions.push(
            RoutingAction::SetOutputAudience {
                outputs,
                audience: Audience::Ears,
            }
            .into(),
        );
        actions.push(send(bus, bus, Destination::Hardware { outputs }, 1.0).into());
    }
    let to = |track: u64| Destination::Track {
        track: t(track),
        channels: Channels::STEREO,
    };
    actions.push(send(12, 1, to(2), 0.5).into());
    actions.push(send(13, 1, to(3), 1.0).into());
    actions.push(RoutingAction::SetEarsOnly { track: t(1), on: true }.into());
    run(ProjectState::default(), actions)
}

/// Numbers past every one `state` has, however it came by them.
fn counter(state: &ProjectState) -> impl FnMut() -> u64 {
    let most = state.items.all().iter().map(|item| item.id.0).max();
    let mut next = 100 * most.unwrap_or(1);
    move || {
        next += 1;
        next
    }
}

fn asked(state: &ProjectState, outputs: Channels, every: Every) -> ProjectState {
    let actions = set(state, outputs, every, &mut counter(state)).expect("allowed");
    run(state.clone(), actions)
}

fn notes(state: &ProjectState, track: TrackId) -> usize {
    clicks_on(state, track)
        .filter_map(MidiItem::of)
        .map(|content| content.notes.len())
        .sum()
}

#[test]
fn each_players_click_is_the_one_that_comes_to_their_outputs() {
    let heard = heard(&song());
    let said: Vec<_> = heard
        .iter()
        .map(|click| (click.name.as_str(), click.outputs, click.track, click.shared))
        .collect();
    assert_eq!(said, [("Drummer", DRUMMER, t(1), true), ("Singer", SINGER, t(1), true)]);
}

#[test]
fn a_player_gets_a_click_of_their_own_and_the_others_keep_theirs() {
    let before = song();
    let after = asked(&before, DRUMMER, Every::Sixteenth);
    let clicks = heard(&after);
    let [drummer, singer] = &clicks[..] else { panic!("{clicks:?}") };
    assert_eq!((drummer.every, drummer.shared), (Every::Sixteenth, false));
    assert_eq!((singer.every, singer.track, singer.shared), (Every::Auto, t(1), false));
    assert_ne!(drummer.track, t(1));
    assert_eq!(notes(&after, drummer.track), 4 * notes(&before, t(1)));
    assert_eq!(notes(&after, t(1)), notes(&before, t(1)));
    let sends: Vec<f64> = after.routing.sends_from(drummer.track).map(|send| send.gain).collect();
    assert_eq!(sends, [0.5], "at the level they had");
    assert!(after.routing.ears().tracks.contains(&drummer.track), "never in the house");
    let chain = after.effects.chain(Owner::Track(drummer.track)).expect("the guide's instrument");
    assert_ne!(chain.lanes[0].blocks[0].id, "7", "an instrument of its own");
    // Again: the track it has is written again, no other made.
    let again = asked(&after, DRUMMER, Every::Triplet);
    assert_eq!(again.tracks.all().len(), after.tracks.all().len());
    assert_eq!(notes(&again, drummer.track), 3 * notes(&before, t(1)));
    let last = asked(&again, SINGER, Every::Eighth);
    assert_eq!(
        heard(&last).iter().map(|click| click.every).collect::<Vec<_>>(),
        [Every::Triplet, Every::Eighth]
    );
}

#[test]
fn the_same_as_it_goes_changes_nothing() {
    assert_eq!(set(&song(), DRUMMER, Every::Auto, &mut counter(&song())), Ok(vec![]));
}

#[test]
fn what_isnt_one_players_is_refused() {
    let state = song();
    let refused = |state: &ProjectState, outputs| set(state, outputs, Every::Beat, &mut counter(state));
    assert_eq!(refused(&state, HOUSE), Err(ClickError::NotAPlayers { outputs: HOUSE }));
    let alone = Channels { start: 6, count: 2 };
    let theirs = RoutingAction::SetOutputAudience {
        outputs: alone,
        audience: Audience::Ears,
    };
    let state = run(state, vec![theirs.into()]);
    assert_eq!(refused(&state, alone), Err(ClickError::NoClick { outputs: alone }));
    // The singer's outputs through the drummer's bus.
    let state = run(
        state,
        vec![
            RoutingAction::RemoveSend { id: SendId(13) }.into(),
            send(20, 2, Destination::Hardware { outputs: SINGER }, 1.0).into(),
        ],
    );
    assert_eq!(refused(&state, SINGER), Err(ClickError::WayShared { through: t(2) }));
}
