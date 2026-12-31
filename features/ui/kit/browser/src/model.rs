//! What the browser shows, as plain data: sources, the items in a place,
//! a query over them, where it is, and what the selection asks it to show.

use std::rc::Rc;

/// What an item is: how it's drawn, and what opening or loading it means
/// to the library that gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Kind {
    #[default]
    Folder,
    /// A Signal rig (a profile).
    Rig,
    /// A rig's module, or a chain's group of blocks (Drive, Amp; Rescue,
    /// Tone, Polish).
    Module,
    /// A place in a module a block goes (a drive, an amp).
    Slot,
    Block,
    /// What notes play.
    Instrument,
    /// A plug-in (Pro-Q 4), in whatever formats it came in.
    Plugin,
    Preset,
    Session,
    /// Opened lately.
    Recent,
    Setlist,
    Audio,
    Midi,
    File,
    /// Tracks to add, set up.
    Template,
    /// The mix as it was kept.
    Snapshot,
}

impl Kind {
    /// Whether it's a file for the timeline: several are picked together, and
    /// dragged out together.
    #[must_use]
    pub fn media(self) -> bool {
        matches!(self, Kind::Audio | Kind::Midi)
    }

    /// Whether a row of it can be dragged out of the browser to where it
    /// goes.
    #[must_use]
    pub fn drags(self) -> bool {
        matches!(self, Kind::Plugin | Kind::Preset | Kind::Template | Kind::File)
    }
}

/// A place the browser starts from: a rig, a folder of files, sessions.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// A line is drawn between one group of them and the next.
    pub group: u8,
}

/// The order a place's rows are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    /// As the library lists them.
    #[default]
    Listed,
    Name,
    /// By what they are, then as listed.
    Kind,
}

impl Order {
    #[must_use]
    pub fn said(self) -> &'static str {
        match self {
            Order::Listed => "Library",
            Order::Name => "Name",
            Order::Kind => "Kind",
        }
    }

    #[must_use]
    pub fn next(self) -> Order {
        match self {
            Order::Listed => Order::Name,
            Order::Name => Order::Kind,
            Order::Kind => Order::Listed,
        }
    }

    /// `rows` in this order.
    pub fn sort(self, rows: &mut [(Vec<String>, Item)]) {
        match self {
            Order::Listed => {}
            Order::Name => rows.sort_by_cached_key(|(_, item)| item.name.to_lowercase()),
            Order::Kind => rows.sort_by_key(|(_, item)| item.kind),
        }
    }
}

/// One thing in a place.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    /// Unique among its place's items: what the path holds when it's opened.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// A line of detail (a block's kind, a file's length, its folder).
    pub detail: String,
    /// What its row says when it's pointed at, where that's more than its
    /// name and detail (a plug-in's maker and formats).
    pub tip: String,
    /// What search's chips filter by.
    pub tags: Vec<String>,
    /// It holds items of its own: a press on it, or on its arrow, opens it.
    pub opens: bool,
    /// In use where the browser points (the rig's block in a slot, the
    /// open session).
    pub live: bool,
    /// Its colour, `#rrggbb` (a module's, an effect's).
    pub colour: Option<String>,
    /// A sign of its own in place of its kind's: lines on a 16 by 16 ground.
    pub symbol: Option<&'static str>,
    /// Used lately: the library lists these first, and they're drawn so.
    pub recent: bool,
    /// It's loaded, whatever it holds (a plug-in: opened, its presets;
    /// added, itself): its row has a + for loading it, a press picks it, and
    /// only its arrow opens it.
    pub adds: bool,
}

impl Item {
    /// Whether a press on its row opens it, rather than picks it.
    #[must_use]
    pub fn press_opens(&self) -> bool {
        self.opens && !self.adds
    }

    /// What its row says when it's pointed at: its whole name first, which
    /// the row cuts where it runs out of room.
    #[must_use]
    pub fn said(&self) -> String {
        match (self.tip.as_str(), self.detail.as_str()) {
            ("", "") => self.name.clone(),
            ("", detail) => format!("{} · {detail}", self.name),
            (tip, _) => tip.to_owned(),
        }
    }
}

/// Something the library does with the place it's at, or with the row
/// picked in it (save a preset here; rename or delete the one picked).
#[derive(Debug, Clone, PartialEq)]
pub struct Act {
    /// What [`Library::act`] is told.
    pub id: String,
    pub label: String,
    /// It asks for a name first, starting from this one.
    pub asks: Option<String>,
}

/// What's searched for: words in an item's name, detail, tip or tags, and
/// tags it must all have.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Query {
    pub text: String,
    pub tags: Vec<String>,
}

impl Query {
    /// Nothing asked: the place shows as it is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.tags.is_empty()
    }

    /// Whether `item` is what's asked: every word somewhere in its name,
    /// detail, tip or tags (any case), and every tag among its tags.
    #[must_use]
    pub fn matches(&self, item: &Item) -> bool {
        let said = format!("{} {} {} {}", item.name, item.detail, item.tip, item.tags.join(" ")).to_lowercase();
        let words = self.text.split_whitespace().all(|word| said.contains(&word.to_lowercase()));
        let tags = self
            .tags
            .iter()
            .all(|tag| item.tags.iter().any(|has| has.eq_ignore_ascii_case(tag)));
        words && tags
    }

    /// `tag` among the chips, or taken off when it's there.
    pub fn toggle(&mut self, tag: &str) {
        match self.tags.iter().position(|has| has.eq_ignore_ascii_case(tag)) {
            Some(at) => {
                self.tags.remove(at);
            }
            None => self.tags.push(tag.to_owned()),
        }
    }
}

/// The tags `items` carry, each once, the most carried first (then by
/// name): the chips search offers.
#[must_use]
pub fn tags_of(items: &[Item]) -> Vec<String> {
    let mut counted: Vec<(String, usize)> = Vec::new();
    for tag in items.iter().flat_map(|item| item.tags.iter()) {
        match counted.iter_mut().find(|(has, _)| has.eq_ignore_ascii_case(tag)) {
            Some((_, count)) => *count += 1,
            None => counted.push((tag.clone(), 1)),
        }
    }
    counted.sort_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.to_lowercase().cmp(&b.to_lowercase())));
    counted.into_iter().map(|(tag, _)| tag).collect()
}

/// Where the browser is: a source, and the items opened in it, outermost
/// first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Place {
    pub source: String,
    pub path: Vec<String>,
}

impl Place {
    /// At the top of `source`.
    #[must_use]
    pub fn at(source: &str) -> Place {
        Place {
            source: source.to_owned(),
            path: Vec::new(),
        }
    }

    /// Into `id`, an item of this place.
    #[must_use]
    pub fn inside(&self, id: &str) -> Place {
        let mut path = self.path.clone();
        path.push(id.to_owned());
        Place {
            source: self.source.clone(),
            path,
        }
    }

    /// Back up to `depth` items opened (0: the source's top).
    #[must_use]
    pub fn up_to(&self, depth: usize) -> Place {
        Place {
            source: self.source.clone(),
            path: self.path.iter().take(depth).cloned().collect(),
        }
    }
}

/// What the selection asks the browser to show (Logic's Browser Focus): a
/// place, said in words for its header ("Guitar · Drive · Pedal").
#[derive(Debug, Clone, PartialEq)]
pub struct Focus {
    pub place: Place,
    pub label: String,
}

/// What the browser shows, from the app that has it: its sources, what's
/// in a place, and what loading or auditioning an item does.
pub trait Library {
    /// Down the browser's left, in order.
    fn sources(&self) -> Vec<Source>;
    /// What's in `path` of `source` (its top when `path` is empty).
    fn items(&self, source: &str, path: &[String]) -> Vec<Item>;
    /// `item` of `path` in `source` loaded where the browser points (a
    /// block into the rig's slot, a session opened, a file on a track).
    fn load(&self, source: &str, path: &[String], item: &Item);
    /// What a row's + adds to, by name (the selected track); none when
    /// nothing is there to add to.
    fn adds_to(&self) -> Option<String> {
        None
    }
    /// The one place everything picked goes until it's left, in words
    /// ("Instead of EQ on Kick"): the slot or the gap the browser was opened
    /// from. None: where the selection is.
    fn target(&self) -> Option<String> {
        None
    }
    /// Whether a tap on `item`'s row loads it at once. Not: a tap picks it,
    /// and it's loaded by a button of its own.
    fn tap_loads(&self, _item: &Item) -> bool {
        false
    }
    /// What's picked goes where the selection is again.
    fn leave_target(&self) {}
    /// Begin a potential drag from a file row.
    fn press_files(&self, _source: &str, _files: &[(Vec<String>, Item)]) {}
    /// Begin a potential drag from any other row that [`Kind::drags`].
    fn press_row(&self, _source: &str, _path: &[String], _item: &Item) {}
    /// It was let go in the browser: it wasn't a drag.
    fn let_go_row(&self) {}
    fn load_files(&self, source: &str, files: &[(Vec<String>, Item)], _separate: bool) {
        for (path, item) in files {
            self.load(source, path, item)
        }
    }
    /// `item` heard before it's kept; nothing by default.
    fn audition(&self, source: &str, path: &[String], item: &Item) {
        let _ = (source, path, item);
    }
    /// What's heard so ends.
    fn stop_audition(&self) {}
    /// What can be done at `path` of `source` with `picked` (or with the
    /// place itself when nothing is picked): its footer's buttons. None by
    /// default.
    fn acts(&self, source: &str, path: &[String], picked: Option<&Item>) -> Vec<Act> {
        let _ = (source, path, picked);
        Vec::new()
    }
    /// `act` (one of [`acts`](Self::acts)' ids) done, with the name it asked
    /// for, if it asked.
    fn act(&self, source: &str, path: &[String], picked: Option<&Item>, act: &str, name: Option<String>) {
        let _ = (source, path, picked, act, name);
    }
    /// A name for `path` of `source`, a step at a time, for the path bar:
    /// the items' own names by default.
    fn names(&self, source: &str, path: &[String]) -> Vec<String> {
        (0..path.len())
            .map(|depth| {
                let id = &path[depth];
                self.items(source, &path[..depth])
                    .into_iter()
                    .find(|item| &item.id == id)
                    .map_or_else(|| id.clone(), |item| item.name)
            })
            .collect()
    }
}

/// The app's library, in context (compared by identity).
#[derive(Clone)]
pub struct Libraries(pub Rc<dyn Library>);

impl PartialEq for Libraries {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// How deep search reaches below the place it's at.
const SEARCH_DEPTH: usize = 6;

/// What `query` finds from `place` down (search's reach: the place and
/// everything under it, [`SEARCH_DEPTH`] deep), each with the path to the
/// place it's in, at most `most`. A plug-in it finds stands for its versions
/// too: they're listed only when what's asked is theirs alone.
#[must_use]
pub fn found(library: &dyn Library, place: &Place, query: &Query, most: usize) -> Vec<(Vec<String>, Item)> {
    let mut out = Vec::new();
    let mut open = vec![(place.path.clone(), false)];
    while let Some((path, in_a_found_plugin)) = open.pop() {
        let mut inside = Vec::new();
        for item in library.items(&place.source, &path) {
            let hit = query.matches(&item);
            let plugin = item.kind == Kind::Plugin;
            if item.opens && path.len() < place.path.len() + SEARCH_DEPTH {
                let mut deeper = path.clone();
                deeper.push(item.id.clone());
                inside.push((deeper, hit && plugin));
            }
            // A plug-in is under its kind and under its maker: found once.
            let twice = plugin
                && out
                    .iter()
                    .any(|(_, had): &(Vec<String>, Item)| had.kind == item.kind && had.id == item.id);
            if hit && !twice && !(plugin && in_a_found_plugin) {
                out.push((path.clone(), item));
                if out.len() >= most {
                    return out;
                }
            }
        }
        // The first folder's next: found in the order they're listed.
        open.extend(inside.into_iter().rev());
    }
    out
}

/// The row `by` rows on from `at` (none: from outside the list, so the first
/// or the last) among `rows`, stopping at the ends. `sounds`: folders are
/// passed over.
#[must_use]
pub fn stepped(rows: &[(Vec<String>, Item)], at: Option<usize>, by: i32, sounds: bool) -> Option<usize> {
    let picks: Vec<usize> = (0..rows.len()).filter(|n| !(sounds && rows[*n].1.press_opens())).collect();
    let last = picks.len().checked_sub(1)?;
    let to = match at {
        None if by < 0 => last,
        None => 0,
        Some(at) => {
            // Between two picks (on a folder), the one before counts.
            let before = picks.partition_point(|pick| *pick <= at) as i64 - 1;
            (before + i64::from(by)).clamp(0, last as i64) as usize
        }
    };
    Some(picks[to])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_by_name_or_by_kind_when_asked() {
        let rows: Vec<_> = [
            ("snare", Kind::Audio),
            ("Kick", Kind::Preset),
            ("Drums", Kind::Folder),
            ("hat", Kind::Audio),
        ]
        .map(|(name, kind)| (Vec::new(), item(name, kind, &[], false)))
        .into();
        let named = |order: Order| {
            let mut rows = rows.clone();
            order.sort(&mut rows);
            rows.into_iter().map(|(_, item)| item.name).collect::<Vec<_>>()
        };
        assert_eq!(named(Order::Listed), ["snare", "Kick", "Drums", "hat"]);
        assert_eq!(named(Order::Name), ["Drums", "hat", "Kick", "snare"]);
        assert_eq!(named(Order::Kind), ["Drums", "Kick", "snare", "hat"]);
        assert_eq!(Order::Listed.next().next().next(), Order::Listed);
    }

    #[test]
    fn a_step_stops_at_the_ends_and_passes_over_folders_for_a_sound() {
        let rows: Vec<_> = [("Drums", true), ("Kick", false), ("More", true), ("Snare", false)]
            .map(|(name, opens)| (Vec::new(), item(name, Kind::Preset, &[], opens)))
            .into();
        let next = |at, by, sounds| stepped(&rows, at, by, sounds);
        assert_eq!((next(None, 1, false), next(None, -1, false)), (Some(0), Some(3)));
        assert_eq!((next(Some(0), 1, false), next(Some(3), 1, false)), (Some(1), Some(3)));
        assert_eq!((next(None, 1, true), next(Some(1), 1, true)), (Some(1), Some(3)));
        assert_eq!((next(Some(3), -1, true), next(Some(1), -1, true)), (Some(1), Some(1)));
        assert_eq!(next(Some(2), 1, true), Some(3), "from a folder, the one after it");
        assert_eq!(stepped(&[], None, 1, false), None);
    }

    fn item(id: &str, kind: Kind, tags: &[&str], opens: bool) -> Item {
        Item {
            id: id.into(),
            name: id.into(),
            kind,
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            opens,
            ..Item::default()
        }
    }

    /// A rig: two modules, Drive with a pedal slot of two blocks.
    struct Rig;

    impl Library for Rig {
        fn sources(&self) -> Vec<Source> {
            vec![Source {
                id: "rig".into(),
                name: "Guitar".into(),
                kind: Kind::Rig,
                group: 0,
            }]
        }

        fn items(&self, _: &str, path: &[String]) -> Vec<Item> {
            match path.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
                [] => vec![item("drive", Kind::Module, &[], true), item("amp", Kind::Module, &[], true)],
                ["drive"] => vec![item("pedal", Kind::Slot, &[], true)],
                ["drive", "pedal"] => vec![
                    item("Klon", Kind::Block, &["Overdrive", "Clean boost"], false),
                    item("Rat", Kind::Block, &["Distortion"], false),
                ],
                ["amp"] => vec![item("Plexi", Kind::Block, &["British"], false)],
                _ => Vec::new(),
            }
        }

        fn load(&self, _: &str, _: &[String], _: &Item) {}
    }

    #[test]
    fn a_query_asks_every_word_and_every_tag() {
        let klon = Item {
            name: "Klon Centaur".into(),
            detail: "drive".into(),
            tags: vec!["Overdrive".into()],
            ..Item::default()
        };
        assert!(
            Query {
                text: "klon drive".into(),
                tags: Vec::new()
            }
            .matches(&klon),
            "any case, name and detail"
        );
        assert!(
            Query {
                text: String::new(),
                tags: vec!["overdrive".into()]
            }
            .matches(&klon)
        );
        assert!(
            !Query {
                text: "klon".into(),
                tags: vec!["Fuzz".into()]
            }
            .matches(&klon),
            "every tag"
        );
        assert!(Query::default().is_empty());
        let mut query = Query::default();
        query.toggle("Fuzz");
        query.toggle("fuzz");
        assert!(query.tags.is_empty(), "a chip pressed twice is off");
    }

    #[test]
    fn search_reaches_down_from_the_place_and_says_where_each_is() {
        let hits = found(
            &Rig,
            &Place::at("rig"),
            &Query {
                text: "rat".into(),
                tags: Vec::new(),
            },
            10,
        );
        assert_eq!(
            hits,
            vec![(
                vec!["drive".to_owned(), "pedal".to_owned()],
                Rig.items("rig", &["drive".into(), "pedal".into()])[1].clone()
            )]
        );
        let in_amp = found(
            &Rig,
            &Place::at("rig").inside("amp"),
            &Query {
                text: "rat".into(),
                tags: Vec::new(),
            },
            10,
        );
        assert!(in_amp.is_empty(), "only under the place it's at");
        assert_eq!(
            found(
                &Rig,
                &Place::at("rig"),
                &Query {
                    text: String::new(),
                    tags: vec!["British".into()]
                },
                10
            )
            .len(),
            1
        );
    }

    /// A compressor in two versions.
    struct Versions;

    impl Library for Versions {
        fn sources(&self) -> Vec<Source> {
            Vec::new()
        }

        fn items(&self, _: &str, path: &[String]) -> Vec<Item> {
            let version = |id: &str| Item {
                detail: "Compressor".into(),
                ..item(id, Kind::Plugin, &[], false)
            };
            match path {
                [] => vec![item("Compressor", Kind::Plugin, &[], true)],
                _ => vec![version("Stereo"), version("MidSide")],
            }
        }

        fn load(&self, _: &str, _: &[String], _: &Item) {}
    }

    #[test]
    fn a_plugin_found_stands_for_its_versions_until_one_is_asked_for() {
        let names = |text: &str| {
            let query = Query {
                text: text.into(),
                tags: Vec::new(),
            };
            found(&Versions, &Place::at("plugins"), &query, 10)
                .into_iter()
                .map(|(_, item)| item.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("compressor"), ["Compressor"]);
        assert_eq!(names("compressor midside"), ["MidSide"]);
    }

    #[test]
    fn a_plugin_is_picked_by_a_press_and_a_folder_opened() {
        let plugin = Item {
            adds: true,
            ..item("Compressor", Kind::Plugin, &[], true)
        };
        assert!(!plugin.press_opens(), "its arrow opens it");
        assert!(item("Effects", Kind::Folder, &[], true).press_opens());
    }

    #[test]
    fn a_row_says_its_whole_name_and_search_reads_what_it_says() {
        let take = Item {
            detail: "WAV".into(),
            ..item("A long name for a take", Kind::Audio, &[], false)
        };
        assert_eq!(take.said(), "A long name for a take · WAV");
        assert_eq!(item("Effects", Kind::Folder, &[], true).said(), "Effects");
        let plugin = Item {
            tip: "Compressor · A maker · CLAP, VST3".into(),
            ..item("Compressor", Kind::Plugin, &[], false)
        };
        assert_eq!(plugin.said(), "Compressor · A maker · CLAP, VST3");
        let query = Query {
            text: "vst3".into(),
            tags: Vec::new(),
        };
        assert!(query.matches(&plugin), "a format is found, though no chip says it");
    }

    #[test]
    fn a_place_opens_in_and_walks_back_up_and_the_path_bar_names_it() {
        let deep = Place::at("rig").inside("drive").inside("pedal");
        assert_eq!(deep.path, ["drive", "pedal"]);
        assert_eq!(deep.up_to(1), Place::at("rig").inside("drive"));
        assert_eq!(deep.up_to(0), Place::at("rig"));
        assert_eq!(Rig.names("rig", &deep.path), ["drive", "pedal"]);
    }

    #[test]
    fn the_chips_offered_are_the_tags_most_carried_first() {
        let items = [
            item("a", Kind::Block, &["Drive", "Boost"], false),
            item("b", Kind::Block, &["drive"], false),
            item("c", Kind::Block, &["Amp"], false),
        ];
        assert_eq!(tags_of(&items), ["Drive", "Amp", "Boost"]);
    }
}
