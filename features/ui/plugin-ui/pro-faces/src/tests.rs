use super::*;
use crate::eclipse::{Screen, Theme};
use crate::eclipse_menu::{Above, Row};
use effect_face::host::Ask;
use frame::document::proto::{Node, NodeKind};
use frame::surface::proto::Source;

#[test]
fn the_compressor_pro_draws_every_parameter_once() {
    let pro = comp();
    let schema = effect_schemas::comp();
    let drawn: Vec<&str> = pro.controls.iter().filter(|c| !c.local).map(ProControl::id).collect();
    let missing: Vec<&str> = schema.ids().filter(|id| !drawn.contains(id)).collect();
    assert!(missing.is_empty(), "not drawn: {missing:?}");
    assert_eq!(drawn.len(), schema.parameters.len());
}

#[test]
fn the_compressor_pros_manifest_checks() {
    let pro = comp();
    let face = effect_face::load(&manifest(&pro), &effect_schemas::comp(), "pro").unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(face.kind(), effect_face::PackageKind::Pro);
    assert!(face.control("comp/threshold").is_some());
}

/// Written twice, a face is the same to the byte: what a package's change
/// shows is what changed in it.
#[test]
fn a_face_is_written_the_same_twice() {
    let folder = std::env::temp_dir().join(format!("pro-faces-twice-{}", std::process::id()));
    let [first, second] = ["first", "second"].map(|name| {
        let at = folder.join(name);
        super::write(&super::comp(), &at).expect("written");
        ["face.frame", "tablet.frame", "strip.frame", "face.styx"].map(|file| std::fs::read(at.join(file)).expect("its file"))
    });
    std::fs::remove_dir_all(&folder).expect("cleared away");
    assert!(first == second, "the compressor's");
}

#[test]
fn every_pro_draws_every_parameter_and_checks() {
    for pro in all() {
        let schema = effect_schemas::all()
            .into_iter()
            .find(|s| s.effect == pro.effect)
            .expect("a schema");
        let drawn: Vec<&str> = pro.controls.iter().filter(|c| !c.local).map(ProControl::id).collect();
        let missing: Vec<&str> = schema
            .ids()
            .filter(|id| !drawn.contains(id) && !unheard(pro.effect).contains(id))
            .collect();
        assert!(missing.is_empty(), "{}: not drawn: {missing:?}", pro.effect);
        effect_face::load(&manifest(&pro), &schema, pro.effect).unwrap_or_else(|why| panic!("{why}"));
    }
}

/// How often `pro`'s window has the text `words`.
fn says(pro: &Pro, words: &str) -> usize {
    let is = |n: &&Node| matches!(&n.kind, NodeKind::Text(text) if text.characters == words);
    pro.scene.nodes.values().filter(is).count()
}

#[test]
fn a_window_is_headed_by_its_effects_name() {
    for pro in all() {
        assert!(says(&pro, pro.name) > 0, "{}'s window doesn't say {:?}", pro.effect, pro.name);
    }
}

#[test]
fn the_unisons_voices_and_their_level_are_two_knobs() {
    let pro = unison();
    assert_eq!(["Voices", "Voice level"].map(|name| says(&pro, name)), [1, 1]);
}

#[test]
fn the_eq_pro_draws_every_parameter_once() {
    let pro = eq();
    let schema = effect_schemas::eq();
    let drawn: Vec<&str> = pro.controls.iter().filter(|c| !c.local).map(ProControl::id).collect();
    let missing: Vec<&str> = schema.ids().filter(|id| !drawn.contains(id)).collect();
    assert!(missing.is_empty(), "not drawn: {missing:?}");
    assert_eq!(drawn.len(), schema.parameters.len());
}

#[test]
fn the_eq_pros_manifest_checks() {
    let pro = eq();
    let face = effect_face::load(&manifest(&pro), &effect_schemas::eq(), "pro").unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(face.kind(), effect_face::PackageKind::Pro);
    // The graph's band 3 writes the contract's band 3, its Q through the √2.
    let q = face.control("eq/b3_q").expect("band 3's Q on the graph");
    assert_eq!(q.writes[0].0, "q_3");
    assert!((q.writes[0].1.to_engine(1.0) - ::eq::Q_SCALE).abs() < 1e-9);
    assert!(face.control("eq/b24_threshold").is_some());
    // The graph's switch on is the band not bypassed.
    let on = face.control("eq/b3_on").expect("band 3's switch on the graph");
    assert_eq!(on.writes[0].0, "bypass_3");
    assert_eq!((on.writes[0].1.to_engine(1.0), on.writes[0].1.to_engine(0.0)), (0.0, 1.0));
}

#[test]
fn the_eq_graphs_shapes_are_the_contracts_first() {
    let pro = eq();
    let shape = pro.controls.iter().find(|c| c.address == "eq/b1_shape").expect("band 1's shape");
    let (shown, _) = shape.shown.as_ref().expect("in the graph's units");
    let Unit::Choice(names) = &shown.unit else { panic!("a choice") };
    assert_eq!(names.as_slice(), &::eq::SHAPES[..names.len()]);
}

#[test]
fn every_hardware_face_maps_onto_its_engine() {
    let faces = plugin_faces::all();
    let mut written_somewhere: Vec<(usize, &str)> = Vec::new();
    for hardware in hardware::HARDWARE {
        let face = faces
            .iter()
            .find(|f| f.file == hardware.file)
            .unwrap_or_else(|| panic!("no face {}", hardware.file));
        let schema = effect_schemas::all()
            .into_iter()
            .find(|s| s.effect == hardware.effect)
            .expect("a schema");
        let text = hardware::manifest(hardware, face).unwrap_or_else(|why| panic!("{why}"));
        let checked = effect_face::load(&text, &schema, hardware.name).unwrap_or_else(|why| panic!("{why}"));
        // The same face, as each other effect it serves has it.
        let serving = effect_face::read(&text).unwrap_or_else(|why| panic!("{why}")).serving();
        assert_eq!(serving.len(), 1 + hardware.also.len(), "{}", hardware.name);
        for other in &serving[1..] {
            let schema = effect_schemas::all()
                .into_iter()
                .find(|s| s.effect == other.effect)
                .expect("a schema");
            effect_face::check(other, &schema).unwrap_or_else(|why| panic!("{} as {}: {why:?}", hardware.name, other.effect));
        }
        let shown = hardware::shown(face);
        // Every row whose control the document shows writes its parameter.
        for (leaf, param, _) in hardware.rows {
            let address = face
                .params
                .iter()
                .map(|p| p.addr.0.as_str())
                .find(|a| a.ends_with(&format!("/{leaf}")));
            let written = checked
                .controls()
                .iter()
                .any(|c| c.address.ends_with(&format!("/{leaf}")) && c.writes.iter().any(|(p, _)| p == param));
            if address.is_some_and(|a| shown.is_shown(a)) {
                assert!(written, "{}: {leaf} writes {param}", hardware.name);
                written_somewhere.push((hardware.rows.as_ptr() as usize, leaf));
            }
        }
        // A face writes the engine, unless the engine has nothing it draws
        // (the cabinet's mics: its one control, the level, is the Pro's).
        assert!(
            hardware.rows.is_empty() || checked.controls().iter().any(|c| !c.writes.is_empty()),
            "{}: writes nothing",
            hardware.name
        );
    }
    // No row is dead: some face that uses its table shows its control.
    for hardware in hardware::HARDWARE {
        for (leaf, _, _) in hardware.rows {
            let key = (hardware.rows.as_ptr() as usize, *leaf);
            assert!(written_somewhere.contains(&key), "{}: no face shows {leaf}", hardware.name);
        }
    }
}

/// A modulation face's Color, Feedback, Width and Position write the
/// selected circuit's knob in that role.
#[test]
fn the_modulation_faces_write_the_knob_in_each_role() {
    use ::modulation::profiles::{Character, PROFILES};
    for hardware in hardware::HARDWARE.iter().filter(|h| h.effect == "modulation") {
        let profile = PROFILES.iter().find(|p| p.id == hardware.algorithm).expect("a circuit");
        for (leaf, param, _) in hardware.rows {
            let Some(slot) = ["knoba", "knobb", "knobc", "knobd"].iter().position(|k| k == param) else {
                continue;
            };
            let role = match *leaf {
                "color" => Character::Colour,
                "feedback" => Character::Feedback,
                "width" => Character::Width,
                "position" => Character::Position,
                other => panic!("{other} has no role"),
            };
            assert_eq!(profile.voicing.knobs[slot].role, role, "{}: {leaf} is {param}", hardware.name);
        }
    }
}

#[test]
fn a_faces_level_in_db_is_the_mix_and_a_rate_in_hz_the_contracts_knob() {
    let faces = plugin_faces::all();
    let tape = hardware::HARDWARE.iter().find(|h| h.name == "tape").expect("the tape echo");
    let face = faces.iter().find(|f| f.file == tape.file).expect("its face");
    let checked = effect_face::load(&hardware::manifest(tape, face).unwrap(), &effect_schemas::delay(), "tape").unwrap();
    let level = checked.control("dly/level").expect("its level");
    assert!((level.writes[0].1.to_engine(0.0) - 1.0).abs() < 1e-9, "0 dB is all wet");
    assert!((level.writes[0].1.to_engine(-6.0) - 0.501).abs() < 1e-3);
    assert!((level.writes[0].1.to_engine(12.0) - 1.0).abs() < 1e-9, "past all wet is all wet");
    let chorus = hardware::HARDWARE.iter().find(|h| h.name == "chorus").expect("the chorus");
    let face = faces.iter().find(|f| f.file == chorus.file).expect("its face");
    let checked = effect_face::load(&hardware::manifest(chorus, face).unwrap(), &effect_schemas::modulation(), "chorus").unwrap();
    let rate = checked.control("mod/rate").expect("its rate");
    let at = |hz: f64| (hz / 0.05_f64).ln() / 400_f64.ln();
    for hz in [0.05, 0.6, 2.0, 7.5] {
        assert!((rate.writes[0].1.to_engine(hz) - at(hz)).abs() < 0.01, "{hz} Hz");
    }
}

/// The transposer's key is the shift in semitones, as its document holds
/// it (−12…12): E Concert is none, B a fifth up.
#[test]
fn the_transposers_keys_are_the_shift() {
    let faces = plugin_faces::all();
    let transpose = hardware::HARDWARE.iter().find(|h| h.name == "transpose").expect("the transposer");
    let face = faces.iter().find(|f| f.file == transpose.file).expect("its face");
    let checked = effect_face::load(&hardware::manifest(transpose, face).unwrap(), &effect_schemas::pitch(), "transpose").unwrap();
    let key = checked.control("transpose/semitones").expect("its key");
    assert_eq!(key.range, (-12.0, 12.0));
    assert!((key.writes[0].1.to_engine(0.0)).abs() < 1e-9);
    assert!((key.writes[0].1.to_engine(7.0) - 7.0).abs() < 1e-9);
    assert_eq!(checked.selects(), Some(("algo", 3.0)), "on the Spectral engine");
}

/// An amp face names no algorithm: the amp is the capture, a file.
#[test]
fn an_amp_face_names_no_algorithm() {
    let faces = plugin_faces::all();
    for hardware in hardware::HARDWARE.iter().filter(|h| matches!(h.effect, "amp-sim" | "nam" | "cab")) {
        let face = faces.iter().find(|f| f.file == hardware.file).expect("its face");
        let text = hardware::manifest(hardware, face).unwrap();
        assert!(!text.contains("\nalgorithm "), "{}", hardware.name);
    }
}

#[test]
fn a_packaged_face_carries_its_own_title() {
    let faces = plugin_faces::all();
    let dir = std::env::temp_dir().join(format!("pro-faces-titled-{}", std::process::id()));
    let trio = hardware::HARDWARE.iter().find(|h| h.file.contains("trio")).expect("the trio amp");
    hardware::write(trio, &faces, &dir).unwrap();
    let text = std::fs::read_to_string(dir.join("face.frame")).unwrap();
    let source = faces.iter().find(|f| f.file == trio.file).unwrap();
    let source_root = source
        .scene
        .pages()
        .first()
        .and_then(|p| source.scene.node(*p))
        .and_then(|p| p.children.first())
        .and_then(|r| source.scene.node(*r))
        .map(|n| n.name.clone())
        .unwrap();
    assert!(
        !text.contains(&format!("\"{source_root}\"")) || source_root == trio.title,
        "the source face's name stays out"
    );
    assert!(text.contains(&format!("name=\"{}\"", trio.title)));
}

#[test]
fn the_kits_notes_and_tempo_are_the_faces() {
    assert_eq!(kit::NOTES, effect_face::NOTES);
    assert_eq!(kit::TEMPO, effect_face::TEMPO);
}

#[test]
fn the_delay_and_reverb_pictures_follow_the_hosts_tempo() {
    let schemas = effect_schemas::all();
    let face = |pro: &Pro| {
        let schema = schemas.iter().find(|s| s.effect == pro.effect).expect("a schema");
        effect_face::load(&manifest(pro), schema, pro.effect).unwrap_or_else(|why| panic!("{why}"))
    };
    let at = |face: &effect_face::Face, held: &effect_face::Held, address: &str| {
        face.values(held)
            .into_iter()
            .find(|(a, _)| a == address)
            .unwrap_or_else(|| panic!("no {address}"))
            .1
    };
    let held = |pairs: &[(&str, f64)]| pairs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect::<effect_face::Held>();

    let echo = face(&delay());
    // Synced on an eighth (as a new one opens) at 100 bpm: 300 ms, not the free time.
    let synced = held(&[(::delay::id::TIME_LEFT, 500.0), (effect_face::TEMPO, 100.0)]);
    assert_eq!(at(&echo, &synced, "delay/bpm_picture"), 100.0);
    assert!((at(&echo, &synced, "delay/ms_left") - 300.0).abs() < 1e-9);
    assert_eq!(
        at(
            &echo,
            &held(&[(::delay::id::TIME_SYNC, 0.0), (::delay::id::TIME_LEFT, 500.0)]),
            "delay/ms_left"
        ),
        500.0
    );

    let space = face(&reverb());
    let synced = held(&[
        (::reverb::id::PREDELAY_SYNC, 1.0),
        (::reverb::id::PREDELAY_NOTE, 9.0),
        (effect_face::TEMPO, 160.0),
    ]);
    assert!((at(&space, &synced, "reverb/ms_wait") - 187.5).abs() < 1e-9, "an eighth at 160");
}

/// The effects in the new look are drawn for the desk, an iPad and a mixer
/// strip: the same controls, so what is a parameter at the desk is one there.
#[test]
fn a_drawing_for_each_place_checks_as_its_own_face() {
    for pro in all().into_iter().filter(|pro| !pro.sizes.is_empty()) {
        let schema = effect_schemas::all()
            .into_iter()
            .find(|s| s.effect == pro.effect)
            .expect("a schema");
        let face = effect_face::load(&manifest(&pro), &schema, pro.effect).unwrap_or_else(|why| panic!("{why}"));
        let places: Vec<_> = face.manifest().sizes.iter().map(|s| (s.place, s.size.clone())).collect();
        let mut expected = vec![
            (effect_face::Place::Tablet, vec![1180.0, 820.0]),
            (effect_face::Place::Strip, vec![94.0, 96.0]),
        ];
        expected.extend(pro.phone.iter().map(|_| (effect_face::Place::Phone, vec![402.0, 240.0])));
        assert_eq!(places, expected);
        for drawn in pro.others() {
            let root = drawn.scene.node(drawn.scene.root).expect("a root");
            assert!(!root.children.is_empty(), "{}: nothing drawn for {}", pro.effect, drawn.place);
        }
    }
}

/// A phone has all of an effect: what the desk's window turns is on one of
/// its pages. What says which bands there are is the row of them.
#[test]
fn every_control_is_on_a_phone() {
    for pro in all() {
        let Some((_, phone)) = &pro.phone else { continue };
        let mut there: std::collections::BTreeSet<String> = (phone.pages.iter())
            .flat_map(|page| {
                (page.cells.iter()).flat_map(|cell| phone.numbers(page).map(|numbers| effect_face::phone::of_two(&cell.at, numbers)))
            })
            .collect();
        for bands in &phone.bands {
            let own = [&bands.used, &bands.count, &bands.picked];
            let each = |at: &String| (1..=bands.most).map(|n| effect_face::phone::of_band(at, n)).collect::<Vec<_>>();
            there.extend(own.into_iter().flatten().flat_map(each));
        }
        let turned = pro.controls.iter().filter(|control| !control.local);
        let missing: Vec<&str> = turned
            .map(|control| control.address.as_str())
            .filter(|at| !there.contains(*at))
            .collect();
        assert!(missing.is_empty(), "{}: on no page of a phone: {missing:?}", pro.effect);
    }
}

#[test]
fn a_phones_pages_have_short_names_and_four_across() {
    for pro in all() {
        let Some((_, phone)) = &pro.phone else { continue };
        for page in &phone.pages {
            assert!(
                page.name.chars().count() <= 11,
                "{}: \"{}\" is too long for a tab",
                pro.effect,
                page.name
            );
            for cell in &page.cells {
                let long = cell.name.chars().count();
                assert!(
                    (1..=13).contains(&long),
                    "{}: \"{}\" doesn't fit under a knob",
                    pro.effect,
                    cell.name
                );
            }
        }
    }
}

/// Frame moves an open menu until it is inside its panel; one that is taller
/// would lose its last rows without a word.
#[test]
#[should_panic(expected = "use fewer rows")]
fn a_menu_longer_than_its_panel_is_refused() {
    let on = Screen::DESK;
    let _ = plugin_faces::face::canvas("menu", |b, root| {
        let above = Above {
            root: b.add(root, frame::surface::kit::draw::frame("floating", 0.0, 0.0, on.w, on.h)),
            on,
        };
        let rows = (0..24).map(|i| Row::option(&i.to_string(), "eq/one", f64::from(i))).collect();
        Theme::BLUE.menu(b, above, "too long", 140.0, rows, None);
    });
}

/// A look with the window's header in it hides the window's own bar, and
/// with it where a key comes from, the routing and the pin.
#[test]
fn a_look_that_hides_the_windows_bar_has_the_way_back_to_it() {
    for pro in all() {
        // (A phone's page has its own header.)
        let others = pro.sizes.iter().filter(|drawn| drawn.place != "strip");
        for (place, scene) in std::iter::once(("desk", &pro.scene)).chain(others.map(|drawn| (drawn.place, &drawn.scene))) {
            let asks: Vec<Ask> = (scene.walk(scene.root).into_iter())
                .filter_map(|id| match &scene.node(id)?.control.as_ref()?.binding.as_ref()?.source {
                    Source::Action { id } => Ask::at(&id.0),
                    _ => None,
                })
                .collect();
            if asks.contains(&Ask::PresetBefore) {
                for address in ["host/effect_before", "host/effect_after"] {
                    assert!(
                        asks.iter().any(|ask| ask.address() == address),
                        "{} ({place}) lacks {address}",
                        pro.effect
                    );
                }
            }
            assert!(
                asks.is_empty() || asks.contains(&Ask::More),
                "{} ({place}): `LOOK.rest` or `window_bar` is missing",
                pro.effect
            );
        }
    }
}
