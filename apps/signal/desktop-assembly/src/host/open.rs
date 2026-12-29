//! The rigs open, each in its tab: its working copy, its rig once made, and
//! what was laid on it. One is made at a time (the one the player is on
//! first), the sound of the one before going on until it's ready.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use signal_live_view::Live;
use signal_pages::open_rigs::{OpenRigs, TabId};
use signal_performance::{LiveRig, Profile, RigError};

use super::overrides::Laid;
use super::working_copy::{WorkingCopy, same_rig, write_whole};
use crate::card::{Made, MakeRig};

/// The rigs there are with no file of theirs yet.
pub(super) const STARTERS: [&str; 2] = ["Worship Guitar", "Worship Bass"];

/// The rigs open, in Signal's home: opened again at the next start.
const OPEN_RIGS: &str = "open-rigs.json";

/// A rig made, on its device. Let go of, it's silent, whoever still holds
/// it.
pub(super) struct Playing {
    pub rig: std::sync::Arc<dyn LiveRig>,
    pub device: String,
    pub block: u32,
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.rig.sound(false);
    }
}

/// A rig being made on a worker thread: its tab, the profile it's made of,
/// and where it (or why not) arrives.
struct Loading {
    tab: TabId,
    of: Profile,
    made: Receiver<Result<Made, RigError>>,
}

/// How often the interface a rig lost is looked for.
const LOOKS_AGAIN: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 2_000 });

/// A rig open.
pub(super) struct Open {
    pub id: TabId,
    pub copy: Rc<WorkingCopy>,
    pub playing: Option<Playing>,
    /// Its pages' rig, and whether it's on the rig made.
    pub live: Option<(bool, Rc<Live>)>,
    /// Its pages' rig is of its copy before: made again, its undo kept.
    pub stale: bool,
    pub failed: Option<String>,
    /// The song's overrides last laid on it.
    pub laid: Laid,
    /// Its profile was edited since the overrides were laid.
    pub edited: bool,
    /// The patch and tempo (in tenths) its delays were last given.
    pub tempo_applied: Option<(String, i64)>,
    /// It has been given a song's tempo: where a song has none, it's given
    /// its own back.
    pub on_a_tempo: bool,
    /// The song that tempo was for.
    pub tempo_song: Option<String>,
    /// It's to be made (Load), not only open.
    wanted: bool,
    /// Made once more: its profile changed under it.
    again: bool,
    /// Its device went away under it: when it was last tried again. It plays
    /// again by itself once the device is back.
    lost: Option<Instant>,
    /// The patch it was on when its device went, and its profile's then.
    pub was_on: Option<(String, String)>,
    /// It's on that patch again: the set's cue doesn't take it off it.
    pub back: bool,
    /// A song opened it: the next song's rig takes its place.
    by_song: bool,
}

impl Open {
    fn new(id: TabId, copy: WorkingCopy, by_song: bool) -> Self {
        Self {
            id,
            copy: Rc::new(copy),
            playing: None,
            live: None,
            stale: false,
            failed: None,
            laid: Laid::default(),
            edited: false,
            tempo_applied: None,
            on_a_tempo: false,
            tempo_song: None,
            wanted: false,
            again: false,
            lost: None,
            was_on: None,
            back: false,
            by_song,
        }
    }

    /// What the library has it as; one a song brought, what the song calls
    /// it.
    pub fn name(&self) -> String {
        self.copy.name()
    }

    /// It's being made, or waits to be.
    pub fn is_coming(&self) -> bool {
        self.wanted && self.playing.is_none() && self.failed.is_none()
    }
}

/// The rigs open at the last quit.
#[derive(Serialize, Deserialize, Default, PartialEq)]
struct Remembered {
    rigs: Vec<RememberedRig>,
    active: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq)]
struct RememberedRig {
    name: String,
    #[serde(default)]
    pinned: bool,
}

/// The rigs open.
pub(super) struct Tabs {
    home: PathBuf,
    rigs: OpenRigs,
    open: Vec<Open>,
    loading: Option<Loading>,
    /// The tab heard, besides the pinned ones.
    heard: Option<TabId>,
    /// A rig whose tab another's took, heard until that one is made.
    outgoing: Option<Playing>,
    remembered: Remembered,
}

impl Tabs {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_owned(),
            rigs: OpenRigs::default(),
            open: Vec::new(),
            loading: None,
            heard: None,
            outgoing: None,
            remembered: Remembered::default(),
        }
    }

    /// The rigs open at the last quit opened again (`load`: to be made too);
    /// those whose file is gone aren't. True: it was left with none open.
    pub fn reopen(&mut self, load: bool) -> bool {
        let path = self.home.join(OPEN_RIGS);
        let Ok(text) = std::fs::read(&path) else { return false };
        let was: Remembered = match serde_json::from_slice(&text) {
            Ok(was) => was,
            Err(why) => {
                tracing::warn!(path = %path.display(), %why, "signal: the rigs open last don't read");
                return false;
            }
        };
        for rig in &was.rigs {
            if STARTERS.contains(&rig.name.as_str()) || signal_performance_store::profile_path_in(&self.home, &rig.name).is_file() {
                let id = self.library(&rig.name, false);
                self.rigs.pin(id, rig.pinned);
                if load {
                    self.want(id);
                }
            }
        }
        if let Some(id) = was.active.as_deref().and_then(|name| self.rigs.named(name)) {
            self.rigs.show(id);
        }
        let empty = was.rigs.is_empty();
        self.remembered = was;
        empty
    }

    /// The tabs, as the window shows them.
    pub fn rigs(&self) -> OpenRigs {
        let mut rigs = self.rigs.clone();
        for open in &self.open {
            rigs.set_unsaved(open.id, open.copy.has_changes());
        }
        rigs
    }

    pub fn active(&self) -> Option<&Open> {
        self.rigs.active().and_then(|id| self.get(id))
    }

    pub fn active_mut(&mut self) -> Option<&mut Open> {
        let id = self.rigs.active()?;
        self.get_mut(id)
    }

    pub fn get(&self, id: TabId) -> Option<&Open> {
        self.open.iter().find(|open| open.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Open> {
        self.open.iter_mut().find(|open| open.id == id)
    }

    /// Rig `name` of the library, open.
    pub fn named(&self, name: &str) -> Option<&Open> {
        self.open
            .iter()
            .find(|open| open.copy.is_librarys() && open.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The rig of the tab the player is on, made.
    pub fn playing(&self) -> Option<&Playing> {
        self.active()?.playing.as_ref()
    }

    /// The rigs heard, made.
    pub fn heard_mut(&mut self) -> impl Iterator<Item = &mut Open> {
        let (heard, rigs) = (self.heard, &self.rigs);
        self.open
            .iter_mut()
            .filter(move |open| heard == Some(open.id) || rigs.get(open.id).is_some_and(|rig| rig.pinned))
    }

    /// Rig `name` of the library in a tab: the one it's open in, else a new
    /// one (`by_song`: the one songs open theirs in). The player stays where
    /// they are.
    pub fn library(&mut self, name: &str, by_song: bool) -> TabId {
        if let Some(id) = self.named(name).map(|open| open.id) {
            // Opened by the player too: no song's rig takes its place.
            if let Some(open) = self.get_mut(id).filter(|_| !by_song) {
                open.by_song = false;
            }
            return id;
        }
        let copy = WorkingCopy::open(&self.home, name);
        if by_song { self.for_song(copy) } else { self.put(copy, false) }
    }

    /// The rig a song brought, in its tab.
    pub fn song(&mut self, profile: Profile) -> TabId {
        if let Some(open) = self.open.iter().find(|open| open.copy.opened_on(&profile)) {
            return open.id;
        }
        self.for_song(WorkingCopy::of_song(&self.home, profile))
    }

    /// `copy` in the songs' tab, in place of the last song's rig: unless
    /// that was changed or pinned, which the player keeps.
    fn for_song(&mut self, copy: WorkingCopy) -> TabId {
        let free = self
            .open
            .iter()
            .position(|open| open.by_song && !open.copy.has_changes() && !self.rigs.get(open.id).is_some_and(|rig| rig.pinned));
        let Some(at) = free else { return self.put(copy, true) };
        let id = self.open[at].id;
        self.rigs.rename(id, &copy.name());
        let before = std::mem::replace(&mut self.open[at], Open::new(id, copy, true));
        self.forget_loading(id);
        if self.heard == Some(id) {
            self.outgoing = before.playing;
        }
        id
    }

    fn put(&mut self, copy: WorkingCopy, by_song: bool) -> TabId {
        let id = self.rigs.add_beside(&copy.name());
        self.open.push(Open::new(id, copy, by_song));
        id
    }

    /// The player to tab `id`. False: they're on it, or it's not there.
    pub fn show(&mut self, id: TabId) -> bool {
        if self.rigs.active() == Some(id) {
            return false;
        }
        // The one left isn't left muted by its tuner.
        if let Some(playing) = self.playing() {
            playing.rig.mute_input(false);
        }
        if let Some((_, live)) = self.active().and_then(|open| open.live.as_ref()) {
            live.stop_tuning();
        }
        self.rigs.show(id)
    }

    /// Tab `id` closed, its rig let go of. Its changes are kept.
    pub fn close(&mut self, id: TabId) {
        self.rigs.close(id);
        self.open.retain(|open| open.id != id);
        self.forget_loading(id);
    }

    pub fn pin(&mut self, id: TabId, pinned: bool) {
        self.rigs.pin(id, pinned);
    }

    /// Tab `id`'s rig to be made; made once more when it is already.
    pub fn want(&mut self, id: TabId) {
        if let Some(open) = self.get_mut(id) {
            open.failed = None;
            open.wanted = true;
            open.again = open.playing.is_some();
        }
    }

    /// Every rig that plays, or would if it could, made once more: another
    /// interface is chosen. One that plays goes on until it's ready; not
    /// `all`, it's left alone.
    pub fn want_again(&mut self, all: bool) {
        for open in self.open.iter_mut().filter(|open| open.wanted && (all || open.playing.is_none())) {
            open.failed = None;
            open.lost = None;
            // One being made now is on the interface before.
            open.again = true;
        }
    }

    /// Tab `id`'s profile changed under its rig: made once more, where it
    /// was made.
    pub fn make_again(&mut self, id: TabId) {
        if let Some(open) = self.get_mut(id) {
            open.again = open.playing.is_some();
        }
    }

    /// Tab `id`'s rig is `name` in the library now.
    pub fn renamed(&mut self, id: TabId, name: &str) {
        let copy = Rc::new(WorkingCopy::open(&self.home, name));
        self.rigs.rename(id, name);
        if let Some(open) = self.get_mut(id) {
            open.copy = copy;
            open.stale = true;
        }
    }

    /// Tab `id`'s rig let go of, the tab left open.
    pub fn unload(&mut self, id: TabId) {
        self.forget_loading(id);
        if let Some(open) = self.get_mut(id) {
            open.wanted = false;
            open.again = false;
            open.playing = None;
            open.lost = None;
            open.was_on = None;
        }
    }

    /// A rig being made for tab `id` is dropped when it arrives.
    fn forget_loading(&mut self, id: TabId) {
        self.loading.take_if(|loading| loading.tab == id);
    }

    /// The next rig to be made, being made. True: the tab the player is on
    /// is news.
    pub fn load_next(&mut self, make: &MakeRig) -> bool {
        if self.loading.is_some() {
            return false;
        }
        for open in self.open.iter_mut().filter(|open| open.failed.is_some()) {
            // Its trouble stays said until it plays.
            if let Some(tried) = &mut open.lost
                && tried.elapsed() >= LOOKS_AGAIN
            {
                *tried = Instant::now();
                open.again = true;
            }
        }
        let due = |open: &Open| open.is_coming() || (open.wanted && open.again);
        let Some(tab) = self.rigs.loading_order().into_iter().find(|id| self.get(*id).is_some_and(due)) else {
            return false;
        };
        let Some(open) = self.get_mut(tab) else { return false };
        open.again = false;
        let of = open.copy.now();
        let (made, receiver) = std::sync::mpsc::channel();
        let (make, asked) = (make.clone(), of.clone());
        let spawned = std::thread::Builder::new().name("signal-rig-load".to_owned()).spawn(move || {
            let _ = made.send(make(&asked));
        });
        match spawned {
            Ok(_) => {
                tracing::info!(profile = %of.name, "signal: the rig loads");
                self.loading = Some(Loading { tab, of, made: receiver });
            }
            Err(why) => open.failed = Some(format!("the rig couldn't start loading: {why}")),
        }
        // Looking for its device again is no news until it's found.
        self.rigs.active() == Some(tab) && !self.get(tab).is_some_and(|open| open.lost.is_some() && open.failed.is_some())
    }

    /// The rigs whose patches were added to, moved or deleted since they
    /// were made, to be made again: a rig playing can rebuild a patch, but
    /// not have another.
    pub fn notice_patches(&mut self) {
        for open in &mut self.open {
            let Some(playing) = &open.playing else { continue };
            if open.copy.take_changed() {
                open.edited = true;
                // A patch built again has its delays as the profile does.
                open.tempo_applied = None;
                open.again |= playing.rig.patches() != open.copy.with(patch_ids);
            }
        }
    }

    /// The rig being made taken in, once it is (or why it isn't): its tab.
    pub fn take_made(&mut self) -> Option<TabId> {
        let made = match self.loading.as_ref()?.made.try_recv() {
            Ok(made) => made,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(RigError::NotStarted {
                why: "the rig's loading stopped".to_owned(),
            }),
        };
        let Loading { tab, of, .. } = self.loading.take()?;
        let open = self.get_mut(tab)?;
        match made {
            Ok(Made { rig, device, block }) => {
                tracing::info!(profile = %of.name, %device, block, "signal: the rig plays");
                // Made once more, it goes on where the one before was.
                // But a patch the one before hadn't is what it's made for.
                let shown = open.copy.with(Profile::playing_id);
                let was_on = open.was_on.take();
                if let Some(before) = &open.playing {
                    if before.rig.patches().contains(&shown) {
                        rig.play(&before.rig.playing());
                    }
                } else if let Some((patch, profiles)) = was_on
                    && profiles == shown
                    && rig.patches().contains(&patch)
                {
                    rig.play(&patch);
                    open.back = true;
                }
                open.playing = Some(Playing { rig, device, block });
                open.laid = Laid::default();
                open.tempo_applied = None;
                open.failed = None;
                open.lost = None;
                // Edited while it was made.
                open.again |= !same_rig(&of, &open.copy.now());
            }
            Err(why) => {
                tracing::warn!(profile = %of.name, %why, "signal: the rig didn't start");
                // One that plays goes on playing.
                if open.playing.is_none() {
                    let said = open.failed.replace(why.to_string());
                    if open.lost.is_some() && said == open.failed {
                        return None;
                    }
                    // An interface plugged in (or let go of) after it was
                    // asked for is looked for again too.
                    if matches!(why, RigError::NoDevice { .. }) {
                        open.lost.get_or_insert_with(Instant::now);
                    }
                }
            }
        }
        Some(tab)
    }

    /// The rigs whose device closed under them let go of, to be made on the
    /// one open now. True: the player's is one.
    pub fn drop_closed(&mut self) -> bool {
        let active = self.rigs.active();
        let mut news = false;
        for open in &mut self.open {
            if let Some(gone) = open.playing.take_if(|playing| playing.rig.closed()) {
                open.lost = Some(Instant::now());
                open.was_on = Some((gone.rig.playing(), open.copy.with(Profile::playing_id)));
                news |= active == Some(open.id);
            }
        }
        news
    }

    /// Only the rigs that should sound do: the one the player is on (until
    /// it's made, the one heard before it) and the pinned ones.
    pub fn hear(&mut self) {
        let made = |id: TabId| self.get(id).is_some_and(|open| open.playing.is_some());
        let active = self.active();
        self.heard = match active {
            Some(open) if open.playing.is_some() => Some(open.id),
            Some(open) if open.is_coming() => self.heard.filter(|id| made(*id)),
            _ => None,
        };
        if !self.active().is_some_and(Open::is_coming) {
            self.outgoing = None;
        }
        for open in &self.open {
            if let Some(playing) = &open.playing {
                let on = self.heard == Some(open.id) || self.rigs.get(open.id).is_some_and(|rig| rig.pinned);
                playing.rig.sound(on);
            }
        }
    }

    /// The songs' rigs saved to the library since this last looked, the
    /// player's own from now on. True: one was.
    pub fn take_saved(&mut self) -> bool {
        let mut any = false;
        for open in &mut self.open {
            if open.by_song && open.copy.take_joined() {
                self.rigs.rename(open.id, &open.copy.name());
                (open.by_song, open.stale, any) = (false, true, true);
            }
        }
        any
    }

    /// The library's rigs renamed on their own pages: as each is named, and
    /// what it's to be named.
    pub fn renames(&self) -> Vec<(TabId, String, String)> {
        self.open
            .iter()
            .filter_map(|open| Some((open.id, open.name(), open.copy.renamed()?)))
            .collect()
    }

    /// Tab `id`'s rig called as the library has it.
    pub fn keep_name(&mut self, id: TabId) {
        if let Some(open) = self.get_mut(id) {
            open.copy.keep_name();
            open.stale = true;
        }
    }

    /// What was edited written, once settled; the rigs open remembered.
    pub fn settle(&mut self) {
        for open in &self.open {
            open.copy.settle();
        }
        let of_library = |id: TabId| self.get(id).is_some_and(|open| !open.by_song);
        let now = Remembered {
            rigs: self
                .rigs
                .rigs()
                .iter()
                .filter(|rig| of_library(rig.id))
                .map(|rig| RememberedRig {
                    name: rig.name.clone(),
                    pinned: rig.pinned,
                })
                .collect(),
            active: self.rigs.active_rig().filter(|rig| of_library(rig.id)).map(|rig| rig.name.clone()),
        };
        if now != self.remembered {
            if let Err(why) = write_whole(&self.home.join(OPEN_RIGS), &now) {
                tracing::warn!(%why, "signal: the rigs open weren't remembered");
            }
            self.remembered = now;
        }
    }
}

/// `profile`'s patches, as a rig made of it lists them.
fn patch_ids(profile: &Profile) -> Vec<String> {
    profile
        .stacks
        .iter()
        .flat_map(|stack| {
            stack
                .patches
                .iter()
                .map(|patch| signal_performance::patch_id(&stack.id.0, &patch.id.0))
        })
        .collect()
}
