//! Made-up people (`STUDIO_FAKE_PEOPLE=3`), to see the arrangement with
//! others in it: each wanders their pointer over what you're looking at,
//! changes tool, plays (their edit cursor moving a second a second), picks
//! items, selects time, draws a marquee, drags an item's ghost; and now and
//! then one of them moves a clip or turns a track's volume (a real edit,
//! made as you).

use project::ProjectState;
use timeline::{Gesture, Range, RazorArea, Reshape, Spot, Tool};
use timeline_view_model::Edit;
use timeline_view_model::people::{Someone, initials};

/// Who they are: a name and a colour round the wheel each.
const NAMES: [(&str, u16); 6] = [
    ("Sam Lee", 222),
    ("Ana Ruiz", 84),
    ("Kai Ito", 320),
    ("Mo Diaz", 30),
    ("Lu Chen", 160),
    ("Ida Berg", 270),
];

/// How often they move, seconds (about thirty times a second).
const STEP: f64 = 1.0 / 30.0;

/// The made-up people and what they last did.
pub struct Fakes {
    count: usize,
    started: Option<f64>,
    /// When they last moved, and how they were then.
    last: f64,
    pub people: Vec<Someone>,
    /// When the next clip moves and the next volume turns, seconds in.
    next_clip: f64,
    next_knob: f64,
    turns: u64,
}

impl Fakes {
    /// `count` of them (at most six); none from `STUDIO_FAKE_PEOPLE` unset.
    #[must_use]
    pub fn from_env() -> Option<Fakes> {
        let count: usize = std::env::var("STUDIO_FAKE_PEOPLE").ok()?.parse().ok()?;
        (count > 0).then(|| Fakes {
            count: count.min(NAMES.len()),
            started: None,
            last: f64::NEG_INFINITY,
            people: Vec::new(),
            next_clip: 12.0,
            next_knob: 5.0,
            turns: 0,
        })
    }

    /// Them at `now` (seconds) over `project` as `view` shows it, when it's
    /// time they moved; and an edit one of them makes now and then. None:
    /// not yet time.
    pub fn step(&mut self, now: f64, project: &ProjectState, view: &timeline::View) -> Option<(Vec<Someone>, Option<Edit>)> {
        if now - self.last < STEP {
            return None;
        }
        self.last = now;
        let t = now - *self.started.get_or_insert(now);
        let tracks: Vec<track::TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
        if tracks.is_empty() {
            return Some((Vec::new(), None));
        }
        // What you see, about: the view's left and two thousand pixels on.
        let zoom = view.zoom.max(1e-6);
        let (left, seen) = (view.scroll, 2000.0 / zoom);
        let wave = |rate: f64, phase: f64| 0.5 + 0.5 * (t * rate + phase).sin();
        self.people = (0..self.count)
            .map(|i| {
                let (name, hue) = NAMES[i];
                let phase = i as f64 * 1.7;
                let track = tracks[((wave(0.07, phase) * tracks.len() as f64) as usize).min(tracks.len() - 1)];
                let seconds = left + seen * wave(0.21 + 0.03 * i as f64, phase * 2.0);
                let tools = [Tool::Pointer, Tool::Razor, Tool::Move];
                let tool = tools[((t / 9.0) as usize + i) % tools.len()];
                let mut someone = Someone {
                    key: format!("fake-{i}"),
                    name: name.to_owned(),
                    initials: initials(name),
                    role: "member".into(),
                    seat: "desktop".into(),
                    hue,
                    ..Someone::default()
                };
                someone.pointer = Some((
                    Spot {
                        seconds,
                        track: Some(track),
                        down: wave(0.9, phase),
                    },
                    tool,
                ));
                // Their playhead: 12 s playing in every 20, from where each starts.
                let cycle = (t + 3.0 * i as f64) % 20.0;
                someone.presence.edit_cursor = left + seen * (0.15 + 0.2 * i as f64).min(0.9) + cycle.min(12.0);
                // An item near their pointer, picked every few seconds.
                let picked = project
                    .items
                    .on(track)
                    .find(|item| item.position <= seconds + 2.0 && item.position + item.length >= seconds - 2.0)
                    .map(|item| item.id);
                if ((t / 6.0) as usize + i).is_multiple_of(2) {
                    someone.presence.items = picked.into_iter().collect();
                }
                match i % 3 {
                    0 => {
                        someone.presence.time_selection = Some(Range {
                            start: seconds - 1.5,
                            end: seconds + 1.5,
                        })
                    }
                    1 => {
                        someone.presence.razor = vec![RazorArea {
                            track,
                            range: Range {
                                start: seconds - 1.0,
                                end: seconds + 1.0,
                            },
                        }]
                    }
                    _ => someone.presence.tracks = vec![track],
                }
                // In the middle of something: a marquee, then an item's ghost.
                let ten = (t + 4.0 * i as f64) % 10.0;
                if ten < 1.5 {
                    let from = Spot {
                        seconds: seconds - seen * 0.08,
                        track: Some(track),
                        down: 0.0,
                    };
                    someone.gesture = Some(Gesture::Marquee {
                        from,
                        to: Spot {
                            seconds,
                            track: Some(track),
                            down: 1.0,
                        },
                    });
                } else if (5.0..6.5).contains(&ten)
                    && let Some(item) = picked.and_then(|id| project.items.get(id))
                {
                    let by = (ten - 5.0) * 0.6;
                    someone.gesture = Some(Gesture::Item {
                        item: item.id,
                        how: Reshape::Move,
                        track,
                        start: item.position + by,
                        end: item.position + item.length + by,
                        fade_in: item.fade_in.seconds,
                        fade_out: item.fade_out.seconds,
                    });
                }
                someone
            })
            .collect();
        // Now and then a real edit: a clip moved half a second, a volume turned.
        let mut edit = None;
        if t >= self.next_clip {
            self.next_clip = t + 12.0;
            self.turns += 1;
            let by = if self.turns.is_multiple_of(2) { 0.5 } else { -0.5 };
            edit = project
                .items
                .all()
                .iter()
                .filter(|item| item.position + item.length > left && item.position < left + seen)
                .nth((self.turns as usize * 7) % 13)
                .map(|item| {
                    Edit::Project(project::ProjectAction::Item(item::ItemAction::MoveItem {
                        id: item.id,
                        track: item.track,
                        position: (item.position + by).max(0.0),
                    }))
                });
        } else if t >= self.next_knob {
            self.next_knob = t + 5.0;
            self.turns += 1;
            let track = tracks[(self.turns as usize * 5) % tracks.len()];
            let strip = mixer::StripId::Track(track);
            let gain = project.mixer.strip(track).gain;
            let (from, to) = (0.0, if self.turns.is_multiple_of(2) { -12.0 } else { 12.0 });
            edit = Some(timeline_view_model::gesture::knob_release(
                timeline_view_model::gesture::Knob::Volume,
                strip,
                gain,
                from,
                to,
                false,
            ));
        }
        Some((self.people.clone(), edit))
    }
}
