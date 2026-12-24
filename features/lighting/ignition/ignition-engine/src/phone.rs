//! The desk as Ignition's pages read it ([`launcher_model::desk::PhoneDesk`]),
//! from the desk, its palettes and what's live on it: apps/studio's
//! `launcher::desk_of`, moved as it was, taking the desk instead of a project.

/// `desk` with `live` what's live on it, its entries' swatches from `palettes`.
#[must_use]
pub fn desk_of(desk: &playback::Desk, palettes: &palette::Palettes, live: &playback::Live) -> launcher_model::desk::PhoneDesk {
    use launcher_model::desk::{DeskColumn, DeskEntry, Family, PhoneDesk, Whose};
    let css = |colour: palette::Colour| {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", byte(colour.red), byte(colour.green), byte(colour.blue))
    };
    // A colour by its name, or by the first word of a hit's ("Blue Full").
    let swatch_of = |name: &str| -> Vec<String> {
        if let Some(palette) = palettes.get(palette::PaletteKind::Colour, name) {
            return match palette.swatch(palettes) {
                palette::Swatch::Colours(colours) => colours.into_iter().map(css).collect(),
                _ => Vec::new(),
            };
        }
        palettes
            .colour(name)
            .or_else(|| name.split_whitespace().next().and_then(|word| palettes.colour(word)))
            .map(css)
            .into_iter()
            .collect()
    };
    let columns =
        desk.columns
            .iter()
            .map(|column| {
                let state = live.columns.get(&column.id);
                let family = Family::of(
                    &serde_json::to_value(column.family)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default(),
                );
                let entries = column
                    .entries
                    .iter()
                    .map(|entry| {
                        let (off, swatch) = match &entry.content {
                            playback::Content::Off => (true, Vec::new()),
                            playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Colour => {
                                (false, swatch_of(&palette.name))
                            }
                            _ if family == Family::Hit => (false, swatch_of(&entry.name)),
                            _ => (false, Vec::new()),
                        };
                        DeskEntry {
                            id: entry.id.0,
                            name: entry.name.clone(),
                            swatch,
                            flash: entry.mode == playback::Mode::Flash,
                            live: state.is_some_and(|s| s.live.contains(&entry.id)),
                            held: state.is_some_and(|s| s.held.contains(&entry.id)),
                            off,
                            effect: match &entry.content {
                                playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Fx => {
                                    match palettes.get(palette::PaletteKind::Fx, &palette.name).map(|found| &found.body) {
                                        Some(palette::Body::Fx(fx)) => Some(fx.effect.clone()),
                                        _ => None,
                                    }
                                }
                                _ => None,
                            },
                            tags: entry.tags.clone(),
                            level: match &entry.content {
                                playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Intensity => match palettes
                                    .get(palette::PaletteKind::Intensity, &palette.name)
                                    .map(|found| found.swatch(palettes))
                                {
                                    Some(palette::Swatch::Level(level)) => Some(level),
                                    _ => None,
                                },
                                _ => None,
                            },
                        }
                    })
                    .collect();
                let params = state.map(|s| s.params).unwrap_or_default();
                let whose = match state.map(|s| &s.owner) {
                    None | Some(playback::Owner::Timeline) => Whose::Show,
                    Some(playback::Owner::Auto) => Whose::Auto,
                    Some(playback::Owner::Hand { by }) => Whose::Hand(by.clone()),
                };
                let made = DeskColumn {
                    id: column.id.0,
                    name: column.name.clone(),
                    family,
                    whose,
                    locked: state.is_some_and(|s| s.locked),
                    active: state.is_some_and(|s| !s.live.is_empty() || !s.held.is_empty()),
                    level: params.level,
                    rate: params.rate,
                    size: params.size,
                    phase: params.phase,
                    entries,
                };
                // The group by the column's own name ("Tower 1 colour"), which
                // reads better than its target ("Towers + 24 fixtures").
                let group = column.target.as_ref().map(|target| {
                    column
                        .name
                        .rsplit_once(' ')
                        .map_or_else(|| target_name(target), |(group, _)| group.to_owned())
                });
                (group, made)
            })
            .collect();
    PhoneDesk::of(columns)
}

/// Who a column plays on, in a word or two.
fn target_name(target: &palette::Target) -> String {
    use palette::Target;
    match target {
        Target::Group(name) | Target::Role(name) | Target::Tag(name) => name.clone(),
        Target::Fixtures(chans) => format!("{} fixtures", chans.len()),
        Target::Union(all) => all.iter().map(target_name).collect::<Vec<_>>().join(" + "),
        Target::Half { of, axis, cmp, .. } => {
            let side = match (axis, cmp) {
                (patch::Axis::X, patch::Cmp::Lt) => "left",
                (patch::Axis::X, _) => "right",
                (_, patch::Cmp::Lt) => "back",
                (_, _) => "front",
            };
            format!("{} {side}", target_name(of))
        }
    }
}
