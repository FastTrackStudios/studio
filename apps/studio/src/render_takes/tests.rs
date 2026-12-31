use super::*;
use track::{Track, TrackId};

fn picker() -> Element {
    let choices = vec![
        ("Track input".into(), Tap::Input),
        ("Before all inserts".into(), Tap::PreFx),
        ("Before insert 1".into(), Tap::FxIn { place: 1 }),
        ("After insert 1".into(), Tap::FxOut { place: 1 }),
        ("After all inserts".into(), Tap::PostFx),
    ];
    rsx! { Picker { choices,count:2,working:false,error:String::new(),close:move |_|{},start:move |_|{} } }
}

#[test]
fn render_as_take_cancellation_and_undo_keep_the_original_and_all_previous_takes() {
    use std::cell::Cell;

    let engine = crate::start_engine(studio_engine::Config {
        output: studio_engine::Output::Offline,
        ..Default::default()
    })
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    engine.new_session(&folder).unwrap();
    let wav = dir.path().join("source.wav");
    let mut samples = vec![0.; 48000];
    samples[12000..12100].fill(0.25);
    audio_files::write_wav_f32(&wav, 48000, &[samples]).unwrap();
    let id = ItemId(1);
    let track = TrackId(1);
    let source = audio_item::AudioItem::new(wav.display().to_string()).item(id, track, 0., 1.);
    let song = ProjectState::from_parts([Track::new(track, "Input")], [source]);
    engine.project.execute_all(song.building_actions()).unwrap();
    let owner = effect_chains::Owner::Track(track);
    let mut chain = effect_chains::new_chain(owner);
    let mut block = signal::Block::signal("1", "align");
    block.params.insert("invert".into(), 1.);
    chain.lanes[0].blocks.push(block);
    engine
        .project
        .execute_all(vec![ProjectAction::Effects(effect_chains::EffectsAction {
            owner,
            action: signal::ChainAction::ReplaceChain { chain },
        })])
        .unwrap();
    let initial = engine.project.state();
    let before = Tap::FxIn { place: 1 };
    let after = Tap::FxOut { place: 1 };
    let printed = |song: &ProjectState, tap: &Tap| {
        let result = render(&engine, song, &[id], tap, "Print", || false).unwrap();
        let edits = result.publish();
        engine.project.execute_all(edits).unwrap();
        let state = engine.project.state();
        let item = state.items.get(id).unwrap();
        assert_eq!(item.data, initial.items.get(id).unwrap().data);
        let audio = audio_item::AudioItem::from_data(&item.takes.last().unwrap().data).unwrap();
        let mut reader = hound::WavReader::open(audio.source.0).unwrap();
        let peak = reader
            .samples::<f32>()
            .map(Result::unwrap)
            .max_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap();
        (state, peak)
    };
    let (first, positive) = printed(&initial, &before);
    let (second, negative) = printed(&first, &after);
    assert!(positive > 0. && negative < 0., "{positive} {negative}");
    assert_eq!(second.items.get(id).unwrap().takes.len(), 2);
    assert_eq!(first.comping(Owner::Item(id)).active(), second.comping(Owner::Item(id)).active());
    let count = || std::fs::read_dir(folder.join("Media")).unwrap().count();
    let kept = count();
    let polls = Cell::new(0);
    let stopped = render(&engine, &second, &[id], &before, "Cancelled", || {
        polls.set(polls.get() + 1);
        polls.get() == 3
    });
    assert_eq!(stopped.err().as_deref(), Some("Render cancelled"));
    assert_eq!(count(), kept);
    assert_eq!(engine.project.state(), second);
    for prior in [first, initial] {
        engine
            .project
            .execute_all(vec![ProjectAction::History(project::HistoryAction::Undo)])
            .unwrap();
        assert_eq!(engine.project.state(), prior);
    }
    if let Some(folder) = std::env::var_os("STUDIO_SHOTS") {
        let mut window = headless_window::Headless::new(VirtualDom::new(picker), (390, 510), 0.);
        window.settle(5.);
        headless_window::write_png(&std::path::PathBuf::from(folder).join("876.png"), &window.pixels()).unwrap();
    }
}
