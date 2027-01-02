//! The set heard: the web audio engine (`apps/studio-web/engine-assembly`, served
//! at `<base>/engine/` by `just web-engine`) as the page's [`ShowPlayer`],
//! for the modes that need sound (Synced, Follow, Full: the Session page's
//! switch, or `?mode=`; Control, the default, fetches none of it). It opens on the first press that plays
//! (the browser lets audio start from a press), its media through Drive's
//! signed URLs (`DriveMedia`; the made-up library's plain ranges), and
//! loads each song's session as the set reaches it. Its playhead is then
//! where the set is; a show link (`?follow=`) has it follow another device's
//! transport. Until it's open, and for the song and the guide it keeps,
//! a [`ClockPlayer`] does the bookkeeping. In an app that hears only each
//! song's reference (Ignition, FastTrackStudio) the clock is the set
//! throughout: the lights and the chart go on whether or not the sound can,
//! and the sound is kept where they are ([`astray`]).

#![cfg_attr(
    not(all(feature = "session-pages", feature = "signal-pages")),
    allow(
        dead_code,
        reason = "the engine's controls are the Session views' (edits, closing) and Signal's (its input's track): a page without either opens less of it"
    )
)]

use std::cell::RefCell;
use std::rc::Rc;

use launcher_model::device_mode::Mode;
use project::{ProjectAction, ProjectState};
use show_position::{ShowAction, ShowError, ShowPlayer, ShowPosition, SongOf};

use crate::library::Library;
use crate::show::ClockPlayer;
use crate::show::now_ms;

/// Where the engine's module and scripts are served.
pub fn engine_base() -> String {
    format!("{}/engine/", crate::browser::app())
}

/// A mode by the name the switch gives it, any case (`?mode=`).
pub fn mode_named(name: &str) -> Option<Mode> {
    Mode::ALL.into_iter().find(|mode| mode.name().eq_ignore_ascii_case(name))
}

/// The media id of an item's `source` in the song whose folder is `folder`
/// (its Drive tree path): the Drive tree path of the file (`source` names
/// it from the song's folder, as the desktop writes it), whose hash is
/// signed; on plain ranges, the file's name under the media URL.
pub fn media_id(folder: &str, source: &str, plain: bool) -> String {
    let source = source.trim_start_matches("./");
    if plain {
        return source.rsplit('/').next().unwrap_or(source).to_owned();
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in source.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Each audio item's `source` in `project` (as JSON) made `id(source)`.
pub fn rename_media(project: &mut serde_json::Value, id: &dyn Fn(&str) -> String) {
    match project {
        serde_json::Value::Array(values) => values.iter_mut().for_each(|value| rename_media(value, id)),
        serde_json::Value::Object(object) => {
            if object.get("kind").and_then(serde_json::Value::as_str) == Some("audio")
                && let Some(source) = object.get_mut("data").and_then(|data| data.get_mut("source"))
                && let Some(named) = source.as_str()
            {
                *source = serde_json::Value::String(id(named));
            }
            object.values_mut().for_each(|value| rename_media(value, id));
        }
        _ => {}
    }
}

/// What is heard of `song` in `store`, as the desktop's engine hears it: its
/// project in the key its set plays it in, by its reference alone when that is
/// what `hears` or the set says, and the folder it's in. `None`: its session
/// isn't here yet.
pub fn heard_of(store: &studio_web_assembly::Store, song: &SongOf, hears: Hears) -> Option<(ProjectState, String)> {
    use setlist::SetlistStore as _;
    let id = setlist::SetlistId(song.setlist.clone());
    let order = crate::library::running_order(store, &id)?;
    let read = crate::library::read_song(store, &order, song.song)?;
    // With no reading of it at all, its file hasn't come.
    if read.none.is_some() && read.project == ProjectState::default() {
        return None;
    }
    let songs = order.songs();
    let folder = match &songs.get(song.song)?.what {
        launcher_model::RowKind::Song { folder: Some(folder), .. } => crate::library::doc_path(std::path::Path::new(folder))
            .map(|path| path.0)
            .unwrap_or_default(),
        _ => String::new(),
    };
    let project = crate::library::in_its_sets_key(store, &order, &read).unwrap_or(read.project);
    let hear = match hears {
        Hears::Tracks => setlist::Hearing::Stems,
        Hears::References => setlist::Hearing::Reference,
        Hears::AsTheSetSays => store.setlists().get(&id).map(|set| set.details.hear).unwrap_or_default(),
    };
    let heard = match hear.is_reference() {
        true => reference_playback::reference_playback(&project, |kind| matches!(kind, "audio" | "midi"), hear.guide()),
        false => project,
    };
    Some((heard, folder))
}

/// The built-in that plays a kit of layered sounds, which the browser's
/// engine doesn't have.
const KIT: &str = "layers";

/// What the page says of `project`'s kits: they are silent here. `None`: it
/// has none that is on.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser's engine lacks them"))]
fn silent_kits(project: &ProjectState) -> Option<String> {
    let has_one = |track: &track::Track| {
        let chain = project.effects.chain(effect_chains::Owner::Track(track.id));
        let mut blocks = chain.into_iter().flat_map(|chain| &chain.lanes).flat_map(|lane| &lane.blocks);
        blocks.any(|block| block.kind.processor().id == KIT && !block.bypass && !block.unloaded)
    };
    let names: Vec<&str> = project
        .tracks
        .all()
        .iter()
        .filter(|track| has_one(track))
        .map(|track| track.name.as_str())
        .collect();
    match names[..] {
        [] => None,
        [name] => Some(format!("{name} is silent here: a drum kit plays only in the desktop app for now.")),
        _ => Some(format!(
            "{} are silent here: a drum kit plays only in the desktop app for now.",
            names.join(", ")
        )),
    }
}

/// How the engine reaches its media.
#[derive(Debug, Clone, PartialEq)]
pub enum Media {
    /// Drive's API at this base, the org's files signed.
    Drive { api: String, org: String },
    /// Plain range requests under a URL (the made-up library).
    Plain(String),
}

/// What a page has edited and not put in the store yet, if it has any: a
/// thumb's page waits for the edits to rest. Put there before a song is read
/// for the engine, which would play it without them.
#[derive(Clone, Default)]
pub struct Rests(Rc<RefCell<Option<Rc<dyn Fn()>>>>);

#[cfg_attr(not(feature = "session-pages"), allow(dead_code, reason = "only a page that edits has any"))]
impl Rests {
    /// From now on `save` puts them there.
    pub fn held_by(&self, save: Rc<dyn Fn()>) {
        *self.0.borrow_mut() = Some(save);
    }

    /// The page of `save` is gone; another's stays.
    pub fn let_go(&self, save: &Rc<dyn Fn()>) {
        self.0.borrow_mut().take_if(|held| Rc::ptr_eq(held, save));
    }

    fn save(&self) {
        // Let go of first: a save reads the page again.
        let save = self.0.borrow().clone();
        if let Some(save) = save {
            save();
        }
    }
}

/// The engine as it opens: nothing yet, opening, open.
#[derive(Default)]
struct Engine {
    #[cfg(target_arch = "wasm32")]
    js: Option<wasm_bindgen::JsValue>,
    /// What it sounds through, made in the press that plays.
    #[cfg(target_arch = "wasm32")]
    context: Option<wasm_bindgen::JsValue>,
    /// The reference is being brought to the clock; and it's to be once more after.
    #[cfg(target_arch = "wasm32")]
    bringing: bool,
    #[cfg(target_arch = "wasm32")]
    again: bool,
    /// When it was brought last, on the page's clock.
    #[cfg(target_arch = "wasm32")]
    brought: f64,
    opening: bool,
    /// The song whose session the engine holds.
    loaded: Option<SongOf>,
    /// The song that didn't load, until something is asked again.
    refused: Option<SongOf>,
    /// The song on has no session here yet.
    waiting: Option<Waits>,
    /// Its session is being fetched again.
    #[cfg(target_arch = "wasm32")]
    fetching: bool,
    /// What the set said of the song loaded: a change of it is heard.
    said: Option<Said>,
    /// What to do on the song loaded, latest last.
    queued: Vec<ShowAction>,
    /// The queue is being done: one at a time.
    #[cfg(target_arch = "wasm32")]
    draining: bool,
    /// Edits made on every session loaded: the page's inputs (Signal's track).
    inputs: Vec<ProjectAction>,
    /// The page's edits still to come to the store.
    rests: Rests,
    /// How many edits were made: one made while a song loads isn't in it.
    edits: u64,
    /// Let go: nothing more is done.
    closed: bool,
    /// What of the song loaded it can't play, in words.
    silent: Option<String>,
    /// The song that's heard through its mastering section, loaded or not yet.
    mastering: Option<SongOf>,
    /// Why it didn't open.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser opens it"))]
    failed: Option<String>,
}

/// Further from the clock than this (seconds), the reference is brought to it.
#[cfg(any(test, target_arch = "wasm32"))]
const APART: f64 = 0.2;
/// How long the reference has to settle once brought, before it's looked at again, ms.
#[cfg(target_arch = "wasm32")]
const SETTLING: f64 = 2_000.0;

/// Whether the reference isn't where the clock is, each at its seconds and
/// playing or not; `None`: the engine hasn't the clock's song.
#[cfg(any(test, target_arch = "wasm32"))]
fn astray((at, plays): (f64, bool), sound: Option<(f64, bool)>) -> bool {
    match sound {
        Some((heard, true)) => !plays || (at - heard).abs() > APART,
        Some((_, false)) | None => plays,
    }
}

/// How long until a session that wasn't here is looked for again, ms.
const LOOKED_FOR: f64 = 500.0;
/// How long a session is waited for before it's fetched again, and between
/// two times, ms.
const FETCHED_AGAIN: f64 = 5_000.0;
/// How long a song stands waiting for its session before the set goes on
/// without its sound, ms. It's still looked for, and joins in when it comes.
const STANDS_FOR: f64 = 10_000.0;

/// A song whose session isn't here yet. Times on the page's clock, ms.
#[derive(Debug, Clone, PartialEq)]
struct Waits {
    song: SongOf,
    since: f64,
    looked: f64,
    fetched: f64,
    /// It stood long enough: the set goes on without its sound.
    goes_on: bool,
}

/// What a session that isn't here asks for now.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Missing {
    fetch: bool,
    /// From this moment the set goes on without it.
    goes_on: bool,
}

/// What a set says of how one of its songs is heard.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Said {
    entry: setlist::EntryId,
    key: Option<song_key::Key>,
    hear: Option<setlist::Hearing>,
}

/// What of a set's songs is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hears {
    /// All of each song's tracks.
    Tracks,
    /// Only each song's reference: the lights and the lyrics go by the
    /// page's clock, and the sound is brought to it.
    References,
    /// What the set says (`Details::hear`), beside a rig.
    AsTheSetSays,
}

/// What the engine does next.
#[derive(Debug, PartialEq)]
enum Next {
    /// The session of the song the set is on.
    Load(SongOf),
    /// Asked of the song it holds.
    Do(ShowAction),
    Rest,
}

impl Engine {
    /// The set being on `song`: its session first, whatever was asked of
    /// another is over.
    fn next(&mut self, song: Option<&SongOf>) -> Next {
        match song {
            Some(song) if self.loaded.as_ref() != Some(song) => {
                self.queued.clear();
                match self.refused.as_ref() == Some(song) {
                    true => Next::Rest,
                    false => Next::Load(song.clone()),
                }
            }
            _ if self.queued.is_empty() => Next::Rest,
            _ => Next::Do(self.queued.remove(0)),
        }
    }

    /// `song` is loaded: whether it starts through its mastering section.
    /// Another than was asked for starts as its mix, and ends the asking.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser loads it"))]
    fn starts_mastered(&mut self, song: &SongOf) -> bool {
        self.mastering.take_if(|asked| asked != song);
        self.mastering.is_some()
    }

    /// Whether the session of `song` is on its way, or being loaded.
    fn comes(&self, song: Option<&SongOf>) -> bool {
        #[cfg(target_arch = "wasm32")]
        let open = self.js.is_some() || self.opening;
        #[cfg(not(target_arch = "wasm32"))]
        let open = self.waiting.is_some();
        open && song.is_some() && self.loaded.as_ref() != song && self.refused.as_ref() != song && !self.goes_on(song)
    }

    /// Whether the set goes on without the sound of `song`.
    fn goes_on(&self, song: Option<&SongOf>) -> bool {
        self.waiting
            .as_ref()
            .is_some_and(|waits| waits.goes_on && Some(&waits.song) == song)
    }

    /// The session of `song` was looked for `now`, and isn't here.
    fn missing(&mut self, song: &SongOf, now: f64) -> Missing {
        let waits = match &mut self.waiting {
            Some(waits) if waits.song == *song => waits,
            other => other.insert(Waits {
                song: song.clone(),
                since: now,
                looked: now,
                fetched: now,
                goes_on: false,
            }),
        };
        waits.looked = now;
        let missing = Missing {
            fetch: now - waits.fetched >= FETCHED_AGAIN,
            goes_on: !waits.goes_on && now - waits.since >= STANDS_FOR,
        };
        if missing.fetch {
            waits.fetched = now;
        }
        waits.goes_on |= missing.goes_on;
        missing
    }

    /// Whether the session `song` waits for is to be looked for again.
    fn looks_again(&self, song: Option<&SongOf>, now: f64) -> bool {
        song.is_some() && self.loaded.as_ref() != song && self.waiting.as_ref().is_some_and(|waits| now - waits.looked >= LOOKED_FOR)
    }
}

/// What a song is heard through: what the engine with it says (`heard`; none
/// has it yet), and `asked` only for what it still waits for.
#[cfg(feature = "session-pages")]
fn through(asked: bool, heard: Option<&str>) -> session_touch::Through {
    use session_touch::Through;
    match (heard, asked) {
        (Some("mastered"), _) => Through::Mastering,
        (Some("nothing"), true) => Through::Nothing,
        (_, true) => Through::Waits,
        (_, false) => Through::Mix,
    }
}

/// The engine, as the set's player.
#[derive(Clone)]
pub struct EnginePlayer {
    clock: Rc<ClockPlayer>,
    engine: Rc<RefCell<Engine>>,
    library: Library,
    media: Media,
    follow: Option<String>,
    hears: Hears,
}

impl EnginePlayer {
    pub fn new(library: Library, media: Media, follow: Option<String>, hears: Hears) -> EnginePlayer {
        EnginePlayer {
            clock: Rc::default(),
            engine: Rc::default(),
            library,
            media,
            follow,
            hears,
        }
    }

    /// What `rests` holds is in the store before a song is read from it.
    pub fn saves_first(&self, rests: Rests) {
        self.engine.borrow_mut().rests = rests;
    }

    /// Where project edits go on the engine's copy (the views' edits).
    pub fn forward(&self) -> Rc<dyn Fn(&ProjectAction)> {
        let engine = self.engine.clone();
        Rc::new(move |action: &ProjectAction| {
            engine.borrow_mut().edits += 1;
            #[cfg(target_arch = "wasm32")]
            if let Some(js) = engine.borrow().js.clone() {
                web::act(&js, action);
            }
            #[cfg(not(target_arch = "wasm32"))]
            let _ = action;
        })
    }

    /// `song` through its mastering section, or its mix: until another is
    /// loaded. Said before it's loaded, it's so from its first sound.
    #[cfg(feature = "session-pages")]
    pub fn hear_mastering(&self, song: &SongOf, on: bool) {
        let mut engine = self.engine.borrow_mut();
        engine.mastering = on.then(|| song.clone());
        #[cfg(target_arch = "wasm32")]
        if let (Some(js), Some(loaded)) = (engine.js.clone(), &engine.loaded) {
            let on = engine.mastering.as_ref() == Some(loaded);
            wasm_bindgen_futures::spawn_local(web::mastering(js, on));
        }
    }

    /// What `song` is heard through, as the engine last said it and never as
    /// it was asked, and how much louder the section makes it, dB (to a
    /// tenth), while it's asked for.
    #[cfg(feature = "session-pages")]
    pub fn mastering(&self, song: &SongOf) -> (session_touch::Through, Option<f64>) {
        let engine = self.engine.borrow();
        let on = engine.mastering.as_ref() == Some(song);
        #[cfg(target_arch = "wasm32")]
        let heard = engine
            .js
            .as_ref()
            .filter(|_| engine.loaded.as_ref() == Some(song))
            .and_then(web::heard_through);
        #[cfg(not(target_arch = "wasm32"))]
        let heard = None::<String>;
        #[cfg(target_arch = "wasm32")]
        let louder = engine
            .js
            .as_ref()
            .filter(|_| on && engine.loaded.as_ref() == Some(song))
            .and_then(web::mastering_louder_db);
        #[cfg(not(target_arch = "wasm32"))]
        let louder = None::<f64>;
        (through(on, heard.as_deref()), louder.map(|db| (db * 10.0).round() / 10.0))
    }

    /// Each strip's meter as the engine last said it; none before it's open.
    #[cfg(feature = "session-pages")]
    pub fn levels(&self) -> Vec<(mixer::StripId, mixer::Levels)> {
        #[cfg(target_arch = "wasm32")]
        if let Some(js) = &self.engine.borrow().js {
            return web::levels(js);
        }
        Vec::new()
    }

    /// What of the song it has loaded it can't play, for the page to say.
    #[must_use]
    pub fn silent(&self) -> Option<String> {
        let engine = self.engine.borrow();
        engine.silent.clone().filter(|_| engine.loaded.is_some())
    }

    /// The session of `song`, as JSON for the engine, each item's media
    /// named by its id ([`media_id`]). `None`: it isn't here yet.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser's engine loads it"))]
    fn project_json(&self, song: &SongOf) -> Option<String> {
        let rests = self.engine.borrow().rests.clone();
        rests.save();
        let plain = matches!(self.media, Media::Plain(_));
        let (heard, folder) = heard_of(&self.library.store, song, self.hears)?;
        let mut project = serde_json::to_value(&heard).ok()?;
        rename_media(&mut project, &|source| media_id(&folder, source, plain));
        serde_json::to_string(&project).ok()
    }

    /// What the engine would load of `song` now.
    #[cfg(test)]
    pub fn reads(&self, song: &SongOf) -> Option<String> {
        self.project_json(song)
    }

    /// The session of `song` given to `load` as it's edited now, and again
    /// when it was edited meanwhile: an edit made then reaches no engine.
    /// `None`: it isn't here yet.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser's engine loads it"))]
    async fn loads(&self, song: &SongOf, load: impl AsyncFn(String) -> Result<(), String>) -> Option<Result<(), String>> {
        loop {
            let edits = self.engine.borrow().edits;
            let project = self.project_json(song)?;
            let took = load(project).await;
            let is_behind = {
                let engine = self.engine.borrow();
                engine.edits != edits && !engine.closed
            };
            if took.is_err() || !is_behind || self.clock.position().song.as_ref() != Some(song) {
                return Some(took);
            }
        }
    }

    /// Where the song stands while its session is on its way: it starts from
    /// there when it comes, so nobody misses its beginning.
    fn stands(&self) -> Option<f64> {
        let clock = self.clock.position();
        let on_its_way = self.hears != Hears::References && self.engine.borrow().comes(clock.song.as_ref());
        on_its_way.then_some(clock.seconds)
    }

    /// What the set says of `song` now.
    fn said_of(&self, song: &SongOf) -> Option<Said> {
        use setlist::SetlistStore as _;
        let sets = self.library.store.setlists();
        let id = setlist::SetlistId(song.setlist.clone());
        let order = crate::library::running_order(&self.library.store, &id)?;
        let entry = order.songs().get(song.song)?.entry;
        let set = sets.get(&id)?;
        let piece = set.entries.iter().find(|each| each.id == entry).map(|each| &each.piece);
        let key = match piece {
            Some(setlist::Piece::Song { key, .. }) => *key,
            _ => None,
        };
        // Only what plays as the set says listens to it.
        let hear = (self.hears == Hears::AsTheSetSays).then_some(set.details.hear);
        Some(Said { entry, key, hear })
    }

    /// The set may have changed: a song it says otherwise of (its key, what
    /// is heard) is loaded again, and goes on from where it is.
    pub fn refreshed(&self) {
        let (loaded, said) = {
            let engine = self.engine.borrow();
            (engine.loaded.clone(), engine.said)
        };
        let Some(song) = loaded.filter(|song| self.said_of(song) != said) else {
            return;
        };
        let at = self.position();
        if at.song.as_ref() == Some(&song) {
            // Where it's heard is where it goes on: never a press refused.
            let _ = self.clock.act(&ShowAction::Seek { seconds: at.at(now_ms()) });
        }
        self.engine.borrow_mut().loaded = None;
        #[cfg(target_arch = "wasm32")]
        match self.hears {
            Hears::References => web::bring(self.clone()),
            Hears::Tracks | Hears::AsTheSetSays => web::drain(self.clone()),
        }
    }

    /// The clock goes on from where the song stood.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser waits for a session"))]
    fn goes_on(&self) {
        let seconds = self.clock.position().seconds;
        let _ = self.clock.act(&ShowAction::Seek { seconds });
    }

    /// The engine let go: stopped, its context closed.
    pub fn close(&self) {
        let mut engine = self.engine.borrow_mut();
        engine.closed = true;
        engine.queued.clear();
        #[cfg(target_arch = "wasm32")]
        if let Some(js) = engine.js.take() {
            web::close(&js);
        }
    }

    /// `actions` made on the session loaded now and on every one after
    /// (an input's track: Signal's rig heard through it).
    pub fn keep_inputs(&self, actions: Vec<ProjectAction>) {
        #[cfg(target_arch = "wasm32")]
        if let (Some(js), true) = (self.engine.borrow().js.clone(), self.engine.borrow().loaded.is_some()) {
            actions.iter().for_each(|action| web::act(&js, action));
        }
        self.engine.borrow_mut().inputs = actions;
    }

    /// The engine's page-side object once open, opened now if it isn't
    /// (a press made this happen: the browser lets audio start).
    ///
    /// # Errors
    ///
    /// It didn't open (why), or was let go.
    #[cfg(target_arch = "wasm32")]
    pub async fn opened(&self) -> Result<wasm_bindgen::JsValue, String> {
        let start = {
            let mut engine = self.engine.borrow_mut();
            let start = engine.js.is_none() && !engine.opening && !engine.closed;
            if start {
                engine.opening = true;
            }
            start
        };
        if start {
            web::open(self.clone());
        }
        loop {
            {
                let engine = self.engine.borrow();
                if let Some(js) = &engine.js {
                    return Ok(js.clone());
                }
                if engine.closed {
                    return Err("the engine was let go".into());
                }
                if !engine.opening {
                    return Err(engine.failed.clone().unwrap_or_else(|| "the engine didn't open".into()));
                }
            }
            crate::browser::next_frame().await;
        }
    }
}

impl ShowPlayer for EnginePlayer {
    fn act(&self, action: &ShowAction) -> Result<(), ShowError> {
        if self.engine.borrow().refused.is_some() {
            // It went on without its sound; asked for again, it's from here.
            let seconds = self.clock.position().at(now_ms());
            let _ = self.clock.act(&ShowAction::Seek { seconds });
        }
        let stands = self.stands();
        self.clock.act(action)?;
        if let (Some(seconds), ShowAction::Pause | ShowAction::Play) = (stands, action) {
            // Not heard yet: it hasn't moved from there.
            self.clock.act(&ShowAction::Seek { seconds })?;
        }
        let opened = {
            let mut engine = self.engine.borrow_mut();
            engine.refused = None;
            // A reference goes by the clock, which has done it.
            if self.hears != Hears::References {
                engine.queued.push(action.clone());
            }
            #[cfg(target_arch = "wasm32")]
            let open = engine.js.is_some();
            #[cfg(not(target_arch = "wasm32"))]
            let open = false;
            let start = !open
                && !engine.opening
                && !engine.closed
                && matches!(action, ShowAction::PlayFrom { .. } | ShowAction::Play | ShowAction::Cue { .. });
            if start {
                engine.opening = true;
            }
            (open, start)
        };
        #[cfg(target_arch = "wasm32")]
        if matches!(action, ShowAction::PlayFrom { .. } | ShowAction::Play) {
            // In the press: a browser that held the sound lets it go on.
            web::resume(&self.engine.borrow().context);
        }
        #[cfg(target_arch = "wasm32")]
        match opened {
            (true, _) if self.hears == Hears::References => web::bring(self.clone()),
            (true, _) => web::drain(self.clone()),
            (false, true) => web::open(self.clone()),
            _ => {}
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = opened;
        Ok(())
    }

    fn position(&self) -> ShowPosition {
        #[cfg(target_arch = "wasm32")]
        let cut_off = web::cut_off(&self.engine.borrow().context);
        #[cfg(target_arch = "wasm32")]
        if cut_off && self.hears != Hears::References && self.clock.position().playing {
            // It doesn't burst out by itself minutes later: Play goes on.
            let _ = self.act(&ShowAction::Pause);
        }
        let kept = self.clock.position();
        #[cfg(target_arch = "wasm32")]
        if self.hears == Hears::References {
            web::keep_up(self, &kept);
        } else {
            let again = self.engine.borrow().looks_again(kept.song.as_ref(), now_ms());
            if again {
                web::drain(self.clone());
            }
            let engine = self.engine.borrow();
            if let (Some(js), true) = (&engine.js, engine.loaded.is_some() && engine.loaded == kept.song)
                && let Some((seconds, playing)) = web::playhead(js)
            {
                return ShowPosition {
                    seconds,
                    playing: playing && !cut_off,
                    stamp: now_ms(),
                    ..kept
                };
            }
        }
        match self.stands() {
            Some(seconds) => ShowPosition {
                seconds,
                stamp: now_ms(),
                ..kept
            },
            None => kept,
        }
    }

    fn renumbered(&self, to: usize) {
        let was = self.clock.position().song;
        self.clock.renumbered(to);
        let mut engine = self.engine.borrow_mut();
        if engine.mastering.is_some() && engine.mastering == was {
            engine.mastering = self.clock.position().song;
        }
        // The session it holds is that song's still.
        if engine.loaded.is_some() && engine.loaded == was {
            engine.loaded = self.clock.position().song;
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    //! The page's side of `web/engine/js/studio-engine.js`.

    use js_sys::{Function, Object, Promise, Reflect};
    use project::ProjectAction;
    use show_position::{ShowAction, ShowPlayer as _, ShowPosition, SongOf};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;

    /// The longest a place's sound is waited for before it plays with what is here.
    const FETCHING: std::time::Duration = std::time::Duration::from_secs(4);

    use super::{EnginePlayer, Hears, Media, Next, SETTLING, astray, engine_base, heard_of, now_ms, silent_kits};

    fn words(why: JsValue) -> String {
        why.as_string()
            .or_else(|| why.dyn_ref::<js_sys::Error>().map(|error| String::from(error.message())))
            .unwrap_or_else(|| format!("{why:?}"))
    }

    fn call(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let method: Function = Reflect::get(object, &name.into())
            .map_err(words)?
            .dyn_into()
            .map_err(|_| format!("no {name}"))?;
        method.apply(object, &args.iter().collect::<js_sys::Array>()).map_err(words)
    }

    async fn ask(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let answer = call(object, name, args)?;
        match answer.dyn_into::<Promise>() {
            Ok(promise) => JsFuture::from(promise).await.map_err(words),
            Err(plain) => Ok(plain),
        }
    }

    fn set(object: &Object, key: &str, value: &JsValue) {
        let _ = Reflect::set(object, &key.into(), value);
    }

    async fn import(url: &str) -> Result<JsValue, String> {
        let importer = Function::new_with_args("url", "return import(url)");
        let promise: Promise = importer
            .call1(&JsValue::NULL, &url.into())
            .map_err(words)?
            .dyn_into()
            .map_err(|_| "import gave no promise".to_owned())?;
        JsFuture::from(promise).await.map_err(words)
    }

    /// `new Class(args…)`.
    fn construct(module: &JsValue, class: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let class: Function = Reflect::get(module, &class.into())
            .map_err(words)?
            .dyn_into()
            .map_err(|_| format!("no {class}"))?;
        Reflect::construct(&class, &args.iter().collect::<js_sys::Array>()).map_err(words)
    }

    /// The engine opened in its own context, then what was asked of it done.
    /// The context is made here, in the press: a browser lets audio start from one.
    pub fn open(player: EnginePlayer) {
        let made = context();
        if let Ok(context) = &made {
            let context = Some(context.clone());
            resume(&context);
            player.engine.borrow_mut().context = context;
        }
        wasm_bindgen_futures::spawn_local(async move {
            let engine = match made {
                Ok(context) => match opened(&player, &context).await {
                    Ok(engine) => Ok(engine),
                    Err(why) => {
                        // The next press makes one of its own; a browser allows only a few.
                        player.engine.borrow_mut().context = None;
                        let _ = call(&context, "close", &[]);
                        Err(why)
                    }
                },
                Err(why) => Err(why),
            };
            match engine {
                Ok(js) => {
                    let mut engine = player.engine.borrow_mut();
                    engine.opening = false;
                    // Let go while it opened: closed again at once.
                    if engine.closed {
                        close(&js);
                        return;
                    }
                    said("open");
                    engine.js = Some(js);
                }
                Err(why) => {
                    said(&format!("failed: {why}"));
                    if player.stands().is_some() {
                        player.goes_on();
                    }
                    let mut engine = player.engine.borrow_mut();
                    engine.opening = false;
                    engine.failed = Some(why);
                    engine.queued.clear();
                    return;
                }
            }
            match player.hears {
                Hears::References => bring(player),
                Hears::Tracks | Hears::AsTheSetSays => drain(player),
            }
        });
    }

    /// The engine's state on the page's root (`data-engine`), for whoever looks.
    fn said(state: &str) {
        if let Some(root) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.document_element())
        {
            let _ = root.set_attribute("data-engine", state);
        }
    }

    /// A context to sound through.
    fn context() -> Result<JsValue, String> {
        let window = web_sys::window().ok_or("no window")?;
        let audio_context: Function = Reflect::get(&window, &"AudioContext".into())
            .map_err(words)?
            .dyn_into()
            .map_err(|_| "no AudioContext".to_owned())?;
        let options = Object::new();
        set(&options, "latencyHint", &"interactive".into());
        let context = Reflect::construct(&audio_context, &js_sys::Array::of1(&options)).map_err(words)?;
        // Without it, a sound the browser takes waits for a press.
        let _ = Function::new_with_args("context", GOES_ON).call1(&JsValue::NULL, &context);
        Ok(context)
    }

    /// The browser takes a page's sound (a call, another app) and gives
    /// nothing back unasked: asked for five seconds, then left until a press.
    const GOES_ON: &str = "
        let since = null;
        const over = () => performance.now() - since > 5000;
        const ask = () => {
            if (since === null || over() || context.state === 'closed') return;
            const resumed = context.resume();
            if (resumed && resumed.catch) resumed.catch(() => {});
            setTimeout(ask, 500);
        };
        context.addEventListener('statechange', () => {
            if (context.state === 'running' || context.state === 'closed') since = null;
            else if (since === null) { since = performance.now(); setTimeout(ask, 0); }
        });
        context.pressed = () => { if (since !== null) { since = performance.now(); ask(); } };
        context.cutOff = () => since !== null && over();
    ";

    /// Whether the browser took the sound, too long ago for it to go on by itself.
    pub fn cut_off(context: &Option<JsValue>) -> bool {
        context
            .as_ref()
            .and_then(|context| call(context, "cutOff", &[]).ok())
            .is_some_and(|cut| cut.is_truthy())
    }

    /// The context asked to sound, if there is one: it does when the browser lets it.
    pub fn resume(context: &Option<JsValue>) {
        if let Some(context) = context {
            let _ = call(context, "resume", &[]);
            let _ = call(context, "pressed", &[]);
        }
    }

    /// Whether the browser gives the engine its sound now.
    pub fn runs(js: &JsValue) -> bool {
        Reflect::get(js, &"context".into())
            .and_then(|context| Reflect::get(&context, &"state".into()))
            .is_ok_and(|state| state.as_string().as_deref() == Some("running"))
    }

    async fn opened(player: &EnginePlayer, context: &JsValue) -> Result<JsValue, String> {
        let module = import(&format!("{}studio-engine.js", engine_base()))
            .await
            .map_err(|why| format!("the engine isn't served here ({why})"))?;
        let media = match &player.media {
            Media::Drive { api, org } => {
                let options = Object::new();
                set(&options, "api", &api.as_str().into());
                set(&options, "space", &org.as_str().into());
                // An id is a tree path: signed by the hash Drive lists for it.
                let hashes = player.library.hashes.clone();
                let source = Closure::<dyn Fn(JsValue) -> JsValue>::new(move |id: JsValue| {
                    let id = id.as_string().unwrap_or_default();
                    let body = Object::new();
                    let hash = drive_access::DocPath::new(&id).and_then(|path| hashes.borrow().get(&path).cloned());
                    match hash {
                        Some(hash) => set(&body, "hash", &hash.into()),
                        None => set(&body, "hash", &id.into()),
                    }
                    body.into()
                });
                set(&options, "source", source.as_ref());
                source.forget();
                let fresh = Closure::<dyn Fn() -> Promise>::new(|| {
                    wasm_bindgen_futures::future_to_promise(async {
                        let token = studio_web_assembly::sign_in::fresh_token(60_000.0).await;
                        Ok(token.map_or(JsValue::NULL, JsValue::from))
                    })
                });
                set(&options, "fresh", fresh.as_ref());
                fresh.forget();
                construct(&module, "DriveMedia", &[options.into()])?
            }
            Media::Plain(base) => construct(&module, "HttpRangeMedia", &[base.as_str().into()])?,
        };
        let open = Object::new();
        set(&open, "context", context);
        set(&open, "media", &media);
        let origin = web_sys::window().ok_or("no window")?.location().origin().map_err(words)?;
        set(&open, "dist", &format!("{origin}{}", engine_base()).into());
        let class = Reflect::get(&module, &"StudioEngine".into()).map_err(words)?;
        let engine = ask(&class, "open", &[open.into()]).await?;
        let _ = ask(context, "resume", &[]).await;
        if let Some(url) = &player.follow {
            call(&engine, "follow", &[url.as_str().into()])?;
        }
        Ok(engine)
    }

    /// The reference brought to the clock if it strayed (loaded late, held
    /// by the device, its session only now here); looked at with every frame.
    pub fn keep_up(player: &EnginePlayer, clock: &ShowPosition) {
        let strayed = {
            let engine = player.engine.borrow();
            let Some(js) = engine.js.as_ref().filter(|js| runs(js)) else {
                return;
            };
            let now = now_ms();
            !engine.bringing && now - engine.brought > SETTLING && astray((clock.at(now), clock.playing), heard(&engine, js, clock))
        };
        if strayed {
            bring(player.clone());
        }
    }

    /// Where the reference is, if the engine has the clock's song.
    fn heard(engine: &super::Engine, js: &JsValue, clock: &ShowPosition) -> Option<(f64, bool)> {
        (engine.loaded.is_some() && engine.loaded == clock.song).then(|| playhead(js))?
    }

    /// The reference brought to where the clock is: its song, its place,
    /// playing or not. One at a time; asked meanwhile, once more after.
    pub fn bring(player: EnginePlayer) {
        let js = {
            let mut engine = player.engine.borrow_mut();
            let Some(js) = engine.js.clone() else { return };
            if engine.bringing {
                engine.again = true;
                return;
            }
            engine.bringing = true;
            js
        };
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                player.engine.borrow_mut().again = false;
                brought(&player, &js).await;
                let mut engine = player.engine.borrow_mut();
                engine.brought = now_ms();
                engine.bringing = engine.again && !engine.closed;
                if !engine.bringing {
                    return;
                }
            }
        });
    }

    /// Once through [`bring`]: whatever is pressed meanwhile is the next time's.
    async fn brought(player: &EnginePlayer, js: &JsValue) {
        let clock = || player.clock.position();
        let here = || JsValue::from(clock().at(now_ms()).max(0.0));
        let wanted = clock();
        let same = |song: &SongOf| clock().song.as_ref() == Some(song);
        let Some(song) = wanted.song.clone() else { return };
        if player.engine.borrow().loaded.as_ref() != Some(&song) {
            // The song before is over, however long this one takes to come.
            let _ = ask(js, "stop", &[]).await;
            let heard_as = player.said_of(&song);
            if !matches!(player.loads(&song, async |project| load(js, &project).await).await, Some(Ok(()))) {
                return;
            }
            let mut engine = player.engine.borrow_mut();
            (engine.loaded, engine.said) = (Some(song.clone()), heard_as);
        }
        let _ = metronome(js, wanted.guide).await;
        if !clock().playing {
            let _ = ask(js, "stop", &[]).await;
            let _ = ask(js, "seek", &[here()]).await;
            return;
        }
        let at = clock();
        if !astray((at.at(now_ms()), at.playing), heard(&player.engine.borrow(), js, &at)) {
            return;
        }
        // That place's sound fetched while the clock goes on, then sought again.
        let _ = ask(js, "seek", &[here()]).await;
        let fetched = std::pin::pin!(ask(js, "settled", &[]));
        futures_util::future::select(fetched, futures_timer::Delay::new(FETCHING)).await;
        if clock().playing && same(&song) {
            let _ = ask(js, "seek", &[here()]).await;
        }
        // Looked at again: it may have been paused, or another opened, meanwhile.
        if clock().playing && same(&song) {
            let _ = ask(js, "play", &[]).await;
        }
    }

    /// `project` loaded, or why not: a refusal is an answer, not a throw.
    async fn load(js: &JsValue, project: &str) -> Result<(), String> {
        let project = js_sys::JSON::parse(project).map_err(words)?;
        let refused = ask(js, "load", &[project]).await?;
        match refused.is_null() || refused.is_undefined() {
            true => Ok(()),
            false => Err(js_sys::JSON::stringify(&refused).map_or_else(words, String::from)),
        }
    }

    /// The sessions of the set `song` is in fetched, those not read yet.
    fn fetch(player: &EnginePlayer, song: &SongOf) {
        let id = setlist::SetlistId(song.setlist.clone());
        let Some(order) = crate::library::running_order(&player.library.store, &id) else {
            return;
        };
        if std::mem::replace(&mut player.engine.borrow_mut().fetching, true) {
            return;
        }
        let player = player.clone();
        wasm_bindgen_futures::spawn_local(async move {
            crate::library::fetch_sessions(&player.library, &order).await;
            player.engine.borrow_mut().fetching = false;
        });
    }

    /// The click, on or off.
    async fn metronome(js: &JsValue, on: bool) -> Result<JsValue, String> {
        let command = Object::new();
        let transport = Object::new();
        set(&transport, "action", &"set_metronome".into());
        set(&transport, "on", &on.into());
        set(&command, "transport", &transport);
        ask(js, "command", &[command.into()]).await
    }

    /// The song through its mastering section, or the mix.
    pub async fn mastering(js: JsValue, on: bool) {
        let command = Object::new();
        set(&command, "mastering", &on.into());
        // The engine's reports say what is heard; this, why it isn't.
        let why = match ask(&js, "command", &[command.into()]).await {
            Ok(refused) if refused.is_object() => js_sys::JSON::stringify(&refused).map_or_else(words, String::from),
            Ok(_) => return,
            Err(why) => why,
        };
        web_sys::console::warn_1(&format!("mastering: {why}").into());
    }

    /// `key` of the engine's last report.
    fn reported(js: &JsValue, key: &str) -> Option<JsValue> {
        let report = Reflect::get(js, &"report".into()).ok().filter(JsValue::is_object)?;
        Reflect::get(&report, &key.into()).ok()
    }

    pub fn mastering_louder_db(js: &JsValue) -> Option<f64> {
        reported(js, "mastering_louder_db")?.as_f64()
    }

    /// What the song goes out through (`studio_web_engine::Heard`).
    pub fn heard_through(js: &JsValue) -> Option<String> {
        reported(js, "mastering")?.as_string()
    }

    /// What was asked while it opened or loaded, done in order, the session
    /// of the song the set is on loaded first. One at a time.
    pub fn drain(player: EnginePlayer) {
        let js = {
            let mut engine = player.engine.borrow_mut();
            let Some(js) = engine.js.clone() else { return };
            if std::mem::replace(&mut engine.draining, true) {
                return;
            }
            js
        };
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                let song = player.clock.position().song;
                let next = {
                    let mut engine = player.engine.borrow_mut();
                    let next = match engine.closed {
                        true => Next::Rest,
                        false => engine.next(song.as_ref()),
                    };
                    engine.draining = next != Next::Rest;
                    next
                };
                match next {
                    Next::Rest => return,
                    Next::Do(asked) => done(&js, asked).await,
                    Next::Load(song) => {
                        if !loaded(&player, &js, &song).await {
                            player.engine.borrow_mut().draining = false;
                            return;
                        }
                    }
                }
            }
        });
    }

    /// `song`'s session loaded, and the song put where the set has it. Not
    /// so when it isn't here yet: looked for again ([`super::Engine::looks_again`]).
    async fn loaded(player: &EnginePlayer, js: &JsValue, song: &SongOf) -> bool {
        // The song before is over, however long this one takes to come.
        if player.engine.borrow_mut().loaded.take().is_some() {
            let _ = ask(js, "stop", &[]).await;
        }
        let heard_as = player.said_of(song);
        let Some(took) = player.loads(song, async |project| load(js, &project).await).await else {
            let missing = player.engine.borrow_mut().missing(song, now_ms());
            if missing.fetch {
                fetch(player, song);
            }
            if missing.goes_on {
                said("failed: the song's session isn't here");
                player.goes_on();
            }
            return false;
        };
        let silent = heard_of(&player.library.store, song, player.hears).and_then(|(project, _)| silent_kits(&project));
        let went_on = player.engine.borrow().goes_on(Some(song));
        // Where it's played from: before it's no longer waited for.
        let wanted = player.clock.position();
        let from = match went_on {
            true => wanted.at(now_ms()),
            false => wanted.seconds,
        };
        if let Err(why) = &took {
            said(&format!("failed: {why}"));
            if !went_on && wanted.song.as_ref() == Some(song) {
                player.goes_on();
            }
        }
        {
            let mut engine = player.engine.borrow_mut();
            engine.waiting = None;
            if took.is_err() {
                engine.refused = Some(song.clone());
            }
        }
        if took.is_err() || wanted.song.as_ref() != Some(song) {
            return true;
        }
        said("open");
        let (inputs, mastered) = {
            let mut engine = player.engine.borrow_mut();
            (engine.loaded, engine.said) = (Some(song.clone()), heard_as);
            engine.silent = silent;
            // Where the set has it says all that was asked meanwhile.
            engine.queued.clear();
            (engine.inputs.clone(), engine.starts_mastered(song))
        };
        if mastered {
            mastering(js.clone(), true).await;
        }
        inputs.iter().for_each(|action| act(js, action));
        let _ = metronome(js, wanted.guide).await;
        let _ = ask(js, "seek", &[from.into()]).await;
        if wanted.playing {
            let _ = ask(js, "play", &[]).await;
        }
        true
    }

    async fn done(js: &JsValue, asked: ShowAction) {
        let _ = match asked {
            ShowAction::PlayFrom { seconds, .. } => {
                let _ = ask(js, "seek", &[seconds.into()]).await;
                ask(js, "play", &[]).await
            }
            ShowAction::Cue { seconds, .. } | ShowAction::Seek { seconds } => ask(js, "seek", &[seconds.into()]).await,
            ShowAction::Play => ask(js, "play", &[]).await,
            ShowAction::Pause => ask(js, "stop", &[]).await,
            ShowAction::Guide { on } => metronome(js, on).await,
            ShowAction::Ended { .. } => Ok(JsValue::NULL),
        };
    }

    /// The engine stopped and its context closed.
    pub fn close(js: &JsValue) {
        let _ = call(js, "stop", &[]);
        // Its workers and its show link with it.
        let _ = call(js, "close", &[]);
        if let Ok(context) = Reflect::get(js, &"context".into()) {
            let _ = call(&context, "close", &[]);
        }
        said("closed");
    }

    /// Where the engine's transport is: seconds, playing.
    pub fn playhead(js: &JsValue) -> Option<(f64, bool)> {
        let head = call(js, "playhead", &[]).ok()?;
        if head.is_null() || head.is_undefined() {
            return None;
        }
        let seconds = Reflect::get(&head, &"seconds".into()).ok()?.as_f64()?;
        let playing = Reflect::get(&head, &"playing".into()).ok()?.as_bool().unwrap_or(false);
        Some((seconds, playing))
    }

    /// An edit on the engine's copy of the session.
    /// The meters in the engine's last report (`studio-engine.js`'s `report`).
    #[cfg(feature = "session-pages")]
    pub fn levels(js: &JsValue) -> Vec<(mixer::StripId, mixer::Levels)> {
        #[derive(serde::Deserialize)]
        struct Heard {
            master: mixer::Levels,
            tracks: std::collections::BTreeMap<u64, mixer::Levels>,
        }
        let heard = Reflect::get(js, &"report".into()).ok().filter(JsValue::is_object);
        let text = heard
            .and_then(|report| js_sys::JSON::stringify(&report).ok())
            .and_then(|text| text.as_string());
        let Some(Heard { master, tracks }) = text.and_then(|text| serde_json::from_str(&text).ok()) else {
            return Vec::new();
        };
        let tracks = tracks
            .into_iter()
            .map(|(id, levels)| (mixer::StripId::Track(track::TrackId(id)), levels));
        std::iter::once((mixer::StripId::MASTER, master)).chain(tracks).collect()
    }

    pub fn act(js: &JsValue, action: &ProjectAction) {
        if let Ok(json) = serde_json::to_string(action)
            && let Ok(action) = js_sys::JSON::parse(&json)
        {
            let _ = call(js, "act", &[action]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_are_named_as_the_session_page_names_them_and_only_control_is_silent() {
        assert_eq!(mode_named("synced"), Some(Mode::Synced));
        assert_eq!(mode_named("nope"), None);
        let opens = |mode| {
            launcher_model::device_mode::DeviceMode {
                mode,
                ..Default::default()
            }
            .opens_audio()
        };
        assert!(!opens(Mode::Control) && opens(Mode::Full));
    }

    fn song(n: usize) -> SongOf {
        SongOf {
            setlist: "sunday-morning".into(),
            song: n,
        }
    }

    #[test]
    fn a_song_asked_for_mastered_before_it_plays_starts_so_and_another_as_its_mix() {
        let mut engine = Engine {
            mastering: Some(song(1)),
            ..Engine::default()
        };
        assert!(engine.starts_mastered(&song(1)), "asked before the first Play");
        assert!(engine.starts_mastered(&song(1)), "loaded again, it's as it was");
        assert!(!engine.starts_mastered(&song(2)), "another starts as its mix");
        assert!(!engine.starts_mastered(&song(1)), "and so does it, come back to");
    }

    /// The made-up library as a page opens it: its sets listed, its songs'
    /// sessions not fetched yet.
    fn made_up() -> Library {
        let drive = crate::fixture::drive(20_000).unwrap();
        pollster::block_on(crate::library::open(
            studio_web_assembly::AnyDrive::Fake(drive),
            crate::fixture::org(),
            Rc::new(|_| {}),
        ))
        .unwrap()
    }

    #[cfg(feature = "session-pages")]
    #[test]
    fn a_song_is_shown_mastered_only_once_the_engine_says_it_is() {
        use session_touch::Through;
        assert_eq!(through(true, None), Through::Waits, "asked, and no engine has the song");
        assert_eq!(through(true, Some("mix")), Through::Waits, "the engine hasn't heard of it yet");
        assert_eq!(through(true, Some("waits")), Through::Waits);
        assert_eq!(through(true, Some("nothing")), Through::Nothing, "said, not shown as on");
        assert_eq!(through(true, Some("mastered")), Through::Mastering);
        assert_eq!(
            through(false, Some("mastered")),
            Through::Mastering,
            "switched off, until it is off"
        );
        assert_eq!(through(false, Some("mix")), Through::Mix);
        assert_eq!(through(false, None), Through::Mix);
    }

    #[test]
    fn an_edit_made_while_the_song_loads_has_it_loaded_again() {
        let library = made_up();
        let id = crate::library::setlist_named(&library.store, crate::fixture::MADE_UP_SET).unwrap();
        let order = crate::library::running_order(&library.store, &id).unwrap();
        pollster::block_on(crate::library::fetch_sessions(&library, &order));
        let on = SongOf { setlist: id.0, song: 0 };
        let player = EnginePlayer::new(library, Media::Plain(String::new()), None, Hears::Tracks);
        player
            .act(&ShowAction::Cue {
                song: on.clone(),
                seconds: 0.0,
            })
            .unwrap();
        let loads = std::cell::Cell::new(0);
        let edit = player.forward();
        let took = pollster::block_on(player.loads(&on, async |_| {
            loads.set(loads.get() + 1);
            if loads.get() == 1 {
                edit(&ProjectAction::History(project::HistoryAction::Undo));
            }
            Ok(())
        }));
        assert_eq!((took, loads.get()), (Some(Ok(())), 2), "once more, and then it has it");
        let took = pollster::block_on(player.loads(&on, async |_| {
            edit(&ProjectAction::History(project::HistoryAction::Undo));
            Err("refused".to_owned())
        }));
        assert_eq!(took, Some(Err("refused".to_owned())), "a refusal is not asked again");
    }

    #[test]
    fn a_kit_the_browser_cant_play_is_said_with_its_tracks_name() {
        use effect_chains::{EffectChains, OwnedChain, Owner, new_chain};
        use track::{Track, TrackId};
        let with = |kit: signal::Block| {
            let owner = Owner::Track(TrackId(2));
            let mut chain = new_chain(owner);
            chain.lanes[0].blocks.push(kit);
            ProjectState {
                tracks: track::Tracks::from_tracks([Track::new(TrackId(1), "Bass"), Track::new(TrackId(2), "Drums")]),
                effects: EffectChains::from_parts([OwnedChain { owner, chain }], |_| true),
                ..ProjectState::default()
            }
        };
        let kit = signal::Block::signal("1", KIT);
        assert!(silent_kits(&with(kit.clone())).is_some_and(|words| words.starts_with("Drums is silent here")));
        assert_eq!(
            silent_kits(&with(signal::Block { bypass: true, ..kit })),
            None,
            "switched off, it's silent anyway"
        );
        assert_eq!(silent_kits(&with(signal::Block::signal("1", "sampler"))), None);
    }

    #[test]
    fn a_song_is_heard_as_its_set_has_it_once_its_session_is_here() {
        use setlist::SetlistStore as _;
        let library = made_up();
        let store = &library.store;
        let id = crate::library::setlist_named(store, crate::fixture::MADE_UP_SET).unwrap();
        let on = SongOf {
            setlist: id.0.clone(),
            song: 0,
        };
        assert!(heard_of(store, &on, Hears::Tracks).is_none(), "not here: nothing to load");

        let order = crate::library::running_order(store, &id).unwrap();
        pollster::block_on(crate::library::fetch_sessions(&library, &order));
        let read = crate::library::read_song(store, &order, 0).unwrap();
        let heard = |hears| heard_of(store, &on, hears).expect("it's here").0;
        assert_eq!(heard(Hears::Tracks), read.project, "all of it, as its file has it");
        let sounding = |project: &ProjectState| project.items.all().iter().filter(|item| item.kind == "audio").count();
        assert!(sounding(&heard(Hears::References)) < sounding(&read.project), "the reference alone");

        // Beside a rig: what the set says, and in its key.
        assert_eq!(heard(Hears::AsTheSetSays), read.project);
        let set = store.setlists().get(&id).unwrap().clone();
        let details = setlist::Details {
            hear: setlist::Hearing::Reference,
            ..set.details
        };
        store
            .execute(setlist::SetlistAction::SetDetails {
                setlist: id.clone(),
                details: details.clone(),
            })
            .unwrap();
        assert_eq!(heard(Hears::AsTheSetSays), heard(Hears::References));
        let details = setlist::Details {
            hear: setlist::Hearing::ReferenceWithGuide,
            ..details
        };
        store
            .execute(setlist::SetlistAction::SetDetails {
                setlist: id.clone(),
                details,
            })
            .unwrap();
        assert!(
            sounding(&heard(Hears::AsTheSetSays)) < sounding(&read.project),
            "with its guide, not every track"
        );
        let from = read.project.key.key().expect("the song says its key");
        let key = from.moved(2);
        store
            .execute(setlist::SetlistAction::SetEntryKey {
                setlist: id,
                entry: read.entry.unwrap(),
                key: Some(key),
            })
            .unwrap();
        assert_eq!(heard(Hears::Tracks).key.key(), Some(key));
        let shown = crate::library::charted_in_its_sets_key(store, &crate::library::running_order(store, &order.id).unwrap(), read.clone());
        assert_ne!(shown.text, read.text, "the chart is in the key that's heard");
        assert_eq!(shown.project, read.project, "and its file's own is left alone");
    }

    #[test]
    fn a_songs_session_is_loaded_before_anything_is_done_and_the_song_before_is_over() {
        let play = |seconds| ShowAction::PlayFrom { song: song(0), seconds };
        let mut engine = Engine {
            queued: vec![play(4.0)],
            ..Engine::default()
        };
        assert_eq!(engine.next(None), Next::Do(play(4.0)));
        engine.queued.push(play(0.0));
        assert_eq!(engine.next(Some(&song(0))), Next::Load(song(0)));
        assert!(engine.queued.is_empty(), "where the set is says it");
        engine.loaded = Some(song(0));
        assert_eq!(engine.next(Some(&song(0))), Next::Rest);
        engine.queued.push(ShowAction::Pause);
        assert_eq!(engine.next(Some(&song(0))), Next::Do(ShowAction::Pause));
        // On to a song that isn't here: nothing asked is done on the one before.
        engine.queued.push(ShowAction::Play);
        assert_eq!(engine.next(Some(&song(1))), Next::Load(song(1)));
        engine.refused = Some(song(1));
        assert_eq!(engine.next(Some(&song(1))), Next::Rest, "not over and over");
    }

    #[test]
    fn a_session_that_isnt_here_is_looked_for_again_and_the_song_stands_until_it_comes() {
        let (mut engine, on) = (Engine::default(), song(0));
        assert_eq!(engine.missing(&on, 1_000.0), Missing::default());
        assert!(engine.comes(Some(&on)) && !engine.comes(None));
        assert!(!engine.looks_again(Some(&on), 1_100.0));
        assert!(engine.looks_again(Some(&on), 1_000.0 + LOOKED_FOR));
        // Never here: fetched again now and then, and the set goes on without it.
        let fetched = Missing {
            fetch: true,
            goes_on: false,
        };
        assert_eq!(engine.missing(&on, 1_000.0 + FETCHED_AGAIN), fetched);
        assert_eq!(
            engine.missing(&on, 1_500.0 + FETCHED_AGAIN),
            Missing::default(),
            "not with every look"
        );
        assert!(engine.comes(Some(&on)));
        assert!(engine.missing(&on, 1_000.0 + STANDS_FOR).goes_on);
        assert!(!engine.comes(Some(&on)) && engine.goes_on(Some(&on)));
        assert!(
            engine.looks_again(Some(&on), 1_000.0 + STANDS_FOR + LOOKED_FOR),
            "it joins in when it comes"
        );
        assert!(!engine.missing(&on, 1_500.0 + STANDS_FOR).goes_on, "said once");
        // Another song waits a time of its own.
        assert_eq!(engine.missing(&song(1), 2_000.0 + STANDS_FOR), Missing::default());
        assert!(engine.comes(Some(&song(1))));

        engine.loaded = Some(on.clone());
        assert!(!engine.comes(Some(&on)) && !engine.looks_again(Some(&on), 90_000.0));
    }

    #[test]
    fn pressed_while_its_session_comes_a_song_hasnt_moved() {
        let library = made_up();
        let player = EnginePlayer::new(library, Media::Plain(String::new()), None, Hears::Tracks);
        player
            .act(&ShowAction::PlayFrom {
                song: song(0),
                seconds: 7.0,
            })
            .unwrap();
        player.engine.borrow_mut().missing(&song(0), now_ms());
        assert_eq!(player.position().seconds, 7.0);
        assert!(player.position().playing, "Play is lit: it was pressed");
        player.act(&ShowAction::Pause).unwrap();
        assert_eq!((player.position().seconds, player.position().playing), (7.0, false));
    }

    #[test]
    fn a_key_the_set_gives_the_song_playing_is_heard_from_where_it_is() {
        use setlist::SetlistStore as _;
        let library = made_up();
        let id = crate::library::setlist_named(&library.store, crate::fixture::MADE_UP_SET).unwrap();
        let on = SongOf {
            setlist: id.0.clone(),
            song: 0,
        };
        let player = EnginePlayer::new(library.clone(), Media::Plain(String::new()), None, Hears::Tracks);
        player
            .act(&ShowAction::PlayFrom {
                song: on.clone(),
                seconds: 7.0,
            })
            .unwrap();
        let said = player.said_of(&on);
        {
            let mut engine = player.engine.borrow_mut();
            (engine.loaded, engine.said) = (Some(on.clone()), said);
        }
        player.refreshed();
        assert_eq!(player.engine.borrow().loaded.as_ref(), Some(&on), "nothing said otherwise");
        let entry = said.expect("its place in the set").entry;
        library
            .store
            .execute(setlist::SetlistAction::SetEntryKey {
                setlist: id,
                entry,
                key: Some(song_key::Key::major(1)),
            })
            .unwrap();
        player.refreshed();
        assert_eq!(player.engine.borrow().loaded, None, "to be loaded again");
        let at = player.position();
        assert!(at.playing && (7.0..8.0).contains(&at.seconds), "{at:?}");
    }

    #[test]
    fn a_reference_is_astray_when_it_isnt_where_the_clock_is() {
        let clock = (12.0, true);
        assert!(!astray(clock, Some((11.95, true))));
        assert!(astray(clock, Some((4.0, true))), "the device held it, or a press moved the song");
        assert!(astray(clock, Some((12.0, false))), "loaded, not playing yet");
        assert!(astray(clock, None), "another song's, or its session not here");
        assert!(astray((12.0, false), Some((12.1, true))), "paused: it doesn't sound on");
        assert!(!astray((12.0, false), Some((3.0, false))) && !astray((12.0, false), None));
    }

    #[test]
    fn an_items_media_is_named_from_its_songs_folder() {
        assert_eq!(
            media_id("Studio/Songs/Paper Boats", "Media/drums.wav", false),
            "Studio/Songs/Paper Boats/Media/drums.wav"
        );
        assert_eq!(
            media_id("Studio/Songs/Paper Boats", "../Shared/click.wav", false),
            "Studio/Songs/Shared/click.wav"
        );
        assert_eq!(
            media_id("Studio/Songs/Paper Boats", "Media/drums.wav", true),
            "drums.wav",
            "plain ranges: the file under the media URL"
        );
        let mut project =
            serde_json::json!({"items": [{"kind": "audio", "data": {"source": "Media/a.wav"}}, {"kind": "midi", "data": {"source": "x"}}]});
        rename_media(&mut project, &|source| format!("S/{source}"));
        assert_eq!(project["items"][0]["data"]["source"], "S/Media/a.wav");
        assert_eq!(project["items"][1]["data"]["source"], "x", "only audio items' media");
    }
}
