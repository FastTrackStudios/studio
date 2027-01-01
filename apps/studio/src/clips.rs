//! The song's clips beside the arrangement ([`clip_grid_view`]): the song's
//! grid and what the engine plays from it, and what a press asks for run as
//! this window's person.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use actions::Action;
use clip_grid_view::{Arranged, Ask, Wish, picture};
use dioxus::prelude::*;
use fts_audio_ui::chrome::{Glyph, Icon};
use item::{Item, ItemId};
use media::MediaPeaks;
use mixer_view_model::IconKind;
use project::ProjectState;
use timeline::TimelineAction;
use track::TrackId;

use crate::screen::Screen;

/// What an item's little picture was made of, and the picture.
struct Made {
    item: Item,
    /// Its media's peaks then.
    peaks: Option<Arc<MediaPeaks>>,
    tempo: f64,
    picture: Option<Rc<str>>,
}

/// The clips' waveforms and notes, each made again only when its item or its
/// media's peaks change: an edit elsewhere in the song makes none.
#[derive(Clone, Default)]
struct Pictures(Rc<RefCell<HashMap<ItemId, Made>>>);

impl Pictures {
    fn of(&self, project: &ProjectState, store: Option<&media::PeakStoreRef>, item: &Item) -> Option<Rc<str>> {
        let audio = audio_item::AudioItem::from_data(&item.data);
        let peaks = audio.and_then(|audio| media::PeakStore::peaks(&**store?, audio.source));
        let tempo = project.tempo.tempo_at(time::Seconds(item.position));
        let address = |peaks: &Option<Arc<MediaPeaks>>| peaks.as_ref().map(Arc::as_ptr);
        let mut made = self.0.borrow_mut();
        if let Some(made) = made.get(&item.id)
            && address(&made.peaks) == address(&peaks)
            && made.tempo == tempo
            && made.item == *item
        {
            return made.picture.clone();
        }
        let picture = peaks.as_deref().map_or_else(|| notes(item, tempo), |peaks| wave(item, peaks));
        let picture: Option<Rc<str>> = picture.map(Rc::from);
        let fresh = Made {
            item: item.clone(),
            peaks,
            tempo,
            picture: picture.clone(),
        };
        made.insert(item.id, fresh);
        picture
    }
}

/// The part of its media `item` plays, from the peaks the arrangement draws.
fn wave(item: &Item, peaks: &MediaPeaks) -> Option<String> {
    let mut loud = [0.0; picture::WIDE];
    let plays = audio_item::warp::Warp::of(item);
    let step = item.length / picture::WIDE as f64;
    timeline_lanes::waveform::columns(peaks, (&plays, item.loop_source), 0.0, step, &mut loud);
    picture::wave(&loud)
}

fn notes(item: &Item, tempo: f64) -> Option<String> {
    let midi = midi_item::MidiItem::from_data(&item.data)?;
    let ticks = item.length * tempo / 60.0 * midi_item::TICKS_PER_QUARTER as f64;
    let part = |at: i64| (at as f64 / ticks.max(1.0)) as f32;
    picture::notes(midi.notes.values().map(|note| picture::Bar {
        start: part(note.start),
        length: part(note.length),
        pitch: note.pitch,
    }))
}

/// A track's icon, as its row in the arrangement has it.
fn icon_of(project: &ProjectState, track: TrackId) -> Icon {
    let look = project.mixer.look(track);
    let Some(row) = project.tracks.get(track) else {
        return Icon::Note;
    };
    let is_folder = project.tracks.all().iter().any(|other| other.parent == Some(track));
    let is_midi = row.kind == Some(track::TrackKind::Midi) || matches!(project.mixer.strip(track).input, Some(mixer::Input::Midi { .. }));
    match mixer_view_model::icon_said(is_folder, look.icon.as_deref().unwrap_or(""), &row.name, is_midi) {
        IconKind::Audio => Icon::Synth,
        IconKind::Instrument => Icon::Keys,
        IconKind::Folder => Icon::Folder,
        IconKind::Vocals => Icon::Mic,
        IconKind::Drums => Icon::Drums,
        IconKind::Guitar => Icon::Guitar,
        IconKind::Lighting => Icon::Star,
        IconKind::Video => Icon::Session,
        IconKind::Bus => Icon::Routing,
    }
}

/// What `wish` is with the song and the selection as they are.
///
/// # Errors
/// Why there's nothing to do.
fn granted(screen: &Screen, wish: Wish) -> Result<Ask, &'static str> {
    let project = screen.project.peek();
    match wish {
        Wish::AddScene => Ok(clip_grid_view::add_scene(&project)),
        Wish::SceneFromHere => {
            let at = f64::from(*screen.playhead.peek());
            clip_grid_view::scene_from(&project, at).ok_or("nothing plays at the playhead to make a scene of")
        }
        Wish::Fill(slot) => {
            let picked = &screen.timeline.peek().presence.items;
            clip_grid_view::fill(&project, &slot, picked).ok_or("select an item of that track first")
        }
    }
}

/// `ask` run: an edit is one step.
fn run(screen: &Screen, ask: Ask) {
    match ask {
        Ask::Edit(actions) => screen.run_actions(actions.into_iter().map(Action::from).collect()),
        // Not `run_actions`, which runs these one a frame: a folder's clips
        // wait for the same beat.
        Ask::Launch(actions) => actions.into_iter().for_each(|action| screen.run_action(action.into())),
        Ask::Fold(track, folded) => screen.run_action(TimelineAction::FoldTrack { track, folded }.into()),
    }
}

/// `wish` run, or said why not.
pub(crate) fn grant(screen: &Screen, wish: Wish) {
    match granted(screen, wish) {
        Ok(ask) => run(screen, ask),
        Err(why) => {
            let mut told = screen.told;
            told.set(Some(why.to_owned()));
        }
    }
}

/// A leaf: what plays is asked for as often as the levels are, and only the
/// grid is drawn again. The grid itself is laid out again only when the song,
/// the arrangement's folders or a waveform changed.
#[component]
pub(crate) fn ClipsHere() -> Element {
    let screen: Screen = use_context();
    let watched = screen.clone();
    let arranged = use_memo(move || {
        let (project, timeline) = (watched.project.read(), watched.timeline.read());
        let is_hidden = |track: &&track::Track| !mixer_view_model::arrangement_visible(&project, Some(&timeline), track);
        let hidden: Vec<TrackId> = project.tracks.all().iter().filter(is_hidden).map(|track| track.id).collect();
        (timeline.view.folded.clone(), hidden)
    });
    let pictures = use_hook(Pictures::default);
    let store = use_hook(|| screen.peak_store().map(|(store, _)| store));
    let watched = screen.clone();
    let laid = use_memo(move || {
        let _ = watched.peaks.read();
        let project = watched.project.read();
        let arranged = arranged.read();
        clip_grid_view::laid(
            &project,
            &Arranged {
                folded: &arranged.0,
                hidden: &arranged.1,
                picture: &|item| pictures.of(&project, store.as_ref(), item),
            },
        )
    });
    let watched = screen.clone();
    let shown = use_memo(move || {
        let _ = watched.live_beat.read();
        // A window joined to a session elsewhere has the grid, not what plays.
        let hub = watched.platform.hub.as_ref();
        let now = hub.map(|hub| hub.borrow().engine().clips_now()).unwrap_or_default();
        laid.read().playing(&now)
    });
    let drawn = screen.project;
    let icon = use_callback(move |track| rsx! { Glyph { icon: icon_of(&drawn.peek(), track) } });
    let asking = screen.clone();
    rsx! {
        clip_grid_view::ClipGridView { shown, icon, onask: move |ask| run(&asking, ask), onwish: move |wish| grant(&screen, wish) }
    }
}
