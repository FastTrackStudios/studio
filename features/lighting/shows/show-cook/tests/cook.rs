//! What the cook does with the rest of a show: the whole tempo map as the
//! cue engine reads it, and a lighting item's preset clips.

use std::collections::BTreeMap;

use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ColorChannel};
use item::{Item, ItemId};
use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem, PresetKind};
use palette::Target;
use show_cook::Stage;
use show_cook::items::{ItemsCook, frame};
use tempo_map::{BarPosition, TempoMap, TempoPoint, TimeSignature};
use time::SampleRate;

const RATE: SampleRate = SampleRate::constant(48_000);

/// Every bar is where the project's map puts it, in the cue engine's map
/// made from it: through a tempo change and a meter change on a bar line.
/// (A meter change part-way through a bar starts a new bar in the project's
/// map; the cue engine's has no way to say that, and counts on.)
#[test]
fn the_cue_engines_tempo_map_is_the_projects_whole_map() {
    // Bar 3: four beats at 120 (2 s), then four at 90.
    let mut three = TempoPoint::new(2.0 + 8.0 / 3.0, 100.0);
    three.signature = Some(TimeSignature::new(3, 4));
    let project = TempoMap::from_points(120.0, TimeSignature::COMMON, [TempoPoint::new(2.0, 90.0), three]);
    let song = show_cook::list::song_tempo(&project);
    assert_eq!(song.points().len(), 3, "the start, the tempo change, the meter change");
    for bar in 1..=16 {
        let want = project
            .seconds_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0;
        let got = song.seconds_at(show::Bars::bar(u32::try_from(bar).unwrap()));
        assert!((want - got).abs() < 1e-6, "bar {bar}: {want} s, the cue engine says {got} s");
    }
}

fn one_par() -> Stage {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
    let record = VenueFixture {
        chan: Some(1),
        manufacturer: Some("Uking".into()),
        model: Some("Par".into()),
        universe: Some(1),
        address: Some(1),
        ..VenueFixture::default()
    };
    let table = PatchTable::from_venue(&[record], &library);
    let mut stage = Stage {
        defaults: table.defaults(),
        table,
        ..Stage::default()
    };
    stage.palettes = serde_json::from_str(r#"{"colors": [{"name": "Deep Blue", "red": 0.0, "green": 0.0, "blue": 1.0}]}"#).unwrap();
    stage.beams = BTreeMap::from([(
        "Flicker".to_string(),
        serde_json::from_str(r#"{"values": [["Strobe", 0.5]]}"#).unwrap(),
    )]);
    stage
}

/// An item with one clip of `content` for its whole length, on fixture 1.
fn preset(content: ClipContent) -> Item {
    let lane = LaneId(1);
    LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Fixtures(vec![1])),
            ..Lane::new(lane, "Wash")
        }],
        ..LightingItem::default()
    }
    .apply(&Edit::AddClip {
        clip: Clip::new(ClipId(1), lane, 0.0, 8.0, content),
    })
    .unwrap()
    .item(ItemId(1), track::TrackId(1), 0.0, 4.0)
}

fn bytes(stage: &Stage, item: &Item) -> [u8; 512] {
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let lists = BTreeMap::new();
    let read = LightingItem::from_data(&item.data).unwrap();
    let cook = ItemsCook {
        stage,
        lists: &lists,
        tempo: &tempo,
        rate: RATE,
        hz: 40,
    };
    let state = frame(cook, &[(item, read)], 20, &mut show_cook::stage::default_speeds());
    *state.universe(1).unwrap()
}

#[test]
fn a_colour_preset_clip_colours_its_fixtures_and_a_beam_preset_sets_its_values() {
    let stage = one_par();
    let map = &stage.table.by_chan(1).unwrap().map;
    let at = |bytes: &[u8; 512], attr: Attribute| bytes[usize::from(map.offset_of(&attr).unwrap())];
    let blue = bytes(
        &stage,
        &preset(ClipContent::Preset {
            kind: PresetKind::Colour,
            name: "Deep Blue".into(),
            palettes: Default::default(),
        }),
    );
    assert!(
        at(
            &blue,
            Attribute::ColorAdd {
                channel: ColorChannel::Blue
            }
        ) > 200,
        "{blue:?}"
    );
    assert!(
        at(
            &blue,
            Attribute::ColorAdd {
                channel: ColorChannel::Red
            }
        ) < 20
    );
    let flicker = bytes(
        &stage,
        &preset(ClipContent::Preset {
            kind: PresetKind::Beam,
            name: "Flicker".into(),
            palettes: Default::default(),
        }),
    );
    assert_eq!(at(&flicker, Attribute::Strobe), 128);
    let unknown = bytes(
        &stage,
        &preset(ClipContent::Preset {
            kind: PresetKind::Beam,
            name: "Nowhere".into(),
            palettes: Default::default(),
        }),
    );
    assert_eq!(
        at(&unknown, Attribute::Strobe),
        0,
        "a preset the library hasn't contributes nothing"
    );
}
