//! What a browser keeps: its Cache storage, for this origin alone, under a
//! name of ours. It may let it go: when the device is short of room, and
//! Safari when nobody has been here for a week; not once it has agreed to keep
//! it ([`lasting`]).

/// This browser. `signed_in` says which sign-in is here.
#[derive(Debug, Clone, Copy)]
pub struct Browser {
    /// What the browser calls this store of its: what one keeps isn't in another.
    pub name: &'static str,
    pub signed_in: fn() -> Option<String>,
    /// What's put here is somebody's work, and nowhere else: the browser is
    /// asked to keep it for good. Not for copies of what Drive has: a browser
    /// may ask the person.
    pub work: bool,
}

/// Whether this browser keeps what's here for good, asked for once a page,
/// and again by the next: it may think otherwise of a site it knows better.
#[cfg(target_arch = "wasm32")]
pub use page::lasting;

/// Not a browser: nothing is kept.
#[cfg(not(target_arch = "wasm32"))]
pub async fn lasting() -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
mod page {
    use std::cell::RefCell;
    use std::rc::Rc;

    use futures_util::FutureExt as _;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast as _, JsValue};
    use wasm_bindgen_futures::JsFuture;

    use super::Browser;
    use crate::{Claim, Device};

    type Answer = futures_util::future::Shared<futures_util::future::LocalBoxFuture<'static, bool>>;

    thread_local! {
        static LASTING: RefCell<Option<Answer>> = const { RefCell::new(None) };
    }

    /// See [`super::lasting`].
    pub async fn lasting() -> bool {
        let answer = LASTING.with_borrow_mut(|asked| asked.get_or_insert_with(|| ask().boxed_local().shared()).clone());
        answer.await
    }

    /// False where the browser refuses, has no such thing, or never says.
    async fn ask() -> bool {
        let of = |object: &JsValue, name: &str| js_sys::Reflect::get(object, &name.into()).ok();
        let Some(storage) = web_sys::window()
            .and_then(|window| of(&of(&window, "navigator")?, "storage"))
            .filter(JsValue::is_object)
        else {
            return false;
        };
        for name in ["persisted", "persist"] {
            let answer = of(&storage, name)
                .and_then(|ask| ask.dyn_into::<js_sys::Function>().ok())
                .and_then(|ask| ask.call0(&storage).ok());
            let Some(answer) = answer else { return false };
            if JsFuture::from(js_sys::Promise::resolve(&answer))
                .await
                .is_ok_and(|yes| yes == JsValue::TRUE)
            {
                return true;
            }
        }
        false
    }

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

        async fn put(&self, key: &str, bytes: Vec<u8>) -> bool {
            let Some(cache) = cache(self.name).await else { return false };
            let body = js_sys::Uint8Array::from(bytes.as_slice());
            let Ok(response) = web_sys::Response::new_with_opt_js_u8_array(Some(&body)) else {
                return false;
            };
            let kept = JsFuture::from(cache.put_with_str(&address(key), &response)).await.is_ok();
            if kept && self.work {
                // Not waited for: a person asked may take their time.
                wasm_bindgen_futures::spawn_local(async {
                    lasting().await;
                });
            }
            kept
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

        fn signed_in(&self) -> Option<String> {
            (self.signed_in)()
        }

        /// A Web Lock (typed by web-sys only behind a flag, so asked by name);
        /// a browser with none has its pages as if each were alone.
        async fn claim(&self, key: &str) -> Option<Claim> {
            let of = |object: &JsValue, name: &str| js_sys::Reflect::get(object, &name.into()).ok();
            let locks = web_sys::window()
                .and_then(|window| of(&of(&window, "navigator")?, "locks"))
                .filter(JsValue::is_object);
            let asked = locks.and_then(|locks| Some((of(&locks, "request")?.dyn_into::<js_sys::Function>().ok()?, locks)));
            let Some((request, locks)) = asked else {
                return Some(Claim::new(|| {}));
            };
            let options = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&options, &"ifAvailable".into(), &JsValue::TRUE);
            let name = JsValue::from(format!("{}/{key}", self.name));
            // Held until this is called.
            let let_go: Rc<RefCell<Option<js_sys::Function>>> = Rc::default();
            let answer = js_sys::Promise::new(&mut |tell, _| {
                let (let_go, told) = (let_go.clone(), tell.clone());
                let held = Closure::once_into_js(move |lock: JsValue| -> JsValue {
                    if !lock.is_object() {
                        let _ = told.call1(&JsValue::NULL, &JsValue::FALSE);
                        return JsValue::UNDEFINED;
                    }
                    let until = js_sys::Promise::new(&mut |done, _| *let_go.borrow_mut() = Some(done));
                    let _ = told.call1(&JsValue::NULL, &JsValue::TRUE);
                    until.into()
                });
                if request.call3(&locks, &name, &options, &held).is_err() {
                    let _ = tell.call1(&JsValue::NULL, &JsValue::FALSE);
                }
            });
            let got = JsFuture::from(answer).await.is_ok_and(|got| got.is_truthy());
            got.then(|| {
                Claim::new(move || {
                    if let Some(let_go) = let_go.take() {
                        let _ = let_go.call0(&JsValue::NULL);
                    }
                })
            })
        }
    }
}

/// Not a browser (the workspace's checks build this natively): nothing is kept.
#[cfg(not(target_arch = "wasm32"))]
impl crate::Device for Browser {
    async fn get(&self, _key: &str) -> Option<Vec<u8>> {
        None
    }

    async fn put(&self, _key: &str, _bytes: Vec<u8>) -> bool {
        false
    }

    async fn remove(&self, _key: &str) {}

    async fn clear(&self) {}

    async fn patience(&self) {
        std::future::pending().await
    }

    fn signed_in(&self) -> Option<String> {
        (self.signed_in)()
    }

    async fn claim(&self, _key: &str) -> Option<crate::Claim> {
        Some(crate::Claim::new(|| {}))
    }
}
