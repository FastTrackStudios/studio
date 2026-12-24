//! The app stopped by a fault: a page that would stand there dead says so and
//! starts again. In its first seconds it does that by itself, once.

/// Listens for the app's faults, for the page's life.
#[cfg(target_arch = "wasm32")]
const LISTEN: &str = r##"(() => {
    const AGAIN = "keyflow-started-again";
    const kept = (use) => { try { return use(sessionStorage); } catch { return null; } };
    let stopped = false;
    const start = () => { window.onbeforeunload = null; location.reload(); };
    const stop = () => {
        if (stopped) return;
        stopped = true;
        if (performance.now() < 20000 && !kept((s) => s.getItem(AGAIN)) && kept((s) => (s.setItem(AGAIN, "1"), true))) return start();
        const said = document.createElement("div");
        said.id = "keyflow-stopped";
        said.setAttribute("role", "alertdialog");
        said.style = "position:fixed; inset:0; z-index:2147483647; display:flex; flex-direction:column; gap:18px; align-items:center; justify-content:center; background:rgb(13 14 16 / 0.86); color:#f1f2f4; font:600 17px system-ui, sans-serif;";
        const words = document.createElement("div");
        words.textContent = "Keyflow stopped";
        const again = document.createElement("button");
        again.textContent = "Start again";
        again.style = "min-height:48px; padding:0 26px; border:0; border-radius:14px; background:#6d28d9; color:#fff; font:inherit; cursor:pointer;";
        again.onclick = start;
        said.append(words, again);
        document.body.append(said);
        again.focus();
    };
    // A trap; or the stack or the memory run out, which Safari and Chrome say as a RangeError.
    const fault = (why) => { if (why instanceof WebAssembly.RuntimeError || (why instanceof RangeError && /call stack|memory/i.test(why.message))) stop(); };
    addEventListener("keyflow-panicked", () => setTimeout(stop));
    addEventListener("error", (event) => fault(event.error));
    addEventListener("unhandledrejection", (event) => fault(event.reason));
    setTimeout(() => { if (!stopped) kept((s) => s.removeItem(AGAIN)); }, 30000);
})()"##;

/// A panic, told by its hook: said on the page whatever caught its trap.
pub fn panicked() {
    #[cfg(target_arch = "wasm32")]
    let _ = js_sys::eval(r#"dispatchEvent(new Event("keyflow-panicked"))"#);
}

/// Called first in the page's `main`. Nowhere but a browser: nothing.
pub fn start_again() {
    #[cfg(target_arch = "wasm32")]
    if js_sys::eval(LISTEN).is_err() {
        tracing::warn!("a fault won't be said on the page");
    }
}
