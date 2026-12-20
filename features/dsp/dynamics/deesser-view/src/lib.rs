//! De-esser panel and compact hardware faces.
use dioxus::prelude::*;
use face::{
    FaceProps, ProcessorFaces,
    hardware::{self, Design, Grab, KnobControl, KnobSurface, plain_of},
};
use face_form::FormFactor;
use parameters::{Parameter, ParameterId, Unit};

#[derive(Clone, Copy)]
pub struct Live {
    pub meters: ReadSignal<Option<comp::MeterReadings>>,
    pub spectrum: ReadSignal<Vec<f32>>,
}
static DESIGN: Design = Design {
    label: "De-Esser",
    finish: "#182428",
    ink: "#eef7f7",
    accent: "#69ded2",
    knobs: &["threshold", "range", "hp", "lp", "split", "lookahead"],
    switches: &["mode", "band", "monitor"],
    display: None,
};
fn compact(face: FaceProps) -> Element {
    hardware::draw(face, &DESIGN)
}
fn panel(face: FaceProps) -> Element {
    rsx! {
        Panel { face }
    }
}
pub static FACES: ProcessorFaces = ProcessorFaces {
    processor: "fts:de-esser",
    faces: &[
        (FormFactor::Rack { units: 2 }, compact),
        (FormFactor::Block, compact),
        (FormFactor::Lane, compact),
        (FormFactor::LaneTall, compact),
        (FormFactor::Pedal, compact),
        (FormFactor::Panel, panel),
    ],
    named: &[],
};

fn x(hz: f64) -> f64 {
    (hz / 20.).log10().clamp(0., 3.) * 240.
}
fn spectrum_points(bands: &[f32]) -> String {
    bands
        .iter()
        .enumerate()
        .map(|(i, db)| {
            let hz = if bands.len() == 10 {
                31.25 * 2f64.powi(i as i32)
            } else {
                1000. * 2f64.powf((i as f64 - 17.) / 3.)
            };
            format!("{:.1},{:.1} ", x(hz), 150. - (db + 90.).clamp(0., 90.) * 1.6)
        })
        .collect()
}
#[component]
fn Scope(hp: f64, lp: f64, split: Option<f64>, threshold: f64) -> Element {
    let live = try_use_context::<Live>();
    let meters = live.and_then(|l| l.meters.read().clone());
    let spectrum = live.map(|l| spectrum_points(&l.spectrum.read())).unwrap_or_default();
    let (start, width) = (x(hp.min(lp)), (x(lp) - x(hp)).abs());
    let peak = meters.as_ref().map_or(-120., |m| m.input_peak_db[0]);
    let gr = meters.as_ref().map_or(0., |m| m.gr_db);
    let trace: String = meters
        .as_ref()
        .map(|m| {
            m.history
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    format!(
                        "{:.1},{:.1} ",
                        720. * i as f32 / (m.history.len() - 1).max(1) as f32,
                        8. + p.gr_db.min(24.) * 3.4
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let percent = ((peak + 60.) / 0.6).clamp(0., 100.);
    let mark = (threshold + 60.) / 0.6;
    rsx! {
        div { style: "background:#0c1419;border-radius:8px;padding:14px 18px;",
            div { style: "display:flex;justify-content:space-between;color:#93abae;font-size:11px;letter-spacing:1px;",
                "OUTPUT SPECTRUM"
                span { style: "color:#79e3ce", "DETECTION BAND" }
            }
            svg {
                view_box: "0 0 720 174",
                width: "100%",
                role: "img",
                "aria-label": "Output spectrum and detection band",
                for y in [30, 70, 110, 150] {
                    line {
                        x1: 0,
                        x2: 720,
                        y1: "{y}",
                        y2: "{y}",
                        stroke: "#233239",
                    }
                }
                rect {
                    x: "{start}",
                    width: "{width}",
                    y: 6,
                    height: 144,
                    fill: "#6ae6cb",
                    fill_opacity: "0.13",
                }
                for hz in [50., 100., 200., 500., 1000., 2000., 5000., 10000.] {
                    line {
                        x1: "{x(hz)}",
                        x2: "{x(hz)}",
                        y1: 6,
                        y2: 150,
                        stroke: "#26383e",
                    }
                    text {
                        x: "{x(hz)}",
                        y: 168,
                        fill: "#93abae",
                        font_size: 11,
                        text_anchor: "middle",
                        "{hz}"
                    }
                }
                if !spectrum.is_empty() {
                    polygon {
                        points: "0,150 {spectrum}720,150",
                        fill: "#567789",
                        fill_opacity: "0.35",
                    }
                    polyline {
                        points: "{spectrum}",
                        fill: "none",
                        stroke: "#97bfda",
                        stroke_width: 2,
                    }
                }
                for hz in [hp, lp] {
                    line {
                        x1: "{x(hz)}",
                        x2: "{x(hz)}",
                        y1: 6,
                        y2: 150,
                        stroke: "#79e3ce",
                        stroke_width: 2,
                    }
                }
                if let Some(hz) = split {
                    line {
                        x1: "{x(hz)}",
                        x2: "{x(hz)}",
                        y1: 6,
                        y2: 150,
                        stroke: "#ffc37c",
                        stroke_dasharray: "4 3",
                    }
                }
            }
            div { style: "display:flex;align-items:center;gap:12px;margin:12px 0;color:#79e3ce;font-size:12px;",
                "Detection"
                div { style: "flex:1;position:relative;height:6px;background:#23363b;",
                    div { style: "width:{percent}%;height:100%;background:#79e3ce" }
                    div { style: "position:absolute;top:-4px;height:14px;width:2px;left:{mark}%;background:white" }
                }
                "{peak:.1} dB"
            }
            div { style: "display:flex;justify-content:space-between;font-size:12px;color:#ffc37c;",
                "Gain reduction"
                span { "{gr:.1} dB" }
            }
            svg {
                view_box: "0 0 720 94",
                width: "100%",
                role: "img",
                "aria-label": "Gain reduction history",
                for y in [8, 28, 49, 90] {
                    line {
                        x1: 0,
                        x2: 720,
                        y1: "{y}",
                        y2: "{y}",
                        stroke: "#26383e",
                    }
                }
                polyline {
                    points: "{trace}",
                    stroke: "#ffc37c",
                    fill: "none",
                    stroke_width: 2,
                }
            }
        }
    }
}
#[component]
pub fn Panel(face: FaceProps) -> Element {
    let grab = use_signal(|| None::<Grab>);
    let value = |id| plain_of(&face, id, 0.);
    let split = (value("band") >= 0.5).then(|| value("split"));
    rsx! {
        KnobSurface {
            grab,
            on_change: face.on_change,
            style: "box-sizing:border-box;width:100%;max-width:920px;padding:20px;background:#19252c;color:#eef5f5;font:14px system-ui,sans-serif;font-variant-numeric:tabular-nums;border-radius:12px;",
            div { style: "display:flex;justify-content:space-between;align-items:center;margin-bottom:16px;",
                strong { style: "font-size:20px;letter-spacing:-0.4px;", "De-Esser" }
                span { style: "color:#a4babf;font-size:12px;",
                    "Double-click to reset · Alt + double-click to type"
                }
            }
            Scope {
                hp: value("hp"),
                lp: value("lp"),
                split,
                threshold: value("threshold"),
            }
            for group in [&[7usize, 8, 9, 10, 11, 12][..], &[0usize, 1, 2, 3, 4, 5, 6, 13][..]] {
                div { style: "display:flex;gap:10px;flex-wrap:wrap;margin-top:14px;",
                    for &i in group {
                        if let Some(p) = face.parameters.get(i) {
                            Control {
                                key: "{i}",
                                grab,
                                p: p.clone(),
                                value: face.values.get(i).copied().unwrap_or(p.default),
                                change: face.on_change,
                            }
                        }
                    }
                }
            }
        }
    }
}
#[component]
fn Control(grab: Signal<Option<Grab>>, p: Parameter, value: f64, change: EventHandler<(ParameterId, f64)>) -> Element {
    let label = p.name.clone();
    let formatted = p.text(value);
    let extent = p.normalize(value).get() * 100.;
    let choice = matches!(p.unit, Unit::Choice(_));
    let width = if choice { "112px" } else { "165px" };
    let parameter = p.clone();
    let readout = rsx! {
        if choice {
            button {
                style: "background:transparent;border:none;padding:0;font:inherit;color:#79e3ce;cursor:pointer;",
                onclick: move |event: MouseEvent| {
                    if !event.modifiers().alt() {
                        change.call((p.id.clone(), if value >= p.max { p.min } else { value + 1. }))
                    }
                },
                "{formatted}  ›"
            }
        } else {
            div { "data-plain": "{value}", style: "font-size:16px;", "{formatted}" }
            div { style: "height:3px;background:#384952;margin-top:9px;",
                div { style: "height:3px;width:{extent}%;background:#79e3ce;" }
            }
        }
    };
    rsx! {
        KnobControl {
            parameter,
            plain: value,
            grab,
            on_change: change,
            label: label.clone(),
            text: formatted,
            style: format!(
                "flex:1 1 {width};min-width:0;cursor:ns-resize;user-select:none;padding:9px 8px 10px;background:#23323a;border-radius:5px;",
            ),
            size: 90.,
            accent: "#79e3ce",
            readout,
            div { style: "color:#afc1c6;font-size:11px;margin-bottom:6px;", "{label}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(split: bool) -> Element {
        let params = deesser::parameters();
        let mut values: Vec<_> = params.iter().map(|p| p.default).collect();
        if split {
            values = vec![-50., 6., 5500., 14000., 5500., 12., 1., 1., 1., 0., 0., 0., 0., 1.83];
        }
        let meters = use_signal(|| {
            let history: Vec<_> = (0..128)
                .map(|i| {
                    let burst = |t: f32| (-((i as f32 - t) / 4.).powi(2)).exp();
                    let gr_db = 5.7 * burst(19.) + 3.1 * burst(38.) + 4.3 * burst(76.) + 5.8 * burst(85.) + 3.7 * burst(126.);
                    comp::TracePoint {
                        input_db: -40.,
                        output_db: -20.,
                        gr_db,
                    }
                })
                .collect();
            Some(comp::MeterReadings {
                band_gr_db: [0.; 6],
                spectrum_db: Vec::new(),
                input_peak_db: [-26.; 2],
                output_peak_db: [-15.; 2],
                gr_db: history[127].gr_db,
                history,
            })
        });
        let spectrum = use_signal(|| {
            vec![
                -81., -75., -65., -61., -52., -44., -40., -36., -25., -30., -20., -27., -23., -30., -24., -35., -32., -37., -40., -35.,
                -36., -46., -42., -48., -35., -33., -40., -43., -52., -69., -78.,
            ]
        });
        use_context_provider(|| Live {
            meters: meters.into(),
            spectrum: spectrum.into(),
        });
        let face = FaceProps {
            session: None,
            parameters: params,
            values,
            form: FormFactor::Panel,
            name: String::new(),
            processor: FACES.processor.into(),
            bypassed: false,
            on_change: EventHandler::new(|_| {}),
            on_bypass: None,
        };
        rsx! {
            Panel { face }
        }
    }
    #[test]
    fn panel_shows_all_parameters_and_measurements() {
        for split in [false, true] {
            let mut dom = VirtualDom::new_with_props(app, split);
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            for p in deesser::parameters() {
                assert!(html.contains(&p.name), "{}", p.name);
            }
            assert!(html.contains("Gain reduction history") && html.contains("Detection") && html.contains("-26.0 dB"));
            assert!(html.contains(if split { "Allround" } else { "Single Vocal" }));
            if let Ok(dir) = std::env::var("DEESSER_SCREENSHOTS") {
                std::fs::write(
                    format!("{dir}/panel-{split}.html"),
                    format!("<!doctype html><meta charset=utf-8><body style='margin:0;background:#19252c'>{html}"),
                )
                .unwrap();
            }
        }
    }
}

#[cfg(test)]
mod gestures {
    use super::*;
    #[test]
    fn double_click_resets_and_alt_edits_without_resetting() {
        let mut window = headless_window::Headless::new(
            VirtualDom::new(|| {
                let mut value = use_signal(|| -42.);
                let face = FaceProps {
                    session: None,
                    processor: FACES.processor.into(),
                    parameters: deesser::parameters(),
                    values: vec![value()],
                    form: FormFactor::Panel,
                    name: String::new(),
                    bypassed: false,
                    on_bypass: None,
                    on_change: EventHandler::new(move |(id, v)| {
                        assert_eq!(id, ParameterId::name("threshold"));
                        value.set(v)
                    }),
                };
                rsx! {
                    Panel { face }
                }
            }),
            (920, 840),
            0.,
        );
        let click = |w: &mut headless_window::Headless, selector, now| {
            let at = w.middle(selector).unwrap();
            for _ in 0..2 {
                w.down(at, now);
                w.up(at, now);
            }
        };
        click(&mut window, "[data-knob=threshold]", 10.);
        assert!(window.find("[data-plain=-30]").is_some());
        window.hold(blitz_traits::events::Modifiers::ALT);
        click(&mut window, "[data-knob=range]", 1000.);
        assert!(window.find("[data-knob-input=range]").is_some());
    }
}
