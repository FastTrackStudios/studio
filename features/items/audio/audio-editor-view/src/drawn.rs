//! What the canvas draws, from the project: a lane a mic, a piece an item,
//! a colour a drum.

use std::cell::RefCell;
use std::rc::Rc;

use audio_editor_canvas::{Class, Hit, Inks, Lane, Move, Piece, Sheet, Trace};
use audio_item::{AudioItem, warp::Warp};
use editing::ClassLabel;
use item::Item;
use media::PeakStoreRef;
use peniko::Color;
use project::ProjectState;
use theme::Look;
use theme::pages::paint_of;

use crate::model::{Mic, Shown};
use crate::recording::{Recording, Warped};
use crate::samples::Samples;

/// Where waveforms come from: the engine's peaks, and its media for the
/// samples under them.
#[derive(Clone)]
pub struct Sounds {
    pub peaks: PeakStoreRef,
    pub samples: Option<Rc<RefCell<Samples>>>,
}

#[must_use]
pub fn inks(look: &Look) -> Inks {
    let chrome = &look.chrome;
    Inks {
        ground: paint_of(chrome.surface_deep),
        head: paint_of(chrome.surface_sunken),
        lane: paint_of(chrome.surface_sunken),
        rule: paint_of(chrome.border),
        bar: paint_of(chrome.border_strong),
        text: paint_of(chrome.text_bright),
        text_dim: paint_of(chrome.text_dim),
        accent: paint_of(chrome.accent),
        playhead: paint_of(chrome.text_bright),
    }
}

/// A drum's colour: the theme's own for the kick, snare, toms, hat, ride
/// and cymbals.
#[must_use]
pub fn class_color(look: &Look, class: &ClassLabel) -> theme::Color {
    look.hues.drums[rank(&class.0)]
}

/// A mic's: its drum's; one that hears the whole kit by its name; a track
/// that's in no kit, its own.
#[must_use]
pub fn mic_color(project: &ProjectState, look: &Look, shown: &Shown, mic: &Mic) -> theme::Color {
    if shown.is_kit() {
        return look.hues.drums[rank(mic.class.as_ref().map_or(&mic.name, |class| &class.0))];
    }
    look.track(project.mixer.look(mic.track).color.map(|rgb| theme::Color {
        r: (rgb >> 16) as u8,
        g: (rgb >> 8) as u8,
        b: rgb as u8,
        a: 255,
    }))
}

/// Which of the theme's drums a name says, from the kick up; the last, none
/// of them.
fn rank(name: &str) -> usize {
    let name = name.to_lowercase();
    ["kick", "snare", "tom", "hat", "ride", "cymbal"]
        .iter()
        .position(|word| name.contains(word))
        .unwrap_or(6)
}

pub(crate) fn piece(item: &Item, sounds: Option<&Sounds>, selected: bool) -> Piece {
    let audio = AudioItem::from_data(&item.data);
    let warp = Warp::of(item);
    let recording = audio.as_ref().zip(sounds).map(|(audio, sounds)| {
        Rc::new(Recording::new(
            audio.source.clone(),
            audio.channels,
            item.loop_source,
            sounds.peaks.clone(),
            sounds.samples.clone(),
        ))
    });
    let speed = (warp.at(item.length) - warp.at(0.0)).abs() / item.length.max(1e-9);
    let stretched = (!item.stretch_markers.is_empty() || (item.rate - 1.0).abs() > 1e-6).then_some(speed);
    let (trace, heard_from, rate): (Option<Rc<dyn Trace>>, f64, f64) = if warp.is_straight() {
        (recording.map(|recording| recording as Rc<dyn Trace>), warp.offset, warp.rate)
    } else {
        (
            recording.map(|recording| Rc::new(Warped { recording, warp }) as Rc<dyn Trace>),
            0.0,
            1.0,
        )
    };
    Piece {
        item: item.id.0,
        from: item.position,
        to: item.end(),
        trace,
        heard_from,
        rate,
        gain: audio.map_or(1.0, |audio| audio.gain),
        fade_in: item.fade_in,
        fade_out: item.fade_out,
        muted: item.muted,
        selected,
        stretched,
    }
}

/// The hits, and where a quantise would take them.
#[derive(Clone, Default)]
pub struct Marks {
    pub classes: Vec<ClassLabel>,
    pub hits: Rc<[Hit]>,
    pub moves: Rc<[Move]>,
}

/// Every class with a mic or a hit, as the kit's written: from the kick up.
#[must_use]
pub fn classes(shown: &Shown, heard: impl IntoIterator<Item = ClassLabel>) -> Vec<ClassLabel> {
    let mut out: Vec<ClassLabel> = shown.mics.iter().filter_map(|mic| mic.class.clone()).chain(heard).collect();
    out.sort_by_key(|class| (rank(&class.0), class.0.clone()));
    out.dedup();
    out
}

/// The lanes as drawn: each mic with what plays on it.
#[must_use]
pub fn lanes(
    project: &ProjectState,
    look: &Look,
    shown: &Shown,
    playing: &[Rc<Vec<Item>>],
    selected: &[item::ItemId],
    sounds: Option<&Sounds>,
) -> Vec<Lane> {
    shown
        .mics
        .iter()
        .zip(playing)
        .map(|(mic, items)| Lane {
            ink: paint_of(mic_color(project, look, shown, mic)),
            pieces: items.iter().map(|item| piece(item, sounds, selected.contains(&item.id))).collect(),
            alone: mic.alone,
        })
        .collect()
}

/// `lanes` with each `(row, items gone, items there now)` of `changed`.
#[must_use]
pub fn redrawn(
    lanes: &[Lane],
    changed: &[(usize, Vec<item::ItemId>, Vec<Item>)],
    selected: &[item::ItemId],
    sounds: Option<&Sounds>,
) -> Vec<Lane> {
    let mut out = lanes.to_vec();
    for (row, gone, now) in changed {
        let Some(lane) = out.get_mut(*row) else { continue };
        lane.pieces.retain(|piece| !gone.iter().any(|id| id.0 == piece.item));
        lane.pieces
            .extend(now.iter().map(|item| piece(item, sounds, selected.contains(&item.id))));
        lane.pieces.sort_by(|a, b| a.from.total_cmp(&b.from));
    }
    out
}

/// The lanes with the hits over them.
#[must_use]
pub fn sheet(project: &ProjectState, look: &Look, shown: &Shown, lanes: Rc<Vec<Lane>>, marks: Marks) -> Sheet {
    let classes = marks
        .classes
        .iter()
        .map(|class| Class {
            name: class.0.clone(),
            ink: ink_of(look, class),
            lanes: shown
                .mics
                .iter()
                .enumerate()
                .filter(|(_, mic)| mic.class.as_ref() == Some(class))
                .map(|(n, _)| n)
                .collect(),
        })
        .collect();
    Sheet {
        inks: inks(look),
        tempo: Rc::new(project.tempo.clone()),
        grid: None,
        lanes,
        classes,
        hits: marks.hits,
        moves: marks.moves,
    }
}

fn ink_of(look: &Look, class: &ClassLabel) -> Color {
    paint_of(class_color(look, class))
}
