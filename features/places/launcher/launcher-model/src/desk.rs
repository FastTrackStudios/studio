//! The show's desk as a phone shows it: its columns gathered by the group
//! they play on (Front, Movers, Wall…), each group's columns in the order a
//! person reaches for them (level, colour, position, beam, FX, hits), and
//! what a press asks for. Plain values: the app makes them from the desk
//! and what's live, and turns a [`DeskPress`] into the `playback.*` action.

/// What a column's buttons set, as the phone groups them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    Level,
    Colour,
    Position,
    Beam,
    Fx,
    Hit,
    Look,
    Special,
}

impl Family {
    /// The family by the desk's word for it ("intensity", "colour"…).
    #[must_use]
    pub fn of(word: &str) -> Family {
        match word {
            "intensity" => Family::Level,
            "colour" => Family::Colour,
            "position" => Family::Position,
            "beam" => Family::Beam,
            "fx" => Family::Fx,
            "hit" => Family::Hit,
            "look" | "auto" => Family::Look,
            _ => Family::Special,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Family::Level => "Level",
            Family::Colour => "Colour",
            Family::Position => "Position",
            Family::Beam => "Beam",
            Family::Fx => "FX",
            Family::Hit => "Hits",
            Family::Look => "Looks",
            Family::Special => "Specials",
        }
    }

    /// Whether it's the Looks tab's (the FX tab has effects and hits).
    #[must_use]
    pub fn on_looks(self) -> bool {
        !matches!(self, Family::Fx | Family::Hit)
    }
}

/// One button of a column.
#[derive(Debug, Clone, PartialEq)]
pub struct DeskEntry {
    pub id: u32,
    pub name: String,
    /// Its colours, CSS, when it's a colour (a split has several).
    pub swatch: Vec<String>,
    /// Held while pressed (a hit), else selected.
    pub flash: bool,
    pub live: bool,
    pub held: bool,
    /// The column put to rest (OFF).
    pub off: bool,
    /// The level it sets, 0 to 1, when it's an intensity.
    pub level: Option<f32>,
}

/// Who has a column now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    /// The show's timeline (or nothing has touched it).
    Show,
    Auto,
    /// A person (this one or another), by name.
    Hand(String),
}

/// One column: one group's one family.
#[derive(Debug, Clone, PartialEq)]
pub struct DeskColumn {
    pub id: u32,
    pub name: String,
    pub family: Family,
    pub whose: Whose,
    pub locked: bool,
    pub active: bool,
    /// Its level now, 0 to 1 (the live entries' parameter).
    pub level: f32,
    /// Its rate against the tempo, size and spread (FX).
    pub rate: f32,
    pub size: f32,
    pub phase: f32,
    pub entries: Vec<DeskEntry>,
}

/// One group's columns.
#[derive(Debug, Clone, PartialEq)]
pub struct DeskGroup {
    pub name: String,
    pub columns: Vec<DeskColumn>,
}

impl DeskGroup {
    /// Its column of `family`, if it has one.
    #[must_use]
    pub fn column(&self, family: Family) -> Option<&DeskColumn> {
        self.columns.iter().find(|column| column.family == family)
    }

    /// The colour it's showing: its colour column's live entry's.
    #[must_use]
    pub fn colour(&self) -> Vec<String> {
        self.column(Family::Colour).and_then(|column| column.entries.iter().find(|entry| entry.live)).map(|entry| entry.swatch.clone()).unwrap_or_default()
    }

    /// The level it's at: its level column's live entry's, times the
    /// column's master; none when nothing of it is live.
    #[must_use]
    pub fn level(&self) -> Option<f32> {
        let column = self.column(Family::Level)?;
        let entry = column.entries.iter().find(|entry| entry.live)?;
        Some(if entry.off { 0.0 } else { entry.level.unwrap_or(1.0) * column.level })
    }

    /// Someone has taken a column of it from the show.
    #[must_use]
    pub fn taken(&self) -> bool {
        self.columns.iter().any(|column| column.whose != Whose::Show && column.active)
    }
}

/// The desk, by group. Empty: the show has none yet (one is made from the
/// rig on the first press of [`DeskPress::MakeDesk`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhoneDesk {
    pub groups: Vec<DeskGroup>,
}

impl PhoneDesk {
    /// `columns` (each with the name of the group it plays on; none: the
    /// show's looks) gathered by group in the order they first appear, each
    /// group's columns in family order.
    #[must_use]
    pub fn of(columns: Vec<(Option<String>, DeskColumn)>) -> PhoneDesk {
        let mut groups: Vec<DeskGroup> = Vec::new();
        for (group, column) in columns {
            let name = group.unwrap_or_else(|| "Looks".to_owned());
            match groups.iter_mut().find(|each| each.name == name) {
                Some(each) => each.columns.push(column),
                None => groups.push(DeskGroup { name, columns: vec![column] }),
            }
        }
        for group in &mut groups {
            group.columns.sort_by_key(|column| column.family);
        }
        PhoneDesk { groups }
    }

    /// The groups with a column of the Looks tab (`looks`) or the FX tab.
    #[must_use]
    pub fn groups_for(&self, looks: bool) -> Vec<&DeskGroup> {
        self.groups.iter().filter(|group| group.columns.iter().any(|column| column.family.on_looks() == looks)).collect()
    }

    /// How many columns someone has taken from the show.
    #[must_use]
    pub fn taken(&self) -> usize {
        self.groups.iter().flat_map(|group| &group.columns).filter(|column| column.whose != Whose::Show && column.active).count()
    }
}

impl PhoneDesk {
    /// The families the chosen groups have among `of`, in order.
    #[must_use]
    pub fn families(&self, chosen: &[usize], of: &[Family]) -> Vec<Family> {
        of.iter().copied().filter(|family| chosen.iter().any(|n| self.groups.get(*n).is_some_and(|group| group.column(*family).is_some()))).collect()
    }

    /// The chosen groups' columns of `family`.
    #[must_use]
    pub fn columns(&self, chosen: &[usize], family: Family) -> Vec<&DeskColumn> {
        chosen.iter().filter_map(|n| self.groups.get(*n)?.column(family)).collect()
    }

    /// The buttons `family` offers the chosen groups: the first's, each by
    /// name, lit when it's live on every one of them.
    #[must_use]
    pub fn entries(&self, chosen: &[usize], family: Family) -> Vec<DeskEntry> {
        let columns = self.columns(chosen, family);
        let Some(first) = columns.first() else { return Vec::new() };
        first
            .entries
            .iter()
            .map(|entry| {
                let on_all = |held: fn(&DeskEntry) -> bool| columns.iter().all(|column| column.entries.iter().any(|each| each.name == entry.name && held(each)));
                DeskEntry { live: on_all(|each| each.live), held: on_all(|each| each.held), ..entry.clone() }
            })
            .collect()
    }

    /// `make` asked of each chosen group's column of `family` that has an
    /// entry named `entry` (the same palette has a different number in
    /// each column).
    #[must_use]
    pub fn press_entry(&self, chosen: &[usize], family: Family, entry: &str, make: impl Fn(u32, u32) -> DeskPress) -> Vec<DeskPress> {
        self.columns(chosen, family)
            .into_iter()
            .filter_map(|column| column.entries.iter().find(|each| each.name == entry).map(|each| make(column.id, each.id)))
            .collect()
    }

    /// `make` asked of each chosen group's column of `family`.
    #[must_use]
    pub fn press_columns(&self, chosen: &[usize], family: Family, make: impl Fn(&DeskColumn) -> DeskPress) -> Vec<DeskPress> {
        self.columns(chosen, family).into_iter().map(make).collect()
    }
}

/// Groups that belong together on a phone's group picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cluster {
    pub name: String,
    /// Indexes into [`PhoneDesk::groups`].
    pub members: Vec<usize>,
}

impl PhoneDesk {
    /// The groups gathered by their first word ("Tower 1", "Tower Row 2"
    /// and "Towers" together): first `Main`, every group alone and the
    /// head of each family of groups ("Towers"); then each family.
    #[must_use]
    pub fn clusters(&self, of: &[usize]) -> Vec<Cluster> {
        let stem = |name: &str| name.split_whitespace().next().unwrap_or("").trim_end_matches('s').to_lowercase();
        let mut families: Vec<(String, Vec<usize>)> = Vec::new();
        for n in of.iter().copied() {
            let key = stem(&self.groups[n].name);
            match families.iter_mut().find(|(each, _)| *each == key) {
                Some((_, members)) => members.push(n),
                None => families.push((key, vec![n])),
            }
        }
        let head = |members: &[usize]| members.iter().copied().find(|n| !self.groups[*n].name.contains(' '));
        let mut main = Cluster { name: "Main".to_owned(), members: Vec::new() };
        let mut rest = Vec::new();
        for (key, members) in families {
            if members.len() == 1 {
                main.members.push(members[0]);
                continue;
            }
            let name = match head(&members) {
                Some(n) => {
                    main.members.push(n);
                    self.groups[n].name.clone()
                }
                None => {
                    let mut letters = key.chars();
                    letters.next().map(|first| format!("{}{}s", first.to_uppercase(), letters.as_str())).unwrap_or_default()
                }
            };
            rest.push(Cluster { name, members });
        }
        main.members.sort_unstable();
        std::iter::once(main).chain(rest).collect()
    }
}

/// Who has the chosen groups' columns of a family, together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// The show plays them.
    Show,
    /// The auto mode does.
    Auto,
    /// A hand does, until the show's next clip.
    Yours,
    /// A hand does, past the show's next clips.
    Locked,
}

impl Hold {
    /// Who has `columns`, together: a hand's if a hand has any.
    #[must_use]
    pub fn of(columns: &[&DeskColumn]) -> Hold {
        let taken: Vec<&&DeskColumn> = columns.iter().filter(|column| column.active && column.whose != Whose::Show).collect();
        if taken.iter().any(|column| matches!(column.whose, Whose::Hand(_))) {
            if taken.iter().all(|column| column.locked) { Hold::Locked } else { Hold::Yours }
        } else if taken.is_empty() {
            Hold::Show
        } else {
            Hold::Auto
        }
    }
}

/// A column's parameter a phone sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeskParam {
    Level,
    Rate,
    Size,
    Phase,
}

/// A press on the phone's desk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DeskPress {
    Select { column: u32, entry: u32 },
    /// A hit held (`down`) or let go.
    Flash { column: u32, entry: u32, down: bool },
    /// Give the column back to the show.
    Release { column: u32 },
    Lock { column: u32, on: bool },
    Param { column: u32, param: DeskParam, value: f32 },
    /// Every column given back.
    ReleaseAll,
    /// The show has no desk: make one from the rig.
    MakeDesk,
    /// Add to the desk what the rig has that it doesn't.
    RefreshDesk,
}
