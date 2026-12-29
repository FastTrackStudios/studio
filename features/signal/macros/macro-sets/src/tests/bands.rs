//! An EQ's regions and its low cut.

use super::*;

/// What the band `cell` shows is on now.
fn band(song: &Song, cell: &Cell, id: &str) -> Option<f64> {
    let shown = cell.shown.expect("it shows its band");
    song.value(&shown.block.0.to_string(), &eq::band_id(id, shown.band.expect("it shows its band")))
}

/// A kick with an EQ on which nothing is done yet.
fn flat() -> Song {
    song().track("Kick").effect("eq", &[])
}

#[test]
fn a_region_stands_where_its_band_is() {
    let sets = sets();
    let song = song()
        .track("Kick")
        .effect("eq", &[("on_3", 1.0), ("freq_3", 90.0), ("gain_3", 3.0)]);
    let weight = song.cell(&sets, "Kick", "Weight");
    assert_eq!(weight.knob.value.get(), (3.0 + 12.0) / 24.0);
    assert_eq!(weight.says.as_deref(), Some("+3.0 dB"));
    let shown = weight.shown.expect("its band");
    assert_eq!((shown.block.0, shown.band), (1, Some(2)));
    // Only its gain: the band is there already.
    assert_eq!(weight.knob.targets.len(), 1);
    let gain = |to: f64| song.turned("Kick", &weight, to).value("1", "gain_3").expect("written");
    assert_eq!([gain(0.0), gain(1.0)], [-12.0, 12.0]);
}

#[test]
fn a_region_with_no_band_gets_one_that_is_off() {
    let sets = sets();
    let mut song = flat();
    let weight = song.cell(&sets, "Kick", "Weight");
    assert_eq!(weight.knob.value.get(), 0.5);
    assert_eq!(weight.says.as_deref(), Some("0.0 dB"));
    song.turn(&sets, "Kick", "Weight", 0.75);
    // A bell, over the middle of 60 to 145 Hz.
    let now = |song: &Song| ["on", "type", "freq", "gain"].map(|id| band(song, &weight, id).expect("written"));
    assert_eq!(now(&song), [1.0, 0.0, 93.0, 6.0]);
    assert_eq!(song.cell(&sets, "Kick", "Weight").says.as_deref(), Some("+6.0 dB"));
    song.turn(&sets, "Kick", "Weight", 0.5);
    let [on, _, _, gain] = now(&song);
    assert_eq!([on, gain], [0.0, 0.0], "off again");
}

/// The first two of a new EQ are its shelves, and in use.
#[test]
fn each_region_and_the_low_cut_get_a_band_of_their_own() {
    let sets = sets();
    let page = flat().page(&sets, "Kick");
    let of_the_eq = page.cells.iter().filter(|cell| moved(cell).contains("1"));
    let bands: Vec<usize> = of_the_eq
        .map(|cell| cell.shown.and_then(|shown| shown.band).expect("a band"))
        .collect();
    let own: BTreeSet<usize> = bands.iter().copied().collect();
    let regions = sets.profiles.choose(Some("kick"), []).regions.len();
    assert_eq!(bands.len(), regions + 1, "{:?}", names(&page));
    assert_eq!(own.len(), bands.len(), "{bands:?}");
    assert!(own.iter().all(|band| *band >= 2), "{bands:?}");
}

#[test]
fn a_band_a_macro_is_about_goes_to_no_other_also_while_it_is_off() {
    let sets = sets();
    let mut song = flat();
    song.turn(&sets, "Kick", "Knock", 0.9);
    song.turn(&sets, "Kick", "Knock", 0.5);
    let page = song.page(&sets, "Kick");
    let knock = page.cell("Knock").expect("there").shown.expect("its band");
    assert_eq!(band(&song, page.cell("Knock").expect("there"), "on"), Some(0.0));
    let others = page.cells.iter().filter(|cell| cell.knob.name != "Knock");
    let same: Vec<&str> = others
        .filter(|cell| cell.shown == Some(knock))
        .map(|cell| cell.knob.name.as_str())
        .collect();
    assert!(same.is_empty(), "{same:?} as well");
}

#[test]
fn with_every_band_in_use_a_region_without_one_isnt_offered() {
    let sets = sets();
    let ids: Vec<[String; 2]> = (0..eq::BANDS).map(|band| ["on", "freq"].map(|id| eq::band_id(id, band))).collect();
    let values: Vec<(&str, f64)> = ids
        .iter()
        .flat_map(|[on, freq]| [(on.as_str(), 1.0), (freq.as_str(), 15_000.0)])
        .collect();
    let page = song().track("Kick").effect("eq", &values).page(&sets, "Kick");
    assert!(page.cell("Weight").is_none() && page.cell("Low cut").is_none());
}

#[test]
fn the_low_cut_stands_at_its_frequency() {
    let sets = sets();
    let song = song()
        .track("Kick")
        .effect("eq", &[("on_3", 1.0), ("type_3", 3.0), ("freq_3", 60.0)]);
    let cut = song.cell(&sets, "Kick", "Low cut");
    assert_eq!(cut.says.as_deref(), Some("60.0 Hz"));
    let place = cut.knob.value.get();
    assert!(place > 0.0 && place < 1.0, "{place}");
    let hz = |to: f64| song.turned("Kick", &cut, to).value("1", "freq_3").expect("written");
    assert!(close(hz(0.0), 20.0) && hz(1.0) > 60.0, "{} {}", hz(0.0), hz(1.0));
    // As a hand has it: as far for an octave, wherever it is.
    let half = hz(0.5 * place);
    assert!((half - (20.0_f64 * 60.0).sqrt()).abs() < 1e-3, "{half}");
}

#[test]
fn a_low_cut_that_isnt_there_is_off_and_starts_at_the_bottom() {
    let sets = sets();
    let mut song = flat();
    let cut = song.cell(&sets, "Kick", "Low cut");
    assert_eq!((cut.knob.value.get(), cut.says.as_deref()), (0.0, Some("off")));
    song.turn(&sets, "Kick", "Low cut", 0.001);
    let [on, shape, hz] = ["on", "type", "freq"].map(|id| band(&song, &cut, id).expect("written"));
    assert_eq!([on, shape], [1.0, 3.0]);
    assert!((20.0..21.0).contains(&hz), "{hz}");
    song.turn(&sets, "Kick", "Low cut", 0.0);
    assert_eq!(band(&song, &cut, "on"), Some(0.0));
    assert_eq!(song.cell(&sets, "Kick", "Low cut").says.as_deref(), Some("off"));
}

/// The low cut is for the EQ that rescues, a region for the one that colours.
#[test]
fn of_two_eqs_each_takes_the_one_of_its_phase() {
    let sets = sets();
    let song = song()
        .track("Kick")
        .effect("eq", &[("on_3", 1.0), ("type_3", 3.0), ("freq_3", 40.0)])
        .effect("eq", &[("on_3", 1.0), ("freq_3", 3000.0), ("gain_3", 2.0)]);
    let page = song.page(&sets, "Kick");
    let of = |name: &str| moved(page.cell(name).expect(name)).into_iter().collect::<Vec<_>>();
    assert_eq!(of("Low cut"), ["1"]);
    assert_eq!(of("Weight"), ["2"]);
    assert_eq!(of("Knock"), ["2"]);
}

/// A macro that is about a region has the band that is there, whichever of
/// the EQs has it: not a second one over it on the first.
#[test]
fn a_macro_about_a_region_finds_its_band_in_any_of_the_eqs() {
    let mut sets = Sets::factory();
    sets.add("kick", "name Kick\nprofiles (kick)\nmacros (kick-weight)")
        .expect("it reads");
    let song = song()
        .track("Kick")
        .effect("eq", &[("on_3", 1.0), ("type_3", 3.0), ("freq_3", 30.0)])
        .effect("eq", &[("on_3", 1.0), ("freq_3", 90.0), ("gain_3", 3.0)]);
    let weight = song.cell(&sets, "Kick", "Weight");
    let first = weight.knob.targets.first().expect("it moves something");
    assert_eq!((first.block.as_str(), first.param.as_str()), ("2", "gain_3"));
}

/// A band somebody used for a narrow notch before.
#[test]
fn a_low_cut_doesnt_ring_like_what_its_band_was_before() {
    let sets = sets();
    let mut song = song().track("Kick").effect("eq", &[("on_3", 0.0), ("q_3", 14.0)]);
    let cut = song.cell(&sets, "Kick", "Low cut");
    song.turn(&sets, "Kick", "Low cut", 0.5);
    let q = band(&song, &cut, "q").expect("written");
    assert!((0.5..=1.0).contains(&q), "{q}");
}

/// Its bands can't be read, so it isn't moved; another comes in once.
#[test]
fn beside_a_model_of_an_old_desk_one_eq_comes_in() {
    let sets = sets();
    let mut song = song().track("Kick").effect("eq", &[("model", 1.0)]);
    for name in ["Weight", "Knock", "Weight"] {
        song.turn(&sets, "Kick", name, 0.7);
    }
    assert_eq!(song.effects("Kick").iter().filter(|effect| **effect == "eq").count(), 2);
}

/// What the folder's macro has got ready on the track inside is no one
/// else's there.
#[test]
fn a_band_a_folders_macro_moves_isnt_offered_to_the_tracks_own() {
    // A named EQ recipe reaches inside a folder. The generic regions
    // describe only the track's own EQ.
    let mut sets = sets();
    sets.add("kick", "name Kick\nprofiles (kick)\nmacros (kick-mud regions)")
        .expect("a set");
    let mut song = song().folder("Kick").track("Kick In").effect("eq", &[]).chosen("kick");
    song.turn(&sets, "Kick", "Mud", 0.8);
    song.turn(&sets, "Kick", "Mud", 0.5);
    let params = |cell: &Cell| -> BTreeSet<String> {
        let own = cell.knob.targets.iter().filter(|target| target.block == "1");
        own.map(|target| target.param.clone()).collect()
    };
    let folders = params(&song.cell(&sets, "Kick", "Mud"));
    assert!(!folders.is_empty());
    for cell in &song.page(&sets, "Kick In").cells {
        assert!(folders.is_disjoint(&params(cell)), "{} has it too", cell.knob.name);
    }
}

/// Moved on the EQ itself, the tile reads what plays.
#[test]
fn a_region_reads_what_its_band_is_on() {
    let sets = sets();
    let mut song = flat();
    song.turn(&sets, "Kick", "Weight", 0.75);
    let gain = song.cell(&sets, "Kick", "Weight").knob.targets[0].param.clone();
    let set = ChainAction::SetBlockParameter {
        layer: MAIN.to_owned(),
        block: "1".to_owned(),
        parameter: gain,
        value: -2.0,
    };
    song.does(song.owner("Kick"), set);
    assert_eq!(song.cell(&sets, "Kick", "Weight").says.as_deref(), Some("-2.0 dB"));
}
