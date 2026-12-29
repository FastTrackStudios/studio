//! The keyboards the rigs are played from: MIDI ports opened as they're
//! plugged in and heard on the sound card's own thread, each message at
//! its frame, so a chord sounds as it was played. A keyboard pulled out
//! lets go of its keys; one put back is heard again. Other apps go on
//! hearing it: ALSA and CoreMIDI share a port.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};
use std::thread::JoinHandle;
use std::time::Duration;

use midi::MidiEvent;
use midi_device::{Direction, MidiDevice as _, MidiDeviceAction, MidiDeviceError, PortInfo};
use midi_ports::{Clock, InputReader, MidiPorts};
use processor::Events;
use signal_performance::KeyboardsHeard;
use time::Block;

/// How often the ports are looked through for a keyboard.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// No input: nothing was played since the last look.
const NONE: usize = usize::MAX;

/// Words in the names of ports that aren't keys: a control surface's, and
/// the one beside a keyboard's own that its pads and knobs steer a DAW on.
/// Their buttons and faders send notes and bends too.
const STEERING: [&str; 6] = ["x-touch", "mackie", "mcu", "hui", "daw", "control"];

/// Which MIDI inputs the rigs are played from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// Part of the port's name, any case. Empty: every device plugged in
    /// but the foot controllers and what steers a DAW.
    pub keyboard: String,
    /// Part of the name of each port a foot controller is on.
    pub feet: Vec<String>,
}

impl Choice {
    /// Whether `port` is played from. Another app's port and the system's
    /// own echo are only when they're asked for by name.
    fn takes(&self, port: &PortInfo) -> bool {
        let name = port.name.to_lowercase();
        let named = |wanted: &str| !wanted.trim().is_empty() && name.contains(&wanted.trim().to_lowercase());
        let chosen = if self.keyboard.trim().is_empty() {
            let mut words = name.split(|letter: char| !letter.is_alphanumeric() && letter != '-');
            let steers = words.any(|word| STEERING.contains(&word));
            !steers && !self.feet.iter().any(|foot| named(foot)) && !port.virtual_port && !name.contains("midi through")
        } else {
            named(&self.keyboard)
        };
        port.direction == Direction::Input && !port.is_virtual_keyboard() && chosen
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
        *self.choice.lock().unwrap_or_else(PoisonError::into_inner) = choice;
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
    for port in listed.ports.iter().filter(|port| port.direction == Direction::Input) {
        let enabled = choice.takes(port);
        if port.is_virtual_keyboard() || listed.input(&port.id).enabled == enabled {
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
    let inputs = || listed.ports.iter().filter(|port| port.direction == Direction::Input);
    let is_open = |port: &&PortInfo| listed.input(&port.id).enabled && ports.input_slot(&port.id).is_some();
    let heard = inputs().filter(|port| choice.takes(port)).filter(is_open);
    let heard: Vec<String> = heard.map(|port| port.name.clone()).collect();
    // One no longer chosen is still there: it isn't gone.
    let is_gone = |name: &&String| !inputs().any(|port| port.name == **name);
    let mut gone: Vec<String> = before.gone.iter().chain(&before.heard).filter(is_gone).cloned().collect();
    let mut playing = before.playing.clone();
    if choice.keyboard != before.wanted {
        gone.clear();
        playing = None;
    }
    KeyboardsHeard {
        heard,
        playing,
        gone,
        wanted: choice.keyboard.clone(),
    }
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
        assert_eq!((both.heard.len(), both.gone.len()), (2, 0), "{both:?}");
        drop(keys);
        let one = look(&ports, &choice(""), &both);
        assert_eq!((one.heard.len(), one.gone.len()), (1, 1), "{one:?}");
        assert!(one.gone[0].contains("Stage 88"));
        let still = look(&ports, &choice(""), &one);
        assert_eq!(still, one, "said until it's back");
        let _keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        assert_eq!(look(&ports, &choice(""), &still).gone, Vec::<String>::new());
        let chosen = look(&ports, &choice("stage"), &both);
        assert_eq!((chosen.heard.len(), chosen.gone.len()), (1, 0), "{chosen:?}");
        assert_eq!(chosen.wanted, "stage");
    }

    #[test]
    fn what_steers_a_daw_is_not_played_unless_its_named() {
        let port = |name: &str| PortInfo::input(name, name);
        for name in [
            "Launchkey Mini MK4 37 MIDI In",
            "mioXM DIN 1",
            "Komplete Kontrol S88",
            "Midi Dawn 61",
        ] {
            assert!(choice("").takes(&port(name)), "{name}");
        }
        for name in [
            "X-Touch X-TOUCH_INT",
            "Launchkey Mini MK4 37 DAW In",
            "mioXM Control",
            "MCU Pro USB",
            "Foot Controller MIDI 1",
        ] {
            assert!(!choice("").takes(&port(name)), "{name}");
        }
        assert!(choice("daw in").takes(&port("Launchkey Mini MK4 37 DAW In")));
    }

    /// An interface with many sockets beside the keyboard.
    #[test]
    fn a_keyboard_after_twenty_other_ports_is_heard_too() {
        let computer = Computer::new();
        let _sockets: Vec<_> = (1..=20).map(|n| computer.source("Sockets", &format!("Sockets DIN {n}"))).collect();
        let _keys = computer.source("Stage 88", "Stage 88 MIDI 1");
        let ports = computer.stepped("Signal keys", Clock::manual(0)).expect("ports");
        let heard = look(&ports, &choice(""), &none()).heard;
        assert_eq!(heard.len(), 21, "{heard:?}");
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
