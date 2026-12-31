//! What a frame of the editor costs on a large item: the `midi` fixture's
//! item given `n` generated notes (sixteenths, eight at a time, spread
//! over five octaves), the editor mounted headless through Blitz (the
//! event, Dioxus's render, style and layout; then a CPU paint,
//! separately). A measurement, not a check:
//! `cargo test -p midi-editor-view --lib tests::frames::frame_times -- --ignored --nocapture`.

use std::time::{Duration, Instant};

use dioxus::prelude::{ReadableExt as _, WritableExt as _};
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
            NewNote {
                id: NoteId(10_000 + k),
                note: Note::new(start, length, pitch, 40 + (k % 80) as u8),
            }
        })
        .collect()
}

/// The editor open on the fixture's item with `n` more notes.
pub fn opened_with(n: u64, size: (u32, u32)) -> Mounted {
    let mut view = Mounted::sized(View::MidiEditor, view_fixtures::midi::midi(), size);
    view.with_bench(|bench| {
        bench.run_midi(MidiItemAction::AddNotes {
            id: ids::ITEM,
            notes: generated(n),
        })
    })
    .expect("the notes are added");
    view.settle();
    view
}

fn line(name: &str, mut times: Vec<Duration>) -> String {
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1_000.0;
    let at = |q: f64| ms(times[((times.len() - 1) as f64 * q).round() as usize]);
    format!(
        "{name:<11} median {:7.2} ms, p95 {:7.2} ms, max {:7.2} ms ({} frames)",
        at(0.5),
        at(0.95),
        at(1.0),
        times.len()
    )
}

/// The first note on screen pressed and moved over 30 frames, then Escape:
/// each frame's time.
fn dragged(view: &mut Mounted) -> Vec<Duration> {
    let tree = view.tree();
    let ids = tree
        .lines()
        .filter_map(|line| line.split("data-note=").nth(1)?.split_whitespace().next());
    let on_screen = |(x, y): &(f32, f32)| (200.0..1400.0).contains(x) && (200.0..600.0).contains(y);
    let mut middles = ids.filter_map(|id| view.middle("data-note", id));
    let (x, y) = middles.find(on_screen).expect("a note on screen");
    view.down((x, y));
    let times = (1..=30)
        .map(|k| {
            let start = Instant::now();
            view.move_to((x + 4.0 * k as f32, y - (k / 6) as f32 * 12.0), true);
            view.tick(16.7);
            start.elapsed()
        })
        .collect();
    view.key("Escape");
    view.up((x, y));
    times
}

#[test]
#[ignore = "a measurement, printed: PERF.md has the numbers"]
fn frame_times() {
    for n in [1_000u64, 10_000, 100_000] {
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
        // One note dragged, then a tenth of them all.
        let drag_one = dragged(&mut view);
        view.with_bench(|bench| {
            let tenth = (0..n / 10).map(|k| NoteId(10_000 + k)).collect();
            let select = midi_selection::SelectionAction::SelectNotes {
                item: ids::ITEM,
                notes: tenth,
                how: midi_selection::Pick::Only,
            };
            let content = midi_item::MidiItem::of(bench.project.peek().items.get(ids::ITEM).expect("the item")).expect("MIDI");
            let mut selection = bench.midi_selection;
            let next = selection.peek().apply(&content, &select).expect("selected");
            selection.set(next);
        });
        view.settle();
        let drag_tenth = dragged(&mut view);
        let notes = view.tree().lines().filter(|line| line.contains("data-note=")).count();
        println!("{} notes, 1600×900 (open {:.1} ms):", n + 30, open.as_secs_f64() * 1e3);
        println!("  {}", line("scroll all", scroll_all));
        println!("  {}", line("paint all", paint_all));
        println!("  {} ({notes} notes on screen)", line("scroll near", scroll_near));
        println!("  {}", line("paint near", paint_near));
        println!("  {}", line("drag one", drag_one));
        println!("  {}", line("drag tenth", drag_tenth));
    }
}

/// What the document side costs at 100,000 notes: reading an item's
/// fields, a one-note change read again, a quantise of every note (the
/// rule, then its fields written), and that edit run through the editor's
/// host and drawn. A measurement:
/// `cargo test -p midi-editor-view --release --lib tests::frames::bulk_times -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, printed: PERF.md has the numbers"]
fn bulk_times() {
    use midi_item::{MidiItem, tools::Grid};
    let time = |f: &mut dyn FnMut()| {
        let start = Instant::now();
        f();
        start.elapsed().as_secs_f64() * 1e3
    };
    let mut view = opened_with(100_000, (1600, 900));
    let item = view.project().items.get(ids::ITEM).expect("the item").clone();
    let mut content = MidiItem::new();
    let decode = time(&mut || content = MidiItem::of(&item).expect("MIDI"));
    let all: Vec<NoteId> = content.notes.keys().copied().collect();
    let quantize = MidiItemAction::QuantizeTo {
        id: ids::ITEM,
        notes: all.clone().into(),
        grid: Grid {
            division: 240,
            offset: 0,
            swing: 0.5,
        },
        strength: 1.0,
        what: Default::default(),
        within: 0,
        leave: 0,
    };
    let mut after = MidiItem::new();
    let rule = time(&mut || after = content.apply(&quantize).expect("quantised"));
    let mut written = item.data.clone();
    let write = time(&mut || written = after.write_into(&item.data));
    let one = content
        .apply(&MidiItemAction::MoveNotes {
            id: ids::ITEM,
            notes: vec![NoteId(10_500)].into(),
            ticks: 10,
            semitones: 0,
        })
        .expect("moved")
        .write_into(&item.data);
    let reread = time(&mut || {
        let _ = content.reread(&item.data, &one);
    });
    let run = time(&mut || {
        view.with_bench(|bench| bench.run_midi(quantize.clone())).expect("run");
        view.settle();
    });
    // A marquee over four bars of every row, through the index (the rule's
    // scan of every note beside it).
    let index = crate::model::index::NoteIndex::of(&after);
    let marquee = time(&mut || {
        let _ = index.within((90_000 * 240, 90_000 * 240 + 4 * 3840), (0, 127));
    });
    let scan = time(&mut || {
        let _ = after
            .notes
            .iter()
            .filter(|(_, n)| n.end() >= 90_000 * 240 && n.start <= 90_000 * 240 + 4 * 3840)
            .count();
    });
    println!(
        "100,030 notes: decode {decode:.1} ms, one-note reread {reread:.1} ms, quantize_to rule {rule:.1} ms + fields written {write:.1} ms, run through the editor and drawn {run:.1} ms, marquee by index {marquee:.3} ms (scan {scan:.2} ms)"
    );
}
