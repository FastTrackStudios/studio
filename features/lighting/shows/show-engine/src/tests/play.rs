//! The show engine by hand: `process` called block by block with the
//! transport's timeline on its input, its DMX compared frame for frame
//! with the old runtime's sequence run against the libraries directly
//! (`common::reference`), on a real show: Bye Bye Bye's shipped cue list
//! at the Norco venue with the shipped profile, the lighting tick inline
//! and stepped after each block as its thread would. No device, thread or
//! sleep.

use super::common;

use crate::{CommandError, ShowControl};
use common::{Desk, RATE, Ticking, bye_bye_bye, full, norco, reference, resolved, state_at};
use show::CueListId;
use show_player::{Follow, PlayerCommand};
use tempo_map::{TempoMap, TimeSignature};

const HZ: u32 = 40;

fn tempo() -> TempoMap {
    TempoMap::constant(173.0, TimeSignature::COMMON)
}

/// A control loaded with Bye Bye Bye at Norco.
fn loaded(desk_frames: u32, ticking: Ticking) -> (ShowControl, Desk) {
    let (controller, desk) = Desk::with(desk_frames, 4_096, ticking);
    let mut control = ShowControl::new(controller, RATE);
    let (list, sections) = bye_bye_bye();
    let contract = light_show::contract::list_to_contract(&list, CueListId(1), 1);
    control.follow(norco(), &[contract], &tempo(), &sections).expect("the show reads");
    control.command(PlayerCommand::Load { list: CueListId(1) }).expect("the list loads");
    (control, desk)
}

/// The live path (built on the control side, each frame evaluated by the
/// tick, placed by the processor) equals the old path, frame for frame, on
/// a real show: the first 20 s of Bye Bye Bye at Norco, 800 frames at
/// 40 Hz, in blocks of 256 (which never line up with a frame's 1,200
/// samples), the tick inline and stepped between blocks.
#[test]
fn the_live_show_plays_the_old_runtimes_frames_exactly() {
    for ticking in [Ticking::Inline, Ticking::AfterEachBlock] {
        plays_the_old_runtimes_frames(ticking);
    }
}

fn plays_the_old_runtimes_frames(ticking: Ticking) {
    let (control, mut desk) = loaded(256, ticking);
    let stage = norco();
    let (list, sections) = bye_bye_bye();
    let list = resolved(&list, &sections, &tempo());
    let frames = 800;
    let want = reference(&stage, &list, &tempo(), HZ, frames);
    let numbers = stage.table.universes();
    let last = show_player::frame_start(frames, RATE.hz(), HZ) as i64;
    // A block stopped at the top first, as a transport is before Play: a
    // tick on its own thread hears where the playhead is from a block,
    // so the very first block of all has nothing evaluated yet.
    desk.playing = false;
    desk.block();
    desk.playing = true;
    desk.play_to(last);
    let mut lit = 0;
    for (k, want) in want.iter().enumerate() {
        let start = show_player::frame_start(k as u64, RATE.hz(), HZ) as i64;
        let got = state_at(&desk.sent, start, &numbers);
        assert_eq!(got, full(want, &numbers), "frame {k} (from sample {start}), {ticking:?}");
        lit += usize::from(want.iter().any(|(_, levels)| levels.iter().any(|l| *l > 0)));
    }
    assert!(lit > 700, "the show lights the room ({lit} of {frames} frames)");
    let moving = want.windows(2).filter(|w| w[0] != w[1]).count();
    let changes: usize = desk.sent.len();
    println!("{lit} lit frames, {moving} differ from the one before, {changes} events sent");
    assert!(moving > 400, "phasers move the frames ({moving} of {frames} change)");
    // The song's hits (its trigger bus) are in those frames.
    let mut no_hits = list.clone();
    no_hits.triggers.clear();
    let without = reference(&stage, &no_hits, &tempo(), HZ, frames);
    let hit = want.iter().zip(&without).filter(|(a, b)| a != b).count();
    println!("{hit} frames carry a hit");
    assert!(hit > 0, "the hits light frames ({hit})");
    assert_eq!(control.controller().late(), 0, "every event fitted its block");
    let missed = control.controller().missed();
    let first = u64::from(ticking == Ticking::AfterEachBlock);
    assert!(
        missed <= first,
        "{ticking:?}: every frame was ready when due but the first block's ({missed})"
    );
}

/// A jump sends the frame under the playhead, as if played to there; a
/// stop holds it; play goes on from there with the frames as played.
#[test]
fn a_seek_lands_on_the_played_frame_and_a_stop_holds_it() {
    let (_control, mut desk) = loaded(512, Ticking::AfterEachBlock);
    let stage = norco();
    let (list, sections) = bye_bye_bye();
    let want = reference(&stage, &resolved(&list, &sections, &tempo()), &tempo(), HZ, 800);
    let numbers = stage.table.universes();
    desk.play_to(common::seconds(2.0));
    // Jump to 15 s and stop there.
    desk.at = common::seconds(15.0);
    desk.playing = false;
    let landed = desk.at;
    desk.block();
    desk.block();
    let k = landed as u64 * u64::from(HZ) / u64::from(RATE.hz());
    let now = state_at(&desk.sent, i64::MAX, &numbers);
    assert_eq!(now, full(&want[k as usize], &numbers), "the frame under the playhead, as played");
    let sent = desk.sent.len();
    desk.block();
    assert_eq!(desk.sent.len(), sent, "stopped, nothing more is sent");
}

/// A change (here: the list released) is on the wire from the next block,
/// on its first sample.
#[test]
fn a_change_reaches_the_wire_from_the_next_block() {
    let (mut control, mut desk) = loaded(256, Ticking::Inline);
    desk.play_to(common::seconds(10.0));
    let before = desk.sent.len();
    control.command(PlayerCommand::Release).expect("released");
    let out = desk.block();
    assert!(
        !out.is_empty() && out.iter().all(|e| e.offset == 0),
        "the change, on the block's first frame"
    );
    assert!(desk.sent.len() > before);
    let stage = norco();
    let numbers = stage.table.universes();
    let rest = reference(&stage, &light_show::CueList::default(), &tempo(), HZ, 1);
    assert_eq!(
        state_at(&desk.sent, i64::MAX, &numbers),
        full(&rest[0], &numbers),
        "every universe at rest"
    );
}

#[test]
fn commands_are_checked() {
    let (mut control, _desk) = loaded(256, Ticking::Inline);
    assert!(matches!(
        control.command(PlayerCommand::SetRate { hz: 60 }),
        Err(CommandError::Refused(_))
    ));
    assert_eq!(
        control.command(PlayerCommand::Load { list: CueListId(9) }),
        Err(CommandError::NoSuchList { list: CueListId(9) })
    );
    assert_eq!(
        control.command(PlayerCommand::SetMaster {
            class: show::Class::Look,
            level: 0.5
        }),
        Err(CommandError::NoPlayback(show::Class::Look))
    );
    control
        .command(PlayerCommand::SetFollow { follow: Follow::Manual })
        .expect("served");
    assert_eq!(control.state().follow, Follow::Manual);
    assert_eq!(control.state().list, Some(CueListId(1)));
}
