//! What a browser keeps: its Cache storage, for this origin alone, under a
//! name of ours. (It may let it go when the device is short of room.)

/// This browser. `left` says whether whoever was signed in signed out.
#[derive(Debug, Clone, Copy)]
pub struct Browser {
    /// What the browser calls this store of its: what one keeps isn't in another.
    pub name: &'static str,
    pub left: fn() -> bool,
}

#[cfg(target_arch = "wasm32")]
mod page {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen_futures::JsFuture;

    use super::Browser;
    use crate::Device;

    /// How long Drive is waited for when what was asked is kept, ms.
    const PATIENCE_MS: i32 = 6000;

    fn caches() -> Option<web_sys::CacheStorage> {
        // None on a page with no secure origin.
        web_sys::window()?.caches().ok()
    }

    async fn cache(name: &str) -> Option<web_sys::Cache> {
        JsFuture::from(caches()?.open(name)).await.ok()?.dyn_into().ok()
    }

    /// A key as the address it is kept under (never fetched).
    fn address(key: &str) -> String {
        format!("/_kept/{}", String::from(js_sys::encode_uri_component(key)))
    }

    impl Device for Browser {
        async fn get(&self, key: &str) -> Option<Vec<u8>> {
            let found = JsFuture::from(cache(self.name).await?.match_with_str(&address(key))).await.ok()?;
            let response: web_sys::Response = found.dyn_into().ok()?;
            let bytes = JsFuture::from(response.array_buffer().ok()?).await.ok()?;
            Some(js_sys::Uint8Array::new(&bytes).to_vec())
        }

        async fn put(&self, key: &str, bytes: Vec<u8>) {
            let Some(cache) = cache(self.name).await else { return };
            let body = js_sys::Uint8Array::from(bytes.as_slice());
            if let Ok(response) = web_sys::Response::new_with_opt_js_u8_array(Some(&body)) {
                let _ = JsFuture::from(cache.put_with_str(&address(key), &response)).await;
            }
        }

        async fn remove(&self, key: &str) {
            if let Some(cache) = cache(self.name).await {
                let _ = JsFuture::from(cache.delete_with_str(&address(key))).await;
            }
        }

        async fn clear(&self) {
            if let Some(caches) = caches() {
                let _ = JsFuture::from(caches.delete(self.name)).await;
            }
        }

        async fn patience(&self) {
            let waited = js_sys::Promise::new(&mut |done, _| {
                let set = web_sys::window().and_then(|window| {
                    window
                        .set_timeout_with_callback_and_timeout_and_arguments_0(&done, PATIENCE_MS)
                        .ok()
                });
                debug_assert!(set.is_some(), "a page has a timer");
            });
            let _ = JsFuture::from(waited).await;
        }

        fn left(&self) -> bool {
            (self.left)()
        }
    }
}

/// Not a browser (the workspace's checks build this natively): nothing is kept.
#[cfg(not(target_arch = "wasm32"))]
impl crate::Device for Browser {
    async fn get(&self, _key: &str) -> Option<Vec<u8>> {
        None
    }

    async fn put(&self, _key: &str, _bytes: Vec<u8>) {}

    async fn remove(&self, _key: &str) {}

    async fn clear(&self) {}

    async fn patience(&self) {
        std::future::pending().await
    }

    fn left(&self) -> bool {
        (self.left)()
    }
}
