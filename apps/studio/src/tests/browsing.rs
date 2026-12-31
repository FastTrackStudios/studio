//! The browser at the window's left, used with the pointer: an effect is
//! picked by a press, and added to the selected track by its +, a double
//! click or Enter, its window open.

use dioxus::prelude::{ReadableExt as _, WritableExt as _};
use headless_window::Headless;
use project::ProjectState;
use track::{Track, TrackId};

use super::common::Room;
use super::strip_lists::{double_click, picture, place, settle, shown_over};
use super::toolbars::drawn::click;
use crate::screen::Screen;

const KICK: TrackId = TrackId(2);

/// The window with the browser at its plug-ins, the kick selected or not.
fn at_the_plugins(selected: bool) -> (Room, Headless, Screen) {
    let song = ProjectState::from_parts([Track::new(KICK, "Kick")], []);
    let (room, _cody, mut window, screen) = shown_over(song, (1920, 1080), "Edit");
    window.in_runtime(|| {
        if selected {
            let (tracks, how) = (vec![KICK], timeline::Pick::Only);
            screen.run_action(timeline::TimelineAction::SelectTracks { tracks, how }.into());
        }
        screen.toggle_panel("browser").expect("a panel");
    });
    settle(&mut window, 100.0);
    click(&mut window, "[data-browser-source=plugins]", 200.0);
    settle(&mut window, 300.0);
    (room, window, screen)
}

fn effects_on_the_kick(window: &mut Headless, screen: &Screen) -> usize {
    window.in_runtime(|| {
        let project = screen.project.peek();
        let chain = project.effects.chain(effect_chains::Owner::Track(KICK));
        chain.map_or(0, |chain| chain.lanes.iter().map(|lane| lane.blocks.len()).sum())
    })
}

#[test]
fn a_press_picks_an_effect_a_search_found_and_enter_adds_it() {
    let (_room, mut window, screen) = at_the_plugins(true);
    click(&mut window, "[data-browser-search]", 400.0);
    for (n, key) in ["c", "o", "m", "p"].into_iter().enumerate() {
        window.key(key, 500.0 + 60.0 * n as f64);
    }
    settle(&mut window, 800.0);
    click(&mut window, "[data-browser-item=Compressor]", 900.0);
    assert!(
        window.find("[data-browser-item=Compressor][data-picked=true]").is_some(),
        "picked, and the search as it was"
    );
    assert!(window.find("[data-browser-chip=FastTrackStudio]").is_some(), "its chips too");
    assert_eq!(effects_on_the_kick(&mut window, &screen), 0, "only picked");
    window.key("Enter", 1_100.0);
    settle(&mut window, 1_200.0);
    assert_eq!(effects_on_the_kick(&mut window, &screen), 1);
}

#[test]
fn a_double_click_adds_an_effect_and_its_window_opens() {
    let (_room, mut window, screen) = at_the_plugins(true);
    // The folder's own double click opens it, and adds nothing of what's in it.
    let folder = window.middle("[data-browser-item=Effects]").expect("the effects");
    // Pressed twice here: on a slow computer `double_click` presses again, by
    // then on what the folder holds.
    for _ in 0..2 {
        window.down(folder, 400.0);
        window.up(folder, 400.0);
    }
    settle(&mut window, 420.0);
    assert!(window.find("[data-browser-item=EQ]").is_some(), "opened");
    assert_eq!(effects_on_the_kick(&mut window, &screen), 0);
    let effect = window.middle("[data-browser-item=De-esser]").expect("one of ours, on screen");
    // Pressed again only when a slow computer's two presses were too far apart
    // to count: `double_click` may press again after two that did.
    for _ in 0..5 {
        for _ in 0..2 {
            window.down(effect, 700.0);
            window.up(effect, 700.0);
        }
        settle(&mut window, 720.0);
        if effects_on_the_kick(&mut window, &screen) > 0 {
            break;
        }
    }
    assert_eq!(effects_on_the_kick(&mut window, &screen), 1);
    assert!(window.find("[data-effect-window]").is_some(), "its window with it");
}

#[test]
fn the_plus_adds_to_the_selected_track_and_says_so_with_none() {
    let (_room, mut window, screen) = at_the_plugins(true);
    click(&mut window, "[data-browser-item=Effects]", 400.0);
    click(&mut window, "[data-browser-add=EQ]", 500.0);
    settle(&mut window, 600.0);
    assert_eq!(effects_on_the_kick(&mut window, &screen), 1);
    assert!(window.find("[data-effect-window]").is_some(), "as a strip's + opens it");

    let (_room, mut window, screen) = at_the_plugins(false);
    click(&mut window, "[data-browser-item=Effects]", 400.0);
    click(&mut window, "[data-browser-add=EQ]", 500.0);
    assert_eq!(effects_on_the_kick(&mut window, &screen), 0);
    let said = window.in_runtime(|| screen.refused.peek().clone());
    assert_eq!(said.as_deref(), Some("Select a track to add it to"));
}

/// The link follows what's picked in the inspector: with no inspector there
/// is nothing to follow.
#[test]
fn the_browsers_link_is_there_only_with_the_inspector() {
    let (_room, mut window, screen) = at_the_plugins(false);
    assert!(window.find("[data-browser-link]").is_none());
    window.in_runtime(|| screen.toggle_panel("inspector")).expect("a panel");
    settle(&mut window, 400.0);
    assert!(window.find("[data-browser-link]").is_some());
}

/// `row` dragged out of the browser and let go at `to`.
fn drag(window: &mut Headless, row: &str, to: (f32, f32), at: f64) {
    let from = window.middle(row).unwrap_or_else(|| panic!("{row} is on screen"));
    window.down(from, at);
    window.move_to(((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), true, at + 40.0);
    window.move_to(to, true, at + 80.0);
    window.up(to, at + 120.0);
    settle(window, at + 300.0);
}

fn kinds_on(window: &mut Headless, screen: &Screen, track: TrackId) -> Vec<String> {
    window.in_runtime(|| {
        let project = screen.project.peek();
        let chain = project.effects.chain(effect_chains::Owner::Track(track));
        let blocks = chain.into_iter().flat_map(|chain| chain.lanes.iter().flat_map(|lane| &lane.blocks));
        blocks.map(|block| block.kind.processor().to_string()).collect()
    })
}

#[test]
fn a_row_dragged_out_goes_where_its_let_go_and_undoes_in_one() {
    let (_room, mut window, screen) = at_the_plugins(false);
    click(&mut window, "[data-browser-item=Effects]", 400.0);
    let lane = place(&mut window, &screen, "tcp:2@name");
    let lanes = (900.0, lane.1);
    drag(&mut window, "[data-browser-item=EQ]", lanes, 600.0);
    assert_eq!(kinds_on(&mut window, &screen, KICK), ["fts:eq"], "on its lane: on the track");

    let slot = window.middle("[data-fx-slot-named=EQ]").expect("in the mixer");
    drag(&mut window, "[data-browser-item=Gate]", (slot.0, slot.1 - 6.0), 1_200.0);
    assert_eq!(kinds_on(&mut window, &screen, KICK), ["fts:gate", "fts:eq"], "in the gap over it");
    picture(&mut window, "browser-dropped.png");
    // Let go in the browser it came from, it's only a press.
    let over = window.middle("[data-browser-item=Compressor]").unwrap();
    drag(&mut window, "[data-browser-item=Limiter]", over, 1_800.0);
    assert_eq!(kinds_on(&mut window, &screen, KICK).len(), 2);
    let undone = window.in_runtime(|| {
        screen.run_command(key_bindings::Command::Undo);
        screen.run_command(key_bindings::Command::Undo);
        screen
            .project
            .peek()
            .effects
            .chains()
            .iter()
            .all(|owned| owned.chain.lanes.iter().all(|lane| lane.blocks.is_empty()))
    });
    assert!(undone, "a step each");
}

#[test]
fn an_instrument_and_a_template_let_go_under_the_tracks_are_new_ones() {
    let (_room, mut window, screen) = at_the_plugins(false);
    click(&mut window, "[data-browser-item=Instruments]", 400.0);
    let row = place(&mut window, &screen, "tcp:2@name");
    let under = (900.0, row.1 + 200.0);
    drag(&mut window, "[data-browser-item=Drum\u{a0}kit]", under, 600.0);
    let made = window.in_runtime(|| {
        let project = screen.project.peek();
        let track = project.tracks.all().last().unwrap().clone();
        (track.id, track.name.clone(), project.mixer.strip(track.id).armed)
    });
    assert_eq!((made.1.as_str(), made.2), ("Drum kit", true));
    assert_eq!(kinds_on(&mut window, &screen, made.0), ["fts:layers"]);
    click(&mut window, "[data-browser-source=templates]", 1_200.0);
    settle(&mut window, 1_300.0);
    // Clear of the kit's window, which came up with it.
    drag(&mut window, "[data-browser-item=Bass]", (1_800.0, under.1), 1_400.0);
    let bass = window.in_runtime(|| screen.project.peek().tracks.all().iter().any(|track| track.name == "Bass"));
    assert!(bass);
}

fn eq_of(window: &mut Headless, screen: &Screen) -> effect_chains::BlockId {
    window.in_runtime(|| {
        let project = screen.project.peek();
        let chain = project.effects.chain(effect_chains::Owner::Track(KICK)).expect("the kick's chain");
        effect_chains::BlockId(chain.lanes[0].blocks[0].id.parse().unwrap())
    })
}

/// The browser opened for an effect's place steps through others there: the
/// song is as it was until one is kept, which is one step.
#[test]
fn a_slot_tries_others_in_its_place_and_keeps_one_as_one_step() {
    let (_room, mut window, screen) = at_the_plugins(true);
    click(&mut window, "[data-browser-item=Effects]", 400.0);
    click(&mut window, "[data-browser-add=EQ]", 500.0);
    window.in_runtime(|| screen.toggle_panel("browser").unwrap());
    settle(&mut window, 700.0);
    let eq = eq_of(&mut window, &screen);
    window.in_runtime(|| screen.browse(mixer_view_model::placement::Place::Over(eq)));
    settle(&mut window, 900.0);
    assert!(
        window
            .find("[data-browser-target=In\u{a0}place\u{a0}of\u{a0}EQ\u{a0}on\u{a0}Kick]")
            .is_some(),
        "it says where"
    );

    let step = |window: &mut Headless, by, at| {
        window.in_runtime(|| screen.run_command(key_bindings::Command::StepBrowser { by }));
        settle(window, at);
    };
    step(&mut window, 1, 1_000.0);
    assert!(window.find("[data-browser-item=EQ][data-picked=true]").is_some(), "the first row");
    step(&mut window, 1, 1_200.0);
    assert!(window.find("[data-browser-item=Compressor][data-picked=true]").is_some());
    step(&mut window, -1, 1_400.0);
    step(&mut window, 2, 1_600.0);
    assert!(window.find("[data-browser-item=Saturation][data-picked=true]").is_some());
    assert_eq!(kinds_on(&mut window, &screen, KICK), ["fts:eq"], "nothing in the song yet");

    click(&mut window, "[data-browser-item=Compressor]", 1_700.0);
    window.key("ArrowDown", 1_800.0);
    window.key("Enter", 1_900.0);
    settle(&mut window, 2_100.0);
    assert_eq!(kinds_on(&mut window, &screen, KICK), ["fts:saturation"]);
    assert_eq!(eq_of(&mut window, &screen), eq, "it has the place, and its number");
    assert!(
        window
            .find("[data-browser-target=In\u{a0}place\u{a0}of\u{a0}Saturation\u{a0}on\u{a0}Kick]")
            .is_some(),
        "still there to go on"
    );
    window.in_runtime(|| screen.run_command(key_bindings::Command::Undo));
    settle(&mut window, 2_300.0);
    assert_eq!(kinds_on(&mut window, &screen, KICK), ["fts:eq"], "one step");

    click(&mut window, "[data-browser-item=Compressor]", 2_400.0);
    window.key("Escape", 2_500.0);
    settle(&mut window, 2_600.0);
    assert!(window.find("[data-browser-target]").is_none(), "Escape leaves it");
}

/// A gap of the chain asks for the browser, and what's picked goes in it, the
/// next one after that.
#[test]
fn a_gap_in_the_chain_is_filled_from_the_browser() {
    let (_room, mut window, screen) = at_the_plugins(true);
    click(&mut window, "[data-browser-item=Effects]", 400.0);
    click(&mut window, "[data-browser-add=EQ]", 500.0);
    settle(&mut window, 600.0);
    let eq = eq_of(&mut window, &screen);
    window.in_runtime(|| {
        screen.toggle_panel("browser").unwrap();
        screen.toggle_panel("fx-row").unwrap();
    });
    settle(&mut window, 800.0);
    click(&mut window, &format!("[data-gap=before:{}]", eq.0), 900.0);
    settle(&mut window, 1_100.0);
    assert!(
        window.find("[data-browser-target=Before\u{a0}EQ\u{a0}on\u{a0}Kick]").is_some(),
        "the browser is up for it"
    );
    click(&mut window, "[data-browser-add=Gate]", 1_200.0);
    settle(&mut window, 1_400.0);
    assert_eq!(kinds_on(&mut window, &screen, KICK), ["fts:gate", "fts:eq"]);

    click(&mut window, &format!("[data-gap=after:{}]", eq.0), 1_500.0);
    settle(&mut window, 1_700.0);
    click(&mut window, "[data-browser-add=Limiter]", 1_800.0);
    settle(&mut window, 2_000.0);
    click(&mut window, "[data-browser-add=Delay]", 2_100.0);
    settle(&mut window, 2_300.0);
    assert_eq!(
        kinds_on(&mut window, &screen, KICK),
        ["fts:gate", "fts:eq", "fts:limiter", "fts:delay"]
    );

    // Another track picked: it's the selection's again.
    window.in_runtime(|| {
        let (tracks, how) = (Vec::new(), timeline::Pick::Only);
        screen.run_action(timeline::TimelineAction::SelectTracks { tracks, how }.into());
    });
    settle(&mut window, 2_500.0);
    assert!(window.find("[data-browser-target]").is_none());
}

/// A window set for it: the browser with room, beside the tracks.
#[test]
fn the_browser_has_a_window_set_of_its_own() {
    let song = ProjectState::from_parts([Track::new(KICK, "Kick")], []);
    let (_room, _cody, mut window, screen) = shown_over(song, (1920, 1080), crate::studio::BROWSER);
    assert!(window.find("[data-browser-sources=named]").is_some());
    let (across, _) = place(&mut window, &screen, "tcp:2@name");
    assert!(across > 0.0, "the tracks beside it");
    picture(&mut window, "browser-set.png");
}

/// Its sources, a rail of icons where it's narrow: the song's kept mixes, the
/// setlists, and the sounds of the folders kept in it.
#[test]
fn a_folder_kept_in_it_gives_its_loops_and_a_mix_is_kept_and_put_back() {
    let (_room, mut window, screen) = at_the_plugins(true);
    let home = tempfile::tempdir().unwrap();
    assert!(window.find("[data-browser-source=locations]").is_none(), "nowhere to keep folders");
    *screen.browse_folders.borrow_mut() = Some(home.path().join("browser-folders"));
    window.in_runtime(|| *screen.browse_kept.clone().write() += 1);
    settle(&mut window, 350.0);
    for source in [
        "instruments",
        "effects",
        "presets",
        "templates",
        "snapshots",
        "files",
        "sessions",
        "setlists",
        "samples",
        "midi",
        "locations",
    ] {
        assert!(window.find(&format!("[data-browser-source={source}]")).is_some(), "{source}");
    }
    click(&mut window, "[data-browser-source=effects]", 400.0);
    settle(&mut window, 500.0);
    assert!(window.find("[data-browser-item=EQ]").is_some(), "straight to the effects");

    picture(&mut window, "browser-sounds.png");
    // A mix kept, changed, and put back.
    let level = |window: &mut Headless| window.in_runtime(|| screen.project.peek().mixer.strip(KICK).gain);
    let before = level(&mut window);
    click(&mut window, "[data-browser-source=snapshots]", 600.0);
    settle(&mut window, 700.0);
    click(&mut window, "[data-browser-act=keep-mix]", 800.0);
    settle(&mut window, 900.0);
    click(&mut window, "[data-browser-name]", 950.0);
    window.key("Enter", 1_000.0);
    settle(&mut window, 1_200.0);
    let quieter = mixer::MixerAction::SetVolume {
        id: KICK.into(),
        gain: 0.25,
    };
    window.in_runtime(|| screen.run_action(quieter.into()));
    settle(&mut window, 1_300.0);
    assert_ne!(level(&mut window), before);
    let kept = window.middle("[data-browser-item=Mix\u{a0}1]").expect("the mix kept");
    double_click(&mut window, kept, 1_500.0);
    settle(&mut window, 1_700.0);
    assert_eq!(level(&mut window), before, "put back");

    // A folder of loops.
    let folder = home.path().join("Sounds");
    std::fs::create_dir_all(folder.join("Breaks")).unwrap();
    std::fs::write(folder.join("Breaks/Break 96bpm.wav"), "").unwrap();
    std::fs::write(folder.join("Clap.wav"), "").unwrap();
    click(&mut window, "[data-browser-source=locations]", 1_800.0);
    settle(&mut window, 1_900.0);
    click(&mut window, "[data-browser-act=add-folder]", 2_000.0);
    settle(&mut window, 2_100.0);
    window.in_runtime(|| {
        let mut picking = screen.picking;
        let pick = picking.write().take().expect("a folder is asked for");
        screen.folder_picked(&pick.what, &folder);
    });
    settle(&mut window, 2_300.0);
    assert!(window.find("[data-browser-item=Sounds]").is_some(), "on the list");
    click(&mut window, "[data-browser-source=samples]", 2_400.0);
    // The folders are gone through on a thread.
    for n in 0..200 {
        settle(&mut window, 2_500.0 + 20.0 * f64::from(n));
        if window.in_runtime(|| !screen.browse_sounds.peek().reading) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    settle(&mut window, 7_000.0);
    click(&mut window, "[data-browser-item=Loops]", 7_100.0);
    settle(&mut window, 7_200.0);
    assert!(window.find("[data-browser-item=Break\u{a0}96bpm.wav]").is_some());
    assert!(window.find("[data-browser-item=Clap.wav]").is_none(), "a one-shot isn't among them");

    let sorted = |window: &Headless| window.find("[data-browser-order=Name]").is_some();
    click(&mut window, "[data-browser-order=Library]", 7_300.0);
    settle(&mut window, 7_400.0);
    assert!(sorted(&window));
    click(&mut window, "[data-browser-hears=true]", 7_500.0);
    settle(&mut window, 7_600.0);
    assert!(window.find("[data-browser-hears=false]").is_some(), "quiet");
    click(&mut window, "[data-browser-filter=false]", 7_700.0);
    settle(&mut window, 7_800.0);
    assert!(
        window.find("[data-browser-chip=Breaks]").is_some(),
        "its tags, nothing searched for"
    );
}

/// A lighting effect let go on a lighting item is a layer of it, in one
/// step that one undo takes back; let go anywhere else, it's said where it
/// goes. The browser lists the library's effects for a song with lighting.
#[test]
fn a_lighting_effect_dropped_on_an_item_is_a_layer_of_it() {
    use lighting_item::{Lane, LaneId, LightingItem};
    let lights = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Wash")],
        clips: Default::default(),
    };
    let item = lights.item(item::ItemId(1), KICK, 0.0, 8.0);
    let song = ProjectState::from_parts([Track::new(KICK, "Lights")], [item]);
    let (_room, _cody, mut window, screen) = shown_over(song, (1920, 1080), "Edit");
    settle(&mut window, 100.0);
    window.in_runtime(|| screen.toggle_panel("browser").expect("a panel"));
    settle(&mut window, 200.0);
    click(&mut window, "[data-browser-source=lighting]", 300.0);
    settle(&mut window, 400.0);
    let lanes = |screen: &Screen| -> Vec<String> {
        let project = screen.project.peek();
        let item = project.items.get(item::ItemId(1)).expect("the item");
        let lights = LightingItem::from_data(&item.data).expect("lighting");
        lights.lanes.into_iter().map(|lane| lane.name).collect()
    };
    let at = |seconds: f64, window: &mut Headless| {
        let geometry = screen.geometry.borrow().clone().expect("the arrangement is drawn");
        let lane = geometry.get(&format!("lane:{}", KICK.0)).expect("its lane").rect;
        let x = geometry.to_px(tool::Along::X, "seconds", seconds).expect("time across");
        let (left, top, _, _) = window.find("[data-lanes=origin]").expect("the lanes");
        (
            f64::from(left) + x - geometry.visible.x,
            f64::from(top) + lane.y + lane.h / 2.0 - geometry.visible.y,
        )
    };
    // Pressed in the browser, it's held as an effect only: a lane it's let
    // go on would put a held row on its track besides.
    let library = crate::browse::StudioLibrary::new(screen.clone());
    let row = browser::Item {
        id: "circle".into(),
        name: "circle".into(),
        kind: browser::Kind::Preset,
        ..Default::default()
    };
    window.in_runtime(|| browser::Library::press_row(&library, crate::browse::LIGHTING, &["move".into()], &row));
    assert_eq!(screen.held_effect.take().as_deref(), Some("circle"));
    assert!(screen.held_row.take().is_none());
    let (on, off) = (at(1.0, &mut window), at(9.0, &mut window));
    window.in_runtime(|| crate::insert_media::drop_effect(&screen, "circle", off));
    assert_eq!(lanes(&screen), ["Wash"]);
    assert!(screen.refused.peek().as_deref().is_some_and(|why| why.contains("lighting item")));
    window.in_runtime(|| crate::insert_media::drop_effect(&screen, "circle", on));
    settle(&mut window, 600.0);
    assert_eq!(lanes(&screen), ["Wash", "circle"]);
    window.in_runtime(|| screen.run_command(key_bindings::Command::Undo));
    settle(&mut window, 700.0);
    assert_eq!(lanes(&screen), ["Wash"], "one undo");
}
