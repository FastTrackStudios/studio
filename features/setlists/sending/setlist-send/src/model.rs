//! Who a set is sent to and what each link carries: pure functions over
//! the setlist contract. A set is sent as a Drive project's share links
//! (one per person, or one for everyone); the project's parts are the
//! set's own file, each of its songs' folders and its people's files, so a
//! link opens exactly the set and nothing else of the org's.

use people::PersonKey;
use setlist::{Setlist, Setlists};

/// The app document a set's project names (Drive's `link_doc`), so the
/// project made for a set is found again.
pub fn setlist_doc(setlist: &setlist::SetlistId) -> String {
    format!("studio:setlist:{}", setlist.0)
}

/// Someone a set can be sent to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    /// None: the whole band's link (everyone's parts).
    pub person: Option<PersonKey>,
    pub name: String,
    /// What they play on it ("Bass", "Acoustic · 2 songs").
    pub plays: Vec<String>,
}

/// Everyone on `setlist`'s lineup, in its order, each once with all they
/// play; then the whole band's link.
pub fn recipients(setlist: &Setlist, setlists: &Setlists) -> Vec<Recipient> {
    let lineup = &setlist.details.lineup;
    let mut out: Vec<Recipient> = lineup
        .people()
        .into_iter()
        .map(|person| {
            let plays = lineup
                .positions
                .iter()
                .filter(|position| position.has(person))
                .map(|position| match position.songs.len() {
                    0 => position.name(),
                    1 => format!("{} · 1 song", position.name()),
                    n => format!("{} · {n} songs", position.name()),
                })
                .collect();
            let name = setlists.person(person).map_or_else(|| person.0.clone(), |p| p.name.clone());
            Recipient {
                person: Some(person.clone()),
                name,
                plays,
            }
        })
        .collect();
    out.push(Recipient {
        person: None,
        name: "Everyone".to_owned(),
        plays: vec!["The whole band: every part".to_owned()],
    });
    out
}

/// The Drive paths a set's links open: its own file, each song's folder,
/// each of its people's files (for their names); each once, in order.
pub fn share_parts(
    setlist_file: &str,
    song_folders: impl IntoIterator<Item = String>,
    people_files: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut parts = vec![setlist_file.to_owned()];
    for path in song_folders.into_iter().chain(people_files) {
        if !parts.contains(&path) {
            parts.push(path);
        }
    }
    parts
}

/// A link as a musician opens it: `https://app.fasttrackstudio.app/s/<org>/<token>`.
pub fn link_url(origin: &str, org: &str, token: &str) -> String {
    format!("{}/s/{}/{}", origin.trim_end_matches('/'), encode(org), encode(token))
}

/// A link already made, for whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub person: Option<PersonKey>,
    pub url: String,
}

/// The newest link made for `person` (None: the whole band's).
pub fn link_for<'s>(sent: &'s [Sent], person: Option<&PersonKey>) -> Option<&'s str> {
    sent.iter().rev().find(|s| s.person.as_ref() == person).map(|s| s.url.as_str())
}

/// A message to paste with a link, in the set's own words.
pub fn message(setlist: &Setlist, name: &str, url: &str) -> String {
    let when = setlist
        .details
        .date
        .map(|d| format!(" on {}-{:02}-{:02}", d.year, d.month, d.day))
        .unwrap_or_default();
    let first = name.split_whitespace().next().unwrap_or(name);
    format!(
        "Hi {first}, here's {}{when}: your charts in your key, and the songs to play along with. {url}",
        setlist.name
    )
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
