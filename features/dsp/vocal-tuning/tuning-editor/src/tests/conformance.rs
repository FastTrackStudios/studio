//! The pointer, held to the tool contract's promises.

use tool::{Button, Held, Input, Point};

use super::*;

struct Rig(Hand);

impl tool_conformance::Rig for Rig {
    type Tool = Hand;
    fn tool(&mut self) -> &mut Hand {
        &mut self.0
    }
    fn geometry(&self) -> tool::Geometry {
        geometry(80.0, (1000.0, 480.0))
    }
    fn start(&self) -> Vec<Input> {
        // On the A3, and a semitone up.
        let at = Point { x: 150.0, y: 256.0 };
        vec![
            Input::Press {
                at,
                mark: None,
                anchors: vec![NOTES.into()],
                held: Held::NONE,
                button: Button::Left,
                clicks: 1,
            },
            Input::Move {
                at: Point { x: 150.0, y: 236.0 },
                held: Held::NONE,
            },
        ]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: Point { x: 150.0, y: 236.0 },
            held: Held::NONE,
        }
    }
}

fn rig() -> Rig {
    Rig(Hand::new(scene()))
}

tool_conformance::suite!(rig);
