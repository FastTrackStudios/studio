//! `studio --bench` (or `STUDIO_BENCH=1`): the golden bench's script run in
//! the real window on the owner's screen, so what's measured is what he
//! sees. Once the session is drawn and playing, each frame the window
//! presents moves the view one step of the script (a scroll, a zoom, the
//! rows' zoom, a fast pan back and forth), as the wheel or a drag moves it
//! ([`timeline_view::Driver`]). Each phase's presented frames are timed;
//! at the end a table goes to stderr and to `bench-report.txt` in the
//! session folder, and the window stays open.

use std::time::Instant;

use timeline::TimelineAction;

/// One phase: its name, how many presented frames it lasts, and the step
/// it takes on frame `n`, from the view as it was when the phase began.
struct Phase {
    name: &'static str,
    frames: u32,
    step: fn(n: u32, start: &timeline::View) -> Option<TimelineAction>,
}

fn middle(view: &timeline::View) -> f64 {
    // The middle of a 5120 px window's lanes, seconds.
    view.scroll + 2200.0 / view.zoom.max(f64::EPSILON)
}

fn phases() -> Vec<Phase> {
    vec![
        Phase {
            name: "playing",
            frames: 240,
            step: |_, _| None,
        },
        Phase {
            name: "scroll down",
            frames: 120,
            step: |n, v| {
                Some(TimelineAction::ScrollTracks {
                    top: v.top + 40.0 * f64::from(n + 1),
                })
            },
        },
        Phase {
            name: "scroll up",
            frames: 120,
            step: |n, v| {
                Some(TimelineAction::ScrollTracks {
                    top: (v.top - 40.0 * f64::from(n + 1)).max(0.0),
                })
            },
        },
        Phase {
            name: "scroll across",
            frames: 120,
            step: |n, v| {
                Some(TimelineAction::ScrollTo {
                    at: v.scroll + 30.0 * f64::from(n + 1) / v.zoom.max(f64::EPSILON),
                })
            },
        },
        Phase {
            name: "zoom in",
            frames: 60,
            step: |_, v| {
                Some(TimelineAction::ZoomAround {
                    factor: 1.06,
                    at: middle(v),
                })
            },
        },
        Phase {
            name: "zoom out",
            frames: 60,
            step: |_, v| {
                Some(TimelineAction::ZoomAround {
                    factor: 1.0 / 1.06,
                    at: middle(v),
                })
            },
        },
        Phase {
            name: "rows zoom",
            frames: 80,
            step: |n, v| {
                Some(TimelineAction::SetRows {
                    rows: (v.rows
                        * if n < 40 {
                            1.02f64.powi(n as i32 + 1)
                        } else {
                            1.02f64.powi(80 - n as i32 - 1)
                        })
                    .clamp(timeline::MIN_ROWS, timeline::MAX_ROWS),
                })
            },
        },
        Phase {
            name: "zoom out to the song",
            frames: 40,
            step: |_, v| {
                Some(TimelineAction::ZoomAround {
                    factor: 0.9,
                    at: middle(v),
                })
            },
        },
        Phase {
            name: "zoom in deep",
            frames: 90,
            step: |_, v| {
                Some(TimelineAction::ZoomAround {
                    factor: 1.1,
                    at: middle(v),
                })
            },
        },
        Phase {
            name: "scroll across deep",
            frames: 120,
            step: |n, v| {
                Some(TimelineAction::ScrollTo {
                    at: v.scroll + 30.0 * f64::from(n + 1) / v.zoom.max(f64::EPSILON),
                })
            },
        },
        Phase {
            name: "zoom out from deep",
            frames: 70,
            step: |_, v| {
                Some(TimelineAction::ZoomAround {
                    factor: 1.0 / 1.1,
                    at: middle(v),
                })
            },
        },
        // Back and forth fast, as a middle-button drag: 300 px a frame,
        // turning every 8 frames.
        Phase {
            name: "pan fast",
            frames: 240,
            step: |n, v| {
                Some(TimelineAction::ScrollTo {
                    at: (v.scroll + pan(n) / v.zoom.max(f64::EPSILON)).max(0.0),
                })
            },
        },
        Phase {
            name: "zoom in further",
            frames: 20,
            step: |_, v| {
                Some(TimelineAction::ZoomAround {
                    factor: 1.15,
                    at: middle(v),
                })
            },
        },
        Phase {
            name: "pan fast deep",
            frames: 240,
            step: |n, v| {
                Some(TimelineAction::ScrollTo {
                    at: (v.scroll + pan(n) / v.zoom.max(f64::EPSILON)).max(0.0),
                })
            },
        },
    ]
}

/// Where a fast pan has moved the view to on frame `n`, pixels.
fn pan(n: u32) -> f64 {
    let (turn, px) = (8u32, 300.0);
    let leg = n / turn;
    let into = f64::from(n % turn + 1);
    // Out to 2400 px and back, over and over.
    if leg.is_multiple_of(2) {
        into * px
    } else {
        (f64::from(turn) - into) * px
    }
}

/// One run's results: its name and its three lists of milliseconds.
type Row = (&'static str, Vec<f64>, Vec<f64>, Vec<f64>);

/// A run under way.
pub struct Run {
    phases: Vec<Phase>,
    phase: usize,
    frame: u32,
    start: Option<timeline::View>,
    last: Option<Instant>,
    /// Each phase's presented frames: (name, intervals in ms, the window's
    /// encode ms, the layers' own painting ms).
    done: Vec<Row>,
    /// Frames to wait first (the session drawn, the waveforms in).
    wait: u32,
    pub finished: bool,
    /// Whether the song has been started playing (on the first frame).
    played: bool,
}

impl Run {
    #[must_use]
    pub fn new() -> Run {
        Run {
            phases: phases(),
            phase: 0,
            frame: 0,
            start: None,
            last: None,
            done: Vec::new(),
            wait: 300,
            finished: false,
            played: false,
        }
    }

    /// True once, on the first frame: the song is started then, so it plays
    /// through the whole run.
    pub fn starts_playing(&mut self) -> bool {
        !std::mem::replace(&mut self.played, true)
    }

    /// The window presented a frame (its encode, ms): time it, and move
    /// the view the script's next step.
    pub fn presented(&mut self, driver: &timeline_view::Driver, encode: Option<f64>, folder: Option<&std::path::Path>) {
        if self.finished {
            return;
        }
        let now = Instant::now();
        let since = self.last.replace(now).map(|last| now.duration_since(last).as_secs_f64() * 1e3);
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let Some(phase) = self.phases.get(self.phase) else {
            self.finish(folder);
            return;
        };
        let widgets = fts_audio_ui::widget::take_widget_nanos() as f64 / 1e6;
        if self.frame == 0 {
            self.start = driver.view();
            self.done.push((phase.name, Vec::new(), Vec::new(), Vec::new()));
            eprintln!("studio --bench: phase {}", phase.name);
        } else if let (Some(since), Some((_, times, encodes, layers))) = (since, self.done.last_mut()) {
            times.push(since);
            encodes.push(encode.unwrap_or(0.0));
            layers.push(widgets);
        }
        if let Some(start) = &self.start
            && let Some(action) = (phase.step)(self.frame, start)
        {
            driver.moves(action);
        }
        self.frame += 1;
        if self.frame > phase.frames {
            (self.phase, self.frame) = (self.phase + 1, 0);
        }
    }

    fn finish(&mut self, folder: Option<&std::path::Path>) {
        use std::fmt::Write as _;
        self.finished = true;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "studio --bench: the golden session on this screen, each phase's presented frames (240 fps: 4.17 ms)\n"
        );
        let _ = writeln!(
            out,
            "| phase | frames | fps | mean ms | p99 ms | worst ms | over 4.17 ms | encode mean ms | layers mean ms |"
        );
        let _ = writeln!(out, "|---|---:|---:|---:|---:|---:|---:|---:|---:|");
        for (name, times, encodes, layers) in &self.done {
            let mut sorted = times.clone();
            sorted.sort_by(f64::total_cmp);
            let n = sorted.len().max(1) as f64;
            let total: f64 = sorted.iter().sum();
            let p99 = sorted
                .get(((sorted.len() as f64 - 1.0) * 0.99).round() as usize)
                .copied()
                .unwrap_or(0.0);
            let worst = sorted.last().copied().unwrap_or(0.0);
            let over = sorted.iter().filter(|t| **t > 1000.0 / 240.0).count();
            let encode = encodes.iter().sum::<f64>() / n;
            let layers = layers.iter().sum::<f64>() / n;
            let _ = writeln!(
                out,
                "| {name} | {} | {:.0} | {:.2} | {p99:.2} | {worst:.2} | {over} | {encode:.2} | {layers:.2} |",
                sorted.len(),
                1000.0 * n / total.max(f64::EPSILON),
                total / n
            );
        }
        eprintln!("{out}");
        if let Some(folder) = folder {
            let path = folder.join("bench-report.txt");
            match std::fs::write(&path, &out) {
                Ok(()) => eprintln!("studio --bench: the report is in {}", path.display()),
                Err(why) => eprintln!("studio --bench: the report wasn't written to {}: {why}", path.display()),
            }
        }
    }
}

impl Default for Run {
    fn default() -> Self {
        Run::new()
    }
}
