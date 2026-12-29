//! Regression tests: busking during active programmed-show playback.
//!
//! Every busk operation (Hit, Fill, Build, Stop, Stop groove, Blue Out,
//! Black Out, Walk-in) must:
//! 1. layer over / override the running programmed show while active;
//! 2. never clear or corrupt the show's items, lanes, or underlying state;
//! 3. return to the EXACT DMX frame the show alone outputs at that playhead
//!    once the one-shot ends or the toggle is released.

use super::studio_parts;
use super::support;

use crate::{Config, Engine, EngineAction, Output};
use project::Project as _;
use support::{
    BuskItems, BuskOp, apply_drives, apply_shaped, desk_live, diff_lights, dmx_energy, engage, import_out_of_the_black, load_show,
    phone_desk, release, synced_busk,
};
use transport::{Transport as _, TransportAction};

const RATE: u64 = 48_000;
const HZ: u64 = 40;
/// Samples per 40 Hz DMX frame (1200 at 48 kHz).
const DMX_FRAME_SAMPLES: u64 = RATE / HZ;

/// Advance two engines in exact sample lockstep by `frames` DMX frames.
fn step_both(a: &Engine, b: &Engine, frames: usize) {
    let mut scratch = Vec::new();
    for _ in 0..frames {
        a.render_into(DMX_FRAME_SAMPLES, &mut scratch).expect("render reference");
        b.render_into(DMX_FRAME_SAMPLES, &mut scratch).expect("render busked");
    }
}

fn verify_all_busk_ops_during_playback(convert_show: bool) {
    let imported = import_out_of_the_black();
    let effects_ref = tempfile::tempdir().expect("effects tempdir");
    let effects_busk = tempfile::tempdir().expect("effects tempdir");

    let cfg = Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    };
    let reference = studio_parts::start(cfg).expect("start reference engine");
    let busked = studio_parts::start(cfg).expect("start busked engine");

    load_show(&reference, &imported, effects_ref.path(), convert_show);
    load_show(&busked, &imported, effects_busk.path(), convert_show);

    let items_before = busked.project.state().items.clone();
    let desk = phone_desk(&busked);
    let items = BuskItems::pick(&desk);
    let mut busk = synced_busk();

    // Seek into an actively lit chorus section (~30s into Out of the Black)
    // and start playback on both engines in exact lockstep.
    let seek = EngineAction::Transport(TransportAction::SeekNow { seconds: 30.0 });
    reference.execute(seek.clone()).expect("seek reference");
    busked.execute(seek).expect("seek busked");
    reference
        .execute(EngineAction::Transport(TransportAction::Play))
        .expect("play reference");
    busked.execute(EngineAction::Transport(TransportAction::Play)).expect("play busked");

    // Warm up several DMX frames so the show is actively outputting DMX.
    step_both(&reference, &busked, 8);
    let ref_initial = reference.lights().expect("reference lights");
    let busk_initial = busked.lights().expect("busked lights");
    assert!(
        dmx_energy(&ref_initial) > 0,
        "programmed show must be actively lit at 30s (energy=0)"
    );
    assert_eq!(
        diff_lights(&busk_initial, &ref_initial),
        None,
        "busked engine must match reference before any busk operation"
    );

    let mut now_ms = 30_000.0;

    for op in BuskOp::ALL {
        // 1. Before: confirm lockstep equality with reference show.
        step_both(&reference, &busked, 4);
        now_ms += 4.0 * 25.0;
        let ref_before = reference.lights().expect("ref before");
        let busk_before = busked.lights().expect("busk before");
        assert_eq!(
            diff_lights(&busk_before, &ref_before),
            None,
            "[convert={convert_show}] before {}: DMX diverged from reference",
            op.name()
        );

        // 2. Engage the busk operation during active playback.
        let drives = engage(&mut busk, &items, op, now_ms);
        apply_drives(&busked, &desk, drives);

        // Advance while the busk operation is active; for time-driven ops
        // (Build, Stop, StopGroove), also drive `Busk::tick`.
        let mut saw_effect = false;
        let active_frames: usize = match op {
            // Stop needs > 1 beat + 120ms (~620ms at 120 BPM) to hit + settle to STOP_LOW freeze.
            BuskOp::Stop => 32,
            // StopGroove needs several ticks to decay audibly/visibly below the frozen frame.
            BuskOp::StopGroove => 16,
            // Build ramps across ticks.
            BuskOp::Build => 12,
            _ => 6,
        };
        for frame in 0..active_frames {
            step_both(&reference, &busked, 1);
            now_ms += 25.0;
            if matches!(op, BuskOp::Build | BuskOp::Stop | BuskOp::StopGroove) {
                let tick_drives = busk.tick(now_ms);
                apply_drives(&busked, &desk, tick_drives);
            }
            if op == BuskOp::Build && frame == 6 {
                let ramp = busk.press(launcher_model::busk::BuskPress::BuildFader(1.0));
                apply_drives(&busked, &desk, ramp);
            }
            let r = reference.lights().expect("ref during");
            let b = busked.lights().expect("busk during");
            if diff_lights(&b, &r).is_some() {
                saw_effect = true;
            }
        }
        assert!(
            saw_effect,
            "[convert={convert_show}] during {}: DMX never differed from reference (busk was a no-op?)",
            op.name()
        );

        // 3. Release / end the busk operation.
        let end_drives = release(&mut busk, op, now_ms);
        apply_drives(&busked, &desk, end_drives);

        // 4. After return: step through multiple subsequent DMX frames and
        //    assert exact frame-by-frame equality with the untouched show.
        // Allow 1 frame for the newly swapped state to flush through Stamp -> DmxOutlet,
        // then assert exact equality on every following frame.
        step_both(&reference, &busked, 2);
        now_ms += 50.0;
        for check_frame in 0..10 {
            step_both(&reference, &busked, 1);
            now_ms += 25.0;
            let r = reference.lights().expect("ref after");
            let b = busked.lights().expect("busk after");
            if let Some(diff) = diff_lights(&b, &r) {
                panic!(
                    "[convert={convert_show}] after releasing {} (frame +{check_frame}): DMX did not return to show! diff: {diff}",
                    op.name()
                );
            }
        }

        // Verify the show's items were untouched and no live/held columns remain stuck.
        assert_eq!(
            busked.project.state().items,
            items_before,
            "[convert={convert_show}] {} mutated or cleared the show's lighting items!",
            op.name()
        );
        let live = desk_live(&busked);
        let stuck: Vec<_> = live
            .columns
            .iter()
            .filter(|(_, s)| !s.live.is_empty() || !s.held.is_empty())
            .collect();
        assert!(
            stuck.is_empty(),
            "[convert={convert_show}] after releasing {}: stuck desk columns remain active: {stuck:?}",
            op.name()
        );
    }
}

#[test]
fn every_busk_operation_during_show_playback_takes_effect_and_returns_exact_show_dmx() {
    verify_all_busk_ops_during_playback(false);
}

#[test]
fn every_busk_operation_on_converted_press_show_returns_exact_show_dmx() {
    verify_all_busk_ops_during_playback(true);
}

#[test]
fn chained_busk_operations_back_to_back_preserve_show_state() {
    let imported = import_out_of_the_black();
    let effects_ref = tempfile::tempdir().expect("effects tempdir");
    let effects_busk = tempfile::tempdir().expect("effects tempdir");

    let cfg = Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    };
    let reference = studio_parts::start(cfg).expect("start reference");
    let busked = studio_parts::start(cfg).expect("start busked");
    load_show(&reference, &imported, effects_ref.path(), false);
    load_show(&busked, &imported, effects_busk.path(), false);

    let desk = phone_desk(&busked);
    let items = BuskItems::pick(&desk);
    let mut busk = synced_busk();

    let seek = EngineAction::Transport(TransportAction::SeekNow { seconds: 45.0 });
    reference.execute(seek.clone()).expect("seek ref");
    busked.execute(seek).expect("seek busk");
    reference.execute(EngineAction::Transport(TransportAction::Play)).expect("play ref");
    busked.execute(EngineAction::Transport(TransportAction::Play)).expect("play busk");
    step_both(&reference, &busked, 6);

    let mut now_ms = 45_000.0;
    // Rapidly overlap and chain busk actions: Hit while Blue Out, switch to Black Out,
    // toggle off, run Stop Groove over a Build, release both.
    let d = engage(&mut busk, &items, BuskOp::BlueOut, now_ms);
    apply_drives(&busked, &desk, d);
    step_both(&reference, &busked, 3);
    now_ms += 75.0;

    let d = engage(&mut busk, &items, BuskOp::Hit, now_ms);
    apply_drives(&busked, &desk, d);
    step_both(&reference, &busked, 2);
    now_ms += 50.0;

    let d = release(&mut busk, BuskOp::Hit, now_ms);
    apply_drives(&busked, &desk, d);
    let d = engage(&mut busk, &items, BuskOp::BlackOut, now_ms);
    apply_drives(&busked, &desk, d);
    step_both(&reference, &busked, 3);
    now_ms += 75.0;

    let d = release(&mut busk, BuskOp::BlackOut, now_ms);
    apply_drives(&busked, &desk, d);
    step_both(&reference, &busked, 4);
    now_ms += 100.0;

    let d = engage(&mut busk, &items, BuskOp::Build, now_ms);
    apply_drives(&busked, &desk, d);
    let d = engage(&mut busk, &items, BuskOp::StopGroove, now_ms);
    apply_drives(&busked, &desk, d);
    for _ in 0..8 {
        step_both(&reference, &busked, 1);
        now_ms += 25.0;
        let td = busk.tick(now_ms);
        apply_drives(&busked, &desk, td);
    }
    let d = release(&mut busk, BuskOp::StopGroove, now_ms);
    apply_drives(&busked, &desk, d);
    let d = release(&mut busk, BuskOp::Build, now_ms);
    apply_drives(&busked, &desk, d);

    step_both(&reference, &busked, 2);
    for f in 0..20 {
        step_both(&reference, &busked, 1);
        let r = reference.lights().expect("ref");
        let b = busked.lights().expect("busk");
        if let Some(diff) = diff_lights(&b, &r) {
            panic!("chained busk return mismatch at frame +{f}: {diff}");
        }
    }
}

/// Hit and Fill as the app plays them under a library look (on the roles
/// reached, at the look's strength, an effect added where a column has
/// none) layer over the playing show: they change the DMX while down, and
/// after it's exactly the show's, every column's owner as it was before.
#[test]
fn a_shaped_hit_or_fill_layers_on_the_show_and_takes_no_column() {
    let imported = import_out_of_the_black();
    let effects_ref = tempfile::tempdir().expect("effects tempdir");
    let effects_busk = tempfile::tempdir().expect("effects tempdir");
    let cfg = Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    };
    let reference = studio_parts::start(cfg).expect("start reference");
    let busked = studio_parts::start(cfg).expect("start busked");
    load_show(&reference, &imported, effects_ref.path(), true);
    load_show(&busked, &imported, effects_busk.path(), true);
    let desk = phone_desk(&busked);
    let items = BuskItems::pick(&desk);
    let groups: Vec<String> = desk.groups.iter().map(|g| g.name.clone()).collect();
    let seek = EngineAction::Transport(TransportAction::SeekNow { seconds: 30.0 });
    reference.execute(seek.clone()).expect("seek ref");
    busked.execute(seek).expect("seek busk");
    reference.execute(EngineAction::Transport(TransportAction::Play)).expect("play ref");
    busked.execute(EngineAction::Transport(TransportAction::Play)).expect("play busk");
    step_both(&reference, &busked, 8);
    let owners = |engine: &Engine| {
        desk_live(engine)
            .columns
            .iter()
            .map(|(c, s)| (*c, s.owner.clone()))
            .collect::<Vec<_>>()
    };
    let effect = launcher_model::live_fx::FxItem::Effect("flash".into());
    for (name, item) in [
        ("hit", items.hit.item.clone()),
        ("fill", items.fill.clone()),
        ("flash effect", effect),
    ] {
        let before = owners(&busked);
        let show_before = busked.project.state().show.clone();
        apply_shaped(&busked, &item, true, &groups, 0.6);
        assert!(
            busked.project.state().show == show_before,
            "{name}: the press edited the song's desk or palettes (a save, and a whole show rebuilt)"
        );
        let mut changed = false;
        for _ in 0..6 {
            step_both(&reference, &busked, 1);
            changed |= diff_lights(&busked.lights().unwrap(), &reference.lights().unwrap()).is_some();
        }
        assert!(changed, "{name}: the DMX never changed while it was down");
        apply_shaped(&busked, &item, false, &groups, 0.6);
        // A library effect let go plays its fall-away from its peak (a clip
        // of four beats from the release, `desk_items`, #1397); an entry
        // lets go at once.
        let fall_away = match &item {
            launcher_model::live_fx::FxItem::Effect(_) => (4.0 * 60.0 / busked.transport.sent().bpm * HZ as f64).ceil() as usize,
            launcher_model::live_fx::FxItem::Entry(_) => 0,
        };
        step_both(&reference, &busked, 2 + fall_away);
        for frame in 0..10 {
            step_both(&reference, &busked, 1);
            if let Some(diff) = diff_lights(&busked.lights().unwrap(), &reference.lights().unwrap()) {
                panic!("{name}: after it (frame +{frame}) not the show's DMX: {diff}");
            }
        }
        let after = owners(&busked);
        let hand = |o: &[(playback::ColumnId, playback::Owner)]| o.iter().filter(|(_, w)| *w != playback::Owner::Timeline).count();
        assert_eq!(hand(&after), hand(&before), "{name}: it took columns from the show: {after:?}");
        let stuck: Vec<_> = desk_live(&busked)
            .columns
            .into_iter()
            .filter(|(_, s)| !s.live.is_empty() || !s.held.is_empty())
            .collect();
        assert!(stuck.is_empty(), "{name}: left on the desk: {stuck:?}");
    }
}

/// The most any light flashes in a second while a stutter is held as Fill for
/// four, over the song's look 30 seconds in: each fixture's light as it's sent
/// (its dimmer times its brightest emitter), a flash as the safety stage
/// counts one. The first second only says which way each light goes.
fn busiest_second_of_a_fill(rules: &[light_safety::SafetyAction]) -> usize {
    /// A tenth of full (`light-safety-engine`'s rule).
    const FLASH: f32 = 0.1;
    let imported = import_out_of_the_black();
    let effects = tempfile::tempdir().expect("effects tempdir");
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    })
    .expect("start");
    load_show(&engine, &imported, effects.path(), true);
    for rule in rules {
        engine.project.execute(rule.clone().into()).expect("a rule");
    }
    for moved in [TransportAction::SeekNow { seconds: 30.0 }, TransportAction::Play] {
        engine.execute(EngineAction::Transport(moved)).expect("played");
    }
    let desk = phone_desk(&engine);
    let fill = launcher_model::live_fx::FxItem::Effect("stutter".into());
    let groups: Vec<String> = desk.groups.iter().map(|g| g.name.clone()).collect();
    apply_shaped(&engine, &fill, true, &groups, 1.0);
    let project = engine.project.state();
    let rig = show_import::pairing::rig(&project);
    let mut scratch = Vec::new();
    // By fixture: whether it last went up, how far, and the frames it flashed in.
    let mut lights: std::collections::BTreeMap<_, (bool, f32, Vec<usize>)> = std::collections::BTreeMap::new();
    let second = HZ as usize;
    for frame in 0..5 * second {
        engine.render_into(DMX_FRAME_SAMPLES, &mut scratch).expect("render");
        let sent = engine.lights().expect("lights");
        for (n, reading) in stage_picture::readings(&rig.patch, &rig.fixtures, |n| sent.universe(n))
            .into_iter()
            .enumerate()
        {
            let light = reading.fixture.intensity;
            let (up, edge, flashes) = lights.entry(n).or_insert((false, light, Vec::new()));
            if *up {
                if *edge - light >= FLASH {
                    (*up, *edge) = (false, light);
                }
                *edge = edge.max(light);
            } else if light - *edge >= FLASH {
                (*up, *edge) = (true, light);
                flashes.extend((frame >= second).then_some(frame));
            } else {
                *edge = edge.min(light);
            }
        }
    }
    lights
        .values()
        .flat_map(|(_, _, flashes)| {
            flashes
                .iter()
                .map(|at| flashes.iter().filter(|f| (*at..at + second).contains(*f)).count())
        })
        .max()
        .unwrap_or(0)
}

/// What the audience sees of Fill is held to the venue's number, and with
/// strobes off to one flash a second; a venue that says none has none.
#[test]
fn a_held_fill_flashes_no_faster_than_the_venue_lets() {
    use light_safety::SafetyAction::{SetStrobe, SetVenueCeiling};
    let as_played = busiest_second_of_a_fill(&[]);
    assert!(as_played > 4, "nobody said: {as_played}");
    let own = busiest_second_of_a_fill(&[SetVenueCeiling { hz: 3.0 }]);
    assert_eq!(own, 3, "the venue's own three");
    let off = busiest_second_of_a_fill(&[SetStrobe {
        max_hz: 22.0,
        enabled: false,
    }]);
    assert_eq!(off, 1, "strobes off");
}
