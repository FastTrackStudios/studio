# keyflow

**Shipped app: Keyflow, the charts.** The package is `keyflow-app`. Desktop (`keyflow`) and iOS, phone and iPad (`keyflow-ios`, feature `phone`); the web build is `apps/keyflow/web-assembly` with `just web-app-keyflow`.

Opens on Home: **Join a playing Session** (Session's code or link, this computer's Session, the last one joined), then the setlists. A set steps song by song; each chart can be moved to another key and read as another part, and both stay on this device. Joined, the chart follows Session's song and lights the bar and section playing. No engine: Keyflow never runs a Session.

- Screens: `features/music/chord-charts/keyflow-pages`. Desktop wiring: `apps/keyflow/desktop-assembly`.
- Run: `cargo run -p keyflow-app -- --join 'stage.local:47711 PASS'`; a picture with no screen: `keyflow shot out.png --size 390x844`.
- Docs: `docs/apps.md` ("Keyflow").
