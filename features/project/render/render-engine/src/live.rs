//! Renders in the background, followed as they go: the reports this
//! engine keeps ([`Renders`], the last few), what a render's thread tells
//! its report ([`Watcher`]: each block's peaks and the master's meter, each
//! file measured as written), and how a report starts ([`report_for`]) and
//! is kept ([`kept_path`]).

use std::{
    sync::{Arc, Mutex, PoisonError, atomic::AtomicBool},
    time::Instant,
};

use render::{FileMark, FileReport, Meter, Phase, PlannedFile, RenderId, RenderMix, RenderReport, Series, SongNow};

use crate::stats::{Slicer, file_stats, meter_after, slice_seconds};

/// How many reports are kept: the newest.
const KEPT: usize = 8;

/// How often a render's report is brought up to date while it renders:
/// often enough for the window's 60 frames a second to look smooth.
const TELL_EVERY_S: f64 = 1.0 / 30.0;

/// A render's report, what stops it, and its thread while it runs.
pub struct Kept {
    pub report: RenderReport,
    pub stop: Arc<AtomicBool>,
    pub thread: Option<std::thread::JoinHandle<()>>,
}

/// The renders this engine has made, oldest first.
#[derive(Default)]
pub struct Renders {
    next: RenderId,
    pub kept: Vec<Kept>,
}

impl Renders {
    /// A new render's number.
    pub fn next_id(&mut self) -> RenderId {
        self.next += 1;
        self.next
    }

    /// `report` kept, the oldest past [`KEPT`] let go.
    pub fn keep(&mut self, report: RenderReport, stop: Arc<AtomicBool>) {
        self.kept.push(Kept {
            report,
            stop,
            thread: None,
        });
        let over = self.kept.len().saturating_sub(KEPT);
        self.kept.drain(..over);
    }

    /// Render `id`'s, or the newest.
    pub fn get_mut(&mut self, id: Option<RenderId>) -> Option<&mut Kept> {
        match id {
            Some(id) => self.kept.iter_mut().find(|kept| kept.report.id == id),
            None => self.kept.last_mut(),
        }
    }

    /// Whether one is rendering.
    #[must_use]
    pub fn running(&self) -> bool {
        self.kept.iter().any(|kept| kept.report.phase.running())
    }
}

/// The song's regions and markers over `file`, from its start.
fn marks_over(song: &SongNow, file: &PlannedFile) -> Vec<FileMark> {
    let regions = song
        .marks
        .regions()
        .iter()
        .filter(|region| region.end > file.from && region.start < file.to)
        .map(|region| FileMark {
            name: region.name.clone(),
            at_s: (region.start - file.from).max(0.0),
            end_s: Some((region.end.min(file.to)) - file.from),
        });
    let markers = song
        .marks
        .markers()
        .iter()
        .filter(|marker| marker.at >= file.from && marker.at <= file.to)
        .map(|marker| FileMark {
            name: marker.name.clone(),
            at_s: marker.at - file.from,
            end_s: None,
        });
    regions.chain(markers).collect()
}

/// A render's report as it starts: its files, each its length, slices
/// and marks, none rendered.
#[must_use]
pub fn report_for(id: RenderId, request: RenderMix, song: &SongNow, files: &[PlannedFile]) -> RenderReport {
    RenderReport {
        id,
        format: render::format_line(request.request.format),
        folder: song.folder.clone(),
        files: files
            .iter()
            .map(|file| {
                let length_s = (file.to - file.from).max(0.0);
                FileReport {
                    losses: vec![],
                    path: file.path.clone(),
                    length_s,
                    series: Series {
                        slice_s: slice_seconds(length_s),
                        ..Series::default()
                    },
                    stats: None,
                    marks: marks_over(song, file),
                }
            })
            .collect(),
        request,
        phase: Phase::Running { file: 0 },
        progress: 0.0,
        elapsed_s: 0.0,
        rendered_s: 0.0,
        // The mix is stereo: its meter is, whatever the files are.
        meter: Meter::silent(2),
        saved: None,
    }
}

/// Where a report is kept beside its files: the first file's name,
/// `.render.json` (`Renders/Song.wav` → `Renders/Song.render.json`).
#[must_use]
pub fn saved_path(report: &RenderReport, extension: &str) -> Option<String> {
    let first = &report.files.first()?.path;
    let stem = first.rsplit_once('.').map_or(first.as_str(), |(stem, _)| stem);
    Some(format!("{stem}.render.{extension}"))
}

/// Where a finished render's report is kept, from the song's folder: beside
/// its files in there; for files elsewhere, in the song's `Renders`, named
/// for their folder (`Renders/Song (Desktop).render.json`). A person's
/// desktop gets the sound alone, and the song still knows where it went.
#[must_use]
pub fn kept_path(report: &RenderReport) -> Option<String> {
    let beside = saved_path(report, "json")?;
    if !render::is_whole(&beside) {
        return Some(beside);
    }
    let mut parts = beside.strip_suffix(".render.json")?.rsplit(['/', '\\']);
    let (name, folder) = (parts.next()?, parts.next().unwrap_or_default());
    // A song without a folder of its own has nowhere to keep it.
    (!report.folder.is_empty()).then(|| format!("Renders/{}.render.json", render::safe_name(&format!("{name} ({folder})"))))
}

/// What a render's thread tells its report as it goes.
pub struct Watcher {
    renders: Arc<Mutex<Renders>>,
    id: RenderId,
    /// The mix's rate: the blocks' rate.
    rate: u32,
    started: Instant,
    told: Instant,
    file: usize,
    slicer: Option<Slicer>,
    meter: Meter,
    /// Only completed files, after normalization and channel conversion.
    written: Meter,
    /// Frames heard, and how many the whole render is.
    heard: u64,
    total: u64,
}

impl Watcher {
    /// Telling render `id`'s report in `renders`, its blocks at `rate`,
    /// `total` frames in all.
    #[must_use]
    pub fn new(renders: Arc<Mutex<Renders>>, id: RenderId, rate: u32, total: u64) -> Watcher {
        let now = Instant::now();
        Watcher {
            renders,
            id,
            rate,
            started: now,
            told: now,
            file: 0,
            slicer: None,
            meter: Meter::silent(2),
            written: Meter::silent(2),
            heard: 0,
            total,
        }
    }

    /// The report changed by `change`, with the time and progress now.
    fn tell(&mut self, change: impl FnOnce(&mut RenderReport)) {
        let mut renders = self.renders.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kept) = renders.get_mut(Some(self.id)) {
            let report = &mut kept.report;
            report.elapsed_s = self.started.elapsed().as_secs_f64();
            report.rendered_s = self.heard as f64 / f64::from(self.rate.max(1));
            report.progress = if self.total > 0 {
                (self.heard as f64 / self.total as f64).min(1.0)
            } else {
                0.0
            };
            change(report);
        }
        self.told = Instant::now();
    }

    /// How long it took: from the start to now.
    #[must_use]
    pub fn elapsed_s(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Seconds of audio heard.
    #[must_use]
    pub fn rendered_s(&self) -> f64 {
        self.heard as f64 / f64::from(self.rate.max(1))
    }
}

impl crate::Watch for Watcher {
    fn losses(&mut self, index: usize, losses: &[String]) {
        if !losses.is_empty() {
            self.tell(|report| report.files[index].losses = losses.to_vec());
        }
    }
    fn file_started(&mut self, index: usize) {
        self.file = index;
        let slice_s = {
            let renders = self.renders.lock().unwrap_or_else(PoisonError::into_inner);
            renders
                .kept
                .iter()
                .find(|kept| kept.report.id == self.id)
                .and_then(|kept| kept.report.files.get(index))
                .map_or(0.01, |file| file.series.slice_s)
        };
        self.slicer = Some(Slicer::new(self.rate, 2, slice_s));
        self.tell(|report| report.phase = Phase::Running { file: index });
    }

    fn heard(&mut self, block: &[f32]) {
        self.heard += (block.len() / 2) as u64;
        self.meter = meter_after(&self.meter, block, 2);
        if let Some(slicer) = self.slicer.as_mut() {
            slicer.push(block);
        }
        if self.told.elapsed().as_secs_f64() < TELL_EVERY_S {
            return;
        }
        let (file, meter, series) = (self.file, self.meter.clone(), self.slicer.as_ref().map(Slicer::so_far));
        self.tell(|report| {
            report.meter = meter;
            if let (Some(series), Some(file)) = (series, report.files.get_mut(file)) {
                file.series = series;
            }
        });
    }

    fn file_written(&mut self, index: usize, written: &[f32], channels: usize, rate: u32) {
        let (series, stats) = file_stats(written, channels, rate);
        self.written = meter_after(&self.written, written, channels);
        let meter = self.written.clone();
        self.tell(|report| {
            report.meter = meter;
            if let Some(file) = report.files.get_mut(index) {
                file.series = series;
                file.stats = Some(stats);
            }
        });
    }
}
