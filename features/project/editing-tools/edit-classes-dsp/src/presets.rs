//! The presets shipped as data. Each number cites where old Studio had it
//! as code (`6985ad98f` unless said).

use editing::{ClassLabel, ClassSpec, Preset};

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

fn class(label: &str, tokens: &[&str], contains: &[&str]) -> ClassSpec {
    ClassSpec {
        tokens: words(tokens),
        contains: words(contains),
        ..ClassSpec::new(label)
    }
}

/// The lane every tom shares.
pub const TOMS: &str = "Toms";
/// The drums preset's fallback lane: cymbals, hats, rooms, returns.
pub const OTHER: &str = "Other";

/// A drum kit, as old Studio edited one:
///
/// - **Names** (`daw-edit/src/drums.rs:55` `drum_family`, `:213`
///   `folder_role`, `:236` `is_kit_folder`, `:270` `is_trigger_name`,
///   `:262` `is_unused_name`, `:283` `tom_number`): `K`/`KL`/kick, `S`/`SR`/
///   snare, stick, clap, `T1`–`T4`/tom, `H`/hh, hat, `R`/ride, `C`/crash,
///   china, splash; overheads, rooms, cymbals, verbs and `OH`, `AMB` are the
///   rest; `Drums`, `Drum`, `Kit`, `Drum Kit`, `Drumkit` are the kit
///   itself; `Trig`/`Trigger` a key track; `unused` parks a track.
/// - **Lanes** (`drums.rs:93` `LaneRole`, top to bottom Other, Toms,
///   Snare, Kick; only Kick, Snare and Toms detect; toms split by member).
/// - **Notes** (`DRUMS_HITS_MIDI`, `engine-edit/src/hits_midi.rs`): kick 36,
///   snare 38, toms 45, 47, 41, 43.
/// - **Leveling** (`DRUMS_LEVEL`, `engine-edit/src/drum_level.rs`): kick
///   75 %, snare 60 %, toms 50 %.
/// - **Fundamental bands** (`engine-core/src/fundamental.rs:63`): kick
///   35–110 Hz, snare 120–330 Hz, toms 55–300 Hz.
/// - **Groove slot banks** (`editing/src/drums.rs` `Piece::shift`): kick
///   0, snare 1, toms 2, the rest 3 (twelve slots each).
#[must_use]
pub fn drums() -> Preset {
    let toms = ClassLabel::new(TOMS);
    let other = ClassLabel::new(OTHER);
    let tom = |n: u8, note: u8| ClassSpec {
        note: Some(note),
        consistency: Some(50.0),
        band_hz: Some((55.0, 300.0)),
        slot_bank: 2,
        splits_members: true,
        order: 1,
        lane: Some(toms.clone()),
        ..class(&format!("Tom {n}"), &[&format!("t{n}")], &[])
    };
    let not_detected = |label: &str, tokens: &[&str], contains: &[&str]| ClassSpec {
        detects: false,
        slot_bank: 3,
        order: 0,
        lane: Some(other.clone()),
        ..class(label, tokens, contains)
    };
    Preset {
        name: "drums".to_owned(),
        classes: vec![
            ClassSpec {
                note: Some(36),
                consistency: Some(75.0),
                band_hz: Some((35.0, 110.0)),
                slot_bank: 0,
                order: 3,
                ..class("Kick", &["k", "kl"], &["kick", "bass drum"])
            },
            ClassSpec {
                note: Some(38),
                consistency: Some(60.0),
                band_hz: Some((120.0, 330.0)),
                slot_bank: 1,
                order: 2,
                ..class("Snare", &["s", "sr"], &["snare", "stick", "clap"])
            },
            tom(1, 45),
            tom(2, 47),
            tom(3, 41),
            tom(4, 43),
            // A tom with no number: its lane's, by the word.
            ClassSpec { note: None, ..tom(0, 0) }.with_label_and_words(TOMS, &[], &["tom"]),
            not_detected("Hi-hat", &["h"], &["hh", "hat"]),
            not_detected("Ride", &["r"], &["ride"]),
            not_detected("Cymbals", &["c"], &["crash", "china", "splash"]),
            not_detected(OTHER, &["oh", "ohs", "amb", "ambience"], &["overhead", "room", "cymbal", "verb"]),
        ],
        fallback: Some(other.clone()),
        group_folders: words(&["drums", "drum", "kit", "drum kit", "drumkit"]),
        key_tokens: words(&["trig", "trigger"]),
        parked: words(&["unused"]),
        settings: editing::Patch::default(),
        detect: editing::DetectPatch::default(),
    }
}

/// What a percussion track with no instrument in its name is.
pub const HITS: &str = "Hits";

/// Percussion, and any part struck or plucked that a kit doesn't name: a
/// class an instrument, every mic of it the same one, all of them found. A
/// name nothing claims is found as [`HITS`].
#[must_use]
pub fn percussion() -> Preset {
    let hits = ClassLabel::new(HITS);
    let shaken = |label: &str, tokens: &[&str], contains: &[&str]| ClassSpec {
        consistency: Some(50.0),
        ..class(label, tokens, contains)
    };
    let skin = |label: &str, contains: &[&str], band: (f64, f64)| ClassSpec {
        band_hz: Some(band),
        ..shaken(label, &[], contains)
    };
    Preset {
        name: "percussion".to_owned(),
        classes: vec![
            shaken("Shaker", &["shk"], &["shaker", "maraca", "cabasa", "egg", "ganza"]),
            shaken("Tambourine", &["tamb"], &["tambo", "pandeiro"]),
            shaken("Claps", &[], &["clap", "snap"]),
            skin("Congas", &["conga", "tumba", "quinto"], (90.0, 350.0)),
            skin("Bongos", &["bongo"], (200.0, 600.0)),
            skin("Djembe", &["djembe", "doumbek", "darbuka"], (60.0, 300.0)),
            skin("Cajon", &["cajon"], (60.0, 250.0)),
            skin("Timbales", &["timbale"], (150.0, 500.0)),
            shaken("Bells", &["bell"], &["cowbell", "agogo", "triangle"]),
            shaken("Stomps", &[], &["stomp"]),
            shaken("Blocks", &["block"], &["woodblock", "clave", "guiro", "temple block"]),
            shaken(HITS, &[], &[]),
        ],
        fallback: Some(hits),
        group_folders: words(&["percussion", "perc"]),
        key_tokens: words(&["trig", "trigger"]),
        parked: words(&["unused"]),
        ..Preset::default()
    }
}

trait Relabel {
    fn with_label_and_words(self, label: &str, tokens: &[&str], contains: &[&str]) -> ClassSpec;
}

impl Relabel for ClassSpec {
    fn with_label_and_words(self, label: &str, tokens: &[&str], contains: &[&str]) -> ClassSpec {
        ClassSpec {
            label: ClassLabel::new(label),
            tokens: words(tokens),
            contains: words(contains),
            ..self
        }
    }
}

/// Every preset shipped, by name.
#[must_use]
pub fn all() -> Vec<Preset> {
    vec![Preset::plain(), drums(), percussion()]
}

/// A shipped preset by its name.
#[must_use]
pub fn named(name: &str) -> Option<Preset> {
    all().into_iter().find(|p| p.name == name)
}
