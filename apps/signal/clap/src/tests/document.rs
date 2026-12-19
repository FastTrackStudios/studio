//! A timeline read becomes the sampler's document: its notes on their
//! lines, its CCs (articulation switches among them), and a tempo map whose
//! every point is where the host's seconds put it, ramps included.

use clap_extensions::timeline::{Control, Tempo, TempoShape};
use clap_extensions::timeline_notes::{NotesTimeline, TimelineCtrl, TimelineNote, seconds_at};
use sampler_bank::document::qn_to_sec;

use crate::timeline::{SEED, document_of};

fn ramped() -> Vec<Tempo> {
    let k = (60.0 - 120.0) / 4.0;
    let ramp = 60.0 / k * (60.0f64 / 120.0).ln();
    vec![
        Tempo {
            qn: 0.0,
            seconds: 0.0,
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
            shape: TempoShape::Ramp,
        },
        Tempo {
            qn: 4.0,
            seconds: ramp,
            bpm: 60.0,
            numerator: 4,
            denominator: 4,
            shape: TempoShape::Step,
        },
    ]
}

fn read() -> NotesTimeline {
    let tempo = ramped();
    let note = |start_qn: f64, end_qn: f64, channel: u8, key: u8| TimelineNote {
        start_qn,
        end_qn,
        start_seconds: seconds_at(&tempo, start_qn),
        end_seconds: seconds_at(&tempo, end_qn),
        note_id: -1,
        port: 0,
        channel,
        key,
        velocity: 90,
        release_velocity: 64,
        articulation: None,
    };
    NotesTimeline {
        revision: 3,
        from_qn: f64::NEG_INFINITY,
        to_qn: f64::INFINITY,
        end_qn: 8.0,
        notes: vec![note(0.0, 2.1, 0, 60), note(2.0, 4.0, 0, 62), note(1.0, 3.0, 1, 48)],
        ctrls: vec![
            TimelineCtrl {
                qn: 0.0,
                seconds: 0.0,
                port: 0,
                channel: 0,
                control: Control::Cc { controller: 58, value: 2 },
            },
            TimelineCtrl {
                qn: 1.0,
                seconds: 0.5,
                port: 0,
                channel: 1,
                control: Control::PitchBend(9000),
            },
        ],
        tempo,
        processed: true,
        ..NotesTimeline::default()
    }
}

#[test]
fn notes_keep_their_line_and_ccs_their_channel() {
    let doc = document_of(&read(), SEED);
    assert_eq!((doc.version, doc.seed), (3, SEED));
    let lines: Vec<(u8, u8)> = doc.notes.iter().map(|n| (n.chan, n.pitch)).collect();
    assert_eq!(lines, [(0, 60), (0, 62), (1, 48)]);
    let ccs: Vec<(u8, u8, u8)> = doc.ccs.iter().map(|c| (c.chan, c.cc, c.val)).collect();
    assert_eq!(ccs, [(0, 58, 2)], "CC58 kept; the bend isn't played yet");
}

#[test]
fn the_documents_seconds_are_the_hosts_through_a_ramp() {
    let read = read();
    let doc = document_of(&read, SEED);
    // Every 1/64 QN step boundary, and so every note, lands on the host's
    // own seconds; in between, within the step's linearisation.
    for i in 0..=256 {
        let qn = f64::from(i) / 64.0 * 2.0;
        let host = seconds_at(&read.tempo, qn);
        let ours = qn_to_sec(&doc.tempo, qn);
        assert!((host - ours).abs() < 1e-9, "qn {qn}: host {host} s, document {ours} s");
    }
}
