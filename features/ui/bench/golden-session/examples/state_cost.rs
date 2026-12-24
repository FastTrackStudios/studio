//! What reading the golden session's project out of its document costs:
//! the first time, after a volume change, after a clip moved, and what a
//! copy of the project costs. `cargo run --release -p golden-session --example state_cost`
use std::time::Instant;

fn main() {
    use tracing_subscriber::layer::SubscriberExt as _;
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(telemetry::hitch::Watch)).expect("one subscriber");
    telemetry::hitch::watch_this_thread();
    let text = std::fs::read_to_string(golden_session::fixture_folder().join("unbreakable.session")).expect("the fixture");
    let project = session_text::from_text(&text).expect("reads");
    let mut doc = loro_project::LoroProject::new(1);
    let actions = project.building_actions();
    doc.execute_all(&actions).expect("built");
    let time = |what: &str, f: &mut dyn FnMut()| {
        let from = Instant::now();
        let _ = telemetry::hitch::take(0);
        f();
        println!("{what}: {:.1} ms", from.elapsed().as_secs_f64() * 1e3);
        for (name, length) in telemetry::hitch::take(12) {
            println!("    {name} {:.1} ms", length.as_secs_f64() * 1e3);
        }
    };
    time("state, first", &mut || drop(doc.state()));
    time("state, unchanged", &mut || drop(doc.state()));
    let state = doc.state();
    time("a copy of the project", &mut || drop(state.clone()));
    time("dropping a copy", &mut || {
        let copy = state.clone();
        let from = Instant::now();
        drop(copy);
        println!("  (drop alone {:.1} ms)", from.elapsed().as_secs_f64() * 1e3);
    });
    let track = state.tracks.all()[10].id;
    time("execute: a volume", &mut || {
        drop(
            doc.execute_all(&[mixer::MixerAction::SetVolume {
                id: mixer::StripId::Track(track),
                gain: 0.5,
            }
            .into()])
                .unwrap(),
        )
    });
    time("state after a volume", &mut || drop(doc.state()));
    let item = state.items.all()[100].clone();
    time("execute: a clip moved", &mut || {
        drop(
            doc.execute_all(&[item::ItemAction::MoveItem {
                id: item.id,
                track: item.track,
                position: item.position + 0.5,
            }
            .into()])
                .unwrap(),
        )
    });
    time("state after a clip moved", &mut || drop(doc.state()));
    // The same edits arriving from another copy (a collaborator's).
    let mut theirs = loro_project::LoroProject::new(2);
    theirs.import_all(&[doc.snapshot()]).expect("a copy");
    time("their copy, first read", &mut || drop(theirs.state()));
    let change = doc
        .execute_all(&[mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(track),
            gain: 0.3,
        }
        .into()])
        .unwrap();
    time("a volume arriving", &mut || theirs.receive(std::slice::from_ref(&change)).unwrap());
    time("their read after it", &mut || drop(theirs.state()));
    let change = doc
        .execute_all(&[item::ItemAction::MoveItem {
            id: item.id,
            track: item.track,
            position: item.position + 1.0,
        }
        .into()])
        .unwrap();
    time("a clip move arriving", &mut || {
        theirs.receive(std::slice::from_ref(&change)).unwrap()
    });
    time("their read after it", &mut || drop(theirs.state()));
    time("ProjectState from its own actions (apply_all)", &mut || {
        drop(project::ProjectState::default().apply_all(&actions))
    });
    // Repeated, to profile: `REPEAT=30` (a volume, then the project read).
    let repeat: usize = std::env::var("REPEAT").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    for n in 0..repeat {
        let gain = if n % 2 == 0 { 0.4 } else { 0.6 };
        doc.execute_all(&[mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(track),
            gain,
        }
        .into()])
            .unwrap();
        drop(doc.state());
    }
}
