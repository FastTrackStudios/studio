//! Where Signal is (`docs/apps.md`, phone navigation in the split apps):
//! `launcher_model::navigation` as Signal, every move a pure function.
//! Signal opens into its view (Signal · Switches · Macros · Browser, one
//! set of tabs) when a set is open (no start page, docs/apps.md); Back
//! comes out to the set's Overview. No swipe between sets.

use launcher_model::RunningOrder;
use launcher_model::navigation::{App, Opened, Place, Tab, Where};
use launcher_model::phone_page::RigPage;
use setlist::{EntryId, SetlistId};

/// Where Signal opens: on `set`'s Overview when there's one, else Home.
#[must_use]
pub fn opening(set: Option<SetlistId>) -> Where {
    let home = Where {
        app: App::Signal,
        ..Where::at(Place::Setlists)
    };
    match set {
        Some(set) => arrive(home.push(Opened::Setlist(set))),
        None => Where {
            app: App::Signal,
            ..Where::at(Place::Home)
        },
    }
}

/// `next`, as Signal: a move made by the launcher's model keeps the app.
#[must_use]
pub fn arrive(next: Where) -> Where {
    Where { app: App::Signal, ..next }
}

/// The Overview showing song `entry` of `order` (the one Session plays,
/// when following): the place it's at in the set. A song not in it
/// changes nothing.
#[must_use]
pub fn following(at: &Where, order: &RunningOrder, entry: EntryId) -> Where {
    match order.songs().iter().position(|row| row.entry == entry) {
        Some(song) if song != at.song => Where { song, ..at.clone() },
        Some(_) | None => at.clone(),
    }
}

/// Set `set` picked from the setlist sidebar's sets: `at` with it in the
/// open set's place, on its first song (Home, with no set open, opens it).
#[must_use]
pub fn switch_set(at: &Where, set: SetlistId) -> Where {
    if !at.stack.iter().any(|opened| matches!(opened, Opened::Setlist(_))) {
        return opening(Some(set));
    }
    let stack = at
        .stack
        .iter()
        .map(|opened| match opened {
            Opened::Setlist(_) => Opened::Setlist(set.clone()),
            other => other.clone(),
        })
        .collect();
    Where {
        stack,
        song: 0,
        ..at.clone()
    }
}

/// Signal's page for a tab of its view; none for the Overview's.
#[must_use]
pub fn rig_page(tab: Option<Tab>) -> Option<RigPage> {
    match tab? {
        Tab::Signal => Some(RigPage::Profile),
        Tab::Switches => Some(RigPage::Switches),
        Tab::Macros => Some(RigPage::Macros),
        Tab::Browser => Some(RigPage::Browser),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> SetlistId {
        SetlistId("sunday".into())
    }

    #[test]
    fn it_opens_on_the_sets_overview_with_no_other_apps_sets() {
        let at = opening(Some(set()));
        assert_eq!(at.app, App::Signal);
        assert_eq!(at.tab(), Some(Tab::Overview));
        assert_eq!(at.sets().len(), 1, "no set dots: one set at a time");
        assert!(rig_page(at.tab()).is_none());
        assert_eq!(opening(None).top(), None);
    }

    #[test]
    fn open_goes_into_signals_view_and_back_comes_out() {
        let overview = opening(Some(set()));
        let view = arrive(overview.open_view());
        assert_eq!(view.tab(), Some(Tab::Signal));
        assert_eq!(view.pill(false), [Tab::Signal, Tab::Switches, Tab::Macros, Tab::Browser]);
        assert_eq!(rig_page(view.tab()), Some(RigPage::Profile));
        let switches = arrive(view.show_tab(Tab::Switches));
        assert_eq!(rig_page(switches.tab()), Some(RigPage::Switches));
        assert_eq!(arrive(switches.swipe_set(-1)), switches, "no sideways swipe");
        let back = arrive(switches.pop());
        assert_eq!(back.tab(), Some(Tab::Overview), "Back is the Overview");
    }

    #[test]
    fn a_set_switched_to_takes_the_open_sets_place_on_its_first_song() {
        let view = arrive(opening(Some(set())).open_view());
        let view = Where { song: 3, ..view };
        let other = SetlistId("friday".into());
        let switched = switch_set(&view, other.clone());
        assert_eq!(switched.tab(), view.tab(), "still in Signal's view");
        assert_eq!(switched.song, 0);
        assert!(switched.stack.contains(&Opened::Setlist(other.clone())));
        assert!(!switched.stack.contains(&Opened::Setlist(set())));
        assert_eq!(switch_set(&opening(None), other.clone()), opening(Some(other)), "from Home: opened");
    }

    #[test]
    fn no_other_apps_pages() {
        let view = arrive(opening(Some(set())).open_view());
        for tab in [Tab::Chart, Tab::Lyrics, Tab::Session, Tab::Ignition, Tab::Looks] {
            assert_eq!(view.show_tab(tab), view, "{tab:?} isn't Signal's");
        }
    }
}
