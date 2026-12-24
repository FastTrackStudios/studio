//! The values a chain and a cue sheet write for a delay that leaves its
//! sync and its notes out are the `delay` contract's. Here because those
//! crates know no processor's contract, and this one knows all three.

use signal::{Block, Chain, Since};

#[test]
fn a_new_delays_times_are_the_delay_contracts() {
    let mut named = Block::signal("dly", "delay");
    named.state_delay_times(Since::Now);
    let mut numbered = Block::signal("7", "delay");
    numbered.state_delay_times(Since::Now);
    assert_eq!((named.params.len(), numbered.params.len()), (3, 3));
    for (id, held) in &named.params {
        let at = delay::position(id).expect("a delay parameter");
        let parameter = &delay::parameters()[at];
        assert_eq!(*held, parameter.default, "{id}");
        assert_eq!(
            numbered.params[&at.to_string()],
            parameter.normalize(parameter.default).get(),
            "{id} by number"
        );
    }
}

#[test]
fn a_cue_sheet_times_a_delay_that_leaves_its_notes_out_on_the_contracts_note() {
    let chain = Chain::serial("Rig", vec![Block::signal("dly", "delay")]);
    let times = signal_cues::synced_times(&chain, 120.0);
    let label = signal_cues::note_label(f64::from(delay::DEFAULT_NOTE));
    assert_eq!(
        times.iter().map(|t| (t.parameter, t.ms, t.note)).collect::<Vec<_>>(),
        [("time_l", 250.0, label), ("time_r", 250.0, label)]
    );
}
