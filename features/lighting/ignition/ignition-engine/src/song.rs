//! A song's light show, played in the page: the show file a song's
//! `light-show` line names (`Ignition/<name>.ignition`, session text holding
//! the lighting tracks, their items and the show document) joined to the
//! song's own text, played on the venue's rig at the song's seconds.
//!
//! This is the engine's lighting part's job for a song (the items cooked
//! against the stage and the tempo, one frame per DMX tick, the desk over
//! them), without the engine: time is the song's, given with each frame,
//! so the lights follow the transport wherever it is (play, pause, a seek).
//!
//! The rig is the venue's, never the show's (`docs/spec/files.md`): the
//! venue's patch and fixture types stand in for the song's, and the venue's
//! palettes are laid over the show's by name, as `show_import::pairing::rig`
//! does for a project paired with a venue. A show with no desk of its own
//! is busked on one made from the rig.

use std::collections::BTreeMap;
use std::sync::Arc;

use playback::{ColumnId, Desk, Live};
use show_cook::Stage;
use show_cook::items::Lists;
use show_cook::live::Frame;

use crate::{Due, Ignition, make_desk};

/// Where a song is, and whether it's playing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct At {
    pub seconds: f64,
    pub playing: bool,
}

/// What plays under the desk, and the clock both are timed on.
#[derive(Default)]
pub(crate) struct Under {
    pub(crate) items: Vec<item::Item>,
    pub(crate) lists: Lists,
    pub(crate) safety: light_safety::SafetyRules,
    /// Where each column's presses in `items` start.
    starts: BTreeMap<ColumnId, Vec<f64>>,
    none: BTreeMap<ColumnId, Vec<f64>>,
    /// The lights play with presses taken out by the hands.
    pub(crate) cut: bool,
    /// Whether a song's show is loaded.
    song: bool,
    /// Seconds on the clock at the last frame: the song's, or the page's.
    pub(crate) at: f64,
    /// Where the song was last said to be.
    place: f64,
    /// While the song is stopped: how far the page's clock is from this one.
    held: Option<f64>,
}

impl Under {
    /// The clock moved to the page's `clock`, or with a show loaded to where
    /// the song is ([`At`]): how far it jumped, when the show was held or
    /// let go on.
    pub(crate) fn follow(&mut self, clock: f64, song: At) -> Option<f64> {
        if !self.song {
            self.at = clock;
            return None;
        }
        let seconds = song.seconds.max(0.0);
        // Moved while stopped: the show seen there a frame, then held there.
        let moved = (seconds - self.place).abs() > 0.001;
        self.place = seconds;
        match self.held {
            held if song.playing || moved => {
                let was = std::mem::replace(&mut self.at, seconds);
                self.held = None;
                held.map(|_| self.at - was)
            }
            Some(from) => {
                self.at = clock - from;
                None
            }
            None => {
                self.held = Some(clock - self.at);
                Some(0.0)
            }
        }
    }

    /// Whether the show is held where it was: the song is stopped.
    pub(crate) const fn held(&self) -> bool {
        self.held.is_some()
    }

    /// Where the show's presses take their columns back: nowhere while held.
    pub(crate) const fn starts(&self) -> &BTreeMap<ColumnId, Vec<f64>> {
        if self.held() { &self.none } else { &self.starts }
    }
}

/// What the hands hold, `by` seconds later on the clock.
pub(crate) fn shift(live: &mut Live, by: f64) {
    for state in live.columns.values_mut() {
        for at in [&mut state.since, &mut state.flashed].into_iter().flatten() {
            *at += by;
        }
        for left in &mut state.leaving {
            left.since += by;
        }
        for (_, at, _) in &mut state.released {
            *at += by;
        }
        for (_, at) in &mut state.downs {
            *at += by;
        }
    }
}

impl Ignition {
    /// `song`'s show played under the desk from now on: `song` is the
    /// song's session text (its `light-show` line may be there still),
    /// `show` the text of the show file it names. Returns how many lighting
    /// items the show plays.
    ///
    /// # Errors
    /// Either text isn't session text, said with where.
    pub fn play_song(&mut self, song: &str, show: &str) -> Result<usize, String> {
        let (_, song) = session_text::light_show::chosen(song);
        let whole = session_text::light_show::join(&song, show).map_err(|why| why.to_string())?;
        let project = session_text::from_text(&whole).map_err(|why| why.to_string())?;
        // The venue's palettes over the show's, by name.
        let mut document = project.show.clone();
        for palette in &self.venue_palettes.palettes {
            match document
                .palettes
                .palettes
                .iter()
                .position(|p| p.kind() == palette.kind() && p.name == palette.name)
            {
                Some(at) => document.palettes.palettes[at] = palette.clone(),
                None => document.palettes.palettes.push(palette.clone()),
            }
        }
        let mut stage = Stage::from_project(&self.patch, &self.fixtures, &document);
        effect_library_show::lay(
            &mut stage,
            &light_effect_library::Library::shipped(),
            &effect_library_show::LastGood::default(),
        );
        let (mut desk, mut palettes) = (document.desk, document.palettes);
        if desk.columns.is_empty() {
            desk = Desk {
                columns: make_desk(&mut stage, &self.patch, &self.fixtures, &mut palettes, &self.scenes, None).columns,
                ..desk
            };
        }
        let items: Vec<item::Item> = project
            .items
            .all()
            .iter()
            .filter(|item| item.kind == lighting_item::KIND)
            .cloned()
            .collect();
        let count = items.len();
        self.tempo = project.tempo.clone();
        self.under = Under {
            starts: desk_items::press_starts(&items, &self.tempo),
            items,
            lists: show_cook::items::lists(&document.lists),
            safety: project.safety.clone(),
            song: true,
            ..Under::default()
        };
        let was = std::mem::replace(&mut self.stage, Arc::new(stage));
        let was = (
            was,
            std::mem::replace(&mut self.desk, desk),
            std::mem::replace(&mut self.palettes, palettes),
        );
        self.home.get_or_insert(was);
        self.fresh();
        Ok(count)
    }

    /// The rig's own desk again, the song's show let go of.
    pub fn leave_song(&mut self) {
        let Some((stage, desk, palettes)) = self.home.take() else {
            return;
        };
        (self.stage, self.desk, self.palettes) = (stage, desk, palettes);
        self.tempo = tempo_map::TempoMap::default();
        self.under = Under::default();
        self.fresh();
    }

    /// Another desk: nothing pressed on it, the lights built for it.
    fn fresh(&mut self) {
        self.live = Live {
            masters: self.live.masters,
            ..Live::default()
        };
        self.batched(|ignition| {
            ignition.repaint(&ignition_desk::edits::default_scheme(&ignition.palettes));
            ignition.due = Due::All;
        });
    }

    /// Whether a song's show is loaded.
    #[must_use]
    pub const fn has_song(&self) -> bool {
        self.under.song
    }

    /// The song's show at `seconds` into the song, when one plays.
    pub fn song_frame(&mut self, seconds: f64) -> Option<&Frame> {
        self.under
            .song
            .then(|| self.frame_or_song(self.last, At { seconds, playing: true }))
    }
}
