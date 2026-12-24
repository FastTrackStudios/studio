//! The made-up library's light show: every section of a song lit, on
//! groups every example venue has, so Ignition opens on a whole show.

use lighting_item::{Clip, ClipContent, ClipId, KIND, Lane, LaneId, LightingItem, Palettes, PresetKind};
use palette::Target;
use project::ProjectState;

/// The show's name (`Ignition/<name>.ignition`).
pub const NAME: &str = "Sunday";

/// The colours a section takes in turn: the back's, then the movers'.
const COLOURS: [(&str, &str); 4] = [
    ("Deep Blue", "Amber"),
    ("Magenta", "Cyan"),
    ("Amber", "Deep Blue"),
    ("Red", "White"),
];

/// `song`'s show, as session text.
pub fn show(song: &ProjectState) -> Result<String, String> {
    let beat = |seconds: f64| song.tempo.beats_at(time::Seconds(seconds)).0;
    let cues = launcher_home::cues(song);
    let end = song.marks.regions().iter().map(|region| region.end).fold(0.0, f64::max);
    let lane = |id, name: &str, group: &str| Lane {
        target: Some(Target::Group(group.to_owned())),
        ..Lane::new(LaneId(id), name)
    };
    let mut lights = LightingItem {
        lanes: vec![
            lane(1, "Back", "Towers"),
            lane(2, "Movers", "Movers"),
            lane(3, "Key", "Front Light"),
        ],
        ..LightingItem::default()
    };
    let mut add = |lane: u32, start: f64, length: f64, content: ClipContent| {
        let id = ClipId(u32::try_from(lights.clips.len()).unwrap_or(u32::MAX) + 1);
        let clip = Clip::new(id, LaneId(lane), start, length, content);
        lights.clips.insert(id, Clip { fade_in: 1.0, ..clip });
    };
    let set = |name: &str, colour: Option<&str>, level: f64| ClipContent::Preset {
        kind: PresetKind::Set,
        name: name.to_owned(),
        palettes: Palettes {
            colour: colour.map(str::to_owned),
            level: Some(level),
            ..Palettes::default()
        },
    };
    for (n, cue) in cues.iter().enumerate() {
        let start = beat(cue.at);
        let length = cues.get(n + 1).map_or_else(|| beat(end), |next| beat(next.at)) - start;
        if length <= 0.0 {
            continue;
        }
        let (back, movers) = COLOURS[n % COLOURS.len()];
        let loud = cue.name.to_uppercase().starts_with('C');
        add(1, start, length, set(&cue.name, Some(back), if loud { 1.0 } else { 0.5 }));
        add(2, start, length, set(&cue.name, Some(movers), if loud { 0.9 } else { 0.35 }));
        add(3, start, length, set(&cue.name, None, 0.6));
        add(
            1,
            start,
            length,
            ClipContent::effect(if loud { "chase" } else { "breathe" }, Some(2.0)),
        );
    }
    let (track, item) = (track::TrackId(9_000), item::ItemId(9_000));
    ProjectState {
        tempo: song.tempo.clone(),
        ..ProjectState::default()
    }
    .apply_all(&[
        track::TrackAction::AddTrack {
            track: track::Track::new(track, "Lights"),
        }
        .into(),
        item::ItemAction::AddItem {
            item: item::Item {
                data: lights.to_data(),
                ..item::Item::new(item, track, KIND, 0.0, end)
            },
        }
        .into(),
    ])
    .map(|show| session_text::to_text(&show))
    .map_err(|why| format!("{NAME}: {why:?}"))
}
