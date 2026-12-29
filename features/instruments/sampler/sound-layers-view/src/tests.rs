//! What gestures do to a kit, as plain functions, and the screen in a window
//! nobody sees.

mod drums;
mod edits;
mod window;

use sound_layers::{Action, Instrument, LayerId, LayerSettings, PartId, Sound, Source};

use crate::edit;

/// A whole kit; the kick (part 6) has two layers, 14 and 15.
fn kit() -> Instrument {
    let kit = edit::all(&Instrument::default(), &edit::whole_kit(&Instrument::default())).expect("a whole kit");
    let layer = |pack: &str| Action::AddLayer {
        part: PartId(6),
        at: usize::MAX,
        source: source(pack),
        settings: LayerSettings::default(),
    };
    edit::all(
        &kit,
        &[
            layer("Kits/Oak/Kick/Kick_22.signalpack"),
            layer("Kits/Oak/Kick/Kick_Sub.signalpack"),
        ],
    )
    .expect("two layers")
}

/// All of `pack`, by its own keys.
fn source(pack: &str) -> Source {
    Source {
        pack: pack.into(),
        ..Source::default()
    }
}

const KICK: PartId = PartId(6);
const LAYERS: [LayerId; 2] = [LayerId(14), LayerId(15)];

fn sound(library: &str, kind: &str, name: &str) -> Sound {
    Sound {
        pack: format!("Kits/{library}/{}/{name}.signalpack", kind.replace(' ', "_")),
        name: name.replace('_', " "),
        library: library.into(),
        kind: kind.into(),
    }
}

fn sounds() -> Vec<Sound> {
    vec![
        sound("Birch", "Snare", "Snare 14"),
        sound("Birch", "Rack Tom 1", "Tom 10"),
        sound("Birch", "Toms", "Tom Set"),
        sound("Oak", "Kick", "Kick_Sub"),
        sound("Oak", "Kick", "Kick_22"),
        sound("Oak", "Kick Left", "Kick_Left"),
    ]
}
