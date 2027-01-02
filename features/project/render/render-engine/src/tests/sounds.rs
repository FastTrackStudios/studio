//! Two sounds compared, on sound made here so the answer is known: a bed
//! of noise and a hit every half second, changed by a known amount.

use marker::{MarkId, MarkerAction, Marks, Region};
use render::{CompareSounds, LISTEN_FORMAT, Listening, Sound, Span};
use track::{Track, TrackId};

use super::support::{RATE, Tones};
use crate::{
    RenderEngine, files,
    sounds::{From, compared},
};

/// A song's parts: changed apart, added together.
struct Parts {
    bed: Vec<f32>,
    hits: Vec<f32>,
}

fn noise(seed: u64, count: usize) -> impl Iterator<Item = f32> {
    (0..count).scan(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1, |s, _| {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        Some((*s >> 40) as f32 / (1u64 << 23) as f32 - 1.0)
    })
}

/// `seconds` of a bed (half of it each side's own) and a 60 ms burst every
/// half second, 20 dB over it at its start.
fn parts(seed: u64, seconds: usize) -> Parts {
    let frames = seconds * RATE as usize;
    let sides: Vec<f32> = noise(seed, frames * 3).collect();
    // The bed's level wanders, as a song's does: what lining up hears too.
    let wander: Vec<f32> = noise(seed + 7, seconds * 4 + 1).map(|n| 0.05 + 0.007 * n).collect();
    let bed = (0..frames)
        .flat_map(|n| {
            let level = wander[n / (RATE as usize / 4)];
            let [both, left, right] = [sides[3 * n], sides[3 * n + 1], sides[3 * n + 2]];
            [level * (both + left), level * (both + right)]
        })
        .collect();
    let burst: Vec<f32> = noise(seed + 1, frames).collect();
    let hits = (0..frames)
        .flat_map(|n| {
            let t = (n % (RATE as usize / 2)) as f32 / RATE as f32;
            let heard = (0.2..0.26).contains(&t);
            let s = if heard { 0.7 * burst[n] * (-(t - 0.2) * 60.0).exp() } else { 0.0 };
            [s, s]
        })
        .collect();
    Parts { bed, hits }
}

impl Parts {
    /// The song with each hit `gain` times as loud from `from` seconds on.
    fn with_hits(&self, gain: f32, from: usize) -> Vec<f32> {
        let first = from * 2 * RATE as usize;
        let hits = self.hits.iter().enumerate();
        hits.zip(&self.bed)
            .map(|((n, hit), bed)| bed + hit * if n >= first { gain } else { 1.0 })
            .collect()
    }

    fn song(&self) -> Vec<f32> {
        self.with_hits(1.0, 0)
    }
}

fn regions() -> Vec<Region> {
    vec![
        Region::new(MarkId(1), 0.0, 6.0, "Verse"),
        Region::new(MarkId(2), 6.0, 12.0, "Chorus"),
    ]
}

fn gain(db: f32) -> f32 {
    10_f32.powf(db / 20.0)
}

/// What turning the hits down by `db` takes off the middle hit's peak,
/// worked out from where each is: the bed is in the peak too.
fn taken(song: &Parts, db: f32, from: usize, to: usize) -> f64 {
    let (before, after) = (song.song(), song.with_hits(gain(db), 0));
    let peak = |samples: &[f32], n: usize| {
        let at = (n * RATE as usize / 2 + RATE as usize / 5) * 2;
        samples[at..at + RATE as usize / 15].iter().fold(0.0_f32, |m, s| m.max(s.abs()))
    };
    let mut each: Vec<f64> = (2 * from..2 * to)
        .map(|n| 20.0 * f64::from(peak(&after, n) / peak(&before, n)).log10())
        .collect();
    each.sort_by(f64::total_cmp);
    (each[each.len() / 2] + each[(each.len() - 1) / 2]) / 2.0
}

fn near(what: &str, got: f64, want: f64, within: f64) {
    assert!((got - want).abs() <= within, "{what}: {got:.3}, not {want} within {within}");
}

#[test]
fn a_quieter_late_upside_down_copy_is_the_same_recording_with_nothing_changed() {
    let a = parts(1, 12).song();
    let late = 12_345;
    let mut b = vec![0.0; 2 * late];
    b.extend(a.iter().map(|s| -s * gain(-6.0)));
    let read = compared(&a, &b, RATE, From::A(0.0), Some(&regions()));
    assert!(read.same_recording && read.lined_up.inverted, "{:?}", read.lined_up);
    assert_eq!(read.lined_up.b_later_s, late as f64 / f64::from(RATE), "to the sample");
    near("brought up", read.matched_db, 6.0, 0.05);
    assert_eq!(read.sections.len(), 2);
    for stretch in read.sections.iter().chain([&read.whole]) {
        near("punch", stretch.punch_db.unwrap(), 0.0, 0.01);
        near("level", stretch.level_db, 0.0, 0.01);
        assert!(
            stretch.thirds_db.iter().flatten().all(|db| db.abs() < 0.01),
            "{:?}",
            stretch.thirds_db
        );
    }
    assert_eq!((read.findings.len(), read.warnings.len()), (2, 0), "{:?}", read.findings);
    assert!(read.findings[0].contains("6.0 dB quieter") && read.findings[1].starts_with("no clear difference"));
}

#[test]
fn hits_turned_down_in_the_chorus_are_that_much_flatter_there_alone() {
    let song = parts(2, 12);
    let read = compared(&song.song(), &song.with_hits(gain(-4.5), 6), RATE, From::A(0.0), Some(&regions()));
    let (verse, chorus) = (&read.sections[0], &read.sections[1]);
    assert_eq!((verse.a.hits, chorus.a.hits), (12, 12), "every hit, and nothing else");
    near("the verse's hits", verse.punch_db.unwrap(), 0.0, 0.05);
    near("the chorus's hits", chorus.punch_db.unwrap(), taken(&song, -4.5, 6, 12), 0.05);
    assert!(chorus.punch_db.unwrap() < -3.5, "nearly all of the 4.5 dB");
    assert!(
        read.findings
            .iter()
            .any(|said| said.starts_with("Chorus: hits ") && said.contains("flatter")),
        "{:?}",
        read.findings
    );
    assert_eq!(read.warnings.len(), 1, "{:?}", read.warnings);
    assert!(read.warnings[0].starts_with("Chorus is far from a: hits "));
    // And the other way round it's what was gained.
    let back = compared(&song.with_hits(gain(-4.5), 6), &song.song(), RATE, From::A(0.0), Some(&regions()));
    near("gained", back.sections[1].punch_db.unwrap(), -chorus.punch_db.unwrap(), 1e-9);
}

/// A limiter that clips: what a loud master does.
#[test]
fn a_clipped_master_has_lost_its_punch_at_the_same_loudness() {
    let a = parts(3, 12).song();
    let b: Vec<f32> = a.iter().map(|s| (s * gain(12.0)).clamp(-0.9, 0.9)).collect();
    let read = compared(&a, &b, RATE, From::A(0.0), Some(&regions()));
    let top = a.iter().fold(0.0_f32, |m, s| m.max(s.abs())) * gain(12.0);
    let most = 20.0 * f64::from(0.9 / top).log10();
    let lost = read.whole.punch_db.unwrap();
    assert!(lost < -3.0 && lost > most - 0.5, "lost {lost}, the highest lost {most}");
    assert!(read.warnings.iter().any(|said| said.contains("flatter")), "{:?}", read.warnings);
}

/// A bell (RBJ), whose gain at its centre is `db`.
fn bell(samples: &[f32], hz: f64, q: f64, db: f64) -> Vec<f32> {
    let amp = 10_f64.powf(db / 40.0);
    let w = std::f64::consts::TAU * hz / f64::from(RATE);
    let alpha = w.sin() / (2.0 * q);
    let a0 = 1.0 + alpha / amp;
    let (b0, b2) = ((1.0 + alpha * amp) / a0, (1.0 - alpha * amp) / a0);
    let (b1, a2) = (-2.0 * w.cos() / a0, (1.0 - alpha / amp) / a0);
    let mut out = samples.to_vec();
    for side in 0..2 {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        for s in out.iter_mut().skip(side).step_by(2) {
            let x = f64::from(*s);
            let y = b0 * x + b1 * x1 + b2 * x2 - b1 * y1 - a2 * y2;
            (x2, x1, y2, y1) = (x1, x, y1, y);
            *s = y as f32;
        }
    }
    out
}

#[test]
fn a_bell_is_read_where_it_is_at_the_same_loudness() {
    let a = parts(4, 12).song();
    let b = bell(&a, 3_174.8, 1.0, 4.0);
    let read = compared(&a, &b, RATE, From::A(0.0), None);
    // The meter's own reading of what the bell added to the loudness.
    let louder = -read.matched_db;
    assert!(louder > 0.5, "{louder}");
    let third = |hz: f64| {
        let n = read.thirds_hz.iter().position(|c| (c / hz - 1.0).abs() < 0.02).unwrap();
        read.whole.thirds_db[n].unwrap()
    };
    near("3.2 kHz", third(3_174.8) + louder, 3.9, 0.25);
    near("100 Hz", third(99.2) + louder, 0.0, 0.25);
    assert!(read.warnings.iter().any(|said| said.contains("high mids")), "{:?}", read.warnings);
    assert!(read.sections.is_empty(), "none asked for");
}

#[test]
fn two_unrelated_sides_lose_3_db_in_mono_and_half_the_side_is_half_the_width() {
    let sides: Vec<f32> = noise(5, 24 * RATE as usize).map(|s| s * 0.1).collect();
    let narrower: Vec<f32> = sides
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|[l, r]| {
            let (mid, side) = ((l + r) / 2.0, (l - r) / 4.0);
            [mid + side, mid - side]
        })
        .collect();
    let read = compared(&sides, &narrower, RATE, From::A(0.0), None);
    near("mono", read.whole.a.mono_db, -3.01, 0.05);
    near("width", read.whole.a.width, 1.0, 0.01);
    near("half", read.whole.b.width, 0.5, 0.01);
    // Mid alone against mid and a quarter of the side's power.
    near("mono, narrower", read.whole.b.mono_db, -10.0 * 1.25_f64.log10(), 0.05);
    assert!(read.findings.iter().any(|said| said.contains("narrower")), "{:?}", read.findings);
}

#[test]
fn another_song_is_compared_overall_and_never_warned_of() {
    let (a, b) = (parts(6, 12), parts(60, 9));
    let read = compared(&a.song(), &b.with_hits(gain(-6.0), 0), RATE, From::A(0.0), Some(&regions()));
    assert!(!read.same_recording, "{:?}", read.lined_up);
    assert!(read.sections.is_empty() && read.warnings.is_empty());
    assert!(read.notes[0].contains("aren't one recording"), "{:?}", read.notes);
    // Hits of its own: 6 dB less, the bed's part in their peaks aside.
    near("punch", read.whole.punch_db.unwrap(), taken(&b, -6.0, 0, 9), 0.7);
}

#[test]
fn an_export_of_part_of_the_song_is_found_in_it() {
    let a = parts(8, 12).song();
    let b = a[2 * 5 * RATE as usize..2 * 11 * RATE as usize].to_vec();
    let read = compared(&a, &b, RATE, From::A(0.0), Some(&regions()));
    assert_eq!(read.lined_up.b_later_s, -5.0);
    let spans: Vec<(f64, f64)> = read.sections.iter().map(|s| (s.span.from, s.span.to)).collect();
    assert_eq!(spans, [(5.0, 6.0), (6.0, 11.0)], "what of each is in both");
    assert!(read.notes.iter().any(|note| note.contains("5.0 to 11.0 s")), "{:?}", read.notes);
}

/// The whole way: the song rendered, an export of it read from its folder.
#[test]
fn an_export_is_held_against_the_song_it_was_made_from() {
    let dir = tempfile::tempdir().unwrap();
    let song = parts(9, 12);
    let marks = regions().into_iter().fold(Marks::default(), |marks, region| {
        marks.apply(&MarkerAction::AddRegion { region }).unwrap()
    });
    let mix = Tones::new(
        vec![
            (Track::new(TrackId(1), "Bed"), song.bed.clone()),
            (Track::new(TrackId(2), "Hits"), song.hits.clone()),
        ],
        marks,
        &dir.path().display().to_string(),
    );
    let engine = RenderEngine::new(mix);
    files::write(&dir.path().join("Master.wav"), &song.with_hits(gain(-4.5), 6), LISTEN_FORMAT).unwrap();
    files::write(&dir.path().join("Plain.wav"), &song.song(), LISTEN_FORMAT).unwrap();
    let file = |path: &str| Sound::File {
        path: path.into(),
        from: 0.0,
    };
    let ask = |a, b, span| {
        engine
            .compare_sounds(CompareSounds {
                a,
                b,
                span,
                sections: true,
                short: false,
            })
            .unwrap()
    };
    let read = ask(Sound::Song, file("Master.wav"), None);
    assert_eq!(read.warnings.len(), 1, "{:?}", read.warnings);
    near("the chorus", read.sections[1].punch_db.unwrap(), taken(&song, -4.5, 6, 12), 0.05);
    // One stretch of the song against the whole file.
    let part = ask(Sound::Song, file("Master.wav"), Some(Span::new(6.0, 12.0)));
    assert_eq!(part.lined_up.b_later_s, 6.0);
    assert_eq!(part.sections.len(), 1);
    near("the same", part.whole.punch_db.unwrap(), read.sections[1].punch_db.unwrap(), 0.05);
    // The file first: the change back.
    let back = ask(file("Master.wav"), Sound::Song, None);
    near(
        "back",
        back.sections[1].punch_db.unwrap(),
        -read.sections[1].punch_db.unwrap(),
        1e-9,
    );
    // Two masters, one stretch of both.
    let two = ask(file("Plain.wav"), file("Master.wav"), Some(Span::new(6.0, 12.0)));
    assert_eq!(two.sections[0].section.as_deref(), Some("Chorus"));
    near("two files", two.whole.punch_db.unwrap(), taken(&song, -4.5, 6, 12), 0.05);
    let missing = engine.compare_sounds(CompareSounds {
        a: Sound::Song,
        b: file("Nothing.wav"),
        span: None,
        sections: true,
        short: false,
    });
    assert!(missing.unwrap_err().to_string().contains("Nothing.wav"));
}
