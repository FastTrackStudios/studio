//! A plug-in editor's own keymap, mouse map and action list.
//!
//! A plug-in is its own product: it runs as a CLAP or VST3 editor in any
//! host, so what its keys and mouse gestures do can't depend on Session's
//! keymap. Every FTS plug-in editor gets the same layer, made of the
//! key-bindings contract's types:
//!
//! - [`Offered`]: what the plug-in ships: its named actions ([`Described`],
//!   `eq.place_mid`), its factory key bindings ([`key_bindings::Binding`],
//!   held ones with a `release`), its places in the mouse map with the
//!   behaviours each offers, and its factory mouse rows. Every editor's
//!   value controls come with it ([`controls`]: `control.knob`,
//!   `control.reset`…).
//! - [`PluginInput`]: those with a person's changes over them
//!   ([`PluginInput::apply`] takes the contract's [`KeyAction`]s: `bind`,
//!   `unbind`, `reset`, `bind_mouse`…), and what a key does
//!   ([`PluginInput::key_down`], [`PluginInput::key_up`] for held ones).
//! - [`MouseMap`]: an owner's places and behaviours as typed data, read
//!   from the mouse map as it stands ([`PluginInput::mouse`]).
//! - [`saved`]: the changes kept per plug-in, in a file in its own
//!   settings folder (in a browser, in memory).
//! - [`traced`]: the one span every action run opens, `action.run` with
//!   `plugin`, `action` and `source`.
//!
//! Pure code apart from [`saved`]'s file and [`traced`]'s span.

pub mod controls;
mod mouse;
pub mod saved;
#[cfg(test)]
mod tests;

use std::{cell::RefCell, rc::Rc};

use action_call::Call;
use key_bindings::{Binding, Chord, Context, KeyAction, KeyBindings, KeyError, Keys, Modifiers, MouseBinding, Profile, UNBOUND, over};

use self::controls::ControlMap;
pub use self::mouse::{Held, MouseMap, Named, Place, Row};

/// A named action of a plug-in editor, with what it does in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Described {
    /// `eq.place_mid`, `control.reset`.
    pub name: &'static str,
    pub description: &'static str,
}

/// What a plug-in editor ships: its actions, its factory keys, its places
/// and its factory mouse map. [`Offered::new`] starts with the value
/// controls' every editor has.
#[derive(Debug, Clone, PartialEq)]
pub struct Offered {
    /// Its name, as its settings folder and its spans say it (`FTS EQ`).
    pub plugin: String,
    pub actions: Vec<Described>,
    pub keys: Vec<Binding>,
    /// Each place, with the behaviours it offers.
    pub places: Vec<(String, Vec<String>)>,
    pub mouse: Vec<MouseBinding>,
}

/// Every editor's own action: show its bindings (the editor's action
/// list), and hide them again. `?` by the factory's.
pub const SHOW_BINDINGS: &str = "editor.show_bindings";

impl Offered {
    /// A plug-in's, with every editor's actions ([`SHOW_BINDINGS`]) and the
    /// value controls' actions, keys and places.
    #[must_use]
    pub fn new(plugin: impl Into<String>) -> Offered {
        let show = Binding {
            keys: Keys(vec![Chord {
                key: "?".into(),
                modifiers: Modifiers::default(),
            }]),
            context: Context::Global,
            run: Call::new(SHOW_BINDINGS),
            description: None,
            release: None,
        };
        Offered {
            plugin: plugin.into(),
            actions: [Described {
                name: SHOW_BINDINGS,
                description: "Show the editor's keys and mouse bindings, or hide them",
            }]
            .into_iter()
            .chain(controls::actions())
            .collect(),
            keys: [show].into_iter().chain(controls::factory_keys()).collect(),
            places: ControlMap::places(),
            mouse: controls::factory_map().rows(),
        }
    }

    /// These and the plug-in's own `actions`, `keys`, `places` and `mouse`.
    #[must_use]
    pub fn with(
        mut self,
        actions: Vec<Described>,
        keys: Vec<Binding>,
        places: Vec<(String, Vec<String>)>,
        mouse: Vec<MouseBinding>,
    ) -> Offered {
        self.actions.extend(actions);
        self.keys.extend(keys);
        self.places.extend(places);
        self.mouse.extend(mouse);
        self
    }

    /// Whether `name` is one of its actions.
    #[must_use]
    pub fn is_action(&self, name: &str) -> bool {
        self.actions.iter().any(|action| action.name == name)
    }

    /// Whether `place` offers `does`.
    #[must_use]
    pub fn offers(&self, place: &str, does: &str) -> bool {
        self.places
            .iter()
            .any(|(named, offers)| named == place && offers.iter().any(|offered| offered == does))
    }
}

/// What a key going down does.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyDown {
    /// Run this action.
    Run(Call),
    /// A held key's repeat: it's ours, and already ran.
    Repeat,
    /// Not bound here: let it through (to the host, or a text field).
    Pass,
}

/// Why a change to a plug-in's bindings was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InputError {
    #[error(transparent)]
    Keys(#[from] KeyError),
    #[error("{place} can't {does}")]
    NotOffered { place: String, does: String },
}

/// A plug-in editor's bindings as they stand: the factory's with a
/// person's changes over them.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginInput {
    offered: Offered,
    /// The person's changes: their keys (the contract's `yours` profile)
    /// and their mouse rows. What's saved.
    changes: KeyBindings,
    /// The keymap in use.
    keys: Vec<Binding>,
    /// The mouse map in use, every owner's.
    mouse: Vec<MouseBinding>,
    controls: ControlMap,
    /// Held keys down, by key (any case), and what letting go runs.
    down: Vec<(String, Call)>,
}

impl PluginInput {
    /// `offered` with `changes` (as [`saved`] read them) over it.
    #[must_use]
    pub fn new(offered: Offered, changes: KeyBindings) -> PluginInput {
        let mut input = PluginInput {
            offered,
            changes,
            keys: Vec::new(),
            mouse: Vec::new(),
            controls: ControlMap::from_rows(&[]),
            down: Vec::new(),
        };
        input.rebuild();
        input
    }

    /// The factory's alone.
    #[must_use]
    pub fn factory(offered: Offered) -> PluginInput {
        PluginInput::new(offered, KeyBindings::default())
    }

    /// The keymap and mouse map in use, from the factory's and the changes.
    fn rebuild(&mut self) {
        let factory = Profile {
            name: self.offered.plugin.clone(),
            bindings: self.offered.keys.clone(),
            labels: Vec::new(),
        };
        self.keys = over(factory, self.changes.yours()).bindings;
        self.mouse = mouse_over(&self.offered, self.changes.mouse());
        self.controls = ControlMap::from_rows(&self.mouse);
    }

    #[must_use]
    pub fn plugin(&self) -> &str {
        &self.offered.plugin
    }

    #[must_use]
    pub fn offered(&self) -> &Offered {
        &self.offered
    }

    /// The person's changes, as [`saved`] keeps them.
    #[must_use]
    pub fn changes(&self) -> &KeyBindings {
        &self.changes
    }

    /// Every key binding in use.
    #[must_use]
    pub fn keys(&self) -> &[Binding] {
        &self.keys
    }

    /// The person's own key bindings (over the factory's).
    #[must_use]
    pub fn yours(&self) -> &[Binding] {
        self.changes.yours().map(|yours| yours.bindings.as_slice()).unwrap_or_default()
    }

    /// The mouse map in use, every owner's rows.
    #[must_use]
    pub fn mouse(&self) -> &[MouseBinding] {
        &self.mouse
    }

    /// The value controls' mouse map in use.
    #[must_use]
    pub fn controls(&self) -> &ControlMap {
        &self.controls
    }

    /// The context an action's keys are bound in: its factory bindings'
    /// (a focused control's are `control`), else everywhere. Where keys a
    /// person binds to it go.
    #[must_use]
    pub fn context_of(&self, name: &str) -> Context {
        self.offered
            .keys
            .iter()
            .find(|binding| binding.run.name == name)
            .map_or(Context::Global, |binding| binding.context.clone())
    }

    /// The keys that run `name` (as it is, no arguments) in use.
    #[must_use]
    pub fn keys_for(&self, name: &str) -> Vec<&Keys> {
        self.keys
            .iter()
            .filter(|binding| binding.run.name == name && binding.run.args.is_empty())
            .map(|binding| &binding.keys)
            .collect()
    }

    /// What `key` (as the window reports it: `"m"`, `"Delete"`) going down
    /// with `held` in `context` does: a held binding's action (once, until
    /// it's let go), else a binding's, else nothing. Cmd is Ctrl. Only
    /// `context`'s own bindings: a focused control's keys don't reach the
    /// editor's, and the editor's handler hears what the control passes.
    pub fn key_down(&mut self, context: &Context, key: &str, held: Modifiers) -> KeyDown {
        let held = Modifiers {
            ctrl: held.ctrl || held.meta,
            meta: false,
            ..held
        };
        let Some(chord) = Chord::from_key(key, held) else {
            return KeyDown::Pass;
        };
        let named = |binding: &&Binding| binding.context == *context && binding.keys.0.as_slice() == core::slice::from_ref(&chord);
        if let Some(binding) = self.keys.iter().filter(|binding| binding.is_held()).find(named) {
            let key = key.to_lowercase();
            if self.down.iter().any(|(down, _)| *down == key) {
                return KeyDown::Repeat;
            }
            let release = binding.release.clone().expect("a held binding has a release");
            let run = binding.run.clone();
            self.down.push((key, release));
            return KeyDown::Run(run);
        }
        self.keys
            .iter()
            .filter(|binding| !binding.is_held())
            .find(named)
            .map_or(KeyDown::Pass, |binding| KeyDown::Run(binding.run.clone()))
    }

    /// What `key` coming up runs: the release of each held binding it went
    /// down on, whatever the keys held now (Shift let go first is still
    /// the same key).
    pub fn key_up(&mut self, key: &str) -> Vec<Call> {
        let key = key.to_lowercase();
        let (up, still): (Vec<_>, Vec<_>) = self.down.drain(..).partition(|(down, _)| *down == key);
        self.down = still;
        up.into_iter().map(|(_, release)| release).collect()
    }

    /// The bindings after `action` (`bind`, `unbind`, `reset`, `reset_all`,
    /// `bind_mouse`, `unbind_mouse`, `reset_mouse`; the reads change
    /// nothing), or why it's refused: an action the plug-in doesn't have,
    /// a behaviour a place doesn't offer, the contract's own refusals.
    ///
    /// # Errors
    /// [`InputError`]: why the change was refused; nothing changed.
    pub fn apply(&mut self, action: &KeyAction) -> Result<(), InputError> {
        if let KeyAction::BindMouse { binding } = action
            && binding.does != UNBOUND
            && !self.offered.offers(&binding.place, &binding.does)
        {
            return Err(InputError::NotOffered {
                place: binding.place.clone(),
                does: binding.does.clone(),
            });
        }
        self.changes = self.changes.apply(action, &|name| self.offered.is_action(name))?;
        self.rebuild();
        Ok(())
    }
}

/// The factory's mouse rows with `changes` over them: each in place of the
/// row on its place and keys, an unbinding taking it away; a change naming
/// what no place offers is left out.
fn mouse_over(offered: &Offered, changes: &[MouseBinding]) -> Vec<MouseBinding> {
    let mut rows = offered.mouse.clone();
    for change in changes {
        rows.retain(|row| !(row.place == change.place && row.held == change.held));
        if change.does != UNBOUND && offered.offers(&change.place, &change.does) {
            rows.push(change.clone());
        }
    }
    rows
}

/// Where an action run came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Key,
    Mouse,
    Wheel,
    /// The editor's action list.
    List,
}

impl Source {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Source::Key => "key",
            Source::Mouse => "mouse",
            Source::Wheel => "wheel",
            Source::List => "list",
        }
    }
}

/// The one span an action run opens: `action.run`, with `plugin`,
/// `action` and `source` (the wide event: what's learnt while it runs is
/// recorded on it). For a run that isn't one closure: enter it.
#[must_use]
pub fn span(plugin: &str, action: &str, source: Source) -> tracing::Span {
    tracing::info_span!("action.run", plugin, action, source = source.name())
}

/// Runs `run` inside its [`span`].
pub fn traced<T>(plugin: &str, action: &str, source: Source, run: impl FnOnce() -> T) -> T {
    span(plugin, action, source).in_scope(run)
}

/// What runs a plug-in's own actions by name: the editor's, the same its
/// keys run them by. `Err` says why one couldn't run now.
pub type Runner = Rc<dyn Fn(&Call) -> Result<(), String>>;

/// A plug-in editor's bindings, shared by its screens and what changes
/// them (a context the editor provides), and what runs its actions.
#[derive(Clone)]
pub struct SharedInput(Rc<RefCell<PluginInput>>, Rc<RefCell<Option<Runner>>>);

impl std::fmt::Debug for SharedInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SharedInput")
            .field(&self.0)
            .field(&self.1.borrow().is_some())
            .finish()
    }
}

impl PartialEq for SharedInput {
    fn eq(&self, other: &SharedInput) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Why an action asked for by name didn't run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunError {
    #[error("{name} isn't one of {plugin}'s actions")]
    NoSuchAction { plugin: String, name: String },
    #[error("{name} acts on the control with the focus: press one, then its key")]
    NeedsAControl { name: String },
    #[error("{name} lasts while its key is held: hold its key")]
    Held { name: String },
    #[error("{plugin}'s editor runs no actions of its own")]
    NoRunner { plugin: String },
    #[error("{0}")]
    Refused(String),
}

impl SharedInput {
    #[must_use]
    pub fn new(input: PluginInput) -> SharedInput {
        SharedInput(Rc::new(RefCell::new(input)), Rc::default())
    }

    /// Reads them now.
    #[must_use]
    pub fn read(&self) -> std::cell::Ref<'_, PluginInput> {
        self.0.borrow()
    }

    /// What runs the editor's actions from now on: the same its keys run
    /// them by, so one run from the action list does what its key does.
    pub fn runs_with(&self, runner: Runner) {
        *self.1.borrow_mut() = Some(runner);
    }

    /// Runs action `name` as from `source` (the action list's Run), in its
    /// span. A value control's (`control.*`) acts on the control with the
    /// focus, which a list has taken: refused, saying so.
    ///
    /// # Errors
    /// [`RunError`]: not an action of this plug-in's, a control's, or an
    /// editor that runs none of its own; or the editor's own refusal.
    pub fn run(&self, name: &str, source: Source) -> Result<(), RunError> {
        let plugin = self.0.borrow().plugin().to_owned();
        if !self.0.borrow().offered().is_action(name) {
            return Err(RunError::NoSuchAction {
                plugin,
                name: name.to_owned(),
            });
        }
        if self.0.borrow().context_of(name) == controls::context() {
            return Err(RunError::NeedsAControl { name: name.to_owned() });
        }
        // Held while its key is down, let go with it: a run has no key up.
        if self
            .0
            .borrow()
            .keys()
            .iter()
            .any(|binding| binding.run.name == name && binding.release.is_some())
        {
            return Err(RunError::Held { name: name.to_owned() });
        }
        let runner = self
            .1
            .borrow()
            .clone()
            .ok_or_else(|| RunError::NoRunner { plugin: plugin.clone() })?;
        traced(&plugin, name, source, || runner(&Call::new(name))).map_err(RunError::Refused)
    }

    /// What `key` going down in `context` does ([`PluginInput::key_down`]).
    pub fn key_down(&self, context: &Context, key: &str, held: Modifiers) -> KeyDown {
        self.0.borrow_mut().key_down(context, key, held)
    }

    /// What `key` coming up runs ([`PluginInput::key_up`]).
    pub fn key_up(&self, key: &str) -> Vec<Call> {
        self.0.borrow_mut().key_up(key)
    }

    /// Applies `action` ([`PluginInput::apply`]) and keeps the changes in
    /// the plug-in's settings file, where it has one.
    ///
    /// # Errors
    /// [`InputError`] when refused; a file that couldn't be written is
    /// [`saved::SavedError`], the change kept for this run.
    pub fn change(&self, action: &KeyAction) -> Result<(), ChangeError> {
        let mut input = self.0.borrow_mut();
        input.apply(action)?;
        if let Some(file) = saved::settings_file(input.plugin()) {
            saved::write(&file, input.changes())?;
        }
        Ok(())
    }
}

/// Why a change wasn't made, or wasn't kept.
#[derive(Debug, thiserror::Error)]
pub enum ChangeError {
    #[error(transparent)]
    Refused(#[from] InputError),
    #[error(transparent)]
    NotSaved(#[from] saved::SavedError),
}
