//! A grouped move through playback and the independent export graph.
use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use item::{Item, ItemId};
use item_editing::{ArrangeRequest, On};
use project::{Project as _, ProjectAction, ProjectState};
use studio_engine::{Config, Output};
use track::{Track, TrackId};
use transport::{Transport as _, TransportAction};

#[test]
fn grouped_move_nulls_eight_tracks_and_four_bars_of_volume_in_playback_and_export() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tone.wav");
    let samples: Vec<f32> = (0..384000).map(|i| if i % 4800 < 2400 { 0.015 } else { -0.015 }).collect();
    audio_files::write_wav_f32(&path, 48000, &[samples]).unwrap();
    let source = audio_item::AudioItem::new(path.display().to_string());
    let tracks = (1..=8).map(|n| Track::new(TrackId(n), format!("Input {n}")));
    let items = (1..=8).map(|n| Item {
        group: Some(1),
        ..source.item(ItemId(n), TrackId(n), 1., 8.)
    });
    let mut ride = Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)));
    ride.points = [(1., 1.), (2., 0.25), (4., 0.8), (6., 0.1), (9., 1.)]
        .map(|(at, value)| curve::Point::new(at, value))
        .to_vec();
    let original = ProjectState::from_parts(tracks, items)
        .apply(&AutomationAction::AddEnvelope { envelope: ride }.into())
        .unwrap();
    let step = item_editing::plan(
        &original,
        &ArrangeRequest::NudgeItems {
            on: On::items(vec![ItemId(1)]),
            by: 8.,
        },
    )
    .unwrap();
    let actions = step
        .items
        .into_iter()
        .map(ProjectAction::from)
        .chain(step.carried)
        .collect::<Vec<_>>();
    let moved = original.apply_all(&actions).unwrap();
    assert!(moved.items.all().iter().all(|item| item.position == 9.));
    for block_frames in [128, 512] {
        let hear = |song: &ProjectState, seconds: u64| {
            let engine = crate::start_engine(Config {
                output: Output::Offline,
                block_frames,
                ..Config::default()
            })
            .unwrap();
            engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
            engine.project.execute_all(song.building_actions()).unwrap();
            let (_, bytes, _) = engine
                .render_range_wav(
                    render::Range::Span {
                        from: 0.,
                        to: seconds as f64,
                    },
                    Default::default(),
                    |_| {},
                )
                .unwrap();
            let export = hound::WavReader::new(std::io::Cursor::new(bytes))
                .unwrap()
                .samples::<f32>()
                .map(Result::unwrap)
                .collect::<Vec<_>>();
            engine.transport.execute(TransportAction::Play).unwrap();
            let mut played = Vec::new();
            engine.render_into(seconds * 48000, &mut played).unwrap();
            let worst = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0_f32, f32::max);
            assert_eq!(export.len(), played.len());
            assert!(
                worst(&played, &export) < 1e-6,
                "playback against export at {block_frames}: {}",
                worst(&played, &export)
            );
            played
        };
        let before = hear(&original, 10);
        assert!(before[2 * 96000].abs() > 0.01);
        assert!(
            (before[96000 + 1000].abs() - before[2 * 96000 + 1000].abs()).abs() > 0.001,
            "the ride is audible"
        );
        let after = hear(&moved, 18);
        let (lead, shifted) = after.split_at(8 * 96000);
        assert!(lead.iter().all(|s| s.abs() < 1e-6));
        let peak = before.iter().zip(shifted).map(|(a, b)| (a - b).abs()).fold(0_f32, f32::max);
        assert!(peak < 1e-6, "shift at {block_frames}: {peak}");
    }
    if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
        let engine = super::common::engine();
        engine.project.execute_all(moved.building_actions()).unwrap();
        let mut room = super::common::Room::new(engine, 0);
        let person = room.join(1, "Editor");
        room.pump();
        for (size, file) in [((402, 874), "858-narrow.png"), ((1600, 900), "858.png")] {
            let (mut window, _) = super::window_point::draw_at(person.clone(), "MIDI", None, None, size);
            window.settle(90.);
            headless_window::write_png(&std::path::PathBuf::from(&dir).join(file), &window.pixels()).unwrap();
        }
    }
}

#[test]
fn grouped_move_locked_glue_refuses_before_reading_overlapping_sources() {
    let engine = super::common::engine();
    let source = audio_item::AudioItem::new("absent.wav");
    let items = [(1, 1, 0.), (2, 1, 1.), (3, 2, 0.)].map(|(id, track, start)| Item {
        locked: id == 3,
        group: Some(4),
        ..source.item(ItemId(id), TrackId(track), start, 2.)
    });
    let song = ProjectState::from_parts([Track::new(TrackId(1), "A"), Track::new(TrackId(2), "B")], items);
    let request = actions::Action::Arrange(ArrangeRequest::GlueItems {
        on: On::items(vec![ItemId(1)]),
    });
    assert!(
        matches!(engine.work_out(song,&request,&studio_engine::Stop::default()),Err(actions::Refusal::Arrange(item_editing::ArrangeError::NothingToDo{why})) if why.contains("locked"))
    );
}

/// What an edit takes along is tinted before it's made: the group's other
/// item changes on the glass when one is selected, one outside it doesn't,
/// and with group follow off neither does.
#[test]
fn whats_taken_along_with_the_selection_is_seen() {
    use timeline::{Pick, TimelineAction};
    let engine = super::common::engine();
    let items = [(1, Some(4)), (2, Some(4)), (3, None)].map(|(id, group)| Item {
        group,
        ..Item::new(ItemId(id), TrackId(id), "audio", 1., 4.)
    });
    let tracks = ["Close", "Far", "Apart"].into_iter().zip(1..);
    let song = ProjectState::from_parts(tracks.map(|(name, id)| Track::new(TrackId(id), name)), items);
    engine.project.execute_all(song.building_actions()).unwrap();
    let mut room = super::common::Room::new(engine, 0);
    let person = room.join(1, "Editor");
    room.pump();
    for (size, file) in [((402, 874), "832-along-phone.png"), ((1600, 900), "832-along.png")] {
        let (mut window, screen) = super::window_point::draw_at(person.clone(), "Edit", Some(room.hub.clone()), None, size);
        let mut now = 100.;
        let mut does = |window: &mut headless_window::Headless, action: TimelineAction| {
            window.in_runtime(|| screen.run_action(action.into()));
            for _ in 0..3 {
                now += 17.;
                window.in_runtime(|| screen.tick());
                window.settle(now);
            }
            window.pixels()
        };
        let clear = does(&mut window, TimelineAction::ClearSelection);
        let shown = does(
            &mut window,
            TimelineAction::SelectItems {
                items: vec![ItemId(1)],
                how: Pick::Only,
            },
        );
        if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
            headless_window::write_png(&std::path::PathBuf::from(&dir).join(file), &shown).unwrap();
        }
        let alone = does(&mut window, TimelineAction::SetGroupFollow { on: false });
        does(&mut window, TimelineAction::SetGroupFollow { on: true });
        let mut at = |id: u64| {
            let place = super::window_point::place(&format!("t=2,track={id}"));
            let answer = super::window_point::step(&mut window, &screen, timeline_view::PointerInput::Place { at: place }, 400.);
            let middle = |n: usize| answer["at"][n].as_f64().expect("where it is") as u32;
            (middle(0), middle(1))
        };
        let (with, apart) = (at(2), at(3));
        let ink = |pixels: &headless_window::Picture, (x, y): (u32, u32)| {
            let first = ((y * pixels.width + x) * 4) as usize;
            pixels.rgba[first..first + 3].to_vec()
        };
        assert_ne!(
            ink(&shown, with),
            ink(&clear, with),
            "its group's other item is tinted, at {size:?}"
        );
        assert_eq!(ink(&shown, apart), ink(&clear, apart), "one outside the group isn't");
        assert_eq!(ink(&alone, with), ink(&clear, with), "nothing goes along with group follow off");
    }
}
