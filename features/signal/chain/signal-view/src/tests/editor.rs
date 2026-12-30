//! The chain editor in the view bench, headless, on the guitar fixture
//! (Board: Drive, Echo → Amp: Amp, Cab → Rack: Room): each gesture done as a
//! person does it, then the action sent and the chain after; the re-render
//! counts; a chain of every processor drawn with no face missing.

use dioxus::prelude::*;
use effect_chains::EffectsAction;
use effect_chains::Owner;
use project::ProjectAction;
use signal::{ChainAction, PresetAction};
use timeline_view_model::Edit;
use track::TrackId;
use view_shell::View;
use view_test::Mounted;

const GUITAR: Owner = Owner::Track(TrackId(1));
const SIZE: (u32, u32) = (1600, 1000);

fn opened() -> Mounted {
    let mut view = Mounted::sized(View::Signal, view_fixtures::named("guitar").unwrap(), SIZE);
    view.tick(16.0);
    view
}

fn press(view: &mut Mounted, name: &str, value: &str) {
    let at = view.middle(name, value).unwrap_or_else(|| panic!("no {name}={value}"));
    view.click(at);
}

/// The chain actions sent (effects edits on the guitar track), in order.
fn sent(view: &mut Mounted) -> Vec<ChainAction> {
    view.sent()
        .into_iter()
        .filter_map(|sent| match sent.edit {
            Edit::Project(ProjectAction::Effects(EffectsAction { owner, action })) if owner == GUITAR => Some(action),
            _ => None,
        })
        .collect()
}

/// Each lane's blocks after, by id.
fn lanes(view: &Mounted) -> Vec<(String, Vec<String>)> {
    let project = view.project();
    let chain = project.effects.chain(GUITAR).expect("the rig");
    chain
        .lanes
        .iter()
        .map(|layer| (layer.name.clone(), layer.blocks.iter().map(|block| block.id.clone()).collect()))
        .collect()
}

/// The drive's knob (`fts:saturation`'s own face) dragged `up` pixels from
/// its middle; what that sets it to.
fn turn_drive(view: &mut Mounted, up: f32) -> (String, f64) {
    let drive = saturation::parameters()
        .into_iter()
        .find(|parameter| parameter.name == "Drive")
        .expect("the drive");
    let key = signal::parameter_key(&drive.id);
    let (x, y) = view.middle("data-knob", &key).expect("the drive's knob");
    view.drag((x, y), (x, y - up));
    (key, face::hardware::turned(&drive, drive.default_position(), f64::from(up)))
}

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn adding_from_the_browser_puts_the_processor_at_the_selected_lanes_end() {
    let mut view = opened();
    press(&mut view, "data-lane-end", "Amp");
    press(&mut view, "data-pick", "fts:delay");
    let sent = sent(&mut view);
    assert!(
        matches!(&sent[..], [ChainAction::AddBlock { layer, block, at: None }] if layer == "Amp" && block.id == "6" && block.kind == signal::BlockKind::Signal("delay".into())),
        "{sent:?}"
    );
    assert_eq!(lanes(&view)[1], ("Amp".into(), ids(&["2", "3", "6"])));
    assert!(view.find("data-block", "6").is_some(), "drawn");
}

#[test]
fn removing_bypassing_and_replacing_a_block() {
    let mut view = opened();
    press(&mut view, "data-block-bypass", "2");
    press(&mut view, "data-remove-block", "3");
    // Replace: select the room, replace mode, the hosted plug-in.
    press(&mut view, "data-block-name", "4");
    press(&mut view, "data-replace", "off");
    press(&mut view, "data-pick", "clap:com.example.room");
    let sent = sent(&mut view);
    assert!(matches!(&sent[0], ChainAction::BypassBlock { block, bypass: true, .. } if block == "2"));
    assert!(matches!(&sent[1], ChainAction::RemoveBlock { block, .. } if block == "3"));
    assert!(
        matches!(&sent[2], ChainAction::ReplaceBlock { block, kind: signal::BlockKind::Plugin(plugin), .. } if block == "4" && plugin.id == "com.example.room"),
        "{sent:?}"
    );
    let project = view.project();
    let chain = project.effects.chain(GUITAR).unwrap();
    assert!(chain.lanes[1].blocks[0].bypass);
    assert_eq!(lanes(&view)[1].1, ids(&["2"]));
    assert_eq!(view.find("data-block", "4").map(|_| ()), Some(()), "still block 4");
    assert!(
        view.find("data-processor", "clap:com.example.room").is_some(),
        "now the hosted plug-in"
    );
}

#[test]
fn dragging_a_block_moves_it_within_its_lane_and_into_another() {
    let mut view = opened();
    // The cab onto the amp: first in its lane.
    let (from, to) = (
        view.middle("data-block-name", "3").unwrap(),
        view.middle("data-block", "2").unwrap(),
    );
    view.drag(from, to);
    assert_eq!(lanes(&view)[1].1, ids(&["3", "2"]));
    // The drive onto the room: into the rack lane, before it.
    let (from, to) = (
        view.middle("data-block-name", "1").unwrap(),
        view.middle("data-block", "4").unwrap(),
    );
    view.drag(from, to);
    let sent = sent(&mut view);
    assert!(
        matches!(&sent[..], [ChainAction::MoveBlock { block: a, to: 0, to_layer: None, .. }, ChainAction::MoveBlock { block: b, to: 0, to_layer: Some(rack), .. }] if a == "3" && b == "1" && rack == "Rack"),
        "{sent:?}"
    );
    assert_eq!(
        lanes(&view),
        [
            ("Board".into(), ids(&["5"])),
            ("Amp".into(), ids(&["3", "2"])),
            ("Rack".into(), ids(&["1", "4"]))
        ]
    );
}

#[test]
fn a_face_control_dragged_sets_that_parameter_by_its_id() {
    let mut view = opened();
    let (key, wanted) = turn_drive(&mut view, 40.0);
    let sent = sent(&mut view);
    let Some(ChainAction::SetBlockParameter {
        block, parameter, value, ..
    }) = sent.last()
    else {
        panic!("{sent:?}")
    };
    assert_eq!((block.as_str(), parameter.as_str()), ("1", key.as_str()));
    assert!((value - wanted).abs() < 1e-6, "{value} against {wanted}");
    let project = view.project();
    assert_eq!(
        project.effects.chain(GUITAR).unwrap().lanes[0].blocks[0].params.get(&key).copied(),
        Some(*value)
    );
}

#[test]
fn layers_modules_forms_and_macros() {
    let mut view = opened();
    press(&mut view, "data-add-layer", "");
    press(&mut view, "data-lane-form", "Rack");
    press(&mut view, "data-group", "2");
    // A control touched, then the macro's "assign".
    turn_drive(&mut view, 20.0);
    press(&mut view, "data-assign", "Push");
    press(&mut view, "data-remove-layer", "Layer 4");
    let sent = sent(&mut view);
    let names: Vec<&str> = sent
        .iter()
        .map(|action| match action {
            ChainAction::AddLayer { .. } => "add_layer",
            ChainAction::SetLayerForm { .. } => "set_layer_form",
            ChainAction::CreateModule { .. } => "create_module",
            ChainAction::SetBlockParameter { .. } => "set_block_parameter",
            ChainAction::AssignMacro { .. } => "assign_macro",
            ChainAction::RemoveLayer { .. } => "remove_layer",
            _ => "other",
        })
        .collect();
    let names: Vec<&str> = names.into_iter().fold(Vec::new(), |mut kept, name| {
        // A drag sends a value per step: one gesture's worth here.
        if kept.last() != Some(&name) {
            kept.push(name);
        }
        kept
    });
    assert_eq!(
        names,
        [
            "add_layer",
            "set_layer_form",
            "create_module",
            "set_block_parameter",
            "assign_macro",
            "remove_layer"
        ]
    );
    let project = view.project();
    let chain = project.effects.chain(GUITAR).unwrap();
    assert_eq!(chain.lanes[2].form.as_deref(), Some("lane"), "the rack went round to the strip");
    assert_eq!(chain.lanes[1].blocks[0].module.as_deref(), Some("m2"));
    assert_eq!(chain.macros[0].targets.len(), 1);
    assert_eq!(chain.lanes.len(), 3);
    assert!(view.find("data-form", "lane").is_some(), "drawn in its new form");
}

#[test]
fn a_block_preset_is_saved_then_loaded_into_another_block() {
    let mut view = opened();
    press(&mut view, "data-save-block", "4");
    let saved = view
        .with_bench(|bench| bench.presets.peek().blocks.first().map(|preset| preset.id.0.clone()))
        .expect("saved");
    press(&mut view, "data-block-name", "1");
    press(&mut view, "data-load-preset", &saved);
    let edits = view.with_bench(|bench| bench.preset_edits.peek().clone());
    assert!(
        matches!(&edits[..], [PresetAction::SaveBlockPreset { block, .. }, PresetAction::LoadBlockPreset { block: into, .. }] if block == "4" && into == "1"),
        "{edits:?}"
    );
}

#[test]
fn selecting_a_block_shows_its_panel_face() {
    let mut view = opened();
    assert!(view.find("data-selected", "2").is_none());
    press(&mut view, "data-block-name", "2");
    assert!(view.find("data-selected", "2").is_some());
}

#[test]
fn a_parameter_change_re_renders_that_control_only_and_a_meter_no_face() {
    let mut view = opened();
    let drive = saturation::parameters()
        .into_iter()
        .find(|parameter| parameter.name == "Drive")
        .unwrap();
    let (x, y) = view.middle("data-knob", &signal::parameter_key(&drive.id)).unwrap();
    view.move_to((x, y), false).down((x, y));
    let rendered = view.rendered(|view| {
        view.move_to((x, y - 30.0), true);
    });
    let count = |name: &str| rendered.iter().find(|(part, _)| *part == name).map_or(0, |(_, n)| *n);
    assert_eq!(
        (count("face"), count("control")),
        (1, 1),
        "the drive's face, and its one knob: {rendered:?}"
    );
    view.up((x, y - 30.0));
    let rendered = view.rendered(|view| {
        view.with_bench(|bench| {
            let mut levels = bench.levels;
            levels.set(vec![("Board".into(), 0.7)]);
        });
    });
    assert!(
        !rendered
            .iter()
            .any(|(part, _)| *part == "face" || *part == "control" || *part == "view"),
        "{rendered:?}"
    );
}

/// A rack of one block of every processor the editor offers (built in and
/// hosted): each drawn with a face, its own or the generic one, none
/// missing; which used the generic, said (and which didn't).
#[test]
fn a_chain_of_every_processor_has_a_face_for_each_and_says_which_are_generic() {
    let catalog = crate::builtin::catalog(vec![crate::builtin::example_hosted()]);
    let blocks: Vec<signal::Block> = catalog
        .processors
        .iter()
        .enumerate()
        .map(|(n, processor)| {
            let id = plugin_host::PluginId::parse(&processor.id).unwrap();
            signal::Block::new((n + 1).to_string(), signal::BlockKind::from_processor(&id, processor.name.clone()))
        })
        .collect();
    let mut layer = signal::Layer {
        name: "Rack".into(),
        form: Some("rack_2u".into()),
        blocks,
        ..signal::Layer::default()
    };
    layer.name = "Rack".into();
    let chain = signal::Chain {
        lanes: vec![layer],
        ..signal::Chain::serial("Everything", Vec::new())
    };
    let fixture = view_fixtures::built(
        "everything",
        &[
            track::TrackAction::AddTrack {
                track: track::Track::new(TrackId(1), "All"),
            }
            .into(),
            ProjectAction::Effects(EffectsAction {
                owner: GUITAR,
                action: ChainAction::ReplaceChain { chain },
            }),
        ],
        timeline::Timeline::default(),
    );
    let mut view = Mounted::sized(View::Signal, fixture, (2400, 1600));
    view.tick(16.0);
    let tree = view.tree();
    let mut generic = Vec::new();
    for processor in &catalog.processors {
        let line = tree
            .lines()
            .find(|line| line.contains(&format!("data-processor={}", processor.id)))
            .unwrap_or_else(|| panic!("{} isn't drawn", processor.id));
        assert!(line.contains("data-face="), "{line}");
        if line.contains("data-face=generic") {
            generic.push(processor.id.as_str());
        }
    }
    let own: Vec<&str> = catalog
        .processors
        .iter()
        .map(|processor| processor.id.as_str())
        .filter(|id| !generic.contains(id))
        .collect();
    // In a 2U rack: the reverb's drawn space, the modulation's Frame face,
    // and the hardware of the EQ, compressor, de-esser, gate, master limiter, drive, delay, the
    // amp (and the NAM player) and the cabinet; of a drum kit, what is in it.
    assert_eq!(
        own,
        [
            "fts:eq",
            "fts:comp",
            "fts:de-esser",
            "fts:gate",
            "fts:bass-channel",
            "fts:master-limiter",
            "fts:bass-enhancer",
            "fts:saturation",
            "fts:modulation",
            "fts:delay",
            "fts:reverb",
            "fts:amp-sim",
            "fts:cab",
            "fts:nam",
            "fts:layers"
        ],
        "generic: {generic:?}"
    );
    assert_eq!(generic.len(), catalog.processors.len() - own.len());
}

/// A press `at` this share across the insert of block `id` on its strip.
fn press_insert(view: &mut Mounted, id: &str, share: f32) {
    let (x, y, width, height) = view.find("data-fx-slot", id).expect("the insert's row");
    view.click((x + width * share, y + height / 2.0));
}

/// The mixer on the guitar's chain after `edits` of it, the controls of
/// insert `id` shown in the strip.
fn in_the_strip(edits: Vec<ChainAction>, id: &str) -> Mounted {
    let mut fixture = view_fixtures::named("guitar").unwrap();
    let edits: Vec<ProjectAction> = edits
        .into_iter()
        .map(|action| ProjectAction::Effects(EffectsAction { owner: GUITAR, action }))
        .collect();
    fixture.project = fixture.project.apply_all(&edits).expect("they can be made");
    let mut view = Mounted::sized(View::Mixer, fixture, SIZE);
    view.tick(16.0);
    press_insert(&mut view, id, 0.96);
    press(&mut view, "data-menu-item", "Controls in the strip");
    view
}

/// The same chain in the mixer: an insert's controls shown in the strip
/// draw its block's face in the strip form, and a control moved there is the
/// same action. (The bass channel's: it has no small picture of its own.)
#[test]
fn an_inserts_controls_in_the_strip_are_its_blocks_face() {
    let mut edits: Vec<ChainAction> = [("Board", "1"), ("Board", "5"), ("Amp", "2"), ("Amp", "3")]
        .map(|(layer, block)| ChainAction::RemoveBlock {
            layer: layer.into(),
            block: block.into(),
        })
        .into();
    edits.push(ChainAction::AddBlock {
        layer: "Amp".into(),
        block: signal::Block::signal("6", "bass-channel"),
        at: None,
    });
    let mut view = in_the_strip(edits, "6");
    let (_, _, width, _) = view.find("data-strip-face", "6").expect("the bass channel's strip face");
    let form = crate::strip::strip_form(width);
    assert!(view.find("data-form", form.id()).is_some(), "in the form the slot has room for");
    let (x, y) = view.middle("data-knob", "compression").expect("its compression");
    view.drag((x, y), (x, y - 20.0));
    assert!(matches!(sent(&mut view).last(), Some(ChainAction::SetBlockParameter { block, .. }) if block == "6"));
}

/// Controls below a live picture use the same face mappings as the window.
#[test]
fn both_knobs_under_each_strip_picture_turn_and_reset() {
    let library = face_library::Library::open(
        vec![(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../ui/plugin-ui/face-library/factory"),
            face_library::Origin::Factory,
        )],
        effect_schemas::all(),
    );
    for (effect, controls) in [
        ("eq", ["eq/b1_freq", "eq/b1_gain"]),
        ("comp", ["comp/threshold", "comp/ratio"]),
        ("delay", ["delay/div_l", "delay/mix"]),
        ("reverb", ["reverb/decay", "reverb/mix"]),
        ("saturation", ["sat/drive", "sat/mix"]),
    ] {
        let face = &library.pro(effect).expect("factory package").face;
        let mut view = in_the_strip(
            vec![ChainAction::AddBlock {
                layer: "Board".into(),
                block: signal::Block::signal("6", effect),
                at: Some(0),
            }],
            "6",
        );
        if let Some(out) = std::env::var_os("STRIP_SHOTS") {
            let (width, height, rgba) = view.pixels();
            headless_window::write_png(
                &std::path::Path::new(&out).join(format!("strip-{effect}.png")),
                &headless_window::Picture { width, height, rgba },
            )
            .unwrap();
        }
        let (_, y, _, h) = view.find("data-effect-view", effect).expect("picture");
        assert!(h > 0.);
        for address in controls {
            let (x, top, width, height) = view.find("data-phone-knob", address).unwrap_or_else(|| panic!("missing {address}"));
            assert!(
                width >= 44. && height >= 44. && top >= y + h - 1.,
                "{address} {width}x{height} at {top}, picture {y}+{h}"
            );
            let at = (x + width / 2., top + height / 2.);
            let read = |view: &mut Mounted| {
                sent(view)
                    .into_iter()
                    .rev()
                    .find_map(|action| match action {
                        ChainAction::EditBlock { block, changes, .. } if block == "6" => Some(changes),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{address} sent no edit"))
            };
            let dy = if address == "sat/mix" { 65.0 } else { -65.0 };
            view.drag(at, (at.0, at.1 + dy));
            let turned = read(&mut view);
            view.click(at).click(at);
            let reset = read(&mut view);
            assert_ne!(turned, reset, "{address}");
            assert_eq!(reset, face.reset(address).unwrap(), "{address}");
        }
    }
}

/// The insert rack by the mouse: its lamp bypasses, a row dragged below the
/// next changes places with it, and + offers our effects.
#[test]
fn the_insert_rack_bypasses_reorders_and_adds() {
    let mut view = Mounted::sized(View::Mixer, view_fixtures::named("guitar").unwrap(), SIZE);
    view.tick(16.0);
    press_insert(&mut view, "1", 0.05);
    assert!(matches!(sent(&mut view).last(), Some(ChainAction::BypassBlock { block, bypass: true, .. }) if block == "1"));

    let from = view.middle("data-fx-slot", "1").expect("the first insert");
    let (_, y, _, height) = view.find("data-fx-slot", "2").expect("the second");
    view.drag(from, (from.0, y + height * 0.8));
    assert!(matches!(sent(&mut view).last(), Some(ChainAction::MoveBlock { block, .. }) if block == "1"));

    let before: usize = lanes(&view).iter().map(|(_, blocks)| blocks.len()).sum();
    press(&mut view, "data-fx-add", &format!("{GUITAR:?}"));
    press(&mut view, "data-menu-item", "EQ");
    let after: usize = lanes(&view).iter().map(|(_, blocks)| blocks.len()).sum();
    assert_eq!(after, before + 1, "the EQ on the chain");
}
