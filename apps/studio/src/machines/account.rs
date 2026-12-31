//! Signed in with the person's account: their other devices are known here
//! by themselves (`studio_assembly::remote::account`).
//!
//! Nothing is asked of the account server until somebody signs in.
//! `STUDIO_ACCOUNT_SERVER` names another server, or none when it's empty:
//! then nobody can.

use std::{sync::Arc, time::Duration};

use dioxus::prelude::*;
use drive_access::SignIn;
use elsewhere_view::sentence;
use home_machine::machines::Machine;
use studio_assembly::remote::{
    Remote,
    account::{Page, Signed},
};

use super::{Do, Machines, Shown, apart, machines};

#[cfg(not(target_os = "ios"))]
pub(crate) mod elsewhere;
pub(crate) mod teams;

/// What a person asks for about the account.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Ask {
    /// Log in on the system's browser. With `offer`, the account's other
    /// devices may open this computer's projects.
    SignIn {
        offer: bool,
        /// And while Session is closed: whether they were asked and said so.
        #[serde(default)]
        when_closed: bool,
    },
    SignOut,
    /// Open the page the account's mail address is confirmed on.
    Confirm,
    /// Take the device `key` off the account.
    Remove {
        key: String,
    },
    /// The person has been told of the devices that came.
    Seen,
    /// Open the account's own page: roles, and leaving an organisation.
    Page,
}

/// Session's own client: the account server takes its devices from no other.
const CLIENT: &str = "session";

/// FastTrackStudio's account server.
const SERVER: &str = "https://auth.fasttrackstudio.app";

/// The account server, `named` in the environment or ours; none: nobody
/// signs in.
fn server(named: Option<String>) -> Option<SignIn> {
    let issuer = named.unwrap_or_else(|| SERVER.to_owned());
    if issuer.is_empty() {
        return None;
    }
    Some(SignIn {
        issuer,
        client_id: CLIENT.into(),
    })
}

/// Why a phone that can't show the page to sign in on says it couldn't.
pub(crate) const NO_PAGE: &str = "the sign-in page couldn't be shown";

/// Called once, apart: opening the line waits on the network.
pub(super) fn start(machines: &Machines) {
    #[cfg(target_os = "ios")]
    if !crate::phone::ios_sign_in::is_there() {
        return;
    }
    machines.say(known_to(&machines.remote));
}

/// The account's devices are known to `remote`, if somebody signed in here.
pub(super) fn known_to(remote: &Remote) -> Result<(), String> {
    server(std::env::var("STUDIO_ACCOUNT_SERVER").ok()).map_or(Ok(()), |server| remote.on_account(server))
}

pub(super) fn act(machines: &Arc<Machines>, ask: Ask) {
    let machines = Arc::clone(machines);
    apart(move || match ask {
        // What went wrong is said beside the button (`Signed::problem`).
        Ask::SignIn { offer, when_closed } => {
            if machines.remote.sign_in(PAGE, offer).is_ok() && offer && when_closed {
                machines.say(super::when_closed(true));
            }
        }
        Ask::SignOut => machines.say(machines.remote.sign_out()),
        Ask::Confirm => {
            let page = machines.shown().home.account.and_then(|signed| signed.confirm_at);
            machines.say(page.map_or(Ok(()), |page| open_page(&page)));
        }
        Ask::Page => machines.say(
            server(std::env::var("STUDIO_ACCOUNT_SERVER").ok())
                .map_or(Ok(()), |at| open_page(&format!("{}/account", at.issuer.trim_end_matches('/')))),
        ),
        Ask::Remove { key } => machines.say(machines.remote.remove(&key)),
        Ask::Seen => machines.remote.seen(),
    });
}

/// How the account's page is shown.
#[cfg(target_os = "ios")]
const PAGE: Page = Page::Sheet {
    back: crate::phone::ios_sign_in::BACK,
    show: crate::phone::ios_sign_in::show,
};
#[cfg(not(target_os = "ios"))]
const PAGE: Page = Page::Browser(open_page);

#[cfg(target_os = "ios")]
use crate::phone::ios_sign_in::open as open_page;

#[cfg(not(target_os = "ios"))]
fn open_page(page: &str) -> Result<(), String> {
    webbrowser::open(page).map_err(|why| format!("the browser couldn't be opened: {why}"))
}

pub(crate) fn ask(ask: Ask) {
    if let Some(machines) = machines() {
        machines.act(Do::Account { ask });
    }
}

/// What's said in the account's place on a phone that couldn't show the page
/// to sign in on: another press would do no better.
pub(super) fn by_code_only(signed: &Signed) -> Option<String> {
    (signed.problem.as_deref() == Some(NO_PAGE)).then(|| format!("{} Add a computer with the code it shows.", sentence(NO_PAGE)))
}

/// The account as the list of computers shows it on a phone; none while a
/// code is the only way.
pub(super) fn listed(signed: &Signed) -> Option<elsewhere_view::Account> {
    by_code_only(signed).is_none().then(|| elsewhere_view::Account {
        signed_in: signed
            .signed_in
            .then(|| signed.address.clone().unwrap_or_else(|| "Signed in".into())),
        signing_in: signed.signing_in,
        unconfirmed: signed.confirm_at.is_some(),
        says: words(signed),
    })
}

/// Who a comment is by on a device that's on the account, called `device`
/// where the account says no name; none on another.
pub(super) fn writer(signed: &Signed, device: &str) -> Option<comment::Writer> {
    let (account, name) = signed.me.as_ref()?;
    Some(comment::Writer::person(
        account::person_of(account).0,
        name.as_deref().unwrap_or(device),
    ))
}

/// The account's devices, by name.
pub(crate) fn devices(shown: &Shown) -> Vec<Machine> {
    let mut devices: Vec<Machine> = shown.home.known.iter().filter(|one| one.by_account.is_some()).cloned().collect();
    devices.sort_by_key(|one| one.name.to_lowercase());
    devices
}

/// What a device is, in a word.
pub(crate) fn kind(machine: &Machine) -> &str {
    match machine.by_account.as_ref().map_or("", |by| by.kind.as_str()) {
        "linux" => "Linux",
        "macos" => "Mac",
        "windows" => "Windows",
        "ios" => "iPhone",
        "web" => "Browser",
        _ => "",
    }
}

/// Whether it's there, if it was asked: said only of one whose projects can
/// be opened from here.
pub(crate) fn there(shown: &Shown, machine: &Machine) -> &'static str {
    match shown.home.there.get(&machine.key).filter(|_| machine.offers) {
        Some(true) => "There now",
        Some(false) => "Not there",
        None => "",
    }
}

/// While what calls it is on screen, its machines are asked whether they're
/// there (every ten seconds: `Remote::look_around`).
pub(crate) fn use_looking() {
    use_future(|| async {
        loop {
            if let Some(machines) = machines() {
                machines.remote.look_around();
            }
            futures_timer::Delay::new(Duration::from_secs(1)).await;
        }
    });
}

/// How the sign-in goes; empty when there's nothing to say.
pub(crate) fn words(signed: &Signed) -> String {
    match (&signed.problem, signed.signed_in) {
        _ if signed.signing_in => "Waiting for your browser: log in there, then come back.".into(),
        _ if signed.lapsed => {
            "Your devices aren't let in: your account couldn't be reached for a week. They are again once this device is online.".into()
        }
        (Some(why), true) => format!("{} Your devices go on as they were.", sentence(why)),
        (Some(why), false) => sentence(why),
        (None, _) => String::new(),
    }
}

/// Over the window's foot when a device has come on the account, until the
/// person has seen it: the one who didn't add it takes it off here.
#[component]
pub(super) fn Came(shown: Signal<Option<Shown>>) -> Element {
    let chrome = theme::current::use_look().chrome;
    let came = use_memo(move || {
        let shown = shown.read();
        let mut devices = shown.as_ref().map(devices).unwrap_or_default();
        devices.retain(|one| one.by_account.as_ref().is_some_and(|by| by.unseen));
        devices
    });
    if came.read().is_empty() {
        return rsx! {};
    }
    let button = format!(
        "flex:none; padding:4px 10px; border-radius:5px; font-size:12px; color:inherit; cursor:pointer; background:{}; border:1px solid {};",
        chrome.surface.css(),
        chrome.border.css()
    );
    rsx! {
        div {
            "data-testid": "device-came",
            style: "position:absolute; bottom:30px; left:12px; width:380px; z-index:68; display:flex; flex-direction:column; gap:8px; \
                    padding:12px 14px; border-radius:8px; background:{chrome.surface_raised.css()}; color:{chrome.text.css()}; \
                    border:1px solid {chrome.border.css()}; font-size:13px; white-space:normal;",
            onclick: move |e| e.stop_propagation(),
            for device in came() {
                div { key: "{device.key}", style: "display:flex; align-items:center; gap:10px;",
                    span { style: "flex:1; min-width:0;", "{device.name} was added to your account. It can open and change this computer's projects." }
                    button {
                        "data-testid": "device-remove", style: "{button}",
                        onclick: move |_| ask(Ask::Remove { key: device.key.clone() }),
                        "Remove"
                    }
                }
            }
            button { "data-testid": "device-seen", style: "{button} align-self:flex-end;", onclick: move |_| ask(Ask::Seen), "That was me" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whats_wrong_is_said_in_a_sentence_and_only_then() {
        let signed = Signed {
            signed_in: true,
            ..Signed::default()
        };
        assert_eq!(words(&signed), "");
        let away = Signed {
            problem: Some("the account server can't be reached".into()),
            ..signed.clone()
        };
        assert_eq!(
            words(&away),
            "The account server can't be reached. Your devices go on as they were."
        );
        let lapsed = Signed { lapsed: true, ..away };
        assert!(words(&lapsed).starts_with("Your devices aren't let in"));
        let removed = Signed {
            signed_in: false,
            problem: Some("this device was removed from your account".into()),
            ..signed
        };
        assert_eq!(words(&removed), "This device was removed from your account.");
    }

    #[test]
    fn a_comment_is_by_the_same_person_on_each_of_the_accounts_devices() {
        let on = |name: Option<&str>, device: &str| {
            let me = Some(("u-1".to_owned(), name.map(str::to_owned)));
            writer(&Signed { me, ..Signed::default() }, device).expect("signed in")
        };
        let phone = on(Some("Ada"), "A phone");
        assert_eq!((phone.name.as_str(), phone.agent), ("Ada", false));
        assert_eq!(on(None, "Desk").id, phone.id);
        assert_eq!(writer(&Signed::default(), "Desk"), None);
    }

    #[test]
    fn a_phone_that_cant_show_the_page_offers_the_code_alone() {
        let closed = Signed {
            problem: Some("the sign-in page was closed".into()),
            ..Signed::default()
        };
        let list = listed(&closed).expect("it can be pressed again");
        assert_eq!(list.says, "The sign-in page was closed.");
        let none = Signed {
            problem: Some(NO_PAGE.into()),
            ..Signed::default()
        };
        assert_eq!(listed(&none), None);
        let says = by_code_only(&none).expect("what's left");
        assert_eq!(says, "The sign-in page couldn't be shown. Add a computer with the code it shows.");
    }

    #[test]
    fn a_computer_signs_in_at_our_server_unless_another_is_named_or_none() {
        let issuer = |named: Option<&str>| server(named.map(str::to_owned)).map(|at| at.issuer);
        assert_eq!(issuer(None).as_deref(), Some(SERVER));
        assert_eq!(issuer(Some("http://127.0.0.1:8080")).as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(issuer(Some("")), None);
    }

    #[test]
    fn an_agent_asks_as_the_window_does() {
        let asked = |text| serde_json::from_str::<Do>(text).unwrap();
        let sign_in = |when_closed| Do::Account {
            ask: Ask::SignIn { offer: true, when_closed },
        };
        assert_eq!(asked(r#"{"do":"account","ask":{"sign_in":{"offer":true}}}"#), sign_in(false));
        assert_eq!(
            asked(r#"{"do":"account","ask":{"sign_in":{"offer":true,"when_closed":true}}}"#),
            sign_in(true)
        );
        assert_eq!(asked(r#"{"do":"account","ask":"sign_out"}"#), Do::Account { ask: Ask::SignOut });
    }
}
