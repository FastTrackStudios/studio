use rpp::builder::ItemBuilder;

/// A warped clip's item, from its pins (`ableton::tempo::warp_pins`):
/// one rate when its audio runs at one speed against the timeline
/// throughout, else a rate of 1 and a stretch marker at every pin, so it
/// follows every tempo change instead of their average. Whether its pitch
/// moves with its speed is [`keeps_pitch`].
/// Whether Live's warp mode keeps a clip's pitch as it stretches: every
/// mode does (0 Beats, 1 Tones, 2 Texture, 4 Complex, 6 Complex Pro) but
/// 3, Re-Pitch, which is varispeed.
#[must_use]
pub const fn keeps_pitch(warp_mode: i32) -> bool {
    warp_mode != 3
}

pub(crate) fn warped_item(item: ItemBuilder, pins: &[(f64, f64)]) -> ItemBuilder {
    let rates: Vec<f64> = pins.windows(2).map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0)).collect();
    let item = item.slip_offset(pins[0].1.max(0.0));
    let steady = rates.iter().all(|rate| (rate - rates[0]).abs() < 1e-9);
    if steady {
        return if (rates[0] - 1.0).abs() > 1e-6 {
            item.playrate(rates[0])
        } else {
            item
        };
    }
    pins.iter()
        .fold(item.playrate(1.0), |item, &(at, source)| item.stretch_marker(at, source))
}
