//! The library Studio ships, in the binary: an installed Studio (no
//! checkout to read them from) has the same files. A user folder laid
//! over it ([`crate::folder::Watch`]) replaces any of them by name.
//!
//! The files are in `library/`; this list is every one of them, sorted
//! (the `every_shipped_file_is_listed` test holds it to the folder).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use light_show::Recipe;
use light_show::profile::{Bundle, EffectNote};

use crate::Library;

/// What the shipped library holds, read once: plain data, shared.
struct Shipped {
    recipes: BTreeMap<String, Recipe>,
    notes: BTreeMap<String, EffectNote>,
    bundles: BTreeMap<String, Bundle>,
}

fn shipped() -> &'static Shipped {
    // layout:allow(static) the shipped files are in the binary and never change: read once, like an include_str!
    static SHIPPED: OnceLock<Shipped> = OnceLock::new();
    SHIPPED.get_or_init(|| {
        let library = Library::shipped();
        Shipped {
            recipes: library.recipes(),
            notes: library.notes(),
            bundles: library.bundles().unwrap_or_default(),
        }
    })
}

/// The shipped effects' recipes, by name: a profile's `effects`.
#[must_use]
pub fn recipes() -> BTreeMap<String, Recipe> {
    shipped().recipes.clone()
}

/// The shipped effects' family and note, by name.
#[must_use]
pub fn notes() -> BTreeMap<String, EffectNote> {
    shipped().notes.clone()
}

/// The shipped bundles, by name.
#[must_use]
pub fn bundles() -> BTreeMap<String, Bundle> {
    shipped().bundles.clone()
}

/// The families the shipped effects are filed under, each once.
#[must_use]
pub fn families() -> std::collections::BTreeSet<String> {
    shipped().notes.values().map(|n| n.family.clone()).collect()
}

/// Every shipped file: its name and its text.
pub const FILES: &[(&str, &str)] = &[
    ("_bundles.luau", include_str!("../library/_bundles.luau")),
    ("_prelude.luau", include_str!("../library/_prelude.luau")),
    ("alternate.luau", include_str!("../library/alternate.luau")),
    ("audience-sweep.luau", include_str!("../library/audience-sweep.luau")),
    ("back-breathe.luau", include_str!("../library/back-breathe.luau")),
    ("ballyhoo.luau", include_str!("../library/ballyhoo.luau")),
    ("bar-sparkle.luau", include_str!("../library/bar-sparkle.luau")),
    ("bar-tick.luau", include_str!("../library/bar-tick.luau")),
    ("beat-pulse.luau", include_str!("../library/beat-pulse.luau")),
    ("blinder-chase.luau", include_str!("../library/blinder-chase.luau")),
    ("blinder-hit.luau", include_str!("../library/blinder-hit.luau")),
    ("block-2.luau", include_str!("../library/block-2.luau")),
    ("bounce.luau", include_str!("../library/bounce.luau")),
    ("breathe.luau", include_str!("../library/breathe.luau")),
    ("build.luau", include_str!("../library/build.luau")),
    ("bump.luau", include_str!("../library/bump.luau")),
    ("can-can.luau", include_str!("../library/can-can.luau")),
    ("candle.luau", include_str!("../library/candle.luau")),
    ("centre-burst.luau", include_str!("../library/centre-burst.luau")),
    ("chase-eighths.luau", include_str!("../library/chase-eighths.luau")),
    ("chase.luau", include_str!("../library/chase.luau")),
    ("circle-breathe.luau", include_str!("../library/circle-breathe.luau")),
    ("circle-tight.luau", include_str!("../library/circle-tight.luau")),
    ("circle.luau", include_str!("../library/circle.luau")),
    ("cold-chase.luau", include_str!("../library/cold-chase.luau")),
    ("colour-ballyhoo.luau", include_str!("../library/colour-ballyhoo.luau")),
    ("colour-bump.luau", include_str!("../library/colour-bump.luau")),
    ("colour-cycle.luau", include_str!("../library/colour-cycle.luau")),
    ("colour-fire.luau", include_str!("../library/colour-fire.luau")),
    ("colour-sparkle.luau", include_str!("../library/colour-sparkle.luau")),
    ("colour-stripes.luau", include_str!("../library/colour-stripes.luau")),
    ("colour-wipe.luau", include_str!("../library/colour-wipe.luau")),
    ("comet.luau", include_str!("../library/comet.luau")),
    ("counter-circle.luau", include_str!("../library/counter-circle.luau")),
    ("cross.luau", include_str!("../library/cross.luau")),
    ("cyc-wave.luau", include_str!("../library/cyc-wave.luau")),
    ("dark-chase.luau", include_str!("../library/dark-chase.luau")),
    ("dark-sparkle.luau", include_str!("../library/dark-sparkle.luau")),
    ("defocus-wave.luau", include_str!("../library/defocus-wave.luau")),
    ("dissolve.luau", include_str!("../library/dissolve.luau")),
    ("drain-and-hold.luau", include_str!("../library/drain-and-hold.luau")),
    ("drain.luau", include_str!("../library/drain.luau")),
    ("drum-ring.luau", include_str!("../library/drum-ring.luau")),
    ("dual-scanner.luau", include_str!("../library/dual-scanner.luau")),
    ("edge-fade.luau", include_str!("../library/edge-fade.luau")),
    ("figure-eight.luau", include_str!("../library/figure-eight.luau")),
    ("fill-and-hold.luau", include_str!("../library/fill-and-hold.luau")),
    ("fire-flicker.luau", include_str!("../library/fire-flicker.luau")),
    ("floor-eight.luau", include_str!("../library/floor-eight.luau")),
    ("fly-in.luau", include_str!("../library/fly-in.luau")),
    ("fly-out.luau", include_str!("../library/fly-out.luau")),
    ("focus-breathe.luau", include_str!("../library/focus-breathe.luau")),
    ("gobo-shake.luau", include_str!("../library/gobo-shake.luau")),
    ("gobo-step.luau", include_str!("../library/gobo-step.luau")),
    ("head-bang.luau", include_str!("../library/head-bang.luau")),
    ("heartbeat.luau", include_str!("../library/heartbeat.luau")),
    ("hue-rock.luau", include_str!("../library/hue-rock.luau")),
    ("interleave-4.luau", include_str!("../library/interleave-4.luau")),
    ("iris-chase.luau", include_str!("../library/iris-chase.luau")),
    ("iris-pulse.luau", include_str!("../library/iris-pulse.luau")),
    ("lift-off.luau", include_str!("../library/lift-off.luau")),
    ("lightning-strike.luau", include_str!("../library/lightning-strike.luau")),
    ("lightning.luau", include_str!("../library/lightning.luau")),
    ("meteor.luau", include_str!("../library/meteor.luau")),
    ("mirror-chase-in.luau", include_str!("../library/mirror-chase-in.luau")),
    ("mirror-chase-out.luau", include_str!("../library/mirror-chase-out.luau")),
    ("negative-flash.luau", include_str!("../library/negative-flash.luau")),
    ("nod.luau", include_str!("../library/nod.luau")),
    ("offset-breathe.luau", include_str!("../library/offset-breathe.luau")),
    ("open-out.luau", include_str!("../library/open-out.luau")),
    ("pair-chase.luau", include_str!("../library/pair-chase.luau")),
    ("pan-dim.luau", include_str!("../library/pan-dim.luau")),
    ("pan-fan.luau", include_str!("../library/pan-fan.luau")),
    ("pan-sweep.luau", include_str!("../library/pan-sweep.luau")),
    ("pan-wave.luau", include_str!("../library/pan-wave.luau")),
    ("paparazzi.luau", include_str!("../library/paparazzi.luau")),
    ("phaser-chase.luau", include_str!("../library/phaser-chase.luau")),
    ("pulse.luau", include_str!("../library/pulse.luau")),
    ("quarter-chase.luau", include_str!("../library/quarter-chase.luau")),
    ("rainbow-scroll.luau", include_str!("../library/rainbow-scroll.luau")),
    ("rainbow.luau", include_str!("../library/rainbow.luau")),
    ("ramp-pulse.luau", include_str!("../library/ramp-pulse.luau")),
    ("random-jump.luau", include_str!("../library/random-jump.luau")),
    ("random-strobe-pops.luau", include_str!("../library/random-strobe-pops.luau")),
    ("random-strobe.luau", include_str!("../library/random-strobe.luau")),
    ("rig-build.luau", include_str!("../library/rig-build.luau")),
    ("rig-chase.luau", include_str!("../library/rig-chase.luau")),
    ("room-circle.luau", include_str!("../library/room-circle.luau")),
    ("room-sweep.luau", include_str!("../library/room-sweep.luau")),
    ("running-sines.luau", include_str!("../library/running-sines.luau")),
    ("saturation-breathe.luau", include_str!("../library/saturation-breathe.luau")),
    ("saw-wave.luau", include_str!("../library/saw-wave.luau")),
    ("scanner.luau", include_str!("../library/scanner.luau")),
    ("scissor.luau", include_str!("../library/scissor.luau")),
    ("see-saw.luau", include_str!("../library/see-saw.luau")),
    ("shimmer.luau", include_str!("../library/shimmer.luau")),
    ("shuffle.luau", include_str!("../library/shuffle.luau")),
    ("snake.luau", include_str!("../library/snake.luau")),
    ("sparkle.luau", include_str!("../library/sparkle.luau")),
    ("spiral.luau", include_str!("../library/spiral.luau")),
    ("split-swap.luau", include_str!("../library/split-swap.luau")),
    ("square-path.luau", include_str!("../library/square-path.luau")),
    ("stab.luau", include_str!("../library/stab.luau")),
    ("strip-chase.luau", include_str!("../library/strip-chase.luau")),
    ("strip-drain.luau", include_str!("../library/strip-drain.luau")),
    ("strip-fill.luau", include_str!("../library/strip-fill.luau")),
    ("strip-strobe.luau", include_str!("../library/strip-strobe.luau")),
    ("strip-twinkle.luau", include_str!("../library/strip-twinkle.luau")),
    ("strobe-bed.luau", include_str!("../library/strobe-bed.luau")),
    ("strobe-burst.luau", include_str!("../library/strobe-burst.luau")),
    ("strobe-chase.luau", include_str!("../library/strobe-chase.luau")),
    ("strobe-riser.luau", include_str!("../library/strobe-riser.luau")),
    ("strobe.luau", include_str!("../library/strobe.luau")),
    ("sway.luau", include_str!("../library/sway.luau")),
    ("tap-ballyhoo.luau", include_str!("../library/tap-ballyhoo.luau")),
    ("tap-chase.luau", include_str!("../library/tap-chase.luau")),
    ("tap-circle.luau", include_str!("../library/tap-circle.luau")),
    ("tap-pulse.luau", include_str!("../library/tap-pulse.luau")),
    ("tap-two-colour.luau", include_str!("../library/tap-two-colour.luau")),
    ("three-colour-chase.luau", include_str!("../library/three-colour-chase.luau")),
    ("tilt-bounce.luau", include_str!("../library/tilt-bounce.luau")),
    ("tilt-dim.luau", include_str!("../library/tilt-dim.luau")),
    ("tilt-fan.luau", include_str!("../library/tilt-fan.luau")),
    ("tilt-ripple.luau", include_str!("../library/tilt-ripple.luau")),
    ("tilt-wave.luau", include_str!("../library/tilt-wave.luau")),
    ("tri-wipe.luau", include_str!("../library/tri-wipe.luau")),
    ("tv-flicker.luau", include_str!("../library/tv-flicker.luau")),
    ("two-colour-chase.luau", include_str!("../library/two-colour-chase.luau")),
    ("two-colour-fade.luau", include_str!("../library/two-colour-fade.luau")),
    ("wall-bands.luau", include_str!("../library/wall-bands.luau")),
    ("wall-rain-heavy.luau", include_str!("../library/wall-rain-heavy.luau")),
    ("wall-rain.luau", include_str!("../library/wall-rain.luau")),
    ("wall-snake-climb.luau", include_str!("../library/wall-snake-climb.luau")),
    ("wall-snake-fast.luau", include_str!("../library/wall-snake-fast.luau")),
    ("wall-snake.luau", include_str!("../library/wall-snake.luau")),
    ("wall-sparkle.luau", include_str!("../library/wall-sparkle.luau")),
    ("wall-sweep.luau", include_str!("../library/wall-sweep.luau")),
    ("wall-wipe.luau", include_str!("../library/wall-wipe.luau")),
    ("warm-chase.luau", include_str!("../library/warm-chase.luau")),
    ("warm-cool-split.luau", include_str!("../library/warm-cool-split.luau")),
    ("wave.luau", include_str!("../library/wave.luau")),
    ("white-out.luau", include_str!("../library/white-out.luau")),
    ("white-pop.luau", include_str!("../library/white-pop.luau")),
    ("windmill.luau", include_str!("../library/windmill.luau")),
    ("wings-2.luau", include_str!("../library/wings-2.luau")),
    ("zoom-pulse.luau", include_str!("../library/zoom-pulse.luau")),
    ("zoom-snap.luau", include_str!("../library/zoom-snap.luau")),
    ("zoom-wave.luau", include_str!("../library/zoom-wave.luau")),
];
