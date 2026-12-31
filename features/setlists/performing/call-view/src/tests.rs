//! What the band says, and the band drawn and pressed with no screen.

use std::cell::Cell;
use std::rc::Rc;

use call::{Call, CallKind, Calls};
use headless_window::Headless;

use super::*;

fn now(bars_to_go: Option<i32>) -> CallNow {
    let call = Call {
        text: "Chorus again".into(),
        kind: CallKind::Again,
        lands_at: Some(8.0),
        over_at: Some(8.0),
        entry: None,
        by: "Mina".into(),
        at: 1,
        queued: false,
    };
    CallNow {
        calls: Calls {
            turn: 1,
            at: 1,
            standing: Some(call),
            spoken: false,
        },
        bars_to_go,
        unsaid: None,
    }
}

#[test]
fn it_says_the_bars_left_and_nothing_when_nothings_called() {
    assert_eq!(shown(&CallNow::default()), None);
    for (bars, when) in [(None, ""), (Some(0), "now"), (Some(1), "in 1 bar"), (Some(4), "in 4 bars")] {
        let shown = shown(&now(bars)).unwrap();
        assert_eq!(
            (shown.text.as_str(), shown.when.as_str(), shown.by.as_str()),
            ("Chorus again", when, "Mina")
        );
    }
}

#[derive(Props, Clone)]
struct HostProps {
    call: Option<Shown>,
    cleared: Rc<Cell<u32>>,
}

impl PartialEq for HostProps {
    fn eq(&self, other: &Self) -> bool {
        self.call == other.call
    }
}

fn host(props: HostProps) -> Element {
    let shown = props.call.clone();
    let call = use_signal(move || shown);
    let cleared = props.cleared.clone();
    rsx! {
        div { style: "position:absolute; inset:0; display:flex; flex-direction:column; background:#09090b; font-family:sans-serif;",
            CallBand { call, on_clear: move |()| cleared.set(cleared.get() + 1) }
            div { "data-under": "", style: "flex:1 1 0; min-height:0;" }
        }
    }
}

fn drawn(call: Option<Shown>, size: (u32, u32)) -> (Headless, Rc<Cell<u32>>) {
    let cleared = Rc::new(Cell::new(0));
    let props = HostProps {
        call,
        cleared: cleared.clone(),
    };
    let mut window = Headless::new(VirtualDom::new_with_props(host, props), size, 0.0);
    for now in 1..5 {
        window.settle(f64::from(now));
    }
    (window, cleared)
}

#[test]
fn the_band_is_across_the_window_and_a_press_clears_it() {
    for size in [(390, 844), (1_440, 900)] {
        let (mut window, cleared) = drawn(shown(&now(Some(3))), size);
        let (x, y, width, height) = window.find("[data-call]").expect("a band");
        assert_eq!((x, y, width), (0.0, 0.0, size.0 as f32), "{size:?}");
        assert!(height >= 48.0, "{height}");
        let when = window.find(".call-band .when").expect("the bars");
        assert!(when.0 + when.2 <= size.0 as f32, "the bars are always there: {when:?}");
        let at = window.middle("[data-call]").unwrap();
        window.down(at, 10.0);
        window.up(at, 20.0);
        window.settle(30.0);
        assert_eq!(cleared.get(), 1);
    }
}

#[test]
fn with_nothing_called_the_window_is_as_it_was() {
    let (window, _) = drawn(None, (390, 844));
    assert!(window.find("[data-call]").is_none());
    let (_, y, _, height) = window.find("[data-under]").expect("what's under it");
    assert_eq!((y, height), (0.0, 844.0));
}
