mod conformance;
mod drags;
mod layout;
mod timing;

use std::cell::RefCell;
use std::rc::Rc;

use audio_item::AudioItem;
use item::{Item, ItemId};
use track::TrackId;
use vocal_tuning::{Note, NoteEdit, NoteId, Snap, Tuning};

use crate::*;

/// A3 from 1 to 2 s, a B3 joined to it until 3, an E4 from 4 to 5: each a
/// little off.
fn notes() -> Vec<Note> {
    [(1, 1.0, 2.0, 57.2), (2, 2.0, 3.0, 58.8), (3, 4.0, 5.0, 64.1)]
        .map(|(id, start, end, sung)| Note {
            id: NoteId(id),
            start,
            end,
            sung,
            confidence: 0.9,
            edit: NoteEdit::NONE,
        })
        .to_vec()
}

fn item(id: u64, position: f64, length: f64, offset: f64) -> Item {
    let audio = AudioItem::new("media/lead.wav");
    let mut item = Item::new(ItemId(id), TrackId(1), audio_item::KIND, position, length);
    item.offset = offset;
    item.data = Tuning {
        notes: notes(),
        bypass: false,
    }
    .write_into(&audio.to_data());
    item
}

fn take(item: &Item) -> Take {
    Take::of(item, |_| None).unwrap()
}

/// One take from the song's start, looked at 100 px a second and 20 px a
/// semitone, E4 40 px under the top; the notes begin 80 px down.
fn scene() -> SceneRef {
    let takes = vec![take(&item(7, 0.0, 10.0, 0.0))];
    let blobs = blobs(&takes, &Snap::NATURAL);
    Rc::new(RefCell::new(Scene {
        camera: Some(Camera {
            from: 0.0,
            zoom: 100.0,
            top: 66.0,
            row: 20.0,
        }),
        extent: Some(Extent {
            width: 1000.0,
            height: 400.0,
            start: 0.0,
            end: 10.0,
            low: 57.0,
            high: 64.1,
        }),
        head: 80.0,
        takes: Rc::new(takes),
        blobs: Rc::new(blobs),
        ..Scene::default()
    }))
}

fn key(note: u32) -> Key {
    Key {
        item: ItemId(7),
        note: NoteId(note),
    }
}
