//! The cabinet in Eclipse: which one is loaded, large, to choose another,
//! and what it does to every frequency, in light, at the level it comes
//! out: that is pulled in the picture or turned.

use frame::document::proto::NodeId;
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, CurveInput, EntryId, InputSource, PlotRange};
use frame::surface::widgets::Builder;

use crate::eclipse::{self, Screen, Theme, at, number};
use crate::eclipse_amp::{MIDDLE_LINES, file};
use crate::eclipse_deck::{Deck, Room, finish, ground};
use crate::eclipse_levels::{Drawing, Levels, one_row};
use crate::eclipse_menu::Above;
use crate::eclipse_sound::Sound;
use crate::kit::Sheet;
use crate::{Drawn, Pro, ProFile};

/// A cabinet, a room, a microphone: a warm grey.
pub(crate) const LOOK: Theme = Theme {
    light: "#cdb9a0",
    pale: "#f2e8da",
    ..Theme::NEUTRAL
};

const NS: &str = "cab";
const POWER: &str = "cab/on";
/// As far as a frequency falls in the picture, and as far as the level
/// lifts it, dB.
const DEEP: f64 = 48.0;
const HIGHEST: f64 = 24.0;
const MARKS: [f64; 6] = [24.0, 12.0, 0.0, -12.0, -24.0, -36.0];
/// What is drawn of it, Hz.
const LOW: f64 = 30.0;
const HIGH: f64 = 16_000.0;

/// The cabinet's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn cab() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, amp_sim::cab::parameters());
        let mut scene = plugin_faces::face::canvas("Cabinet", |b, root| build(b, one_row(Room::new(screen)), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.cab.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "cab",
        name: "Cabinet",
        description: "Every part of the cabinet: its recorded response, what that does to every frequency, and how loud it comes out.",
        schema: effect_schemas::CAB_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), crate::eclipse_strip::response(LOOK)],
        phone: None,
        controls: sheet.controls,
        views: sheet.views,
        meters: [("response", "spectrum_response"), ("out", "output")]
            .map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string()))
            .into(),
        files: vec![ProFile {
            key: format!("{NS}/choose"),
            label: "Cabinet",
            accepts: &["wav"],
            state: None,
        }],
        power: Some(POWER.into()),
    }
}

/// The scale of a room: [`HIGHEST`] over 0 dB, [`DEEP`] under it.
fn scaled(room: Room) -> Levels {
    let top = room.head + 26.0;
    let tall = (room.bottom - top) * DEEP / (DEEP + HIGHEST);
    Levels {
        look: LOOK,
        ns: NS,
        room,
        zero: room.bottom - tall,
        tall,
        span: DEEP,
        zoom: None,
    }
}

/// The response at its level, `size` large, 0 dB in the middle.
pub(crate) fn drawing(size: (f64, f64)) -> Drawing {
    Drawing {
        provider: "cab.response",
        inputs: vec![
            CurveInput::param("level", format!("{NS}/{}", amp_sim::cab::id::LEVEL)),
            CurveInput {
                name: "response".into(),
                source: InputSource::Feed {
                    id: EntryId::new(format!("{NS}/response")),
                },
            },
        ],
        x: Axis::Log { f_min: LOW, f_max: HIGH },
        y: PlotRange::linear(-DEEP, DEEP),
        size,
    }
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    let levels = scaled(g);
    let sound = Sound {
        levels: &levels,
        from: 0.0,
        low: LOW,
        high: HIGH,
    };
    ground(b, LOOK, g, root);
    levels.lines(b, root, &MARKS);
    sound.lines(b, root, &MIDDLE_LINES);
    levels.scale(b, root, &MARKS);

    // It moves with the level alone; the meters beside it with the sound.
    let window = levels.window(b, root, 0.0, g.bottom);
    let size = (g.right + 2.0, levels.tall * 2.0);
    let plot = b.add(
        window,
        draw::frame("response", 0.0, levels.zero - g.head - levels.tall, size.0, size.1),
    );
    let drawing = drawing(size);
    let light = |alpha: f64| at(LOOK.light, alpha);
    let body = draw::linear(180.0, &[(0.0, &light(0.5)), (0.5, &light(0.3)), (1.0, &light(0.02))]);
    drawing.body(b, plot, "response", -1000.0, body);
    let holder = b.add(plot, draw::frame("line", 0.0, 0.0, size.0, size.1));
    let lit = levels.lit(b, holder, size, (4.8, 3.0, 1.0), 1.5);
    drawing.traced(b, holder, "response", lit);
    sound.output(b, root, "out");
    let above = Above {
        root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
        on: g.on,
    };
    let mut deck = Deck {
        look: LOOK,
        room: g,
        sheet,
        above,
    };
    deck.dark(b, root);

    // And what stands still over it.
    levels.threshold(b, root, (amp_sim::cab::id::LEVEL, "Level"), 0.0);
    let (wide, tall) = (g.on.pick(400.0, 480.0), g.on.pick(56.0, 68.0));
    let place = ((g.right - wide) / 2.0, g.head + g.on.pick(24.0, 28.0), wide, tall);
    file(b, LOOK, root, (&format!("{NS}/choose"), "Cabinet"), place);
    let knob = deck.knob(
        b,
        root,
        (amp_sim::cab::id::LEVEL, "Level", "dB"),
        ((g.right / 2.0, g.row), g.big),
        number(1, true),
    );
    b.controls.get_mut(&knob).expect("a knob").arc_from = Some(0.0);
    LOOK.header(b, root, g.on, "Cabinet", POWER);
    let heading = LOOK.window(b, root, g.on, "Cabinet");
    LOOK.rest(b, heading, g.on);
    LOOK.footer(b, root, g.on);
    finish(b, g, root, above);
}
