//! Local fixture. No network listener, project files or real credentials.
#[cfg(target_family = "wasm")]
#[path = "album/browser.rs"]
mod browser;
#[cfg(any(test, target_family = "wasm"))]
#[path = "album/fake.rs"]
mod fake;
#[cfg(target_family = "wasm")]
fn main() {
    dioxus::launch(browser::app);
}
#[cfg(not(target_family = "wasm"))]
fn main() {}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn single_song_review() {
    use dioxus::prelude::*;
    use review_view::album::{AlbumReview, Page};

    fn page() -> Element {
        let screen = use_signal(|| {
            let mut s = fake::Home::new().screen();
            s.data.songs.truncate(1);
            s.player.song = 0;
            s.player.seconds = 0.;
            s.artist.clear();
            s.owner = false;
            s.page = Page::Album;
            s
        });
        rsx! { AlbumReview { screen, send: move |_| {} } }
    }

    let mut window = headless_window::Headless::new(VirtualDom::new(page), (402, 874), 0.);
    window.settle(50.);
    if let Some(folder) = std::env::var_os("REVIEW_SHOTS") {
        headless_window::write_png(&std::path::Path::new(&folder).join("single.png"), &window.pixels()).unwrap();
    }
    let tree = window.tree().snapshot();
    assert!(tree.contains("1 song") && !tree.contains("1 songs"), "{tree}");
}
