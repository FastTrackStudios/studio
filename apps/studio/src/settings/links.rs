//! The links that let someone hear this computer, and nothing else: given
//! out, copied, and ended.

use listen_link::SHORTEST_PASSWORD;
use project_file::When;
use studio_assembly::shares::Shared;

use super::*;
use crate::{
    came_back::clock,
    machines::{Do, machines, use_shown},
};

const HOURS: [u32; 3] = [1, 24, 7 * 24];
/// What a link lets hear: this song, or everything.
const HEARS: [u32; 2] = [0, 1];

/// When it ends, as the clock here has it.
fn until(seconds: u64, now: &jiff::Zoned) -> String {
    format!("until {}", clock(When(i64::try_from(seconds).unwrap_or(i64::MAX)), now))
}

/// How a link is, on its line.
fn says(link: &Shared, now: &jiff::Zoned) -> String {
    let hears = match &link.song {
        Some(song) => format!("“{song}” only"),
        None => "Everything this computer plays".to_owned(),
    };
    let heard = match link.listening {
        0 => "nobody listens now".to_owned(),
        n => format!("{n} listening now"),
    };
    let password = if link.asks_password { "   ·   asks a password" } else { "" };
    format!("{hears}   ·   {}   ·   {heard}{password}", until(link.until, now))
}

/// What a link made now would let hear, and how long: `song`'s the open one.
fn would_say(everything: bool, song: Option<&str>, hours: u32, now: &jiff::Zoned) -> String {
    let ends = u64::try_from(now.timestamp().as_second()).unwrap_or(0) + u64::from(hours) * 3_600;
    let ends = until(ends, now);
    match (everything, song) {
        (true, _) => format!("They hear whatever this computer plays, other songs too, {ends}."),
        (false, Some(song)) => format!("They hear “{song}” only, and silence while another song is open, {ends}."),
        (false, None) => "Open a song of this computer's first: the link is for that one.".to_owned(),
    }
}

/// `text` on the system's clipboard. Whether it's there.
#[cfg(not(target_os = "ios"))]
fn copy(text: &str) -> bool {
    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)).is_ok()
}

#[cfg(target_os = "ios")]
fn copy(_text: &str) -> bool {
    false
}

#[component]
pub(super) fn Links() -> Element {
    let shown = use_shown();
    let (mut name, mut password) = (use_signal(String::new), use_signal(String::new));
    let mut hours = use_signal(|| 24);
    let mut everything = use_signal(|| false);
    // The link whose address was copied last, and whether it was.
    let mut copied = use_signal(|| None::<(u32, bool)>);
    let act = |action: Do| {
        if let Some(machines) = machines() {
            machines.act(action);
        }
    };
    let Some(now) = shown() else { return rsx! {} };
    let clock = jiff::Zoned::now();
    rsx! {
        Group {title:"Listen links",
            Note {"Whoever has a link hears it in their browser, and can do nothing else: it shows them no name, song or file."}
            for link in now.links {
                Field {key:"{link.number}",label:if link.label.is_empty() {format!("Link {}",link.number)} else {link.label.clone()},
                    span {"data-testid":"listen-link",style:"flex:1;color:{DIM};","{says(&link,&clock)}"}
                    Press {style:BUTTON,"data-testid":"copy-link",
                        onclick:{let (number,address)=(link.number,link.address.clone());move|()|copied.set(Some((number,copy(&address))))},
                        if copied()==Some((link.number,true)) {"Copied"} else {"Copy link"}
                    }
                    Press {style:BUTTON,"data-testid":"end-link",onclick:{let number=link.number;move|()|act(Do::EndLink{number})},"End"}
                }
                // No clipboard to put it on: it can be marked and copied.
                if copied()==Some((link.number,false)) { Note {"{link.address}"} }
            }
            Field {label:"They hear",
                Segments {values:HEARS.to_vec(),on:Some(u32::from(everything())),mark:"link-hears",words:|all:u32|if all==0 {"This song".to_owned()} else {"Everything this computer plays".to_owned()},
                    onpick:move|picked|everything.set(picked!=0)}
            }
            Field {label:"Who it's for",
                input {"data-testid":"link-name",style:"{INPUT}max-width:240px;",placeholder:"Only you see this",value:"{name}",
                    oninput:move|e|name.set(e.value()),onkeydown:move|e|e.stop_propagation()}
            }
            Field {label:"Password",
                input {"data-testid":"link-password",style:"{INPUT}max-width:240px;",placeholder:"None, or at least {SHORTEST_PASSWORD} letters",value:"{password}",
                    oninput:move|e|password.set(e.value()),onkeydown:move|e|e.stop_propagation()}
            }
            Field {label:"Ends after",
                Segments {values:HOURS.to_vec(),on:Some(hours()),mark:"link-hours",words:|hours:u32|match hours {1=>"An hour".to_owned(),24=>"A day".to_owned(),_=>"A week".to_owned()},
                    onpick:move|picked|hours.set(picked)}
                Press {style:"{BUTTON}margin-left:8px;","data-testid":"new-link",
                    onclick:move|()|{
                        act(Do::ShareSound{everything:everything(),label:name.take(),password:Some(password.take()).filter(|typed|!typed.trim().is_empty()),hours:Some(hours())});
                    },
                    "New link"
                }
            }
            Note {"{would_say(everything(),now.song.as_deref(),hours(),&clock)}"}
            if let Some(problem)=now.links_problem { Note {"{problem}"} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noon() -> jiff::Zoned {
        "2026-12-28T12:00:00[Europe/Berlin]".parse().unwrap()
    }

    #[test]
    fn a_links_line_says_what_it_lets_hear_until_when_and_who_listens() {
        let ends = u64::try_from(noon().timestamp().as_second()).unwrap();
        let link = |listening, song: Option<&str>, until, asks_password| Shared {
            number: 1,
            label: String::new(),
            address: String::new(),
            asks_password,
            song: song.map(str::to_owned),
            until,
            listening,
        };
        assert_eq!(
            says(&link(0, Some("A song"), ends + 3_600, false), &noon()),
            "“A song” only   ·   until 13:00   ·   nobody listens now"
        );
        assert_eq!(
            says(&link(2, None, ends + 86_400, true), &noon()),
            "Everything this computer plays   ·   until 29 Dec 12:00   ·   2 listening now   ·   asks a password"
        );
    }

    #[test]
    fn before_its_made_one_line_says_which_of_the_two_it_is_and_until_when() {
        assert_eq!(
            would_say(false, Some("A song"), 24, &noon()),
            "They hear “A song” only, and silence while another song is open, until 29 Dec 12:00."
        );
        assert_eq!(
            would_say(true, Some("A song"), 1, &noon()),
            "They hear whatever this computer plays, other songs too, until 13:00."
        );
        assert!(would_say(false, None, 24, &noon()).starts_with("Open a song"));
    }
}
