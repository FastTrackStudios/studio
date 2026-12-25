//! The tuner over a made-up singer's recording, told what it reads.

use std::{f64::consts::TAU, sync::mpsc};

use item::{Item, ItemAction};
use jobs::FakeJobs;
use media::{Availability, FakeMediaStore, Frames, MediaError};
use track::TrackId;
use vocal_tuning::NoteId;

use super::*;

mod keeping;

const RATE: u32 = 44_100;
const ID: ItemId = ItemId(1);

/// Two notes, the first 30 cents sharp of A3, the second 20 flat of C4,
/// on both channels.
struct Take(Vec<f32>);

fn take() -> Take {
    let mut phase = 0.0;
    let sung = |pitch: f64, seconds: f64, phase: &mut f64| -> Vec<f32> {
        let (hz, count) = (vocal_tuning_dsp::to_hz(pitch), (seconds * f64::from(RATE)) as usize);
        (0..count)
            .map(|n| {
                *phase += hz / f64::from(RATE);
                let level = (n.min(count - n) as f64 / 1_500.0).min(1.0);
                (0.15 * level * (1..12).map(|h| (TAU * f64::from(h) * *phase).sin() / f64::from(h)).sum::<f64>()) as f32
            })
            .collect()
    };
    let rest = vec![0.0; RATE as usize / 5];
    Take(
        [
            rest.clone(),
            sung(57.3, 0.8, &mut phase),
            rest.clone(),
            sung(59.8, 0.8, &mut phase),
            rest,
        ]
        .concat(),
    )
}

impl Frames for Take {
    fn channels(&self) -> usize {
        2
    }
    fn rate(&self) -> u32 {
        RATE
    }
    fn frames(&self) -> u64 {
        self.0.len() as u64
    }
    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let samples = self.0.get(from as usize..).unwrap_or(&[]);
        into.as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(samples)
            .map(|(frame, sample)| frame.fill(*sample))
            .count()
    }
}

fn tuner() -> TakeTuner {
    let media = FakeMediaStore::new();
    media.on_read(|id| match id.0.as_str() {
        "Media/Lead.wav" | "Media/Proxies/Away.ogg" => Ok(Box::new(take())),
        "Media/Breath.wav" => Ok(Box::new(Take(vec![0.0; RATE as usize]))),
        _ => Err(MediaError::NotFound { id }),
    });
    media.on_availability(|id| match id.0.as_str() {
        "Media/Away.wav" => Availability::Proxy {
            path: "Media/Proxies/Away.ogg".into(),
        },
        _ => Availability::Offline,
    });
    TakeTuner::new(Arc::new(media))
}

fn items(source: &str) -> Items {
    Items::from_items([
        AudioItem::new(source).item(ID, TrackId(1), 0.0, 2.2),
        Item::new(ItemId(2), TrackId(1), "cue", 0.0, 1.0),
    ])
}

fn analysed(tuner: &TakeTuner) -> Items {
    let items = items("Media/Lead.wav");
    let actions = tuner
        .request(
            items.clone(),
            TuningRequest::AnalyseTakes {
                items: vec![ID],
                again: false,
            },
        )
        .unwrap();
    after(items, &actions)
}

fn after(items: Items, actions: &[TuningAction]) -> Items {
    actions.iter().fold(items, |items, action| {
        let action: ItemAction = action.to_item_action(&items, |_| None).unwrap();
        items.apply(&action).unwrap()
    })
}

fn tuning(items: &Items) -> Tuning {
    Tuning::from_data(&items.get(ID).unwrap().data).unwrap()
}

/// A song whose originals haven't arrived plays its proxies: tuned, too.
#[test]
fn a_take_with_only_its_proxy_here_is_heard() {
    let asked = TuningRequest::AnalyseTakes {
        items: vec![ID],
        again: false,
    };
    let tuner = tuner();
    let heard = tuner.request(items("Media/Away.wav"), asked).unwrap();
    assert!(
        matches!(&heard[..], [TuningAction::SetTunedNotes { id: ID, notes }] if notes.len() == 2),
        "{heard:?}"
    );
    let tuned = tuning(&after(items("Media/Away.wav"), &heard));
    assert!(tuner.take("Media/Away.wav".into(), tuned, RATE).is_some(), "and plays tuned");
}

#[test]
fn a_silent_or_missing_take_among_others_leaves_the_others_heard() {
    let (quiet, gone) = (ItemId(3), ItemId(4));
    let items = Items::from_items([
        AudioItem::new("Media/Breath.wav").item(quiet, TrackId(1), 0.0, 1.0),
        AudioItem::new("Media/Gone.wav").item(gone, TrackId(1), 0.0, 1.0),
        AudioItem::new("Media/Lead.wav").item(ID, TrackId(1), 1.0, 2.2),
    ]);
    let ask = |ids: &[ItemId]| {
        tuner().request(
            items.clone(),
            TuningRequest::AnalyseTakes {
                items: ids.to_vec(),
                again: false,
            },
        )
    };
    let heard = ask(&[gone, quiet, ID]).unwrap();
    assert!(
        matches!(&heard[..], [TuningAction::SetTunedNotes { id: ID, notes }] if notes.len() == 2),
        "{heard:?}"
    );
    assert_eq!(ask(&[quiet]), Err(TunerError::NothingSung { id: quiet }));
}

#[test]
fn a_take_is_analysed_snapped_and_measured_where_it_was_asked_to_be() {
    let tuner = tuner();
    let items = analysed(&tuner);
    let Ok(TuningAnswer::Notes { notes, bypass: false, .. }) = tuner.answer(items.clone(), TuningQuery::ListTunedNotes { id: ID }) else {
        panic!("its notes")
    };
    let sung: Vec<(&str, i64)> = notes.iter().map(|note| (note.name.as_str(), note.cents.round() as i64)).collect();
    assert_eq!(sung, [("A3", 30), ("C4", -20)]);

    let snap = Snap {
        strength: 1.0,
        ..Snap::natural(Scale::CHROMATIC)
    };
    let Ok(TuningAnswer::Proposal {
        notes: proposed, doubtful, ..
    }) = tuner.answer(items.clone(), TuningQuery::ProposeTuning { id: ID, snap: Some(snap) })
    else {
        panic!("a proposal")
    };
    assert_eq!(
        proposed
            .iter()
            .map(|note| (note.place, (note.edit.shift * 100.0).round() as i64))
            .collect::<Vec<_>>(),
        [(57, -30), (60, 20)]
    );
    assert_eq!(doubtful, []);

    let snapped = after(
        items,
        &[TuningAction::SnapTunedNotes {
            id: ID,
            notes: vec![],
            snap,
            doubtful: false,
        }],
    );
    let Ok(TuningAnswer::Measured { notes, most, colour, .. }) = tuner.answer(snapped, TuningQuery::MeasureTuning { id: ID }) else {
        panic!("measured")
    };
    assert_eq!(notes.len(), 2);
    assert!(most < 2.0, "within {most} cents");
    // A tone of eleven harmonics has nothing above them to hide what little
    // a shift leaves there; a sung take comes to 2 or so.
    assert!(colour < 5.0, "{colour} dB");
}

#[test]
fn a_take_analysed_already_keeps_its_edits_unless_asked_for_again() {
    let tuner = tuner();
    let items = after(
        analysed(&tuner),
        &[TuningAction::SetTunedPitch {
            id: ID,
            note: NoteId(1),
            pitch: 60.0,
        }],
    );
    let analyse = |again| {
        tuner
            .request(items.clone(), TuningRequest::AnalyseTakes { items: vec![ID], again })
            .unwrap()
    };
    assert_eq!(analyse(false), []);
    assert!(!tuning(&after(items.clone(), &analyse(true))).is_heard());
}

#[test]
fn a_take_is_played_as_recorded_until_its_heard_then_planned_once() {
    let tuner = tuner();
    let (woken, wake) = mpsc::channel();
    tuner.on_heard(Arc::new(move || woken.send(()).unwrap()));
    let source = || MediaId("Media/Lead.wav".into());
    // Notes as another device wrote them: nothing's been heard here.
    let edited = tuning(&after(
        analysed(&self::tuner()),
        &[TuningAction::SetTunedPitch {
            id: ID,
            note: NoteId(1),
            pitch: 57.0,
        }],
    ));
    assert!(tuner.take(source(), edited.clone(), 48_000).is_none());
    assert!(tuner.wait_heard(Duration::from_secs(60)));
    wake.recv().unwrap();
    assert_eq!((tuner.pending(), tuner.ended()), (0, 1));
    let plan = tuner.take(source(), edited.clone(), 48_000).unwrap();
    assert!(
        Arc::ptr_eq(&plan, &tuner.take(source(), edited.clone(), 48_000).unwrap()),
        "an item split plays the same plan"
    );
    assert!(!Arc::ptr_eq(&plan, &tuner.take(source(), edited.clone(), 96_000).unwrap()));

    // Another project: its `Media/Lead.wav` is another recording.
    tuner.set_folder("Songs/Other".into());
    assert!(tuner.take(source(), edited, 48_000).is_none());
    assert!(tuner.wait_heard(Duration::from_secs(60)));
    assert_eq!(tuner.ended(), 2);
}

#[test]
fn a_take_is_written_as_its_tuned_and_never_over_a_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Lead tuned.wav");
    let tuner = tuner();
    let items = after(
        analysed(&tuner),
        &[TuningAction::SetTunedPitch {
            id: ID,
            note: NoteId(1),
            pitch: 57.0,
        }],
    );
    let render = |file: &str| tuner.request(items.clone(), TuningRequest::RenderTunedTake { id: ID, file: file.into() });
    assert_eq!(render(path.to_str().unwrap()), Ok(vec![]));
    let written = hound::WavReader::open(&path).unwrap();
    assert_eq!(
        (written.spec().channels, written.spec().sample_rate, written.duration() as usize),
        (2, RATE, take().0.len())
    );
    let left: Vec<f32> = written.into_samples::<f32>().step_by(2).map(Result::unwrap).collect();
    let heard = Heard::listen(&left, f64::from(RATE)).notes();
    assert!((heard[0].sung - 57.0).abs() < 0.02, "{}", heard[0].sung);

    assert!(
        matches!(render(path.to_str().unwrap()), Err(TunerError::Unwritten { .. })),
        "there's one there"
    );
    assert!(
        matches!(render("Lead tuned.wav"), Err(TunerError::Unwritten { .. })),
        "where would that be?"
    );
}

#[test]
fn what_cant_be_heard_is_refused_and_a_take_plays_as_recorded() {
    let tuner = tuner();
    let analyse = |items: Items, id| {
        tuner.request(
            items,
            TuningRequest::AnalyseTakes {
                items: vec![id],
                again: false,
            },
        )
    };
    assert!(matches!(analyse(items("Media/Gone.wav"), ID), Err(TunerError::Unreadable { .. })));
    assert_eq!(
        analyse(items("Media/Lead.wav"), ItemId(2)),
        Err(TunerError::Refused(TuningError::NotAudio { id: ItemId(2) }))
    );
    assert_eq!(
        analyse(items("Media/Lead.wav"), ItemId(9)),
        Err(TunerError::Refused(TuningError::NoSuchItem { id: ItemId(9) }))
    );
    let unheard = tuner.answer(items("Media/Lead.wav"), TuningQuery::ListTunedNotes { id: ID });
    assert_eq!(unheard, Err(TunerError::Refused(TuningError::NotAnalysed { id: ID })));
    let edited = tuning(&after(
        analysed(&tuner),
        &[TuningAction::SetTunedPitch {
            id: ID,
            note: NoteId(1),
            pitch: 57.0,
        }],
    ));
    assert!(tuner.take("Media/Gone.wav".into(), edited, 48_000).is_none());
    assert_eq!(tuner.pending(), 0, "not tried again so soon");
}

#[test]
fn listening_is_shown_among_the_jobs_while_it_lasts() {
    let board = FakeJobs::new();
    let (say, said) = mpsc::channel();
    board.on_start({
        let say = say.clone();
        move |label, _, _| {
            say.send(label).unwrap();
            jobs::JobId(7)
        }
    });
    board.on_finish(move |id| say.send(format!("{} over", id.0)).unwrap());
    let media = tuner().shared.media.clone();
    let tuner = TakeTuner::with_jobs(media, Arc::new(board));
    analysed(&tuner);
    assert_eq!(said.try_iter().collect::<Vec<_>>(), ["Listening to Lead.wav", "7 over"]);
}
