//! One optional meter beside a channel. Reading a tap analyses the audio
//! it kept, so opening, measuring and closing all happen off the UI thread.
use super::*;
use render::{Listening as _, Point, ReadTaps, Tap};
use std::sync::mpsc;
use std::time::Duration;
use track::TrackId;

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Input,
    Pre,
    Post,
}

impl Place {
    fn point(self, track: TrackId) -> Point {
        let at = match self {
            Self::Input => Tap::Input,
            Self::Pre => Tap::PostFx,
            Self::Post => Tap::PostFader,
        };
        Point { track, at }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Pre => "pre",
            Self::Post => "post",
        }
    }
}

type Sample = Result<Option<render::Figures>, String>;

fn read(listening: &render::ListeningRef, point: &Point) -> Option<render::TapReading> {
    listening
        .read_live_taps(ReadTaps {
            point: Some(point.clone()),
            seconds: Some(3.),
        })
        .pop()
}

fn follow(listening: render::ListeningRef, track: TrackId, requests: mpsc::Receiver<Place>, samples: mpsc::SyncSender<(Place, Sample)>) {
    let Ok(mut place) = requests.recv() else { return };
    loop {
        let point = place.point(track);
        // Another panel may already own this point. Never close its tap.
        let own = read(&listening, &point).is_none();
        let opened = if own {
            listening
                .open_live_tap(point.clone(), Some(3.))
                .map(|_| ())
                .map_err(|e| e.to_string())
        } else {
            Ok(())
        };
        let next = loop {
            let result = opened.clone().and_then(|()| {
                read(&listening, &point)
                    .map(|reading| reading.figures)
                    .ok_or_else(|| "Tap closed".into())
            });
            if let Err(mpsc::TrySendError::Disconnected(_)) = samples.try_send((place, result)) {
                break None;
            }
            match requests.recv_timeout(Duration::from_millis(250)) {
                Ok(next) => break Some(next),
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        if own && opened.is_ok() {
            listening.close_live_tap(point);
        }
        let Some(next) = next else { break };
        place = next;
    }
}

/// Largest reported reduction, in dB. Silence on a reporting compressor
/// is distinct from a chain with no reduction telemetry.
pub(crate) fn reduction(engine: &studio_engine::Engine, project: &ProjectState, track: TrackId) -> Option<f32> {
    project
        .effects
        .chain(effect_chains::Owner::Track(track))?
        .lanes
        .iter()
        .flat_map(|lane| &lane.blocks)
        .filter(|b| !b.bypass && !b.unloaded && matches!(b.kind.processor().to_string().as_str(), "fts:comp" | "fts:de-esser"))
        .filter_map(|b| Some(engine.compressor_meters(b.id.parse().ok()?).ok()??.gr_db))
        .filter(|db| db.is_finite())
        .reduce(f32::max)
}

fn home_rows(levels: mixer::Levels) -> [(&'static str, &'static str, Option<f64>); 4] {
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
    let local = engine.is_some() && !remote;
    let mut place = use_signal(|| Place::Post);
    let mut shown = use_signal(|| Ok(None) as Sample);
    let mut gr = use_signal(|| None::<f32>);
    let (send, receive) = use_hook(|| {
        let (send, requests) = mpsc::channel();
        let (samples, receive) = mpsc::sync_channel(1);
        if let Some(engine) = &engine
            && local
        {
            let listening = engine.listening.clone();
            let _ = std::thread::Builder::new()
                .name("strip meter".into())
                .spawn(move || follow(listening, track, requests, samples));
        }
        (send, std::rc::Rc::new(receive))
    });
    use_effect(move || {
        let next = place();
        shown.set(if send.send(next).is_ok() {
            Ok(None)
        } else {
            Err("Tap unavailable".into())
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
                    || local != engine.as_ref().is_some_and(|engine| !engine.is_elsewhere())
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
                let next = engine
                    .as_ref()
                    .filter(|_| local)
                    .and_then(|engine| reduction(engine, &project.peek(), track))
                    .map(|v| (v * 10.).round() / 10.);
                if *gr.peek() != next {
                    gr.set(next);
                }
                futures_timer::Delay::new(Duration::from_millis(100)).await;
            }
        }
    });
    let name = project.read().tracks.get(track).map(|t| t.name.clone()).unwrap_or_default();
    let reading = shown.read();
    let figures = reading.as_ref().ok().and_then(Option::as_ref);
    let value = |n: Option<f64>| {
        n.filter(|v| v.is_finite() && *v > render::SILENCE)
            .map_or_else(|| "—".to_string(), |v| format!("{v:.1}"))
    };
    let home = !local && place() == Place::Post;
    let rows = if home {
        let levels = screen
            .levels
            .read()
            .iter()
            .find(|(id, _)| *id == mixer::StripId::Track(track))
            .map(|(_, levels)| *levels)
            .unwrap_or_default();
        home_rows(levels)
    } else {
        [
            ("Loudness", "LUFS", figures.map(|f| f.loudness.integrated_lufs)),
            ("True peak", "dBTP", figures.map(|f| f.loudness.true_peak_dbtp)),
            ("RMS", "dBFS", figures.map(|f| f.rms_dbfs)),
            ("Crest", "dB", figures.map(|f| f.crest_db)),
        ]
    };
    let current = place().id();
    rsx! {
        div { "data-meter-showing":"{current}", role:"region", aria_label:"Live meter", style:"position:absolute;z-index:8;left:clamp(4px,{left}px,calc(100% - 246px));bottom:12px;width:240px;max-width:94%;max-height:96%;overflow:auto;box-sizing:border-box;padding:0 12px 12px;border:1px solid #444952;background:#191c22;color:#e7ebf1;border-radius:9px;font-size:13px;font-variant-numeric:tabular-nums;box-shadow:0 6px 22px #0008",
            div {style:"display:flex;align-items:center;gap:8px",
                strong {style:"flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap","{name}"}
                button {"data-meter-close":"",aria_label:"Close meter",style:"width:44px;height:44px;background:transparent;color:#dde1ec;font-size:19px",onclick:move |_|close.call(()),"×"}
            }
            if !remote { div {style:"display:flex;gap:3px;margin-bottom:10px",
                for (at,label) in [(Place::Input,"Input"),(Place::Pre,"Pre-fader"),(Place::Post,"Post-fader")] {
                    {let id=at.id();let active=at==place();let color=if active{"#2362a2"}else{"#31353f"};
                    rsx!{button {"data-meter-point":"{id}",aria_pressed:"{active}",style:"flex:1;height:44px;border-radius:5px;color:white;background:{color};font-size:12px;padding:0 2px",onclick:move |_|if !active{place.set(at)},"{label}"}}}
                }
            }
            }
            div {style:"color:#9faebf;font-size:12px;margin-bottom:6px",
                if home { "Post-fader · live levels" } else { match &*reading {Err(why)=>rsx!{"{why}"},Ok(None)=>rsx!{"Waiting for audio"},Ok(Some(_))=>rsx!{"Last 3 seconds"}} }
            }
            for (label,unit,n) in rows {
                {let text=value(n);rsx!{div {style:"display:flex;align-items:center;height:24px",
                    span {style:"flex:1","{label}"} strong {"{text}"} span {style:"width:42px;margin-left:6px;color:#a9b4c3;font-size:11px","{unit}"}
                }}}
            }
            if let Some(db)=gr() {
                div {"data-meter-gr":"",style:"margin-top:8px;color:#f6bc70;display:flex;justify-content:space-between",span{"Gain reduction"} strong{"{db:.1} dB"}}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project::Project as _;

    #[test]
    fn strip_meter_points_keep_both_sides_of_the_home_feed() {
        let rows = home_rows(mixer::Levels {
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
        let points = [Place::Input, Place::Pre, Place::Post].map(|place| place.point(track));
        for point in &points {
            engine.listening.open_live_tap(point.clone(), Some(3.)).unwrap();
        }
        engine.transport.execute(transport::TransportAction::Play).unwrap();
        engine.render_wav(48_000).unwrap();
        let [input, pre, post] = points.map(|point| {
            let figures = read(&engine.listening, &point).unwrap().figures.unwrap();
            assert!(engine.listening.close_live_tap(point));
            figures
        });
        assert!((input.loudness.integrated_lufs + 20.).abs() < 0.2);
        assert!((input.rms_dbfs - pre.rms_dbfs).abs() < 0.01);
        assert!((pre.rms_dbfs - post.rms_dbfs - 6.02).abs() < 0.05);
        assert!((post.crest_db - 3.01).abs() < 0.1);
        assert_eq!(reduction(&engine, &engine.project.state(), track), None);
    }
}
