//! Every control asks the lights what it asked before the pages were
//! redrawn, and leaves the busk the same: what each asked and changed is
//! recorded in `commands.txt`.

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
        let state = State {
            size,
            words: words.to_owned(),
        };
        let vdom = VirtualDom::new_with_props(MadeUp, MadeUpProps { state });
        let (asked, standing) = (Asked::default(), Standing::default());
        vdom.provide_root_context(asked.clone());
        vdom.provide_root_context(standing.clone());
        let mut window = Headless::new(vdom, size, 0.0);
        window.settle(100.0);
        Page {
            window,
            asked,
            standing,
            now: 100.0,
        }
    }

    fn settle(&mut self) {
        self.now += 50.0;
        self.window.settle(self.now);
    }

    fn does(&mut self, act: Do) {
        let (Tap(selector) | Hold(selector, _) | Drag(selector, ..)) = act;
        let at = self.window.middle(&selector.replace('~', "\u{a0}")).unwrap_or_else(|| {
            let marks = self
                .window
                .tree()
                .elements
                .iter()
                .flat_map(|e| e.attrs.clone())
                .filter(|(name, _)| selector.contains(name.as_str()))
                .map(|(_, value)| value)
                .collect::<Vec<_>>();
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
        out.push_str(if number.parse::<f64>().is_ok_and(|at| at > 1e9) {
            "_"
        } else {
            &number
        });
        number.clear();
        out.push(each);
    }
    out.trim_end().to_owned()
}

/// A control, and how it's pressed.
struct Control {
    name: &'static str,
    /// The made-up show's state words.
    state: &'static str,
    acts: &'static [Do],
}

const fn control(name: &'static str, state: &'static str, acts: &'static [Do]) -> Control {
    Control { name, state, acts }
}

const HOLD: u64 = 450;
const BADGE: u64 = 500;
const RESET: u64 = 600;

/// The live page's controls.
const LIVE: &[Control] = &[
    control("GO", "queued", &[Tap("[data-console-press=go]")]),
    control("GO, nothing queued", "", &[Tap("[data-console-press=go]")]),
    control("Back", "queued", &[Tap("[data-console-press=back]")]),
    control(
        "GO, then Back",
        "queued",
        &[Tap("[data-console-press=go]"), Tap("[data-console-press=back]")],
    ),
    control("Auto", "", &[Tap("[data-console-press=auto]")]),
    control("GO on Auto", "auto", &[Tap("[data-console-press=go]")]),
    control("Hit", "", &[Tap("[data-console-act=HIT]")]),
    control("Hit, held", "", &[Hold("[data-console-act=HIT]", 500)]),
    control("Build", "", &[Tap("[data-console-act=BUILD]")]),
    control("Fill", "", &[Tap("[data-console-act=FILL]")]),
    control("Stop", "", &[Tap("[data-console-act=STOP]")]),
    control("Stop groove", "", &[Tap("[data-console-act=STOP~GROOVE]")]),
    control("Ending", "", &[Tap("[data-console-act=ENDING]")]),
    control("Build, slid up a little", "", &[Drag("[data-console-act=BUILD]", 0.0, -30.0)]),
    control("Tap", "", &[Tap("[data-console-press=tap]"), Tap("[data-console-press=tap]")]),
    control("Half", "", &[Tap("[data-console-press=half]")]),
    control("Double", "", &[Tap("[data-console-press=double]")]),
    control("Downbeat", "", &[Tap("[data-console-press=downbeat]")]),
    control("Meter", "", &[Tap("[data-console-press=meter]")]),
    control("Talking", "", &[Tap("[data-console-press=talking]")]),
    control("Walk-in", "", &[Hold("[data-console-hold=Walk-in]", HOLD)]),
    control("Blue Out", "", &[Hold("[data-console-hold=Blue~Out]", HOLD)]),
    control("The view's badge, tapped", "", &[Tap("[data-console-press=badge]")]),
    control("The view's badge, held", "", &[Hold("[data-console-press=badge]", BADGE)]),
    control(
        "The view's badge, held twice",
        "",
        &[Hold("[data-console-press=badge]", BADGE), Hold("[data-console-press=badge]", BADGE)],
    ),
    control("Next look", "", &[Tap("[data-console-press=look]")]),
    control("Next colour", "", &[Tap("[data-console-press=colour]")]),
    control(
        "Build's controls: latch",
        "",
        &[
            Tap("[data-console-sel=BUILD]"),
            Tap("[data-console-press=latch]"),
            Tap("[data-console-act=BUILD]"),
        ],
    ),
    control(
        "Build's controls: latched off",
        "",
        &[
            Tap("[data-console-sel=BUILD]"),
            Tap("[data-console-press=latch]"),
            Tap("[data-console-act=BUILD]"),
            Tap("[data-console-press=latch]"),
        ],
    ),
    control(
        "Build's controls: the next effect",
        "",
        &[
            Tap("[data-console-sel=BUILD]"),
            Tap("[data-console-pick=1]"),
            Tap("[data-console-act=BUILD]"),
        ],
    ),
    control(
        "Build's controls: the effect before",
        "",
        &[
            Tap("[data-console-sel=BUILD]"),
            Tap("[data-console-pick=-1]"),
            Tap("[data-console-act=BUILD]"),
        ],
    ),
    control(
        "Build's controls: back to random",
        "",
        &[
            Tap("[data-console-sel=BUILD]"),
            Tap("[data-console-pick=1]"),
            Tap("[data-console-pick=0]"),
            Tap("[data-console-act=BUILD]"),
        ],
    ),
    control(
        "Build's controls: 4 bars",
        "",
        &[
            Tap("[data-console-sel=BUILD]"),
            Tap("[data-seg-option=4]"),
            Tap("[data-console-act=BUILD]"),
        ],
    ),
    control(
        "Fill's controls: the next effect",
        "",
        &[
            Tap("[data-console-sel=FILL]"),
            Tap("[data-console-pick=1]"),
            Tap("[data-console-act=FILL]"),
        ],
    ),
    control(
        "Stop's controls: the next effect",
        "",
        &[
            Tap("[data-console-sel=STOP]"),
            Tap("[data-console-pick=1]"),
            Tap("[data-console-act=STOP]"),
        ],
    ),
    control(
        "Ending's controls: the next effect",
        "",
        &[
            Tap("[data-console-sel=ENDING]"),
            Tap("[data-console-pick=1]"),
            Tap("[data-console-act=ENDING]"),
        ],
    ),
    control(
        "Ending's controls: no crash",
        "",
        &[
            Tap("[data-console-sel=ENDING]"),
            Tap("[data-seg-option=Off]"),
            Tap("[data-console-act=ENDING]"),
        ],
    ),
    control(
        "Hit's controls: a hit picked",
        "",
        &[
            Tap("[data-console-sel=HIT]"),
            Tap("[data-console-hit=Chase]"),
            Tap("[data-console-press=close]"),
            Tap("[data-console-act=HIT]"),
        ],
    ),
    control(
        "More: song cues",
        "",
        &[Tap("[data-console-press=masters]"), Tap("[data-seg=cues] [data-seg-option=Hits]")],
    ),
    control(
        "More: back to song",
        "",
        &[Tap("[data-console-press=masters]"), Tap("[data-console-press=back-to-song]")],
    ),
    control(
        "More: masters reset",
        "",
        &[Tap("[data-console-press=masters]"), Hold("[data-console-press=reset]", RESET)],
    ),
];

/// The show's, the looks', the colours', the groups' and the effects'.
const PAGES: &[Control] = &[
    control("A cue tapped", "tab=show,at=40,show", &[Tap("[data-ignition-cue=3]")]),
    control("Take over", "tab=show,at=40,show", &[Tap("[data-ignition-press=take-over]")]),
    control(
        "Another show",
        "tab=show,at=40,show",
        &[Tap("[data-ignition-press=shows]"), Tap("[data-ignition-show=Acoustic]")],
    ),
    control(
        "No show",
        "tab=show,at=40,show",
        &[Tap("[data-ignition-press=shows]"), Tap("[data-ignition-show=]")],
    ),
    control(
        "Cue list: GO",
        "tab=show,at=40,show",
        &[Tap("[data-seg-option=Cue~list]"), Tap("[data-ignition-press=go]")],
    ),
    control(
        "Cue list: GO, GO, Back",
        "tab=show,at=40,show",
        &[
            Tap("[data-seg-option=Cue~list]"),
            Tap("[data-ignition-press=go]"),
            Tap("[data-ignition-press=go]"),
            Tap("[data-ignition-press=back]"),
        ],
    ),
    control("A look", "tab=looks", &[Tap("[data-look=Driving~Chorus]")]),
    control("A look, queued", "tab=looks,queued", &[Tap("[data-look=Driving~Chorus]")]),
    control("A new look", "tab=looks", &[Tap("[data-look-press=new]")]),
    control("A colour", "tab=colours", &[Tap("[data-colour-preset=Neon]")]),
    control(
        "A group's level",
        "tab=groups",
        &[
            Tap("[data-desk-pick=none]"),
            Tap("[data-desk-group=Band~key]"),
            Tap("[data-desk-entry=50]"),
        ],
    ),
    control(
        "Two groups' colour",
        "tab=groups",
        &[
            Tap("[data-desk-pick=none]"),
            Tap("[data-desk-group=Band~key]"),
            Tap("[data-desk-group=Side~L]"),
            Tap("[data-seg=family] [data-seg-option=Colour]"),
            Tap("[data-desk-entry=Red]"),
        ],
    ),
    control(
        "A group's level, queued",
        "tab=groups,queued",
        &[
            Tap("[data-desk-pick=none]"),
            Tap("[data-desk-group=Band~key]"),
            Tap("[data-desk-entry=50]"),
        ],
    ),
    control(
        "An effect",
        "tab=fx",
        &[
            Tap("[data-desk-press=pick]"),
            Tap("[data-desk-pick=none]"),
            Tap("[data-desk-group=Band~key]"),
            Tap("[data-desk-press=pick]"),
            Tap("[data-desk-entry=Chase]"),
        ],
    ),
    control(
        "An effect stopped",
        "tab=fx",
        &[Tap("[data-seg=fx] [data-seg-option=Running~5]"), Tap("[data-fx-stop=Front~wash]")],
    ),
    control(
        "An effect of the library",
        "tab=fx",
        &[
            Tap("[data-desk-press=pick]"),
            Tap("[data-desk-pick=none]"),
            Tap("[data-desk-group=Band~key]"),
            Tap("[data-desk-press=pick]"),
            Tap("[data-seg-option=Library]"),
            Tap("[data-fx-effect=Chase]"),
        ],
    ),
    control(
        "The view, from the looks",
        "tab=looks",
        &[Hold("[data-console-press=badge]", BADGE)],
    ),
    control(
        "What waits, sent from the looks",
        "tab=looks,queued",
        &[Tap("[data-look=Driving~Chorus]"), Tap("[data-live-press=status-go]")],
    ),
    control(
        "What waits, dropped from the effects",
        "tab=fx,queued",
        &[Tap("[data-live-press=discard]")],
    ),
    control("Everything given back", "tab=rig", &[Tap("[data-desk-press=release-all]")]),
    control("The rig read again", "tab=rig", &[Tap("[data-desk-press=refresh]")]),
    control(
        "A fixture moved",
        "tab=rig",
        &[
            Tap("[data-seg-option=Addresses]"),
            Tap("[data-address-universe=2]"),
            Tap("[data-address-fixture=302]"),
            Tap("[data-address-press=next-free]"),
            Tap("[data-address-press=set]"),
        ],
    ),
];

/// What a page's Energy says after `acts`, 0 to 1.
fn energy(acts: &[Do]) -> f32 {
    let (_, standing) = pressed("", acts).expect("it's pressed");
    let line = standing
        .lines()
        .find(|line| line.starts_with("    energy: "))
        .expect("the busk has an energy");
    line.trim()
        .trim_start_matches("energy: ")
        .trim_end_matches(',')
        .parse()
        .expect("a number")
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
        (
            "tab=show,at=0,show",
            &[Tap("[data-seg-option=Cue~list]"), Tap("[data-ignition-press=back]")],
        ),
        ("tab=groups", &[Tap("[data-desk-press=lock]"), Tap("[data-desk-press=release]")]),
        (
            "tab=looks",
            &[
                Tap("[data-look-press=edit]"),
                Tap("[data-look=Blue~Out]"),
                Tap("[data-look-press=step-remove]"),
            ],
        ),
        (
            "tab=rig",
            &[
                Tap("[data-seg-option=Addresses]"),
                Tap("[data-address-fixture=101]"),
                Tap("[data-address-press=set]"),
            ],
        ),
    ];
    for (state, acts) in off {
        let (asked, _) = pressed(state, acts).expect("it's pressed");
        assert_eq!(asked, "", "{state} {}", acts.len());
    }
}

/// What each control asked and changed, recorded from the pages these
/// replaced before they went (24 December 2026).
const RECORDED: &str = include_str!("commands.txt");

#[test]
fn the_other_pages_ask_what_they_asked() {
    all_as_recorded(PAGES);
}

#[test]
fn the_live_page_asks_what_the_console_asked() {
    all_as_recorded(LIVE);
}

/// Presses every control; everything that differs is told at once.
fn all_as_recorded(controls: &[Control]) {
    let mut wrong = Vec::new();
    for Control { name, state, acts } in controls {
        let heading = format!("# {name}\n");
        let recorded = RECORDED
            .split("\n\n")
            .find_map(|each| each.trim_start_matches('\n').strip_prefix(heading.trim_end()))
            .unwrap_or_else(|| panic!("{name} isn't recorded"))
            .trim();
        let now = said(state, acts).unwrap_or_else(|why| format!("stopped: {why}"));
        if now.trim() != recorded {
            wrong.push(format!("{heading}{now}was\n{recorded}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ:\n{}",
        wrong.len(),
        controls.len(),
        wrong.join("\n\n")
    );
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

/// What `acts` ask and change, from the state the page opens in.
fn said(state: &str, acts: &[Do]) -> Result<String, String> {
    let (asked, after) = pressed(state, acts)?;
    let (_, before) = pressed(state, &[])?;
    Ok(asked
        .lines()
        .map(|line| format!("{line}\n"))
        .chain([changed(&before, &after)])
        .collect())
}

/// The lines gone from `before` (`-`) and come in `after` (`+`), in order.
fn changed(before: &str, after: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (before.lines().map(str::trim).collect(), after.lines().map(str::trim).collect());
    // The longest run of lines in common from each pair on.
    let mut common = vec![vec![0_usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i][j] = if a[i] == b[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, String::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
        } else if j == b.len() || (i < a.len() && common[i + 1][j] >= common[i][j + 1]) {
            out.push_str(&format!("  - {}\n", a[i]));
            i += 1;
        } else {
            out.push_str(&format!("  + {}\n", b[j]));
            j += 1;
        }
    }
    out
}
