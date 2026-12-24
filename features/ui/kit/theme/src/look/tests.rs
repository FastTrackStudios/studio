use frame::theme::runtime::Theme;

use super::*;

fn theme(vars: &str) -> Theme {
    let src = format!("<Document><Variables modes=\"dark\">{vars}</Variables></Document>");
    Theme::from_markup(&src, spec::schema(), None).expect("compiles")
}

#[test]
fn the_default_is_the_built_in_fts_pack_read_with_nothing_to_fall_back_on() {
    let fts = Look::fts();
    assert_eq!(
        (fts.pack.as_str(), fts.name.as_str(), fts.brightness),
        ("fts", "console", Brightness::Dark)
    );
    assert_eq!(fts.chrome.accent, Color::hex("#38bdf8").unwrap());
    assert_eq!(fts.hues.drums[0], Color::hex("#ef4444").unwrap(), "the kick");
    assert_eq!(fts.type_.ui, "Inter");
    assert_eq!(fts.radii.control, 3.0);
}

#[test]
fn a_pack_that_leaves_tokens_out_keeps_its_own_colours_through_the_spec_and_the_base_past_it() {
    let fts = Look::fts();
    let t = theme(r##"<Var name="surface.raised" value="#202020" /><Var name="accent" value="#ff8800" />"##);
    let look = Look::read(&t, Some(&fts)).expect("reads");
    assert_eq!(look.chrome.surface_raised, Color::hex("#202020").unwrap(), "set");
    // `mixer.strip` falls back to `surface.raised` in the spec: the pack's.
    assert_eq!(look.mixer.strip, Color::hex("#202020").unwrap());
    // `transport.button_on` → `control.active` → `accent`: the pack's.
    assert_eq!(look.transport.button_on, Color::hex("#ff8800").unwrap());
    // `mute` has no fallback in the spec: the base's.
    assert_eq!(look.states.mute, fts.states.mute);
}

#[test]
fn a_token_of_the_wrong_kind_or_out_of_range_or_unset_is_named_and_nothing_panics() {
    let fts = Look::fts();
    let t = theme(r##"<Var name="accent" value="12" /><Var name="clip.alpha" value="4" /><Var name="font.ui" value="#ffffff" />"##);
    let Err(LookError::Tokens(errors)) = Look::read(&t, Some(&fts)) else {
        panic!("refused")
    };
    assert!(
        errors.contains(&TokenError::WrongKind {
            token: "accent",
            wants: Kind::Color,
            found: "the number 12".into()
        }),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, TokenError::OutOfRange { token: "clip.alpha", .. })),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|e| matches!(e, TokenError::WrongKind { token: "font.ui", .. })),
        "{errors:?}"
    );
    // With no base, everything the pack doesn't reach is missing.
    let err = Look::read(&theme(r##"<Var name="text" value="#ffffff" />"##), None).expect_err("incomplete");
    assert!(err.tokens().contains(&"mute") && !err.tokens().contains(&"text"), "{err}");
}

#[test]
fn a_pack_that_wont_read_is_an_error_not_a_panic() {
    let missing = Look::open(Path::new("/nowhere/at/all"), None, Some(&Look::fts()));
    assert!(matches!(missing, Err(LookError::Pack(_))));
    let broken = Look::from_sources(
        "name x\nspec 2\nthemes {\n  a { layers (themes/a) }\n}\n",
        &[("themes/a/t.frame", "<Document><Oops")],
        None,
        None,
    );
    assert!(matches!(broken, Err(LookError::Pack(pack::Error::Compile(_)))), "{broken:?}");
    let newer = Look::from_sources("name x\nspec 99\n", &[], None, None);
    assert!(matches!(newer, Err(LookError::Pack(pack::Error::Spec { wants: 99, .. }))));
}

#[test]
fn every_token_a_look_reads_is_in_the_spec_and_every_colour_is_listed_by_its_token() {
    for token in Look::tokens() {
        assert!(in_spec(token), "{token} is not in the spec");
    }
    let fts = Look::fts();
    assert_eq!(fts.color("editor.cc_1"), Some(fts.hues.cc[1]));
    assert_eq!(fts.color("progress.played"), Some(fts.progress.played));
    assert_eq!(fts.color("no.such.token"), None);
}

#[test]
fn a_track_colour_is_its_own_unless_the_look_snaps_it_to_the_palette() {
    let mut look = (*Look::fts()).clone();
    let odd = Color::rgb(250, 10, 20);
    assert_eq!(look.track(Some(odd)), odd);
    assert_eq!(look.track(None), look.tracks.none);
    look.tracks.snap = true;
    assert_eq!(look.track(Some(odd)), look.tracks.palette[0], "nearest the red");
}

#[test]
fn colours_parse_mix_and_measure() {
    assert_eq!(Color::hex("#fff"), Some(Color::rgb(255, 255, 255)));
    assert_eq!(Color::hex("#00000080").map(Color::css), Some("rgba(0, 0, 0, 0.502)".into()));
    assert_eq!(Color::hex("nope"), None);
    let (black, white) = (Color::rgb(0, 0, 0), Color::rgb(255, 255, 255));
    assert!((black.contrast(white) - 21.0).abs() < 0.01);
    assert_eq!(black.mix(white, 0.5), Color::rgb(128, 128, 128));
    assert!(black.distance(white) > 0.99 && black.distance(black) == 0.0);
}

#[test]
fn a_window_finds_the_built_in_pack_or_one_added_to_its_themes_folder() {
    // The built-in pack, or (a development build) the same pack read from its folder.
    let found = Look::find(None, "fts", None).unwrap();
    assert!(Arc::ptr_eq(&found, &Look::fts()) || Look::fts_here().is_some_and(|here| Arc::ptr_eq(&found, &here)));
    assert!(matches!(
        Look::find(None, "fts", Some("neon")),
        Err(LookError::Pack(pack::Error::NoTheme(..)))
    ));
    assert!(matches!(Look::find(None, "ableton", None), Err(LookError::NoPack { .. })));
    // A pack a person added: a folder in the themes folder.
    let themes = std::env::temp_dir().join(format!("look-find-{}", std::process::id()));
    let folder = themes.join("studio-mine-theme");
    std::fs::create_dir_all(folder.join("themes")).unwrap();
    std::fs::write(
        folder.join("pack.styx"),
        "name mine\nspec 2\nthemes {\n  night { title Night, layers (themes/night.frame), mode dark }\n}\n",
    )
    .unwrap();
    std::fs::write(
        folder.join("themes/night.frame"),
        r##"<Document><Variables modes="dark"><Var name="accent" value="#ff00ff" /></Variables></Document>"##,
    )
    .unwrap();
    let mine = Look::find(Some(&themes), "mine", None);
    std::fs::remove_dir_all(&themes).unwrap();
    let mine = mine.expect("found and read");
    assert_eq!(
        (mine.pack.as_str(), mine.name.as_str(), mine.chrome.accent),
        ("mine", "night", Color::rgb(255, 0, 255))
    );
    assert_eq!(mine.states.mute, Look::fts().states.mute, "the rest from the default");
}

/// In a development build FTS is read from its folder in the source tree:
/// the same look as the one built in, and one a window can watch (its
/// files are the look's source), so editing them redraws it, no rebuild.
#[test]
fn fts_in_development_is_read_from_its_folder_as_the_built_in_one() {
    let here = Look::find(None, fts_theme::NAME, None).expect("FTS");
    if std::env::var_os("STUDIO_FTS").is_some() || !cfg!(debug_assertions) {
        return;
    }
    let (folder, layers) = here.source.clone().expect("read from its folder: a look a window watches");
    assert_eq!(folder, std::path::PathBuf::from(fts_theme::FOLDER));
    assert!(!layers.is_empty());
    let built_in = Look::fts();
    assert_eq!(here.colors(), built_in.colors(), "the same look as the one built in");
    assert_eq!(
        (here.pack.as_str(), here.name.as_str()),
        (built_in.pack.as_str(), built_in.name.as_str())
    );
}
