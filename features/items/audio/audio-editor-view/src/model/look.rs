//! What the editor's looking keys do, and where it opens.

use audio_editor::{AudioKey, Camera, Extent};
use item::{Item, ItemId};

/// How much a key zooms.
const STEP: f64 = 1.5;

/// The first and last second of the items picked by `keep`; none, no item.
#[must_use]
pub fn span<'a>(items: impl IntoIterator<Item = &'a Item>, keep: impl Fn(ItemId) -> bool) -> Option<(f64, f64)> {
    items
        .into_iter()
        .filter(|item| keep(item.id))
        .map(|item| (item.position, item.end()))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// Where it looks when it opens: every lane, over what's selected.
#[must_use]
pub fn opening(selection: Option<(f64, f64)>, extent: &Extent) -> Camera {
    let all = Camera::all(extent);
    selection.map_or(all, |(from, to)| all.spanning(from, to, extent))
}

/// The camera after `key`, if it's one that moves it: zoomed about the
/// playhead while it's in view, else the middle.
#[must_use]
pub fn key(key: AudioKey, camera: Camera, extent: &Extent, playhead: f64, selection: Option<(f64, f64)>) -> Option<Camera> {
    let at = camera.x_of(playhead);
    let x = if (0.0..=extent.width).contains(&at) {
        at
    } else {
        extent.width / 2.0
    };
    let y = extent.height / 2.0;
    Some(match key {
        AudioKey::ZoomIn => camera.zoomed(STEP, x, extent),
        AudioKey::ZoomOut => camera.zoomed(1.0 / STEP, x, extent),
        AudioKey::LanesTaller => camera.lanes_zoomed(STEP, y, extent),
        AudioKey::LanesShorter => camera.lanes_zoomed(1.0 / STEP, y, extent),
        AudioKey::WavesTaller => camera.gained(STEP, extent),
        AudioKey::WavesShorter => camera.gained(1.0 / STEP, extent),
        AudioKey::FitAll => Camera {
            gain: camera.gain,
            ..Camera::all(extent)
        },
        AudioKey::FitSelection => {
            let (from, to) = selection?;
            camera.spanning(from, to, extent)
        }
        AudioKey::SwitchSides
        | AudioKey::FindHits
        | AudioKey::NextHit
        | AudioKey::PreviousHit
        | AudioKey::PickAllHits
        | AudioKey::PickNone
        | AudioKey::DeleteHits
        | AudioKey::LockHits
        | AudioKey::NudgeEarlier
        | AudioKey::NudgeLater
        | AudioKey::NudgeFarEarlier
        | AudioKey::NudgeFarLater
        | AudioKey::ToolPointer
        | AudioKey::ToolSlice
        | AudioKey::ToolSlip
        | AudioKey::ToolTrim
        | AudioKey::ToolFade
        | AudioKey::SliceHere
        | AudioKey::FillShownGaps
        | AudioKey::Quantise
        | AudioKey::JudgeList
        | AudioKey::NextPlace
        | AudioKey::PreviousPlace
        | AudioKey::AcceptPlace
        | AudioKey::PutBackPlace
        | AudioKey::OtherLine
        | AudioKey::QuantiseBar => return None,
    })
}
