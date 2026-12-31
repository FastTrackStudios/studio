//! A look at one view of the song, framed as asked (`studio.look` with
//! `view`, `span`, `tracks`, `theme`): put on the copy a look draws
//! (`control::draw`), by the actions a hand's keys run there, and the
//! window left as it was. And what's under a point of what was drawn, as
//! things of the song (`at`), and what there is to look at (`views`).

use std::{cell::RefCell, path::Path, rc::Rc};

use agent_socket::{Framing, TrackNamed};
use dioxus::prelude::ReadableExt as _;
use project::ProjectState;
use serde_json::{Value, json};
use timeline::{TimelineAction, arrangement::resolve_span};
use workspace::{ScreensetRef, ThemeChoice, Workspace, WorkspaceAction};

use crate::{
    keys::zoom::{Framed, Lanes, fit},
    screen::{LAYOUTS, Screen, holds},
    studio::Studio,
};

/// What a look asks for, found in the window's song before anything is
/// drawn: a name nothing has is refused, saying what there is.
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) screenset: Option<String>,
    theme: Option<ThemeChoice>,
    span: Option<(f64, f64)>,
    tracks: Option<track::TrackView>,
}

/// `asked` in `studio`'s song and window (`shown`: the screenset it shows).
pub(crate) fn find(asked: &Framing, studio: &Studio, shown: Option<&str>) -> Result<Found, String> {
    let project = studio.project();
    let screenset = asked.view.as_deref().map(|name| view_named(studio.workspace(), name)).transpose()?;
    let looked_at = screenset.as_deref().or(shown).unwrap_or_default();
    let has = |panel: &str| {
        holds(looked_at).is_some_and(|holds| {
            holds.centre == panel
                || holds.under.is_some_and(|(kind, _)| kind == panel)
                || holds.beside.is_some_and(|(kind, _)| kind == panel)
        })
    };
    if asked.span.is_some() && !has("arrangement") {
        return Err(format!(
            "{looked_at} has no arrangement to frame a span in: ask for a view that has (`views: true` lists them)"
        ));
    }
    if asked.tracks.is_some() && !has("arrangement") && !has("mixer") {
        return Err(format!(
            "{looked_at} draws no tracks: ask for a view with the arrangement or the mixer (`views: true` lists them)"
        ));
    }
    let span = asked
        .span
        .as_ref()
        .map(|span| resolve_span(span, |bar| bar_start(&project, bar), project.marks.regions()))
        .transpose()
        .map_err(|why| why.to_string())?
        .map(|range| (range.start, range.end));
    Ok(Found {
        span,
        theme: asked.theme.as_deref().map(theme_named),
        tracks: asked.tracks.as_deref().map(|named| only(&project, named)).transpose()?,
        screenset,
    })
}

fn bar_start(project: &ProjectState, bar: i32) -> f64 {
    let at = tempo_map::BarPosition {
        bar,
        beat: 1,
        fraction: 0.0,
    };
    project.tempo.seconds_at_bar(at).0
}

/// The screenset `name` names (its name or its number key), where this
/// window has a layout for it.
fn view_named(workspace: &Workspace, name: &str) -> Result<String, String> {
    workspace
        .screenset(&ScreensetRef::parse(name))
        .filter(|set| holds(&set.name).is_some())
        .map(|set| set.name.clone())
        .ok_or_else(|| {
            let there: Vec<&str> = shown_here(workspace).map(|set| set.name.as_str()).collect();
            format!("there's no view called {name}: {}", there.join(", "))
        })
}

/// `pack` or `pack/theme`.
fn theme_named(name: &str) -> ThemeChoice {
    let (pack, theme) = name
        .split_once('/')
        .map_or((name, None), |(pack, theme)| (pack, Some(theme.to_owned())));
    ThemeChoice { pack: pack.into(), theme }
}

/// The song's tracks with only `named` shown, in the arrangement and the
/// mixer both, and every folder open.
fn only(project: &ProjectState, named: &[TrackNamed]) -> Result<track::TrackView, String> {
    let all = project.tracks.all();
    let shown = named
        .iter()
        .map(|named| {
            let found = match named {
                TrackNamed::Id(id) => all.iter().find(|track| track.id.0 == *id),
                TrackNamed::Name(name) => all.iter().find(|track| track.name.trim().eq_ignore_ascii_case(name.trim())),
            };
            found.map(|track| track.id).ok_or_else(|| format!("the song has no track {named}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if shown.is_empty() {
        return Err("name at least one track to look at".into());
    }
    Ok(track::TrackView {
        tracks: all.iter().map(|track| track.id).collect(),
        arrangement: shown.clone(),
        mixer: shown,
        ..track::TrackView::default()
    })
}

/// What a window shows of its own, as it was before a look was framed: put
/// back when this goes, however the look ended.
pub(crate) struct AsItWas {
    studio: Rc<RefCell<Studio>>,
    kept: Option<(timeline::View, Workspace)>,
}

impl AsItWas {
    pub(crate) fn of(studio: &Rc<RefCell<Studio>>) -> AsItWas {
        let kept = {
            let studio = studio.borrow();
            Some((studio.timeline().view.clone(), studio.workspace().clone()))
        };
        AsItWas {
            studio: studio.clone(),
            kept,
        }
    }
}

impl Drop for AsItWas {
    fn drop(&mut self) {
        if let (Some((view, workspace)), Ok(mut studio)) = (self.kept.take(), self.studio.try_borrow_mut()) {
            studio.show_as(view, workspace);
        }
    }
}

impl Found {
    /// The theme and the tracks, on the copy `screen`: what's laid out
    /// again before a span is fitted to it.
    pub(crate) fn dress(&self, screen: &Screen) -> Result<(), String> {
        if let Some(theme) = self.theme.clone() {
            screen
                .run_request(WorkspaceAction::SetTheme { theme: Some(theme) }.into())
                .map_err(|why| why.to_string())?;
            // A pack that can't be read is the window's line, and here a refusal.
            if let Some(why) = screen.refused.peek().clone().filter(|said| said.starts_with("the theme: ")) {
                return Err(why);
            }
        }
        if let Some(layout) = self.tracks.clone() {
            screen
                .run_request(TimelineAction::ApplyTrackView { layout: Some(layout) }.into())
                .map_err(|why| why.to_string())?;
        }
        Ok(())
    }

    /// The span across the lanes and the tracks asked for down them, by
    /// what the arrangement of the copy `screen` last published.
    pub(crate) fn frame(&self, screen: &Screen) -> Result<(), String> {
        if self.span.is_none() && self.tracks.is_none() {
            return Ok(());
        }
        let now = Framed::of(&screen.studio().borrow().timeline().view);
        let lanes = screen.geometry.borrow().as_ref().and_then(|geometry| Lanes::of(geometry, now.rows));
        let Some(lanes) = lanes else {
            // A mixer alone has no lanes: its strips are the tracks asked for.
            return if self.span.is_none() {
                Ok(())
            } else {
                Err("the arrangement drew no lanes to frame".into())
            };
        };
        let rows = self.tracks.as_ref().and_then(|view| lanes.span(Some(&view.arrangement)));
        for action in fit(now, &lanes, self.span, rows).actions(&now) {
            screen.run_request(action.into()).map_err(|why| why.to_string())?;
        }
        Ok(())
    }
}

fn shown_here(workspace: &Workspace) -> impl Iterator<Item = &workspace::Screenset> {
    workspace.screensets().iter().filter(|set| holds(&set.name).is_some())
}

/// What there is to look at: each view with its number key, its panels and
/// what of it can be framed, and the theme packs in `themes` beside the
/// app's own.
pub(crate) fn views(workspace: &Workspace, themes: Option<&Path>) -> Value {
    let views: Vec<Value> = shown_here(workspace)
        .filter_map(|set| {
            let (_, holds) = LAYOUTS.iter().find(|(name, _)| name.eq_ignore_ascii_case(set.name.trim()))?;
            let panels: Vec<&str> = std::iter::once(holds.centre)
                .chain(holds.under.map(|(kind, _)| kind))
                .chain(holds.beside.map(|(kind, _)| kind))
                .collect();
            let (span, mixer) = (panels.contains(&"arrangement"), panels.contains(&"mixer"));
            Some(json!({ "view": set.name, "slot": set.slot, "panels": panels, "span": span, "tracks": span || mixer }))
        })
        .collect();
    let mut packs: Vec<String> = themes
        .and_then(|folder| std::fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()).filter(|path| path.is_dir()))
        .filter_map(|folder| theme::pack::Pack::open(&folder).ok())
        .flat_map(|pack| {
            let name = pack.name;
            pack.themes.into_iter().map(move |theme| format!("{name}/{}", theme.name))
        })
        .collect();
    packs.sort();
    packs.insert(0, "fts".into());
    json!({ "views": views, "themes": packs })
}

/// What's drawn at `at` (the picture's points), the topmost first: each
/// thing by its anchor (its kind, its id, what it says of itself), and
/// where that is in the song (`seconds`, `bar`) where the arrangement's
/// lanes or its ruler are there.
pub(crate) fn under(
    tree: &headless_window::Tree,
    geometry: Option<&tool::Geometry>,
    tempo: &tempo_map::TempoMap,
    (x, y): (f64, f64),
) -> Value {
    let holds_it = |(left, top, width, height): (f32, f32, f32, f32)| {
        let (left, top) = (f64::from(left), f64::from(top));
        x >= left && y >= top && x < left + f64::from(width) && y < top + f64::from(height)
    };
    let things: Vec<Value> = tree
        .elements
        .iter()
        .rev()
        .filter(|element| element.attr("data-anchor").is_some() && holds_it(element.shown))
        .map(|element| {
            let fields: serde_json::Map<String, Value> = element
                .attrs
                .iter()
                .filter_map(|(name, value)| Some((name.strip_prefix("data-")?.to_owned(), json!(value))))
                .collect();
            Value::Object(fields)
        })
        .collect();
    let lanes = tree
        .elements
        .iter()
        .find(|element| element.attr("data-geometry") == Some("arrangement") || element.attr("data-lanes") == Some("origin"));
    let seconds = lanes.zip(geometry).and_then(|(lanes, geometry)| {
        let (left, _, width, _) = lanes.rect;
        let across = x - f64::from(left);
        let on_them = across >= 0.0
            && across < f64::from(width)
            && things
                .iter()
                .any(|thing| matches!(thing["anchor"].as_str(), Some("lane" | "ruler" | "item")));
        on_them
            .then(|| geometry.to_unit(tool::Along::X, "seconds", across + geometry.visible.x))
            .flatten()
    });
    let bar = seconds.map(|at| timeline_view_model::song_lanes::bar_at(tempo, at));
    json!({
        "at": [x, y],
        "things": things,
        "seconds": seconds,
        "bar": bar.map(|(bar, beat, _)| json!({ "bar": bar, "beat": beat })),
    })
}
