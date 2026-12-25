//! One device in a chart's room over a real Drive node, driven by lines on
//! stdin: what `together.py` beside it runs two of. No window.
//!
//! `together new <session file>` writes a chart to do it with.
//! `together <node ws url> <session file> <person number> <folder of its own>`, then
//! `chord <bar> <chord>`, `bars <before> <chord> <chord>…`, `undo`,
//! `say` (prints who is here, whether it writes the file, and the chart).

use std::io::BufRead as _;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use carrier::Carrier as _;
use chart::ChartAction;
use drive_carrier::DriveCarrier;
use drive_client::{Event, Status};
use futures_util::StreamExt as _;
use keyflow_live_assembly::{Person, Together};
use project::{HistoryAction, Project as _, ProjectAction};

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    if let [new, file] = &asked[..]
        && new == "new"
    {
        let text = "#C 120bpm 4/4\n\nVS 4\nC\nF\nG\nC\n\nCH 4\nF\nG\nC\nC\n";
        let song = keyflow_drive::new_song("Together", |_| text.to_owned(), |_| false).expect("a song");
        std::fs::write(file, session_text::to_text(&song.held.state)).expect("written");
        return;
    }
    let [node, file, number, data] = &asked[..] else {
        eprintln!("together <node ws url> <session file> <person number> <folder of its own>");
        std::process::exit(2);
    };
    let number: u64 = number.parse().expect("a person's number");
    let song = session_text::from_text(&std::fs::read_to_string(file).expect("the file")).expect("a song");
    let person = Person {
        name: format!("Person {number}"),
        author: session::Author {
            person: session::PersonId(number),
            device: session::DeviceId(100 + number),
        },
        device: session::DeviceKind::Desktop,
        edits: true,
        keeps: true,
    };
    let together = Together::open(&song, &person, now_ms()).expect("a document");
    let carrier = DriveCarrier::new(carrier::PeerId(together.author().peer()));
    let vouched = carrier.clone();
    together.enter(Arc::new(carrier.clone()), Arc::new(move |peer| vouched.standing(peer)), now_ms());
    let room = drive_carrier::room("test", "Studio/Songs/Together/Together.session");
    // Nothing of this computer's own Drive is read or kept.
    drive_client::set_data_dir(data);
    let (drive, mut events) = drive_client::Drive::connect(Some(node.clone()));
    drive.open(&room);
    drive.hold(&room);

    let (say, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if say.send(line).is_err() {
                break;
            }
        }
    });
    let mut turn = tokio::time::interval(Duration::from_millis(20));
    loop {
        tokio::select! {
            Some(event) = events.next() => match event {
                Event::Status(Status::Online) => carrier.online(),
                Event::Status(Status::Offline) => carrier.cut(),
                Event::Presence { doc, peer, json, .. } if doc == room => match json {
                    Some(said) => carrier.heard(peer, &said),
                    None => carrier.left(peer),
                },
                _ => {}
            },
            _ = turn.tick() => {
                loop {
                    match lines.try_recv() {
                        Ok(line) => done(&together, &carrier, &line),
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => return,
                    }
                }
                together.step(now_ms());
                for said in carrier.take_outgoing() {
                    drive.set_presence(&room, said);
                }
            }
        }
    }
}

fn done(together: &Together, carrier: &DriveCarrier, line: &str) {
    let song = together.room().song();
    let words: Vec<&str> = line.split_whitespace().collect();
    let edit = match &words[..] {
        ["chord", bar, chord] => ChartAction::SetChord {
            bar: bar.parse().expect("a bar"),
            beat: 1,
            chord: (*chord).to_owned(),
        },
        ["bars", before, chords @ ..] => ChartAction::InsertBars {
            before: before.parse().expect("a bar"),
            bars: chords.join("\n"),
        },
        ["undo"] => {
            let undone = song.execute(ProjectAction::History(HistoryAction::Undo)).is_ok();
            println!("undone {undone}");
            return;
        }
        ["say"] => {
            let state = song.state();
            let chart = session_chart::text_of(&state, &session_chart::open(&state).expect("a chart"));
            println!(
                "here {} online {} keeps {} chart {chart:?}",
                carrier.peers().len() + 1,
                carrier.is_online(),
                together.room().keeps()
            );
            return;
        }
        _ => {
            println!("unknown {line}");
            return;
        }
    };
    let done = session_chart::edit(&song.state(), &edit)
        .map_err(|why| why.to_string())
        .and_then(|actions| song.execute_all(actions).map_err(|why| why.to_string()));
    println!("done {}", done.map_or_else(|why| why, |()| "ok".to_owned()));
}
