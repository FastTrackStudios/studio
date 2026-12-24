//! The ruler with one track's waveform under it, for another editor of the
//! same recording on the same time axis.

use std::cell::RefCell;
use std::rc::Rc;

use audio_editor_canvas::{Aim, Arrived, Held, Lane, Lanes, Sheet};
use dioxus::prelude::*;
use item::{Item, ItemId};
use media::PeakStore as _;
use tempo_map::TempoMap;

use crate::drawn::{self, Sounds};
use crate::samples::Samples;
use crate::view::Stores;

/// `items` as they play, drawn in `ink` where `aim` looks, filling the box
/// it's put in.
#[component]
pub fn Strip(
    items: ReadSignal<Rc<Vec<Item>>>,
    #[props(default)] selected: Vec<ItemId>,
    tempo: ReadSignal<Rc<TempoMap>>,
    ink: peniko::Color,
    aim: Aim,
    #[props(default)] stores: Option<Stores>,
) -> Element {
    let look = theme::current::use_look();
    let sounds = use_hook(|| {
        stores.map(|stores| Sounds {
            samples: Some(Rc::new(RefCell::new(Samples::new(stores.media)))),
            peaks: stores.peaks,
        })
    });
    let media = use_hook(|| {
        let sounds = sounds.clone();
        Arrived(Rc::new(move || {
            sounds.as_ref().map_or(0, |sounds| {
                let samples = sounds.samples.as_ref().map_or(0, |samples| samples.borrow().arrived() << 32);
                sounds.peaks.version().wrapping_add(samples)
            })
        }))
    });
    let sheet: Held<Option<Rc<Sheet>>> = use_hook(Held::default);
    let pieces = items
        .read()
        .iter()
        .map(|item| drawn::piece(item, sounds.as_ref(), selected.contains(&item.id)))
        .collect();
    sheet.set(Some(Rc::new(Sheet {
        inks: drawn::inks(&look),
        tempo: tempo.read().clone(),
        grid: None,
        lanes: Rc::new(vec![Lane { ink, pieces, alone: true }]),
        classes: Vec::new(),
        hits: Rc::default(),
        moves: Rc::default(),
    })));
    rsx! {
        Lanes { sheet, aim, media }
    }
}
