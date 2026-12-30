use super::*;
use project::Project;
use track::Track;

fn engine() -> Engine {
    crate::start_engine(studio_engine::Config {
        output: studio_engine::Output::Offline,
        ..Default::default()
    })
    .unwrap()
}
#[test]
fn align_recovers_the_sample_and_polarity_and_the_copy_nulls() {
    let engine = engine();
    let dir = tempfile::tempdir().unwrap();
    let mut noise = 123u32;
    let hits: Vec<_> = (0..RATE)
        .map(|i| {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            if (8000..12100).contains(&i) {
                (noise as i32 as f32) * 1e-10
            } else {
                0.
            }
        })
        .collect();
    let mut tracks = vec![];
    let mut items = vec![];
    for (n, (name, lag, flip)) in [
        ("OHs", 0, false),
        ("Kick", 137, true),
        ("Snare", 57, false),
        ("Room", 201, true),
        ("Kick Trig", 137, false),
    ]
    .into_iter()
    .enumerate()
    {
        let id = TrackId(n as u64 + 1);
        let path = dir.path().join(format!("{n}.wav"));
        let mut audio = hits.clone();
        audio.rotate_right(lag);
        if flip {
            for v in &mut audio {
                *v = -*v
            }
        }
        audio_files::write_wav_f32(&path, RATE as u32, &[audio]).unwrap();
        tracks.push(Track::new(id, name));
        items.push(audio_item::AudioItem::new(path.display().to_string()).item(item::ItemId(id.0), id, 0., 1.));
    }
    let song = ProjectState::from_parts(tracks, items);
    engine.project.execute_all(song.building_actions()).unwrap();
    let kit = measure(&engine, &song, &[1, 2, 3, 4, 5].map(TrackId), None, 0.).unwrap();
    let mic = &kit.mics[1];
    assert_eq!(mic.proposed, Fix { samples: -137, flip: true });
    assert_eq!(kit.mics[2].proposed, Fix { samples: -57, flip: false });
    assert!(!kit.mics[3].apply);
    assert_eq!(kit.mics[4].proposed.samples, -137);
    assert!((0..RATE).all(|i| mic.sample(i, mic.proposed) == kit.mics[0].audio[i]));
    let edits = kit.edits(&song);
    let args = serde_json::json!({"tracks":[1,2,3,4,5],"from":0.});
    let (report, dry) = requested(&engine, &song, &args).unwrap();
    assert!(dry.is_empty());
    assert_eq!(report["mics"][1]["proposed"]["samples"], -137);
    let mut apply = args;
    apply["apply"] = true.into();
    assert_eq!(requested(&engine, &song, &apply).unwrap().1, edits);
    let mut tone = mic.clone();
    tone.audio = Arc::new((0..RATE).map(|i| (i as f32 * std::f32::consts::TAU / 96.).sin()).collect());
    tone.proposed = Fix::default();
    assert!(ambiguous(&tone, &tone, 8000, 1.));
    engine
        .run_batch(actions::Batch {
            by: session::Author::LOCAL,
            actions: edits,
            label: None,
            if_revision: None,
        })
        .unwrap();
    let applied = engine.project.state();
    assert_eq!(setting(&applied, mic.id, 48000), mic.proposed);
    assert_eq!(applied.items, song.items);
    let saved: ProjectState = serde_json::from_slice(&serde_json::to_vec(&applied).unwrap()).unwrap();
    // The actual audio processor must flip and advance, not just store a setting.
    let files = engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::Listen(render::ListenAction::RenderPoints(render::RenderPoints {
                points: [TrackId(1), TrackId(2)]
                    .map(|track| render::Point {
                        track,
                        at: render::Tap::PostFx,
                    })
                    .to_vec(),
                span: render::Span::new(0., 1.),
                folder: Some(dir.path().display().to_string()),
                exact: true,
                master: None,
            })),
        })
        .unwrap()
        .unwrap();
    let files: Vec<render::PointFile> = serde_json::from_value(files).unwrap();
    let wav = |n: usize| {
        hound::WavReader::open(&files[n].path)
            .unwrap()
            .samples::<f32>()
            .map(Result::unwrap)
            .step_by(2)
            .collect::<Vec<_>>()
    };
    let (a, b) = (wav(0), wav(1));
    let lag = alignment_dsp::offset::correlate(
        &a.iter().copied().map(f64::from).collect::<Vec<_>>(),
        &b.iter().copied().map(f64::from).collect::<Vec<_>>(),
        48000.,
        -0.01,
        0.01,
        0.90,
    );
    assert!(
        lag.score > 0.999 && (lag.seconds * 48000.).abs() < 0.5,
        "post FX {lag:?}, peaks {} {}",
        hit(&a),
        hit(&b)
    );
    assert_eq!(setting(&saved, mic.id, 48000), mic.proposed);
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: project::HistoryAction::Undo.into(),
        })
        .unwrap();
    assert_eq!(engine.project.state().effects, song.effects);
    let apply_items = serde_json::json!({"tracks":[1,2,3,4,5],"reference":1,"item_offsets":true,"preview_anchors":true,"apply":true});
    let (preview, actions) = requested(&engine, &song, &apply_items).unwrap();
    assert!(!actions.is_empty());
    assert!(preview["mics"][1]["anchors"].as_array().is_some_and(|rows| !rows.is_empty()));
    engine
        .run_batch(actions::Batch {
            by: session::Author::LOCAL,
            actions,
            label: None,
            if_revision: None,
        })
        .unwrap();
    let slipped = engine.project.state();
    assert_eq!(slipped.effects, song.effects);
    let shifted = measure(&engine, &slipped, &[1, 2, 3, 5].map(TrackId), Some(TrackId(1)), 0.).unwrap();
    for mic in &shifted.mics[1..] {
        assert!(mic.audio.as_slice() == shifted.mics[0].audio.as_slice(), "the corrected copy nulls");
    }
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: project::HistoryAction::Undo.into(),
        })
        .unwrap();
    assert_eq!(engine.project.state().items, song.items);
    let mut check = kit.clone();
    check.mics = vec![tone.clone(), tone];
    check.mics[1].apply = true;
    check.mics[1].proposed.samples = 96;
    assert!(check.item_edits(&song, 0.).unwrap_err().contains("unique"));
    let mut pair = kit.clone();
    pair.mics.truncate(2);
    let overlap = audio_item::AudioItem::new("other.wav").item(item::ItemId(20), TrackId(2), 0., 1.);
    let both = song.apply_all(&[item::ItemAction::AddItem { item: overlap }.into()]).unwrap();
    assert!(pair.item_edits(&both, 0.).unwrap_err().contains("one unlocked"));
    if let Some(folder) = std::env::var_os("STUDIO_SHOTS") {
        let dom = VirtualDom::new(page).with_root_context(kit);
        let mut window = headless_window::Headless::new(dom, (1100, 650), 0.);
        window.settle(10.);
        let at = window.middle("[data-anchors=toggle]").unwrap();
        window.down(at, 11.);
        window.up(at, 12.);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while window.find("[data-anchor=onset]").is_none() {
            assert!(std::time::Instant::now() < until, "the phrase is shown");
            window.settle(20.);
        }
        headless_window::write_png(&std::path::PathBuf::from(folder).join("880.png"), &window.pixels()).unwrap();
    }
}

fn page() -> Element {
    let data = use_context::<Kit>();
    rsx! {view::Page{data,apply:move |_|{},listen:move |_|{},close:move |_|{}}}
}

#[test]
#[ignore = "Local, user-provided session copies. Set ALIGN_PROOF to a scratch song directory."]
fn align_album_proof() {
    let folder = std::path::PathBuf::from(std::env::var_os("ALIGN_PROOF").unwrap());
    let engine = engine();
    engine.open_song_file(&folder.join("kit.RPP")).unwrap();
    let song = engine.project.state();
    let id = song
        .tracks
        .all()
        .iter()
        .filter(|t| t.name.eq_ignore_ascii_case("Drums"))
        .max_by_key(|t| targets(&song, &[t.id]).len())
        .unwrap()
        .id;
    let from = std::env::var("ALIGN_FROM").unwrap().parse().unwrap();
    let kit = measure(&engine, &song, &[id], None, from).unwrap();
    let mut original = kit.clone();
    original.independent(kit.reference).unwrap();
    println!("original {}", serde_json::to_string(&original.readings()).unwrap());
    println!("protected {}", serde_json::to_string(&kit.readings()).unwrap());
    if let Some(source) = std::env::var_os("ALIGN_ORIGINAL") {
        let old = hound::WavReader::open(std::path::PathBuf::from(source).join("raw-after.wav")).unwrap();
        assert!(old.into_samples::<f32>().map(Result::unwrap).eq(original.sum(true, None)));
    }
    let a = &kit.mics[kit.reference];
    println!("start {from} hits {:?} reference {}", kit.hits, a.name);
    for (i, m) in kit.mics.iter().enumerate() {
        let t = kit.at(i);
        println!(
            "{} {} {} {} {} {:.4} {:.4} {} peak {:.5}",
            m.id.0,
            m.name,
            m.proposed.samples,
            m.proposed.flip,
            m.apply,
            correlation(a, m, m.old, t),
            correlation(a, m, m.proposed, t),
            m.reason,
            m.audio.iter().map(|v| v.abs()).fold(0f32, f32::max)
        );
    }
    for (n, x) in kit.matched(None).into_iter().enumerate() {
        let name = ["before", "after"][n];
        audio_files::write_wav_f32(&folder.join(format!("{name}.wav")), RATE as u32, &[x]).unwrap();
        audio_files::write_wav_f32(&folder.join(format!("raw-{name}.wav")), RATE as u32, &[kit.sum(n == 1, None)]).unwrap();
    }
    let dom = VirtualDom::new(page).with_root_context(kit);
    let mut window = headless_window::Headless::new(dom, (1120, 950), 0.);
    window.settle(20.);
    let picture = window.pixels();
    let mut encoder = png::Encoder::new(
        std::fs::File::create(folder.join("alignment.png")).unwrap(),
        picture.width,
        picture.height,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&picture.rgba).unwrap();
}

#[test]
fn uncertain_or_destructive_pair_corrections_are_left_out() {
    let audio = Arc::new(
        (0..RATE)
            .map(|i| (std::f32::consts::TAU * 80. * i as f32 / RATE as f32).sin())
            .collect(),
    );
    let mic = |id, name: &str| Mic {
        id: TrackId(id),
        name: name.into(),
        audio: Arc::clone(&audio),
        old: Fix::default(),
        proposed: Fix::default(),
        attack: 4000,
        apply: true,
        reason: String::new(),
        follows: None,
    };
    let mut kit = Kit {
        mics: vec![
            mic(1, "OHs"),
            mic(2, "Kick In"),
            mic(3, "Kick Out"),
            mic(4, "Snare Top"),
            mic(5, "Snare Bottom"),
        ],
        rate: 48000,
        reference: 0,
        hits: [4000; 2],
    };
    kit.mics[1].apply = false;
    kit.mics[2].proposed.samples = 194;
    kit.mics[4].proposed.flip = true;
    let readings = kit.readings();
    assert_eq!(readings.len(), 2);
    assert!(readings[1].after.r < -0.99 && readings[1].after.low_dbfs < -120.);
    kit.protect_pairs();
    assert!(kit.mics[1..].iter().all(|m| !m.apply));
    assert!(kit.readings().iter().all(|p| p.before == p.after));
}
