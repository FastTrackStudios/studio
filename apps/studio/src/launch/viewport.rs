//! Personal arrangement state for the launching window. The opening window uses the verified
//! project read and the arrangement's own waveform cache.
use crate::keys::zoom::Framed;
use std::{
    cell::RefCell,
    fs,
    io::{Read, Write},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use studio_engine::Engine;
use transport::Transport as _;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Place {
    #[serde(flatten)]
    frame: Framed,
    #[serde(default)]
    personal: Option<Personal>,
    #[serde(default)]
    seconds: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Personal {
    #[serde(default)]
    master: Option<bool>,
    #[serde(default)]
    automation: bool,
    folded: Vec<track::TrackId>,
    heights: Vec<(track::TrackId, u32)>,
    lanes: Vec<track::TrackId>,
    selection: timeline::Presence,
}

impl Place {
    fn of(t: &timeline::Timeline) -> Self {
        Self {
            frame: Framed::of(&t.view),
            seconds: None,
            personal: Some(Personal {
                master: t.view.master,
                automation: t.view.automation,
                folded: t.view.folded.clone(),
                heights: t.view.heights.clone(),
                lanes: t.view.lanes_shown.clone(),
                selection: t.presence.clone(),
            }),
        }
    }

    fn apply(&self, timeline: &mut timeline::Timeline) {
        let view = &mut timeline.view;
        view.zoom = self.frame.zoom;
        view.scroll = self.frame.scroll;
        view.top = self.frame.top;
        view.rows = self.frame.rows;
        if let Some(saved) = &self.personal {
            view.master = saved.master;
            view.automation = saved.automation;
            view.folded.clone_from(&saved.folded);
            view.heights.clone_from(&saved.heights);
            view.lanes_shown.clone_from(&saved.lanes);
            timeline.presence.clone_from(&saved.selection);
        }
    }
}

fn read(mut source: impl Read, expected: &str) -> Option<Place> {
    const LIMIT: usize = 1024 * 1024;
    let mut bytes = Vec::new();
    source.by_ref().take((LIMIT + 1) as u64).read_to_end(&mut bytes).ok()?;
    if bytes.len() > LIMIT {
        return None;
    }
    let (stamp, place): (String, Place) = serde_json::from_slice(&bytes).ok()?;
    let view = place.frame;
    (stamp == expected
        && (timeline::MIN_ZOOM..=timeline::MAX_ZOOM).contains(&view.zoom)
        && (timeline::MIN_ROWS..=timeline::MAX_ROWS).contains(&view.rows)
        && place.seconds.is_none_or(|s| s >= 0.)
        // Zooming out near the start can put the left edge before zero.
        && view.scroll.is_finite()
        && view.top >= 0.)
        .then_some(place)
}
thread_local! {
    // layout:allow(static) initial camera of the main window only
    static POSITION:RefCell<Option<Framed>>=const{RefCell::new(None)};
}
pub(crate) fn take_view() -> Option<Framed> {
    POSITION.with(|p| p.take())
}
struct Recent {
    writing: Mutex<()>,
    latest: Mutex<Option<Place>>,
    changed: std::sync::mpsc::SyncSender<()>,
}
thread_local! {
    // layout:allow(static) only the launching window publishes its arrangement geometry
    static LAYOUT:RefCell<Option<Arc<Recent>>>=const {RefCell::new(None)};
}
// layout:allow(static) the exit handler runs on another thread
static LAST: Mutex<Option<Arc<Recent>>> = Mutex::new(None);

pub(crate) fn drawn(timeline: &timeline::Timeline) {
    LAYOUT.with(|slot| {
        if let Some(recent) = slot.borrow().as_ref() {
            *recent.latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(Place::of(timeline));
            let _ = recent.changed.try_send(());
        }
    });
}

pub(super) fn finish(engine: &Engine) {
    if let Some(recent) = LAST.lock().unwrap_or_else(PoisonError::into_inner).take() {
        save(engine, &recent);
    }
}

pub(crate) fn keep(engine: &Arc<Engine>, platform: &crate::screen::Platform) {
    if let Some((path, stamp)) = engine.picture_cache()
        && let Ok(file) = fs::File::open(path)
    {
        if let Some(view) = read(file, &stamp) {
            let mut studio = platform.studio.borrow_mut();
            let mut restored = studio.timeline().clone();
            view.apply(&mut restored);
            studio.restore_arrangement(restored);
            if let Some(seconds) = view.seconds
                && !engine.transport.state().playing
            {
                let _ = engine.transport.execute(transport::TransportAction::Seek { seconds });
            }
            POSITION.with(|p| *p.borrow_mut() = Some(view.frame));
        }
    }
    let (changed, changes) = std::sync::mpsc::sync_channel(1);
    let recent = Arc::new(Recent {
        writing: Mutex::new(()),
        latest: Mutex::new(None),
        changed,
    });
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some(recent.clone());
    let latest = Arc::downgrade(&recent);
    LAYOUT.with(|slot| *slot.borrow_mut() = Some(recent));
    let weak = Arc::downgrade(engine);
    let _ = std::thread::Builder::new().name("viewport cache".into()).spawn(move || {
        // Let the layout settle before saving the viewport. A busy view
        // keeps one latest geometry and one wake, never a queue of frames.
        while changes.recv().is_ok() {
            while changes.recv_timeout(Duration::from_secs(2)).is_ok() {}
            let Some(engine) = weak.upgrade() else { break };
            let Some(recent) = latest.upgrade() else { break };
            save(&engine, &recent);
        }
    });
}
fn save(engine: &Engine, recent: &Recent) {
    let _writing = recent.writing.lock().unwrap_or_else(PoisonError::into_inner);
    let state = engine.transport.state();
    let Some((path, stamp)) = engine.picture_cache() else { return };
    let Some(mut layout) = recent.latest.lock().unwrap_or_else(PoisonError::into_inner).clone() else {
        return;
    };
    layout.seconds = Some(state.rate.seconds(state.position_at(engine.transport.now())).0);
    let Ok(bytes) = serde_json::to_vec(&(stamp, layout)) else { return };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    if let Ok(mut out) = options.create_new(true).write(true).open(&tmp) {
        let written = out.write_all(&bytes).is_ok();
        drop(out);
        if !written || fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(tmp);
        }
    }
}

#[test]
fn viewport_requires_the_same_document_and_valid_scale() {
    let view = Framed {
        zoom: 100.,
        scroll: 15.,
        top: 40.,
        rows: 1.,
    };
    let bytes = serde_json::to_vec(&("v1", view)).unwrap();
    assert_eq!(read(bytes.as_slice(), "v1").map(|place| place.frame), Some(view));
    assert_eq!(read(bytes.as_slice(), "v2"), None);
    assert_eq!(read(&bytes[..4], "v1"), None);
    let invalid = serde_json::to_vec(&("v1", Framed { zoom: 0., ..view })).unwrap();
    assert_eq!(read(invalid.as_slice(), "v1"), None);
}

#[test]
fn reopening_restores_expanded_folders_and_selection_together() {
    let mut t = timeline::Timeline::default();
    t.view.folded.push(track::TrackId(3));
    t.presence.tracks.push(track::TrackId(9));
    t.view.master = Some(true);
    t.view.automation = true;
    t.view.top = 123.;
    t.view.scroll = -0.06272172441287913;
    t.presence.edit_cursor = 42.;
    let mut place = Place::of(&t);
    place.seconds = Some(23.);
    let bytes = serde_json::to_vec(&("song", place)).unwrap();
    let saved = read(bytes.as_slice(), "song").unwrap();
    let mut opened = timeline::Timeline::default();
    opened.view.folded.push(track::TrackId(1));
    saved.apply(&mut opened);
    assert_eq!(opened, t);
    assert_eq!(saved.seconds, Some(23.));
}
