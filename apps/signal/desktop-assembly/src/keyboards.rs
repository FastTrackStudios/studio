//! The keyboards the rigs are played from: MIDI ports opened as they're
//! plugged in and heard on the sound card's own thread, each message at
//! its frame, so a chord sounds as it was played. A keyboard pulled out
//! lets go of its keys; one put back is heard again. Other apps go on
//! hearing it: ALSA and CoreMIDI share a port.

use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};
use std::thread::JoinHandle;
use std::time::Duration;

use midi::MidiEvent;
use midi_device::{Direction, MidiDevice as _, MidiDeviceAction, MidiDeviceError, MidiState, PortInfo};
use midi_ports::{Clock, InputReader, MidiPorts};
use processor::Events;
use signal_performance::KeyboardsHeard;
use time::Block;

/// How often the ports are looked through for a keyboard.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// No input: nothing was played since the last look.
const NONE: usize = usize::MAX;

/// When an input whose name has a word of [`NOT_KEYS`] is left out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LeftOut {
    Always,
    /// Only while its device has another input, the one for its keys.
    BesideKeys,
}

/// Inputs that aren't keys, by the words in their names: the system's echo,
/// control surfaces, and the port beside a keyboard's own that its pads and
/// knobs steer a DAW on. Their buttons and faders send notes and bends too.
const NOT_KEYS: [(&str, LeftOut); 9] = [
    ("midi through", LeftOut::Always),
    ("x touch", LeftOut::Always),
    ("mackie", LeftOut::Always),
    ("mcu", LeftOut::Always),
    ("faderport", LeftOut::Always),
    ("hui", LeftOut::BesideKeys),
    ("daw", LeftOut::BesideKeys),
    ("control", LeftOut::BesideKeys),
    ("incontrol", LeftOut::BesideKeys),
];

/// Whether the input called `name`, one of `inputs`, isn't keys.
fn is_no_keyboard(name: &str, inputs: &[&str]) -> bool {
    let words = |name: &str| -> Vec<String> {
        let words = name.split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty());
        words.map(str::to_lowercase).collect()
    };
    let name = words(name);
    NOT_KEYS.iter().any(|(entry, left_out)| {
        let entry = words(entry);
        let Some(at) = name.windows(entry.len()).position(|words| words == entry) else {
            return false;
        };
        // Named as this one is up to the word, and then otherwise.
        let is_beside = |other: &&str| {
            let other = words(other);
            at > 0 && other.starts_with(&name[..at]) && !other[at..].starts_with(&entry)
        };
        *left_out == LeftOut::Always || inputs.iter().any(is_beside)
    })
}

/// Which MIDI inputs the rigs are played from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// Part of the port's name, any case. Empty: every device plugged in
    /// but the foot controllers and [`NOT_KEYS`].
    pub keyboard: String,
    /// Part of the name of each port a foot controller is on.
    pub feet: Vec<String>,
    /// The inputs switched by hand, by name: these whatever the rest says.
    pub by_hand: BTreeMap<String, bool>,
}

impl Choice {
    /// Whether `port`, one of the inputs called `inputs`, is played from.
    /// Another app's port is only when it's asked for.
    fn takes(&self, port: &PortInfo, inputs: &[&str]) -> bool {
        if port.direction != Direction::Input || port.is_virtual_keyboard() {
            return false;
        }
        if let Some(on) = self.by_hand.get(&port.name) {
            return *on;
        }
        let name = port.name.to_lowercase();
        let named = |wanted: &str| !wanted.trim().is_empty() && name.contains(&wanted.trim().to_lowercase());
        if !self.keyboard.trim().is_empty() {
            return named(&self.keyboard);
        }
        !port.virtual_port && !self.feet.iter().any(|foot| named(foot)) && !is_no_keyboard(&port.name, inputs)
    }
}

/// The keyboards, open until this is dropped.
pub struct Keyboards {
    choice: Arc<Mutex<Choice>>,
    seen: Arc<Mutex<KeyboardsHeard>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// What's played on them, on the sound card's thread.
pub struct Played {
    reader: InputReader,
    clock: Clock,
    events: Events<MidiEvent>,
    /// The input the last key was struck on.
    struck: Arc<AtomicUsize>,
}

impl Keyboards {
    /// This computer's, those `choice` takes.
    ///
    /// # Errors
    ///
    /// Its MIDI didn't open.
    pub fn open(choice: Choice) -> Result<(Keyboards, Played), MidiDeviceError> {
        Keyboards::on(MidiPorts::new("Signal keys", Clock::monotonic())?, choice)
    }

    fn on(ports: MidiPorts, choice: Choice) -> Result<(Keyboards, Played), MidiDeviceError> {
        let driver = |why: String| MidiDeviceError::Driver { why };
        let played = Played {
            reader: ports.take_reader().ok_or_else(|| driver("the ports are read already".into()))?,
            clock: ports.clock().clone(),
            events: Events::with_capacity(signal_engine::rack::EVENTS),
            struck: Arc::new(AtomicUsize::new(NONE)),
        };
        let (choice, stop) = (Arc::new(Mutex::new(choice)), Arc::new(AtomicBool::new(false)));
        let seen = Arc::new(Mutex::new(look(&ports, &now(&choice), &KeyboardsHeard::default())));
        let (chosen, stopped, told, struck) = (choice.clone(), stop.clone(), seen.clone(), played.struck.clone());
        let thread = std::thread::Builder::new()
            .name("keyboards".into())
            .spawn(move || {
                while !stopped.load(Relaxed) {
                    std::thread::park_timeout(LOOK_EVERY);
                    let mut before = now(&told);
                    let slot = struck.swap(NONE, Relaxed);
                    if let Some(port) = ports.listed().ports.iter().find(|port| ports.input_slot(&port.id) == Some(slot)) {
                        before.playing = Some(port.name.clone());
                    }
                    *told.lock().unwrap_or_else(PoisonError::into_inner) = look(&ports, &now(&chosen), &before);
                }
            })
            .map_err(|why| driver(why.to_string()))?;
        let thread = Some(thread);
        let keyboards = Keyboards {
            choice,
            seen,
            stop,
            thread,
        };
        Ok((keyboards, played))
    }

    /// Those heard, and those pulled out.
    pub fn heard(&self) -> KeyboardsHeard {
        now(&self.seen)
    }

    /// Played from what `choice` takes from now on.
    pub fn choose(&self, choice: Choice) {
        self.change(|now| *now = choice);
    }

    /// Played from the input `port`, or not, from now on.
    pub fn play_from(&self, port: &str, on: bool) {
        self.change(|now| {
            now.by_hand.insert(port.to_owned(), on);
        });
    }

    fn change(&self, change: impl FnOnce(&mut Choice)) {
        change(&mut self.choice.lock().unwrap_or_else(PoisonError::into_inner));
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
}

impl Drop for Keyboards {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

impl Played {
    /// What was played for `block`, in time order. Call it once a block.
    /// Real-time safe.
    pub fn read(&mut self, block: &Block) -> &[MidiEvent] {
        let events = &mut self.events;
        events.clear();
        self.reader
            .read_block(self.clock.now_us(), block.frames, block.rate.hz(), |slot, event| {
                if event.bytes[0] & 0xf0 == 0x90 && event.bytes[2] > 0 {
                    self.struck.store(slot, Relaxed);
                }
                // Notes, pedals and wheels; not a clock's ticks.
                if (0x80..0xf0).contains(&event.bytes[0]) {
                    events.push(event);
                }
            });
        self.events.as_slice()
    }
}

fn now<T: Clone>(of: &Mutex<T>) -> T {
    of.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Open every port `choice` takes and close the others: those heard now, and
/// which of those heard `before` were pulled out.
fn look(ports: &MidiPorts, choice: &Choice, before: &KeyboardsHeard) -> KeyboardsHeard {
    if let Err(why) = ports.rescan() {
        tracing::debug!(%why, "signal: a MIDI port didn't open");
    }
    let listed = ports.listed();
    let names: Vec<&str> = inputs_of(&listed).map(|port| port.name.as_str()).collect();
    for port in inputs_of(&listed) {
        let enabled = choice.takes(port, &names);
        if listed.input(&port.id).enabled == enabled {
            continue;
        }
        let change = MidiDeviceAction::EnableInput {
            port: port.id.clone(),
            enabled,
        };
        match ports.execute(change) {
            Ok(()) => tracing::info!(port = %port.name, enabled, "signal: a keyboard"),
            Err(why) => tracing::warn!(port = %port.name, %why, "signal: a keyboard can't be heard"),
        }
    }
    let listed = ports.listed();
    let is_heard = |port: &PortInfo| choice.takes(port, &names) && listed.input(&port.id).enabled && ports.input_slot(&port.id).is_some();
    let heard: Vec<(String, bool)> = inputs_of(&listed).map(|port| (port.name.clone(), is_heard(port))).collect();
    // One no longer chosen is still there: it isn't gone.
    let is_gone = |name: &&str| !heard.iter().any(|(there, _)| there == name);
    let were = before.gone.iter().map(String::as_str).chain(before.heard());
    let mut gone: Vec<String> = were.filter(is_gone).map(str::to_owned).collect();
    let mut playing = before.playing.clone();
    if choice.keyboard != before.wanted {
        gone.clear();
        playing = None;
    }
    KeyboardsHeard {
        ports: heard,
        playing,
        gone,
        wanted: choice.keyboard.clone(),
    }
}

/// The inputs a person can plug in, and other apps'.
fn inputs_of(listed: &MidiState) -> impl Iterator<Item = &PortInfo> {
    let is_input = |port: &&PortInfo| port.direction == Direction::Input && !port.is_virtual_keyboard();
    listed.ports.iter().filter(is_input)
}

#[cfg(test)]
mod tests {
    use midi_ports::fake::Computer;
    use time::SampleRate;

    use super::*;

    fn block() -> Block {
        Block::new(0, 480, SampleRate::new(48_000).expect("a rate"))
    }

    fn choice(keyboard: &str) -> Choice {
        Choice {
            keyboard: keyboard.into(),
            feet: vec![String::new(), "foot".into()],
            by_hand: BTreeMap::new(),
        }
    }

    fn none() -> KeyboardsHeard {
        KeyboardsHeard::default()
    }

    /// What the window says of them.
    #[test]
    fn one_pulled_out_is_said_until_its_back_and_one_not_chosen_isnt_gone() {
        let computer = Computer::new();
        let keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        let _little = computer.source("Little Keys", "Little Keys MIDI 1");
        let ports = computer.stepped("Signal keys", Clock::manual(0)).expect("ports");
        let both = look(&ports, &choice(""), &none());
        assert_eq!((both.heard().len(), both.gone.len()), (2, 0), "{both:?}");
        drop(keys);
        let one = look(&ports, &choice(""), &both);
        assert_eq!((one.heard().len(), one.gone.len()), (1, 1), "{one:?}");
        assert!(one.gone[0].contains("Stage 88"));
        let still = look(&ports, &choice(""), &one);
        assert_eq!(still, one, "said until it's back");
        let _keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        assert_eq!(look(&ports, &choice(""), &still).gone, Vec::<String>::new());
        let chosen = look(&ports, &choice("stage"), &both);
        assert_eq!((chosen.heard().len(), chosen.gone.len()), (1, 0), "{chosen:?}");
        assert_eq!(chosen.wanted, "stage");
    }

    /// Whether each of `inputs`, plugged in together, is played from.
    fn taken(choice: &Choice, inputs: &[&str]) -> Vec<bool> {
        let port = |name: &&str| PortInfo::input(name, name);
        inputs.iter().map(|name| choice.takes(&port(name), inputs)).collect()
    }

    #[test]
    fn what_steers_a_daw_is_not_played() {
        for keys_then_not in [
            ["Launchkey Mini MK4 37 MIDI In", "Launchkey Mini MK4 37 DAW In"],
            ["mioXM DIN 1", "mioXM Control"],
            ["KeyLab Control 61 MIDI", "KeyLab Control 61 DAW"],
            ["Oxygen Pro 61 USB MIDI", "Oxygen Pro 61 Mackie/HUI"],
            ["Stage 88 MIDI 1", "X-Touch X-TOUCH_INT"],
            ["Stage 88 MIDI 1", "MCU Pro USB"],
            ["Stage 88 MIDI 1", "Midi Through Port-0"],
            ["Stage 88 MIDI 1", "Foot Controller MIDI 1"],
        ] {
            assert_eq!(taken(&choice(""), &keys_then_not), [true, false], "{keys_then_not:?}");
        }
    }

    #[test]
    fn a_keyboard_whose_own_port_has_such_a_word_is_played() {
        for keys in [
            &["DAW Keys 49"][..],
            &["Studio Control 61"],
            &["Studio Control 61", "Stage 88 MIDI 1"],
            &["Studio Control 61 MIDI 1", "Studio Control 61 MIDI 2"],
            &["Komplete Kontrol S88", "Midi Dawn 61"],
        ] {
            assert!(taken(&choice(""), keys).iter().all(|taken| *taken), "{keys:?}");
        }
    }

    #[test]
    fn one_switched_by_hand_is_as_it_was_switched() {
        let inputs = ["Stage 88 MIDI 1", "X-Touch X-TOUCH_INT", "Stage 88 DAW"];
        let mut choice = choice("");
        assert_eq!(taken(&choice, &inputs), [true, false, false]);
        choice.by_hand = [(inputs[0].to_owned(), false), (inputs[1].to_owned(), true)].into();
        assert_eq!(taken(&choice, &inputs), [false, true, false]);
        choice.keyboard = "stage".into();
        assert_eq!(taken(&choice, &inputs), [false, true, true], "beside the one named");
    }

    #[test]
    fn every_input_is_listed_and_one_switched_on_is_heard() {
        let computer = Computer::new();
        let _keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        let mut faders = computer.source("X-Touch", "X-Touch INT");
        let clock = Clock::manual(0);
        let ports = computer.stepped("Signal keys", clock.clone()).expect("ports");
        let seen = look(&ports, &choice(""), &none());
        assert_eq!((seen.ports.len(), seen.heard().len()), (2, 1), "{seen:?}");
        let (name, _) = seen.ports.iter().find(|(_, on)| !on).expect("the faders");
        let mut choice = choice("");
        choice.by_hand.insert(name.clone(), true);
        assert_eq!(look(&ports, &choice, &seen).heard().len(), 2);
        let mut played = Played {
            reader: ports.take_reader().expect("once"),
            clock: clock.clone(),
            events: Events::with_capacity(16),
            struck: Arc::new(AtomicUsize::new(NONE)),
        };
        faders.send(&[0x90, 60, 100]);
        clock.set(10_000);
        assert_eq!(played.read(&block()).len(), 1);
    }

    /// An interface with many sockets beside the keyboard.
    #[test]
    fn a_keyboard_after_twenty_other_ports_is_heard_too() {
        let computer = Computer::new();
        let _sockets: Vec<_> = (1..=20).map(|n| computer.source("Sockets", &format!("Sockets DIN {n}"))).collect();
        let _keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        let ports = computer.stepped("Signal keys", Clock::manual(0)).expect("ports");
        let seen = look(&ports, &choice(""), &none());
        assert_eq!(seen.heard().len(), 21, "{seen:?}");
    }

    #[test]
    fn a_keyboard_plugged_in_is_played_and_the_pedal_is_not() {
        let computer = Computer::new();
        let mut keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        let mut foot = computer.source("Foot Controller", "Foot Controller MIDI 1");
        let mut echo = computer.source("Midi Through", "Midi Through Port-0");
        let clock = Clock::manual(0);
        let ports = computer.stepped("Signal keys", clock.clone()).expect("ports");
        look(&ports, &choice(""), &none());
        let mut played = Played {
            reader: ports.take_reader().expect("once"),
            clock: clock.clone(),
            events: Events::with_capacity(16),
            struck: Arc::new(AtomicUsize::new(NONE)),
        };
        assert!(played.read(&block()).is_empty());
        clock.set(5_000);
        keys.send(&[0x90, 60, 100]);
        keys.send(&[0xf8]);
        foot.send(&[0x90, 1, 100]);
        echo.send(&[0x90, 2, 100]);
        clock.set(10_000);
        let heard = played.read(&block());
        assert_eq!(heard.iter().map(|event| event.bytes).collect::<Vec<_>>(), [[0x90, 60, 100]]);
        assert_eq!(heard[0].offset, 240, "half way through the block, as it was played");
        let slot = played.struck.load(Relaxed);
        let listed = ports.listed();
        let struck = listed.ports.iter().find(|port| ports.input_slot(&port.id) == Some(slot));
        assert!(struck.expect("a port").name.contains("Stage 88"));

        // Pulled out with the key down.
        drop(keys);
        look(&ports, &choice(""), &none());
        clock.set(20_000);
        assert_eq!(played.read(&block())[0].bytes, [0x80, 60, 0]);

        // Back again, and heard.
        let mut keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        look(&ports, &choice(""), &none());
        keys.send(&[0x90, 62, 100]);
        clock.set(30_000);
        assert_eq!(played.read(&block())[0].bytes, [0x90, 62, 100]);

        // Out and in between two looks, the key down.
        drop(keys);
        let mut keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        look(&ports, &choice(""), &none());
        keys.send(&[0x90, 64, 100]);
        clock.set(40_000);
        let heard: Vec<_> = played.read(&block()).iter().map(|event| event.bytes).collect();
        assert_eq!(heard, [[0x80, 62, 0], [0x90, 64, 100]]);
    }

    /// Session open beside Signal, on the same keyboard.
    #[test]
    fn a_keyboard_is_heard_by_two_apps_at_once() {
        let computer = Computer::new();
        let mut keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        let clock = Clock::manual(0);
        let mut apps = ["Session", "Signal keys"].map(|client| {
            let ports = computer.stepped(client, clock.clone()).expect("ports");
            look(&ports, &choice(""), &none());
            let reader = ports.take_reader().expect("once");
            let events = Events::with_capacity(16);
            let clock = clock.clone();
            let struck = Arc::new(AtomicUsize::new(NONE));
            (
                ports,
                Played {
                    reader,
                    clock,
                    events,
                    struck,
                },
            )
        });
        keys.send(&[0x90, 60, 100]);
        clock.set(10_000);
        assert!(apps.iter_mut().all(|(_, played)| played.read(&block()).len() == 1));
    }

    #[test]
    fn one_asked_for_by_name_is_the_only_one() {
        let computer = Computer::new();
        let _keys = [
            computer.source("Stage 88", "Stage 88 MIDI 1"),
            computer.source("Little Keys", "Little Keys MIDI 1"),
        ];
        let ports = computer.stepped("Signal keys", Clock::manual(0)).expect("ports");
        let on = |ports: &MidiPorts| {
            let state = ports.listed();
            let on = state
                .ports
                .iter()
                .filter(|port| !port.is_virtual_keyboard() && state.input(&port.id).enabled);
            on.map(|port| port.name.clone()).collect::<Vec<_>>()
        };
        look(&ports, &choice(""), &none());
        assert_eq!(on(&ports).len(), 2);
        look(&ports, &choice("little"), &none());
        let left = on(&ports);
        assert!(left.len() == 1 && left[0].contains("Little"), "{left:?}");
    }
}
