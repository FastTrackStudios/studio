//! Translate drawn or measured log-frequency curves into ordinary band edits.
use super::*;
use eq::id;
use eq_dsp::analyzer::{AnalyzerSnapshot, sharing};

const OCTAVES: usize = 10;

fn level(hz: &[f32], db: &[f32], center: f32) -> Option<f64> {
    let mut sum = 0.;
    let mut count = 0;
    for (&f, &v) in hz.iter().zip(db) {
        if (f / center).log2().abs() <= 0.5 && v.is_finite() && v > -100. {
            sum += 10_f64.powf(f64::from(v) / 10.);
            count += 1;
        }
    }
    (count > 0).then(|| 10. * (sum / f64::from(count)).log10())
}

/// Subtract broadband level before fitting. A louder copy must not boost every band.
fn match_curve(s: &AnalyzerSnapshot) -> Vec<(f64, f64)> {
    let mut bands = (0..OCTAVES)
        .filter_map(|i| {
            let hz = 31.25 * 2_f32.powi(i as i32);
            let difference = level(&s.ext_freq_hz, &s.ext_db, hz)? - level(&s.freq_hz, &s.post_db, hz)?;
            Some((f64::from(hz), difference))
        })
        .collect::<Vec<_>>();
    let mean = bands.iter().map(|b| b.1).sum::<f64>() / bands.len().max(1) as f64;
    for (_, gain) in &mut bands {
        *gain = ((*gain - mean) * 0.65).clamp(-9., 9.);
    }
    bands.retain(|b| b.1.abs() >= 0.5);
    bands
}

fn strongest_peak(s: &AnalyzerSnapshot) -> Option<f64> {
    s.post_db
        .windows(3)
        .enumerate()
        .filter_map(|(i, db)| {
            let hz = *s.freq_hz.get(i + 1)?;
            (db[1] > -90. && db[1] > db[0] && db[1] >= db[2] && (20.0..=20000.0).contains(&hz)).then_some((hz, db[1]))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(hz, _)| f64::from(hz))
}

pub(super) fn add_bells(face: &FaceProps, curve: &[(f64, f64)]) -> Option<usize> {
    let slots = (0..eq::BANDS).filter(|&i| hardware::plain_of(face, &eq::band_id(id::BAND_ON, i), 0.) < 0.5);
    let mut first = None;
    for (band, &(hz, gain)) in slots.zip(curve) {
        first.get_or_insert(band);
        // A disabled slot may have been dynamic or keyed. Start from a clean bell.
        for field in eq::BAND_IDS.into_iter().skip(1).chain([id::BAND_ON]) {
            if let Some((p, old)) = hardware::value_of(face, &eq::band_id(field, band)) {
                let v = match field {
                    id::BAND_ON => 1.,
                    id::BAND_SHAPE => 0.,
                    id::BAND_GAIN => gain,
                    id::BAND_FREQ => hz,
                    id::BAND_Q => 1.6,
                    _ => p.default,
                };
                if old != v {
                    face.on_change.call((p.id.clone(), p.clamp(v)));
                }
            }
        }
    }
    first
}

pub(super) fn sketch(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut bins = [None; OCTAVES];
    for &(x, y) in points {
        let slot = ((x / 96.).floor() as usize).min(OCTAVES - 1);
        bins[slot] = Some((20. * 10_f64.powf(x / 320.), ((135. - y) / 7.).clamp(-18., 18.)));
    }
    bins.into_iter().flatten().filter(|(_, gain)| gain.abs() > 0.5).collect()
}

#[component]
pub(super) fn Monitor(
    face: FaceProps,
    mut selected: Signal<usize>,
    mut snapshot: Signal<AnalyzerSnapshot>,
    mut source: Signal<Option<u64>>,
) -> Element {
    let mut reference = use_signal(|| None::<u64>);
    let mut frozen = use_signal(|| false);
    let mut message = use_signal(String::new);
    let mut instances = sharing::list_others(0);
    instances.sort_by_key(|entry| entry.0);
    #[cfg(not(target_arch = "wasm32"))]
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(40)).await;
            if !frozen()
                && let Some(id) = source()
            {
                if let Some(analyzer) = sharing::analyzer(id) {
                    analyzer.set_external_source(reference().filter(|peer| *peer != id));
                    let mut settings = analyzer.settings();
                    settings.show_external = true;
                    settings.show_collisions = true;
                    analyzer.set_settings(settings);
                    analyzer.tick(25.);
                    snapshot.set(analyzer.snapshot());
                } else {
                    source.set(None);
                    snapshot.set(AnalyzerSnapshot::default());
                }
            }
        }
    });
    let insert = move |edits: Vec<(f64, f64)>| {
        if let Some(i) = add_bells(&face, &edits) {
            selected.set(i);
            message.set(String::new());
        } else {
            message.set(
                if edits.is_empty() {
                    "No usable difference or peak"
                } else {
                    "All bands in use"
                }
                .into(),
            );
        }
    };
    let mut grab = insert.clone();
    let mut fit = insert;
    rsx! {
        label { "Monitor "
            select { onchange: move |e| {
                source.set(e.value().parse().ok());
                reference.set(None);
                snapshot.set(AnalyzerSnapshot::default());
                frozen.set(false);
            },
                option { value: "", "Off" }
                for (id, name) in &instances {
                    option { value: "{id}", selected: source() == Some(*id), "{name}" }
                }
            }
        }
        if source().is_some() {
            label { "Compare "
                select { onchange: move |e| reference.set(e.value().parse().ok()),
                    option { value: "", selected: reference().is_none(), "Sidechain" }
                    for (id, name) in &instances {
                        if Some(*id) != source() { option { value: "{id}", selected: reference() == Some(*id), "{name}" } }
                    }
                }
            }
            button { onclick: move |_| frozen.toggle(), if frozen() { "Resume" } else { "Freeze" } }
            button { onclick: move |_| grab(strongest_peak(&snapshot.read()).map(|f| (f, -3.)).into_iter().collect()), "Grab peak" }
            button { onclick: move |_| fit(match_curve(&snapshot.read())), "Match EQ" }
            "{message}"
        }
    }
}

pub(super) fn spectrum(s: &AnalyzerSnapshot) -> Element {
    let line = |hz: &[f32], db: &[f32]| {
        hz.iter()
            .zip(db)
            .filter(|(f, _)| (20.0..=20000.0).contains(*f))
            .map(|(&f, &v)| format!("{:.1},{:.1} ", panel::x_at(f64::from(f)), (-v * 2.5).clamp(0., 246.)))
            .collect::<String>()
    };
    let main = line(&s.freq_hz, &s.post_db);
    let external = line(&s.ext_freq_hz, &s.ext_db);
    rsx! {
        for (&hz, &amount) in s.freq_hz.iter().zip(&s.collision) {
            if amount > 0.05 && (20.0..=20000.0).contains(&hz) {
                rect { x: "{panel::x_at(f64::from(hz))}", width: "3", height: "246", fill: "#fa6557", opacity: "{amount * 0.5}" }
            }
        }
        polyline { points: main, stroke: "#789edf", stroke_width: "1.4", fill: "none" }
        polyline { points: external, stroke: "#eeb066", stroke_width: "1.4", fill: "none" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_ignores_level_and_tracks_tone() {
        let mut s = AnalyzerSnapshot {
            freq_hz: vec![125., 250., 500.],
            post_db: vec![-30., -20., -30.],
            ext_freq_hz: vec![125., 250., 500.],
            ext_db: vec![-20., -10., -20.],
            ..Default::default()
        };
        assert!(match_curve(&s).is_empty());
        assert_eq!(strongest_peak(&s), Some(250.));
        s.ext_db[2] += 9.;
        let curve = match_curve(&s);
        assert!(curve[0].1 < 0. && curve[2].1 > 0.);
        assert_eq!(sketch(&[(0., 135.), (320., 100.), (320., 107.)]), vec![(200., 4.)]);
    }
}
