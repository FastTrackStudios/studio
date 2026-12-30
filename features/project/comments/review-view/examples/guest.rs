#[cfg(target_family = "wasm")]
fn main() {
    dioxus::launch(review_view::album::guest::Guest);
}
#[cfg(not(target_family = "wasm"))]
fn main() {}
