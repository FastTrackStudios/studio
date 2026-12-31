//! An item insert sees just its own signal, even where a neighbour overlaps.
use audio_item::AudioItem;
use effect_chains::{EffectsAction, Owner};
use item::ItemId;
use project::{Project, ProjectAction, ProjectState};
use render::{Listening as _, Point, RenderPoints, Span, Tap};
use track::{Track, TrackId};

#[test]
fn item_insert_matches_track_gain_without_turning_down_the_neighbour() {
    let engine = super::common::engine();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("input.wav");
    audio_files::write_wav_f32(&path, 48000, &[vec![0.25; 48000]]).unwrap();
    let audio = AudioItem::new(path.display().to_string());
    let item = |n, t, start| audio.item(ItemId(n), TrackId(t), start, 0.5);
    let song = ProjectState::from_parts(
        (1..=4).map(|n| Track::new(TrackId(n), format!("Channel {n}"))),
        [item(1, 1, 0.), item(2, 1, 0.25), item(3, 2, 0.), item(4, 3, 0.25), item(5, 4, 0.)],
    );
    engine.project.execute_all(song.building_actions()).unwrap();
    let apply = |owner, id: &str| {
        let mut chain = effect_chains::new_chain(owner);
        chain.lanes[0].blocks.push(signal::Block::signal(id, "gain").param("gain", -6.));
        ProjectAction::Effects(EffectsAction {
            owner,
            action: signal::ChainAction::ReplaceChain { chain },
        })
    };
    engine
        .project
        .execute_all(vec![apply(Owner::Item(ItemId(1)), "10"), apply(Owner::Track(TrackId(2)), "11")])
        .unwrap();
    let files = engine
        .listening
        .render_points(RenderPoints {
            points: (1..=4)
                .map(|n| Point {
                    track: TrackId(n),
                    at: Tap::PostFx,
                })
                .collect(),
            span: Span::new(0., 1.),
            folder: Some(folder.path().display().to_string()),
            exact: true,
            master: None,
        })
        .unwrap();
    let samples = |n: usize| {
        hound::WavReader::open(&files[n].path)
            .unwrap()
            .samples::<f32>()
            .map(Result::unwrap)
            .collect::<Vec<_>>()
    };
    let [mixed, wet, neighbour, dry] = [0, 1, 2, 3].map(samples);
    assert!(wet[12000] > 0. && wet[12000] < dry[12000] * 0.6);
    let worst = mixed
        .iter()
        .zip(&wet)
        .zip(&neighbour)
        .map(|((a, b), c)| (a - (b + c)).abs())
        .fold(0_f32, f32::max);
    assert!(worst < 1e-6, "worst residual {worst}");
}

#[test]
fn item_insert_tail_rings_across_an_adjacent_item_with_latency_compensated() {
    let engine = super::common::engine();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("pulses.wav");
    let mut audio = vec![0.; 24000];
    audio[4000] = 0.125;
    audio[23980] = 0.25;
    audio_files::write_wav_f32(&path, 48000, &[audio]).unwrap();
    let source = AudioItem::new(path.display().to_string());
    let track = TrackId(1);
    let song = ProjectState::from_parts(
        [Track::new(track, "Insert")],
        [source.item(ItemId(1), track, 0., 0.5), source.item(ItemId(2), track, 0.5, 0.5)],
    );
    engine.project.execute_all(song.building_actions()).unwrap();
    let owner = Owner::Item(ItemId(1));
    let mut chain = effect_chains::new_chain(owner);
    chain.lanes[0].blocks = vec![
        signal::Block::signal("10", "align").param("delay_samples", -128.),
        signal::Block::signal("11", "align").param("delay_samples", 192.),
    ];
    let replace = |chain| {
        ProjectAction::Effects(EffectsAction {
            owner,
            action: signal::ChainAction::ReplaceChain { chain },
        })
    };
    let render = || {
        let files = engine
            .listening
            .render_points(RenderPoints {
                points: vec![Point { track, at: Tap::PostFx }],
                span: Span::new(0., 1.),
                folder: Some(folder.path().display().to_string()),
                exact: true,
                master: None,
            })
            .unwrap();
        hound::WavReader::open(&files[0].path)
            .unwrap()
            .samples::<f32>()
            .map(Result::unwrap)
            .step_by(2)
            .collect::<Vec<_>>()
    };
    let plain = render();
    engine.project.execute_all(vec![replace(chain)]).unwrap();
    let played = render();
    let peaks = played
        .iter()
        .enumerate()
        .filter(|(_, s)| s.abs() > 0.05)
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    assert_eq!(peaks, [4064, 24044, 28000, 47980]);
    engine.project.execute_all(vec![replace(effect_chains::new_chain(owner))]).unwrap();
    assert!(plain == render(), "removing the inserts restores the exact dry signal");
}
