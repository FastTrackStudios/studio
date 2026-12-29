use std::collections::BTreeMap;

use crate::{BAND_NAME, BadProfile, Band, Bands, GENERAL, PROFILE, Profile, Profiles, nearest, ready};

/// The profile of a track in folders, from the inside out.
fn of(tracks: &[&str]) -> String {
    Profiles::factory().choose(None, tracks.iter().copied()).id.clone()
}

/// An EQ's values and words, a band at a time.
#[derive(Default)]
struct Held(BTreeMap<String, f64>, BTreeMap<String, String>);

impl Held {
    fn new() -> Self {
        // Without the two shelves a new one has.
        Self::default().with(0, &[("on", 0.0)]).with(1, &[("on", 0.0)])
    }

    fn with(mut self, band: usize, values: &[(&str, f64)]) -> Self {
        self.0.extend(values.iter().map(|(id, value)| (eq::band_id(id, band), *value)));
        self
    }

    fn bell(self, band: usize, hz: f64, gain: f64) -> Self {
        self.with(band, &[("on", 1.0), ("type", 0.0), ("freq", hz), ("gain", gain)])
    }

    fn called(mut self, band: usize, name: &str) -> Self {
        self.1.insert(eq::band_id(BAND_NAME, band), name.into());
        self
    }

    fn bands<'a>(&'a self, profile: &'a Profile) -> Bands<'a> {
        Bands {
            values: &self.0,
            texts: &self.1,
            profile,
        }
    }
}

fn kick() -> Profile {
    Profiles::factory().find("kick").expect("a kick").clone()
}

#[test]
fn every_profile_reads_and_every_region_has_one_word() {
    let all = Profiles::factory();
    assert_eq!(all.iter().len(), 19);
    for profile in all.iter() {
        assert!(!profile.regions.is_empty(), "{}", profile.id);
        assert_eq!(profile.tracks.is_empty(), profile.id == GENERAL, "{}", profile.id);
        for region in &profile.regions {
            let name = &region.name;
            assert!(
                name.chars().all(char::is_alphabetic) && name.starts_with(char::is_uppercase),
                "{name}"
            );
            // Where two overlap each has its own part, or no band is ever
            // called by the one in the other's shadow.
            assert_eq!(profile.at(region.middle()), Some(region), "{}: {name}", profile.id);
        }
    }
}

#[test]
fn any_list_of_kinds_is_searched_by_name() {
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    let (rooms, drums) = (names(&["Room", "Drum Room"]), names(&["Drums", "Drum Bus", "DB"]));
    let kinds = [("rooms", rooms.as_slice()), ("drums", drums.as_slice())];
    assert_eq!(nearest(kinds, ["Drum Room L"]), Some("rooms"));
    assert_eq!(nearest(kinds, ["In", "Drum Bus"]), Some("drums"), "its folder says it");
    assert_eq!(nearest(kinds, ["DB 2", "Rooms"]), Some("rooms"), "two letters come last");
    assert_eq!(nearest(kinds, ["DB 2"]), Some("drums"));
    assert_eq!(nearest(kinds, ["Tuba"]), None);
}

#[test]
fn a_track_gets_the_profile_its_name_says() {
    for (track, profile) in [
        ("Kick", "kick"),
        ("KickIn_2", "kick"),
        ("Kick 808", "kick-808"),
        ("Bass Drum", "kick"),
        ("Rooms", "rooms"),
        ("Drum Room L", "rooms"),
        ("Bass", "bass"),
        ("808", "bass"),
        ("SNR Top", "snare"),
        ("Floor Tom", "toms"),
        ("OHs", "cymbals"),
        ("HiHat", "cymbals"),
        ("Hi-Hat", "cymbals"),
        ("Electric GTR", "electric-guitar"),
        ("E-GTR L", "electric-guitar"),
        ("AC GTR", "acoustic-guitar"),
        ("Acoustic Guitar", "acoustic-guitar"),
        ("Keys", "piano"),
        ("Lead Vocal", "lead-vocal"),
        ("LEAD VOX BUS", "lead-vocal"),
        ("Lead Vocal Harmony", "backing-vocal"),
        ("BGVs", "backing-vocal"),
        ("Lead Synth", "synth-lead"),
    ] {
        assert_eq!(of(&[track]), profile, "{track}");
    }
}

#[test]
fn a_name_is_matched_by_whole_words() {
    for track in ["What", "John", "Snap", "Harp", "Abdomen", "Drums", "Mix Bus", "Lead", "", "  "] {
        assert_eq!(of(&[track]), GENERAL, "{track}");
    }
}

#[test]
fn a_track_that_says_nothing_gets_its_folders_profile() {
    assert_eq!(of(&["In", "Sum", "Kick", "Drums"]), "kick");
    assert_eq!(of(&["Top", "Sum", "Snare", "Drums"]), "snare");
    assert_eq!(of(&["Rhythm", "Electric GTR"]), "electric-guitar");
    assert_eq!(of(&["Kick", "Bass"]), "kick", "its own name first");
    assert_eq!(of(&["Room", "Drums"]), "rooms");
    assert_eq!(of(&["Close", "Drums"]), GENERAL);
}

#[test]
fn two_letters_count_when_nothing_says_it_in_full() {
    assert_eq!(of(&["BD 1", "Lead Vocal"]), "lead-vocal", "a breakdown");
    assert_eq!(of(&["BD", "Drums"]), "kick", "a bass drum");
    assert_eq!(of(&["OH L", "Drums"]), "cymbals");
}

#[test]
fn the_profile_kept_with_the_eq_comes_first() {
    let all = Profiles::factory();
    assert_eq!(all.choose(Some("snare"), ["Kick"]).id, "snare");
    assert_eq!(all.choose(Some("gone"), ["Kick"]).id, "kick", "one this computer hasn't got");
    assert_eq!(PROFILE, "profile");
}

#[test]
fn a_persons_own_file_adds_a_profile_or_takes_ones_place() {
    let mut all = Profiles::factory();
    let original = all.iter().len();
    let banjo =
        "name Banjo\ntracks (Banjo)\nregions ({name Twang, low 800, high 2000, usual cut} {name Skin, low 200, high 400, usual sweet})";
    all.add("banjo", banjo).expect("it reads");
    assert_eq!(all.iter().len(), original + 1);
    let found = all.choose(None, ["Banjo 2"]);
    assert_eq!((found.id.as_str(), found.low_cut), ("banjo", None));
    assert_eq!(found.regions[0].name, "Skin", "from low to high");
    all.add(
        "kick",
        "name Kick\ntracks (kick)\nregions ({name Boom, low 50, high 90, usual boost})",
    )
    .expect("it reads");
    assert_eq!(all.choose(None, ["Kick"]).regions.len(), 1);
    assert_eq!(all.iter().len(), original + 1);
}

#[test]
fn a_file_that_isnt_a_profile_says_why() {
    let mut all = Profiles::factory();
    let mut why = |regions: &str| {
        all.add("mine", &format!("name Mine\nregions ({regions})"))
            .expect_err("not a profile")
    };
    let region = "{name Mud, low 200, high 400, usual cut}";
    assert!(matches!(why("{name Mud"), BadProfile::Unreadable { .. }));
    assert_eq!(
        why(&format!("{region} {{name mud, low 500, high 600, usual cut}}")),
        BadProfile::Twice { region: "mud".into() }
    );
    let (low, high) = (400.0, 200.0);
    assert_eq!(
        why("{name Mud, low 400, high 200, usual cut}"),
        BadProfile::BadRange {
            region: "Mud".into(),
            low,
            high
        }
    );
    let many: String = (0..13).map(|i| format!("{{name R{i}, low 200, high 400, usual cut}} ")).collect();
    assert_eq!(why(&many), BadProfile::TooMany { count: 13 });
    assert_eq!(all, Profiles::factory(), "as they were");
}

#[test]
fn what_isnt_held_is_as_the_contract_has_it() {
    let (eq, kick) = (Held::default(), kick());
    let bands = eq.bands(&kick);
    let parameters = eq::parameters();
    for band in 0..eq::BANDS {
        let is = |id: &str| parameters[eq::band_position(band, id).expect("a band's")].default;
        // The shelves of a new EQ are at no one place.
        assert_eq!(bands.region(band), None, "band {band}");
        assert_eq!(bands.is_used(band), is(eq::id::BAND_ON) > 0.5);
    }
    assert_eq!(
        bands.of(&kick.regions[3]),
        Some(Band::Free(2)),
        "a high shelf at 2.5 kHz isn't the Knock"
    );
}

#[test]
fn a_band_is_called_as_the_region_it_is_in() {
    let kick = kick();
    let name = |hz: f64| Held::new().bell(4, hz, -3.0).bands(&kick).name(4).map(str::to_owned);
    assert_eq!(name(280.0).as_deref(), Some("Mud"));
    assert_eq!(name(3000.0).as_deref(), Some("Knock"));
    assert_eq!(name(1000.0), None, "it has no name for that");
    let snare = Profiles::factory().find("snare").expect("a snare").clone();
    let between = Held::new().bell(0, 300.0, 1.0).bell(1, 500.0, 1.0);
    assert_eq!([0, 1].map(|band| between.bands(&snare).name(band)), [Some("Body"), Some("Ring")]);
}

#[test]
fn a_name_given_by_hand_stays() {
    let kick = kick();
    let eq = Held::new()
        .bell(4, 280.0, -3.0)
        .called(4, " Beater ")
        .bell(5, 280.0, 0.0)
        .called(5, " ");
    assert_eq!(eq.bands(&kick).name(4), Some("Beater"));
    assert_eq!(eq.with(4, &[("freq", 3000.0)]).bands(&kick).name(4), Some("Beater"));
    let emptied = Held::new().bell(5, 280.0, 0.0).called(5, " ");
    assert_eq!(emptied.bands(&kick).name(5), Some("Mud"), "taken away, it is its region's again");
}

#[test]
fn a_shelf_or_a_cut_is_no_regions_until_it_is_called_so() {
    let kick = kick();
    let mud = kick.region("mud").expect("a mud");
    let shelf = Held::new().bell(4, 280.0, -3.0).with(4, &[("type", 1.0)]);
    assert_eq!(
        (shelf.bands(&kick).name(4), shelf.bands(&kick).of(mud)),
        (None, Some(Band::Free(0)))
    );
    let shelf = shelf.called(4, "Mud");
    assert_eq!(shelf.bands(&kick).of(mud), Some(Band::Existing(4)));
    let cut = shelf.with(4, &[("type", 3.0)]);
    assert_eq!(cut.bands(&kick).of(mud), Some(Band::Free(0)), "a low cut has nothing to turn");
}

#[test]
fn of_several_bands_the_one_called_so_is_the_regions_or_the_one_that_does_most() {
    let kick = kick();
    let mud = kick.region("Mud").expect("a mud");
    let eq = Held::new().bell(2, 260.0, -1.0).bell(3, 280.0, -4.0).bell(4, 290.0, 4.0);
    assert_eq!(eq.bands(&kick).of(mud), Some(Band::Existing(3)));
    let eq = eq.bell(5, 900.0, 0.0).called(5, "mud");
    assert_eq!(eq.bands(&kick).of(mud), Some(Band::Existing(5)));
    let elsewhere = Held::new().bell(2, 280.0, -1.0).called(2, "Knock");
    assert_eq!(elsewhere.bands(&kick).of(mud), Some(Band::Free(0)), "it is the Knock's");
}

#[test]
fn a_free_band_made_ready_is_the_regions() {
    for profile in Profiles::factory().iter() {
        for region in &profile.regions {
            let mut eq = Held::new().with(0, &[("type", 3.0), ("dynrange", -6.0), ("bypass", 1.0)]);
            assert_eq!(eq.bands(profile).of(region), Some(Band::Free(0)));
            let made = ready(region, 0);
            assert!(made.iter().all(|(id, _)| eq::position(id).is_some()), "{made:?}");
            eq.0.extend(made);
            let (bands, name) = (eq.bands(profile), region.name.as_str());
            assert_eq!(
                (bands.of(region), bands.name(0)),
                (Some(Band::Existing(0)), Some(name)),
                "{}",
                profile.id
            );
        }
    }
}

#[test]
fn with_every_band_in_use_there_is_none_for_a_region() {
    let kick = kick();
    let full = (0..eq::BANDS).fold(Held::new(), |eq, band| eq.bell(band, 1000.0, 1.0));
    assert_eq!(full.bands(&kick).of(&kick.regions[0]), None);
}

#[test]
fn an_eq_is_said_in_words() {
    let kick = kick();
    let held = Held::new()
        .bell(4, 280.0, -3.0)
        .bell(2, 1_240.0, 1.55)
        .bell(5, 3_200.0, 2.0)
        .called(5, "Beater")
        .with(6, &[("on", 1.0), ("type", 3.0), ("freq", 30.0)])
        .with(7, &[("on", 1.0), ("type", 0.0), ("freq", 90.0), ("gain", -0.01), ("bypass", 1.0)]);
    let said = held.bands(&kick).in_words();
    let by_hand = ["Bell +1.6 dB at 1.2 kHz", "Mud -3 dB at 280 Hz", "Beater +2 dB at 3.2 kHz"];
    assert_eq!(said[..3], by_hand);
    assert_eq!(said[3..], ["Low Cut at 30 Hz", "Weight 0 dB at 90 Hz, off"]);
}

#[test]
fn a_region_turned_is_its_bands_gain_or_all_a_new_band_needs() {
    let kick = kick();
    let held = Held::new().bell(4, 280.0, -3.0);
    let bands = held.bands(&kick);
    let of = |name| kick.region(name).expect("a kick has it");
    assert_eq!(bands.turned(of("Mud"), -5.0), [("gain_5".to_owned(), -5.0)]);
    let new = bands.turned(of("Click"), 2.0);
    assert_eq!(
        new.iter().filter(|(id, _)| id == "gain_1").collect::<Vec<_>>(),
        [&("gain_1".to_owned(), 2.0)]
    );
    let mut then = held.0.clone();
    then.extend(new);
    let then = Held(then, held.1.clone());
    assert_eq!(then.bands(&kick).of(of("Click")), Some(Band::Existing(0)));
}
