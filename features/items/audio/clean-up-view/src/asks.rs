//! What the window asks for: each page's settings, as the request it is.

use item::Item;
use item_editing::{Against, ArrangeRequest, Measure, Method, On, Spot, Treat};
use project::ProjectState;
use tempo_map::TempoMap;
use track::TrackId;

/// The window's pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Silence,
    Breaths,
    Tighten,
    Tempo,
    Level,
}

impl Page {
    pub const ALL: [Page; 5] = [Page::Silence, Page::Breaths, Page::Tighten, Page::Tempo, Page::Level];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Page::Silence => "Silence",
            Page::Breaths => "Breaths",
            Page::Tighten => "Tighten",
            Page::Tempo => "Tempo",
            Page::Level => "Level",
        }
    }

    /// What its button does.
    #[must_use]
    pub fn verb(self) -> &'static str {
        match self {
            Page::Silence => "Strip Silence",
            Page::Breaths => "Clean Up",
            Page::Tighten => "Tighten",
            Page::Tempo => "Conform",
            Page::Level => "Set Level",
        }
    }
}

/// Every setting of every page.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// None: judged from the recording.
    pub threshold_db: Option<f64>,
    pub least_ms: f64,
    pub before_ms: f64,
    pub after_ms: f64,
    /// Turned down by this; 0 left alone, [`CUT`] taken out.
    pub breaths_db: f64,
    pub clicks_db: f64,
    pub noise_db: f64,
    /// Per cent.
    pub sensitivity: f64,
    /// The tracks followed: one lead, or what's struck; none: the grid.
    pub follow: Vec<TrackId>,
    pub lead: bool,
    pub grid: u32,
    pub method: Method,
    pub strength: f64,
    /// None: what suits what's followed.
    pub window_ms: Option<f64>,
    /// How fast it was played, roughly; none: as the song.
    pub near: Option<f64>,
    /// How far onto the song's beats, per cent.
    pub conform: f64,
    pub level_db: f64,
    pub by: Measure,
    pub together: bool,
}

/// As far down as a found sound goes: past it, it's taken out.
pub const CUT: f64 = -40.0;

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            threshold_db: None,
            least_ms: 250.0,
            before_ms: 30.0,
            after_ms: 80.0,
            breaths_db: -12.0,
            clicks_db: CUT,
            noise_db: CUT,
            sensitivity: 50.0,
            follow: Vec::new(),
            lead: false,
            grid: 4,
            method: Method::Slice,
            strength: 100.0,
            window_ms: None,
            near: None,
            conform: 100.0,
            level_db: -18.0,
            by: Measure::Average,
            together: false,
        }
    }
}

fn treat(db: f64) -> Treat {
    if db >= -0.05 {
        Treat::Keep
    } else if db <= CUT {
        Treat::Cut
    } else {
        Treat::Lower(-db)
    }
}

impl Settings {
    /// Tightened to the grid: no track followed.
    pub(crate) fn follow_grid(&mut self) {
        self.follow.clear();
        self.lead = false;
    }

    fn against(&self) -> Against {
        match self.follow.as_slice() {
            [] => Against::Grid(self.grid),
            [lead, ..] if self.lead => Against::Lead(*lead),
            tracks => Against::Hits(tracks.to_vec()),
        }
    }

    /// The furthest a note is moved when nobody says, in milliseconds.
    pub(crate) fn window_home(&self) -> f64 {
        self.against().window() * 1_000.0
    }

    /// `page`'s request on `on`, the places in `leave` left alone.
    #[must_use]
    pub fn request(&self, page: Page, on: On, leave: &[f64]) -> ArrangeRequest {
        match page {
            Page::Silence => ArrangeRequest::StripSilence {
                on,
                threshold_db: self.threshold_db,
                least_silence: self.least_ms / 1_000.0,
                before: self.before_ms / 1_000.0,
                after: self.after_ms / 1_000.0,
                fade: 0.010,
            },
            Page::Breaths => ArrangeRequest::CleanUp {
                on,
                breaths: treat(self.breaths_db),
                clicks: treat(self.clicks_db),
                noise: treat(self.noise_db),
                sensitivity: self.sensitivity / 100.0,
                leave: leave.to_vec(),
            },
            Page::Tighten => ArrangeRequest::Tighten {
                on,
                to: self.against(),
                method: self.method,
                strength: self.strength / 100.0,
                window: self.window_ms.map(|ms| ms / 1_000.0),
                sensitivity: self.sensitivity / 100.0,
                leave: leave.to_vec(),
            },
            Page::Tempo => ArrangeRequest::ConformToTempo {
                on,
                near: self.near,
                strength: self.conform / 100.0,
            },
            Page::Level => ArrangeRequest::NormalizeItems {
                on,
                db: self.level_db,
                by: self.by,
                together: self.together,
            },
        }
    }
}

/// What a request's answer is worked out from: another answer once any of
/// it has changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Heard {
    /// The items reached.
    items: Vec<Item>,
    /// What plays on the tracks followed.
    followed: Vec<Item>,
    /// The tempo, when it's the grid that's followed.
    tempo: Option<TempoMap>,
}

/// What `request` hears of `project`: nothing when it reaches nothing there.
#[must_use]
pub fn heard(project: &ProjectState, request: &ArrangeRequest) -> Heard {
    let (on, to) = match request {
        ArrangeRequest::Tighten { on, to, .. } => (on, Some(to)),
        ArrangeRequest::ConformToTempo { on, .. } => {
            return Heard {
                items: item_editing::reached(project, on).unwrap_or_default(),
                tempo: Some(project.tempo.clone()),
                ..Heard::default()
            };
        }
        ArrangeRequest::StripSilence { on, .. } | ArrangeRequest::CleanUp { on, .. } | ArrangeRequest::NormalizeItems { on, .. } => {
            (on, None)
        }
        // The window asks for no other.
        _ => return Heard::default(),
    };
    let follow: &[TrackId] = match to {
        Some(Against::Hits(tracks)) => tracks,
        Some(Against::Lead(track)) => std::slice::from_ref(track),
        Some(Against::Grid(_)) | None => &[],
    };
    Heard {
        items: item_editing::reached(project, on).unwrap_or_default(),
        followed: follow.iter().flat_map(|track| project.items.on(*track)).cloned().collect(),
        tempo: matches!(to, Some(Against::Grid(_))).then(|| project.tempo.clone()),
    }
}

/// A place left alone, as the request names it: a found sound by its
/// middle, a note by where it was played.
#[must_use]
pub fn place(spot: &Spot) -> f64 {
    if spot.to.is_some() {
        spot.start
    } else {
        (spot.start + spot.end) / 2.0
    }
}

/// Whether `spot` is among those left.
#[must_use]
pub fn left(leave: &[f64], spot: &Spot) -> bool {
    leave.iter().any(|at| (at - place(spot)).abs() < 0.001)
}

/// `at` as a person reads it: bar and beat.
#[must_use]
pub fn bar_and_beat(project: &ProjectState, at: f64) -> String {
    let bar = project.tempo.bar_at(time::Seconds(at));
    format!("{}.{}", bar.bar, bar.beat)
}

/// What a spot comes to, in a word: how long and loud, or how far moved.
#[must_use]
pub fn comes_to(spot: &Spot) -> String {
    match (spot.to, spot.db) {
        (Some(to), _) => format!("{:+.0} ms", (to - spot.start) * 1_000.0),
        (None, Some(db)) => format!("{db:.0} dB"),
        (None, None) => format!("{:.2} s", spot.end - spot.start),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(start: f64, end: f64, to: Option<f64>) -> Spot {
        Spot {
            track: TrackId(1),
            what: "breath".into(),
            start,
            end,
            to,
            sure: 1.0,
            db: None,
        }
    }

    #[test]
    fn a_breath_is_left_turned_down_or_taken_out_by_one_number() {
        assert_eq!(
            (treat(0.0), treat(-12.0), treat(CUT)),
            (Treat::Keep, Treat::Lower(12.0), Treat::Cut)
        );
    }

    #[test]
    fn what_a_part_follows_is_the_grid_a_lead_or_whats_struck() {
        let to = |settings: &Settings| match settings.request(Page::Tighten, On::default(), &[]) {
            ArrangeRequest::Tighten { to, .. } => to,
            other => panic!("{other:?}"),
        };
        let mut settings = Settings::default();
        assert_eq!(to(&settings), Against::Grid(4));
        settings.follow = vec![TrackId(3), TrackId(4)];
        assert_eq!(to(&settings), Against::Hits(vec![TrackId(3), TrackId(4)]));
        settings.lead = true;
        assert_eq!(to(&settings), Against::Lead(TrackId(3)));
        assert_eq!((settings.window_home(), Settings::default().window_home()), (80.0, 50.0));
    }

    #[test]
    fn whats_heard_changes_with_what_it_reaches_and_follows_only() {
        use item::{ItemAction, ItemId};
        let moved = |project: &ProjectState, id: u64| {
            project
                .apply_all(&[ItemAction::MoveItem {
                    id: ItemId(id),
                    track: TrackId(id),
                    position: 9.0,
                }
                .into()])
                .expect("it moves")
        };
        let tracks = [(1, "Bass"), (2, "Kick"), (3, "Vox")].map(|(id, name)| track::Track::new(TrackId(id), name));
        let items = [1, 2, 3].map(|id| audio_item::AudioItem::new("a.wav").item(ItemId(id), TrackId(id), 0.0, 4.0));
        let song = ProjectState::from_parts(tracks, items);
        let on = On::items(vec![ItemId(1)]);
        let settings = Settings {
            follow: vec![TrackId(2)],
            ..Settings::default()
        };
        let changed = |page: Page, id: u64| {
            let request = settings.request(page, on.clone(), &[]);
            heard(&song, &request) != heard(&moved(&song, id), &request)
        };
        assert_eq!([1, 2, 3].map(|id| changed(Page::Breaths, id)), [true, false, false]);
        assert_eq!([1, 2, 3].map(|id| changed(Page::Tighten, id)), [true, true, false]);
    }

    #[test]
    fn a_place_left_alone_is_found_again() {
        let (breath, note) = (spot(1.0, 1.4, None), spot(2.0, 2.0, Some(2.013)));
        let leave = [place(&breath), place(&note)];
        assert!(left(&leave, &breath) && left(&leave, &note) && !left(&leave, &spot(3.0, 3.2, None)));
        assert_eq!((comes_to(&note), comes_to(&breath)), ("+13 ms".to_owned(), "0.40 s".to_owned()));
    }
}
