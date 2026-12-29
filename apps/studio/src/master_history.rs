//! Measure a frozen copy of the mix so the song clock and live meters can
//! continue. The peak is local to each 100 ms interval, never peak hold.
use crate::screen::Screen;
use dioxus::prelude::*;
use ebur128::{EbuR128, Mode};
use jobs::{Job, JobId, Jobs as _, JobsRef};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use window_parts::look;

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct Point {
    seconds: f64,
    position: String,
    integrated: Option<f64>,
    short_term: Option<f64>,
    true_peak: Option<f64>,
}

pub(crate) fn measure(engine: &studio_engine::Engine, tempo: &tempo_map::TempoMap, range: render::Range) -> Result<Vec<Point>, String> {
    let (from, wav, _) = engine.render_range_wav(range).map_err(|e| e.to_string())?;
    analyse(&wav, from, tempo)
}

/// What is measured: the song, or the part of it being mixed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Over {
    Song,
    Selection(f64, f64),
    Loop(f64, f64),
}

impl Over {
    /// The part being mixed: the time selection, else the loop when it's on.
    fn part(selection: Option<timeline::Range>, shown: &crate::screen::Shown) -> Option<Over> {
        let selection = selection.map(|range| Over::Selection(range.start, range.end));
        let looped = || shown.loop_range.filter(|_| shown.looping).map(|(from, to)| Over::Loop(from, to));
        selection.or_else(looped).filter(|over| match *over {
            Over::Selection(from, to) | Over::Loop(from, to) => to > from,
            Over::Song => true,
        })
    }

    fn range(self) -> render::Range {
        match self {
            Over::Song => render::Range::WholeSong,
            Over::Selection(from, to) | Over::Loop(from, to) => render::Range::Span { from, to },
        }
    }

    fn name(self) -> &'static str {
        match self {
            Over::Song => "Song",
            Over::Selection(..) => "Selection",
            Over::Loop(..) => "Loop",
        }
    }
}

/// The render the window waits for, among the engine's `jobs`: the first
/// begun after `last`, the newest one there was as it was asked for.
fn begun_after(last: Option<JobId>, jobs: &[Job]) -> Option<&Job> {
    let ours = jobs
        .iter()
        .filter(|job| job.label == "Rendering" && Some(job.id.0) > last.map(|id| id.0));
    ours.min_by_key(|job| job.id.0)
}

/// How far `job` is, percent; none before it has begun.
fn percent(job: &Job) -> Option<u64> {
    (job.done * 100).checked_div(job.total).map(|percent| percent.min(100))
}

/// The window's measurement: shut before it's done, the render stops.
struct Measuring {
    jobs: Option<JobsRef>,
    /// The newest job there was when it was asked for.
    last: Option<JobId>,
    /// Shut: a render not begun yet isn't.
    left: Arc<AtomicBool>,
}

impl Measuring {
    fn job(&self) -> Option<Job> {
        begun_after(self.last, &self.jobs.as_ref()?.list()).cloned()
    }
}

impl Drop for Measuring {
    fn drop(&mut self) {
        self.left.store(true, Ordering::Release);
        if let (Some(jobs), Some(job)) = (&self.jobs, self.job()) {
            // Finished between the two: nothing to stop.
            let _ = jobs.cancel(job.id);
        }
    }
}

/// The points of `wav`, which starts `from` seconds into the song.
fn analyse(wav: &[u8], from: f64, tempo: &tempo_map::TempoMap) -> Result<Vec<Point>, String> {
    let reader = hound::WavReader::new(std::io::Cursor::new(wav)).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    if spec.channels != 2 {
        return Err("Stereo master required".into());
    }
    let rate = spec.sample_rate;
    let mut meter = EbuR128::new(2, rate, Mode::S | Mode::I | Mode::TRUE_PEAK | Mode::HISTOGRAM).map_err(|e| e.to_string())?;
    let mut samples = reader.into_samples::<f32>();
    let mut data = Vec::new();
    let mut frame = 0;
    let mut chunk = Vec::with_capacity(rate as usize / 5);
    loop {
        chunk.clear();
        for x in samples.by_ref().take((rate as usize / 10) * 2) {
            chunk.push(x.map_err(|e| e.to_string())?)
        }
        if chunk.is_empty() {
            break;
        }
        meter.add_frames_f32(&chunk).map_err(|e| e.to_string())?;
        let peak = meter
            .prev_true_peak(0)
            .map_err(|e| e.to_string())?
            .max(meter.prev_true_peak(1).map_err(|e| e.to_string())?);
        let seconds = from + frame as f64 / f64::from(rate);
        frame += chunk.len() / 2;
        data.push(Point {
            seconds,
            position: tempo.bar_at(time::Seconds(seconds)).to_string(),
            integrated: meter.loudness_global().ok().filter(|v| v.is_finite()),
            short_term: meter.loudness_shortterm().ok().filter(|v| v.is_finite()),
            true_peak: (peak > 0.).then(|| 20. * peak.log10()),
        });
    }
    if data.is_empty() {
        return Err("Empty master".into());
    }
    Ok(data)
}

/// All of it: its integrated loudness, its loudest short term and its
/// highest true peak.
fn whole(data: &[Point]) -> [Option<f64>; 3] {
    let most = |read: fn(&Point) -> Option<f64>| data.iter().filter_map(read).reduce(f64::max);
    [
        data.last().and_then(|p| p.integrated),
        most(|p| p.short_term),
        most(|p| p.true_peak),
    ]
}

/// The plot's lowest level.
const FLOOR: f64 = -56.;

/// The points to a second past the last one the plot can show: a render runs
/// on in silence to the project's end, and the song is to fill the picture.
fn sounding(mut data: Vec<Point>) -> Vec<Point> {
    let loud = |p: &Point| [p.true_peak, p.short_term].into_iter().flatten().any(|db| db > FLOOR);
    if let Some(last) = data.iter().rposition(loud) {
        data.truncate(last + 11);
    }
    data
}

/// The curves' colours, and their numbers': integrated, short term, true peak.
const COLOURS: [&str; 3] = ["#e8eaf0", "#6eb7ff", "#ffb569"];

fn peak(data: &[Point], column: usize) -> usize {
    let start = column.min(799) * data.len() / 800;
    let end = ((column.min(799) + 1) * data.len() / 800).max(start + 1);
    (start..end)
        .max_by(|&a, &b| {
            data[a]
                .true_peak
                .partial_cmp(&data[b].true_peak)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(start)
}

fn curve(data: &[Point], read: fn(&Point) -> Option<f64>) -> String {
    use std::fmt::Write;
    let mut path = String::new();
    let mut pen = 'M';
    for x in 0..800 {
        let Some(db) = read(&data[peak(data, x)]) else {
            pen = 'M';
            continue;
        };
        let y = (4. - db).clamp(0., 4. - FLOOR) * 4.;
        let _ = write!(path, "{pen}{x},{y:.1}");
        pen = 'L';
    }
    path
}
#[component]
pub(crate) fn Window() -> Element {
    let screen: Screen = use_context();
    if !(screen.master_history)() {
        return rsx! {};
    }
    rsx! {Panel{}}
}
/// What has been measured since the window was opened, each once.
type Measured = Vec<(Over, Result<Arc<Vec<Point>>, String>)>;

#[component]
fn Panel() -> Element {
    let screen: Screen = use_context();
    let mut open = screen.master_history;
    let part = use_hook(|| Over::part(screen.timeline.peek().presence.time_selection, &screen.transport.peek()));
    // What's being mixed first: it's sooner measured, too.
    let mut over = use_signal(|| part.unwrap_or(Over::Song));
    let measured = use_signal(Measured::new);
    let mut index = use_signal(|| 0usize);
    let ready = use_memo(move || {
        measured
            .read()
            .iter()
            .find(|(of, _)| *of == over())
            .map(|(_, result)| result.clone())
    });
    let go = use_callback(move |at: f64| {
        screen.run(timeline::TimelineAction::SetEditCursor { at }.into());
        screen.run_action(transport::TransportAction::Seek { seconds: at }.into());
    });
    crate::screen::use_dialog_keys();
    let onkey = move |e: KeyboardEvent| {
        if let Some(Ok(data)) = ready.read().as_ref() {
            let i = index();
            match e.key().to_string().as_str() {
                "ArrowLeft" => index.set(i.saturating_sub(1)),
                "ArrowRight" => index.set((i + 1).min(data.len() - 1)),
                "Enter" => go.call(data[i].seconds),
                _ => {}
            }
        }
    };
    let offered: Vec<Over> = part.into_iter().chain([Over::Song]).collect();
    rsx! {
        crate::dialogs::Escape { close: move |_| open.set(false) }
        window_parts::Dialog { title: "Master loudness", width: 834, onclose: move |()| open.set(false), onkey,
            beside: part.map(|_| rsx! {
                window_parts::Choices {
                    mark: "loudness-of",
                    names: offered.iter().map(|over| over.name().to_owned()).collect::<Vec<_>>(),
                    lit: offered.iter().position(|one| *one == over()).into_iter().collect::<Vec<_>>(),
                    onpick: move |n: usize| {
                        index.set(0);
                        over.set(offered[n]);
                    },
                }
            }),
            // Another picked is measured, or drawn, from its start.
            for one in [over()] {
                Reading { key: "{one:?}", over: one, measured, ready, index, go }
            }
        }
    }
}

#[component]
fn Reading(
    over: Over,
    measured: Signal<Measured>,
    ready: ReadSignal<Option<Result<Arc<Vec<Point>>, String>>>,
    index: Signal<usize>,
    go: Callback<f64>,
) -> Element {
    match ready() {
        None => rsx! { Measure { over, measured } },
        Some(Err(why)) => rsx! { Said { "{why}" } },
        Some(Ok(data)) => rsx! { Plot { data, index, go } },
    }
}

/// `over` being measured, and how far it is; another picked, or the window
/// shut, stops it.
#[component]
fn Measure(over: Over, measured: Signal<Measured>) -> Element {
    let screen: Screen = use_context();
    let mut done = use_signal(|| None::<u64>);
    use_hook(|| {
        let engine = screen.platform.hub.as_ref().map(|h| h.borrow().engine().clone());
        let tempo = screen.project.peek().tempo.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let jobs = engine.as_ref().map(|engine| engine.jobs.clone());
        let last = jobs
            .as_ref()
            .and_then(|jobs| jobs.list().iter().map(|job| job.id).max_by_key(|id| id.0));
        let left = Arc::new(AtomicBool::new(false));
        let measuring = Measuring {
            jobs,
            last,
            left: left.clone(),
        };
        std::thread::spawn(move || {
            let result = engine
                .filter(|_| !left.load(Ordering::Acquire))
                .ok_or_else(|| "No engine".to_string())
                .and_then(|engine| measure(&engine, &tempo, over.range()));
            // The window is shut: nobody waits for it.
            let _ = tx.send(result.map(|data| Arc::new(if over == Over::Song { sounding(data) } else { data })));
        });
        // Dropped with this, the measurement with it.
        spawn(async move {
            loop {
                match rx.try_recv() {
                    Ok(result) => {
                        measured.write().push((over, result));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        let now = measuring.job().as_ref().and_then(percent);
                        if now.is_some() && *done.peek() != now {
                            done.set(now);
                        }
                        futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
                    }
                    Err(_) => {
                        measured.write().push((over, Err("Measurement interrupted".into())));
                        break;
                    }
                }
            }
        });
    });
    let what = over.name().to_lowercase();
    rsx! {
        Said {
            div { role: "status", "data-master-history": "measuring",
                {done().map_or_else(|| "Getting the song ready…".to_owned(), |percent| format!("Measuring the {what}… {percent}%"))}
            }
            div { style: "width:420px; max-width:100%; height:4px; border-radius:2px; background:{look::GROUND};",
                div { style: "width:{done().unwrap_or(0)}%; height:4px; border-radius:2px; background:{look::LIT};" }
            }
            div { "Closing this window stops it." }
        }
    }
}

/// Words where the plot will be, at its size: the window doesn't jump.
#[component]
fn Said(children: Element) -> Element {
    rsx! {
        div { class: "fts-w-note", style: "height:270px; display:flex; flex-direction:column; gap:12px; align-items:center; justify-content:center;", {children} }
    }
}

#[component]
fn Plot(data: Arc<Vec<Point>>, mut index: Signal<usize>, go: Callback<f64>) -> Element {
    let paths = use_hook(|| {
        [
            curve(&data, |p| p.integrated),
            curve(&data, |p| p.short_term),
            curve(&data, |p| p.true_peak),
        ]
    });
    let all = use_hook(|| whole(&data));
    let row = &data[index()];
    let x = index() * 800 / data.len();
    let text = |v: Option<f64>| v.map_or_else(|| "—".into(), |v| format!("{v:.1}").replace('-', "−"));
    let hover = data.clone();
    let click = data.clone();
    rsx! {
        // All that was measured first; what's under the pointer at the far end.
        div{style:"display:flex;align-items:baseline;gap:18px;font-variant-numeric:tabular-nums;white-space:nowrap;",
            for (n,(name,unit)) in [("Integrated","LUFS"),("Short term max","LUFS"),("True peak max","dBTP")].into_iter().enumerate() {
                span{"data-master-history":"{name}",style:"color:{COLOURS[n]};","{name} " strong{"{text(all[n])}"} " {unit}"}
            }
            div{style:"flex:1;"}
            strong{"{row.position}"}
            for (n,value) in [row.integrated,row.short_term,row.true_peak].into_iter().enumerate() {
                span{style:"color:{COLOURS[n]};min-width:40px;text-align:right;","{text(value)}"}
            }
        }
        div{style:"overflow:auto;",
            div{style:"position:relative;width:800px;height:240px;cursor:crosshair;background:#111214;",
                "data-master-history":"plot",
                onmousemove:move|e|index.set(peak(&hover,e.element_coordinates().x as usize)),
                onclick:move|e|{let i=peak(&click,e.element_coordinates().x as usize);index.set(i);go.call(click[i].seconds);},
                svg{width:"800",height:"240",style:"pointer-events:none;",
                    for db in [0, -12,-24,-36,-48]{
                        line{x1:0,x2:800,y1:(4-db)*4,y2:(4-db)*4,stroke:"#343b43"}
                    }
                    for (d,color) in paths.iter().zip(COLOURS){
                        path{d:"{d}",stroke:color,stroke_width:"1.5",fill:"none"}
                    }
                    line{x1:x,x2:x,y1:0,y2:240,stroke:"white"}
                }
                // In the window's own font, on the plot's ground so no curve runs through them.
                for db in [0, 12, 24, 36, 48] {
                    div{style:"position:absolute;left:4px;top:{4 * db + 1}px;padding:0 3px;border-radius:3px;background:#111214;color:#969eab;font-size:10px;line-height:14px;pointer-events:none;",
                        if db == 0 { "0" } else { "−{db}" }
                    }
                }
            }
        }
        div{style:"display:flex;justify-content:space-between;color:#aab4c0;",
            for i in 0..=4 {span{"{data[i*(data.len()-1)/4].position}"}}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn master_history_locates_a_peak_and_does_not_hold_it() {
        let mut bytes = std::io::Cursor::new(Vec::new());
        let mut wav = hound::WavWriter::new(
            &mut bytes,
            hound::WavSpec {
                channels: 2,
                sample_rate: 48000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for n in 0..192000 {
            let tone = (std::f32::consts::TAU * n as f32 / 48.).sin() * 0.02;
            wav.write_sample(tone).unwrap();
            wav.write_sample(if n == 60200 { 0.8 } else { tone }).unwrap();
        }
        wav.finalize().unwrap();
        let points = analyse(bytes.get_ref(), 0., &tempo_map::TempoMap::default()).unwrap();
        assert_eq!(points.len(), 40);
        assert_eq!(points[12].seconds, 1.2);
        assert!(points[12].true_peak.unwrap() > -3.);
        assert!(points[13].true_peak.unwrap() < -30.);
        assert!(points[39].integrated.is_some() && points[39].short_term.is_some());
        assert_eq!(peak(&points, 240), 12);
        assert_eq!(peak(&points, 800), 39);
        let later = analyse(bytes.get_ref(), 8., &tempo_map::TempoMap::default()).unwrap();
        assert_eq!(
            (later[0].seconds, later[12].seconds),
            (8., 9.2),
            "a part of the song: where it is in it"
        );
        assert_ne!(later[0].position, points[0].position);
        let long = points.iter().cloned().cycle().take(3200).collect::<Vec<_>>();
        assert_eq!(peak(&long, 3), 12);
    }

    #[test]
    fn the_part_being_mixed_is_the_selection_else_the_loop_when_its_on() {
        let mut shown = crate::screen::Shown {
            loop_range: Some((80., 100.)),
            ..Default::default()
        };
        assert_eq!(Over::part(None, &shown), None, "a loop that's off is no part");
        shown.looping = true;
        assert_eq!(Over::part(None, &shown), Some(Over::Loop(80., 100.)));
        let selection = timeline::Range { start: 4., end: 6. };
        let part = Over::part(Some(selection), &shown).unwrap();
        assert_eq!(part, Over::Selection(4., 6.));
        assert_eq!(part.range(), render::Range::Span { from: 4., to: 6. });
        let nothing = timeline::Range { start: 4., end: 4. };
        assert_eq!(Over::part(Some(nothing), &Default::default()), None);
    }

    #[test]
    fn the_whole_song_is_said_and_the_silence_after_it_is_left_out() {
        let point = |n: u32, short, peak| Point {
            seconds: f64::from(n) / 10.,
            position: String::new(),
            integrated: Some(-14.),
            short_term: Some(short),
            true_peak: Some(peak),
        };
        let mut mix: Vec<Point> = (0..100).map(|n| point(n, -16., -3.)).collect();
        mix[40] = point(40, -11.5, -0.4);
        assert_eq!(whole(&mix), [Some(-14.), Some(-11.5), Some(-0.4)]);
        assert_eq!(sounding(mix.clone()).len(), 100, "sound to the end");
        mix.extend((100..900).map(|n| point(n, -90., -80.)));
        assert_eq!(sounding(mix.clone()).len(), 110, "and a second");
        assert_eq!(whole(&sounding(mix)), [Some(-14.), Some(-11.5), Some(-0.4)]);
        let silent: Vec<Point> = (0..20).map(|n| point(n, -90., -80.)).collect();
        assert_eq!(sounding(silent).len(), 20, "nothing sounds: all of it");
    }

    #[test]
    fn the_window_waits_for_its_own_render_and_stops_it_as_it_shuts() {
        let jobs: JobsRef = Arc::new(jobs_fake::BoardJobs::new());
        let before = jobs.start("Rendering".into(), 100, true);
        let measuring = Measuring {
            jobs: Some(jobs.clone()),
            last: Some(before),
            left: Arc::default(),
        };
        assert_eq!(measuring.job(), None, "an export going on isn't it");
        let peaks = jobs.start("Loading waveforms".into(), 5, true);
        let ours = jobs.start("Rendering".into(), 0, true);
        assert_eq!(measuring.job().as_ref().and_then(percent), None, "not begun");
        jobs.progress(ours, 30, 120).unwrap();
        assert_eq!(measuring.job().as_ref().and_then(percent), Some(25));
        let left = measuring.left.clone();
        drop(measuring);
        assert!(left.load(Ordering::Acquire));
        assert_eq!([before, peaks, ours].map(|id| jobs.is_cancelled(id)), [false, false, true]);
    }

    #[test]
    #[ignore = "Needs a scratch mix"]
    fn master_history_song() {
        let engine = crate::start_engine(studio_engine::Config {
            output: studio_engine::Output::Offline,
            ..Default::default()
        })
        .unwrap();
        let path = std::path::PathBuf::from(std::env::var_os("HISTORY_RPP").unwrap());
        engine.open_song_file(&path).unwrap();
        use project::Project;
        let data = measure(&engine, &engine.project.state().tempo, render::Range::WholeSong).unwrap();
        let i = (0..data.len())
            .max_by(|&a, &b| data[a].true_peak.partial_cmp(&data[b].true_peak).unwrap())
            .unwrap();
        println!("maximum {:?}, end {:?}", data[i], data.last());
        fn plot_test() -> Element {
            let data = use_context::<Arc<Vec<Point>>>();
            let index = use_signal(|| use_context_index(&data));
            rsx! {div{style:"background:#202328;color:white;padding:18px;",Plot{data,index,go:move |_|{}}}}
        }
        fn use_context_index(data: &[Point]) -> usize {
            (0..data.len())
                .max_by(|&a, &b| data[a].true_peak.partial_cmp(&data[b].true_peak).unwrap())
                .unwrap()
        }
        let dom = VirtualDom::new(plot_test).with_root_context(Arc::new(data));
        let mut window = headless_window::Headless::new(dom, (840, 340), 0.);
        window.settle(20.);
        let p = window.pixels();
        let mut enc = png::Encoder::new(
            std::fs::File::create(path.with_extension("history.png")).unwrap(),
            p.width,
            p.height,
        );
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&p.rgba).unwrap();
    }
}
