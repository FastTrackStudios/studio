//! The reverb on a phone: the tail as it rings and dies, with how long it
//! rings, how long it waits and how much of it there is each a handle at the
//! picture's side; or, on the other page, the EQ after it. Under it its
//! controls, and those of the picked band.

use effect_face::phone::{Bands as Row, Cell, Page, Phone, Tint, When};

use super::*;
use crate::eclipse_phone::{Deck as Pages, cells, picture, timed as either};

impl Room {
    /// The picture's: no header, no knobs, and the names of the frequencies
    /// along its foot.
    fn small() -> Self {
        let on = Screen::PHONE;
        Self {
            right: on.w,
            deck: on.h - 14.0,
            ..Self::new(on)
        }
    }
}

impl Field {
    fn small(g: Room) -> Self {
        Self {
            top: 18.0,
            foot: g.deck - 36.0,
            // The times stand inside the picture, and the handles left of
            // them, a finger's width from its side.
            times: g.w - 6.0,
            ends: 50.0,
            aside: false,
            ..Self::new(g)
        }
    }

    /// How much of the reverb there is, along a line of its own at the
    /// picture's left.
    fn amount(self, b: &mut Builder<'_>, holder: NodeId) {
        const SIDE: f64 = 44.0;
        const X: f64 = 28.0;
        let plot = self.layer(b, holder, "how much of it");
        let line = |b: &mut Builder<'_>, parent: NodeId, y: f64, h: f64, alpha: f64| {
            let line = draw::rect("line", X - 1.0, y, 2.0, h, draw::solid(&at(LOOK.pale, alpha)));
            b.add(parent, eclipse::round(line, 1.0));
        };
        line(b, plot, 0.0, self.tall(), 0.22);
        let grip = b.add(plot, draw::frame("Mix", X - SIDE / 2.0, (self.tall() - SIDE) / 2.0, SIDE, SIDE));
        let c = SIDE / 2.0;
        let t = set(12.5, 450.0, eclipse::DIM, TextAlign::Left);
        eclipse::text(b, grip, "name", "Mix", (c + 17.0, c), 34.0, t);
        let drawn = LOOK.handle(b, grip, self.g.on, SIDE, "", LOOK.light);
        if let Some(n) = b.scene.node_mut(drawn.picked) {
            n.visible = false;
        }
        let handle = ControlKind::Handle {
            x: None,
            y: Some(Binding::param(format!("{NS}/{}", id::MIX))),
            wheel: None,
            x_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
            y_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 100.0 }),
        };
        b.controls.insert(grip, Control::new(handle).interacting(up_and_down()));
    }
}

pub(super) fn drawn() -> Drawn {
    let g = Room::small();
    let field = Field::small(g);
    let mut sheet = Sheet::new(NS, reverb::parameters());
    picture("Reverb on a phone", "fts.reverb.pro phone", |b, root| {
        let above = Above {
            root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
            on: g.on,
        };
        let mut deck = Deck {
            look: LOOK,
            room: g,
            sheet: &mut sheet,
            above,
        };
        let inputs = after_it(&mut deck);
        field.frequencies(b, root);
        let tail = shown_while(b, g, root, "tail", Condition::any_of(PAGE, &[DECAY.page]));
        field.tail(b, &mut deck, &inputs, tail);
        field.amount(b, tail);
        let after = shown_while(b, g, root, "after it", Condition::any_of(PAGE, &[AFTER.page]));
        field.after(b, inputs, after);
        field.names(b, root);
    })
}

/// The controls under it.
pub(super) fn controls() -> Phone {
    let at = |id: &str| format!("{NS}/{id}");
    let cells = |list: &[(&str, &str)]| cells(NS, list);
    let own = |list: &[(&str, &str)]| -> Vec<Cell> { list.iter().map(|(id, name)| Cell::new(of(id), name)).collect() };
    // A share of what the space can, a time or a note.
    let decay = [(id::DECAY, 0.0), (id::DECAY_TIME, 1.0), (id::DECAY_NOTE, 2.0)]
        .map(|(id, mode)| Cell::new(at(id), "Decay").while_(When::is(at(id::DECAY_MODE), &[mode])));
    let wait = || either(NS, "Pre-delay", (id::PREDELAY, id::PREDELAY_SYNC, id::PREDELAY_NOTE));

    let mut main = cells(&[(id::PROFILE, "Space"), (id::MIX, "Mix")]);
    main.extend(decay.clone());
    main.extend(wait());
    main.extend(cells(&[
        (id::SIZE, "Size"),
        (id::DAMPING, "Damping"),
        (id::WIDTH, "Width"),
        (id::TONE, "Tone"),
    ]));

    // What a space has of its own comes first.
    let mut space: Vec<Cell> = lists()
        .iter()
        .flat_map(|list| {
            cells(list.controls)
                .into_iter()
                .map(|cell| cell.while_(When::is(at(id::PROFILE), &list.spaces)))
        })
        .collect();
    space.extend(cells(&[
        (id::MODULATION, "Movement"),
        (id::DIFFUSION, "Diffusion"),
        (id::BASS, "Bass"),
        (id::WET_GAIN, "Level"),
    ]));

    let mut time = decay.to_vec();
    time.extend(cells(&[(id::DECAY_MODE, "Decay as"), (id::DECAY_RATE_ALL, "Rate")]));
    time.push(Cell::new(SHOWN, "Shows up to"));
    time.extend(wait());
    time.extend(cells(&[(id::PREDELAY_SYNC, "Sync"), (id::FREEZE, "Freeze")]));

    let mut gate = cells(&[(id::GATE, "Gate")]);
    gate.extend(either(NS, "Hold", (id::GATE_HOLD, id::GATE_SYNC, id::GATE_NOTE)));
    gate.extend(cells(&[(id::GATE_SYNC, "Hold sync"), (id::DUCK, "Ducking")]));

    let mut ringing = own(&[(id::DECAY_FREQ, "Frequency")]);
    ringing.push(Cell::new(of(id::DECAY_RATE), "Rate").while_(When::is(of(id::DECAY_NOTCH), &[0.0])));
    ringing.extend(own(&[(id::DECAY_Q, "Q"), (id::DECAY_SHAPE, "Shape"), (id::DECAY_NOTCH, "Notch")]));

    let shape = || of(id::POST_SHAPE);
    let mut eq = own(&[(id::POST_FREQ, "Frequency")]);
    eq.push(Cell::new(of(id::POST_GAIN), "Gain").while_(When::isnt(shape(), &CUTS)));
    eq.push(Cell::new(of(id::POST_SLOPE), "Slope").while_(When::is(shape(), &CUTS)));
    eq.extend(own(&[(id::POST_Q, "Q"), (id::POST_SHAPE, "Shape"), (id::POST_PLACE, "Place")]));

    // A space without a loop has no decay for its bands to change.
    let loops = || When::is(at(id::PROFILE), &spaces(reverb::profiles::Profile::decay_bands));
    Pages {
        look: LOOK,
        bands: vec![
            row("Decay band", &DECAY, vec![When::is(PAGE, &[DECAY.page]), loops()]),
            row("EQ band", &AFTER, vec![When::is(PAGE, &[AFTER.page])]),
        ],
        pages: vec![
            Page::new("Main", main),
            Page::new("Space", space),
            Page::new("Decay EQ", ringing)
                .of("Decay band")
                .sets(PAGE, DECAY.page)
                .while_(loops()),
            Page::new("EQ", eq).of("EQ band").sets(PAGE, AFTER.page),
            Page::new("Time", time),
            Page::new("Gate", gate),
        ],
    }
    .phone()
}

/// `bands` as the row of numbers that picks one.
fn row(name: &str, bands: &Bands, when: Vec<When>) -> Row {
    Row {
        name: name.into(),
        when,
        most: bands.count as u32,
        used: Some(of(bands.on)),
        count: None,
        picked: None,
        spread: Some(of(bands.q)),
        tint: Tint {
            of: of(bands.freq),
            range: vec![20.0, 20_000.0],
            log: true,
            shades: vec![bands.look.light.into()],
        },
    }
}
