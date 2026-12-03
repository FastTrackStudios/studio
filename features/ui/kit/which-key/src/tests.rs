use action_call::Call;
use key_bindings::{Label, Profile};

use super::*;

/// `z t` (described), `z x` (an id not served), `z p v` (a further group),
/// and `z` labelled "Zoom".
fn bindings() -> KeyBindings {
    let bind = |notation: &str, action: &str, description: Option<&str>| Binding {
        keys: Keys::parse(notation).expect("keys"),
        context: Context::Global,
        run: Call::new(action),
        description: description.map(str::to_owned),
    };
    let profile = Profile {
        name: "Mine".into(),
        bindings: vec![bind("z t", "command.toggle_tracks", Some("Toggle tracks")), bind("z x", "40295", None), bind("z p v", "command.fit", None)],
        labels: vec![Label { keys: Keys::parse("z").expect("keys"), label: "Zoom".into() }, Label { keys: Keys::parse("z p").expect("keys"), label: "Project".into() }],
    };
    KeyBindings::from_profiles(vec![profile], Some("Mine".into()))
}

fn served(binding: &Binding) -> bool {
    binding.run.name.starts_with("command.")
}

#[test]
fn after_a_prefix_it_lists_what_follows_with_unserved_ones_dimmed() {
    let z = Keys::parse("z").expect("keys");
    let which = WhichKey::of(&bindings(), &Context::Main, &z, served).expect("z opens a group");
    assert_eq!((which.title.as_str(), which.typed.as_str()), ("Zoom", "z"));
    assert_eq!(heading(&which), "z  Zoom");
    let row = |key: &str, label: &str, group, available| Entry { key: key.into(), label: label.into(), group, available };
    assert_eq!(
        which.entries,
        [row("p", "Project", true, true), row("t", "Toggle tracks", false, true), row("x", "40295", false, false)],
        "a group by its label, a binding by its description, else what it runs"
    );
}

#[test]
fn nothing_typed_or_nothing_following_shows_nothing() {
    assert_eq!(WhichKey::of(&bindings(), &Context::Main, &Keys(Vec::new()), served), None);
    assert_eq!(WhichKey::of(&bindings(), &Context::Main, &Keys::parse("q").expect("keys"), served), None);
    let untitled = WhichKey::of(&bindings(), &Context::Main, &Keys::parse("z p").expect("keys"), served).expect("z p opens a group");
    assert_eq!(untitled.title, "Project");
}

fn render(app: fn() -> Element) -> String {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_panel_draws_each_row_and_is_hidden_not_gone_when_nothing_is_pending() {
    fn showing() -> Element {
        let which = WhichKey::of(&bindings(), &Context::Main, &Keys::parse("z").expect("keys"), served);
        rsx! { Panel { showing: which } }
    }
    fn hidden() -> Element {
        rsx! { Panel { showing: None } }
    }
    let html = render(showing);
    let look = theme::Look::fts();
    let faint = format!("color:{};\">40295", look.chrome.text_faint.css());
    for text in ["z  Zoom", "+Project", "Toggle tracks", faint.as_str(), "position:absolute", "right:22px", "bottom:16px"] {
        assert!(html.contains(text), "{text} in {html}");
    }
    let html = render(hidden);
    assert!(html.contains("display:none") && html.contains("which-key"), "{html}");
}
