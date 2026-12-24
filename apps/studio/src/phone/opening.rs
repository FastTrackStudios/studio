//! Where the app opens: Home, or what its launch arguments ask for
//! (`--place`, `--setlist`, `--tab`, `--song`, `--realtime`, `--listen`): a person's last place
//! another day, and today the simulator's shots
//! (`xcrun simctl launch … --setlist "Sunday Morning" --tab lights`).

use launcher_model::navigation::{Opened, Place, Tab, Where};
use setlist::SetlistId;

/// What the launch arguments ask for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opening {
    pub place: Option<Place>,
    /// A setlist, by name.
    pub setlist: Option<String>,
    pub tab: Option<Tab>,
    /// The song Chart and Lyrics show, from 1.
    pub song: Option<usize>,
    /// Realtime: no set planned (busking), over Home.
    pub realtime: bool,
    /// Listen from the song shown as soon as it opens (as its Play press).
    pub listen: bool,
}

/// A place by the name the pill says, any case.
fn place_named(name: &str) -> Option<Place> {
    Place::named(name)
}

/// A setlist's tab by the name its pill says, any case.
fn tab_named(name: &str) -> Option<Tab> {
    Opened::Setlist(SetlistId(String::new()))
        .tabs()
        .iter()
        .copied()
        .find(|tab| tab.name().eq_ignore_ascii_case(name))
}

/// What `args` (the program's, after its name) ask for.
///
/// # Errors
///
/// An argument it doesn't know, one without its value, or a value that
/// names nothing (the words).
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Opening, String> {
    let mut opening = Opening::default();
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} wants a value"));
        match flag.as_str() {
            "--place" => {
                let name = value()?;
                opening.place = Some(place_named(&name).ok_or_else(|| format!("no place {name}: Home, Sessions, Setlists, Shows or Rig"))?);
            }
            "--setlist" => opening.setlist = Some(value()?),
            "--realtime" => opening.realtime = true,
            "--listen" => opening.listen = true,
            "--tab" => {
                let name = value()?;
                opening.tab = Some(tab_named(&name).ok_or_else(|| format!("no setlist tab {name}"))?);
            }
            "--song" => {
                let n = value()?;
                opening.song = Some(
                    n.parse::<usize>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| format!("--song {n}: a song's number, from 1"))?,
                );
            }
            // What Xcode and the simulator add to a launch.
            other if other.starts_with("-NS") || other.starts_with("-Apple") => {
                let _ = args.next();
            }
            other => {
                return Err(format!(
                    "{other}: not a launch argument (--place, --setlist, --tab, --song, --realtime, --listen)"
                ));
            }
        }
    }
    Ok(opening)
}

impl Opening {
    /// Where the app opens, `setlist` the id of the setlist asked for by
    /// name (None when it asked for none, or the folders have none of that
    /// name: then its place, else Home).
    pub fn at(&self, setlist: Option<SetlistId>) -> Where {
        if self.realtime {
            let at = Where::at(Place::Home).push(Opened::Realtime);
            return self.tab.map_or_else(|| at.clone(), |tab| at.show_tab(tab));
        }
        let place = self.place.unwrap_or(if setlist.is_some() { Place::Setlists } else { Place::Home });
        let Some(id) = setlist else { return Where::at(place) };
        let mut at = Where::at(place).push(Opened::Setlist(id));
        if let Some(tab) = self.tab {
            at = at.show_tab(tab);
        }
        if let Some(song) = self.song {
            at = at.step_song(isize::try_from(song - 1).unwrap_or(0), usize::MAX);
        }
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split(' ')
            .filter(|word| !word.is_empty())
            .map(|word| word.replace('_', " "))
            .collect()
    }

    #[test]
    fn no_arguments_open_home() {
        assert_eq!(parse(args("")).unwrap().at(None), Where::at(Place::Home));
    }

    #[test]
    fn a_setlists_tab_and_song_open_over_setlists() {
        let opening = parse(args("--setlist Sunday_Morning --tab ignition --song 2")).unwrap();
        assert_eq!(opening.setlist.as_deref(), Some("Sunday Morning"));
        let id = SetlistId("sunday".into());
        let at = opening.at(Some(id.clone()));
        assert_eq!(at.place, Place::Setlists);
        assert_eq!(at.top(), Some(&Opened::Setlist(id)));
        assert_eq!(at.tab(), Some(Tab::Ignition));
        assert_eq!(at.song, 1, "song 2 is the second, from 0");
    }

    #[test]
    fn realtime_opens_over_home_on_ignition() {
        let at = parse(args("--realtime")).unwrap().at(None);
        assert_eq!(
            (at.place, at.top(), at.tab()),
            (Place::Home, Some(&Opened::Realtime), Some(Tab::Ignition))
        );
        assert_eq!(parse(args("--realtime --tab looks")).unwrap().at(None).tab(), Some(Tab::Looks));
    }

    #[test]
    fn a_place_alone_and_a_setlist_not_found() {
        assert_eq!(parse(args("--place sessions")).unwrap().at(None), Where::at(Place::Sessions));
        assert_eq!(
            parse(args("--setlist Nowhere --tab chart")).unwrap().at(None),
            Where::at(Place::Home),
            "no such setlist: Home"
        );
    }

    #[test]
    fn what_isnt_a_launch_argument_is_refused_and_the_systems_are_skipped() {
        assert!(parse(args("--tab more_please")).unwrap_err().contains("no setlist tab"));
        assert!(parse(args("--song 0")).unwrap_err().contains("from 1"));
        assert!(parse(args("--setlist")).unwrap_err().contains("wants a value"));
        assert!(parse(args("--frobnicate")).unwrap_err().contains("not a launch argument"));
        assert_eq!(
            parse(args("-NSDocumentRevisionsDebugMode YES --tab chart")).unwrap().tab,
            Some(Tab::Chart)
        );
    }
}
