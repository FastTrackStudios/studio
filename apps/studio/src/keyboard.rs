//! The keyboard to play from (`play_surface_view`), on this window's
//! selected track: a panel on the desktop, under the page on a phone. Both
//! are one [`Playing`], so are the computer's keys.
//!
//! What's played goes into the engine's virtual keyboard
//! (`midi_device.virtual_note`), which the track's input takes as it takes
//! a device's: heard, recorded and routed as that is.

use std::cell::Cell;
use std::rc::Rc;

use actions::Action;
use dioxus::prelude::*;
use midi_device::MidiDeviceAction;
use mixer::{Input, MixerAction, Monitoring, Strip};
use note_map::{MapOwner, NoteMap};
use play_surface::chords::{self, Chord};
use play_surface::{Message, Shown, Surface, pads};
use play_surface_view::Played;
use project::ProjectState;
use track::TrackId;

use crate::screen::Screen;

/// The channel it plays on, 1 to 16.
const CHANNEL: u8 = 1;
/// The kit played where a track names no notes of its own.
const PERCUSSION: &str = "General MIDI percussion";
/// How high it is under a phone's page, px.
const UNDER: f64 = 232.0;

/// The window's keyboard.
#[derive(Clone)]
pub(crate) struct Playing {
    surface: Signal<Surface>,
    /// How many are drawn: the computer's keys play while one is.
    drawn: Rc<Cell<usize>>,
    /// How many phone pages are drawn, which show it under them.
    pages: Rc<Cell<usize>>,
    /// Open under a phone's page.
    pub under: Signal<bool>,
}

impl Playing {
    /// In the window's root scope.
    pub fn new() -> Playing {
        Playing {
            surface: Signal::new(Surface::default()),
            drawn: Rc::default(),
            pages: Rc::default(),
            under: Signal::new(false),
        }
    }

    /// Shown or put away under a phone's page, if one is drawn.
    pub fn toggled_under(&self) -> bool {
        let has_page = self.pages.get() > 0;
        if has_page {
            self.under.clone().toggle();
        }
        has_page
    }
}

/// `count` one more while this is drawn.
fn use_counted(count: Rc<Cell<usize>>, dropped: impl FnOnce() + 'static) {
    use_hook(|| count.set(count.get() + 1));
    use_drop(move || {
        count.set(count.get() - 1);
        dropped();
    });
}

/// This phone page shows the keyboard under it.
pub(crate) fn use_page(screen: &Screen) {
    use_counted(screen.keyboard.pages.clone(), || {});
}

impl Screen {
    /// A key gone down, if the keyboard plays by it.
    pub(crate) fn play_key(&self, chord: &key_bindings::Chord, repeat: bool) -> bool {
        let keys = &self.keyboard;
        if keys.drawn.get() == 0 || chord.modifiers != key_bindings::Modifiers::default() {
            return false;
        }
        let mut surface = keys.surface;
        let played = surface.write().key_down(&chord.key, repeat);
        self.play_all(played)
    }

    /// The same key up.
    pub(crate) fn play_key_up(&self, key: &str) -> bool {
        let mut surface = self.keyboard.surface;
        let held = surface.write().key_up(key);
        self.play_all(held)
    }

    fn play_all(&self, messages: Option<Vec<Message>>) -> bool {
        let is_played = messages.is_some();
        self.play_into_keyboard(messages.unwrap_or_default().into_iter().map(action).collect());
        is_played
    }
}

fn action(message: Message) -> Action {
    let channel = CHANNEL;
    Action::MidiDevice(match message {
        // A release has a velocity too: none was measured.
        Message::Note { note, velocity, on } => MidiDeviceAction::VirtualNote {
            note,
            velocity,
            channel,
            on,
        },
        Message::Control { controller, value } => MidiDeviceAction::VirtualControl {
            controller,
            value,
            channel,
        },
        Message::Bend(value) => MidiDeviceAction::VirtualBend { value, channel },
    })
}

/// Whether `input` takes what the keyboard plays.
fn takes_it(input: Option<Input>) -> bool {
    match input {
        Some(Input::Midi { device, channel }) => {
            device.is_none_or(|device| device == mixer::VIRTUAL_KEYBOARD) && channel.is_none_or(|channel| channel == CHANNEL)
        }
        Some(Input::Audio { .. } | Input::Stereo { .. }) | None => false,
    }
}

/// Whether the keyboard is heard through `strip` while the song's stopped.
fn hears(strip: &Strip) -> bool {
    takes_it(strip.input) && strip.hears_input(false, false)
}

/// What makes `track` play what's played: its input the keyboard unless it
/// takes it already, monitored, armed.
fn listening(track: TrackId, strip: &Strip) -> Vec<Action> {
    let input = (!takes_it(strip.input)).then_some(MixerAction::SetInput {
        id: track,
        input: Some(Input::Midi {
            device: Some(mixer::VIRTUAL_KEYBOARD),
            channel: None,
        }),
        port: None,
    });
    let monitored = (strip.monitoring == Monitoring::Off).then_some(MixerAction::SetMonitoring {
        id: track,
        monitoring: Monitoring::On,
    });
    let armed = (!strip.armed).then_some(MixerAction::SetRecordArm { id: track, armed: true });
    let all = [input, monitored, armed].into_iter().flatten();
    all.map(|change| Action::from(project::ProjectAction::from(change))).collect()
}

/// `track` made to play what's played, in one step.
pub(crate) fn listen(screen: &Screen, track: TrackId) {
    let strip = screen.project.peek().mixer.strip(track);
    screen.run_actions(listening(track, &strip));
}

/// What `track`'s notes are called, and whether it's a kit.
fn named(project: &ProjectState, track: Option<TrackId>) -> (Vec<pads::Pad>, bool) {
    let own = track.and_then(|track| project.note_maps.get(MapOwner::Track(track)));
    match own.filter(|map| pads::is_kit(map)) {
        Some(kit) => (pads::pads(kit), true),
        None => (percussion().as_ref().map(pads::pads).unwrap_or_default(), false),
    }
}

fn percussion() -> Option<NoteMap> {
    note_map_library::all().into_iter().find(|map| map.name == PERCUSSION)
}

/// The chords of the song's own chart, each once, as they first come.
fn song_chords(project: &ProjectState) -> Vec<Chord> {
    let charted = project
        .items
        .all()
        .iter()
        .find(|item| item.kind == midi_item::KIND && midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Chart));
    let charted = charted.and_then(midi_item::MidiItem::of);
    let key = project.key.changes().first().map(|change| change.key);
    let mut found: Vec<Chord> = Vec::new();
    for timed in chart_reader::chords_written(&project.chart, charted.as_ref(), Some(&project.tempo)) {
        if found.iter().any(|chord| chord.name == timed.name) {
            continue;
        }
        if let Some((root, pitches)) = chart_reader::chord_pitches(&timed.name, key) {
            let bass = bass_of(&timed.name, key).unwrap_or(root);
            found.push(chords::written(&timed.name, bass, pitches));
        }
    }
    found
}

/// The note under a slash chord.
fn bass_of(name: &str, key: Option<song_key::Key>) -> Option<u8> {
    let (_, bass) = name.rsplit_once('/')?;
    chart_reader::chord_pitches(bass, key).map(|(root, _)| root)
}

/// The keyboard on this window's selected track.
#[component]
pub(crate) fn KeyboardHere(onclose: Option<EventHandler<()>>) -> Element {
    let screen: Screen = use_context();
    let mut surface = screen.keyboard.surface;
    use_counted(screen.keyboard.drawn.clone(), {
        let screen = screen.clone();
        // Put away: nothing is left sounding.
        move || {
            let ended = surface.write().let_go();
            screen.play_all(Some(ended));
        }
    });
    let (project, timeline) = (screen.project, screen.timeline);
    let track = use_memo(move || {
        let selected = timeline.read().presence.tracks.first().copied()?;
        project.read().tracks.get(selected).map(|_| selected)
    });
    let on = use_memo(move || {
        let project = project.read();
        let track = track()?;
        Some(Played {
            name: project.tracks.get(track)?.name.clone(),
            hears: hears(&project.mixer.strip(track)),
        })
    });
    let notes = use_memo(move || named(&project.read(), track()));
    use_effect({
        let screen = screen.clone();
        move || {
            let (pads, kit) = notes();
            // What's held was another track's, or another kit's.
            let ended = {
                let mut surface = surface.write();
                let ended = surface.let_go();
                surface.kit = kit;
                surface.set_pads(pads);
                ended
            };
            screen.play_all(Some(ended));
        }
    });
    let on_chords = use_memo(move || surface.read().shows() == Shown::Chords);
    let song = use_memo(move || if on_chords() { song_chords(&project.read()) } else { Vec::new() });
    let (playing, listener) = (screen.clone(), screen.clone());
    rsx! {
        play_surface_view::Keyboard {
            surface, on: on(), song, onclose,
            onplay: move |messages: Vec<Message>| {
                playing.play_all(Some(messages));
            },
            onlisten: move |()| {
                if let Some(track) = *track.peek() {
                    listen(&listener, track);
                }
            },
        }
    }
}

/// The same under a phone's page, while it's open there.
#[component]
pub(crate) fn KeyboardUnder() -> Element {
    let screen: Screen = use_context();
    let mut under = screen.keyboard.under;
    if !under() {
        return rsx! {};
    }
    rsx! {
        div { "data-keyboard-under": "", style: "height:{UNDER}px; border-top:1px solid #2a2c31;",
            KeyboardHere { onclose: move |()| under.set(false) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_is_made_to_hear_only_by_what_it_lacks() {
        let track = TrackId(1);
        let mut strip = Strip::default();
        assert_eq!(listening(track, &strip).len(), 3, "its input, monitored, armed");
        strip.input = Some(Input::Midi {
            device: None,
            channel: None,
        });
        strip.monitoring = Monitoring::Auto;
        assert_eq!(listening(track, &strip).len(), 1, "every input is the keyboard too: only armed");
        assert!(!hears(&strip));
        strip.armed = true;
        assert!(hears(&strip) && listening(track, &strip).is_empty());
        strip.input = Some(Input::Midi {
            device: Some(mixer::VIRTUAL_KEYBOARD),
            channel: Some(5),
        });
        assert!(!hears(&strip), "another channel's");
    }

    #[test]
    fn a_track_with_no_kit_of_its_own_has_percussion_for_its_pads() {
        let (found, kit) = named(&ProjectState::default(), None);
        assert_eq!((found.first().map(|pad| pad.note), kit), (Some(36), false), "the kick first");
    }

    #[test]
    fn a_slash_chord_is_over_its_bass() {
        assert_eq!(bass_of("G/B", None), Some(11));
        assert_eq!(bass_of("G", None), None);
    }
}
