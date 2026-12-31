//! The performance meter as a panel: how busy the engine is, whether sound
//! was missed, and the tracks that cost the most. Read twice a second,
//! only while it's shown.

use std::time::Duration;

use dioxus::prelude::*;
use performance_meter::{PerformanceMeter, TrackSort};

use crate::screen::Screen;

const READ_EVERY: Duration = Duration::from_millis(500);

/// How many tracks are listed, the heaviest first.
const TRACKS: usize = 12;

/// A line of the meter: what it is, and how it reads.
fn lines(meter: &PerformanceMeter) -> Vec<(&'static str, String)> {
    let gigabytes = |bytes: u64| bytes as f64 / f64::from(1 << 30);
    vec![
        ("CPU", format!("{:.0}%", meter.cpu_pct)),
        ("Audio callback", format!("{:.0}%", meter.rt_cpu_pct)),
        ("Rendered ahead", format!("{:.0}%", meter.ahead_cpu_pct)),
        ("Longest block", format!("{:.1} of {:.1} ms", meter.rt_longest_ms, meter.block_ms)),
        ("Dropouts", format!("{} · {:.0} ms silent", meter.xruns, meter.gap_ms)),
        ("Memory", format!("{:.1} GB", gigabytes(meter.ram_bytes))),
    ]
}

/// The tracks that cost anything, the heaviest first, each of one core.
fn loads(meter: &PerformanceMeter) -> Vec<(u64, String, f64)> {
    meter
        .tracks_by(TrackSort::Cpu, Some(TRACKS))
        .into_iter()
        .map(|track| (track.track, track.name.clone(), track.fx_cpu_pct + track.media_cpu_pct))
        .filter(|(_, _, load)| *load >= 0.05)
        .collect()
}

#[component]
pub(crate) fn PerformancePanel() -> Element {
    let screen: Screen = use_context();
    let chrome = &theme::current::use_look().chrome;
    let engine = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().clone());
    let mut meter = use_signal(|| engine.as_ref().map(|engine| engine.performance()));
    use_future(move || {
        let engine = engine.clone();
        async move {
            let Some(engine) = engine else { return };
            loop {
                futures_timer::Delay::new(READ_EVERY).await;
                meter.set(Some(engine.performance()));
            }
        }
    });
    let (text, dim, alarm) = (chrome.text.css(), chrome.text_dim.css(), chrome.danger.css());
    let meter = meter.read();
    let Some(meter) = &*meter else {
        return rsx! { div { "data-performance": "", style: "padding:12px;color:{dim};font-size:12px;", "The engine isn't in this program." } };
    };
    rsx! {
        div { "data-performance": "",
            style: "height:100%;overflow:auto;padding:10px 12px;box-sizing:border-box;color:{text};font-size:12px;line-height:1.6;",
            for (what , reads) in lines(meter) {
                div { key: "{what}", style: "display:flex;gap:12px;justify-content:space-between;",
                    span { style: "color:{dim};", "{what}" }
                    span { style: if what == "Dropouts" && meter.xruns > 0 { "color:{alarm};" } else { "" }, "{reads}" }
                }
            }
            div { style: "margin-top:8px;color:{dim};", "Heaviest tracks, of one core" }
            for (track , name , load) in loads(meter) {
                div { key: "{track}", "data-track-load": "{track}", style: "display:flex;gap:12px;justify-content:space-between;",
                    span { style: "overflow:hidden;text-overflow:ellipsis;white-space:nowrap;", "{name}" }
                    span { style: if load >= 100.0 { "color:{alarm};" } else { "" }, "{load:.1}%" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use performance_meter::TrackLoad;

    #[test]
    fn the_heaviest_tracks_come_first_and_idle_ones_are_left_out() {
        let track = |track: u64, fx: f64, media: f64| TrackLoad {
            track,
            name: format!("Track {track}"),
            fx_cpu_pct: fx,
            media_cpu_pct: media,
            ..TrackLoad::default()
        };
        let meter = PerformanceMeter {
            tracks: vec![track(1, 1.0, 1.0), track(2, 0.0, 0.0), track(3, 40.0, 3.0)],
            ..PerformanceMeter::default()
        };
        let order: Vec<u64> = loads(&meter).into_iter().map(|(track, _, _)| track).collect();
        assert_eq!(order, [3, 1]);
    }

    #[test]
    fn dropouts_are_counted_with_the_time_they_took() {
        let meter = PerformanceMeter {
            xruns: 2,
            gap_ms: 21.4,
            ..PerformanceMeter::default()
        };
        assert!(lines(&meter).contains(&("Dropouts", "2 · 21 ms silent".to_owned())));
    }
}
