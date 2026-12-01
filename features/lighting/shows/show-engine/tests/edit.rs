//! An edit reaches the lights quickly: on a four-minute show of the size
//! in `lighting-data` (Bye Bye Bye's cue list at Norco, 69 fixtures, the
//! shipped profile), an edit to the cue under the playhead is on the wire
//! within a second, while the real-time side keeps running blocks and the
//! whole show is recooked behind it without the real-time side waiting.
//!
//! The playhead is parked (the transport stopped at 2:00), so "on the
//! lights" is the frame under it: what a stopped desk shows, and what a
//! playing one shows from the frame it reaches next.

mod common;

use std::time::{Duration, Instant};

use common::{Desk, RATE, bye_bye_bye, full, norco, reference, resolved, state_at};
use fixture::Attribute;
use light_show::CueValue;
use show::CueListId;
use show_engine::ShowControl;
use show_player::PlayerCommand;
use tempo_map::{TempoMap, TimeSignature};

const HZ: u32 = 40;
const LENGTH: f64 = 240.0;

#[test]
fn an_edit_near_the_playhead_is_on_the_lights_within_a_second() {
    let tempo = TempoMap::constant(173.0, TimeSignature::COMMON);
    let (list, sections) = bye_bye_bye();
    let (controller, mut desk) = Desk::new(256, 64);
    let mut control = ShowControl::new(controller, RATE, LENGTH);
    control
        .follow(norco(), &[light_show::contract::list_to_contract(&list, CueListId(1), 1)], &tempo, &sections)
        .unwrap();
    control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
    assert!(control.wait_cooked(Duration::from_secs(120)), "the first cook finishes");
    let (_, first_whole) = control.timings();

    // Park the playhead at 2:00.
    let at = common::seconds(120.0);
    desk.at = at;
    desk.playing = false;
    desk.block();
    let k = (at as u64) * u64::from(HZ) / u64::from(RATE.hz());

    // The cue under the playhead gets one more direct value: some fixture
    // that isn't at full goes to full (a direct value beats a recipe).
    let stage = norco();
    let numbers = stage.table.universes();
    let now = state_at(&desk.sent, i64::MAX, &numbers);
    let (chan, offset, universe) = stage
        .table
        .iter()
        .find_map(|(chan, fixture)| {
            let offset = fixture.map.offset_of(&Attribute::Dimmer)?;
            let byte = now.byte(fixture.address.universe, fixture.address.start_channel + offset);
            (byte < 200).then_some((chan, fixture.address.start_channel + offset, fixture.address.universe))
        })
        .expect("a fixture not at full at 2:00");
    let playing = resolved(&list, &sections, &tempo);
    let bars = show_cook::list::bars_at(&tempo, RATE.seconds(time::Samples(at)));
    // Resolving sorts the cues by place, so the cue is found by its name.
    let name = &playing.cues[playing.cues.iter().rposition(|c| c.position().is_some_and(|p| p <= bars)).expect("a cue is playing at 2:00")].name;
    let cue = list.cues.iter().position(|c| &c.name == name).unwrap();
    let mut edited = list.clone();
    edited.cues[cue].values.push(CueValue {
        chan,
        attr: Attribute::Dimmer,
        value: 1.0,
    });

    let asked = Instant::now();
    control
        .follow(norco(), &[light_show::contract::list_to_contract(&edited, CueListId(1), 1)], &tempo, &sections)
        .unwrap();
    let mut longest_block = Duration::ZERO;
    let mut blocks = 0;
    while now_byte(&desk, &numbers, universe, offset) < 255 && asked.elapsed() < Duration::from_secs(5) {
        let one = Instant::now();
        desk.block();
        longest_block = longest_block.max(one.elapsed());
        blocks += 1;
    }
    let edit_to_light = asked.elapsed();
    assert_eq!(now_byte(&desk, &numbers, universe, offset), 255, "the edit reached the wire");
    // The real-time side never waited on the cook: it kept running blocks
    // while the cook went on.
    while !control.wait_cooked(Duration::ZERO) {
        let one = Instant::now();
        desk.block();
        longest_block = longest_block.max(one.elapsed());
        blocks += 1;
        assert!(asked.elapsed() < Duration::from_secs(120), "the recook finishes");
    }
    let (first, whole) = control.timings();
    println!(
        "Bye Bye Bye at Norco, 4 min: first cook {:.1} s; an edit at 2:00 on the wire in {:.0} ms (published after {:.0} ms), recooked whole in {:.1} s; {blocks} blocks ran meanwhile, the longest {:.0} µs",
        first_whole.unwrap().as_secs_f64(),
        edit_to_light.as_secs_f64() * 1e3,
        first.unwrap().as_secs_f64() * 1e3,
        whole.unwrap().as_secs_f64(),
        longest_block.as_secs_f64() * 1e6
    );
    assert!(edit_to_light < Duration::from_secs(1), "{edit_to_light:?}");
    assert!(longest_block < Duration::from_millis(2), "{longest_block:?}");

    // And what's on the wire is the edited show's frame, as played.
    let want = reference(&stage, &resolved(&edited, &sections, &tempo), &tempo, HZ, k + 1);
    assert_eq!(state_at(&desk.sent, i64::MAX, &numbers), full(&want[k as usize], &numbers));
}

fn now_byte(desk: &Desk, numbers: &[u16], universe: u16, channel1: u16) -> u8 {
    state_at(&desk.sent, i64::MAX, numbers).byte(universe, channel1)
}
