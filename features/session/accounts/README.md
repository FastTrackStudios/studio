# Accounts

Who I am: the person Studio acts as, the organisations I'm in, signed in or
not. Studio opens and plays with **no account and no network**: the default
is `account-local`.

| Crate | Kind | What it is |
|---|---|---|
| `account` | contract | `Me` (the session's `PersonId`: 0, the local person, signed out; `person_of(account id)` signed in), `Organisation`, `Member`, `Invitation`, `AccountState`, `AccountAction` (sign in, sign out, switch organisation, refresh; make an organisation, invite, join, remove a member) and its rule, `Accounts` |
| `account-local` | impl | One person named from the configuration (`studio-config`'s `person`), no network; signing in is refused. The default |
| `account-auth` | impl | Whoever is signed in at the FastTrackStudio account server, and their organisations. Every platform; Session uses it once it knows this device's account |
| `account-fake` | fake | Signs in as whoever a test says |
| `account-devices` | library | The account's own devices, each speaking by its key: what's asked of the account server, what it answers, when to ask. No network (`docs/devices-and-modes.md`, section 12) |
| `account-conformance` | conformance | `suite!` for every implementation, `signing_in!` for those that sign in |

**One identity.** The account's person *is* the session's person: `Me::person`
is a `session::PersonId`, the id presence and per-person undo already key on.
Signed out it's `PersonId(0)`, whom an unnamed CLI/MCP client already acts as
(`session::Author::LOCAL`); signed in it's a hash of the account's id at the
server, the same on every device and never 0. No second identity is defined.

Mail addresses are for this device's own screen: `Me::email`,
`Member::address` and an invitation's link are left out of what `get_account`
answers, and an action's `Debug` (what a span records) is its name alone.

## Teams, and what needs the server

The app's side is `Remote::accounts` (`apps/studio/desktop-assembly`,
`remote/account/teams.rs`): who is signed in on this device, and the login.

| What | Needs the server | With no network, or once the login ran out |
|---|---|---|
| Who I am, my organisations, who is in the one Studio is in | no | as last read, from `teams.json` (the owner's alone, 0600) |
| Which organisation Studio is in | no | changes |
| Signing out | no | at once here; the server is told, and told again until it has heard |
| Reading again, making an organisation, inviting, joining, removing a member | yes | refused, with what to do (`Offline`, `LogInAgain`) |
| My own devices opening each other's projects | no, for a week | `docs/devices-and-modes.md`, section 12 |

- **The login** is one access token, in memory only, let go after an hour, at
  sign-out, or when the server refuses it. Signing in again is on the same
  page, must be as the same person, and touches nothing of this device's
  place on the account.
- **`teams.json`** is one account's: gone when it signs out, and not read by
  another that signs in.
- **An invitation** lets one person in, within a week. It's shown where it was
  made and kept nowhere.
- **On the account's own page, not here:** changing a role, leaving an
  organisation, taking back an invitation. The server takes those from a
  browser session alone.
- **A computer with no browser** signs in with `session sign-in --elsewhere`.

The server's side is `OrganizationService` in the auth repository
(`auth-proto`): `POST` with JSON at `/auth/organization/…`. What's sent and
read is `account-auth/src/wire.rs`, tested against a fake in memory; no test
goes to a real server.
