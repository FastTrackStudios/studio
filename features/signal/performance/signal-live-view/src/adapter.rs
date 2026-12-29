//! What the old tablet screens called through the rig client
//! (`RigClient`, `guitar::proto::*`), done here on the profile and the
//! rig's services (`signal_performance::LiveRig`, `RigFiles`,
//! `FootController`): the reads they drew from, and the actions they sent.

use crate::history::{self, FileStep, History, Shelf, Step};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

use dioxus::prelude::*;
use parameters::{Normalized, Parameter};
use signal_performance::{
    FootController, KeyboardsHeard, LiveRig, Outcome, PatchId, PerformAction, Playing, Profile, ProfileDocument, RigFiles, StackId,
};
use tuner_dsp::{self as pitch, TunerReading};
use web_time::Instant;

use signal_performance::blocks::{BlockEdit, VariationEdit, comes_after, starting};
use signal_performance::layout::Slot;

use crate::{follow, logic};

/// A preset or a capture tried from the browser.
#[derive(Clone, Debug, PartialEq)]
pub struct Trying {
    pub named: String,
    pub before: Profile,
    pub after: Profile,
    /// The one before is what's heard now.
    pub before_heard: bool,
}

/// What the screen plays and edits, handed over by the app: the rig, its
/// files and the foot controller (each a contract's service, wired by an
/// assembly), the device it plays on, and the profile as it opened.
pub struct Live {
    pub rig: Arc<dyn LiveRig>,
    /// The profile as the session holds it on the rig's track: where every
    /// edit goes (switching patches and tapping the tempo are playing, and
    /// don't), and what another window's edits are read back from.
    pub document: Rc<dyn ProfileDocument>,
    /// Where the profile is saved (debounced), the captures, the presets.
    pub files: Arc<dyn RigFiles>,
    /// The MIDI foot controller, listened for (none: the setup names none,
    /// or the computer's MIDI wouldn't open).
    pub footswitch: Option<Arc<dyn FootController>>,
    pub device: String,
    pub block: u32,
    pub rate: u32,
    pub profile: Profile,
    /// The starter profile: where each macro rests in its scene.
    pub starter: Profile,
    /// Every edit is saved to the library too (Signal Live on its own, as
    /// `signal-live` saved its profile); else saving there is the top bar's
    /// "Save to library".
    pub autosaves: bool,
    tuner: Tuner,
    /// The tuner is up from the rig before it, for the screen to show.
    tuning: Cell<bool>,
    /// What was done, to undo: the rig's, so it's there again when its
    /// screen is put up again (another rig's tab was on).
    history: RefCell<History>,
    /// The tempo tapped, while one was.
    tapped: Cell<Option<f64>>,
    /// The patch played before the one playing: its tail may still ring.
    before: RefCell<Option<String>>,
    /// The patch the rig last said it plays, and when one was last asked of
    /// it here (a rig on another machine says the old one a moment longer).
    heard: RefCell<String>,
    asked: Cell<Option<Instant>>,
}

/// How long the rig may take to say it plays what was asked of it.
const ANSWERS: std::time::Duration = std::time::Duration::from_secs(1);

/// `profile` on the patch the rig calls `heard`, if it has it.
fn put_on(profile: &mut Profile, heard: &str) -> bool {
    for stack in &mut profile.stacks {
        let is = |patch: &signal_performance::Patch| signal_performance::patch_id(&stack.id.0, &patch.id.0) == heard;
        if let Some(at) = stack.patches.iter().position(is) {
            stack.playing_patch = at;
            profile.playing = Playing {
                stack: stack.id.clone(),
                patch: stack.patches[at].id.clone(),
            };
            return true;
        }
    }
    false
}

impl Live {
    /// The screen's rig: `rig` playing `profile` at `rate` on `device`,
    /// `block` frames a block. Starts the tuner's listening thread.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rig: Arc<dyn LiveRig>,
        document: Rc<dyn ProfileDocument>,
        files: Arc<dyn RigFiles>,
        footswitch: Option<Arc<dyn FootController>>,
        device: String,
        block: u32,
        profile: Profile,
        starter: Profile,
    ) -> Live {
        let rate = rig.rate();
        let tuner = Tuner::start(Arc::downgrade(&rig), rate);
        let heard = RefCell::new(rig.playing());
        Live {
            heard,
            asked: Cell::default(),
            rig,
            document,
            files,
            footswitch,
            device,
            block,
            rate,
            profile,
            starter,
            autosaves: false,
            tuner,
            history: RefCell::default(),
            tuning: Cell::default(),
            tapped: Cell::default(),
            before: RefCell::default(),
        }
    }

    /// Whether a tempo was tapped on it.
    #[must_use]
    pub fn is_tapped(&self) -> bool {
        self.tapped.get().is_some()
    }

    /// The tempo tapped, bpm.
    #[must_use]
    pub fn tapped_bpm(&self) -> Option<f64> {
        self.tapped.get()
    }

    /// The tapped tempo was another song's.
    pub fn forget_tap(&self) {
        self.tapped.set(None);
    }

    /// The player left it: made again, it doesn't come back tuning.
    pub fn stop_tuning(&self) {
        self.tuner.show(false);
    }

    /// Taking over from `before`, the same rig made again: what was done on
    /// it can still be undone, and its tapped tempo stands.
    #[must_use]
    pub fn after(self, before: &Live) -> Live {
        self.history.replace(before.history.borrow().clone());
        self.tapped.set(before.tapped.get());
        // Tuning while it was made again: still tuning, still muted.
        if before.tuner.shown.load(Relaxed) {
            self.rig.mute_input(true);
            self.tuner.show(true);
            self.tuning.set(true);
        }
        self
    }

    /// The profile a screen of it opens on: as it's edited by now, on the
    /// patch heard.
    fn profile_now(&self) -> Profile {
        let mut profile = self
            .document
            .profile()
            .filter(|held| held.validate().is_ok())
            .unwrap_or_else(|| self.profile.clone());
        if let Some(bpm) = self.tapped.get() {
            profile.tempo_bpm = bpm;
        }
        put_on(&mut profile, &self.rig.playing());
        profile
    }
}

/// The tuner's listening, off the screen's thread: while it's shown, ten
/// times a second, the instrument's latest frames read for their pitch.
/// A browser has no thread for it: there the reading is taken when the
/// screen asks (it asks ten times a second).
#[derive(Clone)]
pub struct Tuner {
    shown: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<TunerReading>>>,
    #[cfg(target_arch = "wasm32")]
    rig: (Weak<dyn LiveRig>, u32),
}

impl Tuner {
    /// Starts its thread, listening to `rig` at `rate` while the rig is there.
    #[cfg(not(target_arch = "wasm32"))]
    fn start(rig: Weak<dyn LiveRig>, rate: u32) -> Self {
        let tuner = Tuner {
            shown: Arc::new(AtomicBool::new(false)),
            latest: Arc::new(Mutex::new(None)),
        };
        let (shown, latest) = (tuner.shown.clone(), tuner.latest.clone());
        std::thread::Builder::new()
            .name("tuner".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(100));
                    let Some(rig) = rig.upgrade() else { return };
                    if shown.load(Relaxed) {
                        let reading = pitch::read(&rig.heard(), rate as f32, pitch::BASS_FLOOR_HZ);
                        *latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(reading);
                    }
                }
            })
            .expect("a thread for the tuner");
        tuner
    }

    /// Listening to `rig` at `rate`, read when the screen asks.
    #[cfg(target_arch = "wasm32")]
    fn start(rig: Weak<dyn LiveRig>, rate: u32) -> Self {
        Tuner {
            shown: Arc::new(AtomicBool::new(false)),
            latest: Arc::new(Mutex::new(None)),
            rig: (rig, rate),
        }
    }

    fn show(&self, shown: bool) {
        self.shown.store(shown, Relaxed);
        if !shown {
            *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    /// The reading since the last take, if any.
    #[cfg(not(target_arch = "wasm32"))]
    fn take(&self) -> Option<TunerReading> {
        self.latest.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// The reading now, while it's shown.
    #[cfg(target_arch = "wasm32")]
    fn take(&self) -> Option<TunerReading> {
        let rig = self.rig.0.upgrade()?;
        self.shown
            .load(Relaxed)
            .then(|| pitch::read(&rig.heard(), self.rig.1 as f32, pitch::BASS_FLOOR_HZ))
    }
}

/// What the tuner shows: whether it's up, the last reading, and its cents
/// smoothed so the needle glides (old Signal's EMA, 0.35).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TunerView {
    pub shown: bool,
    pub reading: TunerReading,
    pub cents: f32,
}

/// A switch held down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    pub switch: usize,
    pub at: Instant,
    /// Its hold already fired.
    pub held: bool,
}

/// The audio light's readings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Health {
    /// `None` until the first reading, which is the baseline (start-up's glitches don't light it red).
    pub xruns: Option<u64>,
    pub last_xrun: Option<Instant>,
    pub round_trip_ms: f64,
    pub dropped: u64,
    /// The output meter, in dBFS, falling slowly.
    pub peak_db: f32,
    /// The foot controller is heard.
    pub midi: bool,
    /// The keyboards the rig is played from, where it's played from any here.
    pub keyboards: Option<KeyboardsHeard>,
}

/// The first keyboard in `now` pulled out since `was`.
fn pulled_out<'a>(was: Option<&KeyboardsHeard>, now: Option<&'a KeyboardsHeard>) -> Option<&'a String> {
    now?.gone.iter().find(|name| was.is_some_and(|was| !was.gone.contains(name)))
}

impl Health {
    /// No xrun in the last five seconds.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.last_xrun.is_none_or(|at| at.elapsed() > Duration::from_secs(5))
    }

    /// The output meter, 0..1 over 60 dB.
    #[must_use]
    pub fn level(&self) -> f64 {
        f64::from(((self.peak_db + 60.0) / 60.0).clamp(0.0, 1.0))
    }
}

/// The rig as the screens see it: context, cheap to clone.
#[derive(Clone)]
pub struct Rig {
    pub live: Rc<Live>,
    pub profile: Signal<Profile>,
    /// The block picked in the chain (the old routing selection).
    pub selected: Signal<Option<String>>,
    /// The slot tapped that a capture is being picked for.
    pub filling: Signal<Option<(String, Slot)>>,
    /// The block another is being picked for in the browser, until it closes.
    pub replacing: Signal<Option<String>>,
    /// What the browser is trying on the playing patch, until it's kept.
    pub trying: Signal<Option<Trying>>,
    pub health: Signal<Health>,
    pub toast: Signal<Option<(String, Instant)>>,
    pub pressed: Signal<Vec<Press>>,
    pub taps: Signal<logic::TapTempo>,
    pub tuner: Signal<TunerView>,
    /// The block preset last applied to each block (by patch and block id): what the
    /// preset bar names, and what its dot compares against.
    applied: Signal<std::collections::BTreeMap<(String, String), (String, signal_performance::presets::BlockPreset)>>,
    /// The module preset last applied, by patch and module (`Time` → `Ambience · Hall`):
    /// what the browser marks as playing.
    modules_applied: Signal<std::collections::BTreeMap<(String, String), String>>,
    /// Program mode: a patch pressed on the screen while following is
    /// written into the section the show is in (the app's `program`).
    pub program: Signal<bool>,
    /// How many times the history changed: read by who draws it.
    history: Signal<u32>,
    /// The song on and its overrides of the profile's sounds (the app's).
    pub song: Signal<Option<SongOverridesNow>>,
    /// Where an edit of a block goes: the profile, or the song on.
    pub scope: Signal<EditScope>,
}

/// Patch `which` of `to` made as `from` has it, when both have it.
fn copy_patch(which: &Playing, from: &Profile, to: &mut Profile) {
    let was = from.stacks.iter().find(|stack| stack.id == which.stack);
    let was = was.and_then(|stack| stack.patches.iter().find(|patch| patch.id == which.patch));
    let on = to.stacks.iter_mut().find(|stack| stack.id == which.stack);
    let on = on.and_then(|stack| stack.patches.iter_mut().find(|patch| patch.id == which.patch));
    if let (Some(on), Some(was)) = (on, was) {
        on.clone_from(was);
    }
}

/// Where the FX row's edits go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditScope {
    /// The profile itself.
    #[default]
    Profile,
    /// Every scene, for the song on.
    Song,
    /// The scene playing, for the song on.
    Scene,
}

/// The song on (by title), its overrides, and where an edit of them goes:
/// the app's.
#[derive(Clone, PartialEq)]
pub struct SongOverridesNow {
    pub title: String,
    pub overrides: signal_cues::SongOverrides,
    pub on_edit: Callback<signal_cues::OverrideEdit, Result<(), String>>,
}

impl SongOverridesNow {
    /// What it overrides in `scope`.
    fn blocks(&self, scope: &signal_cues::Scope) -> signal_cues::Blocks {
        match scope {
            signal_cues::Scope::Song => self.overrides.song_wide.clone(),
            signal_cues::Scope::Scene(patch) => self.overrides.scenes.get(patch).cloned().unwrap_or_default(),
        }
    }
}

impl PartialEq for Rig {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.live, &other.live)
    }
}

/// What a new profile starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewProfile {
    /// The factory rig (the one a first start plays).
    Factory,
    /// The layout's modules and one stack with one empty patch.
    Empty,
    /// A copy of the profile loaded.
    Copy,
}

/// A new profile `name` from `from`: the factory rig `factory`, empty,
/// or a copy of `loaded`. Its playing patch is its first.
#[must_use]
pub fn new_profile(from: NewProfile, name: &str, loaded: &Profile, factory: &Profile) -> Profile {
    use signal_performance::{Patch, PatchId, Playing, Stack, StackId, Switch, SwitchBank};
    let mut made = match from {
        NewProfile::Factory => factory.clone(),
        NewProfile::Copy => loaded.clone(),
        NewProfile::Empty => {
            let (stack, patch) = (StackId("stack".into()), PatchId("patch".into()));
            Profile {
                name: String::new(),
                stacks: vec![Stack {
                    id: stack.clone(),
                    name: "Stack".into(),
                    colour: "#38bdf8".into(),
                    patches: vec![Patch {
                        id: patch.clone(),
                        name: "Patch".into(),
                        chain: signal::Chain::serial("Patch", Vec::new()),
                        modules: Vec::new(),
                        variations: Vec::new(),
                    }],
                    playing_patch: 0,
                }],
                switches: SwitchBank {
                    main: [
                        Switch::Stack(stack.clone()),
                        Switch::Empty,
                        Switch::Empty,
                        Switch::Empty,
                        Switch::TapTempo,
                    ],
                    hold: Default::default(),
                },
                playing: Playing { stack, patch },
                tempo_bpm: 120.0,
                layout: factory.layout.clone(),
            }
        }
    };
    made.name = name.trim().to_owned();
    made
}

/// The blocks of `profile`'s playing patch that `module`'s slots hold, in
/// chain order, as its preset.
#[must_use]
pub fn module_of(profile: &Profile, module: &signal_performance::layout::Module) -> signal_performance::presets::ModulePreset {
    let has = |id: &str| module.slots.iter().any(|slot| slot.blocks.iter().any(|b| b == id));
    // An amp's cabinet has no slot of its own.
    let owned = |id: &str| has(id) || (id == "cab" && has("amp"));
    signal_performance::presets::ModulePreset {
        blocks: crate::rig::blocks(profile).into_iter().filter(|b| owned(&b.id)).collect(),
    }
}

/// Where an edit of the song's own values goes, and what keeps it.
type OverrideScope = (signal_cues::Scope, SongOverridesNow);

impl Rig {
    /// Made once, in the root (its signals are the root's).
    pub fn new(live: Rc<Live>) -> Self {
        let profile = live.profile_now();
        // A screen opens with its tuner down, whatever the one before it
        // was left with; but the same rig made again goes on tuning.
        let tuning = live.tuning.take();
        live.rig.mute_input(tuning);
        live.tuner.show(tuning);
        Rig {
            live,
            profile: Signal::new(profile),
            selected: Signal::new(None),
            health: Signal::new(Health::default()),
            toast: Signal::new(None),
            pressed: Signal::new(Vec::new()),
            taps: Signal::new(logic::TapTempo::default()),
            tuner: Signal::new(TunerView {
                shown: tuning,
                ..TunerView::default()
            }),
            filling: Signal::new(None),
            replacing: Signal::new(None),
            trying: Signal::new(None),
            applied: Signal::new(std::collections::BTreeMap::new()),
            modules_applied: Signal::new(std::collections::BTreeMap::new()),
            program: Signal::new(false),
            history: Signal::new(0),
            song: Signal::new(None),
            scope: Signal::new(EditScope::Profile),
        }
    }

    /// The scope an edit of the playing scene goes to, when it goes to the
    /// song on (none: to the profile).
    fn override_scope(&self) -> Option<OverrideScope> {
        let song = self.song.peek().clone()?;
        let scope = match *self.scope.peek() {
            EditScope::Profile => return None,
            EditScope::Song => signal_cues::Scope::Song,
            EditScope::Scene => signal_cues::Scope::Scene(self.profile.peek().playing_id()),
        };
        Some((scope, song))
    }

    /// `edit` of the song on's overrides kept (the app's), said when refused.
    pub fn edit_overrides(&self, edit: signal_cues::OverrideEdit) {
        let Some(song) = self.song.peek().clone() else { return };
        if let Err(why) = self.edit_song(&song, edit, None) {
            self.say(format!("Not changed: {why}"));
        }
    }

    /// `edit` of `song`'s overrides kept, and heard: a rig on another machine
    /// has nobody else to lay them.
    fn put_song(&self, song: &SongOverridesNow, edit: signal_cues::OverrideEdit) -> Result<(), String> {
        let mut next = song.overrides.clone();
        next.edit(&edit)?;
        song.on_edit.call(edit)?;
        let profile = self.profile.peek();
        let id = profile.playing_id();
        let laid = |overrides: &signal_cues::SongOverrides| {
            let mut chain = profile.playing_patch().chain.clone();
            overrides.apply(&id, &mut chain);
            chain
        };
        let rig = &*self.live.rig;
        let tells = follow::chain_changes(&id, &laid(&song.overrides), &laid(&next), &|block, key| {
            follow::rest_of(rig, block, key)
        });
        follow::tell(rig, tells).map_err(|why| why.to_string())
    }

    /// `edit` of `song`'s overrides kept, and undoable: knob `knob` on the
    /// move is one step.
    fn edit_song(&self, song: &SongOverridesNow, edit: signal_cues::OverrideEdit, knob: Option<&str>) -> Result<(), String> {
        use signal_cues::OverrideEdit as Edit;
        let scope = match &edit {
            Edit::Set { scope, .. }
            | Edit::Bypass { scope, .. }
            | Edit::RevertParam { scope, .. }
            | Edit::RevertBlock { scope, .. }
            | Edit::RevertScope { scope }
            | Edit::Put { scope, .. } => Some(scope.clone()),
            Edit::SetProfile { .. } => None,
        };
        self.put_song(song, edit)?;
        let Some(scope) = scope else { return Ok(()) };
        let title = song.title.clone();
        let was = || Step::Song {
            blocks: song.blocks(&scope),
            title: title.clone(),
            scope: scope.clone(),
        };
        match knob {
            Some(knob) => {
                let knob = format!("{title} {scope:?} {knob}");
                if self.live.history.borrow_mut().turned(&knob, Instant::now(), was) {
                    self.history_changed();
                }
            }
            None => self.did(was()),
        }
        Ok(())
    }

    /// Block `block` of the playing scene as the song on plays it: the
    /// profile's, its overrides laid on.
    #[must_use]
    pub fn shown(&self, block: &signal::Block) -> signal::Block {
        self.shown_in(&self.profile.peek().playing_id(), block)
    }

    /// Block `block` of scene `scene`, as [`shown`](Self::shown).
    fn shown_in(&self, scene: &str, block: &signal::Block) -> signal::Block {
        let mut shown = block.clone();
        if let Some(song) = self.song.peek().as_ref() {
            if let Some(over) = song.overrides.for_scene(scene).get(&block.id) {
                shown.params.extend(over.params.iter().map(|(k, v)| (k.clone(), *v)));
                if let Some(bypass) = over.bypass {
                    shown.bypass = bypass;
                }
            }
        }
        shown
    }

    /// Patch `id`'s chain as the song plays it: its own values laid on it.
    fn sung(&self, id: &str, chain: &signal::Chain) -> signal::Chain {
        let mut chain = chain.clone();
        for block in chain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks) {
            *block = self.shown_in(id, block);
        }
        chain
    }

    // ── Actions ────────────────────────────────────────────────────────────

    /// A main-row switch went down.
    pub fn switch_down(&self, switch: usize) {
        let mut pressed = self.pressed;
        let mut down = pressed.write();
        down.retain(|press| press.switch != switch);
        down.push(Press {
            switch,
            at: Instant::now(),
            held: false,
        });
    }

    /// A main-row switch came up: a tap, unless its hold already fired.
    pub fn switch_up(&self, switch: usize) {
        let mut pressed = self.pressed;
        // Its own press: another finger's, on another switch, stays down.
        let at = pressed.peek().iter().position(|press| press.switch == switch);
        let press = at.map(|at| pressed.write().remove(at));
        if let Some(press) = press.filter(|press| !press.held) {
            let hold = logic::is_hold(press.at.elapsed()) && self.profile.peek().has_hold(switch);
            self.by_hand(PerformAction::Press { switch, hold });
        }
    }

    /// The pointer left a switch: the press is let go, nothing fires.
    pub fn switch_left(&self, switch: usize) {
        let mut pressed = self.pressed;
        if pressed.peek().iter().any(|press| press.switch == switch) {
            pressed.write().retain(|press| press.switch != switch);
        }
    }

    /// A hold-row tile tapped: that switch's hold.
    pub fn hold(&self, switch: usize) {
        self.by_hand(PerformAction::Press { switch, hold: true });
    }

    /// A stack pressed on the screen.
    pub fn play_stack(&self, stack: &StackId) {
        self.by_hand(PerformAction::PlayStack { stack: stack.clone() });
    }

    /// A patch pressed on the screen (a stack's row, the browser).
    pub fn play_patch(&self, stack: &StackId, patch: &PatchId) {
        self.by_hand(PerformAction::PlayPatch {
            stack: stack.clone(),
            patch: patch.clone(),
        });
    }

    /// A press on the screen. What came before it and still waits for the
    /// next [`tick`](Self::tick) (the pedal's presses, a section's programmed
    /// change) goes first: the press is the last thing asked for, so it's
    /// what plays, never put back by a change from before it.
    fn by_hand(&self, action: PerformAction) {
        self.take_waiting();
        let played = self.perform(action);
        self.pressed_here(played);
    }

    /// The foot controller's presses, as the screen's switches' (its own
    /// messages say which row), and the changes programmed for the rig, in
    /// the order they came.
    fn take_waiting(&self) {
        let Some(footswitch) = &self.live.footswitch else { return };
        let now = Instant::now();
        for action in footswitch.take_programmed() {
            self.perform_at(action, now, true);
        }
        for (action, ago) in footswitch.take_aged() {
            self.perform_at(action, now.checked_sub(ago).unwrap_or(now), false);
        }
    }

    /// A patch played by a press on the screen (never the pedal's): in
    /// program mode, while following, it's written into the section the
    /// show is in, and the toast says so, or why not.
    fn pressed_here(&self, played: Option<Playing>) {
        let Some(playing) = played else { return };
        if !*self.program.peek() {
            return;
        }
        let Some(host) = crate::tablet::program_now() else { return };
        if !host.following {
            self.say("Not programmed: Signal isn't following another system");
            return;
        }
        let name = self
            .profile
            .peek()
            .stacks
            .iter()
            .flat_map(|stack| &stack.patches)
            .find(|patch| patch.id == playing.patch)
            .map_or_else(|| playing.patch.0.clone(), |patch| patch.name.clone());
        let called = signal_cues::called(&self.profile.peek(), &playing);
        match host.program.call(called) {
            Ok(()) => self.say(format!("Programmed: {name}")),
            Err(why) => self.say(format!("Not programmed: {why}")),
        }
    }

    /// `what` of the patch playing: another patch's of the same name is
    /// another.
    fn here(&self, what: &str) -> (String, String) {
        (self.profile.peek().playing_id(), what.to_owned())
    }

    /// The block preset last applied to each block of the patch playing, by
    /// block id: its name and what it set.
    #[must_use]
    pub fn applied_here(&self) -> std::collections::BTreeMap<String, (String, signal_performance::presets::BlockPreset)> {
        let id = self.profile.read().playing_id();
        let applied = self.applied.read();
        applied
            .iter()
            .filter(|((patch, _), _)| *patch == id)
            .map(|((_, block), preset)| (block.clone(), preset.clone()))
            .collect()
    }

    /// The preset last applied of module `module` on the patch playing.
    #[must_use]
    pub fn module_applied(&self, module: &str) -> Option<String> {
        let id = self.profile.read().playing_id();
        self.modules_applied.read().get(&(id, module.to_owned())).cloned()
    }

    /// Pick a block in the chain (`None`: let it go).
    pub fn select(&self, block: Option<String>) {
        let (mut selected, mut filling, mut replacing) = (self.selected, self.filling, self.replacing);
        if replacing.peek().is_some() && *replacing.peek() != block {
            replacing.set(None);
        }
        selected.set(block);
        if filling.peek().is_some() {
            filling.set(None);
        }
    }

    /// Does `action` on the profile, and what it says on the rig.
    /// What it played, when it played a patch.
    pub fn perform(&self, action: PerformAction) -> Option<Playing> {
        self.perform_at(action, Instant::now(), false)
    }

    /// As [`perform`](Self::perform), done at `at`; `programmed` by the show
    /// followed, which leaves a tuner that's up as it is.
    fn perform_at(&self, action: PerformAction, at: Instant, programmed: bool) -> Option<Playing> {
        let mut profile = self.profile;
        let outcome = profile.write().apply(action.clone());
        if let Ok(outcome) = &outcome {
            let shown = self.tuner.peek().shown;
            let (after, carry) = if programmed {
                (shown, true)
            } else {
                logic::tuner_rule(shown, outcome)
            };
            if after != shown {
                self.show_tuner(after);
            }
            if !carry {
                return None;
            }
        }
        match outcome {
            Ok(Outcome::Play(playing)) => {
                let id = signal_performance::patch_id(&playing.stack.0, &playing.patch.0);
                let was = self.live.rig.playing();
                if was != id {
                    self.live.before.replace(Some(was));
                }
                // Playing, not editing: the session's profile isn't changed.
                if !self.ask(&id) {
                    tracing::warn!(%id, "the rig has no such patch");
                }
                self.keep_tapped();
                return Some(playing);
            }
            Ok(Outcome::Toggle { block }) => self.toggle_heard(&block),
            Ok(Outcome::Tap) => self.tapped(at),
            Ok(Outcome::Song) => match crate::tablet::song_now() {
                Some(song) => song.next.call(()),
                None => tracing::info!("a Song switch with no set open"),
            },
            // An agent's turn of a macro: as the bar's.
            Ok(Outcome::Moved(moved)) => self.send_moved(&moved),
            Ok(Outcome::Tuner | Outcome::Nothing) => {}
            Err(why) => tracing::warn!(%why, ?action, "refused"),
        }
        None
    }

    /// The tempo tapped once: from the second tap on, it's the tempo.
    pub fn tap_tempo(&self) {
        self.tapped(Instant::now());
    }

    fn tapped(&self, at: Instant) {
        let mut taps = self.taps;
        let bpm = taps.write().tap(at);
        if let Some(bpm) = bpm {
            self.play_at(bpm);
        }
    }

    /// The tempo set to `bpm` while playing: the synced delays follow.
    fn play_at(&self, bpm: f64) {
        let mut profile = self.profile;
        profile.write().tempo_bpm = bpm;
        self.live.tapped.set(Some(bpm));
        self.keep_tapped();
    }

    /// The tempo tapped, if one was, on the synced delays of the patch
    /// playing: at a tap, and whenever the patch is another or is built again.
    fn keep_tapped(&self) {
        let Some(bpm) = self.live.tapped.get() else { return };
        self.live.rig.follow_tempo(bpm);
        let profile = self.profile.peek();
        let id = profile.playing_id();
        // As the song has them: a delay it takes off the tempo, or gives
        // another note, plays what it says.
        let mut chain = profile.playing_patch().chain.clone();
        for block in chain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks) {
            *block = self.shown_in(&id, block);
        }
        for each in signal_cues::synced_times(&chain, bpm) {
            self.live.rig.set(&id, &each.block, each.parameter, each.ms);
        }
    }

    /// Panic: whatever sounds is cut off, tails and all, and the rig plays
    /// on as it was, with nothing ringing.
    pub fn panic(&self) {
        let ringing = [Some(self.live.rig.playing()), self.live.before.borrow().clone()];
        let patches: Vec<(String, signal::Chain)> = follow::chains(&self.profile.peek())
            .filter(|(id, _)| ringing.iter().flatten().any(|each| each == id))
            .map(|(id, chain)| {
                let chain = self.sung(&id, chain);
                (id, chain)
            })
            .collect();
        match self.live.rig.panic(&patches) {
            Ok(()) => self.say("Silenced"),
            Err(why) => self.say(format!("Panic: {why}")),
        }
        self.keep_tapped();
        tracing::info!(patches = patches.len(), "panic");
    }

    /// Show the tuner (the instrument muted into the chain, its tails ringing
    /// on) or hide it (the instrument back).
    pub fn show_tuner(&self, shown: bool) {
        self.live.rig.mute_input(shown);
        self.live.tuner.show(shown);
        let mut tuner = self.tuner;
        tuner.set(TunerView {
            shown,
            ..TunerView::default()
        });
        tracing::info!(shown, "tuner");
    }

    /// Put capture `path` in block `block` of the playing patch: the
    /// profile edited (the engine builds the patch again and swaps it in
    /// with the switch's fade).
    pub fn set_capture(&self, block: &str, path: &std::path::Path) -> Result<(), String> {
        let path = path.display().to_string();
        tracing::info!(%block, capture = %path, "capture swapped");
        if self.change_block(block, |found| found.state = Some(path)) {
            Ok(())
        } else {
            Err(format!("no block {block} in the playing patch"))
        }
    }

    /// The player's own file at `from` in the place of `missing`, wherever
    /// the rig plays from it: copied among the captures, one step to undo.
    pub fn stand_in(&self, missing: &str, from: &std::path::Path) {
        // The dialog is open beside the window: the rig may have been closed.
        let Ok(mut next) = self.profile.try_peek().map(|profile| profile.clone()) else {
            return;
        };
        let kept = match self.live.files.keep_capture(&from.display().to_string()) {
            Ok(kept) => kept,
            Err(why) => return self.say(format!("Not changed: {why}")),
        };
        // The one that was missing, in its place again: the profile names it
        // already, and the rig hasn't read it.
        if kept == missing {
            return self.build_with(missing);
        }
        crate::rig::stand_in(&mut next, missing, &kept);
        self.change(next);
    }

    /// Every patch that plays from `file` built again.
    fn build_with(&self, file: &str) {
        let profile = self.profile.peek().clone();
        let plays = |chain: &signal::Chain| {
            let mut blocks = chain.lanes.iter().flat_map(|lane| &lane.blocks);
            blocks.any(|block| crate::rig::files_of(block).iter().any(|each| each == file))
        };
        let builds = follow::chains(&profile).filter(|(_, chain)| plays(chain)).map(|(patch, chain)| {
            let chain = Box::new(self.sung(&patch, chain));
            follow::Tell::Build { patch, chain }
        });
        if let Err(why) = follow::tell(&*self.live.rig, builds.collect()) {
            tracing::warn!(%why, "the rig didn't take the file");
            self.say(format!("Not on the rig: {why}"));
        }
        // What's missing is looked for again as the profile is set.
        let mut shown = self.profile;
        shown.set(profile);
        self.keep_tapped();
    }

    /// A finger takes a knob, or lets go of it: till then it is one step to
    /// undo.
    pub fn hold_knob(&self, held: bool) {
        self.live.history.borrow_mut().hold(held);
    }

    /// Turn macro `name` of the playing patch to `value` (0 to 1): every
    /// parameter it moves, in the profile (the engine sets them).
    pub fn set_macro(&self, name: &str, value: f64) {
        let was = self.profile.peek().clone();
        let mut signal = self.profile;
        let moved = signal.write().set_macro(name, value);
        match moved {
            Ok(moved) => {
                self.turned(&format!("macro {name}"), || was);
                self.send_moved(&moved);
            }
            Err(why) => tracing::warn!(%why, %name, "macro not turned"),
        }
    }

    /// What a macro moved, on the rig now (a standalone rig hears only what
    /// it's sent: the document only saves) and saved with the profile.
    fn send_moved(&self, moved: &[(String, String, f64)]) {
        let id = self.profile.peek().playing_id();
        for (block, parameter, value) in moved {
            let is_there = if parameter == signal::BYPASS {
                self.live.rig.bypass(&id, block, *value >= 0.5)
            } else {
                self.live.rig.set(&id, block, parameter, *value)
            };
            if !is_there {
                tracing::debug!(%id, %block, %parameter, "the rig has no such parameter");
            }
        }
        self.say_refused(self.edit());
    }

    /// Where macro `name` rests in the playing scene: its value in the
    /// starter profile's same scene, else the middle.
    #[must_use]
    pub fn macro_rest(&self, name: &str) -> f64 {
        let profile = self.profile.peek();
        let playing = &profile.playing;
        let knob = |patch: &signal_performance::Patch| patch.chain.macros.iter().find(|m| m.name == name).cloned();
        let stacks = &self.live.starter.stacks;
        let same = stacks
            .iter()
            .find(|s| s.id == playing.stack)
            .and_then(|s| s.patches.iter().find(|p| p.id == playing.patch))
            .and_then(knob);
        // A patch made since, from one of the starter's: that one's knob,
        // which moves what this one does.
        let copied = || {
            let mine = knob(profile.playing_patch())?;
            let mut all = stacks.iter().flat_map(|s| &s.patches).filter_map(knob);
            all.find(|theirs| !mine.targets.is_empty() && theirs.targets == mine.targets)
        };
        same.or_else(copied).map_or(0.5, |m| m.value.get())
    }

    /// Apply block preset `name` to block `block` of the playing patch:
    /// every value it holds and its on/off, on the rig and in the profile.
    pub fn apply_block_preset(&self, block: &str, kind: &str, name: &str) {
        let mut preset = match self.live.files.load_preset(kind, name) {
            Ok(preset) => preset,
            Err(why) => {
                self.say(format!("Preset {name} didn't load: {why}"));
                return;
            }
        };
        let found = self.profile.peek().blocks().into_iter().find(|each| each.id == block);
        let Some(found) = found.map(|each| self.shown(&each)) else { return };
        preset.params = crate::library::stated(kind, &preset, &found.params);
        if let Some((scope, song)) = self.override_scope() {
            if self.scene_keeps(|_| true, block) {
                return self.say("This scene has its own: change it in SCENE");
            }
            let mut wanted = preset.params.clone();
            // What the preset doesn't say rests, whatever the block had.
            for key in found.params.keys().filter(|key| !preset.params.contains_key(*key)) {
                if let Some(rest) = follow::rest_of(&*self.live.rig, &found, key) {
                    wanted.insert(key.clone(), rest);
                }
            }
            // One edit, and one step to undo.
            let mut blocks = song.blocks(&scope);
            let own = blocks.entry(block.to_owned()).or_default();
            own.params.extend(wanted);
            own.bypass = Some(preset.bypass);
            if let Err(why) = self.edit_song(&song, signal_cues::OverrideEdit::Put { scope, blocks }, None) {
                return self.say(format!("Not changed: {why}"));
            }
        } else {
            self.change_block(block, |found| {
                found.params.clone_from(&preset.params);
                found.bypass = preset.bypass;
            });
        }
        let mut applied = self.applied;
        applied.write().insert(self.here(block), (name.to_owned(), preset));
    }

    /// Module preset `name` of module `module` on the playing patch: each of
    /// its blocks takes its values, one the patch hasn't is added
    /// ([`crate::library::apply_module`]); the profile edited and saved, the
    /// rig given the patch.
    pub fn apply_module_preset(&self, module: &str, name: &str) {
        let preset = match self.live.files.load_module_preset(module, name) {
            Ok(preset) => preset,
            Err(why) => return self.say(format!("{module} {name} didn't load: {why}")),
        };
        let changed = self.change_playing(|chain| Ok(crate::library::apply_module(chain, &preset)));
        if let Ok(ids) = changed {
            tracing::info!(%module, %name, blocks = ?ids, "module preset applied");
            let mut applied = self.modules_applied;
            applied.write().insert(self.here(module), name.to_owned());
            self.say(format!("{module}: {name}"));
        }
    }

    /// Block preset `name` of kind `kind` on the playing patch: the picked
    /// block when it's of that kind, else its first of that kind, else a
    /// new one added ([`crate::library::apply_block`]); the profile edited
    /// and saved, the rig given the patch.
    pub fn apply_block_preset_to_patch(&self, kind: &str, name: &str) {
        let preset = match self.live.files.load_preset(kind, name) {
            Ok(preset) => preset,
            Err(why) => return self.say(format!("Preset {name} didn't load: {why}")),
        };
        let target = self.selected.peek().clone();
        let of_kind = |id: &String| {
            self.profile
                .peek()
                .blocks()
                .iter()
                .any(|block| block.id == *id && block.kind == signal::BlockKind::Signal(kind.to_owned()))
        };
        // Looked up first: a block in its place is picked, which writes it.
        let replacing = self.replacing.peek().clone();
        // In SONG or SCENE it's the song's, as the preset bar's is.
        if replacing.is_none() && self.override_scope().is_some() {
            let blocks = self.profile.peek().blocks();
            let is = |block: &&signal::Block| block.kind == signal::BlockKind::Signal(kind.to_owned());
            let picked = blocks.iter().filter(is).find(|block| Some(&block.id) == target.as_ref());
            if let Some(block) = picked.or_else(|| blocks.iter().find(is)) {
                return self.apply_block_preset(&block.id, kind, name);
            }
        }
        if let Some(block) = replacing.filter(|id| !of_kind(id)) {
            self.edit_blocks(BlockEdit::Replace {
                block,
                with: crate::library::from_preset(kind, name, &preset),
            });
            return self.say(name);
        }
        if let Ok(id) = self.change_playing(|chain| crate::library::apply_block(chain, kind, &preset, target.as_deref())) {
            let mut preset = preset;
            let had = self.profile.peek().blocks().into_iter().find(|each| each.id == id);
            preset.params = crate::library::stated(kind, &preset, &had.map(|had| had.params).unwrap_or_default());
            let mut applied = self.applied;
            applied.write().insert(self.here(&id), (name.to_owned(), preset));
            self.say(format!("{name} on {id}"));
        }
    }

    /// The playing patch's chain changed by `change`: in the profile (saved
    /// through the document), and on the rig (`replace_patch`, its blocks
    /// rebuilt). What `change` says, or why it was refused (said too).
    fn change_playing<T>(&self, change: impl FnOnce(&mut signal::Chain) -> Result<T, String>) -> Result<T, ()> {
        let mut next = self.profile.peek().clone();
        let Some(patch) = next.playing_patch_mut() else { return Err(()) };
        let out = change(&mut patch.chain).map_err(|why| self.say(why))?;
        self.change(next);
        Ok(out)
    }

    /// Block `block` of the playing patch changed by `change`: heard, kept
    /// and undoable. False: no such block.
    fn change_block(&self, block: &str, change: impl FnOnce(&mut signal::Block)) -> bool {
        let mut next = self.profile.peek().clone();
        let Some(found) = next.block_mut(block) else { return false };
        change(found);
        self.change(next);
        true
    }

    /// The profile edited, as `next`: heard, kept and undoable.
    fn change(&self, next: Profile) {
        let was = self.profile.peek().clone();
        if was == next {
            return;
        }
        self.did(Step::Profile(was));
        self.put_profile(next);
    }

    /// `change` made to the playing patch's blocks, and the block it's about
    /// picked: that one (none: refused, or no block is left).
    pub fn edit_blocks(&self, change: BlockEdit) -> Option<String> {
        let Playing { stack, patch } = self.profile.peek().playing.clone();
        let made = self
            .edit_profile(signal_performance::ProfileEdit::Blocks { stack, patch, change })
            .ok()?;
        self.select(made.block.clone());
        made.block
    }

    /// `block` added to the playing patch, where one of its id goes in a rig.
    /// A synced delay's times are its note's at the rig's tempo.
    pub fn add_block(&self, block: signal::Block) -> Option<String> {
        let after = comes_after(&self.profile.peek().playing_patch().chain, &block.id);
        self.edit_blocks(BlockEdit::Add {
            block: self.on_the_tempo(block),
            after,
        })
    }

    /// `block`, its delay times their notes' at the rig's tempo when synced.
    fn on_the_tempo(&self, mut block: signal::Block) -> signal::Block {
        let alone = signal::Chain::serial("", vec![block.clone()]);
        let times = signal_cues::synced_times(&alone, self.profile.peek().tempo_bpm);
        block
            .params
            .extend(times.into_iter().map(|each| (each.parameter.to_owned(), each.ms)));
        block
    }

    /// `with` picked in the browser: in the place of the block being
    /// replaced, else added where one of its id goes.
    pub fn place_block(&self, with: signal::Block) -> Option<String> {
        let replacing = self.replacing.peek().clone();
        match replacing {
            Some(block) => self.edit_blocks(BlockEdit::Replace {
                block,
                with: self.on_the_tempo(with),
            }),
            None => self.add_block(with),
        }
    }

    /// Another block to be picked in the browser for block `block`.
    pub fn replace(&self, block: &str) {
        self.select(Some(block.to_owned()));
        let mut replacing = self.replacing;
        replacing.set(Some(block.to_owned()));
    }

    /// `change` made to what's kept of the playing patch's blocks.
    pub fn edit_variations(&self, change: VariationEdit) {
        let Playing { stack, patch } = self.profile.peek().playing.clone();
        // Refused: the screen says why.
        let _ = self.edit_profile(signal_performance::ProfileEdit::Variations { stack, patch, change });
    }

    /// `slot` of module `module`, which nothing fills, tapped: what one of its
    /// kind starts with is put in it. A capture's waits for the one picked in the browser
    /// ([`Rig::fill_with_capture`]).
    pub fn fill_slot(&self, module: &str, slot: &Slot) {
        let id = slot.blocks.first().map_or(slot.kind.as_str(), String::as_str);
        if let Some(block) = starting(&slot.kind, id, &slot.name) {
            self.put_in(module, slot, block);
        } else if slot.kind == "amp" {
            self.select(None);
            let mut filling = self.filling;
            filling.set(Some((module.to_owned(), slot.clone())));
        } else {
            self.say(format!("No {} to add", slot.name));
        }
    }

    /// `block` in the empty `slot` of `module`, where the grid draws it.
    fn put_in(&self, module: &str, slot: &Slot, block: signal::Block) -> Option<String> {
        let after = crate::tablet::slot_after(&self.profile.peek(), module, slot, &block.id);
        self.edit_blocks(BlockEdit::Add {
            block: self.on_the_tempo(signal::Block {
                module: Some(module.to_owned()),
                ..block
            }),
            after,
        })
    }

    /// Capture `path` in a new block: the slot waiting for it, else `id`'s.
    pub fn fill_with_capture(&self, id: &str, path: &str) -> Option<String> {
        let slot = self.filling.peek().clone();
        let id = slot.as_ref().and_then(|(_, slot)| slot.blocks.first()).map_or(id, String::as_str);
        let name = std::path::Path::new(path)
            .parent()
            .and_then(|folder| folder.file_name())
            .map(|name| name.to_string_lossy().into_owned());
        let block = signal::Block {
            name: name.unwrap_or_default(),
            state: Some(path.to_owned()),
            ..signal::Block::signal(id, "nam")
        };
        match &slot {
            Some((module, slot)) if self.replacing.peek().is_none() => self.put_in(module, slot, block),
            _ => self.place_block(block),
        }
    }

    /// `named` tried from the browser by `change`: heard at once, what it
    /// was before kept to go back to. Trying another goes on from there.
    pub fn try_out(&self, named: &str, change: impl FnOnce(&Rig)) {
        if self.trying.peek().as_ref().is_some_and(|now| now.before_heard) {
            self.compare(false);
        }
        let here = self.profile.peek().clone();
        change(self);
        if *self.profile.peek() == here {
            return;
        }
        let mut trying = self.trying;
        let before = trying
            .peek()
            .as_ref()
            .filter(|now| now.before.playing == here.playing)
            .map_or(here, |now| now.before.clone());
        trying.set(Some(Trying {
            named: named.to_owned(),
            before,
            after: self.profile.peek().clone(),
            before_heard: false,
        }));
    }

    /// `back` as it's put on now: what is being played stays, the patch and
    /// each stack's last one, where `back` has them.
    fn as_played(&self, mut back: Profile) -> Profile {
        let here = self.profile.peek();
        let has = |playing: &Playing| {
            let stack = back.stacks.iter().find(|stack| stack.id == playing.stack);
            stack.is_some_and(|stack| stack.patches.iter().any(|patch| patch.id == playing.patch))
        };
        if has(&here.playing) {
            back.playing = here.playing.clone();
        }
        for stack in &mut back.stacks {
            let last = here
                .stacks
                .iter()
                .find(|mine| mine.id == stack.id)
                .and_then(|mine| mine.patches.get(mine.playing_patch));
            if let Some(at) = last.and_then(|last| stack.patches.iter().position(|patch| patch.id == last.id)) {
                stack.playing_patch = at;
            }
        }
        back
    }

    /// Hear the patch as it was before the browser's try, or with it.
    pub fn compare(&self, before: bool) {
        let Some(mut now) = self.trying.peek().clone() else { return };
        if now.before_heard == before {
            return;
        }
        now.before_heard = before;
        // The patch tried on goes back and forth, each way with what was
        // turned since; an edit of any other stays.
        let here = self.profile.peek().clone();
        let tried = now.before.playing.clone();
        let (left, put) = if before {
            (&mut now.after, &now.before)
        } else {
            (&mut now.before, &now.after)
        };
        let mut next = here.clone();
        copy_patch(&tried, put, &mut next);
        copy_patch(&tried, &here, left);
        self.put_profile(next);
        let mut trying = self.trying;
        trying.set(Some(now));
    }

    /// The try ended: kept, or the patch as it was before it (undoable).
    pub fn end_try(&self, keep: bool) {
        self.compare(false);
        let mut trying = self.trying;
        let Some(now) = trying.take() else { return };
        if !keep {
            // The patch tried on, and no other edited since.
            let mut back = self.profile.peek().clone();
            let tried = now.before.playing.clone();
            copy_patch(&tried, &now.before, &mut back);
            self.change(back);
        }
    }

    /// Knob `knob` turned, from the profile `was`: undoable, a turn a step.
    fn turned(&self, knob: &str, was: impl FnOnce() -> Profile) {
        let knob = format!("{} {knob}", self.profile.peek().playing_id());
        if self
            .live
            .history
            .borrow_mut()
            .turned(&knob, Instant::now(), || Step::Profile(was()))
        {
            self.history_changed();
        }
    }

    /// The playing patch's block `block` as a preset: its values and on/off.
    #[must_use]
    pub fn as_preset(&self, block: &str) -> Option<signal_performance::presets::BlockPreset> {
        let profile = self.profile.peek();
        profile
            .blocks()
            .into_iter()
            .find(|b| b.id == block)
            // As it's shown and heard: the song's own values too.
            .map(|b| self.shown(&b))
            .map(|b| {
                // What it leaves at its default is part of how it sounds.
                let mut params = b.params.clone();
                for parameter in self.live.rig.parameters_of(&b).unwrap_or_default() {
                    params.entry(signal::parameter_key(&parameter.id)).or_insert(parameter.default);
                }
                signal_performance::presets::BlockPreset { params, bypass: b.bypass }
            })
    }

    /// Save block `block` as preset `name` of its kind (over one of that name).
    pub fn save_block_preset(&self, block: &str, kind: &str, name: &str) {
        let Some(preset) = self.as_preset(block) else { return };
        let shelf = Shelf::Block(kind.to_owned());
        let was = history::read(&*self.live.files, &shelf, name);
        match self.live.files.save_preset(kind, name, &preset) {
            Ok(()) => {
                self.did(Step::File(FileStep::Was {
                    shelf,
                    name: name.to_owned(),
                    was,
                }));
                // As the block has it, which may leave a default unsaid: the
                // two are compared to say whether it was edited since.
                let shown = self
                    .profile
                    .peek()
                    .blocks()
                    .into_iter()
                    .find(|b| b.id == block)
                    .map(|b| self.shown(&b));
                let params = shown.map_or(preset.params, |b| b.params);
                let applied_now = signal_performance::presets::BlockPreset {
                    params,
                    bypass: preset.bypass,
                };
                let mut applied = self.applied;
                applied.write().insert(self.here(block), (name.to_owned(), applied_now));
                self.say(format!("Saved {name}"));
            }
            Err(why) => self.say(format!("Not saved: {why}")),
        }
    }

    /// Rename block `block`'s preset `from` to `to`.
    pub fn rename_block_preset(&self, block: &str, kind: &str, from: &str, to: &str) {
        match self.live.files.rename_preset(kind, from, to) {
            Ok(()) => {
                self.did(Step::File(FileStep::Named {
                    shelf: Shelf::Block(kind.to_owned()),
                    from: from.to_owned(),
                    to: to.to_owned(),
                }));
                let mut applied = self.applied;
                if let Some(entry) = applied.write().get_mut(&self.here(block)) {
                    entry.0 = to.to_owned();
                }
            }
            Err(why) => self.say(format!("Not renamed: {why}")),
        }
    }

    /// Delete preset `name` (kept aside on disk); block `block` no longer
    /// names it.
    pub fn delete_block_preset(&self, block: &str, kind: &str, name: &str) {
        let shelf = Shelf::Block(kind.to_owned());
        let was = history::read(&*self.live.files, &shelf, name);
        match self.live.files.delete_preset(kind, name) {
            Ok(()) => {
                self.did(Step::File(FileStep::Was {
                    shelf,
                    name: name.to_owned(),
                    was,
                }));
                let mut applied = self.applied;
                applied.write().remove(&self.here(block));
                self.say(format!("Deleted {name}"));
            }
            Err(why) => self.say(format!("Not deleted: {why}")),
        }
    }

    /// Say `text` for two seconds over the screen: nothing, when the screen
    /// is gone (a file dialog is answered after its rig is closed).
    pub fn say(&self, text: impl Into<String>) {
        let mut toast = self.toast;
        if let Ok(mut said) = toast.try_write() {
            *said = Some((text.into(), Instant::now()));
        }
    }

    /// Whether an edit in the SONG scope isn't what's heard: the scene
    /// playing has its own of it in `block`, which the song plays.
    fn scene_keeps(&self, has: impl Fn(&signal_cues::BlockOverride) -> bool, block: &str) -> bool {
        let song = self.song.peek();
        *self.scope.peek() == EditScope::Song
            && song
                .as_ref()
                .and_then(|song| song.overrides.scenes.get(&self.profile.peek().playing_id()))
                .and_then(|scene| scene.get(block))
                .is_some_and(has)
    }

    /// A switch's block turned the other way from how it's heard: where the
    /// song on has its own say of it, that is what's flipped. The profile's
    /// would change nothing, laid over again a moment later.
    fn toggle_heard(&self, block: &str) {
        let id = self.profile.peek().playing_id();
        let says = |blocks: &std::collections::BTreeMap<String, signal_cues::BlockOverride>| {
            blocks.get(block).is_some_and(|over| over.bypass.is_some())
        };
        let scope = self.song.peek().as_ref().and_then(|song| {
            if song.overrides.scenes.get(&id).is_some_and(says) {
                Some(signal_cues::Scope::Scene(id.clone()))
            } else {
                says(&song.overrides.song_wide).then_some(signal_cues::Scope::Song)
            }
        });
        let found = self.profile.peek().blocks().into_iter().find(|b| b.id == block);
        let (Some(scope), Some(found)) = (scope, found) else {
            return self.set_bypass(block, None);
        };
        let now = !self.shown(&found).bypass;
        self.edit_overrides(signal_cues::OverrideEdit::Bypass {
            scope,
            block: block.to_owned(),
            bypass: Some(now),
        });
        self.live.rig.bypass(&id, block, now);
    }

    /// Bypass block `block` of the playing patch (`None`: flip it), in the
    /// profile (the engine follows).
    pub fn set_bypass(&self, block: &str, bypass: Option<bool>) {
        if let Some((scope, song)) = self.override_scope() {
            let found = self.profile.peek().blocks().into_iter().find(|b| b.id == block);
            let Some(found) = found.map(|b| self.shown(&b)) else { return };
            let now = bypass.unwrap_or(!found.bypass);
            if self.scene_keeps(|over| over.bypass.is_some(), block) {
                return self.say("This scene has its own: change it in SCENE");
            }
            let edit = signal_cues::OverrideEdit::Bypass {
                scope,
                block: block.to_owned(),
                bypass: Some(now),
            };
            if let Err(why) = self.edit_song(&song, edit, None) {
                return self.say(format!("Not changed: {why}"));
            }
            self.live.rig.bypass(&self.profile.peek().playing_id(), block, now);
            return;
        }
        if !self.change_block(block, |found| found.bypass = bypass.unwrap_or(!found.bypass)) {
            tracing::warn!(%block, "no such block in the playing patch");
        }
    }

    /// Blocks `blocks` of the playing patch bypassed, or none of them: one
    /// step to undo.
    pub fn bypass_all(&self, blocks: &[String], bypass: bool) {
        if self.override_scope().is_some() {
            for block in blocks.iter().filter(|block| !block.starts_with("slot:")) {
                self.set_bypass(block, Some(bypass));
            }
            return;
        }
        // Never refused.
        let _ = self.change_playing(|chain| {
            for block in chain
                .lanes
                .iter_mut()
                .flat_map(|lane| &mut lane.blocks)
                .filter(|block| blocks.contains(&block.id))
            {
                block.bypass = bypass;
            }
            Ok(())
        });
    }

    /// `blocks` laid on the playing patch, as a module preset's are: each in
    /// the place of the one of its id, else added where it goes.
    pub fn lay_blocks(&self, blocks: Vec<signal::Block>) {
        let preset = signal_performance::presets::ModulePreset { blocks };
        // Never refused.
        let _ = self.change_playing(|chain| Ok(crate::library::apply_module(chain, &preset)));
    }

    /// Set parameter `key` of block `block` of the playing patch, in the
    /// profile (the engine follows).
    pub fn set_parameter(&self, block: &str, key: &str, value: f64) {
        // The song on's, not the profile's: kept with the song, heard now.
        if let Some((scope, song)) = self.override_scope() {
            if self.scene_keeps(|over| over.params.contains_key(key), block) {
                return self.say("This scene has its own: change it in SCENE");
            }
            let edit = signal_cues::OverrideEdit::Set {
                scope,
                block: block.to_owned(),
                param: key.to_owned(),
                value,
            };
            if let Err(why) = self.edit_song(&song, edit, Some(&format!("{block}/{key}"))) {
                return self.say(format!("Not changed: {why}"));
            }
            self.live.rig.set(&self.profile.peek().playing_id(), block, key, value);
            return;
        }
        if !self
            .profile
            .peek()
            .playing_patch()
            .chain
            .lanes
            .iter()
            .any(|lane| lane.blocks.iter().any(|each| each.id == block))
        {
            return;
        }
        self.turned(&format!("{block} {key}"), || self.profile.peek().clone());
        let mut signal = self.profile;
        let mut profile = signal.write();
        let Some(found) = profile.block_mut(block) else { return };
        found.params.insert(key.to_owned(), value);
        let id = profile.playing_id();
        drop(profile);
        // On the rig playing too (the document only saves).
        if !self.live.rig.set(&id, block, key, value) {
            tracing::debug!(%id, %block, %key, "the rig has no such parameter");
        }
        self.say_refused(self.edit());
    }

    /// Show block `block` through face package `face`, or its Pro (`None`):
    /// the view only (a face's algorithm comes with it as parameters).
    pub fn set_face(&self, block: &str, face: Option<String>) {
        self.change_block(block, |found| found.face = face);
    }

    /// Block `block`'s file (a capture, an impulse response) at `path`, or none.
    pub fn set_asset(&self, block: &str, path: Option<String>) {
        self.change_block(block, |found| found.asset = path.map(signal::AssetRef::path));
    }

    /// Block `block`'s state (an amp simulator's files, as JSON).
    pub fn set_state(&self, block: &str, state: Option<String>) {
        self.change_block(block, |found| found.state = state);
    }

    /// What block `block` keeps in words under `key` (what a band is called),
    /// or nothing.
    pub fn set_text(&self, block: &str, key: String, text: Option<String>) {
        self.change_block(block, |found| match text {
            Some(text) => {
                found.texts.insert(key, text);
            }
            None => {
                found.texts.remove(&key);
            }
        });
    }

    /// Move parameter `key` of `block` by `delta` of its range (a stepped one a step).
    pub fn nudge(&self, block: &str, parameter: &Parameter, delta: f64) {
        let key = signal::parameter_key(&parameter.id);
        // From where the layer it goes to has it.
        let now = match self.override_scope() {
            Some(_) => self.value(block, &key, parameter),
            None => {
                let own = self.profile.peek().blocks().into_iter().find(|each| each.id == block);
                own.and_then(|own| own.params.get(&key).copied()).unwrap_or(parameter.default)
            }
        };
        self.set_parameter(block, &key, stepped(parameter, now, delta));
    }

    /// `edit` made to the profile (a stack or a patch made, renamed,
    /// moved, deleted), kept and undoable; what it made. Refused, nothing
    /// changes and the screen says why.
    ///
    /// # Errors
    ///
    /// The edit's rule refused it.
    pub fn edit_profile(&self, edit: signal_performance::ProfileEdit) -> Result<signal_performance::Edited, signal_performance::EditError> {
        let mut next = self.profile.peek().clone();
        let made = next.edit(edit).inspect_err(|why| self.say(format!("Not changed: {why}")))?;
        self.change(next);
        Ok(made)
    }

    /// `step` puts back what was just done: undoable.
    fn did(&self, step: Step) {
        self.live.history.borrow_mut().did(step);
        self.history_changed();
    }

    fn history_changed(&self) {
        let mut history = self.history;
        history += 1;
    }

    /// Whether a Save button has something to do: there are changes to save,
    /// or there's no telling.
    #[must_use]
    pub fn can_save(&self) -> bool {
        let _ = (self.profile.read(), self.history.read());
        !self.live.autosaves && self.live.document.unsaved().unwrap_or(true)
    }

    /// Whether there's something to undo, and to redo.
    #[must_use]
    pub fn can_undo_redo(&self) -> (bool, bool) {
        let _ = self.history.read();
        let history = self.live.history.borrow();
        (history.can_undo(), history.can_redo())
    }

    /// `step` put back: the step that undoes that (none: the files refused).
    fn revert(&self, step: Step) -> Option<Step> {
        match step {
            Step::Profile(mut back) => {
                let now = self.profile.peek().clone();
                // The tempo is played, not edited.
                back.tempo_bpm = now.tempo_bpm;
                // Nor is what the rig's called now undone with an edit of its
                // sounds: only a rename itself is.
                let called = std::mem::replace(&mut back.name, now.name.clone());
                if back == now {
                    back.name = called;
                }
                self.put_profile(self.as_played(back));
                Some(Step::Profile(now))
            }
            Step::Song { title, scope, blocks } => {
                let Some(song) = self.song.peek().clone().filter(|song| song.title == title) else {
                    self.say(format!("That was changed in {title}: not undone here"));
                    return None;
                };
                let now = song.blocks(&scope);
                let edit = signal_cues::OverrideEdit::Put {
                    scope: scope.clone(),
                    blocks,
                };
                if let Err(why) = self.put_song(&song, edit) {
                    self.say(format!("Not undone: {why}"));
                    return None;
                }
                Some(Step::Song { title, scope, blocks: now })
            }
            Step::File(file) => match file.revert(&*self.live.files) {
                Ok(inverse) => Some(Step::File(inverse)),
                Err(why) => {
                    self.say(format!("Not undone: {why}"));
                    None
                }
            },
        }
    }

    /// The playing patch's blocks that module `module` (of the layout)
    /// holds, kept as its preset `name`.
    pub fn save_module_preset(&self, module: &signal_performance::layout::Module, name: &str) {
        // As it's shown and heard: the song's own values too.
        let mut heard = self.profile.peek().clone();
        for block in self.profile.peek().blocks() {
            if let Some(own) = heard.block_mut(&block.id) {
                *own = self.shown(&block);
            }
        }
        let preset = module_of(&heard, module);
        if preset.blocks.is_empty() {
            return self.say(format!("{} has nothing in this patch to keep", module.name));
        }
        let shelf = Shelf::Module(module.name.clone());
        let was = history::read(&*self.live.files, &shelf, name.trim());
        match self.live.files.save_module_preset(&module.name, name.trim(), &preset) {
            Ok(()) => {
                self.did(Step::File(FileStep::Was {
                    shelf,
                    name: name.trim().to_owned(),
                    was,
                }));
                let mut applied = self.modules_applied;
                applied.write().insert(self.here(&module.name), name.trim().to_owned());
                self.say(format!("{}: kept as {}", module.name, name.trim()));
            }
            Err(why) => self.say(format!("Not kept: {why}")),
        }
    }

    /// Module `module`'s preset `from` named `to`.
    pub fn rename_module_preset(&self, module: &str, from: &str, to: &str) {
        match self.live.files.rename_module_preset(module, from, to.trim()) {
            Ok(()) => {
                self.did(Step::File(FileStep::Named {
                    shelf: Shelf::Module(module.to_owned()),
                    from: from.to_owned(),
                    to: to.trim().to_owned(),
                }));
                let mut applied = self.modules_applied;
                let mut applied = applied.write();
                for (_, name) in applied.iter_mut().filter(|((_, of), name)| of == module && *name == from) {
                    *name = to.trim().to_owned();
                }
            }
            Err(why) => self.say(format!("Not renamed: {why}")),
        }
    }

    /// Module `module`'s preset `name` deleted (kept aside by the files).
    pub fn delete_module_preset(&self, module: &str, name: &str) {
        let shelf = Shelf::Module(module.to_owned());
        let was = history::read(&*self.live.files, &shelf, name);
        match self.live.files.delete_module_preset(module, name) {
            Ok(()) => {
                self.did(Step::File(FileStep::Was {
                    shelf,
                    name: name.to_owned(),
                    was,
                }));
                let mut applied = self.modules_applied;
                applied.write().retain(|(_, of), playing| of != module || playing != name);
                self.say(format!("{module}: {name} deleted"));
            }
            Err(why) => self.say(format!("Not deleted: {why}")),
        }
    }

    /// A new profile `name` from `from`, kept beside this one: it.
    ///
    /// # Errors
    ///
    /// The files refused it (the name is taken, or can't be a file's).
    pub fn new_profile(&self, from: NewProfile, name: &str) -> Result<Profile, String> {
        let made = new_profile(from, name, &self.profile.peek(), &self.live.starter);
        self.live
            .files
            .create_profile(&made)
            .map_err(|why| why.to_string())
            .inspect_err(|why| self.say(format!("Not made: {why}")))?;
        Ok(made)
    }

    /// The last step undone (a profile edit, a preset saved, renamed or
    /// deleted); false when there's none or it couldn't be.
    pub fn undo(&self) -> bool {
        let taken = self.live.history.borrow_mut().take_undo_here(|step| self.is_here(step));
        let Some(step) = taken else {
            if self.live.history.borrow().can_undo() {
                self.say("What's left to undo was changed in another song".to_owned());
            }
            return false;
        };
        let Some(inverse) = self.revert(step) else { return false };
        self.live.history.borrow_mut().undone(inverse);
        self.history_changed();
        true
    }

    /// Whether `step` can be undone here: a song's own waits for the player
    /// to be back in it.
    fn is_here(&self, step: &Step) -> bool {
        let Step::Song { title, .. } = step else { return true };
        self.song.peek().as_ref().is_some_and(|song| song.title == *title)
    }

    /// The last undo done again; false when there's none or it couldn't be.
    pub fn redo(&self) -> bool {
        let taken = self.live.history.borrow_mut().take_redo_here(|step| self.is_here(step));
        let Some(step) = taken else {
            if self.live.history.borrow().can_redo() {
                self.say("What's left to redo was changed in another song".to_owned());
            }
            return false;
        };
        let Some(inverse) = self.revert(step) else { return false };
        self.live.history.borrow_mut().redone(inverse);
        self.history_changed();
        true
    }

    /// `profile` as the one now: heard, shown, kept, and its playing patch
    /// played if that changed (a patch new to the rig plays once the rig
    /// reloads).
    fn put_profile(&self, profile: Profile) {
        let was = self.profile.peek().playing_id();
        let now = profile.playing_id();
        let rig = &*self.live.rig;
        let tells = follow::changes(&self.profile.peek(), &profile, &|block, key| follow::rest_of(rig, block, key));
        if let Err(why) = follow::tell(rig, tells) {
            tracing::warn!(%why, "the rig didn't take the edit");
            self.say(format!("Not on the rig: {why}"));
        }
        let mut signal = self.profile;
        signal.set(profile);
        self.say_refused(self.edit());
        if was != now && !self.ask(&now) {
            tracing::info!(%now, "signal: the patch plays once the rig reloads");
        }
        self.keep_tapped();
    }

    /// The profile as it is now, edited in the session.
    fn edit(&self) -> Result<(), String> {
        self.live.document.edit(&self.profile.peek()).map_err(|why| why.to_string())
    }

    fn say_refused(&self, edited: Result<(), String>) {
        if let Err(why) = edited {
            self.say(format!("Not changed: {why}"));
        }
    }

    /// Save the profile to the library (over the one it was loaded from).
    pub fn save_to_library(&self) {
        match self.live.document.save() {
            Ok(true) => {
                self.history_changed();
                self.say("Saved");
            }
            Ok(false) => {
                self.live.files.save_profile(&self.profile.peek());
                self.say("Saved to the library");
            }
            Err(why) => self.say(format!("Not saved: {why}")),
        }
    }

    /// The rig to patch `id`; false when it hasn't it.
    fn ask(&self, id: &str) -> bool {
        self.live.asked.set(Some(Instant::now()));
        let plays = self.live.rig.play(id);
        if plays {
            // Back on the one before by somebody else's hand is a change.
            self.live.heard.replace(id.to_owned());
        }
        plays
    }

    /// Another controller of the rig (a phone, the pedal at the device)
    /// switched it: the patch it plays is the one shown, and the one a knob
    /// or a switch pressed here is for.
    fn follow_rig(&self) {
        let waits = self.live.asked.get().is_some_and(|at| at.elapsed() < ANSWERS);
        let heard = self.live.rig.playing();
        if waits || *self.live.heard.borrow() == heard {
            return;
        }
        self.live.heard.replace(heard.clone());
        let mut signal = self.profile;
        let mut shown = signal.peek().clone();
        let was = shown.playing_id();
        if was != heard && put_on(&mut shown, &heard) {
            self.live.before.replace(Some(was));
            signal.set(shown);
        }
    }

    /// The session's profile, read back: another window's edits shown. What
    /// is being played here (the patch playing, each stack's last patch,
    /// the tapped tempo) stays as it is.
    fn follow_document(&self) {
        let Some(mut held) = self.live.document.profile() else { return };
        let mut signal = self.profile;
        let here = signal.peek().clone();
        held.playing = here.playing.clone();
        held.tempo_bpm = here.tempo_bpm;
        for stack in &mut held.stacks {
            let mine = here.stacks.iter().find(|mine| mine.id == stack.id);
            // The same patch, wherever it is there; the document's own when
            // it's gone.
            let last = mine.and_then(|mine| mine.patches.get(mine.playing_patch));
            let at = last.and_then(|last| stack.patches.iter().position(|patch| patch.id == last.id));
            stack.playing_patch = at.unwrap_or(stack.playing_patch);
        }
        if held != here && held.validate().is_ok() {
            // Undone on its own, not along with the last thing done here.
            let named = Profile {
                name: held.name.clone(),
                ..here.clone()
            };
            if held != named {
                self.turned("elsewhere", || here);
            }
            signal.set(held);
        }
    }

    // ── Reads ──────────────────────────────────────────────────────────────

    /// A parameter's value as the profile has it now.
    #[must_use]
    pub fn value(&self, block: &str, key: &str, parameter: &Parameter) -> f64 {
        let found = self.profile.peek().blocks().into_iter().find(|b| b.id == block);
        found
            .map(|b| self.shown(&b))
            .and_then(|b| b.params.get(key).copied())
            .unwrap_or(parameter.default)
    }

    /// Ten times a second: the meter, the device's health, a hold that's
    /// reached its time, the toast's end.
    pub fn tick(&self) {
        self.follow_document();
        self.follow_rig();
        let peak = self.live.rig.take_peak();
        let status = self.live.rig.health();
        let now = Instant::now();
        let mut signal = self.health;
        let mut health = signal.peek().clone();
        if health.xruns.is_some_and(|seen| seen != status.xruns) {
            health.last_xrun = Some(now);
        }
        health.xruns = Some(status.xruns);
        health.dropped = status.input_dropped;
        health.round_trip_ms = f64::from(status.round_trip_frames) / f64::from(self.live.rate.max(1)) * 1000.0;
        let db = if peak > 0.0 { 20.0 * peak.log10() } else { -90.0 };
        health.peak_db = db.max(health.peak_db - 3.0).max(-90.0);
        health.midi = self
            .live
            .footswitch
            .as_ref()
            .is_some_and(|footswitch| footswitch.connected().is_some());
        let keyboards = self.live.rig.keyboards();
        let pulled = pulled_out(health.keyboards.as_ref(), keyboards.as_ref()).filter(|_| self.profile.peek().plays_keys());
        if let Some(name) = pulled {
            self.say(format!("{name} was pulled out"));
        }
        health.keyboards = keyboards;
        if *signal.peek() != health {
            signal.set(health);
        }
        self.take_waiting();
        let mut pressed = self.pressed;
        let due = |press: &Press| !press.held && logic::is_hold(press.at.elapsed());
        let held: Vec<usize> = pressed.peek().iter().filter(|press| due(press)).map(|press| press.switch).collect();
        for switch in held {
            for press in pressed.write().iter_mut().filter(|press| press.switch == switch) {
                press.held = true;
            }
            let hold = self.profile.peek().has_hold(switch);
            self.by_hand(PerformAction::Press { switch, hold });
        }
        if let Some(reading) = self.live.tuner.take() {
            let mut tuner = self.tuner;
            let mut view = tuner.peek().clone();
            if view.shown {
                if reading.active {
                    view.cents = (reading.cents - view.cents).mul_add(0.35, view.cents);
                }
                view.reading = reading;
                if *tuner.peek() != view {
                    tuner.set(view);
                }
            }
        }
        let mut toast = self.toast;
        if toast.peek().as_ref().is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(2)) {
            toast.set(None);
        }
    }
}

/// `value` moved `delta` of its range (a stepped one by one step, either way).
fn stepped(parameter: &Parameter, value: f64, delta: f64) -> f64 {
    let at = parameter.normalize(value).get();
    match parameter.step_count() {
        Some(steps) if steps > 1 => {
            let step = 1.0 / f64::from(steps - 1);
            let position = (at / step).round() + delta.signum();
            parameter.plain(Normalized::new(position * step))
        }
        _ => parameter.plain(Normalized::new(at + delta)),
    }
}

/// A rig with no engine under it: `profile` as its switches show it,
/// pressed as on stage (a stack played lights, its patch steps), but no
/// sound and nothing saved. What the switches stand on when this computer's
/// rig isn't running, so they're always there.
struct Unplugged {
    patches: Vec<String>,
    playing: Mutex<String>,
}

impl LiveRig for Unplugged {
    fn patches(&self) -> Vec<String> {
        self.patches.clone()
    }
    fn play(&self, id: &str) -> bool {
        let known = self.patches.iter().any(|patch| patch == id);
        if known {
            *self.playing.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = id.to_owned();
        }
        known
    }
    fn playing(&self) -> String {
        self.playing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn set(&self, _: &str, _: &str, _: &str, _: f64) -> bool {
        true
    }
    fn bypass(&self, _: &str, _: &str, _: bool) -> bool {
        true
    }
    fn bypassed(&self, _: &str, _: &str) -> Option<bool> {
        None
    }
    fn set_notes(&self, _: &str, _: &str, _: &signal::Notes) -> Result<(), signal_performance::RigError> {
        Ok(())
    }
    fn take_peak(&self) -> f32 {
        0.0
    }
    fn mute_input(&self, _: bool) {}
    fn heard(&self) -> Vec<f32> {
        Vec::new()
    }
    fn replace_patch(&self, _: &str, _: &signal::Chain) -> Result<(), signal_performance::RigError> {
        Ok(())
    }
    fn parameters_of(&self, _: &signal::Block) -> Option<Vec<Parameter>> {
        None
    }
    fn health(&self) -> signal_performance::DeviceHealth {
        signal_performance::DeviceHealth::default()
    }
    fn rate(&self) -> u32 {
        48_000
    }
}

/// No files: an unplugged rig keeps nothing.
#[derive(Default)]
struct NoFiles {
    /// The files its blocks name that weren't found where it plays.
    missing: Vec<String>,
}

impl RigFiles for NoFiles {
    fn has(&self, path: &str) -> bool {
        !self.missing.iter().any(|each| each == path)
    }
    fn save_profile(&self, _: &Profile) {}
    fn profiles(&self) -> Vec<String> {
        Vec::new()
    }
    fn captures(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    fn captures_beside(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn presets(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn load_preset(&self, _: &str, name: &str) -> Result<signal_performance::presets::BlockPreset, signal_performance::PresetError> {
        Err(signal_performance::PresetError::Files {
            why: format!("{name}: the rig isn't running, so no presets are read"),
        })
    }
    fn save_preset(&self, _: &str, _: &str, _: &signal_performance::presets::BlockPreset) -> Result<(), signal_performance::PresetError> {
        Ok(())
    }
    fn rename_preset(&self, _: &str, _: &str, _: &str) -> Result<(), signal_performance::PresetError> {
        Ok(())
    }
    fn delete_preset(&self, _: &str, _: &str) -> Result<(), signal_performance::PresetError> {
        Ok(())
    }
}

/// The profile held here alone.
struct Held {
    profile: std::cell::RefCell<Profile>,
    /// Who keeps it for good, when the rig is another machine's.
    rig: Arc<dyn LiveRig>,
}

impl ProfileDocument for Held {
    fn profile(&self) -> Option<Profile> {
        Some(self.profile.borrow().clone())
    }
    fn edit(&self, profile: &Profile) -> Result<(), signal_performance::RigError> {
        let was = self.profile.replace(profile.clone());
        // Patches and stacks made, switches: more than any chain.
        let made = |profile: &Profile| {
            let stacks: Vec<_> = profile
                .stacks
                .iter()
                .map(|stack| {
                    let patches: Vec<_> = stack
                        .patches
                        .iter()
                        .map(|patch| signal_performance::Patch {
                            chain: signal::Chain::passthrough(),
                            ..patch.clone()
                        })
                        .collect();
                    (stack.id.clone(), stack.name.clone(), stack.colour.clone(), patches)
                })
                .collect();
            (stacks, profile.switches.clone(), profile.layout.clone())
        };
        if made(&was) != made(profile) && self.rig.keep_profile(&was, profile) {
            return Ok(());
        }
        let chains = |profile: &Profile| profile.rig_patches().patches;
        let before = chains(&was);
        for (id, now) in chains(profile) {
            if let Some((_, was)) = before.iter().find(|(each, was)| *each == id && *was != now) {
                self.rig.keep(&id, was, &now);
            }
        }
        Ok(())
    }
    fn save(&self) -> Result<bool, signal_performance::RigError> {
        Ok(self.rig.save_kept())
    }
}

impl Live {
    /// `profile` with no engine under it ([`Unplugged`]): the switches as
    /// they'd play, silent.
    #[must_use]
    pub fn unplugged(profile: Profile) -> Live {
        let patches: Vec<String> = profile
            .stacks
            .iter()
            .flat_map(|stack| &stack.patches)
            .map(|patch| patch.id.0.clone())
            .collect();
        let playing = Mutex::new(patches.first().cloned().unwrap_or_default());
        let rig: Arc<dyn LiveRig> = Arc::new(Unplugged { patches, playing });
        Live::new(
            rig.clone(),
            Rc::new(Held {
                profile: std::cell::RefCell::new(profile.clone()),
                rig,
            }),
            Arc::new(NoFiles::default()),
            None,
            "Not running".to_owned(),
            0,
            profile.clone(),
            profile,
        )
    }
    /// `profile` with no engine under it, its edits in `document` and its
    /// presets and captures in `files`: a rig not loaded yet, its patches
    /// built from the library all the same.
    #[must_use]
    pub fn unplugged_with(profile: Profile, document: Rc<dyn ProfileDocument>, files: Arc<dyn RigFiles>) -> Live {
        Live {
            document,
            files,
            ..Live::unplugged(profile)
        }
    }
    /// `profile` playing on `rig` (a browser's worklet, through a link),
    /// kept in memory: no session holds it, no files are saved.
    #[must_use]
    pub fn held(rig: Arc<dyn LiveRig>, device: String, profile: Profile) -> Live {
        Live::new(
            rig.clone(),
            Rc::new(Held {
                profile: std::cell::RefCell::new(profile.clone()),
                rig,
            }),
            Arc::new(NoFiles::default()),
            None,
            device,
            128,
            profile.clone(),
            profile,
        )
    }
    /// The same rig, `missing` the files its blocks name that weren't found
    /// where it plays (a browser's fetches): their blocks say so.
    #[must_use]
    pub fn without(self, missing: Vec<String>) -> Live {
        Live {
            files: Arc::new(NoFiles { missing }),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    use dioxus::prelude::*;
    use signal_performance::{PerformAction, Profile, ProfileDocument as _};
    use signal_performance_fake::{FakeDocument, FakeFiles, FakeFootswitch, FakeRig};

    use parameters::Parameter;

    use super::{Live, Rig, SongOverridesNow};

    fn profile() -> Profile {
        signal_performance::worship_bass("/made/up/captures")
    }

    /// The screen's rig on fakes, `gesture` run on it inside a screen; the
    /// document and the rig after.
    fn after(gesture: fn(&Rig, &FakeDocument)) -> (Rc<FakeDocument>, Arc<FakeRig>, Profile) {
        after_on(profile, gesture)
    }

    /// [`after`] on the profile `profile` makes.
    fn after_on(profile: fn() -> Profile, gesture: fn(&Rig, &FakeDocument)) -> (Rc<FakeDocument>, Arc<FakeRig>, Profile) {
        after_with(profile, FakeFootswitch::default(), gesture)
    }

    /// [`after_on`] with what `footswitch` was already pressed.
    fn after_with(
        profile: fn() -> Profile,
        footswitch: FakeFootswitch,
        gesture: fn(&Rig, &FakeDocument),
    ) -> (Rc<FakeDocument>, Arc<FakeRig>, Profile) {
        let document = Rc::new(FakeDocument::holding(profile()));
        let rig = Arc::new(FakeRig::new(&profile().rig_patches()));
        let live = Rc::new(Live::new(
            rig.clone(),
            document.clone(),
            Arc::new(FakeFiles::default()),
            Some(Arc::new(footswitch)),
            "made up".into(),
            128,
            profile(),
            profile(),
        ));
        let shown = Rc::new(RefCell::new(None));
        #[derive(Clone)]
        struct Props(Rc<Live>, Rc<FakeDocument>, fn(&Rig, &FakeDocument), Rc<RefCell<Option<Profile>>>);
        impl PartialEq for Props {
            fn eq(&self, _: &Self) -> bool {
                true
            }
        }
        #[allow(non_snake_case)]
        fn Screen(props: Props) -> Element {
            let Props(live, document, gesture, shown) = props;
            use_hook(|| {
                let rig = Rig::new(live);
                gesture(&rig, &document);
                *shown.borrow_mut() = Some(rig.profile.peek().clone());
            });
            rsx! {}
        }
        let mut dom = VirtualDom::new_with_props(Screen, Props(live, document.clone(), gesture, shown.clone()));
        dom.rebuild_in_place();
        let shown = shown.borrow().clone().expect("the gesture ran");
        (document, rig, shown)
    }

    #[test]
    fn a_bypass_on_the_screen_is_an_edit_of_the_sessions_profile() {
        let (document, _, shown) = after(|rig, _| rig.set_bypass("comp", Some(true)));
        let edits = document.edits();
        assert_eq!(edits.len(), 1, "one edit");
        assert!(
            edits[0].blocks().iter().any(|b| b.id == "comp" && b.bypass),
            "the session's profile has it"
        );
        assert_eq!(document.profile(), Some(shown));
    }

    fn guitar() -> Profile {
        signal_performance::worship_guitar("/made/up/captures")
    }

    #[test]
    fn a_file_chosen_after_its_rig_is_closed_changes_and_says_nothing() {
        thread_local! { static KEPT: RefCell<Option<Rig>> = const { RefCell::new(None) }; }
        let (document, ..) = after(|rig, _| KEPT.set(Some(rig.clone())));
        let rig = KEPT.take().expect("the screen's rig");
        rig.say("Not changed: that isn't an amp capture (.nam)");
        rig.stand_in("/made/up/captures/amp.nam", std::path::Path::new("/my/amp.nam"));
        assert!(document.edits().is_empty());
    }

    /// The very file that was missing, chosen: its patches play it, and
    /// there's nothing to save or undo.
    #[test]
    fn a_file_back_in_its_own_place_is_played_without_an_edit() {
        let (document, rig, shown) = after_on(guitar, |rig, _| {
            let was = rig.profile.peek().clone();
            for (id, _) in crate::follow::chains(&was) {
                let quiet = signal::Chain::serial("", Vec::new());
                rig.live.rig.replace_patch(&id, &quiet).expect("a patch of the rig");
            }
            let amp = crate::rig::blocks(&was)
                .iter()
                .flat_map(crate::rig::files_of)
                .next()
                .expect("an amp's file");
            rig.stand_in(&amp, std::path::Path::new(&amp));
        });
        assert!(document.edits().is_empty());
        let playing = shown.playing_id();
        let (_, chain) = crate::follow::chains(&shown)
            .find(|(id, _)| *id == playing)
            .expect("the playing patch");
        let told = rig.told().patches.into_iter().find(|(id, _)| *id == playing).expect("on the rig").1;
        assert_eq!(&told, chain);
    }

    #[test]
    fn a_new_profile_is_valid_whatever_it_starts_from_and_named_as_asked() {
        use super::{NewProfile, new_profile};
        let (loaded, factory) = (guitar(), signal_performance::worship_bass("/c"));
        for from in [NewProfile::Factory, NewProfile::Empty, NewProfile::Copy] {
            let made = new_profile(from, " Sunday ", &loaded, &factory);
            assert_eq!(made.name, "Sunday");
            made.validate().unwrap_or_else(|why| panic!("{from:?}: {why}"));
        }
        let empty = new_profile(NewProfile::Empty, "E", &loaded, &factory);
        assert_eq!((empty.stacks.len(), empty.stacks[0].patches.len()), (1, 1));
        assert!(crate::rig::blocks(&empty).is_empty(), "nothing in it");
        assert_eq!(new_profile(NewProfile::Copy, "C", &loaded, &factory).stacks, loaded.stacks);
    }

    #[test]
    fn a_second_switch_pressed_leaves_the_first_down() {
        after_on(guitar, |rig, _| {
            let down = || rig.pressed.peek().iter().map(|press| press.switch).collect::<Vec<_>>();
            rig.switch_down(0);
            rig.switch_down(1);
            assert_eq!(down(), [0, 1]);
            rig.switch_up(0);
            assert_eq!(down(), [1]);
        });
    }

    #[test]
    fn a_saved_preset_says_every_setting_the_defaults_too() {
        after_on(guitar, |rig, _| {
            let block = crate::rig::blocks(&rig.profile.peek())
                .into_iter()
                .find(|b| b.id == "delay")
                .expect("a delay");
            let settings = rig.live.rig.parameters_of(&block).expect("its settings");
            let preset = rig.as_preset("delay").expect("a preset");
            assert!(!settings.is_empty());
            for each in settings {
                assert!(preset.params.contains_key(&signal::parameter_key(&each.id)), "{:?}", each.id);
            }
        });
    }

    #[test]
    fn a_modules_preset_is_the_patchs_blocks_its_slots_hold() {
        use super::module_of;
        let profile = guitar();
        let time = signal_performance::layout::guitar()
            .into_iter()
            .find(|m| m.name == "Time")
            .expect("a Time module");
        let ids: Vec<String> = module_of(&profile, &time).blocks.into_iter().map(|b| b.id).collect();
        assert!(
            !ids.is_empty() && ids.iter().all(|id| time.slots.iter().any(|slot| slot.blocks.contains(id))),
            "{ids:?}"
        );
    }

    #[test]
    fn undo_walks_back_profile_edits_and_preset_files_in_the_order_they_were_done() {
        after_on(guitar, |rig, _| {
            let time = signal_performance::layout::guitar()
                .into_iter()
                .find(|m| m.name == "Time")
                .expect("Time");
            let stack = rig.profile.peek().stacks[0].id.clone();
            rig.edit_profile(signal_performance::ProfileEdit::RenameStack {
                stack,
                name: "Glass".into(),
            })
            .expect("renamed");
            rig.save_module_preset(&time, "Dotted");
            rig.delete_module_preset("Time", "Dotted");
            assert!(rig.live.files.module_presets("Time").is_empty());
            assert!(rig.undo(), "the delete undone");
            assert_eq!(rig.live.files.module_presets("Time"), ["Dotted"], "back");
            assert!(rig.undo(), "the save undone");
            assert!(rig.live.files.module_presets("Time").is_empty(), "a new one: gone");
            assert_eq!(rig.profile.peek().stacks[0].name, "Glass", "the edit before it stands");
            assert!(rig.undo(), "the edit undone");
            assert_ne!(rig.profile.peek().stacks[0].name, "Glass");
            assert!(rig.redo() && rig.redo(), "the edit and the save again");
            assert_eq!(rig.live.files.module_presets("Time"), ["Dotted"]);
            assert_eq!(rig.profile.peek().stacks[0].name, "Glass");
        });
    }

    #[test]
    fn an_edit_undone_leaves_the_name_given_since_and_a_rename_is_undone_itself() {
        after_on(guitar, |rig, _| {
            let named = |name: &str| {
                let mut next = rig.profile.peek().clone();
                next.name = name.to_owned();
                next
            };
            let was = rig.profile.peek().name.clone();
            let stack = rig.profile.peek().stacks[0].id.clone();
            let glass = signal_performance::ProfileEdit::RenameStack {
                stack,
                name: "Glass".into(),
            };
            rig.edit_profile(glass).expect("renamed");
            // Renamed in its tab, which is no step of the page's.
            rig.put_profile(named("Sunday"));
            assert!(rig.undo());
            assert_eq!(rig.profile.peek().name, "Sunday");
            assert_ne!(rig.profile.peek().stacks[0].name, "Glass", "undone");
            assert!(rig.redo());
            assert_eq!(rig.profile.peek().name, "Sunday");
            assert_eq!(rig.profile.peek().stacks[0].name, "Glass");
            rig.put_profile(named(&was));
            rig.change(named("Evening"));
            assert!(rig.undo());
            assert_eq!(rig.profile.peek().name, was, "the rename itself");
        });
    }

    #[test]
    fn a_profile_edit_is_kept_undone_and_redone_and_a_refused_one_changes_nothing() {
        let (document, _, shown) = after_on(guitar, |rig, _| {
            let stack = rig.profile.peek().stacks[0].id.clone();
            rig.edit_profile(signal_performance::ProfileEdit::RenameStack {
                stack: stack.clone(),
                name: "Glass".into(),
            })
            .expect("renamed");
            assert_eq!(rig.profile.peek().stacks[0].name, "Glass");
            assert!(rig.undo(), "undone");
            assert_ne!(rig.profile.peek().stacks[0].name, "Glass");
            assert!(rig.redo(), "redone");
            assert!(!rig.redo(), "nothing more to redo");
            let refused = rig.edit_profile(signal_performance::ProfileEdit::RenameStack { stack, name: " ".into() });
            assert_eq!(refused, Err(signal_performance::EditError::NoName));
        });
        assert_eq!(shown.stacks[0].name, "Glass", "the redo stands");
        assert_eq!(document.profile(), Some(shown), "each step kept");
        assert_eq!(document.edits().len(), 3, "the edit, its undo and its redo");
    }

    #[test]
    fn undo_puts_the_sound_back_on_the_rig_too() {
        let (document, rig, shown) = after_on(guitar, |rig, _| {
            let id = rig.profile.peek().playing_id();
            let was = rig.live.rig.bypassed(&id, "delay").expect("a delay");
            for turn in 1..=5 {
                rig.set_parameter("delay", "mix", f64::from(turn) / 10.0);
            }
            rig.set_bypass("delay", Some(!was));
            assert!(rig.undo(), "the bypass undone");
            assert_eq!(rig.live.rig.bypassed(&id, "delay"), Some(was), "on the rig too");
            assert!(rig.undo(), "the whole turn undone, as one");
            assert_eq!(rig.can_undo_redo(), (false, true));
        });
        let (on_rig, saved) = delay(&rig, &shown);
        assert_eq!(on_rig["mix"], saved["mix"], "heard as it's kept");
        assert_eq!(shown.stacks, guitar().stacks, "as it was");
        assert_eq!(document.profile(), Some(shown));
    }

    #[test]
    fn a_tempo_tapped_reaches_the_synced_delays_and_stays_on_them() {
        let (_, rig, shown) = after_on(guitar, |rig, _| {
            rig.play_at(100.0);
            let id = rig
                .add_block(signal_performance::blocks::starting("delay", "delay2", "DLY 2").expect("a delay"))
                .expect("added");
            let added = rig
                .profile
                .peek()
                .blocks()
                .into_iter()
                .find(|block| block.id == id)
                .expect("the delay");
            assert_eq!(added.params["time_l"], 300.0, "an eighth at 100");
            rig.panic();
        });
        let id = shown.playing_id();
        let times = signal_cues::synced_times(&shown.playing_patch().chain, 100.0);
        assert!(!times.is_empty());
        for each in times {
            assert_eq!(
                rig.told().values[&(id.clone(), each.block.clone())][each.parameter],
                each.ms,
                "{}",
                each.block
            );
        }
    }

    /// A song that takes a delay off the tempo keeps the delay's own time
    /// when a tempo is tapped.
    #[test]
    fn a_delay_the_song_takes_off_the_tempo_isnt_tapped() {
        let time = |gesture: fn(&Rig, &FakeDocument)| {
            let synced = || {
                let mut profile = guitar();
                let delay = profile.block_mut("delay").expect("a delay");
                delay
                    .params
                    .extend([("time_sync".into(), 1.0), ("div_l".into(), 10.0), ("div_r".into(), 10.0)]);
                profile
            };
            let (_, rig, shown) = after_on(synced, gesture);
            let told = rig.told();
            let values = told.values.get(&(shown.playing_id(), "delay".to_owned()));
            values.and_then(|values| values.get("time_l").copied())
        };
        assert!(time(|rig, _| rig.play_at(100.0)).is_some(), "it's a synced one");
        let own = time(|rig, _| {
            let off = signal_cues::OverrideEdit::Set {
                scope: signal_cues::Scope::Song,
                block: "delay".into(),
                param: "time_sync".into(),
                value: 0.0,
            };
            song_on(rig, &[off]);
            rig.play_at(100.0);
        });
        assert_eq!(own, None, "left as it is");
    }

    #[test]
    fn a_panic_builds_again_what_plays_and_what_played_before_it() {
        let (_, rig, _) = after_on(guitar, |rig, _| {
            rig.panic();
            let stack = rig.profile.peek().stacks[1].id.clone();
            rig.play_stack(&stack);
            rig.play_stack(&stack.clone());
            rig.panic();
        });
        let panics = rig.told().panics;
        assert_eq!(panics[0], [guitar().playing_id()], "the one playing");
        assert_eq!(panics[1].len(), 2, "and the one before it: {panics:?}");
        assert!(panics[1].contains(&rig.told().playing));
    }

    #[test]
    fn an_empty_slot_tapped_is_filled_heard_and_undone() {
        after_on(guitar, |rig, _| {
            let id = rig.profile.peek().playing_id();
            let fill = |name: &str| {
                let layout = signal_performance::layout::guitar();
                let found = layout
                    .iter()
                    .find_map(|module| Some((module, module.slots.iter().find(|slot| slot.name == name)?)));
                let (module, slot) = found.expect("a slot");
                rig.fill_slot(&module.name, slot);
            };
            fill("DLY 2");
            assert_eq!(rig.selected.peek().as_deref(), Some("delay2"), "picked, its controls at hand");
            assert_eq!(rig.live.rig.bypassed(&id, "delay2"), Some(false), "on the rig");
            assert!(rig.undo());
            assert_eq!(rig.live.rig.bypassed(&id, "delay2"), None, "and off it");

            // Each sounds where it's drawn.
            for (slot, after, before) in [
                ("Volume Pedal", None, "amp"),
                ("Drive 2", Some("Drive 1"), "amp"),
                ("Drive 3", Some("Drive 1"), "amp"),
            ] {
                fill(slot);
                let put = rig.selected.peek().clone().expect("picked");
                let blocks = rig.profile.peek().blocks();
                let ids: Vec<&str> = blocks.iter().map(|block| block.id.as_str()).collect();
                let at = |id: &str| ids.iter().position(|each| *each == id);
                assert!(at(&put) < at(before), "{slot} ahead of {before}: {ids:?}");
                if after.is_some() {
                    let first = at("drive").or(at("drive-1")).expect("the drive there is");
                    assert!(at(&put) > Some(first), "{slot} after it: {ids:?}");
                }
                assert!(rig.undo());
            }

            fill("Amp R");
            assert!(rig.filling.peek().is_some() && !rig.can_undo_redo().0, "waits for its capture");
            assert_eq!(rig.fill_with_capture("amp", "/c/AC30/clean.nam").as_deref(), Some("amp-r"));
            assert!(rig.filling.peek().is_none());
            let block = rig
                .profile
                .peek()
                .blocks()
                .into_iter()
                .find(|block| block.id == "amp-r")
                .expect("the amp");
            assert_eq!((block.name.as_str(), block.state.as_deref()), ("AC30", Some("/c/AC30/clean.nam")));
        });
    }

    #[test]
    fn a_block_is_replaced_in_place_by_what_the_browser_picks() {
        after_on(guitar, |rig, _| {
            let was = rig.profile.peek().blocks();
            let at = was.iter().position(|block| block.id == "delay").expect("a delay");
            let here = |rig: &Rig| rig.profile.peek().blocks()[at].clone();
            let new = |kind: &str| signal_performance::blocks::starting(kind, "new", "New").expect("one to start with");
            rig.replace("delay");
            rig.place_block(new("chorus"));
            assert_eq!(
                (here(rig).id.as_str(), &here(rig).kind),
                ("delay", &signal::BlockKind::Signal("modulation".into()))
            );
            assert!(rig.replacing.peek().is_some(), "another can be tried");
            rig.place_block(new("reverb"));
            assert_eq!(rig.profile.peek().blocks().len(), was.len(), "in its place");
            assert!(rig.undo() && rig.undo());
            assert_eq!(here(rig), was[at], "taken back");
            rig.replace("delay");
            rig.select(Some("amp".into()));
            assert!(rig.replacing.peek().is_none(), "another block picked: let go");
        });
    }

    #[test]
    fn a_variation_recalled_is_heard_and_undone() {
        after_on(guitar, |rig, _| {
            let (block, name) = (String::from("delay"), String::from("Long"));
            let kept = |rig: &Rig| rig.profile.peek().playing_patch().variations.len();
            rig.edit_variations(signal_performance::blocks::VariationEdit::Keep {
                block: block.clone(),
                name: name.clone(),
            });
            assert_eq!(kept(rig), 1);
            let delay = |rig: &Rig| rig.profile.peek().blocks().into_iter().find(|block| block.id == "delay");
            let was = delay(rig);
            rig.replace("delay");
            rig.place_block(signal_performance::blocks::starting("chorus", "new", "New").expect("a chorus"));
            rig.edit_variations(signal_performance::blocks::VariationEdit::Recall {
                block: block.clone(),
                name: name.clone(),
            });
            assert_eq!(delay(rig), was);
            rig.edit_variations(signal_performance::blocks::VariationEdit::Forget { block, name });
            assert_eq!(kept(rig), 0);
            assert!(rig.undo());
            assert_eq!(kept(rig), 1);
        });
    }

    #[test]
    fn what_the_browser_tries_is_compared_then_kept_or_put_back() {
        after_on(guitar, |rig, _| {
            let id = rig.profile.peek().playing_id();
            let on = |rig: &Rig| rig.live.rig.bypassed(&id, "delay").expect("a delay");
            let was = on(rig);
            rig.try_out("Off", |rig| rig.set_bypass("delay", Some(!was)));
            assert_eq!(on(rig), !was, "heard at once");
            rig.compare(true);
            assert_eq!(on(rig), was, "as it was");
            rig.compare(false);
            assert_eq!(on(rig), !was);
            rig.end_try(false);
            assert_eq!((on(rig), rig.trying.peek().is_none()), (was, true), "put back");
            assert!(rig.undo());
            assert_eq!(on(rig), !was, "which can be undone");

            rig.compare(true);
            rig.try_out("Off", |_| {});
            assert!(rig.trying.peek().is_none(), "nothing changed, nothing tried");
        });
    }

    /// While Before is heard, another patch is edited: that's kept.
    #[test]
    fn an_edit_made_while_before_is_heard_is_kept() {
        after_on(guitar, |rig, _| {
            let was = rig.profile.peek().clone();
            let other = was
                .stacks
                .iter()
                .find(|stack| stack.id != was.playing.stack)
                .expect("another")
                .clone();
            rig.try_out("Off", |rig| rig.set_bypass("delay", Some(true)));
            rig.compare(true);
            rig.play_patch(&other.id, &other.patches[0].id);
            rig.set_bypass("limit", Some(true));
            let limit = |rig: &Rig| {
                let blocks = rig.profile.peek().blocks();
                blocks.into_iter().find(|block| block.id == "limit").expect("a limiter").bypass
            };
            assert!(limit(rig));
            rig.end_try(true);
            assert!(limit(rig), "still off");
            rig.play_patch(&was.playing.stack, &was.playing.patch);
            let blocks = rig.profile.peek().blocks();
            assert!(
                blocks.iter().any(|block| block.id == "delay" && block.bypass),
                "and the try is kept"
            );
        });
    }

    /// What was applied to a patch's block says nothing of another's.
    #[test]
    fn a_preset_applied_is_the_patchs_alone() {
        after_on(guitar, |rig, _| {
            rig.save_block_preset("delay", "delay", "Slap");
            rig.apply_block_preset("delay", "delay", "Slap");
            assert!(rig.applied_here().contains_key("delay"));
            let was = rig.profile.peek().clone();
            let other = was.stacks.iter().find(|stack| stack.id != was.playing.stack).expect("another");
            rig.play_patch(&other.id, &other.patches[0].id);
            assert!(rig.applied_here().is_empty());
        });
    }

    /// Switch 1 with no hold of its own, held: pressed all the same.
    #[test]
    fn a_slow_press_on_a_switch_with_no_hold_is_a_press() {
        fn no_holds() -> Profile {
            let mut profile = guitar();
            profile.switches.hold = std::array::from_fn(|_| signal_performance::Switch::Empty);
            let other = profile
                .stacks
                .iter()
                .find(|stack| stack.id != profile.playing.stack)
                .expect("another");
            profile.switches.main[1] = signal_performance::Switch::Stack(other.id.clone());
            profile
        }
        after_on(no_holds, |rig, _| {
            let was = rig.profile.peek().playing.clone();
            rig.switch_down(1);
            let mut pressed = rig.pressed;
            let long_ago = web_time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .expect("a time before");
            pressed.write()[0].at = long_ago;
            rig.switch_up(1);
            assert_ne!(rig.profile.peek().playing.stack, was.stack);
        });
    }

    #[test]
    fn a_capture_swapped_is_heard_and_undone() {
        after_on(guitar, |rig, _| {
            rig.set_capture("delay", std::path::Path::new("/made/up/other.nam"))
                .expect("swapped");
            assert!(rig.can_undo_redo().0);
            assert!(rig.undo());
            assert_eq!(rig.profile.peek().stacks, guitar().stacks);
            assert!(rig.set_capture("no-such", std::path::Path::new("/x")).is_err());
            assert!(!rig.can_undo_redo().0, "nothing done, nothing to undo");
        });
    }

    /// The delay's values as the rig has them, and as the profile does.
    fn delay(rig: &FakeRig, shown: &Profile) -> (std::collections::BTreeMap<String, f64>, std::collections::BTreeMap<String, f64>) {
        let told = rig.told();
        let on_rig = told
            .values
            .get(&(shown.playing_id(), "delay".to_owned()))
            .cloned()
            .unwrap_or_default();
        let saved = shown
            .blocks()
            .into_iter()
            .find(|b| b.id == "delay")
            .map(|b| b.params.into_iter().collect())
            .unwrap_or_default();
        (on_rig, saved)
    }

    #[test]
    fn turning_delay_on_the_bar_moves_the_delay_on_the_rig_and_in_the_profile() {
        let (document, rig, shown) = after_on(guitar, |rig, _| rig.set_macro("Delay", 1.0));
        let (on_rig, saved) = delay(&rig, &shown);
        let before = guitar().blocks().into_iter().find(|b| b.id == "delay").unwrap().params;
        assert!(
            on_rig["mix"] > before["mix"] && on_rig["feedback"] > before["feedback"],
            "the rig hears more delay: {on_rig:?} from {before:?}"
        );
        assert_eq!(on_rig["mix"], saved["mix"], "the profile keeps what the rig plays");
        assert_eq!(document.edits().len(), 1, "saved");
    }

    #[test]
    fn an_agents_macro_turn_is_the_bars() {
        let (_, rig, shown) = after_on(guitar, |rig, _| {
            rig.perform(PerformAction::SetMacro {
                name: "Delay".into(),
                value: 0.0,
            });
        });
        let (on_rig, saved) = delay(&rig, &shown);
        assert_eq!(on_rig["mix"], 0.0, "no delay at all: {on_rig:?}");
        assert_eq!(saved["mix"], 0.0);
    }

    #[test]
    fn a_bypass_and_a_parameter_edited_on_screen_reach_the_rig_playing() {
        // The owner bypassed every block and heard no change: the screen
        // only saved the document. Every block of the playing patch,
        // bypassed on screen, is bypassed on the rig.
        let (_, rig, shown) = after_on(guitar, |rig, _| {
            let ids: Vec<String> = crate::rig::blocks(&rig.profile.peek()).into_iter().map(|block| block.id).collect();
            for id in ids {
                rig.set_bypass(&id, Some(true));
            }
            rig.set_parameter("delay", "mix", 0.25);
        });
        let id = shown.playing_id();
        for block in crate::rig::blocks(&shown) {
            assert!(block.bypass, "{} saved bypassed", block.id);
            assert_eq!(
                signal_performance::LiveRig::bypassed(&*rig, &id, &block.id),
                Some(true),
                "{} bypassed on the rig",
                block.id
            );
        }
        let (on_rig, saved) = delay(&rig, &shown);
        assert_eq!((on_rig["mix"], saved["mix"]), (0.25, 0.25), "the parameter on the rig and saved");
    }

    #[test]
    fn a_patch_switched_plays_and_isnt_an_edit() {
        let (document, rig, shown) = after(|rig, _| {
            rig.perform(PerformAction::Press { switch: 1, hold: false });
        });
        assert!(document.edits().is_empty(), "playing, not editing");
        assert_eq!(
            signal_performance::LiveRig::playing(&*rig),
            shown.playing_id(),
            "the rig plays what the screen shows"
        );
        assert_ne!(shown.playing, profile().playing);
    }

    /// A change that came first (the pedal's here; a section's programmed
    /// one takes the same way) waits for the next tick. A stack picked on
    /// the screen before that tick is the last thing asked for: it plays,
    /// and the tick doesn't put the earlier one back.
    #[test]
    fn a_stack_picked_while_an_earlier_change_waits_is_what_plays() {
        let pressed = FakeFootswitch::default();
        pressed.press(1, false);
        let (_, rig, shown) = after_with(profile, pressed, |rig, _| {
            let picked = rig.profile.peek().stacks[2].id.clone();
            rig.play_stack(&picked);
            rig.tick();
        });
        assert_eq!(shown.playing.stack, profile().stacks[2].id, "the stack picked");
        assert_eq!(signal_performance::LiveRig::playing(&*rig), shown.playing_id(), "on the rig too");
    }

    #[test]
    fn another_windows_edit_shows_here_and_what_plays_here_stays() {
        let (_, _, shown) = after(|rig, document| {
            rig.perform(PerformAction::Press { switch: 1, hold: false });
            let mut elsewhere = profile();
            elsewhere.stacks[0].name = "Renamed Elsewhere".into();
            document.changed_elsewhere(elsewhere);
            rig.tick();
        });
        assert_eq!(shown.stacks[0].name, "Renamed Elsewhere", "their edit shows");
        assert_ne!(shown.playing, profile().playing, "the patch playing here stays");
    }

    /// A patch deleted in another window, before the one its stack was last
    /// on here: the stack opens on that same patch.
    #[test]
    fn a_stack_opens_on_its_last_patch_wherever_another_window_put_it() {
        let last = |profile: &Profile, stack: usize| profile.stacks[stack].patches[profile.stacks[stack].playing_patch].id.clone();
        let (_, _, shown) = after_on(guitar, |rig, document| {
            let was = rig.profile.peek().clone();
            let (played, other) = (was.stacks[0].clone(), was.stacks[1].id.clone());
            rig.play_patch(&played.id, &played.patches[2].id);
            rig.play_stack(&other);
            let mut elsewhere = rig.profile.peek().clone();
            elsewhere.stacks[0].patches.remove(0);
            elsewhere.stacks[0].playing_patch = 0;
            document.changed_elsewhere(elsewhere);
            rig.tick();
        });
        assert_eq!(last(&shown, 0), guitar().stacks[0].patches[2].id);
    }

    /// Undo after an edit made elsewhere takes that back, not the turn made
    /// here before it with it.
    #[test]
    fn undo_takes_an_edit_from_elsewhere_and_one_from_here_apart() {
        let (_, _, shown) = after_on(guitar, |rig, document| {
            rig.set_parameter("delay", "mix", 0.11);
            let mut elsewhere = rig.profile.peek().clone();
            elsewhere.stacks[0].name = "Renamed Elsewhere".into();
            document.changed_elsewhere(elsewhere);
            rig.tick();
            rig.undo();
        });
        assert_eq!(shown.stacks[0].name, guitar().stacks[0].name);
        let mix = shown.blocks().into_iter().find(|b| b.id == "delay").map(|b| b.params["mix"]);
        assert_eq!(mix, Some(0.11), "the turn made here stays");
    }

    /// Undoing a turn made on another patch leaves the one being played.
    #[test]
    fn undo_doesnt_switch_the_patch() {
        let (_, rig, shown) = after_on(guitar, |rig, _| {
            rig.set_parameter("delay", "mix", 0.11);
            let other = other_patch(&rig.profile.peek());
            rig.play_patch(&other.stack, &other.patch);
            rig.undo();
        });
        let other = other_patch(&guitar());
        assert_eq!(shown.playing, other, "on the screen");
        assert_eq!(
            signal_performance::LiveRig::playing(&*rig),
            signal_performance::patch_id(&other.stack.0, &other.patch.0),
            "and heard"
        );
        let mut first = shown;
        first.playing = guitar().playing;
        let mix = |profile: &Profile| {
            profile
                .blocks()
                .into_iter()
                .find(|b| b.id == "delay")
                .map(|b| b.params.get("mix").copied())
        };
        assert_eq!(mix(&first), mix(&guitar()), "the turn is taken back");
    }

    /// A phone at the same rig switched it: the patch it plays is shown.
    #[test]
    fn a_patch_played_from_elsewhere_is_the_one_shown() {
        let (_, _, shown) = after_on(guitar, |rig, _| {
            let other = other_patch(&rig.profile.peek());
            rig.live.rig.play(&signal_performance::patch_id(&other.stack.0, &other.patch.0));
            rig.tick();
        });
        assert_eq!(shown.playing, other_patch(&guitar()));
    }

    /// A patch that isn't the one `profile` plays.
    fn other_patch(profile: &Profile) -> signal_performance::Playing {
        let mut all = profile.stacks.iter().flat_map(|stack| {
            stack.patches.iter().map(|patch| signal_performance::Playing {
                stack: stack.id.clone(),
                patch: patch.id.clone(),
            })
        });
        all.find(|playing| *playing != profile.playing).expect("two patches")
    }

    /// A preset kept of a block the song has its own value of is what's
    /// heard; a nudge that goes to the profile starts at the profile's value.
    #[test]
    fn a_songs_own_value_is_in_a_preset_and_never_nudged_into_the_profile() {
        let (_, _, shown) = after_on(guitar, |rig, _| {
            rig.set_parameter("delay", "mix", 0.3);
            let mut overrides = signal_cues::SongOverrides::default();
            overrides
                .edit(&signal_cues::OverrideEdit::Set {
                    scope: signal_cues::Scope::Song,
                    block: "delay".into(),
                    param: "mix".into(),
                    value: 0.8,
                })
                .expect("the song's");
            let mut song = rig.song;
            song.set(Some(SongOverridesNow {
                title: "Washed".into(),
                overrides,
                on_edit: Callback::new(|_| Ok(())),
            }));
            assert_eq!(rig.as_preset("delay").expect("a delay").params["mix"], 0.8);
            let mix = Parameter::new("mix", "Mix", parameters::Unit::Percent, 0.0, 1.0, 0.5);
            rig.nudge("delay", &mix, 0.05);
        });
        let mix = shown.blocks().into_iter().find(|b| b.id == "delay").map(|b| b.params["mix"]);
        assert!(mix.is_some_and(|mix| (mix - 0.35).abs() < 1e-6), "{mix:?}");
    }

    /// The song on overriding `edits`, each edit of it kept in `song`.
    fn song_on(rig: &Rig, edits: &[signal_cues::OverrideEdit]) {
        let mut overrides = signal_cues::SongOverrides::default();
        for edit in edits {
            overrides.edit(edit).expect("an edit");
        }
        let (mut song, mut scope) = (rig.song, rig.scope);
        scope.set(super::EditScope::Song);
        song.set(Some(SongOverridesNow {
            title: "Washed".into(),
            overrides,
            on_edit: Callback::new(move |edit| {
                let mut next = song.peek().clone().expect("a song");
                next.overrides.edit(&edit)?;
                song.set(Some(next));
                Ok(())
            }),
        }));
    }

    /// In SONG, undo puts the song's value back, not the profile's last edit;
    /// a drag is one step.
    #[test]
    fn an_edit_in_a_song_is_what_undo_undoes() {
        let (_, told, shown) = after_on(guitar, |rig, _| {
            rig.set_parameter("delay", "mix", 0.3);
            song_on(rig, &[]);
            let own = |rig: &Rig| {
                rig.song
                    .peek()
                    .as_ref()
                    .and_then(|song| song.overrides.song_wide.get("delay").cloned())
            };
            rig.set_parameter("delay", "mix", 0.5);
            rig.set_parameter("delay", "mix", 0.8);
            rig.set_bypass("delay", Some(true));
            assert!(rig.undo());
            assert_eq!(own(rig).map(|own| (own.bypass, own.params["mix"])), Some((None, 0.8)));
            assert!(rig.undo());
            assert_eq!(own(rig), None, "the drag, whole");
            assert!(rig.redo());
            assert_eq!(own(rig).map(|own| own.params["mix"]), Some(0.8));
            assert!(rig.undo());
        });
        let playing = shown.playing_id();
        let heard = &told.told().values[&(playing, "delay".to_owned())];
        assert_eq!(heard["mix"], 0.3, "and is heard");
        let mix = shown.blocks().into_iter().find(|b| b.id == "delay").map(|b| b.params["mix"]);
        assert_eq!(mix, Some(0.3), "the profile's own stays");
    }

    /// A preset loaded in SONG is one step, and says every value.
    #[test]
    fn a_preset_loaded_in_a_song_is_the_whole_block() {
        after_on(guitar, |rig, _| {
            rig.set_parameter("delay", "mix", 0.3);
            rig.save_block_preset("delay", "delay", "Wash");
            rig.set_parameter("delay", "mix", 0.9);
            song_on(rig, &[]);
            rig.apply_block_preset("delay", "delay", "Wash");
            let shown = |rig: &Rig| rig.as_preset("delay").expect("a delay").params["mix"];
            assert_eq!(shown(rig), 0.3);
            assert!(rig.undo());
            assert_eq!(shown(rig), 0.9);
        });
    }

    /// Undone in another song, a song's step waits for its own.
    #[test]
    fn a_songs_step_is_undone_back_in_its_song() {
        after_on(guitar, |rig, _| {
            song_on(rig, &[]);
            rig.set_parameter("delay", "mix", 0.9);
            let here = rig.song.peek().clone().expect("a song");
            let overrides = |rig: &Rig| rig.song.peek().clone().expect("a song").overrides;
            let changed = overrides(rig);
            let mut song = rig.song;
            song.set(Some(SongOverridesNow {
                title: "Other".into(),
                ..here.clone()
            }));
            assert!(!rig.undo());
            song.set(Some(here));
            assert_eq!(overrides(rig), changed);
            assert!(rig.undo(), "still there to undo");
            assert_ne!(overrides(rig), changed);
        });
    }

    /// In a browser the files it couldn't fetch are the ones that aren't here.
    #[test]
    fn a_page_says_the_files_it_couldnt_fetch() {
        let held = || {
            let rig = Arc::new(FakeRig::new(&guitar().rig_patches()));
            Live::held(rig, "This browser".to_owned(), guitar())
        };
        let all = |live: &Live| crate::rig::missing(&guitar(), |path| live.files.has(path));
        assert_eq!(all(&held()), []);
        let blocks = crate::rig::blocks(&guitar());
        let file = blocks.iter().find_map(|block| crate::rig::files_of(block).pop()).unwrap();
        let gone = all(&held().without(vec![file.clone()]));
        assert!(!gone.is_empty() && gone.iter().all(|each| file.ends_with(&each.file)), "{gone:?}");
    }

    /// The rig made again while the player tunes: still muted, still tuning.
    #[test]
    fn a_rig_made_again_goes_on_tuning() {
        let made = || {
            let rig = Arc::new(signal_performance_fake::FakeRig::new(&guitar().rig_patches()));
            (rig.clone(), Live::held(rig, "Test rig".to_owned(), guitar()))
        };
        let (_, before) = made();
        before.tuner.show(true);
        let (rig, live) = made();
        let live = live.after(&before);
        assert!(rig.told().muted && live.tuning.get());
        let (rig, live) = made();
        let (_, before) = made();
        assert!(!live.after(&before).tuning.get() && !rig.told().muted);
    }

    /// A patch made on a phone goes to the machine that keeps the rig.
    #[test]
    fn a_patch_made_on_a_phone_is_the_devices_to_keep() {
        let rig = Arc::new(FakeRig::new(&guitar().rig_patches()));
        let live = Live::held(rig.clone(), "Test rig".to_owned(), guitar());
        let mut made = guitar();
        let mut patch = made.stacks[0].patches[0].clone();
        patch.id = signal_performance::PatchId("made".into());
        made.stacks[0].patches.push(patch);
        live.document.edit(&made).unwrap();
        assert_eq!(rig.told().kept, [made.clone()]);
        made.stacks[0].patches[0].chain.bypass = true;
        live.document.edit(&made).unwrap();
        assert_eq!(rig.told().kept.len(), 1, "a chain alone goes as one");
    }

    /// The tuner stays up while the show changes patch under it, and comes
    /// down for a press of the player's.
    #[test]
    fn the_show_changing_patch_leaves_the_tuner_up() {
        after_on(guitar, |rig, _| {
            let to = other_patch(&rig.profile.peek());
            let play = PerformAction::PlayPatch {
                stack: to.stack,
                patch: to.patch,
            };
            rig.show_tuner(true);
            rig.perform_at(play.clone(), super::Instant::now(), true);
            assert!(rig.tuner.peek().shown);
            rig.perform_at(play, super::Instant::now(), false);
            assert!(!rig.tuner.peek().shown);
        });
    }

    /// A switch on a block the song has its own say of flips the song's.
    #[test]
    fn a_switch_flips_what_is_heard() {
        let (_, _, shown) = after_on(guitar, |rig, _| {
            let was = rig
                .profile
                .peek()
                .blocks()
                .into_iter()
                .find(|b| b.id == "delay")
                .expect("a delay")
                .bypass;
            song_on(
                rig,
                &[signal_cues::OverrideEdit::Bypass {
                    scope: signal_cues::Scope::Song,
                    block: "delay".into(),
                    bypass: Some(!was),
                }],
            );
            rig.toggle_heard("delay");
            assert_eq!(rig.as_preset("delay").expect("a delay").bypass, was);
        });
        assert_eq!(
            shown.blocks().into_iter().find(|b| b.id == "delay").map(|b| b.bypass),
            guitar().blocks().into_iter().find(|b| b.id == "delay").map(|b| b.bypass),
            "the profile's own stays"
        );
    }
}
