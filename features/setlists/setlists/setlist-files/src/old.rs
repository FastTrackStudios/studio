//! Old Studio's setlist files (`<Set>.setlist`, one song a line, acts as
//! comments), read into a [`Setlist`]: the mapping that keeps them
//! loading. Ported from `apps/studio/src/setfile.rs` at `6985ad98f`, its
//! tests with it.
//!
//! ```text
//! # id: 8d1c0f8e-0c84-4c1b-9a51-6f0f3a8b2d10
//! # org: codywright
//! # JT's Senior Recital — split from show-v2.
//!
//! # Act I: “The Originals”
//! df5b7031-b10a-44db-ac67-45af7bdcb8d6  Cinematic Intro
//! ../Songs/drive-to-la@Live
//! = Amazing Grace
//! ```
//!
//! What each line becomes: an act's comment a [`Piece::Section`]; an id
//! line a song by that id (its title the hint); a path line the song whose
//! folder it is (found by the caller, relative to the songs' root), else a
//! song named by the folder (shown as not in the library); `= Title` the
//! song whose title it is, else one by the title's slug; `@Arrangement`
//! that arrangement. `# kind: studio` is a [`Kind::Studio`]. `# org:`
//! isn't kept: where a setlist is decides whose it is now. The file's
//! first comment lines (its head) become the setlist's notes.

use setlist::{Details, Entry, EntryId, Kind, Piece, Setlist, SetlistId, Transition};
use song::{SongId, slug};

/// A part of the set: its name (from the comment above it) and its song lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Act {
    pub name: Option<String>,
    pub songs: Vec<String>,
}

/// The set an old file plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OldFile {
    pub id: Option<String>,
    pub org: Option<String>,
    pub studio: bool,
    /// The comment lines before the first act or song.
    pub head: Vec<String>,
    pub acts: Vec<Act>,
}

/// What a song line names.
#[derive(Clone, Debug, PartialEq)]
pub enum Line<'a> {
    /// A session's id, and the title written beside it.
    Id { id: &'a str, hint: &'a str },
    /// A song with no session yet.
    Title(&'a str),
    /// A session folder by path, relative to the file or absolute.
    Path(&'a str),
}

/// A song line and the arrangement it plays (`…@Live`), when it names one.
pub fn arrangement(line: &str) -> (&str, Option<&str>) {
    match line.rsplit_once('@') {
        Some((song, name)) if !song.trim().is_empty() && !name.trim().is_empty() && !name.contains(['/', '\\']) => {
            (song.trim_end(), Some(name.trim()))
        }
        _ => (line, None),
    }
}

/// Read a song line (the arrangement it names, if any, left out).
pub fn song(line: &str) -> Line<'_> {
    let (line, _) = arrangement(line);
    if let Some(title) = line.strip_prefix('=').map(str::trim).filter(|t| !t.is_empty()) {
        return Line::Title(title);
    }
    let (first, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    if is_uuid(first) {
        return Line::Id {
            id: first,
            hint: rest.trim(),
        };
    }
    Line::Path(line)
}

/// `8-4-4-4-12` hex digits.
pub fn is_uuid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

fn is_slug(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether `text` is an old setlist file rather than this format's: this
/// format's first line that isn't blank or a `//` comment is `version …`.
pub fn is_old(text: &str) -> bool {
    !text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .is_some_and(|line| line.starts_with("version"))
}

/// Read an old setlist file.
pub fn parse(text: &str) -> OldFile {
    let mut out = OldFile::default();
    // The comment just above, until a blank line or a song.
    let mut comment: Option<String> = None;
    let mut in_head = true;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            comment = None;
            in_head = false;
            continue;
        }
        if let Some(c) = line.strip_prefix('#') {
            let c = c.trim();
            if let Some(id) = c.strip_prefix("id:").map(str::trim).filter(|i| is_uuid(i)) {
                out.id = Some(id.to_string());
                continue;
            }
            if let Some(org) = c.strip_prefix("org:").map(str::trim).filter(|o| is_slug(o)) {
                out.org = Some(org.to_string());
                continue;
            }
            if let Some(kind) = c.strip_prefix("kind:").map(|k| k.trim().to_ascii_lowercase()) {
                out.studio = matches!(kind.as_str(), "studio" | "project" | "record" | "album");
                continue;
            }
            if in_head && !c.is_empty() && !looks_like_path(c) {
                out.head.push(c.to_string());
            }
            // A commented-out song names nothing.
            comment = (!c.is_empty() && !looks_like_path(c)).then(|| act_name(c));
            continue;
        }
        in_head = false;
        let song = line.trim_end_matches('/').to_string();
        match comment.take() {
            Some(name) => out.acts.push(Act {
                name: Some(name),
                songs: vec![song],
            }),
            None => match out.acts.last_mut() {
                Some(act) => act.songs.push(song),
                None => out.acts.push(Act {
                    name: None,
                    songs: vec![song],
                }),
            },
        }
    }
    // A head comment that turned out to name the first act isn't the head.
    if let Some(first) = out.acts.first().and_then(|act| act.name.as_deref())
        && out.head.last().is_some_and(|last| act_name(last) == first)
    {
        out.head.pop();
    }
    out
}

/// `Act I: “The Originals”` → `Act I: The Originals`.
fn act_name(c: &str) -> String {
    c.replace(['“', '”', '"'], "")
}

/// A commented-out song line: one word, a folder name or a path, or an id line.
fn looks_like_path(c: &str) -> bool {
    matches!(song(c), Line::Id { .. }) || (!c.contains(' ') && (c.contains('/') || c.contains('-')))
}

/// A song's artist from its folder's name: `Songs/<Title - Artist>/` the
/// part after the last ` - `; none for `know-me`.
pub fn artist_of(folder: &str) -> Option<String> {
    let base = folder.rsplit('/').next().unwrap_or(folder);
    base.rsplit_once(" - ")
        .map(|(_, artist)| artist.trim().to_string())
        .filter(|artist| !artist.is_empty())
}

/// A song folder's title: the part before its artist (the last ` - `);
/// `know-me` → `Know Me` (old `title_of`).
pub fn title_of(folder: &str) -> String {
    let base = folder.rsplit('/').next().unwrap_or(folder);
    if let Some((title, _artist)) = base.rsplit_once(" - ") {
        return title.trim().to_string();
    }
    base.split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the caller found a line's song to be: its id and title.
pub struct Found {
    pub id: SongId,
    pub title: String,
}

/// The setlist an old file is, named `name` (its file's, without
/// `.setlist`). `find` is the caller's: the song a path line (relative to
/// the file, or absolute) or a `= Title` line names, when the library has
/// it.
pub fn to_setlist(old: &OldFile, name: &str, find: impl Fn(&Line<'_>) -> Option<Found>) -> Setlist {
    let id = old.id.clone().or_else(|| slug(name)).unwrap_or_else(|| "setlist".into());
    let mut entries = Vec::new();
    let mut next = 1;
    let mut push = |piece: Piece| {
        entries.push(Entry {
            id: EntryId(next),
            piece,
            notes: String::new(),
            colour: None,
            transition: Transition::Stop,
        });
        next += 1;
    };
    for act in &old.acts {
        if let Some(name) = &act.name {
            push(Piece::Section { name: name.clone() });
        }
        for text in &act.songs {
            let (_, arrangement) = self::arrangement(text);
            let line = song(text);
            let (id, title) = match (find(&line), &line) {
                (Some(found), _) => (found.id, found.title),
                (None, Line::Id { id, hint }) => (SongId((*id).into()), (*hint).into()),
                (None, Line::Title(title)) => (SongId(slug(title).unwrap_or_default()), (*title).into()),
                (None, Line::Path(path)) => {
                    let title = title_of(path.trim_end_matches('/'));
                    (SongId(slug(&title).unwrap_or_default()), title)
                }
            };
            push(Piece::Song {
                song: id,
                title,
                artist: None,
                arrangement: arrangement.map(Into::into),
                key: None,
                tempo: None,
                part: None,
                plan: setlist::SongPlan::default(),
            });
        }
    }
    Setlist {
        id: SetlistId(id),
        name: name.into(),
        details: Details {
            kind: if old.studio { Kind::Studio } else { Kind::Show },
            notes: old.head.join("\n"),
            ..Details::default()
        },
        entries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JT: &str = "# JT's Senior Recital — split from show-v2 (meters and tempo steps as the set has them).
# One song per line, relative to this file. Acts are comments; Archive is
# kept but not played.

# Act I: “The Originals”
cinematic-intro
drive-to-la

# Act II: “Royal Blood”
sleeptalker

# Archive (not played)
# better-strangers
# berenstein
";

    const SET: &str = "8d1c0f8e-0c84-4c1b-9a51-6f0f3a8b2d10";
    const DTLA: &str = "45b794d1-d6ba-4d66-ab2d-6be35df2f6bc";

    // ── old setfile.rs's tests ──

    #[test]
    fn a_song_line_names_its_arrangement() {
        assert_eq!(arrangement("songs/last-christmas@Live"), ("songs/last-christmas", Some("Live")));
        assert_eq!(arrangement("songs/last-christmas"), ("songs/last-christmas", None));
        assert_eq!(song("songs/last-christmas@Live"), Line::Path("songs/last-christmas"));
        assert_eq!(
            song("df5b7031-b10a-44db-ac67-45af7bdcb8d6  Cinematic Intro@Big Intro"),
            Line::Id {
                id: "df5b7031-b10a-44db-ac67-45af7bdcb8d6",
                hint: "Cinematic Intro"
            }
        );
        assert_eq!(arrangement("songs/a@"), ("songs/a@", None));
        assert_eq!(arrangement("me@host/songs/a"), ("me@host/songs/a", None));
    }

    #[test]
    fn acts_are_the_comments_above_songs() {
        let s = parse(JT);
        assert_eq!(s.acts.len(), 2);
        assert_eq!(s.acts[0].name.as_deref(), Some("Act I: The Originals"));
        assert_eq!(s.acts[0].songs, vec!["cinematic-intro", "drive-to-la"]);
        assert_eq!(s.acts[1].name.as_deref(), Some("Act II: Royal Blood"));
    }

    #[test]
    fn songs_under_no_comment_and_nested_folders() {
        let s = parse("songs/sleigh-ride\nsongs/silent-night/\n\n# Tree Lighting - Concert Set\nsongs/feliz-navidad\n# songs/go-tell-it\n");
        assert_eq!(s.acts[0].name, None);
        assert_eq!(s.acts[0].songs, vec!["songs/sleigh-ride", "songs/silent-night"]);
        assert_eq!(s.acts[1].name.as_deref(), Some("Tree Lighting - Concert Set"));
    }

    #[test]
    fn an_id_line_commented_out_names_no_act() {
        let s = parse(&format!("# {DTLA}  Drive To LA\nknow-me\n"));
        assert_eq!(s.acts[0].name, None);
        assert!(is_uuid(DTLA));
        assert!(!is_uuid("drive-to-la"));
    }

    #[test]
    fn a_set_names_its_org_and_kind() {
        let text = format!("# id: {SET}\n# org: crossroads-church\n# kind: studio\n# Days to Praise\n\n# Act I\n{DTLA}  Drive To LA\n");
        let s = parse(&text);
        assert_eq!(s.org.as_deref(), Some("crossroads-church"));
        assert_eq!(s.id.as_deref(), Some(SET));
        assert!(s.studio);
        assert_eq!(s.acts[0].name.as_deref(), Some("Act I"));
        assert_eq!(parse("# org: Crossroads Church\n= Amazing Grace\n").org, None);
    }

    #[test]
    fn titles_from_folders() {
        assert_eq!(title_of("songs/sleigh-ride"), "Sleigh Ride");
        assert_eq!(title_of("Songs/Drive To LA - JT"), "Drive To LA");
        assert_eq!(artist_of("Songs/Drive To LA - JT").as_deref(), Some("JT"));
        assert_eq!(
            title_of("Go Tell It - Ain't No Mountain - Gregory Porter"),
            "Go Tell It - Ain't No Mountain"
        );
        assert_eq!(
            artist_of("Go Tell It - Ain't No Mountain - Gregory Porter").as_deref(),
            Some("Gregory Porter")
        );
        assert_eq!(artist_of("songs/sleigh-ride"), None);
    }

    // ── the mapping ──

    #[test]
    fn an_old_file_is_told_from_this_format() {
        assert!(is_old(JT));
        assert!(is_old("know-me\n"));
        assert!(!is_old("// a setlist\nversion 1\nid x\n"));
    }

    #[test]
    fn an_old_file_becomes_a_setlist_of_sections_and_songs() {
        let text = format!(
            "# id: {SET}\n# The recital.\n\n# Act I: “The Originals”\n{DTLA}  Drive To LA\n../Songs/know-me@Live\n= Amazing Grace\n"
        );
        let found = |line: &Line<'_>| match line {
            Line::Path("../Songs/know-me") => Some(Found {
                id: SongId("know-me".into()),
                title: "Know Me".into(),
            }),
            _ => None,
        };
        let setlist = to_setlist(&parse(&text), "JT's Senior Recital", found);
        assert_eq!(setlist.id, SetlistId(SET.into()));
        assert_eq!(setlist.name, "JT's Senior Recital");
        assert_eq!(setlist.details.notes, "The recital.");
        assert_eq!(setlist.details.kind, Kind::Show);
        let pieces: Vec<&Piece> = setlist.entries.iter().map(|e| &e.piece).collect();
        assert_eq!(
            pieces[0],
            &Piece::Section {
                name: "Act I: The Originals".into()
            }
        );
        assert_eq!(pieces[1], &Piece::song(SongId(DTLA.into()), "Drive To LA"));
        assert_eq!(
            pieces[2],
            &Piece::Song {
                song: SongId("know-me".into()),
                title: "Know Me".into(),
                artist: None,
                arrangement: Some("Live".into()),
                key: None,
                tempo: None,
                part: None,
                plan: setlist::SongPlan::default(),
            }
        );
        assert_eq!(pieces[3], &Piece::song(SongId("amazing-grace".into()), "Amazing Grace"));
        assert_eq!(setlist.entries.iter().map(|e| e.id.0).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        setlist.check().expect("what the mapping makes is a setlist");
    }

    #[test]
    fn a_file_with_no_id_takes_its_name_s_slug() {
        let setlist = to_setlist(&parse("know-me\n"), "Merry and Bright 2026", |_| None);
        assert_eq!(setlist.id, SetlistId("merry-and-bright-2026".into()));
        assert_eq!(setlist.entries[0].piece, Piece::song(SongId("know-me".into()), "Know Me"));
    }
}
