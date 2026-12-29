//! Light that grows with what an effect does. An effect says how hard it
//! works and what it hears, [`Heat`] turns the two into one number that
//! rises at once and dies away slowly, and light drawn once stands as strong
//! as that number says: only opacities move, nothing is drawn or blurred
//! again. It has no colour of its own.
//!
//! What moves is drawn again with every reading, and so is what stands still
//! between two things that move and lie over each other. Frame takes a thing
//! that moves to be anywhere in its holder: so each light has a holder of its
//! own size, and a face draws its lights in one go, with nothing between.

use frame::document::proto::NodeId;
use frame::motion::proto::{Dynamics, Motion, Num, Target};
use frame::surface::kit::draw;
use frame::surface::widgets::Builder;

use crate::eclipse::{GLOW, at};

/// How long it takes to rise and to die away, seconds.
const RISE: f64 = 0.09;
const FALL: f64 = 0.75;
/// What there is of it without a sound, and how loud a sound has to be to
/// give the rest: from [`QUIET`] on, all of it 30 dB above.
const COLD: f64 = 0.42;
const QUIET: f64 = -38.0;
/// How loud every sound counts where less motion is wanted: the light says
/// how hard the effect is driven then, and doesn't swell with the music.
const MIDDLE: f64 = 0.5;

/// 1 where less motion is wanted, else 0.
fn less_motion() -> String {
    format!("or(param({}),0)", effect_face::host::LESS_MOTION)
}

/// How hot an effect, or one band of it, runs: 0 to 1.
#[derive(Clone, Debug)]
pub struct Heat(String);

impl Heat {
    /// Keeps count of it in `parent` under `name`: `driven` says how hard
    /// the effect is driven (an expression, 0 to 1), `heard` is the feed of
    /// what goes in, dB, and `here` holds while it counts (0 or 1).
    pub fn new(b: &mut Builder<'_>, parent: NodeId, name: &str, driven: &str, heard: &str, here: &str) -> Self {
        // `level` is 0 to 1 over -60 to 0 dB.
        let loud = format!("clamp({}*or(level({heard}),0)-{:.4},0,1)", 60.0 / 30.0, (60.0 + QUIET) / 30.0);
        let loud = format!("({loud}*(1-{0})+{MIDDLE}*{0})", less_motion());
        let input = format!("({here})*pow(clamp({driven},0,1),0.75)*({COLD}+{}*{loud})", 1.0 - COLD);
        Self::count(b, parent, name, input)
    }

    /// The hottest of several.
    pub fn hottest(b: &mut Builder<'_>, parent: NodeId, name: &str, of: &[Self]) -> Self {
        let each: Vec<String> = of.iter().map(Self::expression).collect();
        let holder = counter(b, parent);
        let motion = Motion::new(Target::None).named(name).input(format!("max({})", each.join(",")));
        push(b, holder, motion);
        Self(name.into())
    }

    fn count(b: &mut Builder<'_>, parent: NodeId, name: &str, input: String) -> Self {
        let holder = counter(b, parent);
        // With less motion it is at its place at once.
        let takes = |seconds: f64| Num::Expr(format!("{seconds}*(1-{})", less_motion()));
        let dynamics = Dynamics::Ballistic {
            attack: takes(RISE),
            release: takes(FALL),
        };
        push(b, holder, Motion::new(Target::None).named(name).input(input).dynamics(dynamics));
        Self(name.into())
    }

    /// The one counted under `name`, `{n}` in a repeated thing.
    pub fn named(name: &str) -> Self {
        Self(name.into())
    }

    fn expression(&self) -> String {
        format!("or(motion({}),0)", self.0)
    }

    /// `light` is as strong as the heat times `by`, and `more`.
    pub fn lights(&self, b: &mut Builder<'_>, light: NodeId, by: f64, more: f64) {
        push(
            b,
            light,
            Motion::new(Target::Opacity).input(format!("clamp({}*{by}+({more}),0,1)", self.expression())),
        );
    }

    /// `line` goes from the first of `colours` to the last by the heat times
    /// `by`: one line that is drawn once, not a hot one over a cold one.
    pub fn colours(&self, b: &mut Builder<'_>, line: NodeId, colours: &[&str], by: f64) {
        let colors = colours.iter().map(ToString::to_string).collect();
        let input = format!("clamp({}*{by},0,1)", self.expression());
        push(b, line, Motion::new(Target::Stroke { colors }).input(input));
    }

    /// Light round a disc at `at_`: from `inner` on out to `outer`, `stops`
    /// along the way (colour and strength), as strong as [`Self::lights`]
    /// says.
    pub fn halo(
        &self,
        b: &mut Builder<'_>,
        parent: NodeId,
        (x, y): (f64, f64),
        (inner, outer): (f64, f64),
        stops: &[(f64, &str, f64)],
        (by, more): (f64, f64),
    ) -> NodeId {
        let paint: Vec<(f64, String)> = stops
            .iter()
            .map(|(u, colour, strength)| ((inner + u * (outer - inner)) / outer, at(colour, strength * GLOW)))
            .collect();
        let paint: Vec<(f64, &str)> = paint.iter().map(|(u, colour)| (*u, colour.as_str())).collect();
        let own = draw::frame("glow", x - outer, y - outer, 2.0 * outer, 2.0 * outer);
        let own = b.add(parent, own);
        let light = b.add(own, draw::circle("light", outer, outer, outer, draw::radial(&paint)));
        self.lights(b, light, by, more);
        light
    }
}

/// A node to count in, that shows nothing.
fn counter(b: &mut Builder<'_>, parent: NodeId) -> NodeId {
    let own = b.add(parent, draw::frame("heat", 0.0, 0.0, 1.0, 1.0));
    b.add(own, draw::frame("count", 0.0, 0.0, 1.0, 1.0))
}

/// `node` moves as `motion` says.
pub fn push(b: &mut Builder<'_>, node: NodeId, motion: Motion) {
    if let Some(n) = b.scene.node_mut(node) {
        n.motion.push(motion);
    }
}
