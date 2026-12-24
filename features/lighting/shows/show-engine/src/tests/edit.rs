//! An edit is in the next DMX frame evaluated: on a show of the size in
//! `lighting-data` (Bye Bye Bye's cue list at Norco, 69 fixtures, the
//! shipped profile), an edit to the cue under the playhead at 2:00 is on
//! the wire in the first block after the tick takes it, on that block's
//! first sample, while the transport plays on; and what's on the wire is
//! the edited show's frame as played. Counted in frames and blocks, never
//! in wall time: it holds on a loaded machine.

use super::common;

use crate::ShowControl;
use common::{Desk, RATE, Ticking, bye_bye_bye, full, norco, reference, resolved, state_at};
use fixture::Attribute;
use light_show::CueValue;
use show::CueListId;
use show_player::PlayerCommand;
use tempo_map::{TempoMap, TimeSignature};

const HZ: u32 = 40;

#[test]
fn an_edit_near_the_playhead_is_in_the_next_frame_evaluated() {
    let tempo = TempoMap::constant(173.0, TimeSignature::COMMON);
    let (list, sections) = bye_bye_bye();
    let (controller, mut desk) = Desk::with(256, 4_096, Ticking::AfterEachBlock);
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

    // Play from 1:59 to 2:00.
    desk.at = common::seconds(119.0);
    desk.play_to(common::seconds(120.0));
    let stage = norco();
    let numbers = stage.table.universes();
    let now = state_at(&desk.sent, i64::MAX, &numbers);

    // The cue under the playhead gets one more direct value: some fixture
    // that isn't at full goes to full (a direct value beats a recipe).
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
    let bars = show_cook::list::bars_at(&tempo, RATE.seconds(time::Samples(desk.at)));
    // Resolving sorts the cues by place, so the cue is found by its name.
    let name = &playing.cues[playing
        .cues
        .iter()
        .rposition(|c| c.position().is_some_and(|p| p <= bars))
        .expect("a cue is playing at 2:00")]
    .name;
    let cue = list.cues.iter().position(|c| &c.name == name).unwrap();
    let mut edited = list.clone();
    edited.cues[cue].values.push(CueValue {
        chan,
        attr: Attribute::Dimmer,
        value: 1.0,
    });

    control
        .follow(
            norco(),
            &[light_show::contract::list_to_contract(&edited, CueListId(1), 1)],
            &tempo,
            &sections,
        )
        .unwrap();
    // The tick takes the build and evaluates from the playhead on: the
    // first frame it evaluates is the edited show's.
    let evaluated = control.controller().evaluated();
    desk.settle();
    assert!(control.controller().evaluated() > evaluated, "the tick evaluated with the edit");
    let shown = desk.at;
    let out = desk.block();
    let first = out.iter().find(|e| e.universe == universe && e.channel + 1 == offset);
    assert_eq!(
        first.map(|e| (e.offset, e.level)),
        Some((0, 255)),
        "on the wire in the next block, on its first sample"
    );

    // And what's on the wire is the edited show's frame, as played.
    let k = u64::try_from(shown).unwrap() * u64::from(HZ) / u64::from(RATE.hz());
    let want = reference(&stage, &resolved(&edited, &sections, &tempo), &tempo, HZ, k + 1);
    assert_eq!(state_at(&desk.sent, shown, &numbers), full(&want[k as usize], &numbers));
    println!("the edit at 2:00 (frame {k}) was in the first frame evaluated after it, on the wire at sample {shown}");
}
