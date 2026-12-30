//! A reverb row shows amplitude against time. The full editor shows the
//! frequency-dependent decay instead.
use super::{Change, Feeds, Held};
use crate::tail::{RING, Tail};
use dioxus::prelude::*;
use std::fmt::Write as _;

fn level(t: f64, t60: f64) -> f64 {
    10_f64.powf(-3. * t / t60.max(0.001))
}

fn envelope(width: f64, height: f64, t60: f64, wait: f64) -> String {
    let base = height - 2.;
    let span = if t60 <= 4. {
        2.
    } else if t60 <= 16. {
        8.
    } else {
        30.
    };
    let start = width * wait / (span + wait);
    let mut path = format!("M0 {base} H{start:.2}");
    for i in 0..=96 {
        let u = f64::from(i) / 96.;
        let x = start + (width - start) * u;
        let y = base - (base - 14.) * level(u * span, t60);
        let _ = write!(path, " L{x:.2} {y:.2}");
    }
    path
}

#[component]
pub(super) fn Decay(
    held: Held,
    live: Option<Callback<(), Feeds>>,
    on_change: EventHandler<Vec<Change>>,
    on_hold: Option<EventHandler<bool>>,
) -> Element {
    let tail = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(Tail::new())));
    let source = tail.clone();
    let values = held.clone();
    // The small view only consumes timing changes. Ignore the spectrum clock when the values are unchanged.
    let reading = use_memo(use_reactive!(|(live, values)| {
        let mut tail = source.borrow_mut();
        if let Some(live) = live {
            for (name, values) in live.call(()) {
                if matches!(name.as_str(), "tail_span" | "tail_seconds") {
                    tail.hear(&name, &values, 0., 3.);
                }
            }
        }
        tail.row_times(&values)
    }));
    let (t60, wait) = reading();
    let mut size = use_signal(|| (88., 42.));
    let (w, h) = size();
    let line = envelope(w, h, t60, wait);
    let value = if !t60.is_finite() {
        "∞".to_string()
    } else {
        format!("{t60:.1} s")
    };
    let mut start = use_signal(|| None::<(f64, f64)>);
    let hold = move |active| {
        if let Some(on_hold) = on_hold {
            on_hold.call(active)
        }
    };
    use_drop(move || {
        if start.peek().is_some() {
            hold(false)
        }
    });
    let at = tail.borrow().places(&held, 3.)[0].1;
    rsx! {
        div {style:"position:relative;width:100%;height:100%;touch-action:pan-y;", "data-decay-row":"",
            onresize:move |event|if let Ok(box_size)=event.get_content_box_size(){size.set((box_size.width,box_size.height));},
            onpointerdown:move |event|if w>=115. {start.set(Some((event.client_coordinates().x,at)));hold(true);},
            onpointermove:move |event|{
                let Some((x,origin))=start() else{return};
                let next=(origin+(event.client_coordinates().x-x)/w.max(1.)).clamp(0.,1.);
                if let Some(edits)=tail.borrow().moved(RING,next,&held,3.) && !edits.is_empty(){
                    on_change.call(edits.into_iter().map(|(id,value)|Change::Parameter{id,value}).collect());
                }
            },
            onpointerleave:move |event|if event.pointer_type()!="touch" && start.write().take().is_some(){hold(false)},
            onpointerup:move |_|if start.write().take().is_some(){hold(false)},
            onpointercancel:move |_|if start.write().take().is_some(){hold(false)},
            svg {width:"100%",height:"100%",style:"pointer-events:none",
                path {d:"{line} V{h} H0 Z",fill:"#a47bff",fill_opacity:"0.15"}
                path {d:"{line}",fill:"none",stroke:"#ad86ff",stroke_width:"5",stroke_opacity:"0.18"}
                path {d:"{line}",fill:"none",stroke:"#b494ff",stroke_width:"1.8"}
            }
            span {"data-rack-reading":"{value}",class:"rack-reading",style:"position:absolute;right:5px;top:3px;font-size:10px;pointer-events:none;color:#eee;","{value}"}
        }
    }
}

#[test]
fn row_reaches_minus_sixty_db_at_the_measured_time() {
    assert!((level(1.6, 1.6) - 0.001).abs() < 1e-9);
    let mut tail = Tail::new();
    let held = Held::default();
    tail.hear("tail_seconds", &[1.6], 0., 3.);
    assert_eq!(tail.row_times(&held).0, 1.6);
    assert!(level(0.4, 1.6) > level(0.4, 0.8));
}
