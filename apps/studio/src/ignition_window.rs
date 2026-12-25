//! Ignition's window: the family's frame with Ignition's strip and pages
//! (`ignition-pages`), and what the app tells it: whether the lights go
//! out, and why not.

use app_shell::WindowId;
use dioxus::prelude::*;
use ignition_pages::shell::{IgnitionFrame, Output};

use crate::screen::{App, Screen, ScreenHandle};

/// How often the output is looked at again: an MCP call, a cable pulled or
/// a node gone changes it too.
const LOOK: std::time::Duration = std::time::Duration::from_millis(500);

/// What the outputs' status says of the room, in the strip's one word.
#[must_use]
pub fn output_of(status: Option<&dmx_out::OutputStatus>, blind: bool) -> Output {
    let Some(status) = status else {
        return if blind { Output::Blind } else { Output::Off };
    };
    if let Some(why) = status.errors.first() {
        return Output::Fault(why.clone());
    }
    if blind || status.blind {
        return Output::Blind;
    }
    if !status.enabled || status.universes.iter().all(|universe| universe.protocols.is_empty()) {
        return Output::Off;
    }
    Output::Live
}

fn output_now(screen: &Screen) -> (Output, Option<dmx_out::OutputStatus>) {
    let status = screen
        .read_action(actions::Action::DmxOutputRead(dmx_out::OutputRead::OutputStatus))
        .and_then(|value| serde_json::from_value(value).ok());
    let output = output_of(status.as_ref(), screen.dmx_blind());
    let outputs = || {
        let listed = screen.read_action(actions::Action::DmxOutputRead(dmx_out::OutputRead::ListOutputs))?;
        serde_json::from_value::<dmx_out::Outputs>(listed).ok()
    };
    if output == Output::Live && outputs().is_some_and(|outputs| stays_here(&outputs)) {
        return (Output::Off, status);
    }
    (output, status)
}

/// Whether nothing leaves this machine: what goes out is only what the 3D
/// stage beside it shows.
fn stays_here(outputs: &dmx_out::Outputs) -> bool {
    outputs.all().filter(|output| output.enabled).all(|output| {
        output.kinds.iter().all(|kind| match kind {
            dmx_out::OutputKind::Sacn(sacn) => !sacn.multicast && sacn.unicast.iter().all(|to| to.ip[0] == 127),
            _ => false,
        })
    })
}

/// Where the lights go out now and what each universe does, looked at
/// again twice a second.
pub fn use_output(screen: &Screen) -> (Signal<Output>, Signal<Option<dmx_out::OutputStatus>>) {
    let looking = screen.clone();
    let first = use_hook(|| output_now(&looking));
    let (mut output, mut wire) = (use_signal(|| first.0.clone()), use_signal(|| first.1.clone()));
    let screen = screen.clone();
    use_future(move || {
        let screen = screen.clone();
        async move {
            loop {
                futures_timer::Delay::new(LOOK).await;
                let (now, status) = output_now(&screen);
                if *output.peek() != now {
                    output.set(now);
                }
                if *wire.peek() != status {
                    wire.set(status);
                }
            }
        }
    });
    (output, wire)
}

/// How many looks "slowed" stays up after the last strobe that was.
const NOTE_LOOKS: u32 = 6;

/// What the strip says of the strobes a venue's ceiling slows, as the safety
/// read's counts grow.
#[derive(Default)]
struct StrobeNote {
    seen: Option<u64>,
    looks: u32,
    says: Option<String>,
}

impl StrobeNote {
    fn look(&mut self, safety: &lights::LightsSafety) -> Option<String> {
        // Kept with the show: one an agent pressed is on as the song opens
        // again, with nothing else on screen to say why it's dark.
        if safety.panic {
            return Some("Panic: lights off until clear_panic".to_owned());
        }
        if self.seen.replace(safety.slowed).is_some_and(|seen| safety.slowed > seen) {
            self.looks = NOTE_LOOKS;
            self.says = Some(match safety.slowed_to_hz {
                0 => "Strobe held open".to_owned(),
                hz => format!("Strobe slowed to {hz} Hz"),
            });
        } else if self.looks > 0 {
            self.looks -= 1;
        } else {
            self.says = None;
        }
        self.says.clone()
    }
}

/// The strip told when a strobe is slowed, looked at twice a second.
pub fn use_strobe_note(screen: &Screen) {
    let ignition_pages::shell::StripNote(mut says) = use_context_provider(|| ignition_pages::shell::StripNote(Signal::new(None)));
    let screen = screen.clone();
    use_future(move || {
        let screen = screen.clone();
        async move {
            let mut note = StrobeNote::default();
            loop {
                futures_timer::Delay::new(LOOK).await;
                let read = screen.read_action(actions::Action::LightsRead(lights::LightsRead::Safety));
                let safety = read.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default();
                let now = note.look(&safety);
                if *says.peek() != now {
                    says.set(now);
                }
            }
        }
    });
}

/// The room's lights held on the frame going out, or live again.
pub fn turn_output(screen: &Screen, mut output: Signal<Output>) {
    let on = !screen.dmx_blind();
    screen.run_action(actions::Action::DmxOutput(dmx_out::OutputAction::SetBlind { on }));
    output.set(output_now(screen).0);
}

/// Ignition's window inside the shell: its tabs in the title strip, its
/// strip and pages, and the app in it.
#[component]
pub fn IgnitionWindow(screen: ScreenHandle, title: String, window: WindowId, tabs: Element, over: Element) -> Element {
    let viewport: Option<app_shell::ui::ViewportSize> = try_use_context();
    let given: Option<crate::screen::WindowSize> = try_use_context();
    let size = use_memo(move || match (viewport, given) {
        (Some(app_shell::ui::ViewportSize(size)), _) => Some(size()),
        (None, Some(crate::screen::WindowSize(width, height))) => Some((f64::from(width), f64::from(height))),
        (None, None) => None,
    });
    rsx! {
        IgnitionFrame { title, window, size, tabs, over,
            status: rsx! { crate::screen::IgnitionStatus { screen } },
            App {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(enabled: bool, protocols: Vec<dmx_out::Protocol>, errors: Vec<String>) -> dmx_out::OutputStatus {
        dmx_out::OutputStatus {
            enabled,
            blind: false,
            universes: vec![dmx_out::UniverseStatus {
                universe: 1,
                protocols,
                sent: 0,
                usb: None,
            }],
            errors,
        }
    }

    #[test]
    fn a_slowed_strobe_is_said_while_it_is_and_a_little_after() {
        let mut note = StrobeNote::default();
        let mut look = |slowed, slowed_to_hz| {
            note.look(&lights::LightsSafety {
                slowed,
                slowed_to_hz,
                ..lights::LightsSafety::default()
            })
        };
        assert_eq!(look(40, 3), None, "one before the window opened");
        assert_eq!(look(60, 3).as_deref(), Some("Strobe slowed to 3 Hz"));
        for _ in 0..NOTE_LOOKS {
            assert!(look(60, 3).is_some());
        }
        assert_eq!(look(60, 3), None);
        assert_eq!(look(61, 0).as_deref(), Some("Strobe held open"));
    }

    #[test]
    fn a_panic_is_said_while_it_is_on() {
        let mut note = StrobeNote::default();
        let mut look = |panic| {
            note.look(&lights::LightsSafety {
                panic,
                ..lights::LightsSafety::default()
            })
        };
        assert_eq!(look(false), None);
        assert!(look(true).is_some_and(|says| says.starts_with("Panic")));
        assert_eq!(look(false), None);
    }

    #[test]
    fn a_fault_shows_over_everything_else() {
        let broken = status(true, Vec::new(), vec!["the node is gone".to_owned()]);
        assert_eq!(output_of(Some(&broken), true), Output::Fault("the node is gone".to_owned()));
    }

    #[test]
    fn what_only_the_3d_stage_is_sent_stays_here() {
        let sacn = |ips: &[[u8; 4]]| {
            dmx_out::OutputKind::Sacn(dmx_out::Sacn {
                multicast: false,
                unicast: ips.iter().map(|ip| dmx_out::Destination { ip: *ip, port: 5568 }).collect(),
                ..dmx_out::Sacn::default()
            })
        };
        let out = |kinds: Vec<dmx_out::OutputKind>| {
            let output = dmx_out::Output {
                universe: 1,
                enabled: true,
                kinds,
                max_hz: 40.0,
                keepalive_hz: 1.0,
            };
            dmx_out::Outputs::default()
                .apply(&dmx_out::OutputAction::AddOutput { output })
                .unwrap()
        };
        assert!(stays_here(&out(vec![sacn(&[[127, 0, 0, 1]])])));
        assert!(!stays_here(&out(vec![sacn(&[[127, 0, 0, 1], [10, 0, 0, 7]])])));
        let usb = dmx_out::Usb::new(dmx_out::UsbDevice::Serial("A10K".into()));
        assert!(!stays_here(&out(vec![dmx_out::OutputKind::Usb(usb)])));
    }

    #[test]
    fn nothing_going_out_is_not_called_live() {
        assert_eq!(output_of(None, false), Output::Off);
        assert_eq!(output_of(Some(&status(false, Vec::new(), Vec::new())), false), Output::Off);
        assert_eq!(
            output_of(Some(&status(true, Vec::new(), Vec::new())), false),
            Output::Off,
            "no universe has a way out"
        );
        assert_eq!(output_of(Some(&dmx_out::OutputStatus::default()), true), Output::Blind);
    }
}
