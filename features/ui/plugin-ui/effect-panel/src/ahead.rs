//! Panels made before they're drawn. A look of thousands of parts takes up
//! to a third of a second to make, which a window would stand still for:
//! so one of each look in use is kept made, on a thread of its own, and
//! made again as soon as it's taken.

use std::sync::{Arc, Mutex, PoisonError};

use face_library::Package;

use crate::PanelSurface;

/// How many looks are kept made, the last ones used: about what one song's
/// effects open with.
const KEPT: usize = 12;

/// The panels kept made, the last used last.
#[derive(Clone, Default)]
pub struct Ahead {
    kept: Arc<Mutex<Vec<Kept>>>,
    /// Held by the one being made: a song just opened asks for all it uses.
    turn: Arc<Mutex<()>>,
}

struct Kept {
    package: Arc<Package>,
    /// None while it's being made.
    panel: Option<PanelSurface>,
}

impl Ahead {
    fn kept(&self) -> std::sync::MutexGuard<'_, Vec<Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keep one of `package` made. One kept of the same look read earlier
    /// goes, as does the one unused longest past [`KEPT`].
    pub fn make(&self, package: &Arc<Package>) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let gone = {
            let mut kept = self.kept();
            if kept.iter().any(|one| Arc::ptr_eq(&one.package, package)) {
                return;
            }
            // (One look has a drawing for each place it is played at.)
            let drawing = |of: &Package| (of.face.id().to_owned(), of.face.size());
            let new = drawing(package);
            let mut gone: Vec<Kept> = kept.extract_if(.., |one| drawing(&one.package) == new).collect();
            if kept.len() >= KEPT {
                gone.push(kept.remove(0));
            }
            kept.push(Kept {
                package: Arc::clone(package),
                panel: None,
            });
            gone
        };
        let (ahead, wanted) = (self.clone(), Arc::clone(package));
        let making = move || {
            drop(gone);
            let _turn = ahead.turn.lock().unwrap_or_else(PoisonError::into_inner);
            let panel = PanelSurface::new(Arc::clone(&wanted));
            let mut kept = ahead.kept();
            if let Some(one) = kept.iter_mut().find(|one| Arc::ptr_eq(&one.package, &wanted)) {
                one.panel = Some(panel);
            }
        };
        // Not started: nothing is made ahead, and the drawing makes its own.
        if std::thread::Builder::new().name("panel ahead".into()).spawn(making).is_err() {
            self.kept().retain(|one| !Arc::ptr_eq(&one.package, package));
        }
    }

    /// A panel of `package` for a drawing: the one kept, else one made now.
    /// The next is made meanwhile.
    #[must_use]
    pub fn take(&self, package: &Arc<Package>) -> PanelSurface {
        let made = {
            let mut kept = self.kept();
            let ready = kept
                .iter()
                .position(|one| Arc::ptr_eq(&one.package, package) && one.panel.is_some());
            ready.and_then(|at| kept.remove(at).panel)
        };
        let panel = made.unwrap_or_else(|| PanelSurface::new(Arc::clone(package)));
        self.make(package);
        panel
    }

    /// Whether one of `package` is there to take.
    #[must_use]
    pub fn is_ready(&self, package: &Arc<Package>) -> bool {
        self.kept()
            .iter()
            .any(|one| Arc::ptr_eq(&one.package, package) && one.panel.is_some())
    }
}
