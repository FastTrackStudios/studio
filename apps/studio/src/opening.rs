//! Opening a session in the app: its windows given the project before any
//! is shown, each reported to the load (`loading`'s Windows stage). The
//! app's start (`main.rs`'s splash) and the loading film run this.

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use loading::{Report, Stage};
use project::Project as _;
use studio_engine::Engine;

use crate::{hub::Hub, studio::Studio};

/// Every window given the project the engine opened, before any is shown:
/// each reported to the load as it has it. Gives up after `within`
/// (the windows then open as they are, and take the rest in as they run).
/// `between` runs between looks (the loading film draws the splash there).
pub fn catch_up(
    studios: &[Rc<RefCell<Studio>>],
    hub: &Rc<RefCell<Hub>>,
    engine: &Engine,
    now_ms: fn() -> f64,
    within: Duration,
    mut between: impl FnMut(),
) {
    let _span = tracing::info_span!("windows.catch_up", windows = studios.len()).entered();
    let want = engine.project.state();
    let (tracks, items) = (want.tracks.len(), want.items.all().len());
    drop(want);
    engine.loading.report(Report::Stage {
        stage: Stage::Windows,
        total: studios.len() as u64,
    });
    if let Some(first) = studios.first() {
        engine.loading.report(Report::Working {
            stage: Stage::Windows,
            name: first.borrow().who().name.clone(),
        });
    }
    let deadline = Instant::now() + within;
    let mut ready = vec![false; studios.len()];
    while ready.iter().any(|ready| !ready) && Instant::now() < deadline {
        hub.borrow_mut().receive(now_ms());
        for (studio, ready) in studios.iter().zip(ready.iter_mut()).filter(|(_, ready)| !**ready) {
            studio.borrow_mut().receive(now_ms());
            let has = studio.borrow().project();
            if has.tracks.len() == tracks && has.items.all().len() == items {
                *ready = true;
                engine.loading.item_once(Stage::Windows, &studio.borrow().who().name, 0);
            }
        }
        between();
        std::thread::sleep(Duration::from_millis(5));
    }
    if ready.iter().any(|ready| !ready) {
        tracing::warn!(
            within_s = within.as_secs(),
            "the windows open before they had the whole project: they take the rest in as they run"
        );
    }
}
