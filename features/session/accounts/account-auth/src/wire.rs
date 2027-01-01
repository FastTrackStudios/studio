//! What's asked of the account server about organisations, and what its
//! answers mean. Each is a `POST` of JSON, sent with the login's token
//! (`OrganizationService` in the auth repository, `auth-proto`).

use account::{AccountError, Member, OrgId, OrgRole, Organisation};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) const LIST: &str = "/auth/organization/list";
pub(crate) const MEMBERS: &str = "/auth/organization/members";
pub(crate) const CREATE: &str = "/auth/organization/create";
pub(crate) const INVITE: &str = "/auth/organization/invite-link";
pub(crate) const JOIN: &str = "/auth/organization/join";
pub(crate) const REMOVE: &str = "/auth/organization/remove-member";

/// An organisation, and the server's own id for it: what it's asked by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Team {
    pub at_server: String,
    pub organisation: Organisation,
}

/// `name` as the server takes one that names a web address: its letters and
/// digits, in small letters, with one `-` for whatever lies between.
fn slug(name: &str) -> String {
    let words = name.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words: Vec<String> = words.filter(|word| !word.is_empty()).map(str::to_ascii_lowercase).collect();
    words.join("-")
}

pub(crate) fn create(name: &str) -> Value {
    json!({"organization": {"name": name.trim(), "slug": slug(name), "logo": null, "metadata_json": null}})
}

/// A link for one person, until `until`.
pub(crate) fn invite(team: &str, role: OrgRole, until: jiff::Timestamp) -> Value {
    let role = match role {
        OrgRole::Owner => "owner",
        OrgRole::Admin => "admin",
        OrgRole::Member => "member",
    };
    json!({"link": {"organization_id": team, "role": role, "label": null, "expires_at": until.to_string(), "max_uses": 1}})
}

/// What the server said, or the error it answered with.
pub(crate) fn answered((status, body): (u16, Value)) -> Result<Value, AccountError> {
    if (200..300).contains(&status) {
        return Ok(body);
    }
    let said = |field: &str| body.get(field).and_then(Value::as_str).unwrap_or_default();
    Err(match status {
        401 => AccountError::LogInAgain,
        // The one thing refused for being there already is a name.
        400 if said("message").contains("already exists") => AccountError::NameTaken,
        _ => AccountError::Server {
            why: match said("message") {
                "" => format!("it answered {status}"),
                message => message.to_owned(),
            },
        },
    })
}

fn text(value: &Value, field: &str) -> Result<String, AccountError> {
    let text = value.get(field).and_then(Value::as_str);
    text.map(str::to_owned).ok_or_else(|| AccountError::Server {
        why: format!("its answer has no {field}"),
    })
}

fn list<T>(body: &Value, one: impl Fn(&Value) -> Result<T, AccountError>) -> Result<Vec<T>, AccountError> {
    let all = body.as_array().ok_or_else(|| AccountError::Server {
        why: "its answer isn't a list".into(),
    })?;
    all.iter().map(one).collect()
}

/// The highest role of a member: the server keeps several as one text.
fn role(member: &Value) -> Result<OrgRole, AccountError> {
    let words = text(member, "role")?;
    let roles = words.split(',').map(|word| OrgRole::from_word(word.trim()));
    Ok(roles.fold(OrgRole::Member, |best, role| match (best, role) {
        (OrgRole::Owner, _) | (_, OrgRole::Owner) => OrgRole::Owner,
        (OrgRole::Admin, _) | (_, OrgRole::Admin) => OrgRole::Admin,
        (OrgRole::Member, OrgRole::Member) => OrgRole::Member,
    }))
}

pub(crate) fn team(bundle: &Value) -> Result<Team, AccountError> {
    let organisation = &bundle["organization"];
    Ok(Team {
        at_server: text(organisation, "id")?,
        organisation: Organisation {
            id: OrgId(text(organisation, "slug")?),
            name: text(organisation, "name")?,
            role: role(&bundle["membership"])?,
        },
    })
}

pub(crate) fn teams(body: &Value) -> Result<Vec<Team>, AccountError> {
    list(body, team)
}

pub(crate) fn members(body: &Value) -> Result<Vec<Member>, AccountError> {
    list(body, |one| {
        Ok(Member {
            account: text(&one["member"], "user_id")?,
            name: text(&one["user"], "name").unwrap_or_default().trim().to_owned(),
            role: role(&one["member"])?,
            address: text(&one["user"], "email").ok(),
        })
    })
}

/// What an invitation's link lets in with.
pub(crate) fn token(body: &Value) -> Result<String, AccountError> {
    text(body, "token")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_the_address_the_server_takes() {
        assert_eq!(slug("  The Band & Friends (2nd)! "), "the-band-friends-2nd");
        assert_eq!(create(" The Band ")["organization"]["name"], "The Band");
    }

    #[test]
    fn an_invitation_is_for_one_and_runs_out() {
        let link = invite("0b9c", OrgRole::Admin, jiff::Timestamp::UNIX_EPOCH);
        let link = &link["link"];
        assert_eq!((&link["max_uses"], &link["role"]), (&json!(1), &json!("admin")));
        assert_eq!(link["expires_at"], "1970-01-01T00:00:00Z");
    }

    #[test]
    fn each_refusal_is_one_a_person_can_act_on() {
        let refused = |status, message: &str| answered((status, json!({"code": "x", "message": message}))).unwrap_err();
        assert_eq!(refused(401, "expired"), AccountError::LogInAgain);
        assert_eq!(refused(400, "that slug already exists"), AccountError::NameTaken);
        assert_eq!(refused(403, "not allowed"), AccountError::Server { why: "not allowed".into() });
        assert_eq!(
            answered((502, Value::Null)).unwrap_err(),
            AccountError::Server {
                why: "it answered 502".into()
            }
        );
    }

    #[test]
    fn an_answer_that_isnt_one_is_an_error_and_never_a_panic() {
        for body in [
            Value::Null,
            json!({}),
            json!([{}]),
            json!([{"organization": {"id": 1}}]),
            json!(["x"]),
        ] {
            assert!(teams(&body).is_err(), "{body}");
            assert!(members(&body).is_err(), "{body}");
            assert!(token(&body).is_err(), "{body}");
        }
        assert_eq!(teams(&json!([])), Ok(vec![]));
    }

    #[test]
    fn a_member_with_no_name_is_shown_by_their_address_and_has_their_highest_role() {
        let body = json!([{"member": {"user_id": "u-2", "role": "member, admin"}, "user": {"name": " ", "email": "sam@example.test"}}]);
        let member = &members(&body).unwrap()[0];
        assert_eq!((member.shown(), member.role), ("sam@example.test", OrgRole::Admin));
    }
}
