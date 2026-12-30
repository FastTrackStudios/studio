//! FastTrackStudio in a browser (docs/apps.md, "FastTrackStudio"): the
//! organization's hub at app.fasttrackstudio.app. The sets coming up, a
//! setlist's songs, keys and lineup, sending it to the musicians, and each
//! song's reference with its chart and lyrics; Session, Signal and Ignition
//! open from it. studio-web's shell launched as FastTrackStudio with its hub
//! pages. `just web-app-fasttrackstudio` bundles it.

fn main() {
    #[cfg(target_arch = "wasm32")]
    if web_sys::window()
        .and_then(|w| w.location().pathname().ok())
        .is_some_and(|p| p.starts_with("/review/"))
    {
        dioxus::launch(review_view::album::guest::Guest);
        return;
    }
    studio_web::launch(studio_web::Product {
        app: launcher_model::navigation::App::FastTrackStudio,
        base: "",
        package: env!("CARGO_PKG_NAME"),
    });
}
