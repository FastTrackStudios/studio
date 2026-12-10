//! The Session tab set's pages (Session, Mixer, FX, Editor): the song
//! shown, opened in the engine in this process (`engine`), drawn by the
//! desktop's own views (`view-shell`'s `Shell`: the arrangement, the
//! mixer, the effect chain, the MIDI editor; the web app's Session tabs
//! are the same), every edit run on the engine's project as the desktop
//! runs it, saved to the song's `.session` a moment after the last.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use launcher_model::phone_page::SessionPage;
use project::{Project as _, ProjectState};
use setlist::{EntryId, SetlistId};
use studio_engine::Engine;
use timeline::Timeline;
use timeline_view_model::{Edit, Refusal};
use transport::Transport as _;
use view_shell::{Host, Shell, Shown, Source, View};

use crate::engine::PhoneEngine;

/// How long after the last edit the song is saved.
const SAVE_AFTER_MS: f64 = 1_500.0;

/// The view a Session page shows.
pub fn view_of(page: SessionPage) -> View {
    match page {
        SessionPage::Arrangement => View::Arrangement,
        SessionPage::Mixer => View::Mixer,
        SessionPage::Fx => View::Signal,
        SessionPage::Editor => View::MidiEditor,
    }
}

/// The song loaded in the engine, as the views see and edit it.
pub struct EngineSource {
    engine: Arc<Engine>,
    project: ProjectState,
    timeline: Timeline,
    /// The song entry the project was read on: another (the set rolled
    /// on) reads it again.
    entry: Option<EntryId>,
    phone: PhoneEngine,
    /// When the last unsaved edit was made, on the window's clock.
    unsaved: Option<f64>,
}

impl EngineSource {
    pub fn new(phone: PhoneEngine, engine: Arc<Engine>) -> EngineSource {
        let project = engine.project.state();
        let entry = phone.now().entry;
        EngineSource { engine, project, timeline: Timeline::default(), entry, phone, unsaved: None }
    }

    fn reread(&mut self) {
        self.project = self.engine.project.state();
        let state = &self.project;
        self.timeline = self.timeline.prune(|track| state.tracks.get(track).is_some(), |item| state.items.get(item).is_some(), |_| true);
    }

    /// What only the engine does (it listens to the audio), asked as the
    /// desktop asks it (`Engine::run`).
    fn ask(&mut self, asks: Vec<timeline_view_model::editing_ui::EngineAsk>) -> Result<(), Refusal> {
        use actions::Action;
        use timeline_view_model::editing_ui::EngineAsk;
        for ask in asks {
            let (action, folder) = match ask {
                EngineAsk::Editing(action) => (Action::Editing(action), None),
                EngineAsk::Edit(request) => (Action::Edit(request), None),
                EngineAsk::CompAnalysis { group, action } => (Action::CompAnalysis(actions::CompAnalysisRequest { group, action }), Some(group)),
            };
            let answer = self.engine.run(actions::Request { by: session::Author::LOCAL, action });
            match answer {
                Ok(Some(value)) => {
                    let best = serde_json::from_value::<comping::CompAnalysisAnswer>(value).ok();
                    if let (Some(folder), Some(comping::CompAnalysisAnswer::Best { choices, .. })) = (folder, best)
                        && let Some(Edit::Together(actions)) = timeline_view_model::editing_ui::apply_best_comp(&self.engine.project.state(), folder, &choices)
                    {
                        self.engine.project.execute_all(actions)?;
                    }
                }
                Ok(None) => {}
                Err(why) => {
                    tracing::warn!(error = %why, "studio-ios: the engine refused an ask");
                    return Err(Refusal::NoEngine);
                }
            }
        }
        Ok(())
    }
}

impl Source for EngineSource {
    fn project(&self) -> &ProjectState {
        &self.project
    }

    fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    fn playhead(&self, _now_ms: f64) -> f64 {
        let state = self.engine.transport.state();
        state.rate.seconds(state.position_at(self.engine.transport.now())).0.max(0.0)
    }

    fn shown(&self) -> Shown {
        let state = self.engine.transport.state();
        Shown { playing: state.playing, looping: state.looping }
    }

    fn execute(&mut self, edit: Edit, now_ms: f64) -> Result<(), Refusal> {
        match edit {
            Edit::Project(action) => {
                self.engine.project.execute(action)?;
                self.unsaved = Some(now_ms);
                self.reread();
            }
            Edit::Together(actions) => {
                self.engine.project.execute_all(actions)?;
                self.unsaved = Some(now_ms);
                self.reread();
            }
            Edit::Engine(asks) => {
                self.ask(asks)?;
                self.unsaved = Some(now_ms);
                self.reread();
            }
            Edit::Timeline(action) => self.timeline = self.timeline.apply(&action)?,
            Edit::Transport(action) => self.engine.transport.execute(action)?,
        }
        Ok(())
    }

    fn tick(&mut self, now_ms: f64) {
        let entry = self.phone.now().entry;
        if entry != self.entry {
            self.entry = entry;
            self.timeline = Timeline::default();
            self.reread();
        }
        if self.unsaved.is_some_and(|at| now_ms - at >= SAVE_AFTER_MS) {
            self.unsaved = None;
            save(&self.engine);
        }
    }
}

impl Drop for EngineSource {
    fn drop(&mut self) {
        if self.unsaved.is_some() {
            save(&self.engine);
        }
    }
}

fn save(engine: &Engine) {
    match engine.save() {
        Ok(file) => tracing::info!(file = %file.display(), "studio-ios: the song's edits saved"),
        Err(why) => tracing::warn!(error = %why, "studio-ios: the song's edits weren't saved"),
    }
}

fn now_ms() -> f64 {
    // layout:allow(static) the window's clock, a fn pointer the views take
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1_000.0
}

fn next_frame() -> Pin<Box<dyn Future<Output = ()>>> {
    Box::pin(futures_timer::Delay::new(std::time::Duration::from_micros(16_667)))
}

/// The engine, as a prop (compared by reference).
#[derive(Clone)]
pub struct EngineHandle(pub Arc<Engine>);

impl PartialEq for EngineHandle {
    fn eq(&self, other: &EngineHandle) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// A Session tab: song `entry` of `setlist` loaded in the engine (started
/// now if it isn't), its `page` drawn; or why it couldn't be.
#[component]
pub fn SessionPageView(page: SessionPage, setlist: SetlistId, entry: EntryId, phone: PhoneEngine) -> Element {
    // Made again for each song and view: a one-item keyed list remounts.
    let key = format!("{}-{}-{page:?}", setlist.0, entry.0);
    rsx! {
        for key in [key] {
            Loaded { key: "{key}", page, setlist: setlist.clone(), entry, phone: phone.clone() }
        }
    }
}

#[component]
fn Loaded(page: SessionPage, setlist: SetlistId, entry: EntryId, phone: PhoneEngine) -> Element {
    let loaded = use_hook(|| phone.load_song(&setlist, entry).map(EngineHandle));
    match loaded {
        Ok(engine) => rsx! { ViewsOf { view: view_of(page), phone: phone.clone(), engine } },
        Err(why) => rsx! {
            div { "data-home-session": "none", style: "flex:1; display:flex; align-items:center; justify-content:center; text-align:center; padding:24px 24px 120px; color:#9aa0aa; font:14px system-ui, sans-serif;",
                "The song didn't open: {why}"
            }
        },
    }
}

#[component]
fn ViewsOf(view: View, phone: PhoneEngine, engine: EngineHandle) -> Element {
    let host = use_hook(|| {
        let source: Rc<RefCell<dyn Source>> = Rc::new(RefCell::new(EngineSource::new(phone.clone(), engine.0.clone())));
        Host {
            windowed: true,
            presents: true,
            // Waveforms from the engine's peaks, as the desktop's arrangement draws them.
            peaks: Some(engine.0.peaks.clone()),
            media: Some(engine.0.media.clone()),
            ..Host::new(source, view, now_ms, next_frame)
        }
    });
    use_context_provider(|| host);
    rsx! {
        div { "data-home-session": "{view:?}", style: "position:absolute; inset:0 0 96px 0; overflow:hidden;", Shell {} }
    }
}
