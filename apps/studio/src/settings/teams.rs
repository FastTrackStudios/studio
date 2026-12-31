//! The organisations of whoever is signed in: which one this device is in,
//! who is in it, inviting and joining. What an app may not do for a person
//! (a role, leaving) is on their account's page.

use std::{sync::mpsc, time::Duration};

use account::{AccountAction, AccountState, Member, OrgId, OrgRole};

use super::*;
use crate::machines::account::{self as machine_account, Ask, teams};

/// What's typed or waited for.
#[derive(Clone, Copy)]
struct Desk {
    waits: Signal<bool>,
    says: Signal<String>,
    told: CopyValue<Option<mpsc::Receiver<String>>>,
}

impl Desk {
    fn act(mut self, action: AccountAction) {
        if *self.waits.peek() {
            return;
        }
        self.waits.set(true);
        self.says.set(String::new());
        self.told.set(Some(teams::act(action)));
    }

    /// The answer, if it came.
    fn hear(mut self) {
        let heard = match self.told.write().as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(says)) => says,
            Some(Err(mpsc::TryRecvError::Disconnected)) => String::new(),
            Some(Err(mpsc::TryRecvError::Empty)) | None => return,
        };
        self.told.set(None);
        self.waits.set(false);
        self.says.set(heard);
    }
}

pub(super) fn role(role: OrgRole) -> &'static str {
    match role {
        OrgRole::Owner => "Owner",
        OrgRole::Admin => "Admin",
        OrgRole::Member => "Member",
    }
}

/// Whether `state`'s person may take `member` out from here.
pub(super) fn may_remove(state: &AccountState, member: &Member) -> bool {
    let action = AccountAction::RemoveFromOrganisation {
        account: member.account.clone(),
    };
    state.apply(&action, &state.me).is_ok()
}

#[component]
pub(super) fn Teams() -> Element {
    let mut state = use_signal(teams::state);
    let desk = Desk {
        waits: use_signal(|| false),
        says: use_signal(String::new),
        told: use_hook(|| CopyValue::new(None)),
    };
    use_future(move || async move {
        let mut could = false;
        loop {
            desk.hear();
            let now = teams::state();
            let can = now.as_ref().is_some_and(|state| state.can_ask);
            if *state.peek() != now {
                state.set(now);
            }
            // Read once with each login, and otherwise when asked to.
            if can && !could {
                could = !*desk.waits.peek();
                if could {
                    desk.act(AccountAction::Refresh);
                }
            } else {
                could = can;
            }
            futures_timer::Delay::new(Duration::from_millis(200)).await;
        }
    });
    let Some(state) = state() else { return rsx! {} };
    rsx! { Shown {state,waits:(desk.waits)(),says:(desk.says)(),act:move|action|desk.act(action)} }
}

/// The group itself, of plain values.
#[component]
pub(super) fn Shown(state: AccountState, waits: bool, says: String, act: EventHandler<AccountAction>) -> Element {
    let mut name = use_signal(String::new);
    let mut link = use_signal(String::new);
    let mut asked = use_signal(|| None::<String>);
    let here = state.organisation().cloned();
    let manages = state.can_ask && here.as_ref().is_some_and(|here| here.role.manages());
    let mut create = move || act.call(AccountAction::CreateOrganisation { name: name.take() });
    let mut join = move || act.call(AccountAction::JoinOrganisation { link: link.take() });
    let dim = if waits { "opacity:0.6;" } else { "" };
    rsx! {
        Group {title:"Your organisations",
            if state.organisations.is_empty() {
                Note { if state.can_ask {"You're in no organisation. Make one, or join one with an invitation."} else {"Your organisations haven't been read on this device yet."} }
            }
            for org in state.organisations.clone() {
                Field {key:"{org.id}",label:"{org.name}",
                    span {"data-testid":"team",style:"flex:1;color:{DIM};",{role(org.role)}}
                    if state.current.as_ref()==Some(&org.id) {
                        span {"data-testid":"team-here",style:"color:{DIM};","This device is in it"}
                    } else {
                        Press {"data-testid":"team-switch",style:BUTTON,onclick:{let org=org.id.clone();move|()|switch(act,org.clone(),state.can_ask)},"Use on this device"}
                    }
                }
            }
            if !state.can_ask {
                Field {label:"",
                    Press {"data-testid":"team-login",style:BUTTON,onclick:move|()|act.call(AccountAction::SignIn),"Sign in again…"}
                }
                Note {"To read or change your organisations, sign in once more. Your devices go on as they are."}
            }
            if !says.is_empty() { Note { span {"data-testid":"team-says",style:"color:{WARN};","{says}"} } }
        }
        if let Some(here) = here {
            Group {title:"Who is in it",
                for member in state.members.clone() {
                    Field {key:"{member.account}",label:"{member.shown()}",
                        span {"data-testid":"member",style:"flex:1;color:{DIM};",{role(member.role)}}
                        if may_remove(&state,&member) {
                            if asked().as_ref()==Some(&member.account) {
                                Press {"data-testid":"member-remove-sure",style:"{BUTTON}color:{WARN};",
                                    onclick:{let account=member.account.clone();move|()|{asked.set(None);act.call(AccountAction::RemoveFromOrganisation{account:account.clone()})}},
                                    "Remove {member.shown()}"}
                                Press {style:BUTTON,onclick:move|()|asked.set(None),"Keep"}
                            } else {
                                Press {"data-testid":"member-remove",style:BUTTON,onclick:{let account=member.account.clone();move|()|asked.set(Some(account.clone()))},"Remove…"}
                            }
                        }
                    }
                }
                if manages {
                    Field {label:"Invite someone",
                        for as_what in [OrgRole::Member,OrgRole::Admin] {
                            Press {key:"{as_what:?}","data-testid":"invite",style:"{BUTTON}{dim}",onclick:move|()|act.call(AccountAction::Invite{role:as_what}),
                                {format!("Link for {}",if as_what==OrgRole::Admin {"an admin"} else {"a member"})}}
                        }
                    }
                }
                if let Some(invitation) = state.invitation.clone() {
                    Field {label:"Send this link",
                        input {"data-testid":"invitation",style:INPUT,readonly:true,value:"{invitation.link}",onkeydown:move|e|e.stop_propagation()}
                        Copy {text:invitation.link.clone()}
                    }
                    Note {"It lets one person into {here.name}, within a week. Send it only to them: whoever has it can use it."}
                }
            }
        }
        if state.can_ask {
            Group {title:"Another organisation",
                Field {label:"Join with an invitation",
                    input {"data-testid":"join-link",style:INPUT,placeholder:"The link you were sent",value:"{link}",oninput:move|e|link.set(e.value()),
                        onkeydown:move|e|{e.stop_propagation();if e.key().to_string()=="Enter"{join()}}}
                    Press {"data-testid":"join",style:"{BUTTON}margin-left:8px;{dim}",onclick:move|()|join(),"Join"}
                }
                Field {label:"Make one",
                    input {"data-testid":"team-name",style:INPUT,placeholder:"Its name",value:"{name}",oninput:move|e|name.set(e.value()),
                        onkeydown:move|e|{e.stop_propagation();if e.key().to_string()=="Enter"{create()}}}
                    Press {"data-testid":"team-make",style:"{BUTTON}margin-left:8px;{dim}",onclick:move|()|create(),"Make"}
                }
                Field {label:"",
                    Press {"data-testid":"team-again",style:"{BUTTON}{dim}",onclick:move|()|act.call(AccountAction::Refresh),"Read again"}
                    Press {"data-testid":"account-page",style:BUTTON,onclick:move|()|machine_account::ask(Ask::Page),"Account page…"}
                }
                Note {"Changing a member's role, leaving an organisation and taking back an invitation are on your account's page."}
            }
        }
    }
}

/// This device is in `org` from now on, and who is in it is read if it can be.
fn switch(act: EventHandler<AccountAction>, org: OrgId, can_ask: bool) {
    // Kept on this device, so it's done before what follows is asked.
    _ = teams::act(AccountAction::SwitchOrganisation { org }).recv_timeout(Duration::from_secs(1));
    if can_ask {
        act.call(AccountAction::Refresh);
    }
}

#[cfg(target_os = "ios")]
#[component]
fn Copy(text: String) -> Element {
    // A phone's own menu copies it from the field.
    _ = text;
    rsx! {}
}

#[cfg(not(target_os = "ios"))]
#[component]
fn Copy(text: String) -> Element {
    // Some desktops keep what's copied only as long as this is held.
    let mut board = use_hook(|| CopyValue::new(None::<arboard::Clipboard>));
    let mut copied = use_signal(|| false);
    let copy = move |()| {
        let mut held = board.write();
        if held.is_none() {
            *held = arboard::Clipboard::new().ok();
        }
        copied.set(held.as_mut().is_some_and(|board| board.set_text(text.clone()).is_ok()));
    };
    rsx! { Press {"data-testid":"invitation-copy",style:"{BUTTON}margin-left:8px;",onclick:copy,if copied() {"Copied"} else {"Copy"}} }
}

#[cfg(test)]
mod tests;
