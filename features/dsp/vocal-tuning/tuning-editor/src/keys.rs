//! What a key does in the editor, by the name a keymap calls it.

use vocal_tuning::{Scale, Snap, TuningAction};

use crate::{Act, Blob, Camera, Picked, Scene, TuningTool, gesture};

/// A key's step in pitch, in semitones: 5 cents.
const FINE: f64 = 0.05;

/// One thing a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TuningKey {
    ZoomIn,
    ZoomOut,
    RowsTaller,
    RowsShorter,
    FitAll,
    FitSelection,
    /// Up or down to the scale's next note, or by a few cents.
    Up,
    Down,
    UpFine,
    DownFine,
    NextNote,
    PreviousNote,
    /// The next note a person should look at.
    NextDoubtful,
    PickAll,
    PickNone,
    Snap,
    /// To the grid, in time.
    Quantise,
    PutBack,
    /// Cut the picked notes at the playhead.
    Split,
    Join,
    /// Play the picked notes, and stop after them.
    Audition,
    /// The take as recorded, or as tuned.
    Compare,
    Tool(TuningTool),
}

impl TuningKey {
    pub const ALL: [TuningKey; 29] = [
        TuningKey::ZoomIn,
        TuningKey::ZoomOut,
        TuningKey::RowsTaller,
        TuningKey::RowsShorter,
        TuningKey::FitAll,
        TuningKey::FitSelection,
        TuningKey::Up,
        TuningKey::Down,
        TuningKey::UpFine,
        TuningKey::DownFine,
        TuningKey::NextNote,
        TuningKey::PreviousNote,
        TuningKey::NextDoubtful,
        TuningKey::PickAll,
        TuningKey::PickNone,
        TuningKey::Snap,
        TuningKey::Quantise,
        TuningKey::PutBack,
        TuningKey::Split,
        TuningKey::Join,
        TuningKey::Audition,
        TuningKey::Compare,
        TuningKey::Tool(TuningTool::Main),
        TuningKey::Tool(TuningTool::Vibrato),
        TuningKey::Tool(TuningTool::Drift),
        TuningKey::Tool(TuningTool::Formant),
        TuningKey::Tool(TuningTool::Transition),
        TuningKey::Tool(TuningTool::Gain),
        TuningKey::Tool(TuningTool::Split),
    ];

    /// As a keymap calls it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            TuningKey::ZoomIn => "tuning_editor.zoom_in",
            TuningKey::ZoomOut => "tuning_editor.zoom_out",
            TuningKey::RowsTaller => "tuning_editor.rows_taller",
            TuningKey::RowsShorter => "tuning_editor.rows_shorter",
            TuningKey::FitAll => "tuning_editor.fit_all",
            TuningKey::FitSelection => "tuning_editor.fit_selection",
            TuningKey::Up => "tuning_editor.up",
            TuningKey::Down => "tuning_editor.down",
            TuningKey::UpFine => "tuning_editor.up_fine",
            TuningKey::DownFine => "tuning_editor.down_fine",
            TuningKey::NextNote => "tuning_editor.next_note",
            TuningKey::PreviousNote => "tuning_editor.previous_note",
            TuningKey::NextDoubtful => "tuning_editor.next_doubtful",
            TuningKey::PickAll => "tuning_editor.pick_all",
            TuningKey::PickNone => "tuning_editor.pick_none",
            TuningKey::Snap => "tuning_editor.snap",
            TuningKey::Quantise => "tuning_editor.quantise",
            TuningKey::PutBack => "tuning_editor.put_back",
            TuningKey::Split => "tuning_editor.split",
            TuningKey::Join => "tuning_editor.join",
            TuningKey::Audition => "tuning_editor.audition",
            TuningKey::Compare => "tuning_editor.compare",
            TuningKey::Tool(TuningTool::Main) => "tuning_editor.tool_pitch",
            TuningKey::Tool(TuningTool::Vibrato) => "tuning_editor.tool_vibrato",
            TuningKey::Tool(TuningTool::Drift) => "tuning_editor.tool_drift",
            TuningKey::Tool(TuningTool::Transition) => "tuning_editor.tool_transition",
            TuningKey::Tool(TuningTool::Formant) => "tuning_editor.tool_formant",
            TuningKey::Tool(TuningTool::Gain) => "tuning_editor.tool_gain",
            TuningKey::Tool(TuningTool::Split) => "tuning_editor.tool_split",
        }
    }

    /// The key a keymap's call names, if it's one of these.
    #[must_use]
    pub fn named(name: &str) -> Option<TuningKey> {
        TuningKey::ALL.into_iter().find(|key| key.name() == name)
    }
}

/// The grid notes are moved to in time, and how far.
#[derive(Clone, Copy)]
pub struct ToGrid<'a> {
    /// The line nearest a second of the song.
    pub nearest: &'a dyn Fn(f64) -> f64,
    /// How far each note goes to it: 1 all the way.
    pub strength: f64,
}

/// What a key comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Does {
    Nothing,
    Act(Act),
    /// Another note picked, brought into view.
    Show(Picked, Camera),
    /// Play the song between these seconds.
    Audition(f64, f64),
    Tool(TuningTool),
}

fn tune(actions: Vec<TuningAction>) -> Does {
    if actions.is_empty() {
        Does::Nothing
    } else {
        Does::Act(Act::Tune(actions))
    }
}

impl Scene {
    fn picked_blobs(&self) -> impl Iterator<Item = &Blob> {
        self.blobs.iter().filter(|blob| self.picked.contains(&blob.key))
    }

    /// The seconds and pitches the picked notes cover.
    fn picked_span(&self) -> Option<((f64, f64), (f64, f64))> {
        let picked: Vec<Blob> = self.picked_blobs().copied().collect();
        let from = picked.iter().map(|blob| blob.from).reduce(f64::min)?;
        let to = picked.iter().map(|blob| blob.to).reduce(f64::max)?;
        Some(((from, to), crate::range(&picked)?))
    }

    /// The picked note, `after` it or before, that `which` allows; round the
    /// ends. With none picked, the first from the playhead on.
    fn beside(&self, playhead: f64, after: bool, which: impl Fn(&Blob) -> bool) -> Option<Blob> {
        let mut notes: Vec<&Blob> = self.blobs.iter().collect();
        notes.sort_by(|a, b| a.from.total_cmp(&b.from));
        let last = notes.iter().rposition(|blob| self.picked.contains(&blob.key));
        let first = notes.iter().position(|blob| self.picked.contains(&blob.key));
        let count = notes.len();
        let start = match (after, first, last) {
            (true, _, Some(n)) => n + 1,
            (false, Some(n), _) => n + count.saturating_sub(1),
            _ => notes.iter().position(|blob| blob.to > playhead).unwrap_or(0),
        };
        (0..count)
            .map(|k| notes[(start + if after { k } else { (count - 1) * k }) % count])
            .find(|blob| which(blob))
            .copied()
    }

    fn show(&self, blob: Option<Blob>) -> Does {
        let (Some(blob), Some((camera, extent))) = (blob, self.looks()) else {
            return Does::Nothing;
        };
        Does::Show(
            Picked::from([blob.key]),
            camera.showing(blob.from, &extent).reaching(blob.note.pitch(), &extent),
        )
    }
}

/// What `key` does to `scene`, the playhead at `playhead`; `scale`,
/// `snap` and `to_grid` as the editor's bar has them.
#[must_use]
pub fn press(scene: &Scene, key: TuningKey, playhead: f64, scale: Scale, snap: Snap, to_grid: ToGrid<'_>) -> Does {
    let Some((camera, extent)) = scene.looks() else {
        return Does::Nothing;
    };
    let (takes, picked) = (&scene.takes, &scene.picked);
    let middle = {
        let x = camera.x_of(playhead);
        if (0.0..=extent.width).contains(&x) { x } else { extent.width / 2.0 }
    };
    let look = |camera: Camera| Does::Act(Act::Look(camera));
    // Every one that's picked; with none, every one there is. One heard in
    // several pieces, comped with other takes, once.
    let items = || -> Vec<(item::ItemId, Vec<vocal_tuning::NoteId>)> {
        let tuned: Vec<_> = takes.iter().filter(|take| take.tuning.is_some()).collect();
        tuned
            .iter()
            .enumerate()
            .filter(|(n, take)| tuned[..*n].iter().all(|before| before.item != take.item))
            .map(|(_, take)| {
                (
                    take.item,
                    picked
                        .iter()
                        .filter(|key| key.item == take.item)
                        .map(|key| key.note)
                        .collect::<Vec<_>>(),
                )
            })
            .filter(|(_, notes)| picked.is_empty() || !notes.is_empty())
            .collect()
    };
    let fine = |by: f64| {
        let first = scene.picked_blobs().next().map(|blob| blob.note);
        tune(
            first
                .map(|note| gesture::pitched(takes, picked, &note, by, None))
                .unwrap_or_default(),
        )
    };
    match key {
        TuningKey::ZoomIn => look(camera.zoomed(1.4, middle, &extent)),
        TuningKey::ZoomOut => look(camera.zoomed(1.0 / 1.4, middle, &extent)),
        TuningKey::RowsTaller => look(camera.rows_zoomed(1.25, extent.height / 2.0, &extent)),
        TuningKey::RowsShorter => look(camera.rows_zoomed(0.8, extent.height / 2.0, &extent)),
        TuningKey::FitAll => look(Camera::on((extent.start, extent.end), (extent.low, extent.high), &extent)),
        TuningKey::FitSelection => scene
            .picked_span()
            .map_or(Does::Nothing, |(across, down)| look(Camera::on(across, down, &extent))),
        TuningKey::Up => tune(gesture::stepped(takes, picked, scale, true)),
        TuningKey::Down => tune(gesture::stepped(takes, picked, scale, false)),
        TuningKey::UpFine => fine(FINE),
        TuningKey::DownFine => fine(-FINE),
        TuningKey::NextNote => scene.show(scene.beside(playhead, true, |_| true)),
        TuningKey::PreviousNote => scene.show(scene.beside(playhead, false, |_| true)),
        TuningKey::NextDoubtful => scene.show(scene.beside(playhead, true, |blob| blob.doubt.is_some())),
        TuningKey::PickAll => Does::Act(Act::Pick(scene.blobs.iter().map(|blob| blob.key).collect())),
        TuningKey::PickNone => Does::Act(Act::Pick(Picked::new())),
        TuningKey::Snap => tune(
            items()
                .into_iter()
                .map(|(id, notes)| TuningAction::SnapTunedNotes {
                    id,
                    notes,
                    snap,
                    doubtful: false,
                })
                .collect(),
        ),
        TuningKey::Quantise => {
            let sure = scene.blobs.iter().filter(|blob| blob.doubt.is_none()).map(|blob| blob.key);
            let notes: Picked = if picked.is_empty() { sure.collect() } else { picked.clone() };
            tune(gesture::quantised(takes, &notes, to_grid.nearest, to_grid.strength))
        }
        TuningKey::PutBack if picked.is_empty() => Does::Nothing,
        TuningKey::PutBack => tune(
            items()
                .into_iter()
                .map(|(id, notes)| TuningAction::ResetTunedNotes { id, notes })
                .collect(),
        ),
        TuningKey::Split => tune(
            scene
                .blobs
                .iter()
                .filter(|blob| picked.is_empty() || picked.contains(&blob.key))
                .filter(|blob| blob.from < playhead && playhead < blob.to)
                .filter_map(|blob| gesture::cut(takes, blob, playhead))
                .collect(),
        ),
        TuningKey::Join => tune(
            items()
                .into_iter()
                .filter(|(_, notes)| notes.len() > 1)
                .map(|(id, notes)| TuningAction::JoinTunedNotes { id, notes })
                .collect(),
        ),
        TuningKey::Audition => scene
            .picked_span()
            .map_or(Does::Nothing, |((from, to), _)| Does::Audition(from, to)),
        TuningKey::Compare => {
            let tuned: Vec<_> = takes
                .iter()
                .filter_map(|take| Some((take.item, take.tuning.as_ref()?.bypass)))
                .collect();
            let bypass = tuned.iter().any(|(_, bypass)| !bypass);
            tune(tuned.into_iter().map(|(id, _)| TuningAction::BypassTuning { id, bypass }).collect())
        }
        TuningKey::Tool(tool) => Does::Tool(tool),
    }
}
