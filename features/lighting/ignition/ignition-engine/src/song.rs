//! A song's light show, played in the page: the show file a song's
//! `light-show` line names (`Ignition/<name>.ignition`, session text holding
//! the lighting tracks, their items and the show document) joined to the
//! song's own text, played on the venue's rig at the song's seconds.
//!
//! This is the engine's lighting part's job for a song (the items cooked
//! against the stage and the tempo, one frame per DMX tick), without the
//! engine: time is the song's, given with each frame, so the lights follow
//! the transport wherever it is (play, pause, a seek).
//!
//! The rig is the venue's, never the show's (`docs/spec/files.md`): the
//! venue's patch and fixture types stand in for the song's, and the venue's
//! palettes are laid over the show's by name, as `show_import::pairing::rig`
//! does for a project paired with a venue.

use std::sync::Arc;

use show_cook::Stage;
use show_cook::live::Frame;
use show_cook::live_items::{ItemLights, PlayingItems};

use crate::{DESK, HZ, Ignition};

/// A song's show, built.
pub(crate) struct Song {
    lights: ItemLights,
    /// The song's seconds at the last frame, for the wall step between frames.
    last: Option<f64>,
}

impl Song {
    /// Frame at `seconds` into the song.
    pub(crate) fn frame(&mut self, seconds: f64) -> &Frame {
        let seconds = seconds.max(0.0);
        let step = self.last.map_or(0.0, |last| (seconds - last).abs().min(0.1));
        self.last = Some(seconds);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a frame number from a non-negative time"
        )]
        let k = (seconds * f64::from(HZ)) as u64;
        #[expect(clippy::cast_possible_truncation, reason = "a step of at most a tenth of a second")]
        self.lights.evaluate_with(k, step as f32)
    }
}

impl Ignition {
    /// `song`'s show played from now on, in place of the desk: `song` is the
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
        let timeline: Vec<item::Item> = project
            .items
            .all()
            .iter()
            .filter(|item| item.kind == lighting_item::KIND && !item.muted)
            .cloned()
            .collect();
        let count = timeline.len();
        let items = desk_items::played(
            &timeline,
            &document.desk,
            &playback::Live::default(),
            &document.palettes,
            &project.tempo,
            DESK,
        );
        let lists = show_cook::items::lists(&document.lists);
        let playing = PlayingItems {
            stage: Arc::new(stage),
            lists: &lists,
            items: &items,
            tempo: &project.tempo,
            rate: self.rate,
            hz: HZ,
            hand: None,
        };
        let lights = ItemLights::rebuild(&playing, 0).with_safety(&project.safety);
        self.song = Some(Song { lights, last: None });
        Ok(count)
    }

    /// The desk plays again, the song's show let go of.
    pub fn leave_song(&mut self) {
        self.song = None;
    }

    /// The frame at `now` (milliseconds on the page's clock): the song's
    /// show at `seconds` into the song when one plays, else the desk's.
    pub fn frame_or_song(&mut self, now: f64, seconds: f64) -> &Frame {
        if self.song.is_none() {
            return self.frame(now);
        }
        match self.song.as_mut() {
            Some(song) => song.frame(seconds),
            None => unreachable!("checked above"),
        }
    }

    /// The song's show at `seconds` into the song, when one plays.
    pub fn song_frame(&mut self, seconds: f64) -> Option<&Frame> {
        self.song.as_mut().map(|song| song.frame(seconds))
    }
}
