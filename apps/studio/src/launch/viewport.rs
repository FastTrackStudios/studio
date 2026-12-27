//! Remember only the viewport. The opening window uses the verified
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

fn read(mut source: impl Read, expected: &str) -> Option<Framed> {
    let mut bytes = Vec::new();
    source.by_ref().take(1025).read_to_end(&mut bytes).ok()?;
    if bytes.len() > 1024 {
        return None;
    }
    let (stamp, view): (String, Framed) = serde_json::from_slice(&bytes).ok()?;
    (stamp == expected
        && (timeline::MIN_ZOOM..=timeline::MAX_ZOOM).contains(&view.zoom)
        && (timeline::MIN_ROWS..=timeline::MAX_ROWS).contains(&view.rows)
        && view.scroll >= 0.
        && view.top >= 0.)
        .then_some(view)
}
thread_local! {
    // layout:allow(static) initial camera of the main window only
    static POSITION:RefCell<Option<Framed>>=const{RefCell::new(None)};
}
pub(crate) fn take_view() -> Option<Framed> {
    POSITION.with(|p| p.take())
}
struct Recent {
    latest: Mutex<Option<Framed>>,
    changed: std::sync::mpsc::SyncSender<()>,
}
thread_local! {
    // layout:allow(static) only the launching window publishes its arrangement geometry
    static LAYOUT:RefCell<Option<Arc<Recent>>>=const {RefCell::new(None)};
}
pub(crate) fn drawn(view: &timeline::View) {
    LAYOUT.with(|slot| {
        if let Some(recent) = slot.borrow().as_ref() {
            *recent.latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(Framed::of(view));
            let _ = recent.changed.try_send(());
        }
    });
}
pub(crate) fn keep(engine: &Arc<Engine>, platform: &crate::screen::Platform) {
    if let Some((path, stamp)) = engine.picture_cache()
        && let Ok(file) = fs::File::open(path)
    {
        if let Some(view) = read(file, &stamp) {
            let mut studio = platform.studio.borrow_mut();
            let by = studio.who().author;
            for action in view.actions(&Framed::of(&studio.timeline().view)) {
                let _ = studio.execute(actions::Request { by, action: action.into() }, (platform.now_ms)());
            }
            POSITION.with(|p| *p.borrow_mut() = Some(view));
        }
    }
    let (changed, changes) = std::sync::mpsc::sync_channel(1);
    let recent = Arc::new(Recent {
        latest: Mutex::new(None),
        changed,
    });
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
            let layout = recent.latest.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(layout) = layout {
                save(&engine, layout);
            }
        }
    });
}
fn save(engine: &Engine, layout: Framed) {
    let Some((path, stamp)) = engine.picture_cache() else { return };
    if engine.transport.state().playing {
        return;
    }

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
    assert_eq!(read(bytes.as_slice(), "v1"), Some(view));
    assert_eq!(read(bytes.as_slice(), "v2"), None);
    assert_eq!(read(&bytes[..4], "v1"), None);
    let invalid = serde_json::to_vec(&("v1", Framed { zoom: 0., ..view })).unwrap();
    assert_eq!(read(invalid.as_slice(), "v1"), None);
}
