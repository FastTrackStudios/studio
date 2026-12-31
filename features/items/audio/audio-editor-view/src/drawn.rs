//! What the canvas draws, from the project: a lane a mic, a piece an item,
//! a colour a drum.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use audio_editor_canvas::{Class, Hit, Inks, Lane, Move, Piece, Sheet, Spectral, Trace};
use audio_item::{AudioItem, warp::Warp};
use editing::ClassLabel;
use item::{Item, ItemId};
use media::{PeakStore as _, PeakStoreRef};
use peniko::Color;
use project::ProjectState;
use theme::Look;
use theme::pages::paint_of;

use crate::model::{Mic, Shown};
use crate::recording::{Recording, Warped};
use crate::samples::Samples;
use crate::spectra::{self, Spectrums};
use crate::view::Stores;

/// Where waveforms come from: the engine's peaks, and its media for the
/// samples under them.
#[derive(Clone)]
pub struct Sounds {
    pub peaks: PeakStoreRef,
    pub samples: Option<Rc<RefCell<Samples>>>,
    pub spectrums: Option<Rc<RefCell<Spectrums>>>,
}

impl Sounds {
    /// From the window's own stores: with its frequencies too when
    /// `spectrum` says.
    #[must_use]
    pub fn of(stores: Stores, spectrum: bool) -> Sounds {
        Sounds {
            spectrums: spectrum.then(|| Rc::new(RefCell::new(Spectrums::new(stores.media.clone())))),
            samples: Some(Rc::new(RefCell::new(Samples::new(stores.media)))),
            peaks: stores.peaks,
        }
    }

    /// Another number as anything of them arrives.
    #[must_use]
    pub fn arrived(&self) -> u64 {
        let samples = self.samples.as_ref().map_or(0, |samples| samples.borrow().arrived());
        let spectrums = self.spectrums.as_ref().map_or(0, |spectrums| spectrums.borrow().arrived());
        self.peaks.version().wrapping_add(samples.wrapping_add(spectrums) << 32)
    }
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
    let spectrums = sounds.and_then(|sounds| sounds.spectrums.as_ref());
    let spectrum = audio
        .as_ref()
        .zip(spectrums)
        .map(|(audio, shelf)| spectra::heard(item, audio, shelf));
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
        spectrum,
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

/// Each mic's colour, in their order.
#[must_use]
pub fn colors(project: &ProjectState, look: &Look, shown: &Shown) -> Vec<Color> {
    shown
        .mics
        .iter()
        .map(|mic| paint_of(mic_color(project, look, shown, mic)))
        .collect()
}

/// The lanes as drawn: each mic with what plays on it, nothing picked.
#[must_use]
pub fn lanes(shown: &Shown, colors: &[Color], playing: &[Rc<Vec<Item>>], sounds: Option<&Sounds>) -> Vec<Lane> {
    shown
        .mics
        .iter()
        .zip(colors)
        .zip(playing)
        .map(|((mic, ink), items)| Lane {
            ink: *ink,
            pieces: items.iter().map(|item| piece(item, sounds, false)).collect(),
            alone: mic.alone,
        })
        .collect()
}

/// `lanes`, made with nothing picked, with `picked` picked: the same pieces,
/// none made again.
#[must_use]
pub fn picked_on(lanes: &Rc<Vec<Lane>>, picked: &BTreeSet<ItemId>) -> Rc<Vec<Lane>> {
    let is_picked = |piece: &Piece| picked.contains(&ItemId(piece.item));
    if picked.is_empty() || !lanes.iter().flat_map(|lane| &lane.pieces).any(is_picked) {
        return lanes.clone();
    }
    let marked = lanes.iter().map(|lane| Lane {
        ink: lane.ink,
        pieces: lane
            .pieces
            .iter()
            .map(|piece| Piece {
                selected: is_picked(piece),
                ..piece.clone()
            })
            .collect(),
        alone: lane.alone,
    });
    Rc::new(marked.collect())
}

/// `lanes` with each `(row, items gone, items there now)` of `changed`.
#[must_use]
pub fn redrawn(
    lanes: &[Lane],
    changed: &[(usize, Vec<ItemId>, Vec<Item>)],
    selected: &BTreeSet<ItemId>,
    sounds: Option<&Sounds>,
) -> Vec<Lane> {
    let mut out = lanes.to_vec();
    for (row, gone, now) in changed {
        let Some(lane) = out.get_mut(*row) else { continue };
        let gone: BTreeSet<ItemId> = gone.iter().copied().collect();
        lane.pieces.retain(|piece| !gone.contains(&ItemId(piece.item)));
        lane.pieces
            .extend(now.iter().map(|item| piece(item, sounds, selected.contains(&item.id))));
        lane.pieces.sort_by(|a, b| a.from.total_cmp(&b.from));
    }
    out
}

/// The lanes with the hits over them.
#[must_use]
pub fn sheet(project: &ProjectState, look: &Look, shown: &Shown, lanes: Rc<Vec<Lane>>, spectral: Spectral, marks: Marks) -> Sheet {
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
        spectral,
        lanes,
        classes,
        hits: marks.hits,
        moves: marks.moves,
    }
}

fn ink_of(look: &Look, class: &ClassLabel) -> Color {
    paint_of(class_color(look, class))
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_editor_canvas::Read;
    use track::TrackId;

    struct Flat;

    impl Trace for Flat {
        fn key(&self) -> u64 {
            1
        }
        fn sample(&self) -> f64 {
            1.0
        }
        fn columns(&self, _: f64, _: f64, _: &mut [(f32, f32)]) -> Read {
            Read::Whole
        }
    }

    fn slice(id: u64) -> Item {
        Item::new(ItemId(id), TrackId(1), audio_item::KIND, id as f64, 1.0)
    }

    #[test]
    fn picking_a_slice_marks_it_and_makes_no_piece_again() {
        let trace: Rc<dyn Trace> = Rc::new(Flat);
        let pieces = (0..3).map(|id| Piece {
            trace: Some(trace.clone()),
            ..piece(&slice(id), None, false)
        });
        let lanes = Rc::new(vec![Lane {
            ink: Color::BLACK,
            pieces: pieces.collect(),
            alone: false,
        }]);
        assert!(Rc::ptr_eq(&picked_on(&lanes, &BTreeSet::new()), &lanes));
        // One picked elsewhere in the song is none of these.
        assert!(Rc::ptr_eq(&picked_on(&lanes, &BTreeSet::from([ItemId(9)])), &lanes));
        let marked = picked_on(&lanes, &BTreeSet::from([ItemId(1), ItemId(9)]));
        assert_eq!(
            marked[0].pieces.iter().map(|piece| piece.selected).collect::<Vec<_>>(),
            [false, true, false]
        );
        let kept = |piece: &Piece| piece.trace.as_ref().is_some_and(|held| Rc::ptr_eq(held, &trace));
        assert!(marked[0].pieces.iter().all(kept));
    }

    #[test]
    fn a_drag_redraws_only_the_slices_it_changes() {
        let lanes = [Lane {
            ink: Color::BLACK,
            pieces: (0..3).map(|id| piece(&slice(id), None, false)).collect(),
            alone: false,
        }];
        let longer = Item { length: 2.0, ..slice(1) };
        let now = redrawn(&lanes, &[(0, vec![ItemId(1)], vec![longer])], &BTreeSet::from([ItemId(1)]), None);
        let drawn: Vec<(u64, f64, bool)> = now[0].pieces.iter().map(|piece| (piece.item, piece.to, piece.selected)).collect();
        assert_eq!(drawn, [(0, 1.0, false), (1, 3.0, true), (2, 3.0, false)]);
    }
}
