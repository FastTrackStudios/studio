//! The evaluator allocates and frees nothing, counted on the thread that
//! runs it, **under load**: Bye Bye Bye at Norco evaluated live inside the
//! processor (the tick inline, so every frame is evaluated on the counted
//! thread), block after block, while another thread edits the show and
//! fires hand cues as fast as it can (GO, back, go to, pause, resume,
//! release; cues edited, the master moved, the DMX rate changed), each one
//! built and handed over, and four more threads spin on the CPU. The
//! playhead plays, jumps back every few seconds and stops now and then.
//! The loop runs until the other thread has done enough, counted, never
//! timed: it holds on a loaded machine.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
};

use super::common;

use crate::{ShowControl, ShowEngine};
use common::{RATE, bye_bye_bye, norco};
use dmx::Dmx;
use fixture::Attribute;
use light_show::CueValue;
use processor::{Format, Rig};
use show::{Class, CueId, CueListId};
use show_player::PlayerCommand;
use tempo_map::{TempoMap, TimeSignature};
use time::{Block, Samples};
use transport::{Timeline, TimelineEvent};

architect::rt::count_allocations!();

/// How many edits (each a whole build) and hand commands the other thread
/// does before the loop stops.
const EDITS: u32 = 8;
const HAND: u32 = 40;
const SPINNERS: usize = 4;

#[test]
fn the_evaluator_allocates_nothing_while_the_show_is_edited_and_played_by_hand() {
    let (controller, mut processor) = ShowEngine::offline();
    let format = Format {
        max_frames: 256,
        channels: 1,
        events: 4_096,
    };
    let mut rig = Rig::new(&processor, &format);
    let tempo = TempoMap::constant(173.0, TimeSignature::COMMON);
    let (list, sections) = bye_bye_bye();
    let mut control = ShowControl::new(controller, RATE);
    control
        .follow(
            norco(),
            &[light_show::contract::list_to_contract(&list, CueListId(1), 1)],
            &tempo,
            &sections,
        )
        .unwrap();
    control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
    let cue_ids: Vec<CueId> = light_show::contract::list_to_contract(&list, CueListId(1), 1)
        .cues
        .iter()
        .map(|c| c.id)
        .collect();

    let done = Arc::new(AtomicBool::new(false));
    let (edits, hands) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let editor = {
        let (done, edits, hands) = (done.clone(), edits.clone(), hands.clone());
        thread::spawn(move || {
            let stage = norco();
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                // A hand command most turns; an edit every fourth.
                let hand = match n % 8 {
                    0 => Some(PlayerCommand::Go),
                    1 => Some(PlayerCommand::GoTo {
                        cue: cue_ids[(n as usize * 7) % cue_ids.len()],
                    }),
                    2 => Some(PlayerCommand::Pause),
                    3 => Some(PlayerCommand::Resume),
                    4 => Some(PlayerCommand::Back),
                    6 => Some(PlayerCommand::Release),
                    _ => None,
                };
                if let Some(command) = hand {
                    // Back, pause and resume need a take: refused without one.
                    let _ = control.command(command);
                    hands.fetch_add(1, Ordering::Relaxed);
                }
                if n % 4 == 3 {
                    let mut edited = list.clone();
                    let cue = (n as usize * 5) % edited.cues.len();
                    edited.cues[cue].values.push(CueValue {
                        chan: 1 + n % 40,
                        attr: Attribute::Dimmer,
                        value: (n % 10) as f32 / 10.0,
                    });
                    // Refused only when the tick hasn't taken the last
                    // builds yet: tried again next turn.
                    if control
                        .follow(
                            stage.clone(),
                            &[light_show::contract::list_to_contract(&edited, CueListId(1), 1)],
                            &tempo,
                            &sections,
                        )
                        .is_err()
                    {
                        n += 1;
                        continue;
                    }
                    let other = match n % 3 {
                        0 => PlayerCommand::SetMaster {
                            class: Class::Song,
                            level: (n % 10) as f32 / 10.0,
                        },
                        1 => PlayerCommand::SetRate {
                            hz: [40, 44, 30][(n % 3) as usize],
                        },
                        _ => PlayerCommand::SetRate { hz: 40 },
                    };
                    let _ = control.command(other);
                    edits.fetch_add(1, Ordering::Relaxed);
                }
                n += 1;
            }
            n
        })
    };
    let spinners: Vec<_> = (0..SPINNERS)
        .map(|i| {
            let done = done.clone();
            thread::spawn(move || {
                let mut x = i as u64 + 1;
                while !done.load(Ordering::Relaxed) {
                    for _ in 0..10_000 {
                        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    }
                    std::hint::black_box(x);
                }
            })
        })
        .collect();

    let (blocks, sent) = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, RATE);
        let (mut n, mut sent) = (0_i64, 0_usize);
        // Played from 1:00; back to 1:00 every ten seconds; stopped for a
        // second in every ten.
        while edits.load(Ordering::Relaxed) < EDITS || hands.load(Ordering::Relaxed) < HAND || n < 20_000 {
            let lap = n % 1_875;
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples(2_880_000 + lap.min(1_700) * 256),
                    playing: lap < 1_700,
                    bpm: 173.0,
                    quarters_past: 0.0,
                    metronome: false,
                    rate: 1.0,
                    fraction: 0.0,
                    looping: Default::default(),
                    meter: Default::default(),
                });
            }
            rig.run(&mut processor, &block);
            sent += rig.output::<Dmx>(0).map_or(0, |out| out.len());
            block = block.next();
            n += 1;
        }
        (n, sent)
    });
    done.store(true, Ordering::Relaxed);
    let turns = editor.join().expect("the editor finished");
    for spinner in spinners {
        spinner.join().expect("a spinner finished");
    }
    let (edits, hands) = (edits.load(Ordering::Relaxed), hands.load(Ordering::Relaxed));
    println!(
        "{blocks} blocks of 256 ({:.0} s of show), {sent} DMX events, no allocation: meanwhile {edits} edits built and {hands} hand commands, {turns} turns, {SPINNERS} threads spinning",
        blocks as f64 * 256.0 / 48_000.0
    );
    assert!(sent > 0 && edits >= EDITS && hands >= HAND);
}
