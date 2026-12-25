//! The show's desk as a phone shows it: its columns gathered by the group
//! they play on (Front, Movers, Wall…), each group's columns in the order a
//! person reaches for them (level, colour, position, beam, FX, hits), and
//! what a press asks for. Plain values: the app makes them from the desk
//! and what's live, and turns a [`DeskPress`] into the `playback.*` action.

/// What a column's buttons set, as the phone groups them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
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
    /// The library effect it runs, when it's an FX palette.
    pub effect: Option<String>,
    /// What it means live (`hit`, `build`, `stop`, `final`, `big`…).
    pub tags: Vec<String>,
}

/// Who has a column now.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Whose {
    /// The show's timeline (or nothing has touched it).
    Show,
    Auto,
    /// A person (this one or another), by name.
    Hand(String),
}

/// One column: one group's one family.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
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
        self.column(Family::Colour)
            .and_then(|column| column.entries.iter().find(|entry| entry.live))
            .map(|entry| entry.swatch.clone())
            .unwrap_or_default()
    }

    /// The level it's at: its level column's live entry's, times the
    /// column's master; none when nothing of it is live.
    #[must_use]
    pub fn level(&self) -> Option<f32> {
        let column = self.column(Family::Level)?;
        let entry = column.entries.iter().find(|entry| entry.live)?;
        Some(if entry.off {
            0.0
        } else {
            entry.level.unwrap_or(1.0) * column.level
        })
    }

    /// Someone has taken a column of it from the show.
    #[must_use]
    pub fn taken(&self) -> bool {
        self.columns.iter().any(|column| column.whose != Whose::Show && column.active)
    }
}

/// The desk, by group. Empty: the show has none yet (one is made from the
/// rig on the first press of [`DeskPress::MakeDesk`]).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct PhoneDesk {
    pub groups: Vec<DeskGroup>,
    /// Its saved looks, in order.
    pub looks: Vec<crate::looks::PhoneLook>,
    /// Its energy levels, calmest first; none: [`crate::busk::ENERGIES`].
    pub levels: Vec<String>,
    /// The library's effects with their tags.
    pub library: Vec<(String, Vec<String>)>,
    /// The tags each kind's palette selects (a kind not here: its name).
    pub live_fx: Vec<(crate::live_fx::FxKind, Vec<String>)>,
    /// The colour presets, in order (made from the palettes when the desk
    /// names none: [`presets_from`]).
    pub presets: Vec<ColourPreset>,
    /// The venue's stage points (its focus points), by name: where lead
    /// can be.
    pub points: Vec<String>,
    /// The show's colour palettes: name and swatch (what a colour preset
    /// is made of).
    pub colours: Vec<(String, String)>,
    /// Whether the presets are the desk's own (else made from the
    /// colours: [`presets_from`]).
    pub own_presets: bool,
    /// Ignition's library looks, to seed the desk's from.
    pub library_looks: Vec<crate::library_looks::LibraryLook>,
    /// The song's Ignition plan and intent cues (the session's desk), their
    /// JSON: what AUTO's Plan mode plays.
    pub plan: String,
    pub cues: String,
    /// The person's generic live actions (`<data dir>/studio/lighting/actions`),
    /// laid over the factory's: what an action plays where the look has
    /// nothing for it ([`PhoneDesk::action_choices`]).
    #[serde(default)]
    pub user_actions: ignition_library::actions::Actions,
    /// The position entries that aim at a point on the stage, and where.
    #[serde(default)]
    pub stage: Vec<StagePoint>,
    /// Whether an edit of the looks or presets can be taken back, and the
    /// last one taken back done again ([`crate::live_fx::LightAsk::Undo`]).
    #[serde(default)]
    pub can_undo: bool,
    #[serde(default)]
    pub can_redo: bool,
    /// There's a show to go back to: the song has lighting of its own.
    #[serde(default)]
    pub show: bool,
}

/// A position entry's point on the stage, metres.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct StagePoint {
    /// The entry's name.
    pub name: String,
    /// From the centre line, stage right (the audience's left) negative.
    pub across: f32,
    /// Towards the audience.
    pub down: f32,
}

/// What a live action plays now and where that came from.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActionChoices {
    pub choices: Vec<crate::live_fx::Tagged>,
    /// The look's own, or a generic action (the person's or the factory's).
    pub source: Option<ignition_library::actions::Source>,
    /// The generic action's name (`Generic Hit`); empty for the look's own.
    pub name: String,
}

/// A colour preset: its name and its colours, each a colour palette's name
/// and its swatch.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct ColourPreset {
    pub name: String,
    pub colours: Vec<(String, String)>,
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
                None => groups.push(DeskGroup {
                    name,
                    columns: vec![column],
                }),
            }
        }
        for group in &mut groups {
            group.columns.sort_by_key(|column| column.family);
        }
        PhoneDesk {
            groups,
            ..PhoneDesk::default()
        }
    }

    /// Its energy levels, calmest first.
    #[must_use]
    pub fn levels(&self) -> Vec<String> {
        if self.levels.is_empty() {
            crate::busk::default_levels()
        } else {
            self.levels.clone()
        }
    }

    /// The saved look of this name.
    #[must_use]
    pub fn look_named(&self, name: &str) -> Option<&crate::looks::PhoneLook> {
        self.looks.iter().find(|look| look.name == name)
    }

    /// The groups with a column of the Looks tab (`looks`) or the FX tab.
    #[must_use]
    pub fn groups_for(&self, looks: bool) -> Vec<&DeskGroup> {
        self.groups
            .iter()
            .filter(|group| group.columns.iter().any(|column| column.family.on_looks() == looks))
            .collect()
    }

    /// How many columns someone has taken from the show.
    #[must_use]
    pub fn taken(&self) -> usize {
        self.groups
            .iter()
            .flat_map(|group| &group.columns)
            .filter(|column| column.whose != Whose::Show && column.active)
            .count()
    }
}

impl PhoneDesk {
    /// The families the chosen groups have among `of`, in order.
    #[must_use]
    pub fn families(&self, chosen: &[usize], of: &[Family]) -> Vec<Family> {
        of.iter()
            .copied()
            .filter(|family| {
                chosen
                    .iter()
                    .any(|n| self.groups.get(*n).is_some_and(|group| group.column(*family).is_some()))
            })
            .collect()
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
                let on_all = |held: fn(&DeskEntry) -> bool| {
                    columns
                        .iter()
                        .all(|column| column.entries.iter().any(|each| each.name == entry.name && held(each)))
                };
                DeskEntry {
                    live: on_all(|each| each.live),
                    held: on_all(|each| each.held),
                    ..entry.clone()
                }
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
            .filter_map(|column| {
                column
                    .entries
                    .iter()
                    .find(|each| each.name == entry)
                    .map(|each| make(column.id, each.id))
            })
            .collect()
    }

    /// `make` asked of each chosen group's column of `family`.
    #[must_use]
    pub fn press_columns(&self, chosen: &[usize], family: Family, make: impl Fn(&DeskColumn) -> DeskPress) -> Vec<DeskPress> {
        self.columns(chosen, family).into_iter().map(make).collect()
    }
}

/// Groups that belong together on a phone's group picker.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
        let mut main = Cluster {
            name: "Main".to_owned(),
            members: Vec::new(),
        };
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
                    letters
                        .next()
                        .map(|first| format!("{}{}s", first.to_uppercase(), letters.as_str()))
                        .unwrap_or_default()
                }
            };
            rest.push(Cluster { name, members });
        }
        main.members.sort_unstable();
        std::iter::once(main).chain(rest).collect()
    }
}

/// Who has the chosen groups' columns of a family, together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
        let taken: Vec<&&DeskColumn> = columns
            .iter()
            .filter(|column| column.active && column.whose != Whose::Show)
            .collect();
        if taken.iter().any(|column| matches!(column.whose, Whose::Hand(_))) {
            if taken.iter().all(|column| column.locked) {
                Hold::Locked
            } else {
                Hold::Yours
            }
        } else if taken.is_empty() {
            Hold::Show
        } else {
            Hold::Auto
        }
    }
}

/// A column's parameter a phone sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DeskParam {
    Level,
    Rate,
    Size,
    Phase,
    /// Seconds its next select fades in over.
    Fade,
}

/// A press on the phone's desk.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DeskPress {
    Select {
        column: u32,
        entry: u32,
    },
    /// A hit held (`down`) or let go.
    Flash {
        column: u32,
        entry: u32,
        down: bool,
    },
    /// Give the column back to the show.
    Release {
        column: u32,
    },
    Lock {
        column: u32,
        on: bool,
    },
    Param {
        column: u32,
        param: DeskParam,
        value: f32,
    },
    /// Every column given back.
    ReleaseAll,
    /// The show has no desk: make one from the rig.
    MakeDesk,
    /// Add to the desk what the rig has that it doesn't.
    RefreshDesk,
}

/// Words a wash group's name has ("Front Wash", "Back Pars", "Wall"),
/// and words of groups that aren't washes (movers, spots).
const WASH_WORDS: [&str; 10] = ["wash", "front", "back", "wall", "par", "bar", "flood", "strip", "cyc", "batten"];
const NOT_WASH_WORDS: [&str; 5] = ["mover", "spot", "beam", "head", "profile"];
/// Words of a warm colour, a blue and a slow breathing effect.
const WARM_WORDS: [&str; 8] = ["warm", "amber", "cto", "gold", "orange", "tungsten", "candle", "peach"];
const BLUE_WORDS: [&str; 4] = ["blue", "navy", "congo", "indigo"];
const BREATHE_WORDS: [&str; 7] = ["breath", "breathe", "swell", "pulse", "sine", "fade", "wave"];

/// The walk-in's and blue out's level.
pub const WALK_IN_LEVEL: f32 = 0.35;
pub const BLUE_OUT_LEVEL: f32 = 0.2;

fn has_word(name: &str, words: &[&str]) -> bool {
    let name = name.to_lowercase();
    words.iter().any(|word| name.contains(word))
}

/// A swatch's red, green and blue, 0 to 1 (`#rrggbb`).
fn rgb(css: &str) -> Option<(f32, f32, f32)> {
    let hex = css.strip_prefix('#')?;
    let byte = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok().map(|b| f32::from(b) / 255.0);
    Some((byte(0)?, byte(2)?, byte(4)?))
}

/// A swatch's hue, degrees, and its saturation, 0 to 1.
fn hue(css: &str) -> Option<(f32, f32)> {
    let (r, g, b) = rgb(css)?;
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let chroma = max - min;
    let saturation = if max > 0.0 { chroma / max } else { 0.0 };
    if chroma < 1e-3 {
        return Some((0.0, saturation));
    }
    let h = if max == r {
        60.0 * ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / chroma + 2.0)
    } else {
        60.0 * ((r - g) / chroma + 4.0)
    };
    Some((h, saturation))
}

/// How warm (amber) an entry is: by its name, else its swatch.
fn warmth(entry: &DeskEntry) -> f32 {
    if has_word(&entry.name, &WARM_WORDS) {
        return 2.0;
    }
    match entry.swatch.as_slice() {
        [one] => hue(one).map_or(0.0, |(h, s)| if (15.0..=50.0).contains(&h) && s > 0.3 { 1.0 + s } else { 0.0 }),
        _ => 0.0,
    }
}

/// How blue an entry is: by its name, else its swatch.
fn blueness(entry: &DeskEntry) -> f32 {
    if has_word(&entry.name, &BLUE_WORDS) {
        return 2.0;
    }
    match entry.swatch.as_slice() {
        [one] => hue(one).map_or(0.0, |(h, s)| if (200.0..=250.0).contains(&h) && s > 0.4 { 1.0 + s } else { 0.0 }),
        _ => 0.0,
    }
}

/// The colour presets the palettes make when the desk names none, each the
/// colours it holds in hue order: Warm (reds to ambers), Cool (greens to
/// blues and purples), Song (every colour, as the show has them), Mono
/// (the whites and the unsaturated). A preset with no colour isn't made.
#[must_use]
pub fn presets_from(colours: &[(String, String)]) -> Vec<ColourPreset> {
    let with: Vec<(String, String, f32, f32)> = colours
        .iter()
        .filter_map(|(name, css)| hue(css).map(|(h, s)| (name.clone(), css.clone(), h, s)))
        .collect();
    let make = |name: &str, keep: &dyn Fn(f32, f32) -> bool| {
        let mut picked: Vec<&(String, String, f32, f32)> = with.iter().filter(|(_, _, h, s)| keep(*h, *s)).collect();
        picked.sort_by(|a, b| a.2.total_cmp(&b.2));
        ColourPreset {
            name: name.to_owned(),
            colours: picked.into_iter().map(|(n, c, _, _)| (n.clone(), c.clone())).collect(),
        }
    };
    let song = ColourPreset {
        name: "Song".to_owned(),
        colours: colours.to_vec(),
    };
    [
        make("Warm", &|h, s| s > 0.3 && (h < 60.0 || h >= 330.0)),
        make("Cool", &|h, s| s > 0.3 && (90.0..300.0).contains(&h)),
        song,
        make("Mono", &|_, s| s <= 0.3),
    ]
    .into_iter()
    .filter(|preset| !preset.colours.is_empty())
    .collect()
}

/// One effect running on a group: its FX column live.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Running {
    pub group: String,
    pub column: u32,
    /// The entry live (its name).
    pub name: String,
    pub rate: f32,
    pub size: f32,
    pub phase: f32,
}

/// What playing an FX item asks of the desk.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FxRun {
    /// A press as it is.
    Press(DeskPress),
    /// The column has no entry running library effect `effect`: add one
    /// (a desk change, one undo step), then select it.
    Add { column: u32, effect: String },
    /// The column has no entry running library effect `effect`: flash it
    /// down by name (`playback.flash_effect`), a one-shot's, over the show;
    /// the desk and the column's owner untouched.
    AddFlashed { column: u32, effect: String },
    /// That flash let go.
    FlashEffectOff { column: u32, effect: String },
}

impl PhoneDesk {
    /// The groups a held look lights: the main groups (each alone, or the
    /// head of its family) with a level and a colour, the washes among
    /// them when the names say which (never the movers when there are
    /// others).
    #[must_use]
    pub fn wash_groups(&self) -> Vec<usize> {
        let all: Vec<usize> = (0..self.groups.len()).collect();
        let main = self
            .clusters(&all)
            .into_iter()
            .next()
            .map(|cluster| cluster.members)
            .unwrap_or_default();
        let lit: Vec<usize> = main
            .into_iter()
            .filter(|n| self.groups[*n].column(Family::Level).is_some() && self.groups[*n].column(Family::Colour).is_some())
            .collect();
        let washes: Vec<usize> = lit
            .iter()
            .copied()
            .filter(|n| has_word(&self.groups[*n].name, &WASH_WORDS))
            .collect();
        if !washes.is_empty() {
            return washes;
        }
        let not_movers: Vec<usize> = lit
            .iter()
            .copied()
            .filter(|n| !has_word(&self.groups[*n].name, &NOT_WASH_WORDS))
            .collect();
        if not_movers.is_empty() { lit } else { not_movers }
    }

    /// The best entry of `family` the groups' columns share by `score`
    /// (none scoring above 0: none).
    fn best(&self, chosen: &[usize], family: Family, score: impl Fn(&DeskEntry) -> f32) -> Option<String> {
        let mut entries = self.entries(chosen, family);
        entries.retain(|entry| !entry.off && !entry.flash && score(entry) > 0.0);
        entries.sort_by(|a, b| score(b).total_cmp(&score(a)));
        entries.first().map(|entry| entry.name.clone())
    }

    /// `chosen`'s level at `level`: the preset nearest it, the column's
    /// master bringing it there.
    fn level_presses(&self, chosen: &[usize], level: f32) -> Vec<DeskPress> {
        let mut out = Vec::new();
        for n in chosen {
            let Some(column) = self.groups[*n].column(Family::Level) else {
                continue;
            };
            let near = |e: &&DeskEntry| (e.level.unwrap_or(1.0) - level).abs();
            let Some(preset) = column
                .entries
                .iter()
                .filter(|e| !e.off && !e.flash)
                .min_by(|a, b| near(a).total_cmp(&near(b)))
            else {
                continue;
            };
            let sets = preset.level.unwrap_or(1.0).max(f32::EPSILON);
            out.push(DeskPress::Select {
                column: column.id,
                entry: preset.id,
            });
            out.push(DeskPress::Param {
                column: column.id,
                param: DeskParam::Level,
                value: (level / sets).clamp(0.0, 1.0),
            });
        }
        out
    }

    /// The presses that hold the stage when the show has no saved look of
    /// `hold`'s name, made from what the desk has (never an effect of its
    /// own), laid over what plays (nothing given back: the engine hides the
    /// show under a hold, and letting go gives back these columns alone,
    /// [`PhoneDesk::hold_columns`]):
    /// - walk-in: the washes in their warmest colour at about a third, a
    ///   slow breathing effect on them when the desk has one, the rest out;
    /// - blue out: the washes in their bluest colour, dim, the rest out;
    /// - black out: every group's level column out.
    ///
    /// `fade`: seconds each select fades in over, 0 a cut.
    #[must_use]
    pub fn hold_presses(&self, hold: crate::busk::Hold, fade: f32) -> Vec<DeskPress> {
        use crate::busk::Hold;
        let mut out = Vec::new();
        let washes = self.wash_groups();
        let colour = |out: &mut Vec<DeskPress>, score: fn(&DeskEntry) -> f32| {
            // Each wash by its own best, so a group without the colour the
            // others share still gets the nearest it has.
            for n in &washes {
                if let Some(name) = self.best(&[*n], Family::Colour, score) {
                    out.extend(self.press_entry(&[*n], Family::Colour, &name, |column, entry| DeskPress::Select { column, entry }));
                }
            }
        };
        match hold {
            Hold::WalkIn => {
                colour(&mut out, warmth);
                out.extend(self.level_presses(&washes, WALK_IN_LEVEL));
                let breathes = |entry: &DeskEntry| {
                    if has_word(&entry.name, &BREATHE_WORDS) || entry.effect.as_deref().is_some_and(|e| has_word(e, &BREATHE_WORDS)) {
                        1.0
                    } else {
                        0.0
                    }
                };
                if let Some(name) = self.best(&washes, Family::Fx, breathes) {
                    out.extend(self.press_entry(&washes, Family::Fx, &name, |column, entry| DeskPress::Select { column, entry }));
                }
            }
            Hold::BlueOut => {
                colour(&mut out, blueness);
                out.extend(self.level_presses(&washes, BLUE_OUT_LEVEL));
            }
            Hold::BlackOut => {}
        }
        // Every other group out (all of them, a black out).
        let lit: Vec<usize> = if hold == Hold::BlackOut { Vec::new() } else { washes.clone() };
        for (_, group) in self.groups.iter().enumerate().filter(|(n, _)| !lit.contains(n)) {
            let Some(column) = group.column(Family::Level) else { continue };
            match column.entries.iter().find(|entry| entry.off) {
                Some(off) => out.push(DeskPress::Select {
                    column: column.id,
                    entry: off.id,
                }),
                None => out.push(DeskPress::Param {
                    column: column.id,
                    param: DeskParam::Level,
                    value: 0.0,
                }),
            }
        }
        // Always said, a cut too: a column keeps the fade its last look came
        // in over, and a black out would take as long.
        let selected: Vec<u32> = out
            .iter()
            .filter_map(|press| {
                if let DeskPress::Select { column, .. } = press {
                    Some(*column)
                } else {
                    None
                }
            })
            .collect();
        let fades = selected.into_iter().map(|column| DeskPress::Param {
            column,
            param: DeskParam::Fade,
            value: fade,
        });
        out = fades.chain(out).collect();
        out
    }

    /// The columns `hold`'s presses take ([`PhoneDesk::hold_presses`]):
    /// what letting it go gives back, and nothing else.
    #[must_use]
    pub fn hold_columns(&self, hold: crate::busk::Hold) -> Vec<u32> {
        let mut columns: Vec<u32> = self
            .hold_presses(hold, 0.0)
            .iter()
            .filter_map(|press| match press {
                DeskPress::Select { column, .. } | DeskPress::Param { column, .. } => Some(*column),
                _ => None,
            })
            .collect();
        columns.sort_unstable();
        columns.dedup();
        columns
    }

    /// Every effect running: each group's FX column with an entry live.
    #[must_use]
    pub fn running(&self) -> Vec<Running> {
        self.groups
            .iter()
            .filter_map(|group| {
                let column = group.column(Family::Fx)?;
                let live = column.entries.iter().find(|entry| entry.live && !entry.off)?;
                Some(Running {
                    group: group.name.clone(),
                    column: column.id,
                    name: live.name.clone(),
                    rate: column.rate,
                    size: column.size,
                    phase: column.phase,
                })
            })
            .collect()
    }

    /// What running library effect `effect` on the chosen groups asks:
    /// each group's FX column's entry running it selected, or one added.
    #[must_use]
    pub fn library_run(&self, chosen: &[usize], effect: &str) -> Vec<FxRun> {
        self.columns(chosen, Family::Fx)
            .into_iter()
            .map(
                |column| match column.entries.iter().find(|entry| entry.effect.as_deref() == Some(effect)) {
                    Some(entry) => FxRun::Press(DeskPress::Select {
                        column: column.id,
                        entry: entry.id,
                    }),
                    None => FxRun::Add {
                        column: column.id,
                        effect: effect.to_owned(),
                    },
                },
            )
            .collect()
    }

    /// Everything that can play live, with its tags: the desk's hits and
    /// effects by name (an entry's tags joined across the groups that have
    /// it; an FX entry also tagged with its effect's), then the library's
    /// effects the desk doesn't already name.
    #[must_use]
    pub fn candidates(&self) -> Vec<crate::live_fx::Tagged> {
        use crate::live_fx::{FxItem, Tagged};
        let mut out: Vec<Tagged> = Vec::new();
        for column in self
            .groups
            .iter()
            .flat_map(|group| &group.columns)
            .filter(|c| matches!(c.family, Family::Hit | Family::Fx))
        {
            for entry in column.entries.iter().filter(|e| !e.off) {
                let mut tags = entry.tags.clone();
                if let Some(effect) = &entry.effect
                    && let Some((_, own)) = self.library.iter().find(|(name, _)| name == effect)
                {
                    tags.extend(own.iter().cloned());
                }
                let item = FxItem::Entry(entry.name.clone());
                match out.iter_mut().find(|each| each.item == item) {
                    Some(each) => each.tags.extend(tags),
                    None => out.push(Tagged { item, tags }),
                }
            }
        }
        let named: Vec<String> = self
            .groups
            .iter()
            .flat_map(|g| &g.columns)
            .flat_map(|c| &c.entries)
            .filter_map(|e| e.effect.clone())
            .collect();
        out.extend(
            self.library
                .iter()
                .filter(|(name, _)| !named.contains(name))
                .map(|(name, tags)| Tagged {
                    item: FxItem::Effect(name.clone()),
                    tags: tags.clone(),
                }),
        );
        for each in &mut out {
            each.tags.sort();
            each.tags.dedup();
        }
        out
    }

    /// The tags the desk's palette of `kind` selects.
    #[must_use]
    pub fn kind_tags(&self, kind: crate::live_fx::FxKind) -> Vec<String> {
        self.live_fx
            .iter()
            .find(|(each, _)| *each == kind)
            .map_or_else(|| vec![kind.tag().to_owned()], |(_, tags)| tags.clone())
    }

    /// The palette of `kind` while look `look` plays: the desk's tags,
    /// the look's added, what carries a tag it leaves out left out.
    #[must_use]
    pub fn palette(&self, kind: crate::live_fx::FxKind, look: Option<&str>) -> crate::live_fx::Palette {
        let mut any = self.kind_tags(kind);
        let over = look
            .and_then(|name| self.look_named(name))
            .and_then(|look| look.fx.iter().find(|(each, _, _)| *each == kind));
        for tag in over.map_or(&[][..], |(_, include, _)| include.as_slice()) {
            if !any.contains(tag) {
                any.push(tag.clone());
            }
        }
        crate::live_fx::Palette {
            any,
            not: over.map(|(_, _, exclude)| exclude.clone()).unwrap_or_default(),
        }
    }

    /// What `kind` can play while `look` plays.
    #[must_use]
    pub fn choices(&self, kind: crate::live_fx::FxKind, look: Option<&str>) -> Vec<crate::live_fx::Tagged> {
        self.palette(kind, look).of(&self.candidates())
    }

    /// What `kind` can play while `look` plays at `energy`: when `look` is
    /// one of Ignition's library looks, its palette's band at `energy`
    /// (light hits low, heavy at the top; `library_looks::in_band`), else
    /// [`PhoneDesk::choices`].
    #[must_use]
    pub fn choices_at(&self, kind: crate::live_fx::FxKind, look: Option<&str>, energy: f32) -> Vec<crate::live_fx::Tagged> {
        self.action_choices(kind, look, energy).choices
    }

    /// [`PhoneDesk::choices_at`] and where they came from, resolved look →
    /// user → factory (docs/ignition/README.md, "The generic actions"): the
    /// look's own (a library look's band, or a desk look's palette) when it
    /// finds something; else the generic action's band over the desk's
    /// effects; else the generic action's named library effects at the
    /// energy (so an action always has something to play).
    #[must_use]
    pub fn action_choices(&self, kind: crate::live_fx::FxKind, look: Option<&str>, energy: f32) -> ActionChoices {
        use crate::library_looks::{action_of, in_band, of_band};
        use crate::live_fx::{FxItem, FxKind, Tagged};
        use ignition_library::actions::{self, Resolved, Source};
        let library = ignition_library::Library::shared();
        let all = self.choices(kind, look);
        let action = action_of(kind);
        let library_look = look.and_then(|name| library.look_named(name)).map(|(_, l)| l);
        let own = match library_look {
            Some(l) if l.palettes.get(action).is_some_and(|b| !b.is_empty()) => in_band(l, kind, energy, &all),
            Some(_) => Vec::new(),
            None => all.clone(),
        };
        if !own.is_empty() {
            return ActionChoices {
                choices: own,
                source: Some(Source::Look),
                name: String::new(),
            };
        }
        let Some(Resolved::Generic { source, action: generic }) = actions::generic(&self.user_actions, &library.actions, action) else {
            return ActionChoices {
                choices: all,
                source: None,
                name: String::new(),
            };
        };
        let tagged = if kind == FxKind::Final {
            Vec::new()
        } else {
            actions::band_at(&generic.palettes, energy)
                .map(|b| of_band(b, kind, &all))
                .unwrap_or_default()
        };
        let choices = if tagged.is_empty() {
            let (names, weight) = match kind {
                FxKind::Final => (generic.crash.clone(), "heavy".to_owned()),
                _ => actions::named_at(generic, energy)
                    .map(|b| (b.names.clone(), b.weight.clone()))
                    .unwrap_or_default(),
            };
            names
                .into_iter()
                .map(|name| Tagged {
                    item: FxItem::Effect(name),
                    tags: vec![kind.tag().to_owned(), weight.clone()],
                })
                .collect()
        } else {
            tagged
        };
        ActionChoices {
            choices,
            source: Some(source),
            name: generic.name.clone(),
        }
    }

    /// The generic action `action` (`stop-groove`…) as the person's or the
    /// factory's layer has it, and which.
    #[must_use]
    pub fn generic_action(&self, action: &str) -> Option<(ignition_library::actions::Source, &ignition_library::ActionDefault)> {
        match ignition_library::actions::generic(&self.user_actions, &ignition_library::Library::shared().actions, action)? {
            ignition_library::actions::Resolved::Generic { source, action } => Some((source, action)),
            ignition_library::actions::Resolved::Look(_) => None,
        }
    }

    /// [`PhoneDesk::item_presses`] on the columns of `groups` only (a hit
    /// clipped by focus and energy, `library_looks::hit_groups`); letting
    /// go releases it everywhere.
    #[must_use]
    pub fn item_presses_on(&self, item: &crate::live_fx::FxItem, down: bool, groups: &[String]) -> Vec<FxRun> {
        if !down {
            return self.item_presses(item, down);
        }
        let allowed = self.columns_of(groups);
        self.item_presses(item, down)
            .into_iter()
            .filter(|run| match run {
                FxRun::Press(DeskPress::Flash { column, .. } | DeskPress::Select { column, .. } | DeskPress::Release { column })
                | FxRun::Add { column, .. }
                | FxRun::AddFlashed { column, .. }
                | FxRun::FlashEffectOff { column, .. } => allowed.contains(column),
                FxRun::Press(_) => true,
            })
            .collect()
    }

    /// [`PhoneDesk::strength_presses`] on the columns of `groups` only.
    #[must_use]
    pub fn strength_presses_on(&self, item: &crate::live_fx::FxItem, strength: f32, groups: &[String]) -> Vec<DeskPress> {
        let allowed = self.columns_of(groups);
        self.strength_presses(item, strength)
            .into_iter()
            .filter(|press| matches!(press, DeskPress::Param { column, .. } if allowed.contains(column)))
            .collect()
    }

    /// The columns of the groups named.
    fn columns_of(&self, groups: &[String]) -> Vec<u32> {
        self.groups
            .iter()
            .filter(|g| groups.contains(&g.name))
            .flat_map(|g| g.columns.iter().map(|c| c.id))
            .collect()
    }

    /// The columns an item plays in: each group's hit or FX column with an
    /// entry of its name (an entry), or running it (an effect; every FX
    /// column, an entry added where there's none).
    fn item_entries(&self, item: &crate::live_fx::FxItem) -> Vec<(u32, Option<u32>, bool)> {
        use crate::live_fx::FxItem;
        let mut out = Vec::new();
        for column in self.groups.iter().flat_map(|group| &group.columns) {
            match item {
                FxItem::Entry(name) if matches!(column.family, Family::Hit | Family::Fx) => {
                    if let Some(entry) = column.entries.iter().find(|e| e.name == *name) {
                        out.push((column.id, Some(entry.id), entry.flash));
                    }
                }
                FxItem::Effect(effect) if column.family == Family::Fx => {
                    let entry = column.entries.iter().find(|e| e.effect.as_deref() == Some(effect.as_str()));
                    out.push((column.id, entry.map(|e| e.id), false));
                }
                _ => {}
            }
        }
        out
    }

    /// What playing `item` (down) or letting it go asks: a flash entry
    /// flashed; a latched one selected, its column given back on letting
    /// go; a library effect selected on every FX column (added where a
    /// column has no entry running it).
    #[must_use]
    pub fn item_presses(&self, item: &crate::live_fx::FxItem, down: bool) -> Vec<FxRun> {
        let effect = match item {
            crate::live_fx::FxItem::Effect(effect) => Some(effect.clone()),
            crate::live_fx::FxItem::Entry(_) => None,
        };
        self.item_entries(item)
            .into_iter()
            // Flashed, a latching entry too: a hit, fill or build plays over
            // the show while it's down and takes no column from it (a select
            // would, and a release would leave it the hand's).
            .filter_map(|(column, entry, _)| match (entry, down) {
                (Some(entry), down) => Some(FxRun::Press(DeskPress::Flash { column, entry, down })),
                (None, true) => Some(FxRun::AddFlashed {
                    column,
                    effect: effect.clone().unwrap_or_default(),
                }),
                (None, false) => effect.clone().map(|effect| FxRun::FlashEffectOff { column, effect }),
            })
            .collect()
    }

    /// `item`'s strength (a build, a swell): its columns' level and size.
    #[must_use]
    pub fn strength_presses(&self, item: &crate::live_fx::FxItem, strength: f32) -> Vec<DeskPress> {
        let value = strength.clamp(0.0, 1.0);
        self.item_entries(item)
            .into_iter()
            .flat_map(|(column, _, _)| {
                [
                    DeskPress::Param {
                        column,
                        param: DeskParam::Level,
                        value,
                    },
                    DeskPress::Param {
                        column,
                        param: DeskParam::Size,
                        value,
                    },
                ]
            })
            .collect()
    }

    /// Every effect column's speed times `by` (half or double time), within
    /// the desk's range: one that runs nothing now too, or its next effect
    /// would run at the time it was left at.
    #[must_use]
    pub fn speed_presses(&self, by: f32) -> Vec<DeskPress> {
        let columns = self.groups.iter().filter_map(|group| group.column(Family::Fx));
        columns.map(|column| speed_press(column.id, column.rate * by)).collect()
    }

    /// The running effects' speed times `by`: those a look just recalled set
    /// to its own.
    #[must_use]
    pub fn running_speed_presses(&self, by: f32) -> Vec<DeskPress> {
        let running = self.running().into_iter();
        running.map(|running| speed_press(running.column, running.rate * by)).collect()
    }
}

fn speed_press(column: u32, rate: f32) -> DeskPress {
    DeskPress::Param {
        column,
        param: DeskParam::Rate,
        value: rate.clamp(0.125, 8.0),
    }
}

/// Words of a front (key) group's name, and of a back, side or rim one.
const FRONT_WORDS: [&str; 5] = ["front", "key", "face", "foh", "audience"];
const BACK_WORDS: [&str; 4] = ["back", "rim", "side", "cyc"];

/// The front light's level at each focus step, and the back light's
/// (none: the back as the look has it): Dark, Silhouette, Ambient, Lead
/// (the rest; the lead's front is full), All.
const FRONT_AT: [f32; 5] = [0.0, 0.0, 0.3, 0.3, 1.0];
const BACK_AT: [Option<f32>; 5] = [None, Some(1.0), None, None, None];

impl PhoneDesk {
    /// The front (key) groups and the back ones, by their names.
    #[must_use]
    pub fn front_and_back(&self) -> (Vec<usize>, Vec<usize>) {
        let with_level = |n: &usize| self.groups[*n].column(Family::Level).is_some();
        let named = |words: &[&str]| {
            (0..self.groups.len())
                .filter(|n| with_level(n) && has_word(&self.groups[*n].name, words))
                .collect::<Vec<_>>()
        };
        (named(&FRONT_WORDS), named(&BACK_WORDS))
    }

    /// The front-light layer the focus fader plays by default (a look
    /// recorded at that focus has its own): the front groups at the
    /// focus's level, tweened between its steps; at LEAD the groups
    /// covering a lead point (`lead`) full; at SILHOUETTE the back up.
    #[must_use]
    pub fn focus_layer(&self, focus: f32, lead: &[usize]) -> Vec<DeskPress> {
        let (front, back) = self.front_and_back();
        let place = focus.clamp(0.0, 1.0) * 4.0;
        let (lo, t) = ((place.floor() as usize).min(3), place - place.floor().min(3.0));
        let at = |table: &[f32; 5]| table[lo] + (table[lo + 1] - table[lo]) * t;
        let mut out = Vec::new();
        let lead_full = |n: usize| -> f32 {
            // Only at and toward LEAD; ALL is full anyway.
            let lead_weight = 1.0 - ((place - 3.0).abs()).min(1.0);
            at(&FRONT_AT) + (1.0 - at(&FRONT_AT)) * if lead.contains(&n) { lead_weight } else { 0.0 }
        };
        for n in &front {
            out.extend(self.level_presses(&[*n], lead_full(*n)));
        }
        let back_level = BACK_AT[lo].map(|a| a * (1.0 - t)).or_else(|| BACK_AT[lo + 1].map(|b| b * t));
        if let Some(level) = back_level {
            out.extend(self.level_presses(&back, level));
        }
        out
    }

    /// Movers on lead: each group with a position entry named for a lead
    /// point aims at one (the venue's focus-point palettes), the groups
    /// shared round the points in turn.
    #[must_use]
    pub fn lead_aim(&self, leads: &[String]) -> Vec<DeskPress> {
        if leads.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut turn = 0;
        for group in &self.groups {
            let Some(column) = group.column(Family::Position) else { continue };
            let aims: Vec<&DeskEntry> = leads
                .iter()
                .filter_map(|lead| column.entries.iter().find(|entry| entry.name == *lead))
                .collect();
            if aims.is_empty() {
                continue;
            }
            let entry = aims[turn % aims.len()];
            turn += 1;
            out.push(DeskPress::Select {
                column: column.id,
                entry: entry.id,
            });
        }
        out
    }
}
