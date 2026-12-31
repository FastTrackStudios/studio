//! Out of the Black's lighting items as colour strips: rows of the
//! fixtures each lights, the colours the engine plays.

use std::io::Read as _;
use std::sync::Arc;

use crate::{Grid, Pictures, Show, TILE, height_of, rows, tile};
use project::ProjectState;

fn data() -> std::path::PathBuf {
    lighting_data::root().join("data")
}

/// The recital show imported (show-import's tests do the same).
fn ootb() -> Arc<ProjectState> {
    let mut song = String::new();
    flate2::read::ZlibDecoder::new(
        std::fs::read(data().join("songs/jt-recital/out-of-the-black.json.zz"))
            .unwrap()
            .as_slice(),
    )
    .read_to_string(&mut song)
    .unwrap();
    let plan: show_import::AudioPlan =
        serde_json::from_str(&std::fs::read_to_string(data().join("songs/jt-recital/out-of-the-black.audio.json")).unwrap()).unwrap();
    let set = std::fs::read_to_string(data().join("library/jt-recital.json")).unwrap();
    let mut fixtures = light_fixture::Library::load_dir(data().join("fixtures"));
    fixtures.load_aliases(data().join("gdtf/aliases.json"));
    let imported = show_import::import(&show_import::Sources {
        song: &song,
        plan: &plan,
        set_library: Some(&set),
        venue: &data().join("venues/room138-cbu"),
        profile: &data().join("profiles/ignition.ig-profile"),
        fixtures: &fixtures,
    })
    .unwrap();
    Arc::new(imported.project)
}

/// Every tile and frame `pictures` was asked for made, within half a
/// minute (an evaluator's build and a few chunks take a second or two).
fn settled(pictures: &Pictures) {
    pictures
        .settle_within(std::time::Duration::from_secs(30))
        .unwrap_or_else(|waiting| panic!("{waiting}"));
}

/// The item on the track named `track` playing at `seconds`.
fn item_at(project: &ProjectState, track: &str, seconds: f64) -> item::ItemId {
    let track = project
        .tracks
        .all()
        .iter()
        .find(|t| t.name == track)
        .unwrap_or_else(|| panic!("a {track} track"))
        .id;
    project
        .items
        .all()
        .iter()
        .find(|i| i.track == track && i.position <= seconds && seconds < i.end())
        .unwrap_or_else(|| panic!("an item on it at {seconds}"))
        .id
}

/// The trees' colour layer in the first chorus (audio ~50 s, project ~53 s):
/// eight pars, a Fire split, so its strip is eight rows in several colours,
/// none of them black.
#[test]
fn the_chorus_trees_are_eight_rows_of_their_split() {
    let project = ootb();
    let item = project.items.get(item_at(&project, "Key + Fill", 53.0)).unwrap().clone();
    let mut show = Show::of(project.clone());
    let rows = rows(&show, &item);
    assert_eq!(rows.len(), 8, "the eight tree pars");
    let mut column = Vec::new();
    show.column(53.0, &mut column);
    let trees: Vec<[u8; 3]> = rows.iter().map(|r| column[*r]).collect();
    assert!(trees.iter().all(|c| c.iter().any(|v| *v > 0)), "every par lit: {trees:?}");
    let mut colours = trees.clone();
    colours.sort_unstable();
    colours.dedup();
    assert!(colours.len() > 1, "a split, not one colour: {trees:?}");
}

/// A tile is its columns: the show's colour at each column's time, each
/// pixel row on its fixture's row; past the item's end, clear.
#[test]
fn a_tile_is_its_columns_row_by_row() {
    let project = ootb();
    let item = project.items.get(item_at(&project, "Key + Fill", 53.0)).unwrap().clone();
    let mut show = Show::of(project.clone());
    let rows = rows(&show, &item);
    let mut grid = Grid::default();
    let level = -2; // a quarter second a column
    let made = tile(&mut |level, g| grid.chunk(&mut show, level, g), &item, &rows, (level, 0, 16));
    assert_eq!((made.width as usize, made.height, made.rgba.len()), (TILE, 16, TILE * 16 * 4));
    // Column 0 is the grid's column nearest the item's start + 1/8 s.
    let global = ((item.position + 0.125) / 0.25 - 0.5).round() as usize;
    let mut column = Vec::new();
    show.column((global as f64 + 0.5) * 0.25, &mut column);
    let pixel = |x: usize, y: usize| {
        [
            made.rgba[(y * TILE + x) * 4],
            made.rgba[(y * TILE + x) * 4 + 1],
            made.rgba[(y * TILE + x) * 4 + 2],
        ]
    };
    // Eight rows on sixteen pixel rows: row 0 is pixel rows 0 and 1.
    assert_eq!(pixel(0, 0), column[rows[0]]);
    assert_eq!(pixel(0, 15), column[rows[7]]);
    let columns = (item.length / 0.25).floor() as usize;
    if columns + 1 < TILE {
        assert_eq!(made.rgba[(columns + 1) * 4 + 3], 0, "past the end, clear");
    }
}

/// Asked for, a tile is made off the caller's thread: nothing at first,
/// then the same pixels `tile` makes, a pixel row per fixture.
#[test]
fn a_picture_makes_its_tiles_off_the_callers_thread() {
    let project = ootb();
    let id = item_at(&project, "Key + Fill", 53.0);
    let pictures = Pictures::new();
    let picture = pictures.picture(project.clone(), id, (1, 7)).expect("a lighting item");
    assert!(picture.tile(-2, 0).is_none(), "asked for, not made yet");
    settled(&pictures);
    let (made, current) = picture.tile(-2, 0).expect("made");
    assert!(current);
    let item = project.items.get(id).unwrap().clone();
    let mut show = Show::of(project);
    let rows = rows(&show, &item);
    let mut grid = Grid::default();
    let want = tile(
        &mut |level, g| grid.chunk(&mut show, level, g),
        &item,
        &rows,
        (-2, 0, height_of(&rows)),
    );
    assert_eq!((made.width, made.height), (want.width, 8), "a row per tree par");
    assert_eq!(made.data.data(), want.rgba.as_slice());
    assert!(pictures.version() > 0);
}

/// An edited item (another item key) draws its last tile while its new one
/// is made, and says it's a stand-in.
#[test]
fn an_edited_item_keeps_its_last_tile_until_the_new_one_is_made() {
    let project = ootb();
    let id = item_at(&project, "Key + Fill", 53.0);
    let pictures = Pictures::new();
    let before = pictures.picture(project.clone(), id, (1, 7)).expect("a lighting item");
    let _ = before.tile(-2, 0);
    settled(&pictures);
    let (was, _) = before.tile(-2, 0).expect("made");
    let after = pictures.picture(project, id, (1, 8)).expect("a lighting item");
    let (shown, current) = after.tile(-2, 0).expect("the last tile, while the new one is made");
    assert!(!current, "a stand-in");
    assert_eq!(shown.data.id(), was.data.id());
    settled(&pictures);
    assert!(after.tile(-2, 0).expect("made").1);
}

/// What the pictures cost to make, off the window thread: `cargo nextest
/// run -p lighting-pictures --run-ignored only --no-capture picture_cost`.
#[test]
#[ignore = "a measurement: prints, asserts nothing"]
fn picture_cost() {
    let project = ootb();
    // As a worker does: each colour solve remembered.
    if std::env::var_os("SOLVE_EVERY_COLUMN").is_none() {
        light_colour::color::memoize_on_this_thread();
    }
    let started = std::time::Instant::now();
    let mut show = Show::of(project.clone());
    println!("the show's evaluator built in {:?}", started.elapsed());
    let mut grid = Grid::default();
    for level in [-4, -2, 0] {
        let started = std::time::Instant::now();
        let _ = grid.chunk(&mut show, level, 0);
        println!("level {level}: a chunk of {TILE} columns in {:?}", started.elapsed());
    }
    let lighting: Vec<item::Item> = project
        .items
        .all()
        .iter()
        .filter(|i| i.kind == lighting_item::KIND)
        .cloned()
        .collect();
    let started = std::time::Instant::now();
    let mut tiles = 0;
    for item in &lighting {
        let rows = rows(&show, item);
        let count = (item.length / 1.0 / TILE as f64).ceil().max(1.0) as usize;
        for n in 0..count {
            let _ = tile(
                &mut |level, g| grid.chunk(&mut show, level, g),
                item,
                &rows,
                (0, n, height_of(&rows)),
            );
            tiles += 1;
        }
    }
    println!(
        "every lighting item ({}) at 1 s a column: {tiles} tiles in {:?}",
        lighting.len(),
        started.elapsed()
    );
}

/// A stage frame is the stage from above at that moment: the item's
/// fixtures as dots in the colours the show plays then, the others faint.
#[test]
fn a_stage_frame_shows_the_items_fixtures_in_their_colours_then() {
    let project = ootb();
    let item = project.items.get(item_at(&project, "Key + Fill", 53.0)).unwrap().clone();
    let mut show = Show::of(project.clone());
    let rows = rows(&show, &item);
    let frame = 15 * 2; // two seconds in
    let made = crate::stage_frame(&mut show, &item, &rows, frame);
    assert_eq!((made.width, made.height), crate::STAGE_SIZE);
    let mut column = Vec::new();
    show.column(item.position + 2.0, &mut column);
    let pixels: std::collections::HashSet<[u8; 3]> = made.rgba.chunks(4).map(|p| [p[0], p[1], p[2]]).collect();
    for row in &rows {
        let colour = column[*row];
        if colour.iter().any(|v| *v >= 24) {
            assert!(pixels.contains(&colour), "tree par {row}'s colour {colour:?} is drawn");
        }
    }
}

/// Asked for while it plays, an item's stage frame is made off the caller's
/// thread with the one after it (each ask that finds its frame made asks
/// for the next); a frame not made yet shows the newest made before it.
#[test]
fn an_items_stage_frames_are_made_ahead_and_the_last_shown_meanwhile() {
    let project = ootb();
    let id = item_at(&project, "Key + Fill", 53.0);
    let pictures = Pictures::new();
    let picture = pictures.picture(project.clone(), id, (1, 7)).expect("a lighting item");
    assert!(picture.frame(30).is_none(), "asked for, nothing made yet");
    settled(&pictures);
    let (first, current) = picture.frame(30).expect("made");
    assert!(current);
    let (next, current) = picture.frame(31).expect("made ahead");
    assert!(current, "the frame after was made with it");
    let item = project.items.get(id).unwrap().clone();
    let mut show = Show::of(project);
    let rows = rows(&show, &item);
    assert_eq!(first.data.data(), crate::stage_frame(&mut show, &item, &rows, 30).rgba.as_slice());
    assert_eq!(next.data.data(), crate::stage_frame(&mut show, &item, &rows, 31).rgba.as_slice());
    // 31 found made asked for 32: made before anything else is asked (a
    // worker may make it at once, or later), so the newest before 90 is 32.
    settled(&pictures);
    let (shown, current) = picture.frame(90).expect("the newest made, meanwhile");
    assert!(!current, "90 isn't made yet");
    assert_eq!(
        shown.data.data(),
        crate::stage_frame(&mut show, &item, &rows, 32).rgba.as_slice(),
        "the newest made before 90: 32"
    );
}

/// Out of the Black as a session holds it now: paired with Room 138, its
/// patch and fixture types the venue's alone (show-import's migration).
fn ootb_paired() -> Arc<ProjectState> {
    let project = ootb();
    let migration = show_import::pairing::migration(&project, "room138-cbu").unwrap();
    let paired = project.apply_all(&migration.actions).unwrap();
    assert!(paired.patch.fixtures().next().is_none(), "the session holds no patch of its own");
    Arc::new(paired)
}

/// The arrangement's lighting items on a paired session: their strips
/// are the venue's fixtures lit (they were black: read from the session's
/// own patch, empty once paired), and two frames asking for a tile get the
/// same picture, the trees' colours in it.
#[test]
fn a_paired_sessions_strips_are_lit_and_the_same_from_frame_to_frame() {
    let project = ootb_paired();
    let id = item_at(&project, "Key + Fill", 53.0);
    let item = project.items.get(id).unwrap().clone();
    let mut show = Show::of(project.clone());
    let rows = rows(&show, &item);
    assert_eq!(rows.len(), 8, "the eight tree pars, from the venue's patch");
    let mut column = Vec::new();
    show.column(53.0, &mut column);
    assert!(rows.iter().all(|r| column[*r].iter().any(|v| *v > 0)), "every par lit at 53 s");
    let pictures = Pictures::new();
    let picture = pictures.picture(project.clone(), id, (1, 2)).expect("a lighting item's picture");
    let level = 0;
    let n = ((53.0 - item.position) / (TILE as f64)).floor() as usize;
    let _ = picture.tile(level, n);
    settled(&pictures);
    let (first, made) = picture.tile(level, n).expect("made");
    assert!(made);
    let (second, _) = picture.tile(level, n).expect("still there the next frame");
    assert_eq!(first.data.id(), second.data.id(), "the same picture, frame after frame");
    let lit = first
        .data
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[..3].iter().any(|v| *v > 16))
        .count();
    assert!(
        lit * 4 > first.data.data().len() / 4 / 4,
        "a quarter of it lit, not dark: {lit} of {} pixels",
        first.data.data().len() / 4
    );
}

/// Each layer alone: the trees' colour lane still lit with nothing else
/// playing, a lane added with nothing on it dark; and neither is the whole.
#[test]
fn a_layer_is_its_own_lane_alone() {
    let project = ootb();
    let id = item_at(&project, "Key + Fill", 53.0);
    let item = project.items.get(id).unwrap().clone();
    let mut lights = lighting_item::LightingItem::from_data(&item.data).unwrap();
    let (lit, empty) = (lights.lanes[0].id, lighting_item::LaneId(900));
    lights.lanes.push(lighting_item::Lane::new(empty, "Nothing yet"));
    let edited = item::Item {
        data: lights.to_data(),
        ..item
    };
    let items = project
        .items
        .all()
        .iter()
        .map(|own| if own.id == id { edited.clone() } else { own.clone() });
    let project = Arc::new(ProjectState {
        items: item::Items::from_items(items),
        ..(*project).clone()
    });
    let pictures = Pictures::new();
    let whole = pictures.picture(project, id, (1, 7)).expect("a lighting item");
    let layers = [lit, empty].map(|lane| whole.layer(lane));
    assert!(layers[0].key() != whole.key() && layers[0].key() != layers[1].key());
    let lit: Vec<bool> = layers
        .iter()
        .map(|layer| {
            assert!(layer.tile(-2, 0).is_none(), "asked for");
            settled(&pictures);
            let (tile, current) = layer.tile(-2, 0).expect("made");
            assert!(current);
            tile.data.as_ref().chunks_exact(4).any(|pixel| pixel[..3].iter().any(|v| *v > 24))
        })
        .collect();
    assert_eq!(lit, [true, false]);
    assert!(whole.tile(-2, 0).is_none(), "the whole wasn't made for them");
    settled(&pictures);
}
