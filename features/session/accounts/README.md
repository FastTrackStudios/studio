# Accounts

Who I am: the person Studio acts as, the organisations I'm in, signed in or
not. Studio opens and plays with **no account and no network**: the default
is `account-local`.

| Crate | Kind | What it is |
|---|---|---|
| `account` | contract | `Me` (the session's `PersonId`: 0, the local person, signed out; `person_of(account id)` signed in), `Organisation`, `AccountState`, `AccountAction` (sign in, sign out, switch organisation, refresh) and its rule, `Accounts` |
| `account-local` | impl | One person named from the configuration (`studio-config`'s `person`), no network; signing in is refused. The default |
| `account-auth` | impl | Signing in at the FastTrackStudio account server, over the auth repository's `auth-client` |
| `account-fake` | fake | Signs in as whoever a test says |
| `account-conformance` | conformance | `suite!` for every implementation, `signing_in!` for those that sign in |

**One identity.** The account's person *is* the session's person: `Me::person`
is a `session::PersonId`, the id presence and per-person undo already key on.
Signed out it's `PersonId(0)`, whom an unnamed CLI/MCP client already acts as
(`session::Author::LOCAL`); signed in it's a hash of the account's id at the
server, the same on every device and never 0. No second identity is defined.

## `auth-client` (FastTrackStudios/auth at `39f4bf2`, the rev old Studio pins)

**It could be used, cleanly.** `auth-client` has no dependency on old
architect, the auth engine or the proto crates, and sends nothing itself: it
keeps the session (`TokenStore`: `FileTokenStore` natively, `MemoryTokenStore`
in tests) and knows the requests and answers (`oidc`, `orgs`, `device`). So
`account-auth` reads a kept session at start-up with **no network**, and only
signing in and `refresh` reach the server, through the app's own
`AccountServer` (its HTTP client) and `SignInFlow` (browser redirect or device
code). Tested only against an in-memory fake server.

What it costs: `auth-client` depends on `vox` 0.10.0-rc.7 (with its `facet`
and `tokio`), used only by its `TokenStoreMiddleware`; `account-auth` never
calls it, but the workspace now builds `vox` for this crate (it's an
implementation used by no one yet, so nothing else recompiles for it).

What would make it better, in the auth repository (none of it blocks):

1. **`auth-client` has no reader for the organisations I'm in.** The server
   has `GET /auth/organization/list` (`listOrganizations`, answering
   `Vec<OrganizationBundle>`), but `auth-client::orgs` only has
   `create_request`/`created_from`. `account-auth` reads the list itself
   (`organisations_from`: `organization.{slug,name}`, `membership.role`).
   Wanted: `orgs::LIST_PATH` and `orgs::listed_from(status, body) ->
   Result<Vec<Organization>, OrgError>`, with the issuer's HTTP test sending it.
2. **No requests for members and invitations** (`listMembers`,
   `createInvitation`, `acceptInvitation`, removing a member): old
   `STUDIO_ORG_MEMBERS/INVITE/JOIN/REMOVE` need them. Wanted: the same pair
   (request, reader) for each in `auth-client::orgs`.
3. **No `USERINFO_PATH` constant** next to `oidc::user_from` (account-auth
   names `/oauth2/userinfo` itself).
4. **`vox` behind a feature.** `TokenStoreMiddleware` is the only user of
   `vox`; a `vox` feature (on by default for today's users) would let Studio
   take `auth-client` with `default-features = false` and build none of it.

Not done here: creating an organisation (`auth-client` has the request:
`account.create_organisation` is a small step), members and invitations
(above), and the app's `AccountServer`/`SignInFlow` (an HTTP client and the
system browser are the app's; `apps/studio` isn't this branch's).
