//! One optional meter beside a channel. Reading a tap analyses the audio
//! it kept, so opening, measuring and closing all happen off the UI thread.
use super::*;
use home_machine::strips::{StripPoint, StripReading, StripTap};
use std::sync::{Weak, mpsc};
use std::time::Duration;
use studio_engine::Engine;
use track::TrackId;

const TAPS: [(StripTap, &str, &str); 3] = [
    (StripTap::Input, "input", "Input"),
    (StripTap::PreFader, "pre", "Pre-fader"),
    (StripTap::PostFader, "post", "Post-fader"),
];

/// Nothing measured yet.
const NOTHING: StripReading = StripReading {
    figures: Ok(None),
    reduction_db: None,
};

/// Measure the point last asked for until the card is gone: of the song
/// here, or on the computer that plays it.
fn follow(engine: Weak<Engine>, track: TrackId, requests: mpsc::Receiver<StripTap>, samples: mpsc::SyncSender<(StripTap, StripReading)>) {
    let Ok(mut tap) = requests.recv() else { return };
    loop {
        let Some(mut line) = engine.upgrade().map(|engine| engine.strip_line(StripPoint { track, tap })) else {
            return;
        };
        tap = loop {
            if let Err(mpsc::TrySendError::Disconnected(_)) = samples.try_send((tap, line.read())) {
                return;
            }
            match requests.recv_timeout(Duration::from_millis(250)) {
                Ok(next) => break next,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
    }
}

/// A screen with no engine of its own has the levels alone.
fn level_rows(levels: mixer::Levels) -> [(&'static str, &'static str, Option<f64>); 4] {
    let db = |gain: f32| (gain > 0.).then(|| 20. * f64::from(gain).log10());
    [
        ("Peak L", "dBFS", db(levels.peak_left)),
        ("Peak R", "dBFS", db(levels.peak_right)),
        ("RMS L", "dBFS", db(levels.rms_left)),
        ("RMS R", "dBFS", db(levels.rms_right)),
    ]
}

#[component]
pub(super) fn StripMeter(track: TrackId, left: f64, close: EventHandler<()>) -> Element {
    let screen: Screen = use_context();
    let engine = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().clone());
    let remote = engine.as_ref().is_some_and(|engine| engine.is_elsewhere());
    let has_engine = engine.is_some();
    let mut place = use_signal(|| StripTap::PostFader);
    let mut shown = use_signal(|| NOTHING);
    let (send, receive) = use_hook(|| {
        let (send, requests) = mpsc::channel();
        let (samples, receive) = mpsc::sync_channel(1);
        if let Some(engine) = &engine {
            let engine = std::sync::Arc::downgrade(engine);
            let _ = std::thread::Builder::new()
                .name("strip meter".into())
                .spawn(move || follow(engine, track, requests, samples));
        }
        (send, std::rc::Rc::new(receive))
    });
    use_effect(move || {
        let next = place();
        shown.set(if send.send(next).is_ok() {
            NOTHING
        } else {
            StripReading::refused("Tap unavailable")
        });
    });
    let project = screen.project;
    let song = use_hook(|| screen.studio().borrow().song());
    let studio = screen.studio().clone();
    use_future(move || {
        let receive = receive.clone();
        let engine = engine.clone();
        let studio = studio.clone();
        async move {
            loop {
                if studio.borrow().song() != song
                    || project.peek().tracks.get(track).is_none()
                    || remote != engine.as_ref().is_some_and(|engine| engine.is_elsewhere())
                {
                    close.call(());
                    break;
                }
                if let Ok((at, sample)) = receive.try_recv()
                    && at == *place.peek()
                    && *shown.peek() != sample
                {
                    shown.set(sample);
                }
                futures_timer::Delay::new(Duration::from_millis(100)).await;
            }
        }
    });
    let name = project.read().tracks.get(track).map(|t| t.name.clone()).unwrap_or_default();
    let reading = shown.read();
    let figures = reading.figures.as_ref().ok().and_then(Option::as_ref);
    let value = |n: Option<f64>| {
        n.filter(|v| v.is_finite() && *v > render::SILENCE)
            .map_or_else(|| "—".to_string(), |v| format!("{v:.1}"))
    };
    let levels_only = !has_engine && place() == StripTap::PostFader;
    let rows = if levels_only {
        let levels = screen
            .levels
            .read()
            .iter()
            .find(|(id, _)| *id == mixer::StripId::Track(track))
            .map(|(_, levels)| *levels)
            .unwrap_or_default();
        level_rows(levels)
    } else {
        [
            ("Loudness", "LUFS", figures.map(|f| f.integrated_lufs)),
            ("True peak", "dBTP", figures.map(|f| f.true_peak_dbtp)),
            ("RMS", "dBFS", figures.map(|f| f.rms_dbfs)),
            ("Crest", "dB", figures.map(|f| f.crest_db)),
        ]
    };
    let current = TAPS.iter().find(|(tap, ..)| *tap == place()).map_or("", |(_, id, _)| id);
    rsx! {
        div { "data-meter-showing":"{current}", role:"region", aria_label:"Live meter", style:"position:absolute;z-index:8;left:clamp(4px,{left}px,calc(100% - 246px));bottom:12px;width:240px;max-width:94%;max-height:96%;overflow:auto;box-sizing:border-box;padding:0 12px 12px;border:1px solid #444952;background:#191c22;color:#e7ebf1;border-radius:9px;font-size:13px;font-variant-numeric:tabular-nums;box-shadow:0 6px 22px #0008",
            div {style:"display:flex;align-items:center;gap:8px",
                strong {style:"flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap","{name}"}
                button {"data-meter-close":"",aria_label:"Close meter",style:"width:44px;height:44px;background:transparent;color:#dde1ec;font-size:19px",onclick:move |_|close.call(()),"×"}
            }
            div {style:"display:flex;gap:3px;margin-bottom:10px",
                for (at,id,label) in TAPS {
                    {let active=at==place();let color=if active{"#2362a2"}else{"#31353f"};
                    rsx!{button {"data-meter-point":"{id}",aria_pressed:"{active}",style:"flex:1;height:44px;border-radius:5px;color:white;background:{color};font-size:12px;padding:0 2px",onclick:move |_|if !active{place.set(at)},"{label}"}}}
                }
            }
            div {style:"color:#9faebf;font-size:12px;margin-bottom:6px",
                if levels_only { "Post-fader · live levels" } else { match &reading.figures {Err(why)=>rsx!{"{why}"},Ok(None)=>rsx!{"Waiting for audio"},Ok(Some(_))=>rsx!{"Last 3 seconds"}} }
            }
            for (label,unit,n) in rows {
                {let text=value(n);rsx!{div {style:"display:flex;align-items:center;height:24px",
                    span {style:"flex:1","{label}"} strong {"{text}"} span {style:"width:42px;margin-left:6px;color:#a9b4c3;font-size:11px","{unit}"}
                }}}
            }
            if let Some(db)=reading.reduction_db {
                div {"data-meter-gr":"",style:"margin-top:8px;color:#f6bc70;display:flex;justify-content:space-between",span{"Gain reduction"} strong{"{db:.1} dB"}}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project::Project as _;
    use render::Listening as _;

    #[test]
    fn strip_meter_points_keep_both_sides_of_the_home_feed() {
        let rows = level_rows(mixer::Levels {
            peak_left: 1.,
            peak_right: 0.5,
            rms_left: 0.25,
            rms_right: 0.,
            ..Default::default()
        });
        assert_eq!(rows[0].2, Some(0.));
        assert!((rows[1].2.unwrap() + 6.02).abs() < 0.01);
        assert!((rows[2].2.unwrap() + 12.04).abs() < 0.01);
        assert_eq!(rows[3].2, None);
    }

    #[test]
    fn strip_meter_points_measure_a_chosen_track() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("meter.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut wav = hound::WavWriter::create(&path, spec).unwrap();
        for n in 0..96_000 {
            wav.write_sample((f64::from(n) * std::f64::consts::TAU / 48.).sin() as f32 * 0.1)
                .unwrap();
        }
        wav.finalize().unwrap();
        let engine = crate::tests::common::engine();
        let track = TrackId(1);
        let item = audio_item::AudioItem::new(path.display().to_string()).item(item::ItemId(1), track, 0., 2.);
        engine
            .project
            .execute_all(vec![
                track::TrackAction::AddTrack {
                    track: track::Track::new(track, "Tone"),
                }
                .into(),
                item::ItemAction::AddItem { item }.into(),
                mixer::MixerAction::SetVolume {
                    id: mixer::StripId::Track(track),
                    gain: 0.5,
                }
                .into(),
            ])
            .unwrap();
        let mut lines = TAPS.map(|(tap, ..)| engine.strip_line(StripPoint { track, tap }));
        // Another card at the same point, which goes on when the first closes.
        let mut beside = engine.strip_line(StripPoint {
            track,
            tap: StripTap::Input,
        });
        for line in lines.iter_mut().chain([&mut beside]) {
            assert_eq!(line.read(), NOTHING);
        }
        engine.transport.execute(transport::TransportAction::Play).unwrap();
        engine.render_wav(48_000).unwrap();
        let [input, pre, post] = lines.each_mut().map(|line| line.read().figures.unwrap().unwrap());
        assert_eq!(beside.read().figures, Ok(Some(input)));
        let open = || {
            engine
                .listening
                .read_live_taps(render::ReadTaps {
                    point: None,
                    seconds: None,
                })
                .len()
        };
        assert_eq!(open(), 3);
        drop(lines);
        assert_eq!(open(), 0);
        assert_eq!(beside.read(), NOTHING);
        assert_eq!(open(), 1, "it's opened again for the card that's left");
        drop(beside);
        assert_eq!(open(), 0);
        assert!((input.integrated_lufs + 20.).abs() < 0.2);
        assert!((input.rms_dbfs - pre.rms_dbfs).abs() < 0.01);
        assert!((pre.rms_dbfs - post.rms_dbfs - 6.02).abs() < 0.05);
        assert!((post.crest_db - 3.01).abs() < 0.1);
        assert_eq!(engine.strip_reduction(track), None);
    }
}
