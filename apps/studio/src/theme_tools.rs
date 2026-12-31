//! A theme pack's own tool profile (`tool-profile.json` in its folder: a
//! `tool::Profile`, which built-in tool a press takes up where): asked
//! about once, the answer remembered beside your Keymaps folder. Yes puts
//! its picks over the window's mouse map while the theme is on; your own
//! bindings stay as they are.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;

use dioxus::prelude::*;
use timeline_view_model::tools;

use crate::screen::Screen;

/// The tools a theme may pick from: built-in ones, never a file's code.
const KNOWN: [&str; 11] = [
    tools::DRAG,
    tools::RULER,
    tools::ENVELOPE,
    tools::LANE_HEIGHT,
    tools::REORDER,
    tools::PANEL,
    tools::BANDS,
    tools::OPEN,
    tools::CLIPS,
    tools::PAN,
    tools::ZOOM,
];
/// The longest a profile may be, bytes.
const MOST: u64 = 65_536;

/// A profile, and the file its answer is kept in: a changed one is asked
/// about again.
#[derive(Debug, Clone, PartialEq)]
struct Offered {
    answer: String,
    profile: tool::Profile,
}

/// The profile the pack in `folder` ships, if it's one a window can use.
fn offered(folder: &Path, theme: &str) -> Option<Offered> {
    let file = folder.join("tool-profile.json");
    if file.metadata().ok()?.len() > MOST {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    let profile: tool::Profile = serde_json::from_str(&text)
        .inspect_err(|why| tracing::warn!(%why, "theme: its tool profile wasn't read"))
        .ok()?;
    let usable = !profile.picks.is_empty() && profile.picks.iter().all(|pick| KNOWN.contains(&pick.tool.as_str()));
    usable.then(|| {
        let mut key = std::collections::hash_map::DefaultHasher::new();
        (folder, theme, text).hash(&mut key);
        Offered {
            answer: format!("{:016x}", key.finish()),
            profile,
        }
    })
}

/// What was said to it before.
fn remembered(choices: &Path, offer: &Offered) -> Option<bool> {
    std::fs::read_to_string(choices.join(&offer.answer)).ok()?.trim().parse().ok()
}

fn remember(choices: &Path, offer: &Offered, yes: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(choices)?;
    std::fs::write(choices.join(&offer.answer), yes.to_string())
}

const BUTTON: &str =
    "flex:1;padding:12px 14px;border:1px solid #2a2c31;border-radius:6px;background:#26282d;color:#e8e9ec;font-size:13px;cursor:pointer;";
const FIRST: &str = "border-color:#3b82f6;background:#3b82f6;color:#fff;";

/// The question, when the theme on ships a profile nobody has answered; and
/// the profile a yes puts on.
#[component]
pub(crate) fn Ask() -> Element {
    let screen: Screen = use_context();
    let timeline_view::LookProfile(mut on) = use_context();
    let look = ::theme::current::use_look();
    // Answers given in this window, for one whose folder can't be written.
    let mut said = use_signal(HashMap::<String, bool>::new);
    let from = (look.source.as_ref().map(|source| source.0.clone()), look.name.clone());
    let offer = use_memo(use_reactive!(|from| offered(from.0.as_deref()?, &from.1)))();
    let choices = screen
        .platform
        .keymaps
        .as_ref()
        .map(|keymaps| keymaps.with_file_name("Tool choices"));
    let answer = offer.as_ref().and_then(|offer| {
        let before = said.read().get(&offer.answer).copied();
        before.or_else(|| remembered(choices.as_deref()?, offer))
    });
    let next = offer.as_ref().filter(|_| answer == Some(true)).map(|offer| offer.profile.clone());
    use_effect(use_reactive!(|next| {
        if *on.peek() != next {
            on.set(next);
        }
    }));
    let Some(offer) = offer.filter(|_| answer.is_none()) else {
        return rsx! {};
    };
    let (title, name) = (look.title.clone(), offer.profile.name.clone());
    let answered = move |yes: bool| {
        if let Some(choices) = &choices
            && let Err(why) = remember(choices, &offer, yes)
        {
            tracing::warn!(%why, "theme: the answer about its tools wasn't kept");
        }
        said.write().insert(offer.answer.clone(), yes);
    };
    rsx! { Question { title, name, answered } }
}

#[component]
fn Question(title: String, name: String, answered: EventHandler<bool>) -> Element {
    crate::screen::use_dialog_keys();
    rsx! {
        div { role:"dialog", "aria-modal":"true", tabindex:"0", "data-testid":"theme-tools-ask",
            style:"position:absolute;inset:0;z-index:119;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted:move |event| async move { let _ = event.set_focus(true).await; },
            onkeydown:move |e:KeyboardEvent| {
                e.stop_propagation();
                if e.key() == Key::Named(NamedKey::Escape) { answered.call(false); }
            },
            crate::dialogs::Escape { close:move |()| answered.call(false) }
            div { style:"display:flex;flex-direction:column;gap:16px;width:400px;max-width:94%;padding:24px;box-sizing:border-box;background:#1b1c20;border:1px solid #2a2c31;color:#e8e9ec;border-radius:10px;font-size:13px;",
                strong { style:"font-size:15px;font-weight:600;", "Use “{name}” with {title}?" }
                div { style:"display:flex;gap:10px;",
                    button { "data-testid":"theme-tools-no", style:BUTTON, onclick:move |_| answered.call(false), "Keep my tools" }
                    button { "data-testid":"theme-tools-yes", style:"{BUTTON}{FIRST}", onclick:move |_| answered.call(true), "Use its tools" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(profile: &str) -> tempfile::TempDir {
        let folder = tempfile::tempdir().expect("a folder");
        std::fs::write(folder.path().join("tool-profile.json"), profile).expect("written");
        folder
    }

    #[test]
    fn a_themes_profile_is_offered_until_its_answered_and_again_when_it_changes() {
        let folder = pack(r#"{"name":"Zones","picks":[{"over":"item","tool":"fts.pan"}]}"#);
        let choices = folder.path().join("Tool choices");
        let offer = offered(folder.path(), "dark").expect("offered");
        assert_eq!(offer.profile.picks[0].tool, tools::PAN);
        assert_eq!(remembered(&choices, &offer), None, "nobody has said");
        remember(&choices, &offer, false).expect("kept");
        assert_eq!(remembered(&choices, &offer), Some(false), "a no is an answer too");
        std::fs::write(
            folder.path().join("tool-profile.json"),
            r#"{"name":"Zones","picks":[{"over":"lane","tool":"fts.pan"}]}"#,
        )
        .expect("written");
        let changed = offered(folder.path(), "dark").expect("offered");
        assert_eq!(remembered(&choices, &changed), None, "another profile is another question");
        assert_ne!(
            offered(folder.path(), "light").expect("offered").answer,
            changed.answer,
            "each theme's own"
        );
    }

    #[test]
    fn a_profile_naming_a_tool_that_isnt_built_in_is_never_offered() {
        for profile in [
            r#"{"name":"Mine","picks":[{"over":"item","tool":"ext.splitter"}]}"#,
            r#"{"name":"None","picks":[]}"#,
            "not a profile",
        ] {
            assert_eq!(offered(pack(profile).path(), "dark"), None, "{profile}");
        }
        assert_eq!(offered(Path::new("nowhere"), "dark"), None);
    }
}
