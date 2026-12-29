use super::*;
use saturation_dsp::multiband::monitor::{Analyzer, BINS};

fn position(hz: f64) -> f64 {
    (hz / 20.).log10() / 3.
}
fn frequency(unit: f64, lo: f64, hi: f64) -> f64 {
    (20. * 1000_f64.powf(unit)).clamp(lo.min(hi), hi)
}
fn trace(db: &[f32; BINS]) -> String {
    use std::fmt::Write;
    let mut path = String::from("M0 120");
    for (i, value) in db.iter().enumerate() {
        if *value <= -99. {
            continue;
        }
        let x = (i as f32 + 0.5) * 1000. / BINS as f32;
        let y = 10. + (-value * 1.25).clamp(0., 109.);
        write!(path, " L{x:.1} {y:.1}").expect("write to string");
    }
    path.push_str(" L1000 120 Z");
    path
}

#[component]
pub(super) fn Display(
    face: FaceProps,
    count: usize,
    learn: Signal<Option<usize>>,
    mut online: Signal<bool>,
    mut levels: Signal<[f32; MAX_MOD_SOURCES]>,
) -> Element {
    let slot = face.session.as_ref().map(|s| s.slot.clone()).unwrap_or_default();
    let initial = use_hook(|| Analyzer::default().poll(&slot, count));
    let spectra = use_signal(|| initial.and_then(|(_, window)| window).unwrap_or([[-100.; BINS]; MAX_BANDS]));
    let last = use_signal(|| initial.map(|v| v.0));
    let connected = use_signal(|| initial.is_some());
    use_effect(move || online.set(connected()));
    let mut baseline = use_signal(|| None::<u32>);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (mut spectra, mut last, mut connected) = (spectra, last, connected);
        let analyzer = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(Analyzer::default())));
        let monitor_slot = slot.clone();
        let mut counts = use_signal(|| count);
        use_effect(use_reactive((&count,), move |(n,)| counts.set(n)));
        use_future(move || {
            let id = monitor_slot.clone();
            let analyzer = analyzer.clone();
            async move {
                loop {
                    futures_timer::Delay::new(std::time::Duration::from_millis(50)).await;
                    let packet = analyzer.borrow_mut().poll(&id, *counts.peek());
                    if *connected.peek() != packet.is_some() {
                        connected.set(packet.is_some());
                    }
                    if let Some((cc, window)) = packet {
                        if let Some(data) = window {
                            levels.set(analyzer.borrow().levels);
                            spectra.set(data);
                        }
                        if *last.peek() != Some(cc) {
                            last.set(Some(cc));
                        }
                    }
                }
            }
        });
    }
    let learned = use_hook(|| std::rc::Rc::new(face.clone()));
    use_effect(move || {
        if let Some(source) = learn() {
            let Some(cc) = last() else { return };
            let Some(previous) = baseline() else {
                baseline.set(Some(cc));
                return;
            };
            if cc != previous && cc != 0 {
                gestures::commit(&learned, gestures::learn_cc(source, cc), None);
                learn.set(None);
            }
        } else if baseline().is_some() {
            baseline.set(None);
        }
    });
    let data = spectra.read();
    let splits: Vec<_> = (0..count - 1).map(|i| plain(&face, 10 + i)).collect();
    rsx! {
        div{class:"sat-plot",
            svg{view_box:"0 0 1000 120",preserve_aspect_ratio:"none",
                for db in [0,24,48,72]{
                    line{x1:"0",x2:"1000",y1:"{10+db*5/4}",y2:"{10+db*5/4}",stroke:"#29313b"}
                }
                for i in 0..count{
                    path{d:trace(&data[i]),stroke:COLORS[i],stroke_width:"1.6",fill:COLORS[i],fill_opacity:"0.12"}
                }
            }
            for hz in [50.,100.,200.,500.,1000.,2000.,5000.,10000.]{
                span{class:"sat-tick",style:"left:{position(hz)*100.}%",if hz>=1000.{"{hz/1000.}k"}else{"{hz}"}}
            }
            small{if connected(){"BAND OUTPUT · dBFS"}else{"BAND OUTPUT · WAITING FOR AUDIO"}}
            for (i,hz) in splits.iter().copied().enumerate(){
                {let low=if i==0{20.}else{splits[i-1]*1.01};
                let high=splits.get(i+1).map_or(20000.,|h|h/1.01);
                let (id,start)=(face.parameters[BASE+10+i].id.clone(),face.parameters[BASE+10+i].default);
                let reset=id.clone();
                let change=face.on_change;
                let tint=COLORS[i];
                rsx!{
                    i{style:"left:{position(hz)*100.}%;background:{tint}"}
                    // As much wider than the plot as a thumb is: its middle is on the line.
                    components::Slider{bare:true,ink:tint,"data-split":"{i}",aria_label:"Crossover {i+1}",title:"{hz:.0} Hz (double-click to reset)",
                        style:"position:absolute; left:-7px; right:-7px; top:0; bottom:23px; height:auto;",
                        at:position(hz),step:0.005,
                        onmove:move|at|change.call((id.clone(),frequency(at,low,high))),
                        onreset:move|()|change.call((reset.clone(),start.clamp(low.min(high),high)))}
                }}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logarithmic_handles_round_trip_and_stop_at_their_neighbors() {
        for hz in [20., 120., 450., 1600., 5000., 12000., 20000.] {
            assert!((frequency(position(hz), 20., 20000.) - hz).abs() < 1e-8);
        }
        assert_eq!(frequency(0., 121.2, 500.), 121.2);
        assert_eq!(frequency(1., 121.2, 500.), 500.);
    }
}
