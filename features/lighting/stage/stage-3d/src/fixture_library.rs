//! The bridge from a fixture *document* to the output stage's profile.
//!
//! `ignition-fixture` reads `data/fixtures/*.json` and knows what a
//! fixture's channels are; `fixture_profile.rs` knows what the encoder
//! needs. This is the fifty lines between them, and the place the
//! project's DMX truth moved to.
//!
//! ## Why there is still a fallback
//!
//! `channel_map.rs` was the authority, and it says so in its own
//! comments: a model with no arm in that `match` had no channel map,
//! and a fixture with no channel map never lights — twenty-four of Room
//! 138's forty went dark for exactly that reason. Swapping an authority
//! for a directory of files is the kind of change that repeats that
//! failure quietly, so it is not a swap: the library is asked first and
//! the table answers for anything the library has no document for.
//!
//! `crates/ignition-fixture/tests/library_covers_the_venues.rs` is what
//! decides when the fallback can go. It asserts that every patched
//! fixture in every shipped venue resolves to a document with a mode
//! narrow enough to fit the address spacing the room itself left. While
//! that is green the fallback is dead code for the shipped venues, and
//! it stays anyway for the venue nobody has written a document for yet.

use crate::fixture_profile::{ColorWheelSlot, FixtureProfile};
use light_fixture::Library;

/// What resolving a patched fixture's model string produced.
#[derive(Debug, Clone)]
pub struct Resolved {
    /// How the encoder addresses this fixture's bytes.
    pub profile: FixtureProfile,
    /// The fixture type's console name — what a patch sheet should show
    /// in its type column. Empty when the hand-written table answered,
    /// which has no notion of a named type.
    pub fixture_type: String,
    /// The mode chosen, per `r[patch.type-modes]`. `legacy` when the
    /// table answered.
    pub mode: String,
    /// `manual`, `listing` or `guess` — how the chart was come by
    /// (`r[patch.type-confidence]`). Empty for the table, whose
    /// confidence nobody recorded per model.
    pub confidence: String,
}

/// The library, read once. A missing `data/fixtures` is an empty
/// library and the fallback carries everything — the desk still opens.
fn library() -> &'static Library {
    // layout:allow(static) the shipped fixture types, parsed once from the binary
    static LIBRARY: std::sync::OnceLock<Library> = std::sync::OnceLock::new();
    LIBRARY.get_or_init(|| {
        // The fixture types in this tree (`lighting-data`), unless the
        // working directory has its own `data/fixtures`.
        let library = if std::path::Path::new(light_fixture::library::DEFAULT_DIR).is_dir() {
            Library::load_default()
        } else {
            let root = lighting_data::root();
            let mut library = Library::load_dir(root.join(light_fixture::library::DEFAULT_DIR));
            library.load_aliases(root.join(light_fixture::library::ALIASES_FILE));
            library
        };
        for rejected in library.rejected() {
            tracing::warn!(
                path = %rejected.path.display(),
                message = %rejected.message,
                "a fixture document would not load; fixtures of that type will fall back"
            );
        }
        tracing::info!(types = library.types().len(), "fixture library loaded");
        library
    })
}

/// The output profile for a patched fixture.
///
/// `gap` is how many channels the room left before the next fixture in
/// the same universe — the venue's own statement of which mode this
/// fixture is in, since nothing records the mode directly. `None` for
/// the last fixture in a universe. See
/// [`light_fixture::FixtureType::mode_for_gap`].
///
/// `chosen` is the mode the venue says it's in, before any guess; a mode the
/// type hasn't got (or none) is guessed.
///
/// Returns the profile with the type, mode and confidence it resolved
/// to, so a patch sheet can show what was decided rather than leaving
/// the operator to guess at it.
#[must_use]
pub fn profile_for(manufacturer: &str, model: &str, chosen: &str, gap: Option<u16>) -> Option<Resolved> {
    if let Some(doc) = library().find(manufacturer, model)
        && let Some(mode) = doc
            .modes
            .contains_key(chosen)
            .then_some(chosen)
            .or_else(|| doc.mode_for(model, gap))
    {
        {
            let (map, complaints) = doc.channel_map(mode);
            for complaint in &complaints {
                tracing::warn!(
                    fixture = %doc.console_name,
                    mode = %complaint.mode,
                    channel = %complaint.channel,
                    message = %complaint.message,
                    "a line of this fixture's chart could not be read"
                );
            }
            if map.footprint > 0 {
                let wheel: Vec<ColorWheelSlot> = doc
                    .color_wheel(mode)
                    .into_iter()
                    .map(|slot| ColorWheelSlot::xy(&slot.name, slot.byte, slot.xy.0, slot.xy.1))
                    .collect();
                return Some(Resolved {
                    profile: FixtureProfile::from_channel_map(map)
                        .with_wheel(wheel)
                        .with_shutter(doc.shutter(mode)),
                    fixture_type: doc.console_name.clone(),
                    mode: mode.to_owned(),
                    confidence: doc.confidence.badge().to_owned(),
                });
            }
        }
    }
    // No document, or a document whose chart yields nothing addressable.
    // The hand-written table is what keeps the fixture lit.
    crate::channel_map::profile_for(manufacturer, model).map(|profile| Resolved {
        profile,
        fixture_type: String::new(),
        mode: "legacy".to_owned(),
        confidence: String::new(),
    })
}
