//! The encoder's tests, moved from old Studio's `ignition-viz` `show.rs`
//! (6985ad98f). There they wrote into the visualizer's `DmxUniverses` and
//! read back through its decoder (`resolve`); here they read the bytes
//! themselves, which is what the decoder inverted (a level of 1 is 255, a
//! half is 128). Fixtures the old tests took from the visualizer's
//! hand-written table (`channel_map_for`) come from the fixture documents
//! in `lighting-data` where one exists, or are written out as the table
//! had them. At the end, new: today's output pinned for real fixtures and
//! for the whole Norco venue, so a later change to the encoding shows.

use std::collections::{BTreeMap, HashMap};

use crate::{
    ColorWheelSlot, FixtureProfile, OutputFrame, PatchTable, Patched, Universes, VenueFixture, encode, encode_attribute,
    encode_attribute_byte, encode_values, solve_intent,
};
use fixture::{Attribute, ChanId, ChannelMap, ColorChannel, Curve};
use light_colour::color::{ColorPreference, ColorSpace, Intent, Rgb};
use patch::DmxAddress;

fn library() -> light_fixture::Library {
    let root = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(root.join("fixtures"));
    library.load_aliases(root.join("gdtf/aliases.json"));
    library
}

fn record(chan: ChanId, universe: u16, address: u16, manufacturer: &str, model: &str) -> VenueFixture {
    VenueFixture {
        chan: Some(chan),
        manufacturer: Some(manufacturer.into()),
        model: Some(model.into()),
        universe: Some(universe),
        address: Some(address),
        ..VenueFixture::default()
    }
}

fn venue_with_one(chan: ChanId, universe: u16, address: u16, manufacturer: &str, model: &str) -> PatchTable {
    let table = PatchTable::from_venue(&[record(chan, universe, address, manufacturer, model)], &library());
    assert!(
        table.by_chan(chan).is_some(),
        "{manufacturer} {model} resolves to a fixture document"
    );
    table
}

/// A table of one fixture with a hand-written map, at `universe`/`address`.
fn one_with_map(chan: ChanId, address: u16, map: ChannelMap) -> PatchTable {
    PatchTable::from_entries([(
        chan,
        Patched {
            address: DmxAddress {
                universe: 1,
                start_channel: address,
            },
            mirrors: Vec::new(),
            map: map.clone(),
            profile: FixtureProfile::from_channel_map(map),
            cell: None,
        },
    )])
}

fn colour(channel: ColorChannel) -> Attribute {
    Attribute::ColorAdd { channel }
}

/// The visualizer table's "RGBW Spot Light 6ch": dimmer, R, G, B, W, strobe.
fn rgbw_spot() -> ChannelMap {
    ChannelMap::new(
        6,
        vec![
            (0, Attribute::Dimmer),
            (1, colour(ColorChannel::Red)),
            (2, colour(ColorChannel::Green)),
            (3, colour(ColorChannel::Blue)),
            (4, colour(ColorChannel::White)),
            (5, Attribute::Strobe),
        ],
    )
}

/// The visualizer table's Uking Par: dimmer, R, G, B, strobe.
fn uking_par() -> ChannelMap {
    ChannelMap::new(
        5,
        vec![
            (0, Attribute::Dimmer),
            (1, colour(ColorChannel::Red)),
            (2, colour(ColorChannel::Green)),
            (3, colour(ColorChannel::Blue)),
            (4, Attribute::Strobe),
        ],
    )
}

fn run(table: &PatchTable, frame: &OutputFrame<'_>) -> Universes {
    let mut dmx = Universes::new();
    dmx.set_channels(encode(table, frame));
    dmx
}

fn values_only(table: &PatchTable, values: &HashMap<(ChanId, Attribute), f32>) -> Universes {
    let mut dmx = Universes::new();
    dmx.set_channels(encode_values(table, values));
    dmx
}

fn rgb_output(chan: ChanId, r: f32, g: f32, b: f32) -> HashMap<(ChanId, Attribute), f32> {
    HashMap::from([
        ((chan, colour(ColorChannel::Red)), r),
        ((chan, colour(ColorChannel::Green)), g),
        ((chan, colour(ColorChannel::Blue)), b),
    ])
}

/// A fixture's byte at its own offset of `attr`.
fn at(dmx: &Universes, table: &PatchTable, chan: ChanId, attr: &Attribute) -> u8 {
    let fixture = table.by_chan(chan).unwrap();
    let offset = fixture.map.offset_of(attr).unwrap_or_else(|| panic!("{attr:?} on {chan}"));
    dmx.byte(fixture.address.universe, fixture.address.start_channel + offset)
}

/// r[verify playback.no-merge-at-dmx] - a cue's values become their bytes
#[test]
fn a_cue_value_becomes_its_dmx_byte() {
    let table = venue_with_one(5, 1, 10, "Uking", "Par");
    let values = HashMap::from([((5, Attribute::Dimmer), 1.0), ((5, colour(ColorChannel::Red)), 0.5)]);
    let dmx = values_only(&table, &values);
    assert_eq!(at(&dmx, &table, 5, &Attribute::Dimmer), 255);
    assert_eq!(at(&dmx, &table, 5, &colour(ColorChannel::Red)), 128);
}

/// The recital's movers: four Mini Gobos eleven channels apart. Their
/// shutter (channel 7) is closed at 0..=7, so a rest of byte 0 kept them
/// dark under any dimmer until every song carried a "shutter open" clip.
/// The fixture document's `default` is the rest now.
/// r[verify playback.defaults] - a fixture document's rest byte is the floor
#[test]
fn a_mini_gobo_rests_with_its_shutter_open() {
    let records: Vec<VenueFixture> = [201, 212, 223, 234]
        .iter()
        .map(|a| record(*a, 1, u16::try_from(*a).unwrap(), "", "Mini Gobo Moving Head Light"))
        .collect();
    let table = PatchTable::from_venue(&records, &library());
    let fixture = table.by_chan(201).expect("the Mini Gobo resolves to its document");
    assert_eq!(fixture.map.footprint, 11, "the 11ch mode, from the gap");
    assert_eq!(fixture.map.offset_of(&Attribute::Strobe), Some(6), "the shutter is channel 7");
    let mut values = table.defaults();
    values.insert((201, Attribute::Dimmer), 1.0);
    let dmx = values_only(&table, &values);
    assert_eq!(at(&dmx, &table, 201, &Attribute::Strobe), 255, "rests open, not closed at 0");
    assert_eq!(dmx.byte(1, 201 + 6), 255);
    assert_eq!(at(&dmx, &table, 201, &Attribute::Dimmer), 255);
}

/// The recital's RockStrip 3 cycled colours when nothing asked it to. A
/// RockStrip 252 in its 28ch mode runs its own chases and sound programs
/// whenever channel 28 (Control) or 27 (Macro) leaves 0, so the bytes we
/// send must keep both at 0 however hard the strip is driven. They do for
/// all four strips in Room 138 (RockStrip 3 at 457: Control is DMX 484),
/// so a strip that cycles is set up differently on the unit (its mode or
/// address), and this pins our half.
#[test]
fn a_rockstrip_driven_flat_out_never_leaves_dimmer_mode() {
    let text = std::fs::read_to_string(lighting_data::root().join("data/venues/room138-cbu/fixtures.json")).unwrap();
    let records: Vec<VenueFixture> = serde_json::from_str(&text).unwrap();
    let table = PatchTable::from_venue(&records, &library());
    let mut values = table.defaults();
    for (key, value) in &mut values {
        if !matches!(key.1, Attribute::Custom(_)) {
            *value = 1.0;
        }
    }
    let dmx = values_only(&table, &values);
    for (strip, start) in [(1, 401), (2, 429), (3, 457), (4, 485)] {
        let bytes: Vec<u8> = (start..start + 28).map(|c| dmx.byte(1, c)).collect();
        assert_eq!(bytes[..24], [255; 24], "RockStrip {strip}: every section lit");
        assert_eq!(
            bytes[26..],
            [0, 0],
            "RockStrip {strip}: Macro and Control stay 0, dimmer mode: {bytes:?}"
        );
    }
}

/// A rest byte turns back into the value that writes it, through any curve.
#[test]
fn a_rest_byte_reads_back_through_its_curve() {
    let mut map = ChannelMap::new(2, vec![(0, Attribute::Strobe), (1, Attribute::Dimmer)]);
    map.curves.insert(Attribute::Strobe, Curve::Range { lo: 8, hi: 131 });
    let profile = FixtureProfile::from_channel_map(map.clone()).with_rest(&[(0, 10), (1, 200), (5, 99)]);
    for (attr, byte) in [(Attribute::Strobe, 10), (Attribute::Dimmer, 200)] {
        assert_eq!(encode_attribute_byte(&map, &attr, profile.defaults[&attr]), byte, "{attr:?}");
    }
    let below = FixtureProfile::from_channel_map(map.clone()).with_rest(&[(0, 2)]);
    assert_eq!(
        encode_attribute_byte(&map, &Attribute::Strobe, below.defaults[&Attribute::Strobe]),
        8,
        "out of the curve's reach lands on its nearest end"
    );
}

/// A bar with red, green and blue and no dimmer channel still has a
/// level: the cue's Dimmer scales the colour bytes, and zero is dark.
#[test]
fn a_fixture_with_no_dimmer_channel_takes_its_level_in_its_colour() {
    let table = venue_with_one(25, 1, 97, "", "Solena Max Bar 28 RGB");
    let red = colour(ColorChannel::Red);
    assert!(table.by_chan(25).unwrap().map.offset_of(&Attribute::Dimmer).is_none());
    for (level, want) in [(1.0_f32, 255_u8), (0.5, 128), (0.0, 0)] {
        let values = HashMap::from([((25, Attribute::Dimmer), level), ((25, red.clone()), 1.0)]);
        let dmx = values_only(&table, &values);
        assert_eq!(at(&dmx, &table, 25, &red), want, "level {level}");
    }
}

fn tower_lamp(chan: ChanId, cell: u8) -> VenueFixture {
    VenueFixture {
        cell: Some(cell),
        wired_as: "UKing ZQ01334 15ch".into(),
        ..record(chan, 1, 1, "", "CBU Tower Blinder Ring")
    }
}

/// Six lamps of one tower, each its own record on the tower's address: a
/// lamp has its own warm white and shares the level and the colour, where
/// the highest value any lamp asked for wins.
#[test]
fn the_lamps_of_one_fixture_share_its_level_and_keep_their_own_white() {
    let table = PatchTable::from_venue(&[tower_lamp(1, 1), tower_lamp(2, 2)], &library());
    let white = colour(ColorChannel::White);
    let (one, two) = (table.by_chan(1).unwrap(), table.by_chan(2).unwrap());
    assert_ne!(one.map.offset_of(&white), two.map.offset_of(&white), "each lamp has its own white");
    assert_eq!(one.map.offset_of(&Attribute::Dimmer), two.map.offset_of(&Attribute::Dimmer));
    let values = HashMap::from([
        ((1, Attribute::Dimmer), 0.2),
        ((2, Attribute::Dimmer), 0.8),
        ((2, white.clone()), 1.0),
    ]);
    let dmx = values_only(&table, &values);
    assert_eq!(at(&dmx, &table, 1, &Attribute::Dimmer), 204, "the higher level wins");
    assert_eq!(at(&dmx, &table, 2, &Attribute::Dimmer), 204);
    assert_eq!(at(&dmx, &table, 2, &white), 255);
}

/// The tower at half in red with one lamp at full level: the level byte
/// goes to full for the lamp and the red is halved to match, so each is
/// as bright as its own record said.
#[test]
fn a_towers_colour_and_a_lamps_white_keep_their_own_levels() {
    let table = PatchTable::from_venue(&[tower_lamp(41, 0), tower_lamp(3, 3)], &library());
    let values = HashMap::from([
        ((41, Attribute::Dimmer), 0.5),
        ((41, colour(ColorChannel::Red)), 1.0),
        ((3, Attribute::Dimmer), 1.0),
        ((3, colour(ColorChannel::White)), 0.0),
        ((3, colour(ColorChannel::Red)), 0.0),
    ]);
    let dmx = values_only(&table, &values);
    assert_eq!(at(&dmx, &table, 3, &Attribute::Dimmer), 255, "the lamp's full level");
    assert_eq!(
        at(&dmx, &table, 41, &colour(ColorChannel::Red)),
        128,
        "the tower's red, halved to match"
    );
}

/// A cue targeting a channel with no patch entry must not panic and
/// writes nothing.
#[test]
fn a_cue_targeting_an_unpatched_channel_is_silently_skipped() {
    let values = HashMap::from([((99, Attribute::Dimmer), 1.0)]);
    assert!(encode_values(&PatchTable::default(), &values).is_empty());
}

/// A mover with fine channels: 123.456° has to survive the trip to two
/// bytes and back to well inside a step, where one byte alone would have
/// landed 2° off.
#[test]
fn pan_and_tilt_round_trip_at_sixteen_bits_on_a_fine_channel_mover() {
    let table = venue_with_one(7, 1, 1, "Betopper", "150W LED Beam Moving Head Light");
    let map = &table.by_chan(7).unwrap().map;
    assert!(map.offset_of(&Attribute::PanFine).is_some() && map.offset_of(&Attribute::TiltFine).is_some());
    for (attr, fine, range, deg) in [
        (Attribute::Pan, Attribute::PanFine, 540.0, 123.456_f32),
        (Attribute::Tilt, Attribute::TiltFine, 270.0, -71.25),
    ] {
        let bytes = encode_attribute(map, &attr, deg);
        assert_eq!(bytes.len(), 2, "two bytes for {attr:?}");
        let byte_at = |a: &Attribute| bytes.iter().find(|(o, _)| Some(*o) == map.offset_of(a)).unwrap().1;
        let steps = u16::from_be_bytes([byte_at(&attr), byte_at(&fine)]);
        let back = (f32::from(steps) / 65535.0 - 0.5) * range;
        assert!((back - deg).abs() < 0.01, "{attr:?}: {back}");
    }
}

/// r[verify playback.no-merge-at-dmx]
#[test]
fn pan_zero_degrees_encodes_to_the_dmx_centre_byte() {
    let map = ChannelMap::new(2, vec![(0, Attribute::Pan), (1, Attribute::Tilt)]);
    assert_eq!(encode_attribute_byte(&map, &Attribute::Pan, 0.0), 128);
    assert_eq!(encode_attribute_byte(&map, &Attribute::Tilt, 0.0), 128);
}

/// r[verify color.emitter-solve] - white on an RGBW fixture lights its white emitter
/// r[verify color.cct] - the white emitter is preferred for a white
#[test]
fn white_on_an_rgbw_fixture_ends_with_white_lit() {
    let table = one_with_map(3, 1, rgbw_spot());
    let dmx = values_only(&table, &rgb_output(3, 1.0, 1.0, 1.0));
    let white = dmx.byte(1, 5);
    assert!(white > 128, "white emitter carries a white: {white}");
    let blue = dmx.byte(1, 4);
    assert!(blue < white, "RGB no longer does all the work: blue {blue}");

    // A saturated red leaves the white off. sRGB red is less saturated
    // than a red LED, so a few percent of white is the right answer.
    let dmx = values_only(&table, &rgb_output(3, 1.0, 0.0, 0.0));
    assert!(dmx.byte(1, 5) < 20, "{}", dmx.byte(1, 5));
    assert!(dmx.byte(1, 2) > 200, "{}", dmx.byte(1, 2));
}

/// r[verify color.emitter-solve] - a three-emitter par takes the triple as written
/// r[verify color.space-independent] - the same intent, rendered against three emitters instead of four
#[test]
fn white_on_a_three_emitter_par_writes_the_triple_verbatim() {
    let table = one_with_map(5, 10, uking_par());
    let dmx = values_only(&table, &rgb_output(5, 1.0, 1.0, 1.0));
    assert_eq!(dmx.byte(1, 11), 255);
    assert_eq!(dmx.byte(1, 12), 255);
    assert_eq!(dmx.byte(1, 13), 255);
    assert_eq!(dmx.byte(1, 14), 0, "strobe untouched");
}

/// r[verify color.emitter-solve] - a lone channel is a channel, not a colour
#[test]
fn a_partial_triple_is_written_as_plain_channels() {
    let table = one_with_map(3, 1, rgbw_spot());
    let values = HashMap::from([((3, colour(ColorChannel::Red)), 1.0)]);
    let dmx = values_only(&table, &values);
    assert_eq!(dmx.byte(1, 2), 255);
    assert_eq!(dmx.byte(1, 5), 0);
}

/// r[verify color.intent-to-output] - a CCT reaches the emitters as a CCT, not as a triple
#[test]
fn a_cct_intent_on_an_rgbw_par_lands_on_the_white() {
    let table = one_with_map(3, 1, rgbw_spot());
    // The frame also carries the stale RGB triple an older cue would
    // have written; the intent wins over it.
    let values = rgb_output(3, 1.0, 0.2, 0.0);
    let intents = HashMap::from([(3, Intent::Cct { kelvin: 3200.0, tint: 0.0 })]);
    let dmx = run(
        &table,
        &OutputFrame {
            values: &values,
            intents: &intents,
            parked_dmx: &BTreeMap::new(),
        },
    );
    let (r, g, b, w) = (dmx.byte(1, 2), dmx.byte(1, 3), dmx.byte(1, 4), dmx.byte(1, 5));
    assert!(w > 100, "the white emitter carries the warm white: r{r} g{g} b{b} w{w}");
    let flux = |byte: u8, ch: ColorChannel| f32::from(byte) / 255.0 * crate::typical_emitter(ch).max_lumens;
    assert!(
        flux(w, ColorChannel::White) > flux(r, ColorChannel::Red) && flux(w, ColorChannel::White) > flux(g, ColorChannel::Green),
        "white dominates in light: r{r} g{g} b{b} w{w}"
    );
    assert_eq!(b, 0, "3200 K has no blue in it");
    assert!(g > 60, "the intent, not the stale triple, set the green: g{g}");

    // Without the intent the same values are the plain triple, solved
    // as an RGB — a saturated orange, with far less white in it.
    let fallback_w = values_only(&table, &values).byte(1, 5);
    assert!(fallback_w < w / 2, "triple w{fallback_w} vs intent w{w}");
}

/// r[verify color.mix-or-wheel] - a wheel-only spot takes its nearest gel
#[test]
fn a_colour_intent_on_a_wheel_mover_selects_the_nearest_slot() {
    let table = venue_with_one(80, 1, 1, "Riukoe", "Mini Gobo Moving Head Light 11ch");
    let profile = &table.by_chan(80).unwrap().profile;
    assert_eq!(profile.color_preference, ColorPreference::Wheel);
    let slot_named = |name: &str| {
        profile
            .wheel
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
            .map(|s| s.byte)
            .unwrap()
    };
    let wheel_byte = |dmx: &Universes| {
        let fixture = table.by_chan(80).unwrap();
        let offset = fixture
            .map
            .channels
            .iter()
            .find(|(_, a)| matches!(a, Attribute::ColorWheel { .. }))
            .unwrap()
            .0;
        dmx.byte(1, 1 + offset)
    };
    let values = HashMap::from([((80, Attribute::Dimmer), 1.0)]);
    let intents = HashMap::from([(80, Intent::Rgb(Rgb::new(0.0, 0.0, 1.0)))]);
    let parked = BTreeMap::new();
    let dmx = run(
        &table,
        &OutputFrame {
            values: &values,
            intents: &intents,
            parked_dmx: &parked,
        },
    );
    assert_eq!(wheel_byte(&dmx), slot_named("blue"), "blue lands on the blue gel");
    assert_eq!(at(&dmx, &table, 80, &Attribute::Dimmer), 255, "dimmer untouched");

    // A warm white lands on a warm gel, never on the blue.
    let intents = HashMap::from([(80, Intent::Cct { kelvin: 2500.0, tint: 0.0 })]);
    let dmx = run(
        &table,
        &OutputFrame {
            values: &values,
            intents: &intents,
            parked_dmx: &parked,
        },
    );
    assert_ne!(wheel_byte(&dmx), slot_named("blue"));

    // Black is dark, whatever gel is in: no wheel has a black one. A dark
    // blue is still the blue gel at the level asked for.
    for (level, lit) in [(0.0, 0), (0.05, 128), (0.4, 255)] {
        let intents = HashMap::from([(80, Intent::Rgb(Rgb::new(0.0, 0.0, level)))]);
        let dmx = run(
            &table,
            &OutputFrame {
                values: &values,
                intents: &intents,
                parked_dmx: &parked,
            },
        );
        assert_eq!(at(&dmx, &table, 80, &Attribute::Dimmer), lit, "blue at {level}");
    }
}

/// r[verify color.mix-or-wheel] - the preference is per type, and Wheel holds the mix at white
#[test]
fn a_type_that_prefers_its_wheel_holds_the_mixing_white() {
    let map = ChannelMap::new(
        5,
        vec![
            (0, Attribute::Dimmer),
            (1, colour(ColorChannel::Red)),
            (2, colour(ColorChannel::Green)),
            (3, colour(ColorChannel::Blue)),
            (4, Attribute::ColorWheel { slot: 0 }),
        ],
    );
    let mut profile = FixtureProfile::from_channel_map(map).with_wheel(vec![
        ColorWheelSlot::xy("Open", 0, 0.313, 0.329),
        ColorWheelSlot::xy("Red", 40, 0.68, 0.31),
    ]);
    assert_eq!(profile.color_preference, ColorPreference::Mix);
    let red = Intent::Rgb(Rgb::new(1.0, 0.0, 0.0));
    let mixed = solve_intent(&profile, &red).unwrap();
    assert_eq!(mixed.wheel, None);
    assert!(mixed.emitters.unwrap()[0].1 > 0.9);

    profile.color_preference = ColorPreference::Wheel;
    let snapped = solve_intent(&profile, &red).unwrap();
    assert_eq!(snapped.wheel, Some(40));
    let levels = snapped.emitters.unwrap();
    // The fixture's own white: D65 on these three LEDs is not 1/1/1.
    assert!(levels.iter().all(|(_, v)| *v > 0.5), "mix at white: {levels:?}");
}

/// r[verify color.spaces] - the fixture's declared space changes what a triple means
#[test]
fn an_rgb_intent_is_read_in_the_fixtures_declared_space() {
    let mut profile = FixtureProfile::from_channel_map(rgbw_spot());
    let intent = Intent::Rgb(Rgb::new(0.0, 0.0, 1.0));
    let srgb = solve_intent(&profile, &intent).unwrap();
    profile.color_space = crate::DeclaredColorSpace::Known(ColorSpace::Rec2020);
    let wide = solve_intent(&profile, &intent).unwrap();
    let white = |c: &crate::encode::SolvedColor| {
        c.emitters
            .as_ref()
            .unwrap()
            .iter()
            .find(|(ch, _)| *ch == ColorChannel::White)
            .map(|(_, v)| *v)
            .unwrap()
    };
    assert!(
        white(&wide) < white(&srgb) || white(&srgb) < 0.02,
        "a Rec.2020 blue is more saturated: {wide:?} vs {srgb:?}"
    );
    assert_ne!(wide, srgb);
}

/// What a fixture has room for: up to the next address, a mirror's too, or
/// the universe's end.
#[test]
fn a_gap_ends_at_a_mirror_and_at_the_universes_end() {
    let mut first = record(1, 1, 1, "Uking", "Par");
    first.mirrors = vec![DmxAddress {
        universe: 1,
        start_channel: 101,
    }];
    let rig = [
        first,
        record(2, 1, 93, "Uking", "Par"),
        record(3, 1, 108, "Uking", "Par"),
        record(4, 2, 509, "Uking", "Par"),
        VenueFixture::default(),
    ];
    let gaps = crate::table::address_gaps(&rig);
    assert_eq!(gaps, [Some(7), Some(8), Some(405), Some(4), None]);
}

/// A record that names its fixture's mode plays in it, whatever room it has.
#[test]
fn a_record_that_names_its_mode_plays_in_it() {
    let library = library();
    let widths = |mode: &str| {
        let mut one = record(1, 1, 1, "Rockville", "ROCKSTRIP 252");
        one.mode = mode.into();
        PatchTable::from_venue(&[one], &library).by_chan(1).unwrap().map.footprint
    };
    assert_eq!((widths("7ch"), widths("3ch"), widths("")), (7, 3, 28));
}

/// r[verify files.venue.multipatch] - every mirror gets the bytes the primary gets
#[test]
fn a_multipatched_fixture_writes_every_address() {
    let mut record = record(5, 1, 10, "Uking", "Par");
    record.mirrors = vec![
        DmxAddress {
            universe: 1,
            start_channel: 200,
        },
        DmxAddress {
            universe: 3,
            start_channel: 1,
        },
    ];
    let mut table = PatchTable::from_venue(&[record], &library());
    // The old test's map: the visualizer table's five-channel par.
    let entry = table.by_chan(5).unwrap().clone();
    table = PatchTable::from_entries([(
        5,
        Patched {
            map: uking_par(),
            profile: FixtureProfile::from_channel_map(uking_par()),
            ..entry
        },
    )]);
    let mut values = rgb_output(5, 1.0, 0.5, 0.0);
    values.insert((5, Attribute::Dimmer), 0.8);
    let dmx = values_only(&table, &values);
    for (universe, start) in [(1u16, 10u16), (1, 200), (3, 1)] {
        assert_eq!(dmx.byte(universe, start), 204, "dimmer at {universe}/{start}");
        assert_eq!(dmx.byte(universe, start + 1), 255);
        assert_eq!(dmx.byte(universe, start + 2), 128);
        assert_eq!(dmx.byte(universe, start + 3), 0);
    }
}

/// r[verify files.venue.dmx-curves] - a curve on the map corrects the byte at output
#[test]
fn a_dimmer_curve_is_applied_at_encode() {
    let mut map = ChannelMap::new(1, vec![(0, Attribute::Dimmer)]);
    assert_eq!(encode_attribute(&map, &Attribute::Dimmer, 0.5), vec![(0, 128)]);
    map.curves.insert(Attribute::Dimmer, Curve::Range { lo: 16, hi: 240 });
    assert_eq!(encode_attribute(&map, &Attribute::Dimmer, 0.0), vec![(0, 16)]);
    assert_eq!(encode_attribute(&map, &Attribute::Dimmer, 1.0), vec![(0, 240)]);
    map.curves.insert(Attribute::Dimmer, Curve::Lut(vec![0, 64, 255]));
    assert_eq!(encode_attribute(&map, &Attribute::Dimmer, 0.5), vec![(0, 64)]);
    // Pan is in degrees and never goes through a curve.
    let mut pan = ChannelMap::new(1, vec![(0, Attribute::Pan)]);
    pan.curves.insert(Attribute::Pan, Curve::Range { lo: 0, hi: 1 });
    assert_eq!(encode_attribute(&pan, &Attribute::Pan, 0.0), vec![(0, 128)]);
}

/// r[verify playback.park] - a parked DMX channel is the value on the wire, after encode
#[test]
fn parked_dmx_overlays_the_encoded_frame() {
    let table = one_with_map(5, 10, uking_par());
    let values = HashMap::from([((5, Attribute::Dimmer), 1.0)]);
    let parked = BTreeMap::from([((1u16, 10u16), 7u8), ((2, 1), 99)]);
    let dmx = run(
        &table,
        &OutputFrame {
            values: &values,
            intents: &HashMap::new(),
            parked_dmx: &parked,
        },
    );
    assert_eq!(dmx.byte(1, 10), 7, "the park beats the cue's full dimmer");
    assert_eq!(dmx.byte(2, 1), 99, "a park needs no fixture at all");
}

// ── new: today's output, pinned ─────────────────────────────────────────

/// One frame every fixture gets: full, an orange, aimed off centre,
/// zoomed in a little.
fn everything(chans: impl IntoIterator<Item = ChanId>) -> HashMap<(ChanId, Attribute), f32> {
    let mut values = HashMap::new();
    for chan in chans {
        values.insert((chan, Attribute::Dimmer), 1.0);
        values.extend(rgb_output(chan, 1.0, 0.5, 0.25));
        values.insert((chan, Attribute::Pan), 90.0);
        values.insert((chan, Attribute::Tilt), -45.0);
        values.insert((chan, Attribute::Zoom), 0.25);
    }
    values
}

/// One fixture's whole footprint, as bytes.
fn footprint(dmx: &Universes, fixture: &Patched) -> Vec<u8> {
    (0..fixture.map.footprint)
        .map(|offset| dmx.byte(fixture.address.universe, fixture.address.start_channel + offset))
        .collect()
}

/// A handful of the shipped fixture documents, each alone at address 1
/// with the frame above: the bytes today's encoder writes.
#[test]
fn real_fixtures_encode_as_they_do_today() {
    let cases: &[(&str, &str, Option<u16>, &[u8])] = &[
        ("Uking", "Par", Some(8), &[255, 255, 128, 64, 0, 0, 0]),
        (
            "Betopper",
            "150W LED Beam Moving Head Light",
            None,
            &[170, 170, 85, 85, 0, 255, 0, 0, 0, 0, 0, 0],
        ),
        ("", "Solena Max Bar 28 RGB", Some(6), &[255, 128, 64, 0, 0, 0]),
        ("Rockville", "RockStrip 252", Some(7), &[255, 128, 64, 255, 0, 0, 0]),
        ("Chauvet", "SlimPAR Tri 7 IRC", Some(7), &[255, 128, 64, 0, 0, 0, 255]),
        (
            "Riukoe",
            "Mini Gobo Moving Head Light 11ch",
            None,
            &[170, 170, 85, 85, 0, 0, 0, 255, 0, 0, 0],
        ),
    ];
    let mut report = String::new();
    for (manufacturer, model, gap, want) in cases {
        let mut records = vec![record(1, 1, 1, manufacturer, model)];
        if let Some(gap) = gap {
            // A neighbour `gap` channels on, so the room says the mode.
            records.push(VenueFixture {
                chan: Some(2),
                ..record(2, 1, 1 + gap, "", "")
            });
        }
        let table = PatchTable::from_venue(&records, &library());
        let fixture = table.by_chan(1).unwrap_or_else(|| panic!("{model} resolves"));
        let dmx = values_only(&table, &everything([1]));
        let got = footprint(&dmx, fixture);
        report.push_str(&format!("{model}: {got:?}\n"));
        assert_eq!(got, *want, "{model}");
    }
    println!("{report}");
}

/// The whole Norco venue, every fixture in the frame above: a checksum of
/// every universe, and how many fixtures resolved.
#[test]
fn the_norco_venue_encodes_as_it_does_today() {
    let text = std::fs::read_to_string(lighting_data::root().join("data/venues/norco/fixtures.json")).unwrap();
    let records: Vec<VenueFixture> = serde_json::from_str(&text).unwrap();
    let table = PatchTable::from_venue(&records, &library());
    let dmx = values_only(&table, &everything(table.iter().map(|(chan, _)| chan)));
    let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
    for (universe, levels) in dmx.iter() {
        for byte in std::iter::once(universe.to_le_bytes()[0]).chain(levels.iter().copied()) {
            sum ^= u64::from(byte);
            sum = sum.wrapping_mul(0x0100_0000_01b3);
        }
    }
    println!(
        "norco: {} of {} fixtures patched, universes {:?}, checksum {sum:#018x}",
        table.len(),
        records.len(),
        table.universes()
    );
    assert_eq!(
        table.len(),
        records.iter().filter(|r| r.address().is_some()).count(),
        "every patched Norco fixture has a document"
    );
    assert_eq!((table.len(), table.universes()), (69, vec![1, 2]));
    assert_eq!(
        sum, 0x7a91_9e65_9dfd_cb0a,
        "the bytes of every Norco universe, as today's encoder writes them"
    );
}

/// Lamp 1 of a 33ch ZQ01334, as Room 138 wires its towers: the bytes it
/// gets at full level for `values`, as `(dimmer, [red, green, blue, white])`.
fn tower_33_lamp_bytes(values: &[(ColorChannel, f32)]) -> (u8, [u8; 4]) {
    let lamp = VenueFixture {
        cell: Some(1),
        wired_as: "UKing ZQ01334 33ch".into(),
        ..record(1, 1, 1, "", "CBU Tower Blinder Ring")
    };
    let table = PatchTable::from_venue(&[lamp], &library());
    let mut frame = HashMap::from([((1, Attribute::Dimmer), 1.0)]);
    for (channel, value) in values {
        frame.insert((1, colour(*channel)), *value);
    }
    let dmx = values_only(&table, &frame);
    let c = |channel| at(&dmx, &table, 1, &colour(channel));
    (
        at(&dmx, &table, 1, &Attribute::Dimmer),
        [
            c(ColorChannel::Red),
            c(ColorChannel::Green),
            c(ColorChannel::Blue),
            c(ColorChannel::White),
        ],
    )
}

/// A raw `ColorAdd White` on a tower lamp (a hit's delta), with the red,
/// green and blue every frame carries: the triple is solved onto the
/// lamp's emitters, and the raw white lands on top of that solve rather
/// than being overwritten by it (the recital show, voyager, f2941105).
#[test]
fn a_raw_white_reaches_a_lamp_whose_rgb_triple_is_solved() {
    let (_, [_, _, _, white]) = tower_33_lamp_bytes(&[
        (ColorChannel::Red, 0.0),
        (ColorChannel::Green, 0.0),
        (ColorChannel::Blue, 0.0),
        (ColorChannel::White, 1.0),
    ]);
    assert_eq!(white, 255, "the lamp's warm-white byte");
}

/// A hit's deltas (white -1, red +1, green -1, blue -1) summed onto a red
/// base go past the ends of the range: the lamp is red with its blinder
/// out, not the warm white the solver made of (2, -1, -1).
#[test]
fn a_hits_colour_deltas_past_the_range_still_solve_to_their_colour() {
    let (dimmer, rgbw) = tower_33_lamp_bytes(&[
        (ColorChannel::Red, 2.0),
        (ColorChannel::Green, -1.0),
        (ColorChannel::Blue, -1.0),
        (ColorChannel::White, -1.0),
    ]);
    assert_eq!(dimmer, 255);
    let [r, g, b, w] = rgbw;
    assert_eq!((r, b, w), (255, 0, 0), "r, g, b, w: {rgbw:?}");
    assert!(g < 32, "r, g, b, w: {rgbw:?}");
}

/// Warm White on Room 138's tree pars (red, green and blue LEDs, no white):
/// the triple written for a warm white, as any colour is sent them, not
/// the amber 3200 K's colour as light makes of three LEDs (#1149, the
/// recital pilots: #ff8532 on the pars). Open White is white.
#[test]
fn a_white_on_an_rgb_par_is_the_white_a_person_sees() {
    let table = venue_with_one(141, 1, 141, "", "36 LED Par Can");
    let profile = &table.by_chan(141).unwrap().profile;
    assert!(
        profile.emitters.as_ref().is_some_and(|e| !e.beyond_rgb()),
        "red, green and blue alone"
    );
    let values = HashMap::from([((141, Attribute::Dimmer), 1.0)]);
    let bytes = |kelvin: f32| {
        let intents = HashMap::from([(141, Intent::Cct { kelvin, tint: 0.0 })]);
        let dmx = run(
            &table,
            &OutputFrame {
                values: &values,
                intents: &intents,
                parked_dmx: &BTreeMap::new(),
            },
        );
        let c = |channel| at(&dmx, &table, 141, &colour(channel));
        [c(ColorChannel::Red), c(ColorChannel::Green), c(ColorChannel::Blue)]
    };
    // The colour those bytes make of the par's LEDs, as the stage reads it
    // (`stage_picture`'s): the light summed, its brightest channel at 1.
    let seen = |[r, g, b]: [u8; 3]| {
        let mut xyz = light_colour::color::Xyz::default();
        for (channel, byte) in [(ColorChannel::Red, r), (ColorChannel::Green, g), (ColorChannel::Blue, b)] {
            let e = crate::typical_emitter(channel);
            let one = light_colour::color::Xyy {
                x: e.x,
                y: e.y,
                luminance: e.max_lumens * f32::from(byte) / 255.0,
            }
            .to_xyz();
            xyz = light_colour::color::Xyz {
                x: xyz.x + one.x,
                y: xyz.y + one.y,
                z: xyz.z + one.z,
            };
        }
        let rgb = xyz.to_xyy().to_rgb();
        let max = rgb.red.max(rgb.green).max(rgb.blue);
        [rgb.red / max, rgb.green / max, rgb.blue / max]
    };
    let warm = bytes(3200.0);
    let [r, g, b] = seen(warm);
    assert!(
        r > 0.99 && (0.65..=0.85).contains(&g) && (0.35..=0.6).contains(&b),
        "a warm white, not amber: {warm:?} reads ({r:.2}, {g:.2}, {b:.2})"
    );
    let open = bytes(6500.0);
    let [r, g, b] = seen(open);
    assert!(r.min(g).min(b) > 0.9, "open white: {open:?} reads ({r:.2}, {g:.2}, {b:.2})");
}

/// A red hit over a red bar with no dimmer channel, at half its level: red at
/// half, not at full.
#[test]
fn colour_past_full_is_scaled_from_full() {
    let table = venue_with_one(5, 1, 1, "", "Solena Max Bar 28 RGB");
    let fixture = table.by_chan(5).expect("the bar resolves");
    assert!(fixture.map.offset_of(&Attribute::Dimmer).is_none());
    let red = Attribute::ColorAdd {
        channel: ColorChannel::Red,
    };
    let values = HashMap::from([((5, Attribute::Dimmer), 0.5), ((5, red.clone()), 2.0)]);
    let at = usize::from(fixture.map.offset_of(&red).expect("a red"));
    assert_eq!(footprint(&values_only(&table, &values), fixture)[at], 128);
}

/// A bar of 24 red, green and blue sections patched as one fixture takes a
/// colour as a small one does, on every section.
#[test]
fn a_bar_of_many_sections_takes_a_colour() {
    let three = [ColorChannel::Red, ColorChannel::Green, ColorChannel::Blue];
    let map = |sections: u16| {
        let channels = (0..sections * 3).map(|n| (n, colour(three[usize::from(n % 3)]))).collect();
        FixtureProfile::from_channel_map(ChannelMap::new(sections * 3, channels))
    };
    let red = Intent::Rgb(Rgb::new(1.0, 0.0, 0.0));
    let solved = |sections| {
        let all = solve_intent(&map(sections), &red).unwrap().emitters.unwrap();
        let of = |channel| all.iter().find(|(c, _)| *c == channel).map(|(_, v)| *v).unwrap();
        three.map(of)
    };
    let bar = solved(24);
    assert!(bar[0] > 0.9 && bar[2] < 0.1, "{bar:?}");
}
