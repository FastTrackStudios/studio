//! What the window and the stage measure on the phone, written where the
//! owner can share it: `layout-log.txt` in the app's Documents (the Files
//! app shows it: On My iPhone › Studio), and to stderr. Begun afresh each
//! launch; a line each time the Ignition page opens or the window changes
//! size, and once for the stage's first paint.

use std::io::Write as _;
use std::path::PathBuf;

const FILE: &str = "layout-log.txt";

fn path() -> PathBuf {
    crate::phone::library_root().join(FILE)
}

/// Start the log afresh: the build and the launch.
pub fn begin() {
    let head = format!(
        "studio-ios layout log, build {} ({})",
        env!("CARGO_PKG_VERSION"),
        std::env::var("FTS_NO_COMPOSITE").map_or("compositing on", |_| "compositing off")
    );
    if let Err(why) = std::fs::write(path(), format!("{head}\n")) {
        tracing::warn!(error = %why, "studio-ios: no layout log");
    }
    eprintln!("studio-ios layout: {head}");
}

/// One line, stamped with seconds since launch.
pub fn say(line: &str) {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let at = START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64();
    let line = format!("[{at:8.2}s] {line}");
    eprintln!("studio-ios layout: {line}");
    tracing::info!(line = %line, "studio-ios: layout");
    let written = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path())
        .and_then(|mut file| writeln!(file, "{line}"));
    if let Err(why) = written {
        tracing::debug!(error = %why, "studio-ios: layout log line lost");
    }
}

/// The window as winit has it: its surface, scale and safe area.
pub fn window_facts(window: &dyn dioxus_native::winit::window::Window) -> String {
    let size = window.surface_size();
    let outer = window.outer_size();
    let insets = window.safe_area();
    format!(
        "window surface {}x{} px, outer {}x{} px, scale {:.3}, safe area top {} bottom {} left {} right {} px",
        size.width,
        size.height,
        outer.width,
        outer.height,
        window.scale_factor(),
        insets.top,
        insets.bottom,
        insets.left,
        insets.right
    )
}

/// The view Blitz draws into, as UIKit has it: its bounds and scale, its
/// layer (a `CAMetalLayer`: its drawable's size and scale) and the layers
/// on it.
#[cfg(target_os = "ios")]
pub fn view_facts(ui_view: usize) -> String {
    use objc2::encode::{Encode, Encoding};
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: f64,
        y: f64,
    }
    // SAFETY: CGPoint is two CGFloats (f64 on 64-bit iOS).
    unsafe impl Encode for Point {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        w: f64,
        h: f64,
    }
    // SAFETY: CGSize is two CGFloats.
    unsafe impl Encode for Size {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        origin: Point,
        size: Size,
    }
    // SAFETY: CGRect is a CGPoint then a CGSize.
    unsafe impl Encode for Rect {
        const ENCODING: Encoding = Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
    }

    if ui_view == 0 {
        return "no view".to_owned();
    }
    // SAFETY: `ui_view` is winit's live UIView (the raw window handle's),
    // read on the main thread; every selector sent exists on UIView and
    // CALayer, and `drawableSize` is sent only to a layer that answers it.
    unsafe {
        let view = ui_view as *mut AnyObject;
        let bounds: Rect = msg_send![view, bounds];
        let frame: Rect = msg_send![view, frame];
        let view_scale: f64 = msg_send![view, contentScaleFactor];
        let layer: *mut AnyObject = msg_send![view, layer];
        if layer.is_null() {
            return format!(
                "view bounds {:.1}x{:.1} pt, scale {view_scale}, no layer",
                bounds.size.w, bounds.size.h
            );
        }
        let class = (*layer).class().name().to_string_lossy().into_owned();
        let layer_bounds: Rect = msg_send![layer, bounds];
        let contents_scale: f64 = msg_send![layer, contentsScale];
        let drawable = if msg_send![layer, respondsToSelector: objc2::sel!(drawableSize)] {
            let size: Size = msg_send![layer, drawableSize];
            format!("{:.0}x{:.0} px", size.w, size.h)
        } else {
            "none".to_owned()
        };
        let sublayers: *mut AnyObject = msg_send![layer, sublayers];
        let count: usize = if sublayers.is_null() { 0 } else { msg_send![sublayers, count] };
        format!(
            "view frame {:.1},{:.1} {:.1}x{:.1} pt, bounds {:.1}x{:.1} pt, scale {view_scale}; layer {class} {:.1}x{:.1} pt, contentsScale {contents_scale}, drawableSize {drawable}, sublayers {count}",
            frame.origin.x,
            frame.origin.y,
            frame.size.w,
            frame.size.h,
            bounds.size.w,
            bounds.size.h,
            layer_bounds.size.w,
            layer_bounds.size.h
        )
    }
}

#[cfg(not(target_os = "ios"))]
pub fn view_facts(_ui_view: usize) -> String {
    "not a phone".to_owned()
}
