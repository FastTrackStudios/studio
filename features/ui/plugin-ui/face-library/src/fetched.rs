//! A package out of files fetched one by one, for a page that has no folders
//! to read (a browser). Only its drawing for a phone is fetched: a twentieth
//! of the whole package.

use std::collections::BTreeMap;
use std::future::Future;

use effect_face::{Place, Refusal, Schema, manifest};
use frame::document::proto::{Asset, AssetId};
use frame::document::{io, text};
use frame::surface::runtime::Surface;

use crate::{Origin, Package, catalog, unbound};

/// `effect`'s Pro as a phone has it. `get` answers a file of the factory's
/// folder by its path in it (`comp/pro/face.styx`), or that it isn't there.
///
/// # Errors
/// What is missing in it, or doesn't fit its effect.
pub async fn on_a_phone<F>(effect: &str, schemas: &[Schema], get: impl Fn(String) -> F) -> Result<Package, Refusal>
where
    F: Future<Output = Option<Vec<u8>>>,
{
    let folder = format!("{effect}/pro");
    let refuse = |why: String| Refusal {
        package: folder.clone(),
        reasons: vec![why],
    };
    let read = async |file: &str| {
        let bytes = get(format!("{folder}/{file}"))
            .await
            .ok_or_else(|| refuse(format!("{file} isn't there")))?;
        String::from_utf8(bytes).map_err(|_| refuse(format!("{file} isn't text")))
    };
    let manifest = effect_face::read(&read(manifest::FILE).await?).map_err(|why| refuse(format!("{}: {why}", manifest::FILE)))?;
    let drawing = (manifest.sizes.iter())
        .find(|drawing| drawing.place == Place::Phone)
        .ok_or_else(|| refuse("it has no drawing for a phone".into()))?;
    let markup = read(&drawing.document).await?;
    let beside = format!("{}{}", drawing.document, io::ASSETS_SUFFIX);
    let listed = io::manifest_files(&read(&format!("{beside}/{}", io::MANIFEST)).await?).map_err(refuse)?;
    let mut assets: BTreeMap<AssetId, Asset> = BTreeMap::new();
    for (id, mime, file) in listed {
        let bytes = get(format!("{folder}/{beside}/{file}")).await;
        let asset = Asset::new(mime, bytes.unwrap_or_default());
        if asset.id != id {
            return Err(refuse(format!("{file} isn't there as it was drawn with")));
        }
        assets.insert(id, asset);
    }
    let scene = text::parse(&markup, assets).map_err(|why| refuse(format!("{}: {why}", drawing.document)))?;

    let schema = (schemas.iter())
        .find(|schema| schema.effect == manifest.effect)
        .ok_or_else(|| refuse(format!("there is no effect \"{}\" here", manifest.effect)))?;
    let face = effect_face::check(&manifest, schema)?;
    let face = effect_face::dimensions(&drawing.size)
        .map(|size| face.sized(size))
        .ok_or_else(|| refuse("its drawing for a phone has no size".into()))?;
    let catalog = catalog(&face);
    let reasons = unbound(&Surface::from_scene(scene.clone()), &catalog, &drawing.document);
    if !reasons.is_empty() {
        return Err(Refusal {
            package: face.id().into(),
            reasons,
        });
    }
    Ok(Package {
        face,
        scene,
        catalog,
        folder: folder.into(),
        origin: Origin::Factory,
        sizes: Vec::new(),
    })
}
