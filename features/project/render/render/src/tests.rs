extern crate std;
use std::vec::Vec;

use marker::{Marker, Region};
use track::Track;

use super::*;

fn t(n: u64) -> TrackId {
    TrackId(n)
}

fn m(n: u64) -> MarkId {
    MarkId(n)
}

fn tracks() -> Tracks {
    Tracks::from_tracks([Track::new(t(1), "Drums"), Track::new(t(2), "Bass"), Track::new(t(3), "Keys")])
}

/// The reference session `markers-only`: two regions, Verse 1 (0–8 s) and
/// Bridge (8–12 s), and no items.
fn markers_only() -> Marks {
    Marks::from_parts(
        [],
        [Region::new(m(201), 0.0, 8.0, "Verse 1"), Region::new(m(202), 8.0, 12.0, "Bridge")],
        [],
    )
}

fn song<'a>(tracks: &'a Tracks, marks: &'a Marks, items_end: f64) -> Song<'a> {
    Song {
        title: "Unbreakable",
        tracks,
        marks,
        items_end,
        longer: &[],
        selection: None,
    }
}

fn paths(files: &[PlannedFile]) -> Vec<&str> {
    files.iter().map(|file| file.path.as_str()).collect()
}

// ── the whole song ────────────────────────────────────────────────────

/// The reference session that rendered 0 frames: its song ends where its
/// last region does, 12 s, as the old render (given `to`) had it.
#[test]
fn a_song_of_markers_alone_ends_at_its_last_region() {
    assert_eq!(song_end(0.0, &markers_only()), 12.0);
    let files = plan(&RenderRequest::default(), song(&tracks(), &markers_only(), 0.0)).expect("planned");
    assert_eq!((files[0].from, files[0].to), (0.0, 12.0));
    assert_eq!(files[0].frames(48_000), 576_000);
}

/// A click that only goes to the headphones plays for ten minutes under a
/// song of four: the mix and the stems in it are the song's length, its own
/// file is as long as it is, and each has its tail.
#[test]
fn a_track_that_isnt_in_the_mix_is_as_long_as_it_is_when_asked_for() {
    let (tracks, marks, longer) = (tracks(), Marks::default(), [(t(3), 601.0)]);
    let lengths = |source: Source, range: Range, marks: &Marks| -> Vec<f64> {
        let request = RenderRequest {
            source,
            range,
            tail_ms: 2_000,
            ..RenderRequest::default()
        };
        let song = Song {
            longer: &longer,
            ..song(&tracks, marks, 240.0)
        };
        plan(&request, song).expect("planned").iter().map(|file| file.to).collect()
    };
    let all = || [t(1), t(2), t(3)].into();

    assert_eq!(
        lengths(Source::Master, Range::WholeSong, &marks),
        [242.0],
        "its last note still rings out"
    );
    assert_eq!(
        lengths(Source::Stems { tracks: all() }, Range::WholeSong, &marks),
        [242.0, 242.0, 603.0]
    );
    assert_eq!(
        lengths(Source::Alone { tracks: all() }, Range::WholeSong, &marks),
        [242.0, 242.0, 603.0]
    );
    assert_eq!(lengths(Source::Solo { tracks: [t(1)].into() }, Range::WholeSong, &marks), [242.0]);
    assert_eq!(lengths(Source::Solo { tracks: [t(3)].into() }, Range::WholeSong, &marks), [603.0]);
    let passage = Range::Span { from: 10.0, to: 20.0 };
    assert_eq!(
        lengths(Source::Stems { tracks: all() }, passage, &marks),
        [22.0; 3],
        "a passage is what was asked"
    );
    let ends = Marks::from_parts([Marker::new(m(1), 200.0, END_MARKER)], [], []);
    assert_eq!(
        lengths(Source::Stems { tracks: all() }, Range::WholeSong, &ends),
        [202.0; 3],
        "=END ends them all"
    );
}

#[test]
fn the_song_ends_at_the_latest_of_items_markers_and_regions() {
    assert_eq!(song_end(16.0, &markers_only()), 16.0, "items past the regions");
    let marker_late = Marks::from_parts([Marker::new(m(1), 20.0, "Outro")], [], []);
    assert_eq!(song_end(16.0, &marker_late), 20.0);
    assert_eq!(song_end(0.0, &Marks::default()), 0.0);
}

#[test]
fn start_and_end_markers_say_where_a_whole_song_is() {
    let marks = Marks::from_parts(
        [
            Marker::new(m(1), 2.0, START_MARKER),
            Marker::new(m(2), 10.0, END_MARKER),
            Marker::new(m(3), 30.0, "Later"),
        ],
        [],
        [],
    );
    assert_eq!(song_start(&marks), 2.0);
    assert_eq!(song_end(40.0, &marks), 10.0, "=END wins over items and markers");
    assert_eq!(song_start(&Marks::default()), 0.0);
}

// ── planning ──────────────────────────────────────────────────────────

#[test]
fn the_default_is_the_old_mix_render() {
    let request = RenderRequest::default();
    assert_eq!(
        request.format,
        Format {
            sample_rate: 48_000,
            sample: Sample::Float32,
            channels: Channels::Stereo,
            file_type: FileType::Wav
        }
    );
    let files = plan(&request, song(&tracks(), &Marks::default(), 16.0)).expect("planned");
    assert_eq!(
        files,
        [PlannedFile {
            path: "Renders/Unbreakable.wav".into(),
            from: 0.0,
            to: 16.0,
            hears: Hears::Master
        }]
    );
}

#[test]
fn stems_are_a_file_per_track_each_soloed() {
    let request = RenderRequest {
        source: Source::Stems {
            tracks: [t(3), t(1)].into(),
        },
        naming: Naming {
            folder: "Stems".into(),
            pattern: "$project - $tracknumber $track".into(),
        },
        ..RenderRequest::default()
    };
    let files = plan(&request, song(&tracks(), &Marks::default(), 16.0)).expect("planned");
    assert_eq!(
        paths(&files),
        ["Stems/Unbreakable - 01 Drums.wav", "Stems/Unbreakable - 03 Keys.wav"]
    );
    assert_eq!(files[1].hears, Hears::Solo { tracks: [t(3)].into() });
}

#[test]
fn tracks_alone_are_a_file_per_track_as_it_leaves_its_own_fader() {
    let request: RenderRequest = serde_json::from_str(r#"{"source":{"source":"alone","tracks":[3,1]}}"#).expect("reads");
    let request = RenderRequest {
        naming: Naming {
            folder: "Alone".into(),
            pattern: "$track".into(),
        },
        ..request
    };
    let files = plan(&request, song(&tracks(), &Marks::default(), 16.0)).expect("planned");
    assert_eq!(paths(&files), ["Alone/Drums.wav", "Alone/Keys.wav"]);
    let point = Point::post_fader(t(3));
    assert_eq!(files[1].hears, Hears::Point { point });
}

#[test]
fn a_version_is_the_mix_without_the_other_versions_tracks() {
    let tracks = tracks();
    assert_eq!(
        versions(&tracks, &[t(3), t(1)]),
        [
            Version {
                name: "Drums".into(),
                tracks: [t(1)].into()
            },
            Version {
                name: "Keys".into(),
                tracks: [t(3)].into()
            }
        ],
        "in track order"
    );
    let source = Source::Versions {
        versions: [
            Version {
                name: "English".into(),
                tracks: [t(1), t(2)].into(),
            },
            Version {
                name: "German".into(),
                tracks: [t(3)].into(),
            },
        ]
        .into(),
    };
    let naming = Naming {
        pattern: "$project $track".into(),
        ..Naming::default()
    };
    let request = RenderRequest {
        source,
        naming,
        ..RenderRequest::default()
    };
    let files = plan(&request, song(&tracks, &Marks::default(), 16.0)).expect("planned");
    assert_eq!(paths(&files), ["Renders/Unbreakable English.wav", "Renders/Unbreakable German.wav"]);
    let of = |heard: &[TrackId], silent: &[TrackId]| Hears::Version {
        heard: heard.iter().copied().collect(),
        silent: silent.iter().copied().collect(),
    };
    assert_eq!(files[0].hears, of(&[t(1), t(2)], &[t(3)]));
    assert_eq!(files[1].hears, of(&[t(3)], &[t(1), t(2)]));
    let empty = RenderRequest {
        source: Source::Versions { versions: Vec::new() },
        ..RenderRequest::default()
    };
    assert_eq!(plan(&empty, song(&tracks, &Marks::default(), 16.0)), Err(RenderError::NoTracks));
}

#[test]
fn a_solo_is_one_file_of_those_tracks() {
    let request = RenderRequest {
        source: Source::Solo {
            tracks: [t(1), t(2)].into(),
        },
        ..RenderRequest::default()
    };
    let files = plan(&request, song(&tracks(), &Marks::default(), 16.0)).expect("planned");
    assert_eq!(files.len(), 1);
    assert_eq!(
        files[0].hears,
        Hears::Solo {
            tracks: [t(1), t(2)].into()
        }
    );
}

#[test]
fn each_region_is_a_file_named_for_it() {
    let request = RenderRequest {
        range: Range::EachRegion,
        naming: Naming {
            folder: "Renders".into(),
            pattern: "$regionnumber $region".into(),
        },
        tail_ms: 500,
        ..RenderRequest::default()
    };
    let files = plan(&request, song(&tracks(), &markers_only(), 0.0)).expect("planned");
    assert_eq!(paths(&files), ["Renders/1 Verse 1.wav", "Renders/2 Bridge.wav"]);
    assert_eq!((files[1].from, files[1].to), (8.0, 12.5), "the tail added");
}

#[test]
fn a_span_a_selection_a_marker_and_a_region() {
    let marks = Marks::from_parts([Marker::new(m(7), 5.0, "Hit")], [Region::new(m(8), 2.0, 4.0, "Fill")], []);
    let tracks = tracks();
    let mut at = song(&tracks, &marks, 10.0);
    let range_of = |range, at: Song| {
        let files = plan(
            &RenderRequest {
                range,
                ..RenderRequest::default()
            },
            at,
        )
        .expect("planned");
        (files[0].from, files[0].to)
    };
    assert_eq!(range_of(Range::Span { from: 1.0, to: 3.0 }, at), (1.0, 3.0));
    assert_eq!(range_of(Range::ToMarker { marker: m(7) }, at), (0.0, 5.0));
    assert_eq!(range_of(Range::ToMarker { marker: m(8) }, at), (0.0, 4.0), "a region's end");
    assert_eq!(range_of(Range::Region { region: m(8) }, at), (2.0, 4.0));
    at.selection = Some((6.0, 9.0));
    assert_eq!(range_of(Range::TimeSelection, at), (6.0, 9.0));
}

/// A folder given as a whole path is where the files go, on any system; any
/// other counts from the song's.
#[test]
fn a_whole_path_is_a_folder_of_its_own() {
    let (tracks, marks) = (tracks(), Marks::default());
    let made = |folder: &str| {
        let request = RenderRequest {
            naming: Naming {
                folder: folder.into(),
                pattern: "Mix".into(),
            },
            ..RenderRequest::default()
        };
        plan(&request, song(&tracks, &marks, 1.0)).expect("planned").remove(0).path
    };
    for (folder, whole, path) in [
        ("Renders", false, "Renders/Mix.wav"),
        ("", false, "Mix.wav"),
        ("/home/me/Desktop/", true, "/home/me/Desktop/Mix.wav"),
        ("/", true, "/Mix.wav"),
        ("D:\\Mixes", true, "D:\\Mixes/Mix.wav"),
        ("\\\\server\\mixes", true, "\\\\server\\mixes/Mix.wav"),
    ] {
        assert_eq!((is_whole(folder), made(folder).as_str()), (whole, path), "{folder}");
    }
}

#[test]
fn names_are_made_safe_and_kept_apart() {
    assert_eq!(safe_name(" AC/DC: Back "), "AC-DC- Back");
    assert_eq!(safe_name(""), "Mix");
    let request = RenderRequest {
        source: Source::Stems {
            tracks: [t(1), t(2)].into(),
        },
        naming: Naming {
            folder: "".into(),
            pattern: "$project $samplerate.$format $marker$unknown".into(),
        },
        ..RenderRequest::default()
    };
    let files = plan(&request, song(&tracks(), &Marks::default(), 1.0)).expect("planned");
    assert_eq!(
        paths(&files),
        ["Unbreakable 48000.wav $unknown.wav", "Unbreakable 48000.wav $unknown-2.wav"]
    );
    let indexed = RenderRequest {
        naming: Naming {
            folder: "Out".into(),
            pattern: "$index".into(),
        },
        ..request
    };
    assert_eq!(
        paths(&plan(&indexed, song(&tracks(), &Marks::default(), 1.0)).expect("planned")),
        ["Out/001.wav", "Out/002.wav"]
    );
}

#[test]
fn the_marker_word_is_the_last_marker_at_or_before_the_start() {
    let marks = Marks::from_parts([Marker::new(m(1), 0.0, "Intro"), Marker::new(m(2), 3.0, "Verse")], [], []);
    let request = RenderRequest {
        range: Range::Span { from: 4.0, to: 6.0 },
        naming: Naming {
            folder: "R".into(),
            pattern: "$marker".into(),
        },
        ..RenderRequest::default()
    };
    assert_eq!(
        paths(&plan(&request, song(&tracks(), &marks, 8.0)).expect("planned")),
        ["R/Verse.wav"]
    );
}

// ── refusals ──────────────────────────────────────────────────────────

#[test]
fn what_cant_be_rendered_is_refused() {
    let tracks = tracks();
    let marks = Marks::default();
    let at = song(&tracks, &marks, 10.0);
    let refused = |request: RenderRequest| plan(&request, at).map(|_| ());
    let with = |format: Format| RenderRequest {
        format,
        ..RenderRequest::default()
    };
    assert_eq!(
        refused(with(Format {
            sample_rate: 22_050,
            ..Format::default()
        })),
        Err(RenderError::SampleRate { rate: 22_050 })
    );
    let flac = Format {
        file_type: FileType::Flac,
        ..Format::default()
    };
    assert_eq!(refused(with(flac)), Err(RenderError::FormatSample { format: flac }));
    assert!(
        refused(with(Format {
            sample: Sample::Int24,
            ..flac
        }))
        .is_ok()
    );
    assert_eq!(
        refused(RenderRequest {
            tail_ms: 61_000,
            ..RenderRequest::default()
        }),
        Err(RenderError::TailTooLong { ms: 61_000 })
    );
    let loud = Normalize::Loudness { lufs: 3.0, ceiling: None };
    assert_eq!(
        refused(RenderRequest {
            normalize: loud,
            ..RenderRequest::default()
        }),
        Err(RenderError::Target { normalize: loud })
    );
    let named = |folder: &str, pattern: &str| RenderRequest {
        naming: Naming {
            folder: folder.into(),
            pattern: pattern.into(),
        },
        ..RenderRequest::default()
    };
    assert_eq!(refused(named("Renders", " ")), Err(RenderError::EmptyName));
    for above in ["../elsewhere", "Renders/../..", "Renders\\..\\.."] {
        assert_eq!(refused(named(above, "x")), Err(RenderError::FolderOutside), "{above}");
    }
    let range = |range| RenderRequest {
        range,
        ..RenderRequest::default()
    };
    assert_eq!(refused(range(Range::TimeSelection)), Err(RenderError::NoTimeSelection));
    assert_eq!(
        refused(range(Range::ToMarker { marker: m(9) })),
        Err(RenderError::NoSuchMark { mark: m(9) })
    );
    assert_eq!(
        refused(range(Range::Region { region: m(9) })),
        Err(RenderError::NoSuchMark { mark: m(9) })
    );
    assert_eq!(refused(range(Range::EachRegion)), Err(RenderError::NoRegions));
    assert_eq!(
        refused(range(Range::Span { from: 3.0, to: 3.0 })),
        Err(RenderError::EmptyRange { from: 3.0, to: 3.0 })
    );
    let source = |source| RenderRequest {
        source,
        ..RenderRequest::default()
    };
    assert_eq!(
        refused(source(Source::Stems { tracks: BTreeSet::new() })),
        Err(RenderError::NoTracks)
    );
    assert_eq!(
        refused(source(Source::Solo { tracks: [t(9)].into() })),
        Err(RenderError::NoSuchTrack { track: t(9) })
    );
    // A song with nothing in it has no whole song to render.
    let empty = Marks::default();
    assert_eq!(
        plan(&RenderRequest::default(), song(&tracks, &empty, 0.0)).map(|_| ()),
        Err(RenderError::EmptyRange { from: 0.0, to: 0.0 })
    );
}

// ── loudness ──────────────────────────────────────────────────────────

fn measured(lufs: f64, true_peak: f64, peak: f64) -> Loudness {
    Loudness {
        integrated_lufs: lufs,
        short_term_max_lufs: lufs + 3.0,
        range_lu: 6.0,
        true_peak_dbtp: true_peak,
        peak_dbfs: peak,
    }
}

#[test]
fn normalising_brings_a_file_to_its_target_under_its_ceiling() {
    let file = measured(-20.0, -6.0, -6.5);
    assert_eq!(normalize_db(Normalize::Off, &file), 0.0);
    assert_eq!(normalize_db(Normalize::Peak { dbfs: -1.0 }, &file), 5.5);
    assert_eq!(
        normalize_db(
            Normalize::Loudness {
                lufs: -14.0,
                ceiling: None
            },
            &file
        ),
        6.0
    );
    assert_eq!(
        normalize_db(
            Normalize::Loudness {
                lufs: -14.0,
                ceiling: Some(-1.0)
            },
            &file
        ),
        5.0,
        "held by the ceiling"
    );
    let silent = measured(SILENCE, SILENCE, SILENCE);
    assert_eq!(
        normalize_db(
            Normalize::Loudness {
                lufs: -14.0,
                ceiling: None
            },
            &silent
        ),
        0.0
    );
    assert_eq!(normalize_db(Normalize::Peak { dbfs: -1.0 }, &silent), 0.0);
}

// ── progress and result ───────────────────────────────────────────────

fn planned(n: usize) -> Vec<PlannedFile> {
    (0..n)
        .map(|i| PlannedFile {
            path: std::format!("Renders/{i}.wav"),
            from: 0.0,
            to: 1.0,
            hears: Hears::Master,
        })
        .collect()
}

fn rendered(i: usize) -> RenderedFile {
    RenderedFile {
        losses: alloc::vec![],
        path: std::format!("Renders/{i}.wav"),
        frames: 48_000,
        loudness: measured(-14.0, -1.0, -1.2),
        gain_db: 0.0,
    }
}

#[test]
fn a_render_goes_from_idle_through_its_files_to_finished() {
    let state = RenderState::Idle
        .after(&RenderEvent::Started { files: planned(2) })
        .expect("starts");
    let state = state.after(&RenderEvent::Progress { progress: 0.5 }).expect("moves");
    assert_eq!(state.fraction(), 0.25);
    let state = state.after(&RenderEvent::FileDone { file: rendered(0) }).expect("one done");
    assert_eq!(state.fraction(), 0.5);
    let state = state.after(&RenderEvent::FileDone { file: rendered(1) }).expect("both done");
    assert_eq!(
        state,
        RenderState::Finished {
            files: [rendered(0), rendered(1)].to_vec()
        }
    );
    assert_eq!(state.fraction(), 1.0);
    // Another can start after.
    assert!(state.after(&RenderEvent::Started { files: planned(1) }).is_ok());
}

#[test]
fn a_render_stops_with_what_it_finished() {
    let state = RenderState::Idle
        .after(&RenderEvent::Started { files: planned(2) })
        .expect("starts");
    let state = state.after(&RenderEvent::FileDone { file: rendered(0) }).expect("one done");
    let stopped = state
        .after(&RenderEvent::Failed {
            failure: Failure::Cancelled,
        })
        .expect("stops");
    assert_eq!(
        stopped,
        RenderState::Stopped {
            failure: Failure::Cancelled,
            done: [rendered(0)].to_vec()
        }
    );
}

#[test]
fn events_out_of_order_are_refused() {
    let running = RenderState::Idle
        .after(&RenderEvent::Started { files: planned(2) })
        .expect("starts");
    assert_eq!(running.after(&RenderEvent::Started { files: planned(1) }), Err(RenderError::Busy));
    assert_eq!(
        running.after(&RenderEvent::FileDone { file: rendered(1) }),
        Err(RenderError::OutOfTurn {
            path: "Renders/1.wav".into()
        })
    );
    assert_eq!(
        RenderState::Idle.after(&RenderEvent::Progress { progress: 0.1 }),
        Err(RenderError::NotRendering)
    );
    assert_eq!(
        RenderState::Idle.after(&RenderEvent::Started { files: Vec::new() }),
        Err(RenderError::NothingToRender)
    );
    let clamped = running.after(&RenderEvent::Progress { progress: 7.0 }).expect("moves");
    assert_eq!(clamped.fraction(), 0.5);
}

#[test]
fn json_reads_as_written() {
    let request: RenderRequest = serde_json::from_str(
        r#"{"source":{"source":"stems","tracks":[1,2]},"range":{"range":"each_region"},"normalize":{"normalize":"loudness","lufs":-14.0}}"#,
    )
    .expect("reads");
    assert_eq!(
        request.source,
        Source::Stems {
            tracks: [t(1), t(2)].into()
        }
    );
    assert_eq!(request.format, Format::default());
    assert_eq!(request.naming, Naming::default());
    let empty: RenderRequest = serde_json::from_str("{}").expect("reads");
    assert_eq!(empty, RenderRequest::default());
    assert!(serde_json::to_string(&request_schema()).expect("writes").contains("each_region"));
}

#[test]
fn a_tail_that_ends_at_silence_ends_under_a_level_a_file_can_have() {
    let ask = |db| RenderRequest {
        tail_ms: 5_000,
        tail_until_db: Some(db),
        ..RenderRequest::default()
    };
    assert_eq!(check(&ask(-60.0)), Ok(()));
    assert_eq!(check(&ask(3.0)), Err(RenderError::TailLevel { db: 3.0 }));
    assert_eq!(check(&ask(-200.0)), Err(RenderError::TailLevel { db: -200.0 }));
}

/// One file, on a disk that has one name for both: the second track's stem
/// took the first's place.
#[test]
fn stems_named_alike_but_for_capitals_are_two_files() {
    let tracks = Tracks::from_tracks([Track::new(t(1), "Kick"), Track::new(t(2), "kick")]);
    let request = RenderRequest {
        source: Source::Stems {
            tracks: [t(1), t(2)].into(),
        },
        naming: Naming {
            folder: "Out".into(),
            pattern: "$track".into(),
        },
        ..RenderRequest::default()
    };
    let files = plan(&request, song(&tracks, &Marks::default(), 1.0)).expect("planned");
    assert_eq!(paths(&files), ["Out/Kick.wav", "Out/kick-2.wav"]);
}
