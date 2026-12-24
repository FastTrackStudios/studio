//! An AU's own view (Apple's AUDelay has one on every Mac), opened, shown,
//! closed by the host and closed by a person, through a main loop on this
//! process's real main thread: AppKit's views can't be made anywhere
//! else, so this test runs its own `main` (no harness), the main thread
//! stepping what the host gives it while the host is called from another.
//! Its windows are plain views, no window on screen.

fn main() {
    #[cfg(target_os = "macos")]
    mac::run();
}

#[cfg(target_os = "macos")]
mod mac {
    use std::{
        collections::BTreeMap,
        sync::{
            Arc, Mutex, PoisonError,
            mpsc::{self, Receiver, Sender},
        },
    };

    use au_host::{AuHost, Setup, Shown};
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::NSView;
    use plugin_host::{
        EditorWindow, EditorWindows, Format, MainLoop, MainThreadWork, ParentWindow, PluginError, PluginHost, PluginId, Waker,
    };

    enum ToMain {
        Adopt(MainThreadWork),
        Step,
        /// A check, run on the main thread.
        Run(Box<dyn FnOnce() + Send>),
    }

    struct Loop(Mutex<Sender<ToMain>>);

    impl MainLoop for Loop {
        fn adopt(&self, work: MainThreadWork) -> Waker {
            let to_main = self.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
            to_main.send(ToMain::Adopt(work)).unwrap();
            let to_main = Mutex::new(to_main);
            Box::new(move || {
                let _ = to_main.lock().unwrap_or_else(PoisonError::into_inner).send(ToMain::Step);
            })
        }
    }

    /// A window that's a view (by address, made and let go of on the main thread).
    struct Window {
        view: usize,
        title: String,
        size: (u32, u32),
    }

    /// Windows that are views.
    #[derive(Default)]
    struct Views {
        open: Mutex<BTreeMap<u64, Window>>,
        closed: Mutex<Vec<u64>>,
        next: Mutex<u64>,
        opened: Mutex<u32>,
    }

    impl EditorWindows for Views {
        fn open(&self, title: String, width: u32, height: u32) -> Result<EditorWindow, PluginError> {
            let main = MainThreadMarker::new().expect("windows are made on the main thread");
            let view = Retained::into_raw(NSView::new(main)) as usize;
            let mut next = self.next.lock().unwrap();
            *next += 1;
            *self.opened.lock().unwrap() += 1;
            self.open.lock().unwrap().insert(
                *next,
                Window {
                    view,
                    title,
                    size: (width, height),
                },
            );
            Ok(EditorWindow {
                id: *next,
                parent: ParentWindow::Cocoa { view },
            })
        }

        fn resize(&self, id: u64, width: u32, height: u32) {
            if let Some(window) = self.open.lock().unwrap().get_mut(&id) {
                window.size = (width, height);
            }
        }

        fn close(&self, id: u64) {
            assert!(MainThreadMarker::new().is_some(), "closed on the main thread");
            if let Some(window) = self.open.lock().unwrap().remove(&id) {
                // SAFETY: the view `open` made and gave up as a raw pointer, taken back once.
                drop(unsafe { Retained::from_raw(window.view as *mut NSView) });
            }
        }

        fn closed(&self) -> Vec<u64> {
            std::mem::take(&mut self.closed.lock().unwrap())
        }
    }

    impl Views {
        /// The one window open: its title, size, and its views' count.
        fn the_one(&self) -> Option<(String, (u32, u32), usize)> {
            let open = self.open.lock().unwrap();
            assert!(open.len() <= 1, "one window at most");
            open.values().next().map(|window| {
                // SAFETY: a view `open` made, alive while it's in `open`; on the main thread.
                let view = unsafe { &*(window.view as *const NSView) };
                (window.title.clone(), window.size, view.subviews().count())
            })
        }

        /// A person closes the window that's open: it goes, with its views,
        /// and is said to be closed.
        fn close_by_hand(&self) {
            let id = *self.open.lock().unwrap().keys().next().expect("a window open");
            self.close(id);
            self.closed.lock().unwrap().push(id);
        }
    }

    pub fn run() {
        assert!(MainThreadMarker::new().is_some(), "a test with no harness runs on the main thread");
        let (to_main, from_others) = mpsc::channel();
        let views = Arc::new(Views::default());
        let checks = to_main.clone();
        let shown = Shown {
            windows: Arc::clone(&views) as Arc<dyn EditorWindows>,
            main_loop: Arc::new(Loop(Mutex::new(to_main.clone()))),
        };
        let on_main = {
            let views = Arc::clone(&views);
            move |check: fn(&Views)| {
                let (done, finished) = mpsc::channel();
                let views = Arc::clone(&views);
                checks
                    .send(ToMain::Run(Box::new(move || {
                        check(&views);
                        done.send(()).unwrap();
                    })))
                    .unwrap();
                finished.recv().expect("the check passed");
            }
        };
        let counted = Arc::clone(&views);
        let host_side = std::thread::spawn(move || {
            let host = AuHost::new(Setup {
                editors: true,
                shown: Some(shown),
            });
            let delay = host.instantiate(PluginId::new(Format::Au, "aufx.dely.appl")).unwrap();

            // Opened: its view, in a window its size, titled with its name.
            let token = host.open_editor(delay).unwrap();
            assert_eq!(host.instance(delay).unwrap().editor, Some(token));
            on_main(|views| {
                let (title, (width, height), inside) = views.the_one().expect("a window for its view");
                assert!(title.contains("AUDelay"), "titled {title}");
                assert!(width > 1 && height > 1, "its view's size, {width}×{height}");
                assert_eq!(inside, 1, "its view is in the window");
            });
            assert_eq!(host.open_editor(delay).unwrap(), token, "opening it again is the one open");

            // Closed by the host: its window goes.
            host.close_editor(delay).unwrap();
            on_main(|views| assert!(views.the_one().is_none(), "its window closed"));
            assert!(matches!(host.close_editor(delay), Err(PluginError::EditorClosed)));

            // Closed by a person: its editor is let go of; opening it again shows it anew.
            host.open_editor(delay).unwrap();
            on_main(Views::close_by_hand);
            on_main(|_| {});
            assert_eq!(host.instance(delay).unwrap().editor, None, "closed at its window");
            assert!(matches!(host.close_editor(delay), Err(PluginError::EditorClosed)));
            host.open_editor(delay).unwrap();
            on_main(|views| assert_eq!(views.the_one().map(|(.., inside)| inside), Some(1), "shown anew"));

            // Released with its editor open: the view goes first, then the unit.
            host.release(delay).unwrap();
            on_main(|_| {});
            on_main(|views| assert!(views.the_one().is_none(), "its window closed with it"));
            assert_eq!(*counted.opened.lock().unwrap(), 3, "three windows, one at a time");
        });
        serve(&from_others, &host_side);
        host_side.join().expect("the host's side passed");
        println!("view: an AU's view opened, shown, closed by the host and by a person, released: ok");
    }

    /// The main thread: adopt what the host gives, step it after every
    /// message, run the checks, until the host's side ends.
    fn serve(from_others: &Receiver<ToMain>, host_side: &std::thread::JoinHandle<()>) {
        let mut pumps: Vec<Box<dyn FnMut() -> bool>> = Vec::new();
        loop {
            let Ok(message) = from_others.recv_timeout(std::time::Duration::from_millis(16)) else {
                if host_side.is_finished() {
                    return;
                }
                pumps.retain_mut(|pump| pump());
                continue;
            };
            match message {
                ToMain::Adopt(work) => pumps.push(work()),
                ToMain::Step => {}
                ToMain::Run(check) => check(),
            }
            pumps.retain_mut(|pump| pump());
        }
    }
}
