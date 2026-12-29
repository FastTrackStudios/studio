//! The modulation in a strip of the mixer: the movement itself, small, with
//! the light that runs along it.

use super::*;
use crate::eclipse_strip::small;

pub(super) fn modulation() -> Drawn {
    // The strip's addresses are the window's: the views are recorded there.
    let mut sheet = Sheet::new(NS, modulation::parameters());
    let reads = Reads::new(&mut sheet);
    small(
        "Modulation in a strip",
        "fts.modulation.pro strip",
        84.0,
        |b, window, (w, tall)| {
            const MARGIN: f64 = 9.0;
            let glow = [(0.0, &*at(LOOK.light, 0.14)), (1.0, &*at(LOOK.light, 0.0))];
            b.add(window, draw::circle("sky", w / 2.0, -8.0, w * 0.7, draw::radial(&glow)));
            let size = (w, tall - 2.0 * MARGIN);
            let plot = b.add(window, draw::frame("plot", 0.0, MARGIN, size.0, size.1));
            let inputs = reads.motion(w);
            let of = Plot {
                provider: "modulation.motion",
                inputs: &inputs,
                size,
            };
            for n in 1..=LINES / 2 {
                of.body(b, plot, &format!("veil_{n}"), draw::solid(&at(LOOK.light, 0.11)));
            }
            for (series, colour) in [("under_1", LOOK.light), ("under_2", LOOK.pale)] {
                of.body(b, plot, series, eclipse::vertical(&at(colour, 0.24), &at(colour, 0.0)));
            }
            for line in 0..LINES {
                let colour = colour(line);
                let teeth = (draw::solid(&at(colour, 0.4)), 1.0);
                of.line(b, plot, &format!("teeth_{}", line + 1), None, teeth);
                let core = (draw::solid(&at(colour, 0.9)), 1.3);
                of.line(b, plot, &format!("line_{}", line + 1), Some(((3.0, 1.8, 0.5), colour)), core);
            }
            // A wah that waits: what it just did.
            let live = reads.now((0.5, 1.0), w);
            let heard = Plot {
                provider: "modulation.now",
                inputs: &live,
                size,
            };
            heard.body(b, plot, "heard_under", draw::solid(&at(LOOK.light, 0.12)));
            let core = (draw::solid(&at(LOOK.light, 0.9)), 1.3);
            heard.line(b, plot, "heard", Some(((3.0, 1.8, 0.5), LOOK.light)), core);
            for light in 0..2 {
                for line in 0..LINES {
                    let shines = format!("{} * {}", fed("light", light * 2 + 1), fed("loud", line));
                    bead(b, plot, colour(line), 1.9, |n| {
                        moves(n, Target::X, fed("light", light * 2), (0.0, size.0));
                        moves(n, Target::Y, fed("now", line), (size.1, 0.0));
                        moves(n, Target::Opacity, shines, (0.0, 1.0));
                    });
                }
            }
        },
        |_, _| {},
    )
}
