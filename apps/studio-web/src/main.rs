//! Studio in a browser: the Launcher's pages read from Drive (or the
//! made-up library), Chart and Lyrics following where the set is playing,
//! every tab set's pages. `dx serve -p studio-web` while working on it,
//! `just bundle-web` to bundle it; `docs/web.md` says what it reads and how
//! it's served.

fn main() {
    studio_web::launch(studio_web::Product::STUDIO);
}
