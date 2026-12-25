use std::rc::Rc;

use audio_item::AudioItem;
use frame::theme::runtime::Recording;
use item::{Item, ItemId};
use kurbo::Affine;
use peniko::Color;
use tempo_map::{TempoMap, TimeSignature};
use track::TrackId;
use tuning_editor::{Camera, Key, Picked, Sung, Take, blobs};
use vocal_tuning::{Note, NoteEdit, NoteId, Scale, Snap, Tuning};

use crate::*;

const SIZE: (f64, f64) = (1000.0, 400.0);

fn inks() -> Inks {
    let grey = |by| Color::from_rgb8(by, by, by);
    Inks {
        ground: grey(10),
        row: grey(30),
        outside: grey(20),
        rule: grey(40),
        bar: grey(60),
        text: grey(250),
        text_dim: grey(150),
        accent: Color::from_rgb8(0, 0, 250),
        caution: Color::from_rgb8(250, 180, 0),
        voice: Color::from_rgb8(0, 200, 100),
    }
}

/// `count` notes a second long on A3, one after another, their curve known.
fn score(count: u32, edit: NoteEdit) -> Score {
    let notes: Vec<Note> = (0..count)
        .map(|n| Note {
            id: NoteId(n),
            start: f64::from(n),
            end: f64::from(n) + 0.9,
            sung: 57.0,
            confidence: 0.9,
            edit,
        })
        .collect();
    let mut item = Item::new(ItemId(1), TrackId(1), audio_item::KIND, 0.0, f64::from(count));
    item.data = Tuning { notes, bypass: false }.write_into(&AudioItem::new("media/lead.wav").to_data());
    let points = count as usize * 200;
    let sung = Rc::new(Sung {
        hop: 0.005,
        pitch: vec![57.0; points],
        level: vec![0.8; points],
    });
    let take = Take::of(&item, |_| Some(sung.clone())).unwrap();
    let asked = Rc::new(vocal_tuning_dsp::asked_curve(&sung.pitch, &take.tuning.as_ref().unwrap().notes));
    let blobs = blobs(std::slice::from_ref(&take), &Snap::NATURAL);
    Score {
        inks: inks(),
        tempo: Rc::new(TempoMap::constant(120.0, TimeSignature::new(4, 4))),
        grid: None,
        scale: Scale::CHROMATIC,
        takes: Rc::new(vec![take]),
        asked: vec![asked],
        blobs: Rc::new(blobs),
        picked: Picked::new(),
    }
}

/// Two songs both have a `Media/Lead.wav`: one's curve isn't the other's.
#[test]
fn a_curve_is_its_own_songs() {
    let (lead, sung) = (media::MediaId::from("Media/Lead.wav"), Rc::new(Sung::default()));
    let mut heard = Heard::of(1);
    heard.take_in(1, lead.clone(), sung.clone());
    assert!(heard.get(&lead).is_some());
    heard = Heard::of(2);
    heard.take_in(1, lead.clone(), sung);
    assert!(heard.get(&lead).is_none(), "asked for before the other song was opened");
}

const CAMERA: Camera = Camera {
    from: 0.0,
    zoom: 100.0,
    top: 66.0,
    row: 20.0,
};

fn painted(score: &Score, camera: &Camera) -> (usize, Recording) {
    let mut canvas = Recording::default();
    let drawn = paint(score, camera, SIZE, Affine::IDENTITY, &mut canvas);
    (drawn, canvas)
}

#[test]
fn only_the_notes_on_screen_are_drawn() {
    let long = score(240, NoteEdit::NONE);
    let (drawn, canvas) = painted(&long, &CAMERA);
    assert_eq!(drawn, 10);
    let far = Camera { from: 100.5, ..CAMERA };
    assert_eq!(painted(&long, &far).0, 11, "one at each edge");
    // A song's worth of notes costs what a screen of them does.
    assert_eq!(painted(&score(12, NoteEdit::NONE), &CAMERA).1.len(), canvas.len());
}

#[test]
fn a_moved_note_shows_where_it_was_sung_and_a_picked_one_is_outlined() {
    let ops = |score: &Score| painted(score, &CAMERA).1.len();
    let plain = ops(&score(1, NoteEdit::NONE));
    assert_eq!(
        ops(&score(
            1,
            NoteEdit {
                shift: 1.0,
                ..NoteEdit::NONE
            }
        )),
        plain + 1
    );
    let mut picked = score(1, NoteEdit::NONE);
    picked.picked = Picked::from([Key {
        item: ItemId(1),
        note: NoteId(0),
    }]);
    assert_eq!(ops(&picked), plain + 1);
}

#[test]
fn the_keys_are_named_as_theres_room() {
    let count = |row: f64, scale: Scale| {
        let mut canvas = Recording::default();
        paint_keys(
            &Camera { row, ..CAMERA },
            scale,
            &inks(),
            (KEYS, SIZE.1),
            Affine::IDENTITY,
            &mut canvas,
        );
        canvas.len()
    };
    let major = Scale::new(9, vocal_tuning::ScaleKind::Major);
    assert!(count(20.0, Scale::CHROMATIC) > count(20.0, major), "only the scale's");
    assert!(count(8.0, major) < count(20.0, major), "only the Cs");
}

/// A take heard in two pieces, comped with another: a note dragged is drawn
/// where it's dragged in whichever of them it's seen.
#[test]
fn a_drag_shows_in_every_piece_of_the_take() {
    let score = score(2, NoteEdit::NONE);
    let takes = [score.takes[0].clone(), score.takes[0].clone()];
    let curves = [score.asked[0].clone(), score.asked[0].clone()];
    let up = vocal_tuning::TuningAction::MoveTunedNotes {
        id: ItemId(1),
        notes: vec![NoteId(1)],
        semitones: 2.0,
    };
    let (takes, curves) = view::with(&takes, &curves, &[up]).expect("it moves");
    for (take, curve) in takes.iter().zip(&curves) {
        assert_eq!(take.tuning.as_ref().unwrap().notes[1].pitch(), 59.0);
        assert!((curve[300] - 59.0).abs() < 0.01, "{}", curve[300]);
    }
}
