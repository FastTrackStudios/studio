//! A lighting item as a timeline draws it: its clips, each on its lane,
//! named by what it plays and in its cue's or scene's colour, in seconds
//! from the item's start ([`preview`]); and its name in a box ([`name`]).
//! Read from the item, the show and the song's tempo map, as plain values,
//! so Session's arrangement and Ignition's lighting lane draw one item
//! alike. (Moved from `timeline-view-model`.)

use std::collections::HashMap;

/// A lighting item's inner timeline as its box draws it.
#[derive(Clone, PartialEq, Debug)]
pub struct LightPreview {
    /// Its lanes' names, top to bottom.
    pub lanes: Vec<String>,
    pub clips: Vec<LightClip>,
}

/// One clip of a lighting item: what it plays, by name, in its cue's
/// colour, on its lane, with its fades; in seconds from the item's start.
#[derive(Clone, PartialEq, Debug)]
pub struct LightClip {
    pub lane: usize,
    pub start: f32,
    pub length: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub name: String,
    /// The cue's colour in its list (CSS), when it has one.
    pub colour: Option<String>,
    pub intensity: f32,
    pub muted: bool,
}

/// A lighting item by what it plays: its first clip's scene, cue, look or
/// effect, and how many others it plays (`Chorus · Wash +2`); `Lighting`
/// for one that plays nothing yet.
pub fn name(item: &item::Item, show: &show::ShowDocument) -> String {
    use lighting_item::{ClipContent, LightingItem};
    let Some(lights) = LightingItem::from_data(&item.data) else {
        return "Lighting".to_owned();
    };
    let mut clips: Vec<&lighting_item::Clip> = lights.clips.values().collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)));
    let mut names: Vec<String> = Vec::new();
    for clip in clips {
        let name = match &clip.content {
            ClipContent::Preset { name, .. } => name.clone(),
            ClipContent::Look { look } => look.clone(),
            ClipContent::Effect { effect, .. } => effect.clone(),
            ClipContent::Cue { list, cue } => show
                .cue(*list, *cue)
                .map_or_else(|| format!("cue {}", cue.0), |cue| cue.name.clone()),
            ClipContent::Item { item } => format!("item {}", item.0),
            ClipContent::Press { entry } => entry.clone(),
            ClipContent::Step { list, step } => step_name(show, *list, *step),
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    match names.as_slice() {
        [] => "Lighting".to_owned(),
        [one] => one.clone(),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    }
}

/// A cue list's step as it's called: `GO · Main`.
#[must_use]
pub fn step_name(show: &show::ShowDocument, list: show::CueListId, step: lighting_item::ListStep) -> String {
    use lighting_item::ListStep;
    let does = match step {
        ListStep::Go => "GO".to_owned(),
        ListStep::Release => "Release".to_owned(),
        ListStep::GoTo { cue } => show.cue(list, cue).map_or_else(|| format!("cue {}", cue.0), |cue| cue.name.clone()),
    };
    match show.lists.iter().find(|l| l.id == list).filter(|l| !l.name.is_empty()) {
        Some(list) => format!("{does} · {}", list.name),
        None => does,
    }
}

/// The show's colours, read once for a frame of faces: what a scene's
/// swatch is coloured by. Its typed palettes first (#868), then the
/// library's colour pool as its JSON has it
/// (`light_colour::Palettes`: `colors` of `name`, `red`, `green`, `blue`;
/// `splits` of `name` and `colors`, each a name or a colour), and the
/// profile's named colours where the pool has none of the name.
pub struct ShowColours {
    colours: HashMap<String, [f64; 3]>,
    /// Each split's first colour, as its entry has it.
    splits: HashMap<String, serde_json::Value>,
    scenes: HashMap<String, lighting_item::Palettes>,
}

impl ShowColours {
    #[must_use]
    pub fn of(show: &show::ShowDocument) -> ShowColours {
        let rgb = |c: &serde_json::Value| Some([c.get("red")?.as_f64()?, c.get("green")?.as_f64()?, c.get("blue")?.as_f64()?]);
        let mut colours = HashMap::new();
        let mut splits = HashMap::new();
        // The show's typed palettes first, as the evaluator lays them (#868):
        // a colour, a split by its first colour's name, and the scheme in
        // use's slots under their own names.
        let mut typed = |name: &str, body: &palette::Body| match body {
            palette::Body::Colour(c) => drop(colours.insert(name.to_owned(), [f64::from(c.red), f64::from(c.green), f64::from(c.blue)])),
            palette::Body::Split(split) => {
                if let Some(first) = split.colours.first() {
                    splits.insert(name.to_owned(), serde_json::Value::String(first.clone()));
                }
            }
            _ => {}
        };
        for entry in &show.palettes.palettes {
            typed(&entry.name, &entry.body);
        }
        if let Some(scheme) = show.palettes.scheme.as_deref().and_then(|name| show.palettes.scheme_named(name)) {
            for (slot, named) in &scheme.slots {
                if let Some(entry) = show.palettes.get(palette::PaletteKind::Colour, named) {
                    typed(slot, &entry.body);
                }
            }
        }
        if let Some(pool) = show
            .library
            .palettes
            .as_ref()
            .and_then(|json| serde_json::from_str::<serde_json::Value>(&json.0).ok())
        {
            for colour in pool.get("colors").and_then(serde_json::Value::as_array).into_iter().flatten() {
                if let (Some(name), Some(rgb)) = (colour.get("name").and_then(serde_json::Value::as_str), rgb(colour)) {
                    colours.entry(name.to_owned()).or_insert(rgb);
                }
            }
            for split in pool.get("splits").and_then(serde_json::Value::as_array).into_iter().flatten() {
                if let (Some(name), Some(first)) = (
                    split.get("name").and_then(serde_json::Value::as_str),
                    split.get("colors").and_then(|c| c.get(0)),
                ) {
                    splits.entry(name.to_owned()).or_insert_with(|| first.clone());
                }
            }
        }
        for json in &show.library.colours {
            if let Ok(colour) = serde_json::from_str::<serde_json::Value>(&json.0)
                && let (Some(name), Some(rgb)) = (colour.get("name").and_then(serde_json::Value::as_str), rgb(&colour))
            {
                colours.entry(name.to_owned()).or_insert(rgb);
            }
        }
        let scenes = show
            .library
            .scenes
            .iter()
            .filter_map(|(name, json)| Some((name.clone(), serde_json::from_str(&json.0).ok()?)))
            .collect();
        ShowColours { colours, splits, scenes }
    }

    /// A set clip's palettes: its own, or the library scene it names.
    fn set<'a>(&'a self, name: &str, own: &'a lighting_item::Palettes) -> Option<&'a lighting_item::Palettes> {
        if own.is_empty() { self.scenes.get(name) } else { Some(own) }
    }

    /// A colour or split by name as CSS: a split by its first colour.
    fn css(&self, name: &str) -> Option<String> {
        let rgb = self.colours.get(name).copied().or_else(|| {
            let first = self.splits.get(name)?;
            match first {
                serde_json::Value::String(named) => self.colours.get(named).copied(),
                inline => Some([
                    inline.get("red")?.as_f64()?,
                    inline.get("green")?.as_f64()?,
                    inline.get("blue")?.as_f64()?,
                ]),
            }
        })?;
        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Some(format!("#{:02x}{:02x}{:02x}", byte(rgb[0]), byte(rgb[1]), byte(rgb[2])))
    }
}

/// A lighting item's clips as its box draws them: its clips' beats turned
/// into seconds on the song's tempo map (so they move with the music), each
/// named by what it plays (a cue by its name and in its colour), in seconds
/// from the item's start. None for an item that isn't lighting.
#[must_use]
pub fn preview(item: &item::Item, show: &show::ShowDocument, tempo: &tempo_map::TempoMap, colours: &ShowColours) -> Option<LightPreview> {
    use lighting_item::{ClipContent, LightingItem, PresetKind};
    if item.kind != lighting_item::KIND {
        return None;
    }

    let lights = LightingItem::from_data(&item.data)?;
    // Where the content starts and how fast it runs, as playback
    // has them (`LightingItem::visit`): a start trimmed, a slip, the
    // second half of a split or a rate change moves the clips here
    // as it moves what plays.
    let origin = tempo.beats_at(time::Seconds(item.position - item.offset)).0;
    let rate = if item.rate > 0.0 { item.rate } else { 1.0 };
    let seconds = |beats: f64| (tempo.seconds_at(time::Beats(origin + beats / rate)).0 - item.position) as f32;
    let lanes: Vec<String> = lights.lanes.iter().map(|lane| lane.name.clone()).collect();
    let clips = lights
        .clips
        .values()
        .filter_map(|clip| {
            let lane = lights.lanes.iter().position(|lane| lane.id == clip.lane)?;
            // A scene's level dims its swatch as it dims the stage.
            let mut level = 1.0_f64;
            let (name, colour) = match &clip.content {
                ClipContent::Cue { list, cue } => match show.cue(*list, *cue) {
                    Some(found) => (
                        found.name.clone(),
                        found.appearance.as_ref().map(|a| a.color.clone()).filter(|c| !c.is_empty()),
                    ),
                    None => (format!("cue {} (gone)", cue.0), None),
                },
                ClipContent::Look { look } => (look.clone(), None),
                ClipContent::Effect { effect, .. } => (effect.clone(), None),
                ClipContent::Preset {
                    kind: PresetKind::Set,
                    name,
                    palettes,
                } => {
                    let set = colours.set(name, palettes);
                    level = set.and_then(|set| set.level).unwrap_or(1.0);
                    (
                        name.clone(),
                        set.and_then(|set| set.colour.as_deref()).and_then(|colour| colours.css(colour)),
                    )
                }
                ClipContent::Preset {
                    kind: PresetKind::Colour,
                    name,
                    ..
                } => (name.clone(), colours.css(name)),
                ClipContent::Preset { name, .. } => (name.clone(), None),
                ClipContent::Item { item } => (format!("item {}", item.0), None),
                ClipContent::Press { entry } => (entry.clone(), colours.css(entry)),
                ClipContent::Step { list, step } => (step_name(show, *list, *step), None),
            };
            let start = seconds(clip.start);
            Some(LightClip {
                lane,
                start,
                length: seconds(clip.start + clip.length) - start,
                fade_in: seconds(clip.start + clip.fade_in) - start,
                fade_out: seconds(clip.start + clip.length) - seconds(clip.start + clip.length - clip.fade_out),
                name,
                colour,
                intensity: (clip.intensity * level) as f32,
                muted: clip.muted,
            })
        })
        // What the item's box shows: clips trimmed away aren't drawn.
        .filter(|clip| f64::from(clip.start) < item.length && clip.start + clip.length > 0.0)
        .collect();
    Some(LightPreview { lanes, clips })
}
