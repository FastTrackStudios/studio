//! The colour the viewer draws is the colour the engine sent: Out of the
//! Black's golden chorus frame, delivered as the sACN listener receives
//! it, through Room 138's patch the way `resolve_live_dmx` reads it.

use stage_viz::{DmxUniverses, ResolvedAttributes, Venue};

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
    let patch = venue
        .patch()
        .by_chan(chan)
        .unwrap_or_else(|| panic!("chan {chan} is patched"));
    dmx.resolve_patch(patch)
}

fn assert_near(chan: u32, what: &str, got: f32, want: f32) {
    assert!(
        (got - want).abs() < 0.02,
        "chan {chan}: {what} is {got:.3}, the frame says {want:.3}"
    );
}

fn assert_rgb(venue: &Venue, dmx: &DmxUniverses, chan: u32, dimmer: u8, rgb: [u8; 3]) {
    let r = resolved(venue, dmx, chan);
    assert_near(chan, "dimmer", r.dimmer, f32::from(dimmer) / 255.0);
    for (i, name) in ["red", "green", "blue"].into_iter().enumerate() {
        assert_near(chan, name, r.color[i], f32::from(rgb[i]) / 255.0);
    }
}

/// The amber tree pars: dimmer 153 (0.6), RGB 255/135/15 (1.0, 0.53, 0.06).
#[test]
fn the_chorus_tree_pars_read_amber() {
    let (venue, dmx) = (room138(), chorus());
    for chan in [27, 28, 31, 34] {
        assert_rgb(&venue, &dmx, chan, 153, [255, 135, 15]);
    }
}

/// The warm-white tree pars: dimmer 204, RGB 255/229/111.
#[test]
fn the_chorus_singer_pars_read_warm_white() {
    let (venue, dmx) = (room138(), chorus());
    for chan in [29, 30, 32, 33] {
        assert_rgb(&venue, &dmx, chan, 204, [255, 229, 111]);
    }
}

/// The movers' wheel byte 87 is the yellow slot (80-95), drawn in the
/// slot's colour at dimmer 191.
#[test]
fn the_chorus_movers_take_their_wheel_slot_colour() {
    let (venue, dmx) = (room138(), chorus());
    for chan in 35..=38 {
        let patch = venue.patch().by_chan(chan).unwrap();
        let slot = patch
            .profile
            .wheel
            .iter()
            .find(|s| s.byte == 87)
            .unwrap_or_else(|| panic!("chan {chan}: a wheel slot centred on 87"));
        assert_eq!(slot.name, "yellow", "chan {chan}: byte 87 is the yellow gel");
        let r = resolved(&venue, &dmx, chan);
        assert_near(chan, "dimmer", r.dimmer, 191.0 / 255.0);
        assert!(r.has_color, "chan {chan}: the wheel colours the beam");
        let [red, green, blue] = r.color;
        assert!(
            red > 0.9 && green > 0.6 && blue < 0.3,
            "chan {chan}: the yellow gel draws yellow, got {:?}",
            r.color
        );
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
