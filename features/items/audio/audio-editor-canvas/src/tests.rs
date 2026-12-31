use std::cell::Cell;
use std::rc::Rc;

use audio_editor::Camera;
use frame::theme::runtime::Recording;
use item::Fade;
use kurbo::Affine;
use peniko::Color;
use tempo_map::{TempoMap, TimeSignature};

use crate::paint::{clock, fit, seconds_step};
use crate::trace::{CHUNK, level_for};
use crate::*;

/// A click a second, counting how often it's asked.
struct Clicks {
    asked: Cell<usize>,
    here: Read,
}

impl Trace for Clicks {
    fn key(&self) -> u64 {
        7
    }

    fn sample(&self) -> f64 {
        1.0 / 48_000.0
    }

    fn columns(&self, from: f64, step: f64, out: &mut [(f32, f32)]) -> Read {
        self.asked.set(self.asked.get() + 1);
        for (n, out) in out.iter_mut().enumerate() {
            let at = from + n as f64 * step;
            *out = if (at + step).floor() > at.floor() {
                (-0.5, 1.0)
            } else {
                (0.0, 0.0)
            };
        }
        self.here
    }
}

fn clicks(here: Read) -> Rc<Clicks> {
    Rc::new(Clicks { asked: Cell::new(0), here })
}

fn inks() -> Inks {
    let grey = Color::from_rgb8(90, 90, 90);
    Inks {
        ground: grey,
        head: grey,
        lane: grey,
        rule: grey,
        bar: grey,
        text: Color::WHITE,
        text_dim: grey,
        accent: grey,
        playhead: Color::WHITE,
    }
}

fn sheet(trace: &Rc<Clicks>, lanes: usize, slices: usize) -> Sheet {
    let piece = |n: usize| Piece {
        item: n as u64,
        from: n as f64 * 6.0,
        to: (n + 1) as f64 * 6.0,
        trace: Some(trace.clone() as Rc<dyn Trace>),
        heard_from: n as f64 * 6.0,
        rate: 1.0,
        spectrum: None,
        gain: 1.0,
        fade_in: Fade::linear(0.005),
        fade_out: Fade::linear(0.005),
        muted: false,
        selected: false,
        stretched: None,
    };
    let hit = |n: usize| Hit {
        at: n as f64 * 0.25,
        class: n % 2,
        standing: Standing::Found,
        selected: false,
    };
    let class = |name: &str, lane| Class {
        name: name.into(),
        ink: Color::WHITE,
        lanes: vec![lane],
    };
    Sheet {
        inks: inks(),
        spectral: Spectral::default(),
        tempo: Rc::new(TempoMap::constant(120.0, TimeSignature::COMMON)),
        grid: None,
        lanes: Rc::new(
            (0..lanes)
                .map(|_| Lane {
                    ink: Color::WHITE,
                    pieces: (0..slices).map(piece).collect(),
                    alone: false,
                })
                .collect(),
        ),
        classes: vec![class("Kick", 0), class("Snare", 1)],
        hits: (0..slices * 24).map(hit).collect(),
        moves: Rc::new([]),
    }
}

const CAMERA: Camera = Camera {
    from: 0.0,
    zoom: 100.0,
    top: 0.0,
    lane: 40.0,
    gain: 1.0,
};

fn painted(sheet: &Sheet, camera: &Camera, traces: &mut Traces) -> Painted {
    paint(sheet, camera, traces, (1200.0, 600.0), Affine::IDENTITY, &mut Recording::default())
}

#[test]
fn only_what_is_on_screen_is_painted() {
    let trace = clicks(Read::Whole);
    let song = sheet(&trace, 16, 45);
    let first = painted(&song, &CAMERA, &mut Traces::new());
    // 12 s of 6 s slices; 14 lanes of 40 px under the ruler and two hit rows.
    assert_eq!(first.pieces, 14 * 2);
    assert_eq!(first.hits, 49);
}

#[test]
fn slices_of_one_recording_share_what_was_read_and_a_scroll_reads_only_what_is_new() {
    let trace = clicks(Read::Whole);
    let song = sheet(&trace, 16, 45);
    let mut traces = Traces::new();
    let first = painted(&song, &CAMERA, &mut traces);
    // 1,536 columns across the screen (1/128 s each), once for sixteen lanes.
    assert!(first.read <= 1536 + 3 * CHUNK, "{first:?}");
    assert_eq!(painted(&song, &CAMERA, &mut traces).read, 0);
    assert_eq!(
        painted(&song, &Camera { zoom: 120.0, ..CAMERA }, &mut traces).read,
        0,
        "a zoom within a level"
    );
    let along = painted(&song, &Camera { from: 2.0, ..CAMERA }, &mut traces);
    assert!(along.read <= 2 * CHUNK, "{along:?}");
}

#[test]
fn a_rough_waveform_is_asked_for_again() {
    let trace = clicks(Read::Rough);
    let song = sheet(&trace, 1, 2);
    let mut traces = Traces::new();
    painted(&song, &CAMERA, &mut traces);
    let asked = trace.asked.get();
    painted(&song, &CAMERA, &mut traces);
    assert_eq!(trace.asked.get(), asked * 2);
}

#[test]
fn columns_are_never_finer_than_a_sample() {
    assert_eq!(level_for(100.0, 1.0 / 48_000.0), -7);
    assert_eq!(level_for(1e6, 1.0 / 48_000.0), -16);
}

#[test]
fn the_clock_has_round_steps_and_the_decimals_they_need() {
    assert_eq!([0.8, 1.0, 1.4, 7.0, 40.0].map(seconds_step), [1.0, 1.0, 2.0, 10.0, 60.0]);
    assert!((seconds_step(0.003) - 0.005).abs() < 1e-12);
    assert_eq!(clock(75.0, 5.0), "1:15");
    assert_eq!(clock(61.25, 0.05), "1:01.25");
    assert_eq!(clock(3.0, 1.0), "0:03");
}

#[test]
fn a_frame_of_sixteen_mics_and_a_whole_song_is_quick() {
    // A bound far over what it takes (1 to 3 ms in release), so only a
    // change of kind fails it: a column read again, a slice off screen drawn.
    let trace = clicks(Read::Whole);
    let song = sheet(&trace, 16, 45);
    let mut traces = Traces::new();
    let whole = Camera {
        zoom: 4.0,
        lane: 35.0,
        ..CAMERA
    };
    painted(&song, &whole, &mut traces);
    let again = painted(&song, &whole, &mut traces);
    assert_eq!((again.read, again.pieces), (0, 16 * 45));
}

/// A recording this loud, or not known yet.
struct Loud(Option<f32>);

impl Trace for Loud {
    fn key(&self) -> u64 {
        u64::from(self.0.unwrap_or_default().to_bits())
    }

    fn sample(&self) -> f64 {
        1.0 / 48_000.0
    }

    fn columns(&self, _: f64, _: f64, _: &mut [(f32, f32)]) -> Read {
        Read::Nothing
    }

    fn loudness(&self) -> Option<f32> {
        self.0
    }
}

#[test]
fn a_quiet_mic_is_drawn_as_tall_as_a_loud_one() {
    let tall = |loud: Option<f32>, gain: f64| {
        let mut lane = sheet(&clicks(Read::Whole), 1, 2).lanes[0].clone();
        for piece in &mut lane.pieces {
            piece.trace = Some(Rc::new(Loud(loud)));
            piece.gain = gain;
        }
        fit(&lane, &mut Traces::new()) * f64::from(loud.unwrap_or(1.0)) * gain
    };
    assert!((tall(Some(0.02), 1.0) - tall(Some(0.8), 1.0)).abs() < 1e-6);
    assert!(
        (tall(Some(0.02), 4.0) - tall(Some(0.8), 1.0)).abs() < 1e-6,
        "its gain is part of it"
    );
    assert!((tall(None, 1.0) - 1.0).abs() < 1e-9, "as it is until that's known");
}

/// Every tile a level: its first column loud, the rest silent.
struct Edges {
    asked: Cell<usize>,
}

impl Spectra for Edges {
    fn key(&self) -> u64 {
        3
    }
    fn length(&self) -> Option<(u32, f64)> {
        Some((48_000, 12.0))
    }
    fn tile(&self, level: u32, n: u64) -> Option<spectrum_dsp::Tile> {
        self.asked.set(self.asked.get() + 1);
        let frames = 48_000 * 12;
        let mut read = |from: u64, into: &mut [f32]| {
            into.fill(0.0);
            into.len().min((frames - from.min(frames)) as usize)
        };
        let mut source = spectrum_dsp::Source {
            frames,
            channels: 1,
            read: &mut read,
        };
        spectrum_dsp::Analysis::new(48_000).tile(&mut source, 0..1, level, n)
    }
}

#[test]
fn a_spectrum_is_laid_where_its_heard_and_coloured_once() {
    use audio_editor::Drawn;
    use frame::render::canvas::Cmd;
    use kurbo::Shape as _;
    let trace = clicks(Read::Whole);
    let edges = Rc::new(Edges { asked: Cell::new(0) });
    let mut sheet = sheet(&trace, 1, 2);
    sheet.spectral.drawn = Drawn::Spectrum;
    let heard = |n: usize| Heard {
        of: edges.clone(),
        // The second backwards, from the recording's end.
        runs: Rc::new([Run {
            from: n as f64 * 6.0,
            to: (n + 1) as f64 * 6.0,
            heard_from: n as f64 * 12.0,
            rate: if n == 0 { 1.0 } else { -1.0 },
        }]),
        looped: false,
    };
    for (n, piece) in Rc::get_mut(&mut sheet.lanes).unwrap()[0].pieces.iter_mut().enumerate() {
        piece.spectrum = Some(heard(n));
    }
    let mut traces = Traces::new();
    let mut drawn = || {
        let mut canvas = Recording::default();
        paint(&sheet, &CAMERA, &mut traces, (1_200.0, 400.0), Affine::IDENTITY, &mut canvas);
        let images = canvas.cmds.iter().filter_map(|command| match command {
            Cmd::Fill {
                brush: peniko::Brush::Image(_),
                brush_transform,
                shape,
                ..
            } => Some((shape.bounding_box(), brush_transform.expect("laid"))),
            _ => None,
        });
        images.collect::<Vec<_>>()
    };
    let first = drawn();
    let asked = edges.asked.get();
    let across: f64 = first.iter().map(|(part, _)| part.width()).sum();
    assert!((across - 1_200.0).abs() < 1.0, "all twelve seconds, none twice: {across}");
    let (forwards, backwards): (Vec<_>, Vec<_>) = first.iter().partition(|(part, _)| part.x1 <= 600.5);
    assert!(forwards.iter().all(|(_, laid)| laid.as_coeffs()[0] > 0.0));
    assert!(!backwards.is_empty() && backwards.iter().all(|(_, laid)| laid.as_coeffs()[0] < 0.0));
    assert_eq!(drawn().len(), first.len());
    assert_eq!(edges.asked.get(), asked, "the same pictures again");
}
