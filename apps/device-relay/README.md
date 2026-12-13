# device-relay

**Server process.** Current: phase 1 is built (`docs/mcp/devices.md`).

The relay that lets an MCP server reach the owner's running apps (a browser tab, a phone, another desktop). Apps dial in as devices, an agent dials in elsewhere, and each request goes only to a device of the same fts-auth user.

- Run: `device-relay --listen 127.0.0.1:4719 --issuer https://auth.fasttrackstudio.app` (`--origins`, `--audit` optional); a tailnet relay takes `--tokens <file>` instead of an issuer.
- Used by: the apps' device link (`features/control/agents/device-link`); no crate depends on this binary.
- Design and state: `docs/mcp/devices.md`.
