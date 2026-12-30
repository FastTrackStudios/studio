//! A rejected volume drag offers the same unlock in the row and the strip.
use dioxus::prelude::*;
use mixer::StripId;

#[derive(Clone, Copy, PartialEq)]
pub struct LockNotice(Signal<Option<StripId>>);

impl LockNotice {
    pub fn use_new() -> Self {
        Self(use_signal(|| None))
    }
    pub fn show(mut self, id: StripId) {
        self.0.set(Some(id));
    }
}

#[component]
pub fn UnlockVolume(notice: LockNotice) -> Element {
    let mut shown = notice.0;
    let execute = crate::use_execute();
    use_effect(move || {
        if let Some(id) = shown() {
            spawn(async move {
                futures_timer::Delay::new(std::time::Duration::from_secs(4)).await;
                if *shown.peek() == Some(id) {
                    shown.set(None);
                }
            });
        }
    });
    let Some(id) = shown() else { return rsx! {} };
    rsx! {
        button {
            "data-unlock-volume": "",
            style: "position:absolute; top:8px; left:8px; z-index:20; height:44px; border:1px solid #52525b; border-radius:10px; padding:0 12px; color:#fafafa; background:#24252a; font:inherit; font-size:13px;",
            onpointerdown: move |e| e.stop_propagation(),
            onmousedown: move |e| e.stop_propagation(),
            onclick: move |e| {
                e.stop_propagation();
                shown.set(None);
                crate::run(execute, "unlock", mixer_view_model::gesture::toggle_volume_lock(id,true));
            },
            "Locked · Unlock"
        }
    }
}
