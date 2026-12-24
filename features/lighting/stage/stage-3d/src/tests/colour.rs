//! The colour the viewer draws is the colour the engine sent: Out of the
//! Black's golden chorus frame, delivered as the sACN listener receives
//! it, through Room 138's patch the way `resolve_live_dmx` reads it.

use crate::{DmxUniverses, ResolvedAttributes, Venue};

/// Frame 2000 of the golden, 40 a second: the chorus at audio 50 s.
const CHORUS: usize = 2000;

fn room138() -> Venue {
    Venue::load(lighting_data::root().join("data/venues/room138-cbu")).unwrap()
}

/// The chorus frame as it arrives over sACN: the `sacn` crate hands the
/// listener the packet's property values, the start code (0) and then
/// the 512 slots.
fn chorus() -> DmxUniverses {
    let path = lighting_data::root().join("data/goldens/out-of-the-black.frames.zz");
    let golden = light_frames::Golden::read(&path, 40, &[1]).unwrap();
    let mut values = vec![0u8];
    values.extend_from_slice(golden.universe(CHORUS, 1).unwrap());
    let dmx = DmxUniverses::new();
    dmx.write_sacn(1, &values);
    dmx
}

/// What the viewer resolves for console channel `chan`.
fn resolved(venue: &Venue, dmx: &DmxUniverses, chan: u32) -> ResolvedAttributes {
    let patch = venue.patch().by_chan(chan).unwrap_or_else(|| panic!("chan {chan} is patched"));
    dmx.resolve_patch(patch)
}

fn assert_near(chan: u32, what: &str, got: f32, want: f32) {
    assert!(
        (got - want).abs() < 0.02,
        "chan {chan}: {what} is {got:.3}, the frame says {want:.3}"
    );
}

#[allow(dead_code, reason = "a helper beside assert_near, for the checks that read a colour mix")]
fn assert_rgb(venue: &Venue, dmx: &DmxUniverses, chan: u32, dimmer: u8, rgb: [u8; 3]) {
    let r = resolved(venue, dmx, chan);
    assert_near(chan, "dimmer", r.dimmer, f32::from(dimmer) / 255.0);
    for (i, name) in ["red", "green", "blue"].into_iter().enumerate() {
        assert_near(chan, name, r.color[i], f32::from(rgb[i]) / 255.0);
    }
}

/// The frame's bytes for `chan`'s `attr`, 0 to 1.
fn byte(venue: &Venue, dmx: &DmxUniverses, chan: u32, attr: &fixture::Attribute) -> f32 {
    let patch = venue.patch().by_chan(chan).unwrap();
    let offset = patch.map.offset_of(attr).unwrap_or_else(|| panic!("chan {chan} has {attr:?}"));
    let universe = dmx.snapshot()[&patch.address.universe];
    let at = usize::from(patch.address.start_channel - 1 + offset);
    f32::from(universe[at]) / 255.0
}

/// Every tree par draws the level and colour its bytes say; in the
/// recital show's chorus they're a split, not one colour (voyager
/// f2941105: all eight pars are colour, a Fire split on the big moments).
#[test]
fn the_chorus_tree_pars_draw_their_own_split() {
    use fixture::{Attribute, ColorChannel};
    let (venue, dmx) = (room138(), chorus());
    let mut colours = Vec::new();
    for chan in 27..=34 {
        let r = resolved(&venue, &dmx, chan);
        assert_near(chan, "dimmer", r.dimmer, byte(&venue, &dmx, chan, &Attribute::Dimmer));
        for (i, (name, channel)) in [
            ("red", ColorChannel::Red),
            ("green", ColorChannel::Green),
            ("blue", ColorChannel::Blue),
        ]
        .into_iter()
        .enumerate()
        {
            assert_near(chan, name, r.color[i], byte(&venue, &dmx, chan, &Attribute::ColorAdd { channel }));
        }
        colours.push(r.color.map(|c| (c * 255.0).round() as u8));
    }
    colours.sort_unstable();
    colours.dedup();
    assert!(colours.len() > 1, "the chorus's tree pars are a split: {colours:?}");
}

/// The movers draw the gel their wheel byte names, at their level.
#[test]
fn the_chorus_movers_take_their_wheel_slot_colour() {
    use fixture::Attribute;
    let (venue, dmx) = (room138(), chorus());
    for chan in 35..=38 {
        let patch = venue.patch().by_chan(chan).unwrap();
        let wheel = byte(&venue, &dmx, chan, &Attribute::ColorWheel { slot: 0 });
        let gel = patch
            .profile
            .wheel_colour((wheel * 255.0).round() as u8)
            .unwrap_or_else(|| panic!("chan {chan}: the wheel byte is a slot"));
        let r = resolved(&venue, &dmx, chan);
        assert_near(chan, "dimmer", r.dimmer, byte(&venue, &dmx, chan, &Attribute::Dimmer));
        assert!(r.has_color, "chan {chan}: the wheel colours the beam");
        #[expect(clippy::needless_range_loop, reason = "i picks the same channel of the beam and of the gel")]
        for i in 0..3 {
            assert_near(chan, "the gel", r.color[i], gel[i]);
        }
    }
}

/// A packet with another start code (E1.31 per-address priority, 0xDD)
/// carries no levels and leaves the frame as it was.
#[test]
fn an_sacn_packet_with_another_start_code_is_not_levels() {
    let dmx = chorus();
    let before = dmx.snapshot();
    let mut priorities = vec![0xDDu8];
    priorities.extend([100u8; 512]);
    dmx.write_sacn(1, &priorities);
    assert_eq!(dmx.snapshot(), before);
}

/// Room 138 defines no colours of its own; it takes the profile's.
#[test]
fn the_venue_inherits_its_profiles_colours() {
    let venue = room138();
    for name in ["Open White", "Warm White"] {
        assert!(
            venue.palettes.colors.iter().any(|c| c.name == name),
            "{name} comes from profiles/ignition.ig-profile"
        );
    }
}

/// A Mini Gobo's shutter (channel 7) is closed at 0, open at 8-15 and at
/// 248-255, and strobes at 16-131. The preview read "zero is open, more
/// is strobing", so the recital's movers resting open at 255 flashed on
/// screen while they burned steady in the room.
#[test]
fn a_mini_gobo_shutter_reads_its_own_chart() {
    use light_fixture::Shutter;
    let venue = room138();
    let shutter_at = |byte: u8| {
        let mut universe = [0u8; 512];
        universe[200 + 6] = byte;
        universe[200 + 7] = 255;
        let dmx = DmxUniverses::new();
        dmx.write_universe(1, &universe);
        resolved(&venue, &dmx, 35).shutter
    };
    assert_eq!(shutter_at(255), Shutter::Open, "255 is open, not the fastest strobe");
    assert_eq!(shutter_at(10), Shutter::Open);
    assert_eq!(shutter_at(0), Shutter::Closed, "0 is closed, not open");
    assert!(matches!(shutter_at(70), Shutter::Strobe { .. }));
    assert!(shutter_at(255).lit_at(0.37) && !shutter_at(0).lit_at(0.37));
}
