//! `studio import-setlist <setlist note> <folder> [--id <id>] [--charts]
//! [--show <show.rpp>] [--lighting <lighting data> --venue <venue> [--lighting-set <set>]] [--replace]`:
//! a setlist kept in a vault (a setlist note, each song's folder with its
//! `.rpp`, `.kf` and `.lrc`) made Studio's own in `<folder>`, which is all
//! that's written:
//!
//! ```text
//! <folder>/Songs/<title>/<title>.session   the song's session (its .rpp imported; media played where it is)
//! <folder>/Songs/<title>/<title>.song      the song (the library's file)
//! <folder>/Setlists/<id>.setlist           the setlist: a section a set, an entry a song
//! ```
//!
//! Each song is the first of these that it has:
//!
//! - **A part of the show** (`--show`: one REAPER project holding the
//!   whole set): the stretch from the marker named for it to the next
//!   `SONG END`. The show is organised once, a light show of a song laid
//!   into it where the song is, then each song cut from it into a session
//!   of its own from its own zero (`setlist_import::show::cut`, old
//!   Studio's split); the entry names that song. With `--one-session` the
//!   show is kept as one session and the entry names its part.
//! - **A light show** (`--lighting`: old Studio's show data, `songs/<set>/<song>.json[.zz]`
//!   with its audio plan `<song>.audio.json`): a session of its own made by
//!   `show-import` (its lighting tracks and scenes, its clock as the tempo
//!   map, its sections, the venue's patch and the show library), with a
//!   Reference track playing the recording in the song's folder (`Media/`)
//!   where the show's clock has it.
//! - **A `.rpp` in its folder**: a session of its own.
//!
//! Every session written has its sections coloured by kind
//! (`setlist_import::sections`), as old Studio coloured them on opening:
//! the REAPER projects carry no region colours.
//!
//! The vault is only read. Run again, it writes the same files again, but
//! never over what's been worked on: a session that says anything else by
//! now, a song's details in the library and the setlist itself are kept as
//! they are, and said to be, unless `--replace`. `--charts` lays each song's `.kf`
//! (with its `.lrc`) into its session as the chart lane and the Music Stand
//! read it; not into a show (one chart a session). Then:
//! `STUDIO_SONGS=<folder>/Songs STUDIO_SETLISTS=<folder>/Setlists studio --setlist <id>`.

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use setlist::{SetlistAction, SetlistId, SetlistStore as _};
use setlist_import::{chart, plan, sections, session, show, vault};
use studio_engine::Engine;

/// What the command was asked.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Options {
    pub note: PathBuf,
    pub to: PathBuf,
    pub id: Option<String>,
    pub charts: bool,
    /// The whole set as one REAPER project.
    pub show: Option<PathBuf>,
    /// Old Studio's lighting data (`songs/`, `library/`, `venues/`, `profiles/`, `fixtures/`).
    pub lighting: Option<PathBuf>,
    pub venue: Option<String>,
    /// The set's name in the lighting data (`songs/<set>/`); default the setlist's id.
    pub lighting_set: Option<String>,
    /// The show kept as one session, each song a stretch of it, instead of
    /// a session a song (old Studio's split, the default).
    pub one_session: bool,
    /// What's there already is made again from the vault, edits and all.
    pub replace: bool,
}

impl Options {
    /// `<setlist note> <folder> [--id <id>] [--charts] [--show <rpp>] [--lighting <dir> --venue <name> [--lighting-set <set>]] [--replace]`.
    ///
    /// # Errors
    ///
    /// What's missing or not understood, with the usage.
    pub fn parse(args: &[String]) -> Result<Options, String> {
        const USAGE: &str = "studio import-setlist <setlist note .md> <folder> [--id <setlist id>] [--charts] [--show <show.rpp>] [--lighting <lighting data> --venue <venue> [--lighting-set <set>]] [--one-session] [--replace]";
        let mut options = Options::default();
        let mut paths = Vec::new();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().cloned().ok_or(USAGE);
            match arg.as_str() {
                "--id" => options.id = Some(value()?),
                "--charts" => options.charts = true,
                "--one-session" => options.one_session = true,
                "--replace" => options.replace = true,
                "--show" => options.show = Some(PathBuf::from(value()?)),
                "--lighting" => options.lighting = Some(PathBuf::from(value()?)),
                "--venue" => options.venue = Some(value()?),
                "--lighting-set" => options.lighting_set = Some(value()?),
                flag if flag.starts_with("--") => return Err(format!("{flag}? {USAGE}")),
                path => paths.push(PathBuf::from(path)),
            }
        }
        if options.lighting.is_some() != options.venue.is_some() {
            return Err(format!("--lighting and --venue go together: {USAGE}"));
        }
        [options.note, options.to] = <[PathBuf; 2]>::try_from(paths).map_err(|_| USAGE.to_owned())?;
        Ok(options)
    }
}

/// The vault a setlist note is in: the folder above its own (`<vault>/Setlists/<note>.md`).
fn vault_of(note: &Path) -> PathBuf {
    note.parent()
        .and_then(Path::parent)
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The song's REAPER project: `<title>.rpp` in its folder, any case, else the only `.rpp` there.
fn rpp_in(folder: &Path, title: &str) -> Option<PathBuf> {
    let rpps: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rpp")))
        .collect();
    rpps.iter()
        .find(|path| path.file_stem().is_some_and(|stem| stem.to_string_lossy() == title))
        .cloned()
        .or_else(|| (rpps.len() == 1).then(|| rpps[0].clone()))
}

/// A file beside the song with `extension`, named for the song or alone there.
fn beside(folder: &Path, title: &str, extension: &str) -> Option<PathBuf> {
    let named = folder.join(format!("{title}.{extension}"));
    named.exists().then_some(named)
}

/// A song's light show in old Studio's data: its song file's text (packed
/// or not) and its audio plan, when it has both.
fn light_show(data: &Path, set: &str, song: &str) -> Option<(String, show_import::AudioPlan)> {
    let songs = data.join("songs").join(set);
    let plain = songs.join(format!("{song}.json"));
    let text = if plain.is_file() {
        std::fs::read_to_string(&plain).ok()?
    } else {
        let packed = std::fs::read(songs.join(format!("{song}.json.zz"))).ok()?;
        let mut text = String::new();
        flate2::read::ZlibDecoder::new(packed.as_slice()).read_to_string(&mut text).ok()?;
        text
    };
    let plan = serde_json::from_str(&std::fs::read_to_string(songs.join(format!("{song}.audio.json"))).ok()?).ok()?;
    Some((text, plan))
}

/// Write a song's session in its folder. One that's there and says anything
/// else is left as it is unless `replace`: what's been done to it since,
/// here or on another computer, may be nowhere else.
pub(crate) fn write_session(
    songs: &Path,
    folder: &str,
    project: &project::ProjectState,
    replace: bool,
    report: &mut String,
) -> Result<(), String> {
    let named = folder;
    let folder = songs.join(named);
    let file = folder.join(format!("{named}.session"));
    let text = session_text::to_text(project);
    let failed = |why: std::io::Error| format!("{}: {why}", file.display());
    let there = match std::fs::read(&file) {
        Ok(there) => Some(there),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => None,
        Err(why) => return Err(failed(why)),
    };
    if there.is_some_and(|there| there != text.as_bytes()) && !replace {
        let _ = writeln!(
            report,
            "  KEPT as it is: {} isn't what the vault makes (worked on since, or the vault has changed); --replace makes it again",
            file.display()
        );
        return Ok(());
    }
    std::fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    std::fs::write(&file, text).map_err(failed)?;
    let _ = writeln!(report, "  written: {}", file.display());
    Ok(())
}

/// Whether the song in `folder` has its details in a file of its own.
fn has_details(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| entries.flatten().any(|entry| entry.path().extension().is_some_and(|e| e == "song")))
}

/// The recording in a song's folder: the first `.ogg`, `.wav` or `.flac` in its `Media/`.
fn recording_in(folder: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder.join("Media"))
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| ["ogg", "wav", "flac"].iter().any(|x| e.eq_ignore_ascii_case(x)))
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

/// A song's light show made its session (show-import), its recording on a
/// Reference track where the show's clock has it. The report's lines too.
fn lit_session(
    data: &Path,
    venue: &str,
    set: &str,
    text: &str,
    plan: &show_import::AudioPlan,
    recording: Option<&Path>,
) -> Result<(project::ProjectState, Vec<String>), String> {
    let library = std::fs::read_to_string(data.join("library").join(format!("{set}.json"))).ok();
    let mut fixtures = light_fixture::Library::load_dir(data.join("fixtures"));
    fixtures.load_aliases(data.join("gdtf/aliases.json"));
    let imported = show_import::import(&show_import::Sources {
        song: text,
        plan,
        set_library: library.as_deref(),
        venue: &data.join("venues").join(venue),
        profile: &data.join("profiles/ignition.ig-profile"),
        fixtures: &fixtures,
    })
    .map_err(|why| format!("the light show: {why}"))?;
    let mut lines = vec![format!("  lighting: {:?}", imported.translation.counts)];
    lines.extend(
        imported
            .translation
            .not_carried
            .iter()
            .map(|n| format!("  lighting not carried: {}: {}", n.what, n.why)),
    );
    let mut project = imported.project;
    if let Some(recording) = recording {
        let track = track::TrackId(project.tracks.all().iter().map(|t| t.id.0).max().unwrap_or(0) + 1);
        let item = item::ItemId(project.items.all().iter().map(|i| i.id.0).max().unwrap_or(0) + 1);
        let audio = audio_item::AudioItem::new(recording.to_string_lossy()).item(item, track, imported.audio_start, plan.seconds);
        project = project
            .apply_all(&[
                project::ProjectAction::Track(track::TrackAction::AddTrack {
                    track: track::Track::new(track, "Reference"),
                }),
                project::ProjectAction::Item(item::ItemAction::AddItem { item: audio }),
            ])
            .map_err(|why| format!("the recording: {why}"))?;
        lines.push(format!(
            "  recording: {} from {:.3} s, {:.1} s long",
            recording.display(),
            imported.audio_start,
            plan.seconds
        ));
    } else {
        lines.push("  recording: none in the song's Media folder (the show plays to its clock alone)".into());
    }
    Ok((project, lines))
}

/// The show organised as old Studio prepared a show it split into songs
/// (`engine-project/src/show.rs` `show_model`: `Prepare::for_song`, organize
/// on, once, on the whole show; each song then cut from it with every
/// track): the golden template's prepare (`golden_template::prepare`: its
/// tracks filed into the template's group folders and buses, the guide,
/// the template's top-level order), then every track with no colour given
/// its name's colour by the template's rules (`track_colours::colour_of`,
/// old `apply_colors`: a track by its group). Nothing is listened to (the
/// show's media isn't decoded here): the steps that set levels by ear set
/// none. With what it noted.
///
/// # Errors
///
/// The template doesn't read, or the prepare's actions don't apply.
pub fn organised(project: &project::ProjectState) -> Result<(project::ProjectState, Vec<String>), String> {
    struct Deaf;
    impl golden_template::prepare::Heard for Deaf {
        fn item(&self, _: item::ItemId) -> Option<golden_template::prepare::ItemAudio> {
            None
        }
    }
    let golden = golden_template::golden();
    let mut next = project
        .tracks
        .all()
        .iter()
        .map(|t| t.id.0)
        .chain(project.items.all().iter().map(|i| i.id.0))
        .chain(project.routing.sends().iter().map(|s| s.id.0))
        .max()
        .unwrap_or(0)
        + 1_000_000;
    let mut fresh = move || {
        next += 1;
        next
    };
    let prepared = golden_template::prepare::prepare(project, &golden, &Deaf, &mut fresh).map_err(|why| why.to_string())?;
    let filed = project.apply_all(&prepared.actions).map_err(|why| why.to_string())?;
    let template = golden.template().map_err(|why| format!("the golden template: {why:?}"))?;
    let colours: Vec<project::ProjectAction> = filed
        .tracks
        .all()
        .iter()
        .filter(|track| filed.mixer.look(track.id).color.is_none())
        .filter_map(|track| {
            let color = track_colours::colour_of(&template, &track.name)?;
            Some(project::ProjectAction::Mixer(mixer::MixerAction::SetColor {
                id: track.id,
                color: Some(color),
            }))
        })
        .collect();
    let coloured = filed.apply_all(&colours).map_err(|why| why.to_string())?;
    Ok((coloured, prepared.notes))
}

/// Import as `options` says, through `engine`'s setlist store (it writes
/// the songs' and the setlist's files). Gives the report, a line a thing.
///
/// # Errors
///
/// The note doesn't read, a file can't be written, or the store refuses.
pub fn run(engine: &Engine, config: &studio_config::Config, options: &Options) -> Result<String, String> {
    let text = std::fs::read_to_string(&options.note).map_err(|why| format!("{}: {why}", options.note.display()))?;
    let note = vault::read(&text).map_err(|why| format!("{}: {why}", options.note.display()))?;
    let vault = vault_of(&options.note);
    let id = SetlistId(
        options
            .id
            .clone()
            .unwrap_or_else(|| song::SongId::from_title(&note.title).map_or_else(|| "setlist".into(), |id| id.0)),
    );
    let songs_root = options.to.join("Songs");
    let setlists_root = options.to.join("Setlists");
    for folder in [&songs_root, &setlists_root] {
        std::fs::create_dir_all(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    }
    engine.open_library(&studio_config::Config {
        songs: songs_root.clone(),
        setlists: setlists_root.clone(),
        ..config.clone()
    });
    let store = engine.setlist_store().ok_or("the setlist store didn't open")?;
    let mut report = String::new();
    let _ = writeln!(
        report,
        "{} ({}): {} songs in {} sets, from {}",
        note.title,
        id.0,
        note.songs().count(),
        note.sets.len(),
        vault.display()
    );
    // The show, when the set is one project: imported once, written once.
    let mut show = match &options.show {
        None => None,
        Some(rpp) => {
            let text = std::fs::read_to_string(rpp).map_err(|why| format!("{}: {why}", rpp.display()))?;
            let folder = rpp.parent().unwrap_or(Path::new("."));
            let imported =
                session::from_rpp_finding(&text, folder, &|path| path.exists()).map_err(|why| format!("{}: {why}", rpp.display()))?;
            let title = rpp
                .file_stem()
                .map_or_else(|| "Show".into(), |stem| stem.to_string_lossy().into_owned());
            let mut song = song::Song::titled(&title);
            song.colour = Some(song::title_colour(&title));
            let planned = plan::Planned {
                song,
                folder: plan::folder_name(&title),
                has_session: true,
            };
            let (f, s) = (imported.file, imported.session);
            let missing = imported
                .project
                .items
                .all()
                .iter()
                .filter(|item| format!("{:?}", item.data).contains("/Users/"))
                .count();
            let _ = writeln!(report, "\nthe show: {} (one session, a song a part of it)", rpp.display());
            let _ = writeln!(
                report,
                "  in the file / in the session: tracks {}/{}, items {}/{}, tempo points {}/{}, markers {}/{}, regions {}/{}, effects {}/{}",
                f.tracks,
                s.tracks,
                f.items,
                s.items,
                f.tempo_points,
                s.tempo_points,
                f.markers,
                s.markers,
                f.regions,
                s.regions,
                f.effects,
                s.effects
            );
            let _ = writeln!(report, "  media not found on this machine: {missing} items");
            let mut kinds: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            for note in &imported.not_carried {
                *kinds
                    .entry(
                        format!("{:?}", note.what)
                            .split([' ', '{', '('])
                            .next()
                            .unwrap_or_default()
                            .to_owned(),
                    )
                    .or_default() += 1;
            }
            for (kind, count) in kinds {
                let _ = writeln!(report, "  not carried: {kind} x{count}");
            }
            // Its sections: the set's section cards, as old Studio read them.
            let (project, carded) = show::with_cards(&imported.project, &show::cards(&text));
            let _ = writeln!(report, "  sections: {carded} section cards made the show's sections");
            for line in show::track_look_notes(&text) {
                let _ = writeln!(report, "  {line}");
            }
            // Organised as old Studio prepared a show on open: once, the whole show.
            let before = project.tracks.all().len();
            let (project, notes) = organised(&project)?;
            let folders = project
                .tracks
                .all()
                .iter()
                .filter(|t| project.tracks.all().iter().any(|c| c.parent == Some(t.id)))
                .count();
            let coloured = project
                .tracks
                .all()
                .iter()
                .filter(|t| project.mixer.look(t.id).color.is_some())
                .count();
            let _ = writeln!(
                report,
                "  organised (the golden template's prepare, nothing listened to): tracks {before} -> {}, {folders} folders, {coloured} coloured",
                project.tracks.all().len()
            );
            for note in notes {
                let _ = writeln!(report, "    {note}");
            }
            Some((planned, project))
        }
    };
    let lighting_set = options.lighting_set.clone().unwrap_or_else(|| id.0.clone());
    let lit = |line: &vault::Line| {
        let data = options.lighting.as_deref()?;
        light_show(data, &lighting_set, &song::SongId::from_title(&line.title)?.0)
    };
    let shapes: Vec<plan::Shape> = note
        .songs()
        .map(|line| {
            let part = show.as_ref().and_then(|(_, project)| show::part_of(project, &line.title));
            plan::Shape::of(
                part,
                lit(line).is_some() || rpp_in(&vault.join(&line.folder), &line.title).is_some(),
            )
        })
        .collect();
    // Each light show of a song of the show laid into it first, so every
    // song is cut from the same show.
    if let Some((_, show_project)) = show.as_mut() {
        for (line, shape) in note.songs().zip(&shapes) {
            let (plan::Shape::PartOf(part), Some((text, audio_plan))) = (shape, lit(line)) else {
                continue;
            };
            let from = vault.join(&line.folder);
            let _ = writeln!(
                report,
                "\n{}: a light show besides ({}/{}): laid into the show at {:.3} s",
                line.title,
                lighting_set,
                song::SongId::from_title(&line.title).map(|s| s.0).unwrap_or_default(),
                part.start
            );
            let (own, lines) = lit_session(
                options.lighting.as_deref().unwrap_or(Path::new(".")),
                options.venue.as_deref().unwrap_or_default(),
                &lighting_set,
                &text,
                &audio_plan,
                recording_in(&from).as_deref(),
            )?;
            for line in lines {
                let _ = writeln!(report, "{line}");
            }
            let laid = show::lay_in(show_project, &own, part.start).map_err(|why| format!("{}: {why}", line.title))?;
            let _ = writeln!(
                report,
                "  laid: tracks {} ({}), items {}, sections {} (in place of the show's {} there), markers {}, lighting {}; the two clocks at most {:.6} s apart",
                laid.tracks.len(),
                laid.tracks.join(", "),
                laid.items,
                laid.regions,
                laid.replaced,
                laid.markers,
                if laid.lighting {
                    "fixtures, patch and show library"
                } else {
                    "none"
                },
                laid.tempo_apart
            );
            let _ = writeln!(report, "  left: {} (its audio is the show's own there)", laid.left.join(", "));
            *show_project = laid.project;
        }
    }
    // A session a song (old Studio's split), unless the show is kept whole.
    let split = show.is_some() && !options.one_session;
    let shaped = |shape: plan::Shape| {
        if split && matches!(shape, plan::Shape::PartOf(_)) {
            plan::Shape::Own
        } else {
            shape
        }
    };
    let (planned, library, setlist) =
        plan::plan_shaped(&note, &id, show.as_ref().filter(|_| !split).map(|(planned, _)| planned), &|line| {
            note.songs()
                .position(|other| std::ptr::eq(other, line))
                .map_or(plan::Shape::Nothing, |n| shaped(shapes[n]))
        });
    for ((line, planned), shape) in note.songs().zip(&planned).zip(&shapes) {
        let from = vault.join(&line.folder);
        let mut project = match (*shape, lit(line)) {
            (plan::Shape::Own, Some((text, audio_plan))) => {
                let _ = writeln!(
                    report,
                    "\n{} (a light show: {}/{})",
                    line.title,
                    lighting_set,
                    song::SongId::from_title(&line.title).map(|s| s.0).unwrap_or_default()
                );
                let (project, lines) = lit_session(
                    options.lighting.as_deref().unwrap_or(Path::new(".")),
                    options.venue.as_deref().unwrap_or_default(),
                    &lighting_set,
                    &text,
                    &audio_plan,
                    recording_in(&from).as_deref(),
                )?;
                for line in lines {
                    let _ = writeln!(report, "{line}");
                }
                project
            }
            (plan::Shape::Own, None) => {
                let rpp = rpp_in(&from, &line.title).ok_or("a song with a session has an .rpp")?;
                let rpp_text = std::fs::read_to_string(&rpp).map_err(|why| format!("{}: {why}", rpp.display()))?;
                let imported = session::from_rpp(&rpp_text, &from).map_err(|why| format!("{}: {why}", rpp.display()))?;
                let _ = writeln!(report, "\n{} ({})", line.title, rpp.display());
                let (f, s) = (imported.file, imported.session);
                let _ = writeln!(
                    report,
                    "  in the file / in the session: tracks {}/{}, items {}/{}, tempo points {}/{}, markers {}/{}, regions {}/{}, effects {}/{}",
                    f.tracks,
                    s.tracks,
                    f.items,
                    s.items,
                    f.tempo_points,
                    s.tempo_points,
                    f.markers,
                    s.markers,
                    f.regions,
                    s.regions,
                    f.effects,
                    s.effects
                );
                for note in &imported.not_carried {
                    let _ = writeln!(report, "  not carried: {note:?}");
                }
                imported.project
            }
            (plan::Shape::PartOf(part), _) => {
                let Some((_, show_project)) = show.as_ref().filter(|_| split) else {
                    let _ = writeln!(
                        report,
                        "\n{}: part of the show, {:.3} s to {:.3} s ({:.1} s)",
                        line.title,
                        part.start,
                        part.end,
                        part.end - part.start
                    );
                    if options.charts {
                        let _ = writeln!(
                            report,
                            "  chart: not laid (a show holds one chart: chart_apply keeps one chart a session)"
                        );
                    }
                    continue;
                };
                let cut = show::cut(show_project, part, &line.title);
                let at = |name: &str| {
                    cut.marks
                        .markers()
                        .iter()
                        .find(|m| m.name == name)
                        .map_or_else(|| "none".to_owned(), |m| format!("{:.3} s", m.at))
                };
                let _ = writeln!(
                    report,
                    "\n{}: cut from the show, {:.3} s to {:.3} s ({:.3} s): items {}, sections {}, markers {} (COUNT-IN {}, SONGSTART {}), tempo points {}",
                    line.title,
                    part.start,
                    part.end,
                    part.end - part.start,
                    cut.items.all().len(),
                    cut.marks.regions().len(),
                    cut.marks.markers().len(),
                    at("COUNT-IN"),
                    at("SONGSTART"),
                    cut.tempo.points().len() + 1
                );
                cut
            }
            (plan::Shape::Nothing, _) => {
                let _ = writeln!(
                    report,
                    "\n{}: no session (no light show, no part of the show, no .rpp in {}): in the setlist, shown as not here",
                    line.title,
                    from.display()
                );
                continue;
            }
        };
        if options.charts {
            match beside(&from, &line.title, "kf") {
                None => {
                    let _ = writeln!(report, "  chart: none beside it");
                }
                Some(kf) => {
                    let kf_text = std::fs::read_to_string(&kf).map_err(|why| format!("{}: {why}", kf.display()))?;
                    let lrc = beside(&from, &line.title, "lrc").and_then(|lrc| std::fs::read_to_string(lrc).ok());
                    match chart::lay(&project, &kf_text, lrc.as_deref(), &line.title) {
                        Ok(charted) => {
                            let _ = writeln!(
                                report,
                                "  chart: {} laid{}",
                                kf.display(),
                                if lrc.is_some() { ", with its lyrics" } else { "" }
                            );
                            let _ = writeln!(
                                report,
                                "    bar 1 at {:.3} s (the session's SONGSTART: {}); tempo {} (the session's {})",
                                charted.song_start.0,
                                charted.song_start.1.map_or_else(|| "none".into(), |at| format!("{at:.3} s")),
                                charted.tempo.0,
                                charted.tempo.1
                            );
                            for lined in &charted.sections {
                                let _ = writeln!(
                                    report,
                                    "    {:<10} {:>8.3} s   {}",
                                    lined.chart,
                                    lined.chart_start,
                                    lined.session.as_ref().map_or_else(
                                        || "(no session region there)".into(),
                                        |(name, at)| format!("session: {name} at {at:.3} s, off by {:+.3} s", lined.chart_start - at)
                                    )
                                );
                            }
                            if let Some(worst) = charted.worst() {
                                let _ = writeln!(report, "    sections line up within {worst:.3} s");
                            }
                            // At the top, under the Guide family (the template's order): seen on every song.
                            project = chart::chart_at_the_top(&charted.project);
                        }
                        Err(why) => {
                            let _ = writeln!(report, "  chart: {} NOT laid: {why}", kf.display());
                        }
                    }
                }
            }
        }
        let (project, coloured) = sections::coloured(&project);
        let _ = writeln!(report, "  sections coloured by kind: {coloured}");
        write_session(&songs_root, &planned.folder, &project, options.replace, &mut report)?;
    }
    // The show, written once every song of it is laid in.
    if let Some((planned, project)) = show.as_ref().filter(|_| !split) {
        let (project, coloured) = sections::coloured(project);
        let _ = writeln!(report, "\nthe show's sections coloured by kind: {coloured}");
        write_session(&songs_root, &planned.folder, &project, options.replace, &mut report)?;
    }
    let here = store.library();
    for action in library {
        // Its details may have been changed since: kept, but for a session
        // it hadn't yet.
        let action = match action {
            song::LibraryAction::PutSong { song, folder } => {
                let kept = here
                    .get(&song.id)
                    .filter(|there| !options.replace && has_details(&songs_root.join(there.folder.as_str())));
                match kept {
                    Some(there) if there.song.session.is_some() || song.session.is_none() => {
                        if there.song != song {
                            let _ = writeln!(report, "\n{}: its details KEPT as they are", there.song.title);
                        }
                        continue;
                    }
                    Some(there) => song::LibraryAction::PutSong {
                        song: song::Song {
                            session: song.session,
                            ..there.song.clone()
                        },
                        folder,
                    },
                    None => song::LibraryAction::PutSong { song, folder },
                }
            }
            other => other,
        };
        store.change_library(action).map_err(|why| format!("the library: {why}"))?;
    }
    let there = store.setlists().get(&id).is_some();
    if there && !options.replace {
        let _ = writeln!(
            report,
            "\nsetlist {} KEPT as it is in {} (--replace makes it again from the note)",
            id.0,
            setlists_root.display()
        );
    } else {
        if there {
            store
                .execute(SetlistAction::DeleteSetlist { setlist: id.clone() })
                .map_err(|why| format!("the setlist: {why}"))?;
        }
        for action in setlist {
            store.execute(action).map_err(|why| format!("the setlist: {why}"))?;
        }
        let _ = writeln!(report, "\nsetlist {} written in {}", id.0, setlists_root.display());
    }
    for problem in store.problems() {
        let _ = writeln!(
            report,
            "  problem: {}:{}:{}: {}",
            problem.path, problem.line, problem.column, problem.why
        );
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn the_command_takes_a_note_a_folder_an_id_and_charts() {
        let options = Options::parse(&args("vault/Setlists/set.md out --id set --charts")).unwrap();
        assert_eq!(
            options,
            Options {
                note: "vault/Setlists/set.md".into(),
                to: "out".into(),
                id: Some("set".into()),
                charts: true,
                ..Options::default()
            }
        );
        assert_eq!(vault_of(&options.note), PathBuf::from("vault"));
    }

    #[test]
    fn the_command_refuses_what_it_doesnt_know_and_a_missing_folder() {
        assert!(Options::parse(&args("set.md")).is_err());
        assert!(Options::parse(&args("set.md out --loud")).unwrap_err().starts_with("--loud?"));
        assert!(
            Options::parse(&args("set.md out --lighting data")).is_err(),
            "a venue with the lighting"
        );
        let lit = Options::parse(&args("set.md out --show show.rpp --lighting data --venue room --lighting-set jt")).unwrap();
        assert_eq!(
            (lit.show, lit.lighting, lit.venue.as_deref(), lit.lighting_set.as_deref()),
            (Some("show.rpp".into()), Some("data".into()), Some("room"), Some("jt"))
        );
        assert!(!lit.one_session, "a show is split into a session a song unless asked");
        assert!(
            Options::parse(&args("set.md out --show show.rpp --one-session"))
                .unwrap()
                .one_session
        );
    }
}
