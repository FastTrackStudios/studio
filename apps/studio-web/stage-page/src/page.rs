//! The page: where the stage's files are, then the stage.

use dioxus::prelude::*;
use drive_access::{DocPath, DriveAccess as _, OrgId};
use stage_web::files::{ReadFuture, StageReader, VENUE};
use studio_web_assembly::WebDrive;
use wasm_bindgen::JsCast as _;

/// Where Studio's lighting files are in an org's Drive.
const DRIVE_ROOT: &str = "Studio/Lighting";

/// Where the app holding this page is served: the path before `/stage/`
/// (`/studio`, `/ignition`), whichever app's `stage/` this page is.
fn app() -> String {
    let path = web_sys::window()
        .and_then(|window| window.location().pathname().ok())
        .unwrap_or_default();
    path.rfind("/stage/")
        .map_or_else(|| "/studio".to_owned(), |at| path[..at].to_owned())
}

/// The made-up library's copy, beside this page.
fn fixture_root() -> String {
    format!("{}/stage/data", app())
}

#[component]
pub fn Root() -> Element {
    let reader = use_resource(reader);
    let remote = use_hook(|| query("lights"));
    match reader.read().clone() {
        Some(reader) => rsx! {
            div { style: "position:fixed; inset:0; background:#000;",
                stage_web::page::Stage { reader, remote }
            }
        },
        None => rsx! {},
    }
}

/// Drive's files when `?org=` names an org whose Drive has the venue, else
/// the made-up library's.
async fn reader() -> StageReader {
    if let (Some(org), Some(api)) = (query("org"), drive_api().await) {
        let drive = studio_web_assembly::web_drive(&api, None);
        let org = OrgId(org);
        let probe = DocPath::new(&format!("{DRIVE_ROOT}/venues/{VENUE}/fixtures.json"));
        if let Some(probe) = probe {
            if drive.read(&org, &probe).await.is_ok() {
                // The room's model through Drive's file route: the asset
                // reader appends each file's name to `path=`.
                let model = format!("{api}/tree/file?space={}&path={DRIVE_ROOT}", org.0);
                return StageReader::new(
                    move |path: String| -> ReadFuture {
                        let (drive, org) = (drive.clone(), org.clone());
                        Box::pin(async move { drive_read(&drive, &org, &path).await })
                    },
                    Some(model),
                );
            }
        }
    }
    let root = fixture_root();
    let model = Some(root.clone());
    StageReader::new(
        move |path: String| -> ReadFuture { Box::pin(fetch(format!("{root}/{path}"))) },
        model,
    )
}

/// A file under Drive's `Studio/Lighting/`; `gdtf/index.json` answered by
/// listing the folders when Drive has no such file.
async fn drive_read(drive: &WebDrive, org: &OrgId, path: &str) -> Result<Vec<u8>, String> {
    let doc = DocPath::new(&format!("{DRIVE_ROOT}/{path}")).ok_or_else(|| format!("{path}: not a path"))?;
    match drive.read(org, &doc).await {
        Ok(bytes) => Ok(bytes),
        Err(_) if path == "gdtf/index.json" => {
            let mut names = Vec::new();
            for folder in ["gdtf", "gdtf/generated"] {
                let Some(dir) = DocPath::new(&format!("{DRIVE_ROOT}/{folder}")) else {
                    continue;
                };
                let Ok(listing) = drive.list(org, Some(&dir)).await else { continue };
                let inner = folder.trim_start_matches("gdtf").trim_start_matches('/');
                names.extend(listing.entries.iter().filter(|entry| !entry.dir).filter_map(|entry| {
                    let name = entry.path.as_str().rsplit('/').next()?.to_owned();
                    name.ends_with(".gdtf")
                        .then(|| if inner.is_empty() { name } else { format!("{inner}/{name}") })
                }));
            }
            serde_json::to_vec(&names).map_err(|why| why.to_string())
        }
        Err(why) => Err(format!("{path}: {why}")),
    }
}

/// Drive's API, from the deploy's `config.json` (none: the made-up library).
async fn drive_api() -> Option<String> {
    let bytes = fetch(format!("{}/config.json", app())).await.ok()?;
    let config: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    config.get("drive")?.as_str().map(str::to_owned)
}

/// A plain GET of `url`'s bytes.
async fn fetch(url: String) -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("no window")?;
    let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(&url))
        .await
        .map_err(|_| format!("{url}: unreachable"))?;
    let response: web_sys::Response = response.dyn_into().map_err(|_| format!("{url}: no response"))?;
    // A static server may answer a missing file with the app's page.
    let html = response
        .headers()
        .get("content-type")
        .ok()
        .flatten()
        .is_some_and(|kind| kind.starts_with("text/html"));
    if !response.ok() || html {
        return Err(format!("{url}: {}", response.status()));
    }
    let body = response.array_buffer().map_err(|_| format!("{url}: no body"))?;
    let buffer = wasm_bindgen_futures::JsFuture::from(body)
        .await
        .map_err(|_| format!("{url}: no body"))?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// The page's `?name=` value.
fn query(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let prefix = format!("{name}=");
    let raw = search
        .trim_start_matches('?')
        .split('&')
        .find_map(|pair| pair.strip_prefix(prefix.as_str()))?;
    Some(
        js_sys::decode_uri_component(raw)
            .ok()
            .and_then(|value| value.as_string())
            .unwrap_or_else(|| raw.to_owned()),
    )
}
