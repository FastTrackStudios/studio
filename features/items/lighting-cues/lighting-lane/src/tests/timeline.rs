//! Ignition's timeline seen without the engine: the shared timeline
//! (`timeline-lanes`) with Ignition's two lanes, the song's reference audio
//! (`reference-lane`) and its lighting (this crate), mounted in a headless
//! window, clicked to seek, and drawn to a picture to look at.
//!
//! The song is the recital's when `IGNITION_RECITAL` names its library (a
//! folder with `Songs/`; `IGNITION_SONG` picks the song, `Fire` by
//! default): its session's sections, tempo and reference clips, and its
//! show's lighting items, from the `Ignition/<name>.ignition` sidecar its
//! `light-show` line names or, with none, from the session itself (an
//! embedded show; `IGNITION_RECITAL_EMBEDDED`'s library is that form). Nothing in the
//! folder is changed. Without one, a small song made here.
//!
//! The reference audio's files aren't in the recital's copy, so its
//! waveform is a stand-in made here (louder in each section's second half);
//! the boxes, names and places are the session's.
//!
//! The picture is written to `target/ignition-timeline/<song>.png`. To
//! iterate: `cargo test -p lighting-lane --test timeline -- --nocapture`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use media::{Decoded, MediaPeaks};
use project::ProjectState;
use song_base::{Reference, Section, SongBase};
use theme::look::Look;

const SIZE: (u32, u32) = (1600, 560);

/// A song as the timeline reads it: its base, and its show's document.
struct Song {
    name: String,
    base: SongBase,
    show: ProjectState,
}

/// The base of a project: its sections, tempo map and reference clips (as
/// `song-base-project` reads it; that's an implementation, so not here).
fn base_of(project: &ProjectState) -> SongBase {
    let sections = song_base::sections(&project.marks)
        .into_iter()
        .map(|region| Section {
            name: region.name.clone(),
            colour: region.color,
            start: region.start,
            end: region.end,
        })
        .collect();
    let tracks = song_base::reference_tracks(&project.tracks);
    let mut reference: Vec<Reference> = project
        .items
        .all()
        .iter()
        .filter(|item| tracks.contains(&item.track) && item.kind == audio_item::KIND && !item.muted)
        .filter_map(|item| {
            audio_item::AudioItem::from_data(&item.data).map(|audio| Reference {
                source: audio.source.0,
                at: item.position,
                length: item.length,
                offset: item.offset,
            })
        })
        .collect();
    reference.sort_by(|a, b| a.at.total_cmp(&b.at));
    SongBase {
        start: 0.0,
        end: project.end(),
        sections,
        tempo: project.tempo.clone(),
        reference,
    }
}

/// A song's session joined with the show it plays (its `light-show`
/// line's `Ignition/<name>.ignition`), as opening it does; a song with no
/// such line keeps its show in its own text (embedded).
fn read(file: &Path) -> ProjectState {
    let text = session_text::light_show::read_whole(file).unwrap_or_else(|error| panic!("{}: {error:?}", file.display()));
    session_text::from_text(&text).unwrap_or_else(|error| panic!("{}: {error:?}", file.display()))
}

/// The recital's song, when its library is named.
fn recital() -> Option<Song> {
    let library = PathBuf::from(std::env::var_os("IGNITION_RECITAL")?);
    let name = std::env::var("IGNITION_SONG").unwrap_or_else(|_| "Fire".to_owned());
    let song = read(&library.join("Songs").join(&name).join(format!("{name}.session")));
    Some(Song {
        name,
        base: base_of(&song),
        show: song,
    })
}

/// A small song made here: two sections, a tempo change, a reference clip
/// and a lane of looks.
fn made_here() -> Song {
    use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};
    let tempo = tempo_map::TempoMap::from_points(120.0, tempo_map::TimeSignature::new(4, 4), [tempo_map::TempoPoint::new(16.0, 90.0)]);
    let section = |name: &str, colour: u32, start: f64, end: f64| Section {
        name: name.into(),
        colour: Some(colour),
        start,
        end,
    };
    let base = SongBase {
        start: 0.0,
        end: 40.0,
        sections: vec![section("Verse", 0x3b82f6, 0.0, 16.0), section("Chorus", 0xef4444, 16.0, 40.0)],
        tempo: tempo.clone(),
        reference: vec![Reference {
            source: "Media/Song.wav".into(),
            at: 0.0,
            length: 40.0,
            offset: 0.0,
        }],
    };
    let look = |id: u64, at: f64, name: &str| {
        let mut lights = LightingItem {
            lanes: vec![Lane::new(LaneId(1), "Wash")],
            ..LightingItem::default()
        };
        let clip = Clip::new(ClipId(1), LaneId(1), 0.0, 16.0, ClipContent::Look { look: name.into() });
        lights.clips.insert(clip.id, clip);
        lights.item(item::ItemId(id), track::TrackId(1), at, 16.0)
    };
    let mut show = ProjectState::from_parts(
        [track::Track::new(track::TrackId(1), "Looks")],
        [look(1, 0.0, "Verse wash"), look(2, 16.0, "Chorus hit")],
    );
    show.tempo = tempo;
    Song {
        name: "made here".into(),
        base,
        show,
    }
}

/// A stand-in for a reference file's peaks: quiet in each section's first
/// half, loud in its second, a minute past the song's end.
fn stand_in(base: &SongBase) -> Arc<MediaPeaks> {
    let rate = 2_000u32;
    let seconds = base.end.max(1.0) + 60.0;
    let loud = |at: f64| {
        base.sections
            .iter()
            .find(|s| s.start <= at && at < s.end)
            .map_or(0.3, |s| if at > (s.start + s.end) / 2.0 { 0.9 } else { 0.4 })
    };
    let samples = (0..(seconds * f64::from(rate)) as usize)
        .map(|n| {
            let at = n as f64 / f64::from(rate);
            (loud(at) * (0.6 + 0.4 * (at * 3.1).sin().abs()) * (2.0 * std::f64::consts::PI * 110.0 * at).sin()) as f32
        })
        .collect();
    Arc::new(MediaPeaks::of(&Decoded::new(rate, rate, vec![samples])))
}

#[derive(Props, Clone)]
struct ShownProps {
    lanes: Rc<arrangement_canvas::Lanes>,
    end: f64,
    seeks: Rc<RefCell<Vec<f64>>>,
}

impl PartialEq for ShownProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.lanes, &other.lanes) && self.end == other.end && Rc::ptr_eq(&self.seeks, &other.seeks)
    }
}

#[allow(non_snake_case)]
fn Shown(props: ShownProps) -> Element {
    let lanes = use_signal(|| props.lanes.clone());
    let seeks = props.seeks.clone();
    let (w, h) = SIZE;
    rsx! {
        style { "html, body {{ margin: 0; padding: 0; width: 100%; height: 100%; background: #101014; }}" }
        div { style: "position:absolute; left:0; top:0; width:{w}px; height:{h}px;",
            timeline_lanes::Timeline { lanes, end: props.end, onseek: move |at: f64| seeks.borrow_mut().push(at) }
        }
    }
}

#[test]
fn ignitions_timeline_draws_the_reference_and_the_lighting_and_seeks() {
    let song = recital().unwrap_or_else(made_here);
    let look = Look::fts();
    let peaks = stand_in(&song.base);
    let mut lanes = vec![reference_lane::lane(&song.base, &|_| Some(peaks.clone()))];
    let show = crate::Show {
        items: song.show.items.all(),
        tracks: song.show.tracks.all(),
        show: &song.show.show,
        tempo: &song.base.tempo,
    };
    lanes.extend(crate::lanes(show));
    let lighting = lanes.len() - 1;
    let items: usize = lanes.iter().map(|lane| lane.items.len()).sum();
    println!(
        "{}: {} sections, {} tempo points, {} reference clips, {lighting} lighting lanes, {items} items",
        song.name,
        song.base.sections.len(),
        song.base.tempo.points().len(),
        song.base.reference.len()
    );
    assert!(lighting > 0, "the show has lighting lanes");
    let painted = Rc::new(timeline_lanes::lanes(
        &look,
        &timeline_lanes::Song::of(&song.base),
        &lanes,
        timeline_lanes::Layout::default(),
    ));
    let top = painted.top;
    let seeks = Rc::new(RefCell::new(Vec::new()));
    // Pages fitted on the frame that wants them, never on threads: a host
    // that draws frame for frame (`arrangement_canvas::FitInPlace`).
    let vdom = VirtualDom::new_with_props(
        Shown,
        ShownProps {
            lanes: painted,
            end: song.base.end,
            seeks: seeks.clone(),
        },
    );
    let mut window = headless_window::Headless::new(vdom, SIZE, 0.0);
    // One frame drawn: the canvas learns its size, and the view fits the song.
    // (It's told its size from its paint, and the view fitted on the render
    // after: a few frames.)
    for frame in 0..4 {
        let now = f64::from(frame) * 10.0;
        window.frame_cost(now);
        window.settle(now + 5.0);
    }
    let timeline = window.find("[data-timeline]").expect("the timeline");
    let zoom: f64 = window
        .tree()
        .elements
        .iter()
        .find_map(|e| {
            e.attrs
                .iter()
                .find(|(k, _)| k == "data-zoom")
                .map(|(_, v)| v.parse().unwrap_or(0.0))
        })
        .expect("its zoom");
    let fitted = timeline_lanes::gesture::fit(song.base.end, f64::from(SIZE.0) - timeline_lanes::Layout::default().panel);
    assert!((zoom - fitted).abs() < 1e-6, "fitted to the song: {zoom} not {fitted}");
    // A click on the lanes, halfway across: a seek to the second there.
    let panel = timeline_lanes::Layout::default().panel as f32;
    let x = panel + (timeline.2 - panel) / 2.0;
    let at = (x, top as f32 + 20.0);
    window.down(at, 50.0);
    window.up(at, 60.0);
    window.settle(70.0);
    let half = f64::from((timeline.2 - panel) / 2.0) / zoom;
    let asked = seeks.borrow().clone();
    assert!(
        asked.len() == 1 && (asked[0] - half).abs() < 0.5,
        "a click seeks to the second under it ({half:.1} s): {asked:?}"
    );
    let picture = window.pixels();
    let lit = picture.rgba.chunks(4).filter(|px| px[0] > 60 || px[1] > 60 || px[2] > 60).count();
    assert!(lit > picture.rgba.len() / 4 / 20, "the canvas drew something: {lit} lit pixels");
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../target/ignition-timeline");
    std::fs::create_dir_all(&out).expect("the folder");
    let file = out.join(format!("{}.png", song.name));
    headless_window::write_png(&file, &picture).expect("the picture written");
    println!("picture: {}", file.canonicalize().unwrap_or(file).display());
}
