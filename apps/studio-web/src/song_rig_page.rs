//! A song's rig in the rig editor, opened from the song's mixer: the one
//! place a rig is edited (`signal-live-view`), over the profile the pressed
//! insert holds. Each edit is the song's own ([`ChainAction::SetBlockState`]):
//! undone with the song's, kept in its file, heard by what plays it. The way
//! out is the mixer, as it was left.

#![cfg_attr(
    not(feature = "session-pages"),
    allow(dead_code, reason = "opened from the mixer: a site without one never does")
)]

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use effect_chains::{BlockId, EffectsAction};
use launcher_model::navigation::Tab;
use project::{ProjectAction, ProjectState};
use signal::ChainAction;
use signal_live_view::{Around, Live, LiveRef};
use signal_performance::{Profile, ProfileDocument, RigError};

use crate::signal::{PhoneTabs, TabPage, WayOut};

/// The processor whose block holds a rig.
const RIG: &str = "fts:signal";

/// The rig opened, and the song it's in.
#[derive(Clone, Copy, PartialEq)]
pub struct SongRig {
    pub project: ReadSignal<ProjectState>,
    /// An edit of the song; a refusal's words.
    pub run: Callback<ProjectAction, Result<(), String>>,
    pub block: BlockId,
    /// A phone: a page at a time.
    pub phone: bool,
    pub on_close: Callback<()>,
}

/// The rig insert `block` holds, if it is one: its state, and its profile.
fn held(project: &ProjectState, block: BlockId) -> Option<(&str, Profile)> {
    let (.., held) = project.effects.block(block.0)?;
    let state = held.state.as_deref().filter(|_| held.kind.processor().to_string() == RIG)?;
    Some((state, serde_json::from_str(state).ok()?))
}

/// Whether insert `block` is a rig the editor opens (another effect, or a
/// Signal chain with no patches, has a page of its own).
pub fn is_rig(project: &ProjectState, block: BlockId) -> bool {
    held(project, block).is_some()
}

/// The rig editor's page: Signal's chunk, fetched when a rig is first opened.
pub fn chunk(of: SongRig) -> crate::split::Chunk {
    crate::split::Chunk::Signal(crate::signal::SignalTabProps {
        tab: Tab::Signal,
        library: None,
        door: None,
        whole: true,
        of_song: Some(of),
    })
}

/// The profile where the song keeps it: the insert's state.
struct InSong {
    of: SongRig,
    /// The state last read and its profile: it's asked for ten times a second.
    read: RefCell<Option<(String, Profile)>>,
}

impl ProfileDocument for InSong {
    fn profile(&self) -> Option<Profile> {
        let project = self.of.project.peek();
        let (.., block) = project.effects.block(self.of.block.0)?;
        let state = block.state.as_deref()?;
        if let Some((was, profile)) = &*self.read.borrow()
            && was == state
        {
            return Some(profile.clone());
        }
        let (state, profile) = held(&project, self.of.block)?;
        *self.read.borrow_mut() = Some((state.to_owned(), profile.clone()));
        Some(profile)
    }

    fn edit(&self, profile: &Profile) -> Result<(), RigError> {
        let refused = |why: String| RigError::Refused { why };
        let action = {
            let project = self.of.project.peek();
            let found = project.effects.block(self.of.block.0);
            let (owner, layer, block) = found.ok_or_else(|| refused("the rig isn't in the song any more".to_owned()))?;
            EffectsAction {
                owner,
                action: ChainAction::SetBlockState {
                    layer: layer.to_owned(),
                    block: block.id.clone(),
                    state: Some(serde_json::to_string(profile).map_err(|why| refused(why.to_string()))?),
                },
            }
        };
        self.of.run.call(action.into()).map_err(refused)
    }
}

/// The rig editor over the song's rig, and the way back to its mixer. Gone
/// when the insert is.
#[component]
pub fn SongRigPage(of: SongRig) -> Element {
    let live = use_hook(|| {
        let profile = held(&of.project.peek(), of.block).map(|(_, profile)| profile)?;
        let document = InSong {
            of,
            read: RefCell::default(),
        };
        let mut live = Live::unplugged(profile);
        live.document = Rc::new(document);
        // The song sounds it: the editor has no device to name.
        live.device = "In the song".to_owned();
        Some(LiveRef(Rc::new(live)))
    });
    use_effect(move || {
        if !is_rig(&of.project.read(), of.block) {
            of.on_close.call(());
        }
    });
    let mut page = use_signal(|| Tab::Signal);
    let Some(live) = live else { return rsx! {} };
    let out = EventHandler::new(move |()| of.on_close.call(()));
    rsx! {
        div { "data-song-rig": "{of.block.0}", style: "position:absolute; inset:0; display:flex; background:#0c0c0e;",
            if of.phone {
                TabPage { key: "{page().name()}", tab: page(), live, foot: 80 }
                PhoneTabs {
                    on: page(),
                    onpick: move |to| page.set(to),
                    out: Some(WayOut { name: "Mixer", icon: launcher_view::tab_icon(Tab::Mixer), to: out }),
                }
            } else {
                signal_live_view::SignalLive { live, around: Some(Around::way_out("Mixer", out)) }
            }
        }
    }
}

#[cfg(all(test, feature = "session-pages"))]
mod tests {
    use effect_chains::Owner;
    use headless_window::Headless;
    use launcher_model::navigation::{Opened, Place, Where};
    use launcher_view::InLauncher;
    use show_position::{ShowPlayer, SongOf};

    use super::*;
    use crate::session_touched::Touched;
    use crate::session_view::{Played, SessionViews};

    type Kept = Rc<RefCell<Option<ProjectState>>>;

    /// A song of one track, Keys, with a rig on it, and the rig's insert.
    fn song() -> (ProjectState, BlockId) {
        let id = track::TrackId(1);
        let keys = ProjectState::default()
            .apply(
                &track::TrackAction::AddTrack {
                    track: track::Track::new(id, "Keys"),
                }
                .into(),
            )
            .unwrap();
        let added = mixer_view_model::inserts::add(&keys, Owner::Track(id), "fts:comp");
        let Some((insert, mixer_view_model::Edit::Project(ProjectAction::Effects(mut add)))) = added else {
            panic!("an insert is offered")
        };
        let ChainAction::AddBlock { block, .. } = &mut add.action else {
            panic!("it's a block added")
        };
        block.kind = signal::BlockKind::Signal("signal".to_owned());
        block.name = "Rig".to_owned();
        block.params.clear();
        block.state = Some(serde_json::to_string(&signal_performance::worship_bass("captures")).unwrap());
        let song = keys.apply(&add.into()).unwrap();
        assert!(is_rig(&song, insert));
        (song, insert)
    }

    /// The mixer over the song, `phone` or wide; what it keeps in the context's.
    #[component]
    fn Mixer(phone: bool) -> Element {
        let (kept, project) = (use_context::<Kept>(), use_context::<ProjectState>());
        use_context_provider(session_touch::Stay::new);
        let set = setlist::SetlistId("s".to_owned());
        let (home, order) = (use_signal(Default::default), use_signal(|| None));
        let at = use_signal(|| Where::at(Place::Setlists).push(Opened::Setlist(set)).show_tab(Tab::Mixer));
        let press = use_callback(|_| {});
        use_context_provider(|| InLauncher {
            home,
            at,
            order,
            press: EventHandler::new(move |to| press.call(to)),
        });
        let nowhere = use_callback(|_| {});
        let touch = phone.then(|| Touched {
            width: 402.0,
            songs: Vec::new(),
            read: Rc::default(),
            on_open: EventHandler::new(move |_: usize| nowhere.call(())),
            mode: launcher_model::device_mode::DeviceMode::default(),
            on_mode: EventHandler::new(move |_| nowhere.call(())),
        });
        let played = Played {
            player: use_hook(|| Rc::new(crate::show::ClockPlayer::default()) as Rc<dyn ShowPlayer>),
            forward: None,
            keep: Some(use_hook(|| {
                Rc::new(move |_: &ProjectState, now: &ProjectState| *kept.borrow_mut() = Some(now.clone()))
            })),
            levels: None,
            mastering: None,
            rests: Default::default(),
        };
        let song = SongOf {
            setlist: "s".into(),
            song: 0,
        };
        let (wide, high) = if phone { (402, 874) } else { (1440, 900) };
        rsx! {
            div { style: "position:relative; width:{wide}px; height:{high}px; background:#0c0c0e;",
                SessionViews { tab: Tab::Mixer, project, song, played, touch, there: None, line: None }
            }
        }
    }

    struct Hand {
        window: Headless,
        now: f64,
    }

    impl Hand {
        fn on(phone: bool, project: ProjectState, kept: Kept) -> Hand {
            let page = VirtualDom::new_with_props(Mixer, MixerProps { phone })
                .with_root_context(kept)
                .with_root_context(project);
            let window = Headless::new(page, if phone { (402, 874) } else { (1440, 900) }, 0.0);
            let mut hand = Hand { window, now: 0.0 };
            hand.settle();
            hand
        }

        fn settle(&mut self) {
            for _ in 0..12 {
                self.now += 50.0;
                self.window.settle(self.now);
            }
        }

        fn press(&mut self, what: &str) {
            let at = self.window.middle(what).unwrap_or_else(|| panic!("{what} is there"));
            self.window.down(at, self.now);
            self.window.up(at, self.now + 40.0);
            self.settle();
        }

        fn sees(&self, what: &str) -> bool {
            self.window.find(what).is_some()
        }

        /// The picture kept in the folder `STUDIO_WEB_SHOTS` names, to look at.
        fn keep(&mut self, name: &str) {
            if let Some(folder) = std::env::var_os("STUDIO_WEB_SHOTS") {
                headless_window::write_png(&std::path::Path::new(&folder).join(name), &self.window.pixels()).expect("kept");
            }
        }
    }

    #[test]
    fn a_rig_pressed_in_the_mixer_opens_the_rig_editor_and_its_way_out_is_the_mixer() {
        let (song, insert) = song();
        let mut hand = Hand::on(false, song, Kept::default());
        hand.press(&format!("[data-fx-slot=\"{}\"]", insert.0));
        assert!(hand.sees("[data-song-rig]") && hand.sees("[data-foot=way-out]"), "the whole editor");
        assert!(!hand.sees("[data-effect-window]"), "not the panel beside the mixer");
        hand.keep("song-rig-wide.png");
        hand.press("[data-foot=way-out]");
        assert!(!hand.sees("[data-song-rig]"));
        hand.press(&format!("[data-fx-slot=\"{}\"]", insert.0));
        assert!(hand.sees("[data-song-rig]"), "the mixer is there again, and opens it again");
    }

    #[test]
    fn on_a_phone_a_rig_opens_from_its_strips_effects_and_its_last_tab_is_the_way_back() {
        let (song, _) = song();
        let mut hand = Hand::on(true, song, Kept::default());
        hand.press("[data-touch-strip=Keys] [data-touch=effects]");
        hand.press("[data-touch-side=Effects]");
        hand.press("[data-touch-effect=Rig]");
        hand.keep("song-rig-phone-effect.png");
        hand.press("[data-touch=rig-editor]");
        assert!(hand.sees("[data-song-rig] [data-signal-tab=Signal]"), "the rig's first page");
        hand.keep("song-rig-phone.png");
        hand.press("[data-signal-to=Switches]");
        assert!(hand.sees("[data-signal-tab=Switches]"));
        hand.keep("song-rig-phone-switches.png");
        hand.press("[data-signal-to=Mixer]");
        assert!(!hand.sees("[data-song-rig]"));
        assert!(hand.sees("[data-touch=rig-editor]"), "where it was opened from");
    }

    /// The song `Edited` edits, its rig's document handed to the test.
    type Handed = Rc<RefCell<Option<(InSong, Signal<ProjectState>)>>>;

    #[component]
    fn Edited() -> Element {
        let (start, handed) = (use_context::<(ProjectState, BlockId)>(), use_context::<Handed>());
        let mut project = use_signal(|| start.0.clone());
        let run = use_callback(move |action: ProjectAction| {
            let next = project.peek().apply(&action).map_err(|why| why.to_string())?;
            project.set(next);
            Ok(())
        });
        let on_close = use_callback(|()| {});
        use_hook(|| {
            let of = SongRig {
                project: project.into(),
                run,
                block: start.1,
                phone: false,
                on_close,
            };
            let read = RefCell::default();
            *handed.borrow_mut() = Some((InSong { of, read }, project));
        });
        rsx! {}
    }

    #[test]
    fn an_edit_of_the_rig_is_the_songs_and_the_songs_is_the_editors() {
        let handed = Handed::default();
        let (before, insert) = song();
        let mut page = VirtualDom::new(Edited)
            .with_root_context(handed.clone())
            .with_root_context((before.clone(), insert));
        page.rebuild_in_place();
        let (document, mut project) = handed.take().expect("mounted");
        page.in_runtime(|| {
            let mut rig = document.profile().expect("the song's rig");
            rig.stacks[0].name = "Glass".to_owned();
            document.edit(&rig).expect("the song takes it");
            let (_, kept) = held(&project.peek(), insert).expect("still a rig");
            assert_eq!(kept.stacks[0].name, "Glass", "kept in the song");
            // Undone in the song (or edited by somebody else): read back.
            project.set(before.clone());
            assert_ne!(document.profile().expect("a rig").stacks[0].name, "Glass");
            // Its insert taken out: said, not lost.
            project.set(ProjectState::default());
            assert!(document.profile().is_none());
            assert!(matches!(document.edit(&rig), Err(RigError::Refused { .. })));
        });
    }
}
