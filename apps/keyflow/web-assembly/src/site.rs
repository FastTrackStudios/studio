//! Keyflow's page starting: which charts it opens on. The deploy's
//! `config.json` says where Drive is; signed in, the account's songs; not
//! signed in, or no Drive here (`?fixture`, or no `config.json`), the
//! made-up charts, said to be examples.

use std::rc::Rc;

use dioxus::prelude::WritableExt as _;
use drive_access::{DocPath, DriveAccess as _, OrgId};
use keyflow_drive::Account;
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::{Entry, Keyflow};
use keyflow_pages::supply::{Banner, Offer, Saving, Supply};
use web_drive_access::{WebDrive, sign_in};

use crate::library::{self, Keeper};
use crate::playback::Resolver;

/// What the page opens on.
pub enum Start {
    /// The issuer sent the person back and the page is going to where they began.
    GoingBack,
    /// The window, over these charts.
    Ready(Ready),
}

/// What the window opens with.
#[derive(Clone)]
pub struct Ready {
    pub library: Vec<Entry>,
    pub supply: Supply,
    /// Makes the window's way of keeping a chart, once it has its state.
    pub keeps: Keeps,
    /// Where a recording beside a song is streamed from: its account's Drive.
    /// None with no account: the examples have no recordings.
    pub media: Option<Resolver>,
}

impl PartialEq for Ready {
    fn eq(&self, other: &Ready) -> bool {
        self.keeps == other.keeps && self.supply == other.supply && self.library == other.library && self.media == other.media
    }
}

/// How a chart's changes are kept, as the window's state is known: told each change.
pub type Keep = dyn Fn(OpenChart);

/// Makes a [`Keep`] for a window.
#[derive(Clone)]
pub struct Keeps(pub Rc<dyn Fn(Keyflow) -> Rc<Keep>>);

impl PartialEq for Keeps {
    fn eq(&self, other: &Keeps) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The page's start, for an app served under `base` (`""` on a domain of its
/// own), `home` the address a sign-in returns to when it can't read its own.
pub async fn start(base: &str, home: &str) -> Start {
    let (_, query) = web_page::address();
    let config = if web_page::has_flag(&query, "fixture") {
        None
    } else {
        web_page::config(base).await
    };
    let Some(config) = config else {
        return Start::Ready(examples(
            "These are examples. This page has no account to open your charts from.",
            "This page has no account to keep imported charts in",
            None,
            false,
        ));
    };
    if sign_in::is_callback(&config.callback) {
        return match sign_in::finish(&config.callback, home).await {
            Ok(()) => Start::GoingBack,
            Err(why) => Start::Ready(examples(
                &format!("Signing in didn't work: {why}. These are examples."),
                "Signing in didn't work, so there is no account to keep imported charts in",
                None,
                true,
            )),
        };
    }
    let drive = WebDrive::new(&config.drive, None);
    let reload = || Offer {
        label: "Try again".to_owned(),
        press: Rc::new(web_page::reload),
    };
    let session = match drive.session().await {
        Ok(session) => session,
        Err(why) => {
            return Start::Ready(examples(
                &format!("Your account can't be reached ({why}). These are examples."),
                "Your account can't be reached, so an imported chart couldn't be kept",
                Some(reload()),
                true,
            ));
        }
    };
    if !session.signed_in {
        let (callback, home) = (config.callback.clone(), home.to_owned());
        let offer = session.sign_in.map(|issuer| Offer {
            label: "Sign in".to_owned(),
            press: Rc::new(move || sign_in::begin(&issuer, &callback, &home)),
        });
        return Start::Ready(examples(
            "These are examples. Sign in to open and keep your own charts.",
            "Sign in to import charts: they are kept in your account, and these examples are no one's",
            offer,
            true,
        ));
    }
    let Some(org) = session.default.clone().or_else(|| session.orgs.first().cloned()) else {
        return Start::Ready(examples(
            "You're signed in, but not in an organization yet, so there are no songs to open. These are examples.",
            "You're not in an organization yet, so there is nowhere to keep imported charts",
            None,
            true,
        ));
    };
    Start::Ready(account(drive, org, session.who).await)
}

/// The made-up charts, said to be examples (`why`), changes to them not kept.
/// `import` says why Import can't keep a chart here; `home_first`: the page
/// opens on Home (there is an account to sign in to), not on an example.
fn examples(why: &str, import: &str, offer: Option<Offer>, home_first: bool) -> Ready {
    let keeps = Keeps(Rc::new(|keyflow: Keyflow| {
        Rc::new(move |_: OpenChart| {
            let mut saving = keyflow.saving;
            saving.set(Saving::Failed("these are examples: sign in to keep your own charts".to_owned()));
        })
    }));
    Ready {
        library: crate::made_up(),
        supply: Supply {
            banner: Some(Banner {
                text: why.to_owned(),
                offer,
            }),
            import_blocked: Some(import.to_owned()),
            home_first,
            ..Supply::default()
        },
        keeps,
        media: None,
    }
}

/// `org`'s songs on `drive`, listed (none read).
async fn account<D: drive_access::DriveAccess + Clone + 'static>(drive: D, org: OrgId, who: Option<String>) -> Ready {
    let account = Account::new(drive, org.clone());
    let whose = who.map_or_else(|| org.0.clone(), |who| format!("{who} · {}", org.0));
    let listed = account.songs(|_| {}).await;
    let (entries, said) = match &listed {
        Ok(songs) if songs.is_empty() => (Vec::new(), format!("Your songs ({whose}): none yet. New chart makes the first.")),
        Ok(songs) => (library::entries(songs), format!("Your songs ({whose})")),
        Err(why) => (Vec::new(), format!("Your songs couldn't be listed: {why}")),
    };
    let offer = listed.is_err().then(|| Offer {
        label: "Try again".to_owned(),
        press: Rc::new(web_page::reload),
    });
    let unsaved = library::Unsaved::default();
    let mut supply = library::supply(&account, &unsaved, Banner { text: said, offer });
    if listed.is_err() {
        // Nothing listed, nothing to make a new song's name from: no new chart until it is.
        supply.place = None;
        supply.take = None;
        supply.import_blocked = Some("Your songs couldn't be listed, so there is nothing to name an imported chart from: try again".to_owned());
    }
    let media = Resolver(Rc::new({
        let account = account.clone();
        move |id: String| {
            let account = account.clone();
            Box::pin(async move {
                let path = DocPath::new(&id).ok_or_else(|| format!("{id} is no place on Drive"))?;
                account.media_url(&path).await.map_err(|why| why.to_string())
            })
        }
    }));
    let keeps = Keeps(Rc::new(move |keyflow: Keyflow| {
        let keeper = Keeper::new(account.clone(), keyflow, unsaved.clone());
        Rc::new(move |chart: OpenChart| keeper.changed(chart))
    }));
    Ready {
        library: entries,
        supply,
        keeps,
        media: Some(media),
    }
}
