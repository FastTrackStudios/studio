//! What a frame of the editor costs on a large item: the `midi` fixture's
//! item given `n` generated notes (sixteenths, eight at a time, spread
//! over five octaves), the editor mounted headless through Blitz (the
//! event, Dioxus's render, style and layout; then a CPU paint,
//! separately). A measurement, not a check:
//! `cargo test -p midi-editor-view --test it frames::frame_times -- --ignored --nocapture`.

use std::time::{Duration, Instant};

use midi_item::{MidiItemAction, NewNote, Note, NoteId};
use view_fixtures::midi::ids;
use view_shell::View;
use view_test::{Modifiers, Mounted};

/// `n` notes: eight a sixteenth, each a sixteenth to a half note long.
pub fn generated(n: u64) -> Vec<NewNote> {
    (0..n)
        .map(|k| {
            let start = (k / 8) as i64 * 240;
            let length = 240 * (1 + (k % 4) as i64);
            let pitch = 36 + ((k * 7) % 60) as u8;
            NewNote { id: NoteId(10_000 + k), note: Note::new(start, length, pitch, 40 + (k % 80) as u8) }
        })
        .collect()
}

/// The editor open on the fixture's item with `n` more notes.
pub fn opened_with(n: u64, size: (u32, u32)) -> Mounted {
    let mut view = Mounted::sized(View::MidiEditor, view_fixtures::midi::midi(), size);
    view.with_bench(|bench| bench.run_midi(MidiItemAction::AddNotes { id: ids::ITEM, notes: generated(n) })).expect("the notes are added");
    view.settle();
    view
}

fn line(name: &str, mut times: Vec<Duration>) -> String {
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1_000.0;
    let at = |q: f64| ms(times[((times.len() - 1) as f64 * q).round() as usize]);
    format!("{name:<11} median {:7.2} ms, p95 {:7.2} ms, max {:7.2} ms ({} frames)", at(0.5), at(0.95), at(1.0), times.len())
}

#[test]
#[ignore = "a measurement, printed: PERF.md has the numbers"]
fn frame_times() {
    for n in [1_000u64, 10_000] {
        let open = {
            let start = Instant::now();
            let _ = opened_with(n, (1600, 900));
            start.elapsed()
        };
        let mut view = opened_with(n, (1600, 900));
        let over = (800.0, 400.0);
        for _ in 0..5 {
            view.tick(16.7);
        }
        // Everything fitted on screen (the camera fits the item): scroll.
        let scroll_all: Vec<Duration> = (0..30)
            .map(|k| {
                let start = Instant::now();
                view.wheel(over, if k < 15 { 1.0 } else { -1.0 });
                view.tick(16.7);
                start.elapsed()
            })
            .collect();
        let paint_all: Vec<Duration> = (0..5)
            .map(|_| {
                let start = Instant::now();
                let _ = view.pixels();
                start.elapsed()
            })
            .collect();
        // Zoomed in to a few bars: what an editor usually shows.
        view.hold(Modifiers::CONTROL);
        for _ in 0..12 {
            view.wheel((300.0, 400.0), -1.0);
        }
        view.hold(Modifiers::empty());
        view.settle();
        view.hold(Modifiers::SHIFT);
        let scroll_near: Vec<Duration> = (0..30)
            .map(|k| {
                let start = Instant::now();
                view.wheel(over, if k < 15 { 1.0 } else { -1.0 });
                view.tick(16.7);
                start.elapsed()
            })
            .collect();
        view.hold(Modifiers::empty());
        let paint_near: Vec<Duration> = (0..5)
            .map(|_| {
                let start = Instant::now();
                let _ = view.pixels();
                start.elapsed()
            })
            .collect();
        let notes = view.tree().lines().filter(|line| line.contains("data-note=")).count();
        println!("{} notes, 1600×900 (open {:.1} ms):", n + 30, open.as_secs_f64() * 1e3);
        println!("  {}", line("scroll all", scroll_all));
        println!("  {}", line("paint all", paint_all));
        println!("  {} ({notes} notes on screen)", line("scroll near", scroll_near));
        println!("  {}", line("paint near", paint_near));
    }
}
