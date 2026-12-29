//! What an effect is for: which macro has it, and which folder it is in.

use super::*;

/// The effects the macro called `name` moves.
fn of(page: &Page, name: &str) -> Vec<String> {
    let cell = page.cell(name).unwrap_or_else(|| panic!("no {name}: {:?}", names(page)));
    moved(cell).into_iter().map(str::to_owned).collect()
}

fn phase(effect: &str, values: &[(&str, f64)]) -> Option<Phase> {
    let song = song().track("Any").effect(effect, values);
    Sets::factory().phase_of(&song.chain("Any").lanes[0].blocks[0])
}

#[test]
fn a_compressor_that_is_mixed_in_is_thicks_and_the_other_punchs() {
    let sets = sets();
    let mixed_in = |song: Song| song.effect("comp", &[("mix", 0.4)]);
    let whole = |song: Song| song.effect("comp", &[("threshold", -20.0)]);
    let page = whole(mixed_in(song().track("Kick"))).page(&sets, "Kick");
    assert_eq!(
        (of(&page, "Thick"), of(&page, "Punch")),
        (vec!["1".to_owned()], vec!["2".to_owned()])
    );
    let page = mixed_in(whole(song().track("Kick"))).page(&sets, "Kick");
    assert_eq!(
        (of(&page, "Thick"), of(&page, "Punch")),
        (vec!["2".to_owned()], vec!["1".to_owned()])
    );
}

#[test]
fn so_is_one_that_is_called_smash() {
    let sets = sets();
    let song = song()
        .track("Kick")
        .effect("comp", &[("mix", 0.9)])
        .called("Drum Smash")
        .effect("comp", &[("threshold", -20.0)]);
    let page = song.page(&sets, "Kick");
    assert_eq!(
        (of(&page, "Thick"), of(&page, "Punch")),
        (vec!["1".to_owned()], vec!["2".to_owned()])
    );
}

/// All of it wet there is no more of it to have; it still isn't the one
/// that lets the hit through.
#[test]
fn one_called_smash_isnt_punchs_when_it_is_all_wet() {
    let sets = sets();
    let song = song()
        .track("Kick")
        .effect("comp", &[])
        .called("Smash")
        .effect("comp", &[("threshold", -20.0)]);
    assert_eq!(of(&song.page(&sets, "Kick"), "Punch"), ["2"]);
}

#[test]
fn a_compressor_another_track_opens_is_ducks() {
    let sets = sets();
    let song = song()
        .track("Bass")
        .effect("comp", &[("threshold", -20.0)])
        .but(|block| block.key = Some("Kick".to_owned()))
        .chosen("kick");
    let page = song.page(&sets, "Bass");
    let duck = page.cell("Duck").expect("there");
    assert_eq!(duck.phase, Some(Phase::Relational));
    assert!(close(duck.knob.value.get(), 20.0 / 30.0));
    assert_eq!(of(&page, "Duck"), ["1"]);
    assert!(page.cell("Punch").expect("offered").adds.is_some(), "it isn't Punch's");
}

/// Fast on and slow off it follows the level, not the hits.
#[test]
fn a_compressor_that_evens_out_is_evens() {
    let sets = sets();
    let song = song().track("Kick").effect("comp", &[("attack", 2.0), ("release", 400.0)]);
    let page = song.page(&sets, "Kick");
    assert_eq!(of(&page, "Even"), ["1"]);
    assert_eq!(page.cell("Even").expect("there").phase, Some(Phase::Rescue));
    assert!(page.cell("Punch").expect("offered").adds.is_some());
}

#[test]
fn an_eq_rescues_when_it_only_takes_away() {
    let cut = [("on_3", 1.0), ("freq_3", 300.0), ("gain_3", -4.0)];
    assert_eq!(phase("eq", &cut), Some(Phase::Rescue));
    assert_eq!(phase("eq", &[("on_3", 1.0), ("type_3", 3.0)]), Some(Phase::Rescue), "a low cut");
    let more = [cut.as_slice(), &[("on_4", 1.0), ("gain_4", 1.0)]].concat();
    assert_eq!(phase("eq", &more), Some(Phase::Tone));
    let off = [cut.as_slice(), &[("on_4", 0.0), ("gain_4", 1.0)]].concat();
    assert_eq!(phase("eq", &off), Some(Phase::Rescue), "a band that is off adds nothing");
    assert_eq!(phase("eq", &[]), Some(Phase::Tone), "nothing is done on it yet");
}

#[test]
fn an_effect_is_for_what_somebody_said_and_then_what_it_is_called() {
    let sets = Sets::factory();
    let boost = [("on_3", 1.0), ("gain_3", 4.0)];
    let song = song().track("Any").effect("eq", &boost).called("Rescue EQ");
    let block = &song.chain("Any").lanes[0].blocks[0];
    assert_eq!(sets.phase_of(block), Some(Phase::Rescue));
    assert_eq!(sets.phase_of(&block.clone().phase(Phase::Polish)), Some(Phase::Polish));
    assert_eq!(phase("sampler", &[]), None);
}

#[test]
fn the_effects_are_in_the_folders_of_their_phases() {
    let sets = Sets::factory();
    let song = song()
        .track("Any")
        .effect("sampler", &[])
        .effect("gate", &[])
        .effect("reverb", &[])
        .effect("comp", &[])
        .effect("saturation", &[]);
    let chain = song.chain("Any");
    let before = chain.clone();
    let folders = sets.folders(chain);
    let there: Vec<(Option<Phase>, Vec<&str>)> = folders
        .all
        .iter()
        .map(|folder| (folder.phase, folder.blocks.iter().map(String::as_str).collect()))
        .collect();
    let wanted = [
        (None, vec!["1"]),
        (Some(Phase::Rescue), vec!["2"]),
        (Some(Phase::Tone), vec!["4", "5"]),
        (Some(Phase::Depth), vec!["3"]),
    ];
    assert_eq!(there, wanted);
    assert!(!folders.is_in_order, "the reverb is compressed");
    assert_eq!(*chain, before);
}

#[test]
fn effects_in_the_order_of_the_mix_are_said_to_be() {
    let sets = Sets::factory();
    let song = song()
        .track("Any")
        .effect("sampler", &[])
        .effect("gate", &[])
        .effect("comp", &[])
        .effect("saturation", &[])
        .effect("reverb", &[]);
    assert!(sets.folders(song.chain("Any")).is_in_order);
    assert!(sets.folders(&effect_chains::new_chain(Owner::Master)).all.is_empty());
}

/// The page has the same groups, in the order of the mix.
#[test]
fn the_macros_are_grouped_by_what_they_are_for() {
    let page = busy().page(&sets(), "Kick");
    let groups: Vec<(Option<Phase>, Vec<&Cell>)> = page.groups().collect();
    let phases: Vec<Option<Phase>> = groups.iter().map(|(phase, _)| *phase).collect();
    let in_order: Vec<Option<Phase>> = Phase::ALL
        .map(Some)
        .into_iter()
        .chain([None])
        .filter(|phase| phases.contains(phase))
        .collect();
    assert_eq!(phases, in_order);
    let count: usize = groups.iter().map(|(_, cells)| cells.len()).sum();
    assert_eq!(count, page.cells.len(), "each is in one");
}
