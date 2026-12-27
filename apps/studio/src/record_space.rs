//! The drive estimate refreshes independently of the arrangement.
use crate::screen::Screen;
use dioxus::prelude::*;

fn display(seconds: u64) -> (String, &'static str) {
    let minutes = seconds / 60;
    let label = match minutes {
        0 => format!("{seconds} s left"),
        1..60 => format!("{minutes} min left"),
        _ => format!("{} h {} min left", minutes / 60, minutes % 60),
    };
    let color = match minutes {
        0..5 => "var(--danger, #ff736b)",
        5..30 => "var(--warning, #efbd68)",
        _ => "inherit",
    };
    (label, color)
}

#[component]
pub fn TimeLeft() -> Element {
    let screen: Screen = use_context();
    let mut value = use_signal(|| screen.recording_seconds_left().map(display));
    use_future(move || {
        let screen = screen.clone();
        async move {
            loop {
                futures_timer::Delay::new(std::time::Duration::from_secs(1)).await;
                let next = screen.recording_seconds_left().map(display);
                if next != *value.peek() {
                    value.set(next)
                }
            }
        }
    });
    let Some((text, color)) = value() else { return rsx! {} };
    rsx! {span{title:"Recording drive",style:"color:{color};white-space:nowrap","{text}"}}
}

#[component]
pub(crate) fn Confirm() -> Element {
    let screen: Screen = use_context();
    let mut ask = screen.low_space;
    let Some(seconds) = ask() else { return rsx! {} };
    rsx! {
        Question {seconds, answer: move |yes| {
            ask.set(None);
            if yes{
                screen.run_action(recording::RecorderAction::RecordAnyway.into());
                screen.follow_transport();
            }
        }}
    }
}

#[component]
fn Question(seconds: u64, answer: EventHandler<bool>) -> Element {
    rsx! {
        div {
            style:"position:fixed;inset:0;background:#0009;z-index:9999;display:flex;align-items:center;justify-content:center",
            onkeydown:move |e|{
                e.stop_propagation();
                if e.key().to_string()=="Escape"{answer.call(false)}
            },
            div {
                role:"alertdialog",aria_modal:"true",aria_label:"Recording drive almost full",
                style:"padding:20px;background:var(--surface,#181a20);color:var(--text,#eee);border-radius:8px",
                strong{"Only {seconds} s left on the recording drive"}
                div {style:"margin-top:16px;display:flex;gap:12px;justify-content:flex-end",
                    button{"data-testid":"record-cancel",style:"padding:8px 16px;color:white;background:#333945",autofocus:true,onclick:move |_|answer.call(false),"Cancel"}
                    button{"data-testid":"record-confirm",style:"padding:8px 16px;color:white;background:#2668d5",onclick:move |_|answer.call(true),"Record anyway"}
                }
            }
        }
    }
}

#[test]
fn recording_warning_buttons_only_confirm_on_explicit_start() {
    use std::{cell::Cell, rc::Rc};
    fn dialog() -> Element {
        let response = use_context::<Rc<Cell<Option<bool>>>>();
        rsx! {Question{seconds:42,answer:move|yes|response.set(Some(yes))}}
    }
    for (button, yes) in [("record-cancel", false), ("record-confirm", true)] {
        let response = Rc::new(Cell::new(None));
        let dom = VirtualDom::new(dialog).with_root_context(response.clone());
        let mut window = headless_window::Headless::new(dom, (800, 500), 0.);
        window.settle(16.);
        assert_eq!(response.get(), None);
        let at = window.middle(&format!("[data-testid={button}]")).unwrap();
        window.down(at, 100.);
        window.up(at, 130.);
        window.settle(160.);
        assert_eq!(response.get(), Some(yes));
    }
}

#[test]
fn recording_warning_thresholds() {
    assert_eq!(display(11400).0, "3 h 10 min left");
    assert_eq!(display(1800).1, "inherit");
    assert_ne!(display(1799).1, display(1800).1);
    assert_eq!(display(300).1, display(1799).1);
    assert_ne!(display(299).1, display(300).1);
    assert_eq!(display(59).0, "59 s left");
}
