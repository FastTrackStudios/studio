//! The **surface** panel: a screen surface (`screen_surface`) in a dock
//! pane, reading this window's state and running its presses as the named
//! actions they are. Which surface: the built-in Lighting one, else a
//! `.styx` file named by `STUDIO_SURFACE` (read again when it changes,
//! so a surface is edited live).

use std::collections::BTreeMap;

use dioxus::prelude::*;
use mixer::{Levels, StripId};
use playback::Live;
use screen_surface::{
    builtin,
    document::Surface,
    readings::{Reading, Readings, Record, Shared},
};
use setlist::EntryId;
use setlist_bar::model::{Outline, Set};
use stage_picture::StagePicture;
use time::Seconds;

use crate::screen::Screen;

/// What the window has now that a surface reads, gathered at the top.
pub struct Now<'a> {
    pub project: &'a project::ProjectState,
    pub set: &'a Set,
    pub outlines: &'a BTreeMap<EntryId, Outline>,
    /// Playing, looping, recording.
    pub transport: (bool, bool, bool),
    pub playhead: f64,
    pub levels: &'a [(StripId, Levels)],
    /// The desk, as lists ([`desk_lists`]).
    pub desk: &'a DeskLists,
    pub stage: Option<&'a StagePicture>,
    /// The cue taken by hand, by list and cue.
    pub hand: Option<(show::CueListId, show::CueId)>,
    /// The rig's groups as lit ([`group_list`]).
    pub groups: Shared,
    /// The time of day, as `21:40`.
    pub clock: String,
}

fn text(text: impl Into<String>) -> Reading {
    Reading::Text(text.into())
}

fn hex(rgb: u32) -> String {
    format!("#{:06x}", rgb & 0x00ff_ffff)
}

/// Every reading a surface may name ([`screen_surface::readings::PATHS`]), from `now`.
pub fn readings(now: &Now<'_>) -> Readings {
    let mut r = Readings::default();
    transport(&mut r, now);
    song(&mut r, now);
    lighting(&mut r, now);
    let master = now
        .levels
        .iter()
        .find(|(strip, _)| *strip == StripId::MASTER)
        .map_or(0.0, |(_, l)| f64::from(l.peak_left.max(l.peak_right)));
    r.set("level.master", Reading::Number(master.clamp(0.0, 1.0)));
    r.set("clock.time", text(now.clock.clone()));
    r
}

fn transport(r: &mut Readings, now: &Now<'_>) {
    let (playing, looping, recording) = now.transport;
    r.set("transport.playing", Reading::Bool(playing));
    r.set("transport.looping", Reading::Bool(looping));
    r.set("transport.recording", Reading::Bool(recording));
    r.set("transport.position", Reading::Number(now.playhead));
    let tempo = &now.project.tempo;
    let at = Seconds(now.playhead.max(0.0));
    let bar = tempo.bar_at(at);
    let signature = tempo.signature_at(at);
    r.set("transport.bar", Reading::Number(f64::from(bar.bar)));
    r.set("transport.beat", Reading::Number(f64::from(bar.beat)));
    r.set("transport.beat_fraction", Reading::Number(bar.fraction));
    r.set("transport.beats_in_bar", Reading::Number(f64::from(signature.numerator)));
    r.set(
        "transport.signature",
        text(format!("{}/{}", signature.numerator, signature.denominator)),
    );
    r.set("transport.tempo", Reading::Number(tempo.tempo_at(at)));
}

fn song(r: &mut Readings, now: &Now<'_>) {
    let set = now.set;
    let at = set
        .current
        .and_then(|current| set.songs.iter().position(|song| song.entry == current));
    let current = at.map(|at| &set.songs[at]);
    // The song as the bar shows it: a part of a show its own stretch.
    let part = current.and_then(|song| song.part.map(|part| (part, song.title.as_str())));
    let bar = setlist_bar::model::on_the_bar(now.project, part);
    let outline = setlist_bar::model::outline(&bar);
    // No set open: the session's own song region names it.
    let title = current.map(|song| song.title.clone()).unwrap_or_else(|| {
        bar.marks
            .regions()
            .iter()
            .find(|r| r.lane == Some(setlist_bar::model::SONG_LANE) && !r.name.is_empty())
            .map(|r| r.name.clone())
            .unwrap_or_default()
    });
    r.set("song.title", text(title));
    r.set(
        "song.next_title",
        text(
            at.and_then(|at| set.songs.get(at + 1))
                .map(|song| song.title.clone())
                .unwrap_or_default(),
        ),
    );
    r.set("song.number", Reading::Number(at.map_or(0.0, |at| (at + 1) as f64)));
    r.set("setlist.count", Reading::Number(set.songs.len() as f64));
    let playhead = now.playhead;
    let mut left_in_song = 0.0;
    if let Some(outline) = &outline {
        let length = outline.end - outline.start;
        left_in_song = (outline.end - playhead).clamp(0.0, length);
        r.set("song.start", Reading::Number(outline.start));
        r.set("song.length", Reading::Number(length));
        r.set(
            "song.progress",
            Reading::Number(((playhead - outline.start) / length).clamp(0.0, 1.0)),
        );
        r.set("song.remaining", Reading::Number(left_in_song));
        let here = outline.sections.iter().position(|s| playhead >= s.start && playhead < s.end);
        if let Some(section) = here.map(|here| &outline.sections[here]) {
            let length = (section.end - section.start).max(f64::EPSILON);
            r.set("section.name", text(section.name.clone()));
            r.set(
                "section.progress",
                Reading::Number(((playhead - section.start) / length).clamp(0.0, 1.0)),
            );
            r.set("section.remaining", Reading::Number((section.end - playhead).max(0.0)));
        }
        let next = here.map_or_else(
            || outline.sections.iter().find(|s| s.start > playhead),
            |here| outline.sections.get(here + 1),
        );
        r.set("section.next_name", text(next.map(|s| s.name.clone()).unwrap_or_default()));
    }
    let after: f64 = at.map_or(0.0, |at| {
        set.songs[at + 1..]
            .iter()
            .filter_map(|song| now.outlines.get(&song.entry))
            .map(|o| o.end - o.start)
            .sum()
    });
    r.set("setlist.remaining", Reading::Number(left_in_song + after));
    let songs = set
        .songs
        .iter()
        .map(|song| {
            Record::from([
                ("title".to_owned(), text(song.title.clone())),
                ("colour".to_owned(), Reading::Colour(hex(song.colour))),
                ("current".to_owned(), Reading::Bool(Some(song.entry) == set.current)),
                ("entry".to_owned(), Reading::Number(song.entry.0 as f64)),
            ])
        })
        .collect();
    r.set("setlist.songs", Reading::list(songs));
}

/// A colour of `[r, g, b]` floats, 0 to 255, as CSS.
fn css([red, green, blue]: [f64; 3]) -> String {
    let byte = |c: f64| c.round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", byte(red), byte(green), byte(blue))
}

/// What a set of fixtures looks like now: the mean of their colours as
/// lit (each at its level), and their mean level.
fn lit<'f>(fixtures: impl Iterator<Item = &'f stage_picture::StageFixture>) -> (String, f64) {
    let (mut sum, mut level, mut count) = ([0.0f64; 3], 0.0, 0.0);
    for fixture in fixtures {
        let at = f64::from(fixture.intensity.clamp(0.0, 1.0));
        for (total, c) in sum.iter_mut().zip(fixture.colour) {
            *total += f64::from(c) * at;
        }
        level += at;
        count += 1.0;
    }
    if count == 0.0 {
        return ("#000000".to_owned(), 0.0);
    }
    (css(sum.map(|total| total / count)), level / count)
}

/// The desk as a surface reads it: its columns and entries, and what's
/// held by hand. Made again only when the desk or what's live changes.
#[derive(Debug, Clone, PartialEq)]
pub struct DeskLists {
    pub columns: Shared,
    pub entries: Shared,
    pub by_hand: Vec<String>,
}

/// The desk `desk`, with `live`, as lists.
pub fn desk_lists(desk: &playback::Desk, live: &Live) -> DeskLists {
    let board = desk_view::model::board(desk, live);
    let mut columns = Vec::new();
    let mut entries = Vec::new();
    for column in &board.columns {
        columns.push(Record::from([
            ("column".to_owned(), Reading::Number(f64::from(column.id.0))),
            ("name".to_owned(), text(column.name.clone())),
            ("family".to_owned(), text(column.family.clone())),
            ("live".to_owned(), Reading::Bool(column.active)),
            ("whose".to_owned(), text(column.whose.clone())),
        ]));
        for entry in &column.entries {
            entries.push(Record::from([
                ("column".to_owned(), Reading::Number(f64::from(column.id.0))),
                ("entry".to_owned(), Reading::Number(f64::from(entry.id.0))),
                ("name".to_owned(), text(entry.name.clone())),
                ("plays".to_owned(), text(entry.plays.clone())),
                ("family".to_owned(), text(column.family.clone())),
                ("live".to_owned(), Reading::Bool(entry.live)),
                ("held".to_owned(), Reading::Bool(entry.held)),
                ("flash".to_owned(), Reading::Bool(entry.flash)),
            ]));
        }
    }
    let by_hand = board
        .columns
        .iter()
        .filter(|c| c.active && c.whose != "timeline")
        .flat_map(|c| c.entries.iter().filter(|e| e.live || e.held).map(|e| e.name.clone()))
        .collect();
    DeskLists {
        columns: columns.into(),
        entries: entries.into(),
        by_hand,
    }
}

/// The rig's groups as lit on `stage`.
pub fn group_list(groups: &[patch::Group], stage: Option<&StagePicture>) -> Shared {
    let fixtures: &[stage_picture::StageFixture] = stage.map_or(&[], |stage| &stage.fixtures);
    groups
        .iter()
        .map(|group| {
            let (colour, level) = lit(fixtures.iter().filter(|fixture| group.chans.contains(&fixture.chan)));
            Record::from([
                ("name".to_owned(), text(group.name.clone())),
                ("colour".to_owned(), Reading::Colour(colour)),
                ("level".to_owned(), Reading::Number(level)),
            ])
        })
        .collect::<Vec<_>>()
        .into()
}

fn lighting(r: &mut Readings, now: &Now<'_>) {
    let fixtures: &[stage_picture::StageFixture] = now.stage.map_or(&[], |stage| &stage.fixtures);
    let (colour, level) = lit(fixtures.iter());
    r.set("lighting.colour", Reading::Colour(colour));
    r.set("lighting.level", Reading::Number(level));
    r.set("lighting.groups", Reading::List(now.groups.clone()));
    let desk = now.desk;
    let hand_cue = now.hand.and_then(|(list, cue)| {
        now.project
            .show
            .lists
            .iter()
            .find(|l| l.id == list)?
            .cues
            .iter()
            .find(|c| c.id == cue)
            .map(|c| c.name.clone())
    });
    let cue = hand_cue.clone().unwrap_or_else(|| {
        if desk.by_hand.is_empty() {
            "Timeline".to_owned()
        } else {
            desk.by_hand.join(" + ")
        }
    });
    r.set("lighting.cue", text(cue));
    r.set("lighting.hand", Reading::Bool(hand_cue.is_some() || !desk.by_hand.is_empty()));
    r.set("lighting.columns", Reading::List(desk.columns.clone()));
    r.set("lighting.entries", Reading::List(desk.entries.clone()));
}

/// The time of day here, as `21:40`.
fn clock() -> String {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let seconds = libc::time_t::try_from(since).unwrap_or_default();
    let mut tm: libc::tm = libc::tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null_mut::<libc::c_char>(),
    };
    // SAFETY: localtime_r writes only into `tm`, which outlives the call.
    let local = unsafe { !libc::localtime_r(&raw const seconds, &raw mut tm).is_null() };
    if local {
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    } else {
        format!("{:02}:{:02}", since / 3600 % 24, since / 60 % 60)
    }
}

/// The surface shown: `STUDIO_SURFACE`'s file when it reads, else the
/// built-in Lighting surface.
fn surface_shown() -> (Surface, Option<String>) {
    let lighting = || Surface::parse(builtin::LIGHTING).expect("the built-in lighting surface reads (screen-surface's tests)");
    let Some(path) = std::env::var_os("STUDIO_SURFACE") else {
        return (lighting(), None);
    };
    match std::fs::read_to_string(&path)
        .map_err(|why| why.to_string())
        .and_then(|styx| Surface::parse(&styx).map_err(|why| why.to_string()))
    {
        Ok(surface) => (surface, None),
        Err(why) => (lighting(), Some(format!("{}: {why}", std::path::Path::new(&path).display()))),
    }
}

/// What the panel keeps between frames.
#[derive(Default)]
struct Cache {
    desk: Option<((playback::Desk, Live), DeskLists)>,
    groups: Option<(Option<StagePicture>, Shared)>,
}

/// The panel.
#[component]
pub fn SurfacePanel() -> Element {
    let screen: Screen = use_context();
    // Read again every frame the window redraws (the playhead moves it).
    let playhead = f64::from((screen.playhead)());
    let shown = use_signal(surface_shown);
    let (surface, unread) = shown();
    let project = screen.project.read();
    let set = screen.set.read();
    let outlines = screen.outlines.read();
    let levels = screen.levels.read();
    let stage = screen.stage.read();
    let transport = screen.transport.read();
    let live = screen.desk_live();
    // The desk's and the rig's lists kept from frame to frame, made again
    // only when what they're made of changes (a moving playhead doesn't).
    let cache = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(Cache::default())));
    let mut cache = cache.borrow_mut();
    let desk_now = (project.show.desk.clone(), live);
    if cache.desk.as_ref().is_none_or(|(made_of, _)| *made_of != desk_now) {
        let lists = desk_lists(&desk_now.0, &desk_now.1);
        cache.desk = Some((desk_now, lists));
    }
    if cache.groups.as_ref().is_none_or(|(made_of, _)| made_of.as_ref() != stage.as_ref()) {
        let venue = show_import::pairing::venue(&project);
        let groups = venue.as_ref().map_or(project.patch.groups(), |venue| venue.patch.groups());
        cache.groups = Some((stage.clone(), group_list(groups, stage.as_ref())));
    }
    let hand = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().engine().hand());
    let now = Now {
        project: &project,
        set: &set,
        outlines: &outlines,
        transport: (transport.playing, transport.looping, transport.recording),
        playhead,
        levels: &levels,
        desk: &cache.desk.as_ref().expect("made above").1,
        stage: stage.as_ref(),
        hand,
        groups: cache.groups.as_ref().expect("made above").1.clone(),
        clock: clock(),
    };
    let readings = readings(&now);
    let look = ::theme::current::use_look();
    let palette = screen_surface_view::Palette(
        look.colors()
            .into_iter()
            .map(|(token, colour)| (token.to_owned(), colour.css()))
            .collect(),
    );
    let running = screen.clone();
    let run = use_callback(move |call: action_call::Call| {
        let action = actions::Action::from_call(call).map_err(|why| why.to_string())?;
        running.run_request(action).map(drop).map_err(|why| why.to_string())
    });
    rsx! {
        div { style: "position:relative; width:100%; height:100%;",
            screen_surface_view::SurfaceView { surface, readings, palette, run }
            if let Some(why) = unread {
                div { "data-surface-unread": "true", style: "position:absolute; top:4px; left:4px; right:4px; padding:4px 8px; background:#3a1d1d; color:#ffb4a8; font-size:11px; border-radius:4px;", "{why}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(chan: u32, colour: [u8; 3], intensity: f32) -> stage_picture::StageFixture {
        stage_picture::StageFixture {
            chan,
            name: format!("{chan}"),
            x: 0.0,
            y: 0.0,
            kind: stage_picture::Kind::Wash,
            intensity,
            colour,
            pan: None,
            tilt: None,
            patched: true,
            cell: None,
        }
    }

    /// A group's swatch is its fixtures' colours as lit, averaged: two
    /// reds, one at full and one out, are a half red at half level.
    #[test]
    fn a_groups_swatch_is_its_fixtures_as_lit() {
        let fixtures = [fixture(1, [255, 0, 0], 1.0), fixture(2, [255, 0, 0], 0.0)];
        assert_eq!(lit(fixtures.iter()), ("#800000".to_owned(), 0.5));
        assert_eq!(lit([].iter()), ("#000000".to_owned(), 0.0));
    }

    #[test]
    fn the_readings_name_every_path_a_surface_may_read() {
        let project = project::ProjectState::default();
        let (set, outlines) = (Set::default(), BTreeMap::new());
        let desk = desk_lists(&project.show.desk, &Live::default());
        let now = Now {
            project: &project,
            set: &set,
            outlines: &outlines,
            transport: (true, false, false),
            playhead: 0.0,
            levels: &[],
            desk: &desk,
            stage: None,
            hand: None,
            groups: group_list(&[], None),
            clock: "21:40".into(),
        };
        let r = readings(&now);
        let missing: Vec<&str> = screen_surface::readings::PATHS
            .iter()
            .map(|(path, ..)| *path)
            // A song's and section's place are read only while there's a song.
            .filter(|path| !path.starts_with("song.") && !path.starts_with("section."))
            .filter(|path| r.get(path).is_none())
            .collect();
        assert_eq!(missing, Vec::<&str>::new());
        assert_eq!(r.get("transport.signature"), Some(&Reading::Text("4/4".into())));
    }
}
