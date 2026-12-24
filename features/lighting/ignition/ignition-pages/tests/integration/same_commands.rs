//! Every control of the pages these replaced still asks the lights the
//! same: the old page and the new one, side by side on the same made-up
//! show, pressed the same way, must ask the same and leave the busk the
//! same.

use dioxus::prelude::VirtualDom;
use headless_window::Headless;

use crate::made_up::{Asked, MadeUp, MadeUpProps, Standing, State};

/// One thing a hand does.
#[derive(Clone, Copy)]
enum Do {
    Tap(&'static str),
    /// Held this long, ms.
    Hold(&'static str, u64),
    /// Dragged this far from its middle, let go there.
    Drag(&'static str, f32, f32),
}
use Do::{Drag, Hold, Tap};

struct Page {
    window: Headless,
    asked: Asked,
    standing: Standing,
    now: f64,
}

impl Page {
    fn open(words: &str) -> Page {
        // Tall enough that nothing a page lists is scrolled out of sight.
        let size = (402, 2600);
        let state = State { size, words: words.to_owned() };
        let vdom = VirtualDom::new_with_props(MadeUp, MadeUpProps { state });
        let (asked, standing) = (Asked::default(), Standing::default());
        vdom.provide_root_context(asked.clone());
        vdom.provide_root_context(standing.clone());
        let mut window = Headless::new(vdom, size, 0.0);
        window.settle(100.0);
        Page { window, asked, standing, now: 100.0 }
    }

    fn settle(&mut self) {
        self.now += 50.0;
        self.window.settle(self.now);
    }

    fn does(&mut self, act: Do) {
        let (Tap(selector) | Hold(selector, _) | Drag(selector, ..)) = act;
        let at = self.window.middle(&selector.replace('~', "\u{a0}")).unwrap_or_else(|| {
            let marks = self.window.tree().elements.iter().flat_map(|e| e.attrs.clone()).filter(|(name, _)| selector.contains(name.as_str())).map(|(_, value)| value).collect::<Vec<_>>();
            panic!("nothing at {selector}, of {marks:?}")
        });
        self.now += 20.0;
        self.window.down(at, self.now);
        self.settle();
        let mut last = at;
        match act {
            Tap(_) => {}
            // A guarded key's timer is the clock's.
            Hold(_, ms) => {
                std::thread::sleep(std::time::Duration::from_millis(ms + 60));
                self.settle();
            }
            Drag(_, dx, dy) => {
                for step in 1..=8 {
                    let t = step as f32 / 8.0;
                    last.0 = at.0 + dx * t;
                    last.1 = at.1 + dy * t;
                    self.now += 10.0;
                    self.window.move_to(last, true, self.now);
                }
                self.settle();
            }
        }
        self.window.up(last, self.now);
        self.settle();
    }
}

/// `words` with its moments (when it was pressed, in the clock's
/// milliseconds) taken out.
fn timeless(words: &str) -> String {
    let mut out = String::new();
    let mut number = String::new();
    for each in words.chars().chain(std::iter::once(' ')) {
        if each.is_ascii_digit() || (each == '.' && !number.is_empty()) {
            number.push(each);
            continue;
        }
        out.push_str(if number.parse::<f64>().is_ok_and(|at| at > 1e9) { "_" } else { &number });
        number.clear();
        out.push(each);
    }
    out.trim_end().to_owned()
}

/// A control, and how each page is pressed for it.
struct Control {
    name: &'static str,
    /// The made-up show's state words.
    state: &'static str,
    old: &'static [Do],
    new: &'static [Do],
}

const fn same(name: &'static str, state: &'static str, both: &'static [Do]) -> Control {
    Control { name, state, old: both, new: both }
}

const fn moved(name: &'static str, state: &'static str, old: &'static [Do], new: &'static [Do]) -> Control {
    Control { name, state, old, new }
}

const HOLD: u64 = 450;
const BADGE: u64 = 500;
const RESET: u64 = 600;

/// The live page's controls.
const LIVE: &[Control] = &[
    same("GO", "queued", &[Tap("[data-console-press=go]")]),
    same("GO, nothing queued", "", &[Tap("[data-console-press=go]")]),
    same("Back", "queued", &[Tap("[data-console-press=back]")]),
    same("GO, then Back", "queued", &[Tap("[data-console-press=go]"), Tap("[data-console-press=back]")]),
    same("Auto", "", &[Tap("[data-console-press=auto]")]),
    same("GO on Auto", "auto", &[Tap("[data-console-press=go]")]),
    same("Hit", "", &[Tap("[data-console-act=HIT]")]),
    same("Hit, held", "", &[Hold("[data-console-act=HIT]", 500)]),
    same("Build", "", &[Tap("[data-console-act=BUILD]")]),
    same("Fill", "", &[Tap("[data-console-act=FILL]")]),
    same("Stop", "", &[Tap("[data-console-act=STOP]")]),
    same("Stop groove", "", &[Tap("[data-console-act=STOP~GROOVE]")]),
    same("Ending", "", &[Tap("[data-console-act=ENDING]")]),
    same("Build, slid up a little", "", &[Drag("[data-console-act=BUILD]", 0.0, -30.0)]),
    same("Tap", "", &[Tap("[data-console-press=tap]"), Tap("[data-console-press=tap]")]),
    same("Half", "", &[Tap("[data-console-press=half]")]),
    same("Double", "", &[Tap("[data-console-press=double]")]),
    same("Downbeat", "", &[Tap("[data-console-press=downbeat]")]),
    same("Meter", "", &[Tap("[data-console-press=meter]")]),
    same("Talking", "", &[Tap("[data-console-press=talking]")]),
    same("Walk-in", "", &[Hold("[data-console-hold=Walk-in]", HOLD)]),
    same("Blue Out", "", &[Hold("[data-console-hold=Blue~Out]", HOLD)]),
    same("The view's badge, tapped", "", &[Tap("[data-console-press=badge]")]),
    same("The view's badge, held", "", &[Hold("[data-console-press=badge]", BADGE)]),
    same("The view's badge, held twice", "", &[Hold("[data-console-press=badge]", BADGE), Hold("[data-console-press=badge]", BADGE)]),
    same("Next look", "", &[Tap("[data-console-press=look]")]),
    same("Next colour", "", &[Tap("[data-console-press=colour]")]),
    same("Build's controls: latch", "", &[Tap("[data-console-sel=BUILD]"), Tap("[data-console-press=latch]"), Tap("[data-console-act=BUILD]")]),
    same("Build's controls: latched off", "", &[Tap("[data-console-sel=BUILD]"), Tap("[data-console-press=latch]"), Tap("[data-console-act=BUILD]"), Tap("[data-console-press=latch]")]),
    same("Build's controls: the next effect", "", &[Tap("[data-console-sel=BUILD]"), Tap("[data-console-pick=1]"), Tap("[data-console-act=BUILD]")]),
    same("Build's controls: the effect before", "", &[Tap("[data-console-sel=BUILD]"), Tap("[data-console-pick=-1]"), Tap("[data-console-act=BUILD]")]),
    same("Build's controls: back to random", "", &[Tap("[data-console-sel=BUILD]"), Tap("[data-console-pick=1]"), Tap("[data-console-pick=0]"), Tap("[data-console-act=BUILD]")]),
    moved("Build's controls: 4 bars", "", &[Tap("[data-console-sel=BUILD]"), Tap("[data-console-second=4]"), Tap("[data-console-act=BUILD]")], &[Tap("[data-console-sel=BUILD]"), Tap("[data-seg-option=4]"), Tap("[data-console-act=BUILD]")]),
    same("Fill's controls: the next effect", "", &[Tap("[data-console-sel=FILL]"), Tap("[data-console-pick=1]"), Tap("[data-console-act=FILL]")]),
    same("Stop's controls: the next effect", "", &[Tap("[data-console-sel=STOP]"), Tap("[data-console-pick=1]"), Tap("[data-console-act=STOP]")]),
    same("Ending's controls: the next effect", "", &[Tap("[data-console-sel=ENDING]"), Tap("[data-console-pick=1]"), Tap("[data-console-act=ENDING]")]),
    moved("Ending's controls: no crash", "", &[Tap("[data-console-sel=ENDING]"), Tap("[data-console-second=Off]"), Tap("[data-console-act=ENDING]")], &[Tap("[data-console-sel=ENDING]"), Tap("[data-seg-option=Off]"), Tap("[data-console-act=ENDING]")]),
    same("Hit's controls: a hit picked", "", &[Tap("[data-console-sel=HIT]"), Tap("[data-console-hit=Chase]"), Tap("[data-console-press=close]"), Tap("[data-console-act=HIT]")]),
    moved("More: song cues", "", &[Tap("[data-console-press=masters]"), Tap("[data-console-cues=Hits]")], &[Tap("[data-console-press=masters]"), Tap("[data-seg=cues] [data-seg-option=Hits]")]),
    same("More: back to song", "", &[Tap("[data-console-press=masters]"), Tap("[data-console-press=back-to-song]")]),
    same("More: masters reset", "", &[Tap("[data-console-press=masters]"), Hold("[data-console-press=reset]", RESET)]),
];

/// The show's, the looks', the colours', the groups' and the effects'.
const PAGES: &[Control] = &[
    same("A cue tapped", "tab=show,at=40,show", &[Tap("[data-ignition-cue=3]")]),
    same("Take over", "tab=show,at=40,show", &[Tap("[data-ignition-press=take-over]")]),
    same("Another show", "tab=show,at=40,show", &[Tap("[data-ignition-press=shows]"), Tap("[data-ignition-show=Acoustic]")]),
    same("No show", "tab=show,at=40,show", &[Tap("[data-ignition-press=shows]"), Tap("[data-ignition-show=]")]),
    moved("Cue list: GO", "tab=show,at=40,show", &[Tap("[data-ignition-press=cues]"), Tap("[data-ignition-press=go]")], &[Tap("[data-seg-option=Cue~list]"), Tap("[data-ignition-press=go]")]),
    moved("Cue list: GO, GO, Back", "tab=show,at=40,show", &[Tap("[data-ignition-press=cues]"), Tap("[data-ignition-press=go]"), Tap("[data-ignition-press=go]"), Tap("[data-ignition-press=back]")], &[Tap("[data-seg-option=Cue~list]"), Tap("[data-ignition-press=go]"), Tap("[data-ignition-press=go]"), Tap("[data-ignition-press=back]")]),
    same("A look", "tab=looks", &[Tap("[data-look=Driving~Chorus]")]),
    same("A look, queued", "tab=looks,queued", &[Tap("[data-look=Driving~Chorus]")]),
    same("A new look", "tab=looks", &[Tap("[data-look-press=new]")]),
    same("A colour", "tab=colours", &[Tap("[data-colour-preset=Neon]")]),
    moved("A group's level", "tab=groups", &[Tap("[data-macro-group=Front~wash]"), Tap("[data-macro-group=Band~key]"), Tap("[data-macro-entry=50]")], &[Tap("[data-desk-pick=none]"), Tap("[data-desk-group=Band~key]"), Tap("[data-desk-entry=50]")]),
    moved("Two groups' colour", "tab=groups", &[Tap("[data-macro-group=Front~wash]"), Tap("[data-macro-group=Band~key]"), Tap("[data-macro-group=Side~L]"), Tap("[data-macro-entry=Red]")], &[Tap("[data-desk-pick=none]"), Tap("[data-desk-group=Band~key]"), Tap("[data-desk-group=Side~L]"), Tap("[data-seg=family] [data-seg-option=Colour]"), Tap("[data-desk-entry=Red]")]),
    moved("A group's level, queued", "tab=groups,queued", &[Tap("[data-macro-group=Front~wash]"), Tap("[data-macro-group=Band~key]"), Tap("[data-macro-entry=50]")], &[Tap("[data-desk-pick=none]"), Tap("[data-desk-group=Band~key]"), Tap("[data-desk-entry=50]")]),
    moved("An effect", "tab=fx", &[Tap("[data-desk-pick=none]"), Tap("[data-desk-group=Band~key]"), Tap("[data-desk-entry=Chase]")], &[Tap("[data-desk-press=pick]"), Tap("[data-desk-pick=none]"), Tap("[data-desk-group=Band~key]"), Tap("[data-desk-press=pick]"), Tap("[data-desk-entry=Chase]")]),
    moved("An effect stopped", "tab=fx", &[Tap("[data-fx-stop=Front~wash]")], &[Tap("[data-seg=fx] [data-seg-option=Running~5]"), Tap("[data-fx-stop=Front~wash]")]),
    moved("An effect of the library", "tab=fx", &[Tap("[data-desk-pick=none]"), Tap("[data-desk-group=Band~key]"), Tap("[data-fx-source=library]"), Tap("[data-fx-effect=Chase]")], &[Tap("[data-desk-press=pick]"), Tap("[data-desk-pick=none]"), Tap("[data-desk-group=Band~key]"), Tap("[data-desk-press=pick]"), Tap("[data-seg-option=Library]"), Tap("[data-fx-effect=Chase]")]),
    moved("The view, from the looks", "tab=looks", &[Hold("[data-live-press=badge]", BADGE)], &[Hold("[data-console-press=badge]", BADGE)]),
    same("What waits, sent from the looks", "tab=looks,queued", &[Tap("[data-look=Driving~Chorus]"), Tap("[data-live-press=status-go]")]),
    same("What waits, dropped from the effects", "tab=fx,queued", &[Tap("[data-live-press=discard]")]),
    same("Everything given back", "tab=rig", &[Tap("[data-desk-press=release-all]")]),
    same("The rig read again", "tab=rig", &[Tap("[data-desk-press=refresh]")]),
    moved("A fixture moved", "tab=rig", &[Tap("[data-rig-part=addresses]"), Tap("[data-address-universe=2]"), Tap("[data-address-fixture=302]"), Tap("[data-address-press=next-free]"), Tap("[data-address-press=set]")], &[Tap("[data-seg-option=Addresses]"), Tap("[data-address-universe=2]"), Tap("[data-address-fixture=302]"), Tap("[data-address-press=next-free]"), Tap("[data-address-press=set]")]),
];

/// What a page's Energy says after `acts`, 0 to 1.
fn energy(acts: &[Do]) -> f32 {
    let (_, standing) = pressed("", acts).expect("it's pressed");
    let line = standing.lines().find(|line| line.starts_with("    energy: ")).expect("the busk has an energy");
    line.trim().trim_start_matches("energy: ").trim_end_matches(',').parse().expect("a number")
}

const ENERGY: &str = "[data-console-fader=energy]";

#[test]
fn energy_follows_the_finger_and_a_double_tap_puts_it_back() {
    let up = energy(&[Drag(ENERGY, 0.0, -200.0)]);
    assert!(up > 0.55, "{up}");
    // Two quick drags are two drags, never the double press.
    let twice = energy(&[Drag(ENERGY, 0.0, -200.0), Drag(ENERGY, 0.0, -200.0)]);
    assert!((twice - 0.5 - 2.0 * (up - 0.5)).abs() < 0.02, "{twice} after {up}");
    assert!((energy(&[Drag(ENERGY, 0.0, -200.0), Tap(ENERGY)]) - up).abs() < 1e-3);
    assert!((energy(&[Drag(ENERGY, 0.0, -200.0), Tap(ENERGY), Tap(ENERGY)]) - 0.5).abs() < 1e-3);
}

/// New here: slid up far enough and let go, a pad goes on by itself; the
/// next press stops it.
#[test]
fn a_pad_slid_up_goes_on_until_its_next_press() {
    let slide = Drag("[data-console-act=BUILD]", 0.0, -90.0);
    let (asked, _) = pressed("", &[slide]).expect("it's pressed");
    assert!(asked.contains("Build {") && !asked.contains("BuildEnd"), "{asked}");
    let (asked, _) = pressed("", &[slide, Tap("[data-console-act=BUILD]")]).expect("it's pressed");
    assert_eq!(asked.matches("BuildEnd").count(), 1, "{asked}");
}

/// A key drawn as off does nothing, though Blitz still sends it the press.
#[test]
fn a_key_drawn_as_off_asks_nothing() {
    let off: &[(&str, &[Do])] = &[
        ("", &[Tap("[data-console-press=back]")]),
        ("", &[Tap("[data-console-press=masters]"), Tap("[data-console-press=reroll]")]),
        ("tab=show,at=0,show", &[Tap("[data-seg-option=Cue~list]"), Tap("[data-ignition-press=back]")]),
        ("tab=groups", &[Tap("[data-desk-press=lock]"), Tap("[data-desk-press=release]")]),
        ("tab=looks", &[Tap("[data-look-press=edit]"), Tap("[data-look=Blue~Out]"), Tap("[data-look-press=step-remove]")]),
        ("tab=rig", &[Tap("[data-seg-option=Addresses]"), Tap("[data-address-fixture=101]"), Tap("[data-address-press=set]")]),
    ];
    for (state, acts) in off {
        let (asked, _) = pressed(state, acts).expect("it's pressed");
        assert_eq!(asked, "", "{state} {}", acts.len());
    }
}

#[test]
fn the_other_pages_ask_what_they_asked() {
    all_the_same(PAGES);
}

#[test]
fn the_live_page_asks_what_the_console_asked() {
    all_the_same(LIVE);
}

fn pressed(state: &str, acts: &[Do]) -> Result<(String, String), String> {
    let page = std::panic::catch_unwind(|| {
        let mut page = Page::open(state);
        page.asked.borrow_mut().clear();
        for act in acts {
            page.does(*act);
        }
        (timeless(&page.asked.borrow().join("\n")), timeless(&page.standing.0.borrow()))
    });
    page.map_err(|why| why.downcast_ref::<String>().cloned().unwrap_or_else(|| "it stopped".to_owned()))
}

/// Presses every control on both pages; everything that differs is told
/// at once.
fn all_the_same(controls: &[Control]) {
    let mut wrong = Vec::new();
    let mut idle_controls = Vec::new();
    for control in controls {
        let old = pressed(&format!("old,{}", control.state), control.old);
        let new = pressed(control.state, control.new);
        match (old, new) {
            (Ok(old), Ok(new)) if old == new => {
                let idle = new.0.is_empty() && new.1 == pressed(control.state, &[]).expect("it opens").1;
                if idle {
                    idle_controls.push(control.name);
                }
            }
            (Ok(old), Ok(new)) => {
                let lines: Vec<String> = old.1.lines().zip(new.1.lines()).filter(|(a, b)| a != b).map(|(a, b)| format!("    {} / {}", a.trim(), b.trim())).collect();
                wrong.push(format!("{}\n  old asked {}\n  new asked {}\n{}", control.name, old.0, new.0, lines.join("\n")));
            }
            (old, new) => wrong.push(format!("{}\n  old {:?}\n  new {:?}", control.name, old.err(), new.err())),
        }
    }
    println!("did nothing on either: {idle_controls:?}");
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), controls.len(), wrong.join("\n"));
}
