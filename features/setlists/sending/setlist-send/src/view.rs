//! The Send page: each person on the set with their link (made on a press,
//! copied on another, with a message to paste beside it).

use dioxus::prelude::*;
use people::PersonKey;
use setlist_planner::icons::{Icon, IconName};

use crate::model::{self, Recipient, Sent};

/// What the page asks of whoever holds Drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Make a link for this person (None: the whole band's).
    Make(Option<PersonKey>),
    /// Put this text on the clipboard.
    Copy(String),
    /// Show the page this person's link opens (None: everyone's).
    Preview(Option<PersonKey>),
}

#[component]
pub fn SendPage(
    setlist: setlist::Setlist,
    recipients: Vec<Recipient>,
    sent: Vec<Sent>,
    /// The link being made, while it is.
    making: Option<Option<PersonKey>>,
    /// The last thing copied, said once.
    copied: Option<String>,
    writes: bool,
    on_ask: EventHandler<Ask>,
) -> Element {
    let lone = recipients.len() == 1;
    rsx! {
        section { class: "fts-page", "data-fts-send": "",
            p { class: "fts-send-intro",
                "Each musician gets their own link: their part, their charts in their key, and each song's reference to play along with. No account needed to open it: whoever has a link can see and download the set and its songs whole, their recordings and everyone's marks on the charts too."
            }
            if lone {
                div { class: "fts-empty",
                    p { class: "fts-empty-title", "No one's on the lineup yet" }
                    p { "Put people on the Lineup page to send each their own part, or send the whole band one link below." }
                }
            }
            ul { class: "fts-links",
                for recipient in recipients {
                    {
                        let url = model::link_for(&sent, recipient.person.as_ref()).map(str::to_owned);
                        let busy = making.as_ref() == Some(&recipient.person);
                        let who = recipient.person.clone();
                        let preview = recipient.person.clone();
                        let key = recipient.person.as_ref().map_or_else(|| "everyone".to_owned(), |p| p.0.clone());
                        let plays = recipient.plays.join(" · ");
                        let message = url.as_deref().map(|url| model::message(&setlist, &recipient.name, url));
                        let was_copied = url.is_some() && copied.is_some() && (copied == url || copied == message);
                        rsx! {
                            li { class: "fts-link", key: "{key}", "data-fts-link": "{key}",
                                div { class: "fts-link-who",
                                    span { class: "fts-link-name", "{recipient.name}" }
                                    span { class: "fts-link-parts", "{plays}" }
                                }
                                button { class: "fts-btn fts-quiet", "data-fts-preview": "{key}", title: "See what their link opens",
                                    onclick: move |_| on_ask.call(Ask::Preview(preview.clone())),
                                    "See theirs"
                                }
                                match url {
                                    Some(url) => rsx! {
                                        span { class: "fts-link-url", title: "{url}", "data-fts-url": "{url}", "{url}" }
                                        div { class: "fts-link-go",
                                            button { class: "fts-btn", "data-fts-copy": "{key}", onclick: {
                                                    let url = url.clone();
                                                    move |_| on_ask.call(Ask::Copy(url.clone()))
                                                },
                                                Icon { name: if was_copied { IconName::Check } else { IconName::Copy } }
                                                if was_copied { "Copied" } else { "Copy link" }
                                            }
                                            if let Some(message) = message {
                                                button { class: "fts-btn fts-quiet", title: "Copy a message with the link", onclick: move |_| on_ask.call(Ask::Copy(message.clone())), "Copy message" }
                                            }
                                        }
                                    },
                                    None => rsx! {
                                        div { class: "fts-link-go",
                                            button {
                                                class: "fts-btn fts-primary",
                                                "data-fts-make": "{key}",
                                                disabled: !writes || busy,
                                                onclick: move |_| on_ask.call(Ask::Make(who.clone())),
                                                Icon { name: IconName::Link }
                                                if busy { "Making…" } else { "Make link" }
                                            }
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
