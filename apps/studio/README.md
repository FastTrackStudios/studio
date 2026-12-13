# studio

**The combined app, and the library the other three apps launch.** Live, transitional.

Studio is one window with the transport, the arrangement and the mixer, editing one project with everyone else in the session. It is kept as the show's fallback, and `apps/session`, `apps/ignition` and `apps/signal` are thin binaries over its library (`studio::launch::main_as(Product::…)`) until each has crates of its own (`docs/apps.md`, "Where it stands").

- Run: `just studio` (desktop), `just studio-phone` (the iPhone build at the phone's size), `just harness <script>` (a script run headless, `harness/README.md`).
- Other binaries (feature `showcase`): `studio-showcase`, `studio-harness`, `golden-bench`; `studio-ios` is the iPhone app (feature `phone`).
- Build: `scripts/bundle/macos.sh` (macOS), `just bundle-linux`, `scripts/bundle/ios.sh`; the web build is `apps/studio-web`.
