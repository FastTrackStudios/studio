//! Measure a frozen copy of the mix so the song clock and live meters can
//! continue. The peak is local to each 100 ms interval, never peak hold.
use crate::screen::Screen;
use dioxus::prelude::*;
use ebur128::{EbuR128, Mode};
use jobs::{Job, JobId, Jobs as _, JobsRef};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use window_parts::look;

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct Point {
    seconds: f64,
    position: String,
    integrated: Option<f64>,
    short_term: Option<f64>,
    true_peak: Option<f64>,
}

/// How much of the sound a short-term reading takes in, seconds.
const SHORT_TERM: f64 = 3.;

/// What's rendered to measure `range`, and how many seconds of it are before
/// that: the sound its first short-term readings take in, as far as the song
/// has any. Before the song itself there's none.
fn led_in(range: render::Range) -> (render::Range, f64) {
    let render::Range::Span { from, to } = range else {
        return (range, 0.);
    };
    let before = from.clamp(0., SHORT_TERM);
    (render::Range::Span { from: from - before, to }, before)
}

/// `range` of the song measured. `begun` is told which job its render is;
/// `stop` set, that ends, or never begins.
pub(crate) fn measure(
    engine: &studio_engine::Engine,
    tempo: &tempo_map::TempoMap,
    range: render::Range,
    stop: Arc<AtomicBool>,
    begun: impl FnOnce(JobId),
) -> Result<Vec<Point>, String> {
    let (rendered, before) = led_in(range);
    let (start, wav, _) = engine.render_range_wav(rendered, stop, begun).map_err(|e| e.to_string())?;
    let from = match range {
        render::Range::Span { from, .. } => from,
        _ => start,
    };
    analyse(&wav, before, from, tempo)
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

/// How far into `range` its render `job` is, percent: 0 in what's rendered
/// before it ([`led_in`]), none before the job has begun.
fn percent(job: &Job, range: render::Range) -> Option<u64> {
    let before = match led_in(range) {
        (render::Range::Span { from, to }, before) => (job.total as f64 * before / (to - from)).round() as u64,
        _ => 0,
    };
    let done = job.done.saturating_sub(before) * 100;
    done.checked_div(job.total.saturating_sub(before)).map(|percent| percent.min(100))
}

/// The window's measurement: let go of before it's done, its render stops.
struct Measuring {
    jobs: Option<JobsRef>,
    /// Its render's job, once that has begun.
    job: Arc<OnceLock<JobId>>,
    /// Let go of: its render ends, or never begins.
    left: Arc<AtomicBool>,
}

impl Measuring {
    fn job(&self) -> Option<Job> {
        let id = self.job.get()?;
        self.jobs.as_ref()?.list().into_iter().find(|job| job.id == *id)
    }
}

impl Drop for Measuring {
    fn drop(&mut self) {
        self.left.store(true, Ordering::Release);
        if let (Some(jobs), Some(id)) = (&self.jobs, self.job.get()) {
            // The status bar says it's stopping. Finished: nothing to stop.
            let _ = jobs.cancel(*id);
        }
    }
}

/// The points of `wav` past its first `before` seconds, which only the short
/// term hears: `from` seconds into the song, and on.
fn analyse(wav: &[u8], before: f64, from: f64, tempo: &tempo_map::TempoMap) -> Result<Vec<Point>, String> {
    let reader = hound::WavReader::new(std::io::Cursor::new(wav)).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    if spec.channels != 2 {
        return Err("Stereo master required".into());
    }
    let rate = spec.sample_rate;
    let mut meter = EbuR128::new(2, rate, Mode::I | Mode::TRUE_PEAK | Mode::HISTOGRAM).map_err(|e| e.to_string())?;
    let mut short_term = EbuR128::new(2, rate, Mode::S).map_err(|e| e.to_string())?;
    let mut samples = reader.into_samples::<f32>();
    let before = (before * f64::from(rate)).round() as usize * 2;
    let ahead: Vec<f32> = samples.by_ref().take(before).collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    short_term.add_frames_f32(&ahead).map_err(|e| e.to_string())?;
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
        short_term.add_frames_f32(&chunk).map_err(|e| e.to_string())?;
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
            short_term: short_term.loudness_shortterm().ok().filter(|v| v.is_finite()),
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
            "data-loudness-of": over().name(),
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
        let measuring = Measuring {
            jobs: engine.as_ref().map(|engine| engine.jobs.clone()),
            job: Arc::default(),
            left: Arc::default(),
        };
        let (job, left) = (measuring.job.clone(), measuring.left.clone());
        std::thread::spawn(move || {
            let begun = |id| {
                let _ = job.set(id);
            };
            let result = engine
                .ok_or_else(|| "No engine".to_string())
                .and_then(|engine| measure(&engine, &tempo, over.range(), left, begun));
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
                        let now = measuring.job().and_then(|job| percent(&job, over.range()));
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

    /// `frames` as the file a render gives.
    fn wav(frames: impl IntoIterator<Item = [f32; 2]>) -> Vec<u8> {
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
        for sample in frames.into_iter().flatten() {
            wav.write_sample(sample).unwrap();
        }
        wav.finalize().unwrap();
        bytes.into_inner()
    }

    /// Sample `n` of a steady 1 kHz.
    fn tone(n: u32) -> f32 {
        (std::f32::consts::TAU * (n % 48) as f32 / 48.).sin()
    }

    #[test]
    fn master_history_locates_a_peak_and_does_not_hold_it() {
        let song = wav((0..192000).map(|n| {
            let tone = tone(n) * 0.02;
            [tone, if n == 60200 { 0.8 } else { tone }]
        }));
        let points = analyse(&song, 0., 0., &tempo_map::TempoMap::default()).unwrap();
        assert_eq!(points.len(), 40);
        assert_eq!(points[12].seconds, 1.2);
        assert!(points[12].true_peak.unwrap() > -3.);
        assert!(points[13].true_peak.unwrap() < -30.);
        assert!(points[39].integrated.is_some() && points[39].short_term.is_some());
        assert_eq!(peak(&points, 240), 12);
        assert_eq!(peak(&points, 800), 39);
        let later = analyse(&song, 0., 8., &tempo_map::TempoMap::default()).unwrap();
        assert_eq!(
            (later[0].seconds, later[12].seconds),
            (8., 9.2),
            "a part of the song: where it is in it"
        );
        assert_ne!(later[0].position, points[0].position);
        let long = points.iter().cloned().cycle().take(3200).collect::<Vec<_>>();
        assert_eq!(peak(&long, 3), 12);
    }

    /// Only the short term reaches back before the part: the rest of a quiet
    /// one is its own, whatever is before it.
    #[test]
    fn what_comes_before_the_part_is_heard_by_its_short_term_alone() {
        let tempo = tempo_map::TempoMap::default();
        let quiet = |n| [tone(n) * 0.02; 2];
        let loud = (0..144000).map(|n| [tone(n) * 0.5; 2]);
        let part = analyse(&wav(loud.chain((0..96000).map(quiet))), 3., 8., &tempo).unwrap();
        let alone = analyse(&wav((0..96000).map(quiet)), 0., 8., &tempo).unwrap();
        assert_eq!((part.len(), alone.len()), (20, 20), "nothing of before is shown");
        for (part, alone) in part.iter().zip(&alone) {
            assert_eq!((part.seconds, &part.position), (alone.seconds, &alone.position));
            assert_eq!((part.integrated, part.true_peak), (alone.integrated, alone.true_peak));
            assert!(part.short_term > alone.short_term);
        }
    }

    /// A 2 s loop of a steady sound said its short term was 1.8 dB under its
    /// loudness, and other than the whole song said it was there.
    #[test]
    fn a_parts_short_term_is_what_it_is_there_in_the_song() {
        use project::Project as _;
        let engine = crate::start_engine(studio_engine::Config {
            output: studio_engine::Output::Offline,
            ..Default::default()
        })
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.wav");
        let sound: Vec<f32> = (0..7 * 48000).map(|n| tone(n) * 0.2).collect();
        audio_files::write_wav_f32(&path, 48000, &[sound]).unwrap();
        let track = track::Track::new(track::TrackId(1), "Tone");
        let item = audio_item::AudioItem::new(path.display().to_string()).item(item::ItemId(1), track.id, 0., 7.);
        let song = project::ProjectState::from_parts([track], [item]);
        engine.project.execute_all(song.building_actions()).unwrap();
        let measured = |range| {
            let mut job = None;
            let data = measure(&engine, &song.tempo, range, Arc::default(), |id| job = Some(id)).unwrap();
            assert!(job.is_some(), "it's told its render's job");
            data
        };
        let near = |a: Option<f64>, b: Option<f64>| (a.unwrap() - b.unwrap()).abs() < 0.1;
        let part = measured(render::Range::Span { from: 4., to: 6. });
        assert_eq!((part.len(), part[0].seconds), (20, 4.));
        let [integrated, ..] = whole(&part);
        assert!(part.iter().all(|p| near(p.short_term, integrated)), "{part:?}");
        // Not 3 s into the song yet: what there is.
        let whole_song = measured(render::Range::WholeSong);
        let early = measured(render::Range::Span { from: 1., to: 2. });
        assert_eq!((early.len(), early[0].seconds), (10, 1.));
        for (part, song) in early.iter().zip(&whole_song[10..]) {
            assert!(near(part.short_term, song.short_term), "{part:?}, {song:?}");
        }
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

    /// Another part picked while the plug-ins were being found: both renders
    /// began, and the new one's window showed the first's progress and
    /// stopped that one.
    #[test]
    fn each_measurement_shows_its_own_render_and_stops_it_as_its_left() {
        let jobs: JobsRef = Arc::new(jobs_fake::BoardJobs::new());
        let measuring = || Measuring {
            jobs: Some(jobs.clone()),
            job: Arc::default(),
            left: Arc::default(),
        };
        let song = render::Range::WholeSong;
        let (first, second) = (measuring(), measuring());
        let theirs = jobs.start("Rendering".into(), 100, true);
        first.job.set(theirs).unwrap();
        assert_eq!(second.job(), None, "another's isn't it");
        let ours = jobs.start("Rendering".into(), 0, true);
        second.job.set(ours).unwrap();
        assert_eq!(second.job().and_then(|job| percent(&job, song)), None, "not begun");
        jobs.progress(ours, 30, 120).unwrap();
        assert_eq!(second.job().and_then(|job| percent(&job, song)), Some(25));
        let (first_left, second_left) = (first.left.clone(), second.left.clone());
        drop(second);
        assert_eq!([&first_left, &second_left].map(|left| left.load(Ordering::Acquire)), [false, true]);
        assert_eq!([theirs, ours].map(|id| jobs.is_cancelled(id)), [false, true]);
        drop(first);
        assert!(first_left.load(Ordering::Acquire) && jobs.is_cancelled(theirs));
    }

    #[test]
    fn how_far_it_is_is_of_the_part_not_of_whats_before_it() {
        let job = |done| Job {
            id: JobId(1),
            label: "Rendering".into(),
            done,
            total: 5 * 48000,
            cancellable: true,
            cancelled: false,
        };
        let part = render::Range::Span { from: 8., to: 10. };
        let far = [1, 3, 4, 5].map(|seconds| percent(&job(seconds * 48000), part));
        assert_eq!(far, [0, 0, 50, 100].map(Some));
        assert_eq!(led_in(render::Range::Span { from: 1., to: 2. }).1, 1., "the song starts there");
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
        let state = engine.project.state();
        let data = measure(&engine, &state.tempo, render::Range::WholeSong, Arc::default(), |_| {}).unwrap();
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
