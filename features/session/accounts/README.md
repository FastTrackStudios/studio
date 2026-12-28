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
| `account-devices` | library | The account's own devices, each speaking by its key: what's asked of the account server, what it answers, when to ask. No network (`docs/devices-and-modes.md`, section 12) |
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

## account-auth on Apple Silicon Macs

`account-auth` is an empty crate on `macos`/`aarch64` (its manifest and
`lib.rs` say so); the app uses `account-local` either way. The cause is in
the auth repository's tree at the pinned rev (`39f4bf2`), not here:

- `auth-client` depends on `vox` unconditionally, with its default features;
  they reach `vox-phon` → `phon` → `phon-engine`/`phon-ir`, whose defaults
  turn on `weavy`'s `jit` feature.
- With the JIT on, `phon-jit 0.2.0-rc.7`'s build script compiles its
  macOS-aarch64 stencils. It asks `copypatch::extract::nightly_available()`,
  which runs `rustc +nightly --version`: a non-rustup `rustc` (our Nix one)
  ignores `+nightly` and succeeds, so the nightly compile is tried and
  fails silently; the stable fallback then fails too, because the stencils'
  `#[cfg(tailcall)] become phon_cont(cx);` is feature-gated when it is
  parsed, before `cfg` removes it (`E0658: become expression is
  experimental`). Any stable compiler on an Apple Silicon Mac fails there.

What would make it build, in order of reach: `auth-client` depending on
`vox` with `default-features = false` (or behind a feature: it only needs
the call metadata types to decorate calls with a bearer token); or
`phon-jit` keeping `become` out of the stable stencils (a separate file, or
a macro the tail-call build alone expands) and `copypatch` checking that
`rustc +nightly -vV` says `nightly`. Then remove the `cfg` gate here.
