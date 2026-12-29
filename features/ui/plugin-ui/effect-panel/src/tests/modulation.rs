//! The modulation's window, as each circuit has it: what stands on its
//! picture is the engine's own, and what can be taken does what it says.

use super::*;
use crate::modulation::{Ring, Set};
use ::modulation::profiles::{Chain, Circuit, Profile, circuit_index, circuits, picking, profile_by_id, profile_index};
use frame::document::proto::NodeId;
use frame::surface::proto::ControlKind;
use modulation_dsp::picture::{LINES, Picture};
use modulation_dsp::profiles::{Clock, Controls, rate_knob_from};
use modulation_dsp::wah::filter::WahFilter;

/// `profile` as picking it leaves it, with `set` on it.
fn held(profile: &Profile, set: &[(&str, f64)]) -> Held {
    let voicing = profile.voicing;
    let (of_the_list, added) = picking(circuit_index(profile.id).expect("a circuit"));
    let mut held: Held = [
        ("profile", of_the_list.unwrap_or_default()),
        ("circuit_added", added),
        ("rate", f64::from(rate_knob_from(voicing.rate_hz))),
        ("depth", f64::from(voicing.depth)),
        ("mix", f64::from(voicing.mix)),
    ]
    .map(|(id, value)| (id.to_string(), value))
    .into_iter()
    .collect();
    held.extend(set.iter().map(|(id, value)| ((*id).to_string(), *value)));
    held
}

fn controls(held: &Held) -> Controls {
    let of = |id: &str| held.get(id).copied().unwrap_or(0.5) as f32;
    Controls {
        rate: of("rate"),
        depth: of("depth"),
        mix: of("mix"),
        knobs: ["knoba", "knobb", "knobc", "knobd"].map(of),
        clock: if held.get("rate_sync").is_some_and(|sync| *sync > 0.5) {
            Clock::to_note(held.get("rate_div").copied().unwrap_or_else(|| {
                let note = ::modulation::parameters().into_iter().find(|p| p.id == "rate_div".into());
                note.expect("a note").default
            }))
        } else {
            Clock::Free
        },
    }
}

/// The window with `profile` playing, `cycles` into its movement.
fn playing(library: &Library, profile: &Profile, set: &[(&str, f64)], cycles: f64) -> PanelSurface {
    playing_on(library.pro("modulation").expect("a Pro"), profile, set, cycles)
}

fn playing_on(package: &Arc<face_library::Package>, profile: &Profile, set: &[(&str, f64)], cycles: f64) -> PanelSurface {
    let mut pro = PanelSurface::new(Arc::clone(package));
    let held = held(profile, set);
    pro.show(&held);
    let picture = Picture::of(profile, &controls(&held), 120.0);
    let [(x, a), (x2, a2)] = picture.window.lights(cycles);
    let mut now = [0.0; LINES];
    let mut loud = [0.0; LINES];
    for (line, side) in picture.lines().iter().enumerate() {
        if side.is_some() {
            now[line] = picture.scale.height(picture.value(line, cycles, 0.0).unwrap_or_default());
            loud[line] = 1.0;
        }
    }
    for (voice, line, _) in picture.placed() {
        loud[line] = voice.gain();
    }
    let light = if picture.moves() { [x, a, x2, a2] } else { [0.0; 4] };
    let position = if profile.voicing.circuit.chain() == Chain::Wah {
        picture.wah_position(cycles)
    } else {
        0.0
    };
    let filter = |at: f64| picture.scale.height(WahFilter::frequency(at));
    let mut heard = Vec::new();
    if matches!(
        profile.voicing.circuit,
        Circuit::Wah {
            source: ::modulation::WahSource::Envelope,
            ..
        }
    ) {
        heard = (0..240).map(|n| filter(0.25 + 0.6 * (-(f64::from(n % 60) / 18.0)).exp())).collect();
        now[0] = heard[239];
    }
    for (name, values) in [
        ("motion_light", &light[..]),
        ("motion_now", &now),
        ("motion_place", &picture.stands()),
        ("motion_loud", &loud),
        ("motion_moment", &[cycles.fract(), 0.0, position]),
        ("motion_slow", &[0.0]),
        ("motion_heard", &heard),
    ] {
        pro.feed(name, values, 0.0);
    }
    pro
}

fn circuit(id: &str) -> &'static Profile {
    profile_by_id(id).expect("a circuit")
}

/// What `changes` leave of `held`.
fn after(mut held: Held, changes: &[Change]) -> Held {
    for change in changes {
        change.apply(&mut held, &mut None);
    }
    held
}

/// Where the middle of the control named `name` is, if it's shown.
fn named(pro: &PanelSurface, name: &str) -> Option<(f64, f64)> {
    let runtime = pro.runtime();
    let surface = runtime.surface();
    let controls = surface.controls.iter().filter(|(_, c)| !matches!(c.kind, ControlKind::Readout));
    let at = (controls.map(|(node, _)| *node))
        .filter(|node| surface.scene.node(*node).is_some_and(|n| n.name == name) && runtime.is_shown(*node))
        .find_map(|node| runtime.hit_box(node))?;
    Some((at.x + at.width / 2.0, at.y + at.height / 2.0))
}

/// The control named `name`, if it's shown.
fn shown(pro: &PanelSurface, name: &str) -> Option<NodeId> {
    let runtime = pro.runtime();
    let surface = runtime.surface();
    let named = |node: &NodeId| surface.scene.node(*node).is_some_and(|n| n.name == name);
    surface.controls.keys().copied().find(|node| named(node) && runtime.is_shown(*node))
}

/// Where the middle of the control named `name` is drawn, if it's shown: what
/// moves it (a motion, its own value) counts, which [`named`] doesn't know.
fn seen(pro: &PanelSurface, name: &str, t: f64) -> Option<(f64, f64)> {
    let node = shown(pro, name)?;
    let scene = pro.scene(t);
    let above = std::iter::successors(Some(node), |id| scene.node(*id)?.parent);
    Some(middle(above.filter_map(|id| scene.node(id))))
}

/// The middle of the first of `nodes`, in what the last of them is in.
fn middle<'a>(nodes: impl Iterator<Item = &'a frame::document::proto::Node>) -> (f64, f64) {
    let mut nodes = nodes.peekable();
    let size = nodes.peek().map(|n| n.size).unwrap_or_default();
    nodes.fold((size.width / 2.0, size.height / 2.0), |at, on| {
        let to = on.transform;
        (to.a * at.0 + to.b * at.1 + to.tx, to.c * at.0 + to.d * at.1 + to.ty)
    })
}

/// Where the ring named `name` is drawn on its plot: how far across and how
/// high, 0 to 1.
fn on_plot(pro: &PanelSurface, name: &str) -> Option<(f64, f64)> {
    let node = shown(pro, name)?;
    let scene = pro.scene(0.0);
    let above = || std::iter::successors(Some(node), |id| scene.node(*id)?.parent).filter_map(|id| scene.node(id));
    let plot = above().find(|n| n.name == "plot")?.size;
    let at = middle(above().take_while(|n| n.name != "plot"));
    Some((at.0 / plot.width, 1.0 - at.1 / plot.height))
}

/// Where the middle of row `name` of the open menu is.
pub(super) fn row(pro: &PanelSurface, name: &str) -> Option<(f64, f64)> {
    let runtime = pro.runtime();
    let menu = *runtime.open_menus().first()?;
    let surface = runtime.surface();
    let ControlKind::Menu { items, .. } = &surface.controls.get(&menu)?.kind else {
        return None;
    };
    let (x, y) = runtime.floating_origin(menu)?;
    let row = (items.iter().filter_map(|item| surface.scene.node(NodeId(item.row)))).find(|row| row.name == name)?;
    let (w, h) = (row.size.width, row.size.height);
    Some((x + row.transform.tx + w / 2.0, y + row.transform.ty + h / 2.0))
}

fn shot_at(pro: &mut PanelSurface, name: &str, t: f64) {
    let Some(folder) = std::env::var_os("PANEL_SHOTS") else { return };
    std::fs::write(Path::new(&folder).join(name), pro.png(2.0, t).expect("a png")).expect("a shot");
}

/// The pictures of a few circuits (`PANEL_SHOTS`), in the places a hand
/// brings them to.
#[test]
fn the_window_in_each_of_its_states() {
    let library = library();
    for profile in circuits() {
        let mut pro = playing(&library, profile, &[], 0.6);
        shot(&mut pro, &format!("mod-{}.png", profile.id));
    }
    let tri = circuit("tri");
    let mut pro = playing(&library, tri, &[("rate_sync", 1.0)], 0.6);
    shot(&mut pro, "state-synced.png");
    let at = named(&pro, "Stereo").expect("the pane's switch");
    assert!(pro.click(at, 0.0).is_empty(), "the pane is the window's own");
    shot(&mut pro, "state-alone.png");
    let mut pro = playing(&library, tri, &[], 0.6);
    let at = named(&pro, "Circuit").expect("the circuit's button");
    assert!(pro.click(at, 0.0).is_empty(), "so is the list");
    shot(&mut pro, "state-circuits.png");
    let mut pro = playing(&library, circuit("trem_opto"), &[], 0.6);
    let at = named(&pro, "Drive").expect("the drive");
    assert!(pro.click(at, 0.0).is_empty());
    // It takes a moment to come up.
    pro.png(1.0, 100.0).expect("a png");
    shot_at(&mut pro, "state-drive.png", 1000.0);
    let mut pro = playing(&library, tri, &[(effect_face::BYPASS, 0.0)], 0.6);
    shot(&mut pro, "state-off.png");
}

/// What stands still is laid out anew when a feed it reads comes, so it reads
/// none that comes with every frame.
#[test]
fn what_stands_still_reads_nothing_that_moves() {
    let library = library();
    let package = library.pro("modulation").expect("a Pro");
    for drawn in std::iter::once(package).chain(package.sizes.iter().map(|(_, drawn)| drawn)) {
        let pro = PanelSurface::new(Arc::clone(drawn));
        let runtime = pro.runtime();
        let mut read = Vec::new();
        for control in runtime.surface().controls.values() {
            if matches!(&control.kind, ControlKind::Curve { provider, .. } if provider == "modulation.motion") {
                read.extend(
                    control
                        .curve_inputs()
                        .filter_map(|input| input.source.feed())
                        .map(|id| id.0.clone()),
                );
            }
        }
        assert!(read.iter().all(|feed| feed == "modulation/slow"), "{read:?}");
    }
}

/// The iPad's drawing and a mixer strip's, playing (`PANEL_SHOTS`).
#[test]
fn the_other_places_draw_too() {
    let library = library();
    let package = library.pro("modulation").expect("a Pro");
    assert_eq!(package.sizes.len(), 2);
    for (place, drawn) in &package.sizes {
        for id in ["juno", "flanger_bbd", "phaser", "trem_harmonic", "wah_auto"] {
            let mut pro = playing_on(drawn, circuit(id), &[], 0.6);
            shot(&mut pro, &format!("{place:?}-{id}.png").to_lowercase());
        }
    }
}

/// What the ring on `profile`'s movement is called.
fn ring(profile: &Profile) -> &'static str {
    if profile.id == "wah_pattern" {
        "Pattern and rate"
    } else {
        "Depth and rate"
    }
}

/// In every circuit, a ring taken where it's drawn moves its line there, and
/// right is slower. (Up is not always deeper: a slower movement swings wider
/// by itself.)
#[test]
fn a_ring_stays_under_the_hand() {
    let library = library();
    let mut taken = 0;
    for profile in circuits() {
        for (sync, slow) in [(0.0, 0.0), (0.0, 0.4), (1.0, 0.0)] {
            let set = [("rate_sync", sync), ("rate_div", 10.0), ("depth", 0.45), ("knobc", 0.45)];
            let held = held(profile, &set);
            if !Picture::of(profile, &controls(&held), effect_face::DEFAULT_TEMPO).moves() {
                continue;
            }
            let mut pro = playing(&library, profile, &set, 0.6);
            pro.feed("motion_moment", &[0.6, slow, 0.0], 0.0);
            pro.feed("motion_slow", &[slow], 0.0);
            let (id, name) = (profile.id, ring(profile));
            let from = seen(&pro, name, 0.0).unwrap_or_else(|| panic!("{id} has a ring"));
            let tremolo = matches!(profile.voicing.circuit, Circuit::Tremolo { .. });
            let to = (from.0 + 25.0, from.1 + if tremolo { 6.0 } else { -6.0 });
            let changes = pro.drag(from, to, 100.0);
            let now = after(held.clone(), &changes);
            let deeper = if id == "wah_pattern" { "knobc" } else { "depth" };
            let slower = if sync == 0.0 { "rate" } else { "rate_div" };
            assert!(now[slower] < held[slower], "{id}, right is slower: {changes:?}");
            pro.show(&now);
            let there = seen(&pro, name, 200.0).expect("the ring");
            // A line that is as high as it goes stands short of a hand that
            // goes on: the engine holds a fast movement's pitch in, and a wah's
            // filter has its top.
            let schema = library.pro("modulation").expect("a Pro").face.schema();
            let deepest = after(
                now.clone(),
                &[Change::Parameter {
                    id: deeper.into(),
                    value: 1.0,
                }],
            );
            let height = |held: &Held| Ring::Crest.height(Set { schema, held, slow });
            let short = (height(&deepest) - height(&now)).abs() < 1.0e-4;
            assert!(!short || sync == 1.0 || id == "wah_pattern", "{id} has room: {changes:?}");
            assert!(
                short || (there.1 - to.1).abs() < 0.5,
                "{id}, sync {sync}: let go at {to:?}, stands at {there:?}: {changes:?}"
            );
            // Each note has a time scale of its own, and its crest elsewhere.
            assert!(
                sync == 1.0 || (there.0 - to.0).abs() < 6.0,
                "{id}: let go at {to:?}, stands at {there:?}"
            );
            taken += 1;
        }
    }
    assert!(taken >= 63, "{taken}");
}

/// A rhythmic wah's line is flat where its filter is at its top: a hand that
/// goes sideways there changes the rate, and its pattern stays.
#[test]
fn a_ring_at_the_top_keeps_the_knob() {
    let library = library();
    let profile = circuit("wah_pattern");
    let mut pro = playing(&library, profile, &[], 0.0);
    let (x, y) = seen(&pro, ring(profile), 0.0).expect("a ring");
    let start = held(profile, &[("knobc", 0.5)]);
    let now = after(start.clone(), &pro.drag((x, y), (x + 25.0, y - 3.0), 100.0));
    assert!(now["rate"] < start["rate"], "{now:?}");
    assert!((now["knobc"] - start["knobc"]).abs() < 1.0e-6, "{now:?}");
}

/// A double-click on a ring puts back what it moves.
#[test]
fn a_ring_pressed_twice_starts_again() {
    let library = library();
    for profile in ["juno", "trem_opto"].map(circuit) {
        let set = [("depth", 0.8), ("rate", 0.7)];
        let mut pro = playing(&library, profile, &set, 0.0);
        let (x, y) = seen(&pro, ring(profile), 0.0).expect("a ring");
        let button = frame::embed::Button::Left;
        let changes = pro.pointer(frame::embed::Pointer::DoubleClick { x, y, button }, 100.0);
        let now = after(held(profile, &set), &changes);
        assert_eq!((now["depth"], now["rate"]), (0.5, 0.5), "{}", profile.id);
    }
}

/// The ring over a wah's place is on the frequency it rests at, and moves it.
#[test]
fn a_wahs_ring_is_its_place() {
    let library = library();
    for profile in ["wah_auto", "wah_pedal", "wah_pattern"].map(circuit) {
        let mut pro = playing(&library, profile, &[], 0.0);
        let from = seen(&pro, "Rests at", 0.0).expect("a ring");
        let to = (from.0, from.1 - 30.0);
        let now = after(held(profile, &[]), &pro.drag(from, to, 100.0));
        assert!(now.get("knoba").is_some_and(|place| *place > 0.52), "{now:?}");
        pro.show(&now);
        let there = seen(&pro, "Rests at", 200.0).expect("a ring");
        assert!((there.1 - to.1).abs() < 0.5, "{}: {to:?} {there:?}", profile.id);
    }
}

/// A ring's height is its line's, in every circuit, however deep it is and
/// wherever its slow movement is.
#[test]
fn the_rings_are_on_their_lines() {
    let library = library();
    let schema = library.pro("modulation").expect("a Pro").face.schema();
    for profile in circuits() {
        for (travel, slow) in [(0.0, 0.0), (0.3, 0.4), (1.0, 0.7)] {
            let held = held(profile, &[("depth", travel), ("knobc", travel), ("knoba", travel)]);
            let picture = Picture::of(profile, &controls(&held), effect_face::DEFAULT_TEMPO);
            let set = Set { schema, held: &held, slow };
            let mut lines = Vec::new();
            if picture.moves() {
                let crest = picture.value(0, picture.window.cycles_at(picture.window.crest), slow);
                lines.push((Ring::Crest, crest.expect("a line")));
            }
            if matches!(profile.voicing.circuit, Circuit::Wah { .. }) {
                lines.push((Ring::Rest, WahFilter::frequency(picture.settings.position)));
            }
            for (ring, line) in lines {
                let (line, stands) = (picture.scale.height(line), ring.height(set));
                assert!((line - stands).abs() < 1.0e-6, "{} at {travel}: {stands} beside {line}", profile.id);
            }
        }
    }
}

/// Sync takes the note nearest to how fast it goes, and off again it goes as
/// fast as that note did.
#[test]
fn sync_keeps_how_fast_it_goes() {
    let library = library();
    let tri = circuit("tri");
    let knob = |hz: f32| f64::from(rate_knob_from(hz));
    // A quarter at 160 is 2.67 Hz, a dotted eighth 3.56.
    let set = [(effect_face::TEMPO, 160.0), ("rate", knob(3.4)), ("rate_div", 0.0)];
    let start = held(tri, &set);
    let mut pro = playing(&library, tri, &set, 0.0);
    let at = named(&pro, "Sync").expect("the switch");
    let on = pro.click(at, 0.0);
    let now = after(start, &on);
    assert_eq!((now["rate_sync"], now["rate_div"]), (1.0, 10.0), "{on:?}");
    assert_eq!(now["rate"], knob(3.4), "the free rate waits as it was");
    pro.show(&now);
    let off = pro.click(at, 1000.0);
    let now = after(now, &off);
    assert_eq!(now["rate_sync"], 0.0);
    assert!((now["rate"] - knob(160.0 / 60.0 / 0.75)).abs() < 1.0e-6, "{off:?}");
}

/// And they are drawn there, on the computer and on an iPad: on the crest, and
/// on the wah's dashed line.
#[test]
fn a_ring_is_drawn_on_its_line() {
    let library = library();
    let package = library.pro("modulation").expect("a Pro");
    let tablet = &package
        .sizes
        .iter()
        .find(|(place, _)| *place == effect_face::Place::Tablet)
        .expect("an iPad's")
        .1;
    for (package, profile) in [package, tablet]
        .into_iter()
        .flat_map(|package| circuits().map(move |p| (package, p)))
    {
        for sync in [0.0, 1.0] {
            let set = [("rate_sync", sync), ("rate_div", 7.0)];
            let picture = Picture::of(profile, &controls(&held(profile, &set)), effect_face::DEFAULT_TEMPO);
            let pro = playing_on(package, profile, &set, 0.6);
            let at = |name: &str| on_plot(&pro, name).unwrap_or_else(|| panic!("{} has a ring", profile.id));
            let mut rings = Vec::new();
            if picture.moves() {
                let window = picture.window;
                let line = picture.value(0, window.cycles_at(window.crest), 0.0).expect("a line");
                rings.push((at(ring(profile)), (window.crest, picture.scale.height(line))));
            }
            if matches!(profile.voicing.circuit, Circuit::Wah { .. }) {
                let ring = at("Rests at");
                rings.push((
                    ring,
                    (ring.0, picture.scale.height(WahFilter::frequency(picture.settings.position))),
                ));
            }
            for (ring, line) in rings {
                let off = (ring.0 - line.0).abs().max((ring.1 - line.1).abs());
                assert!(off < 0.005, "{}, sync {sync}: at {ring:?}, its line at {line:?}", profile.id);
            }
        }
    }
}

/// Another family opens as it was designed; one of the same keeps the rate,
/// the depth and the mix the hand has set. Its own knobs rest either way.
#[test]
fn a_circuit_picked_opens_at_rest() {
    let library = library();
    let set = [("rate", 0.9), ("depth", 0.11), ("mix", 0.22), ("knoba", 0.8)];
    let start = held(circuit("juno"), &set);
    for (name, id, keeps) in [("Tape", "tape", true), ("Analog Flanger", "flanger_bbd", false)] {
        let mut pro = playing(&library, circuit("juno"), &set, 0.0);
        let button = named(&pro, "Circuit").expect("the button");
        pro.click(button, 0.0);
        pro.show(&start);
        let row = named(&pro, name).expect("a row for it");
        let now = after(start.clone(), &pro.click(row, 1000.0));
        assert_eq!(now["profile"], profile_index(id).unwrap() as f64);
        assert!((now["knoba"] - 0.5).abs() < 1.0e-9);
        let voicing = circuit(id).voicing;
        let expected = if keeps {
            [0.9, 0.11, 0.22]
        } else {
            [
                f64::from(rate_knob_from(voicing.rate_hz)),
                f64::from(voicing.depth),
                f64::from(voicing.mix),
            ]
        };
        for (id, expected) in ["rate", "depth", "mix"].iter().zip(expected) {
            assert!((now[*id] - expected).abs() < 1.0e-6, "{name}: {id} is {}", now[*id]);
        }
        // The list has shut behind it.
        pro.show(&now);
        assert_eq!(named(&pro, "Small Clone"), None);
    }
    let mut pro = playing(&library, circuit("juno"), &set, 0.0);
    let tab = named(&pro, "Tremolo").expect("the family's tab");
    let now = after(start, &pro.click(tab, 0.0));
    assert_eq!(now["profile"], profile_index("trem_opto").unwrap() as f64);
}

/// A circuit that songs have no number for is picked like any other, keeps
/// the list's where it was, and is let go of again.
#[test]
fn an_added_circuit_is_picked_and_left() {
    let library = library();
    let juno = held(circuit("ce2"), &[]);
    let mut pro = playing(&library, circuit("ce2"), &[], 0.0);
    let tab = named(&pro, "Phaser").expect("the family's tab");
    let phaser = after(juno.clone(), &pro.click(tab, 0.0));
    assert_eq!((phaser["circuit_added"], phaser["profile"]), (1.0, juno["profile"]));
    assert!((phaser["mix"] - 1.0).abs() < 1.0e-6, "it opens as it was designed");
    pro.show(&phaser);
    assert!(
        named(&pro, "Phaser").is_none_or(|at| pro.click(at, 1000.0).is_empty()),
        "it is picked"
    );
    assert!(named(&pro, "Centre").is_some() && named(&pro, "Tone").is_none());
    let tab = named(&pro, "Flanger").expect("the next one's");
    let flanger = after(phaser, &pro.click(tab, 2000.0));
    assert_eq!(
        (flanger["circuit_added"], flanger["profile"]),
        (0.0, profile_index("flanger").unwrap() as f64)
    );
}

/// The older faces write the list's parameter alone: one chosen while an
/// added circuit plays has its own play, and until then doesn't say it fits.
#[test]
fn a_face_chosen_over_an_added_circuit_plays_its_own() {
    const CHORUS: &str = "fts.modulation.chorus";
    let library = library();
    let phaser = held(circuit("phaser"), &[]);
    let looks = Looks::default();
    let label = view::label(&library, &looks, "modulation", None, &phaser).expect("its Pro");
    assert_eq!(label.algorithm.as_deref(), Some("Phaser"));
    let fits = |held: &Held| {
        let choices = view::choices(&library, &looks, "modulation", held);
        choices
            .iter()
            .find(|c| c.id.as_deref() == Some(CHORUS))
            .expect("the chorus face")
            .fits
    };
    assert!(!fits(&phaser));
    let chorus = after(phaser.clone(), &view::switch(&library, "modulation", Some(CHORUS), &phaser));
    assert_eq!((chorus["circuit_added"], chorus["profile"]), (0.0, 0.0));
    assert!(fits(&chorus));
}

/// A number of voices pressed, a drive or a shape picked, is what the engine
/// then has.
#[test]
fn what_is_picked_is_what_the_engine_has() {
    use modulation_dsp::profiles::Settings;
    let library = library();
    let settings = |profile: &Profile, held: &Held| Settings::of(profile, &controls(held));
    for (id, count) in [("juno", 4), ("bbd", 1), ("wah_pedal", 3), ("phaser", 4), ("phaser_deep", 1)] {
        let profile = circuit(id);
        let mut pro = playing(&library, profile, &[], 0.0);
        let at = named(&pro, &count.to_string()).expect("a button for each");
        let now = settings(profile, &after(held(profile, &[]), &pro.click(at, 0.0)));
        let voices = matches!(profile.voicing.circuit, Circuit::Delay { .. });
        assert_eq!(if voices { now.voices } else { now.stages }, count, "{id}");
    }
    for (n, name) in ["Clean", "Fat", "Squash", "Dirt", "Crunch", "Shred", "Pump"].iter().enumerate() {
        let profile = circuit("trem_opto");
        let mut pro = playing(&library, profile, &[], 0.0);
        let button = named(&pro, "Drive").expect("the drive");
        pro.click(button, 0.0);
        let row = row(&pro, name).expect("a row for it");
        let held = after(held(profile, &[]), &pro.click(row, 1000.0));
        assert_eq!(settings(profile, &held).analog, ::modulation::profiles::ANALOG_STYLES[n], "{name}");
    }
}

/// A value is typed in what the knob shows: Hz on the rate, and on a circuit's
/// own knobs whatever they are there.
#[test]
fn a_value_is_typed_as_the_knob_shows_it() {
    use modulation_dsp::profiles::{Settings, rate_hz_from};
    let library = library();
    let typed = |id: &str, address: &str, text: &str| {
        let profile = circuit(id);
        let pro = playing(&library, profile, &[], 0.0);
        let into = pro.said(address);
        assert_ne!(into, address, "{id}: {address}");
        after(held(profile, &[]), &pro.typed(&into, text).unwrap_or_else(|why| panic!("{why}")))
    };
    let rate = typed("juno", "modulation/rate", "2 Hz")["rate"];
    assert!((f64::from(rate_hz_from(rate as f32)) - 2.0).abs() < 0.01);
    let set = |id: &str, held: &Held| Settings::of(circuit(id), &controls(held));
    let crossover = typed("trem_harmonic", "modulation/knobc", "1.2k");
    let hz = set("trem_harmonic", &crossover).crossover_hz.expect("it has one");
    assert!((hz - 1200.0).abs() < 25.0, "{hz}");
    let resonance = typed("wah_auto", "modulation/knobb", "9");
    let q = set("wah_auto", &resonance).resonance;
    assert!((q - 9.0).abs() < 0.1, "{q}");
    let centre = typed("phaser", "modulation/knobb", "1.2k");
    let hz = set("phaser", &centre).centre_hz;
    assert!((hz - 1200.0).abs() < 25.0, "{hz}");
    let feedback = typed("flanger", "modulation/knoba", "80 %");
    let amount = set("flanger", &feedback).feedback;
    assert!((amount - 0.8).abs() < 0.01, "{amount}");
    // The depth is a percentage as it is.
    let pro = playing(&library, circuit("juno"), &[], 0.0);
    assert_eq!(pro.said("modulation/depth"), "modulation/depth");
}

/// What stands on a circuit's own knobs is the engine's number, wherever the
/// knob is; and a knob that says nothing of its own is a knob that isn't
/// there.
#[test]
fn the_knobs_say_the_engines_numbers() {
    use ::modulation::profiles::Character;
    use modulation_dsp::profiles::Settings;
    let library = library();
    let face = &library.pro("modulation").expect("a Pro").face;
    let mut said = 0;
    for profile in circuits() {
        let pro = playing(&library, profile, &[], 0.0);
        for (slot, knob) in ["knoba", "knobb", "knobc", "knobd"].iter().enumerate() {
            let address = format!("modulation/{knob}");
            let view = pro.said(&address);
            if view == address {
                continue;
            }
            for at in [0.07, 0.31, 0.5, 0.68, 0.93] {
                let held = held(profile, &[(knob, at)]);
                let has = Settings::of(profile, &controls(&held));
                let (engine, near) = match profile.voicing.knobs[slot].role {
                    Character::Colour => (100.0 * has.colour, 0.6),
                    Character::Feedback => (100.0 * has.feedback, 0.6),
                    Character::Width => (100.0 * has.width, 0.6),
                    Character::Sensitivity => (100.0 * has.sensitivity, 0.6),
                    Character::Pattern => (100.0 * has.pattern, 0.6),
                    Character::Accent => (100.0 * has.accent, 0.6),
                    Character::Feel => (50.0 * has.feel, 0.6),
                    Character::Groove => (50.0 + has.groove * 100.0 / 6.0, 0.6),
                    Character::Resonance => (has.resonance, 0.06),
                    Character::Crossover => (has.crossover_hz.expect("it splits"), has.crossover_hz.unwrap_or(0.0) * 0.01),
                    Character::Centre => (has.centre_hz, has.centre_hz * 0.01),
                    Character::Position => (WahFilter::frequency(has.position), WahFilter::frequency(has.position) * 0.01),
                    // Not on a knob: a list, or a number of them.
                    Character::None | Character::Voices | Character::Stages | Character::Analog | Character::Shape => {
                        panic!("{}: {knob} is a knob", profile.id)
                    }
                };
                let values = face.values(&held);
                let shown = values.iter().find(|(a, _)| *a == view).expect("the view").1;
                assert!(
                    (shown - engine).abs() <= near,
                    "{}, {knob} at {at}: {shown} for {engine}",
                    profile.id
                );
                said += 1;
            }
        }
    }
    assert!(said > 200, "{said}");
}
