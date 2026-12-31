//! The six session fixtures (made-up REAPER projects, `rpp`'s
//! `tests/fixtures/sessions`) through DAWproject: all of each the format
//! holds comes back as it was.

use std::path::Path;

use midi_item::MidiItem;

use super::*;

fn round(value: f64) -> i64 {
    (value * 1e6).round() as i64
}

/// What the format holds of `project`, a line for each thing.
fn held(project: &ProjectState) -> Vec<String> {
    let tracks = project.tracks.all();
    let place = |id: TrackId| tracks.iter().position(|track| track.id == id);
    let mut held = vec![format!("tempo {} {:?}", project.tempo.bpm, project.tempo.signature)];
    held.extend(project.tempo.points().iter().map(|point| {
        let at = round(point.at);
        format!("tempo at {at}: {} {:?}", point.bpm, point.signature)
    }));
    let mut marks: Vec<_> = project
        .marks
        .markers()
        .iter()
        .map(|mark| (round(mark.at), mark.name.clone(), mark.color))
        .collect();
    marks.extend(
        project
            .marks
            .regions()
            .iter()
            .map(|region| (round(region.start), region.name.clone(), region.color)),
    );
    marks.sort();
    held.extend(marks.iter().map(|mark| format!("mark {mark:?}")));
    for track in tracks {
        let strip = project.mixer.strip(track.id);
        let levels = (round(strip.gain), round(strip.pan), strip.muted, strip.soloed);
        let look = project.mixer.look(track.id).color;
        held.push(format!(
            "track {:?} in {:?} {levels:?} {look:?}",
            track.name,
            track.parent.and_then(place)
        ));
        let mut items: Vec<&Item> = project.items.on(track.id).collect();
        items.sort_by(|a, b| a.position.total_cmp(&b.position));
        held.extend(items.into_iter().map(|item| {
            let content = match MidiItem::of(item) {
                Some(content) => format!("{:?}", content.notes.values().collect::<Vec<_>>()),
                None => format!(
                    "{:?}",
                    audio_item::AudioItem::from_data(&item.data).map(|audio| (audio.source, round(audio.gain)))
                ),
            };
            let (at, length, offset, rate) = (round(item.position), round(item.length), round(item.offset), round(item.rate));
            format!(
                "  {} {at} {length} {offset} x{rate} {} {:?} {content}",
                item.kind, item.muted, item.name
            )
        }));
    }
    held
}

#[test]
fn every_session_fixture_comes_back_through_dawproject() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/sessions");
    let mut seen = 0;
    for entry in std::fs::read_dir(&folder).expect("the fixtures").flatten() {
        let path = entry.path();
        let text = std::fs::read_to_string(&path).expect("it reads");
        let file = rpp::parse_project_text(&text).expect("it parses");
        let project = ProjectState::default()
            .apply_all(&rpp_to_project::open(&file).actions)
            .expect("it builds");
        let back = through(&project).project;
        assert_eq!(held(&back), held(&project_to_rpp::heard(&project)), "{}", path.display());
        seen += 1;
    }
    assert_eq!(seen, 6);
}
