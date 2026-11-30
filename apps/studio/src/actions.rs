//! Studio's Action List: everything an agent (or a script, or the command
//! line) can do in the running app, by id with JSON in and out, and the
//! doors it is served through (native builds):
//!
//! - **MCP** on `127.0.0.1` (`architect-mcp`'s Streamable HTTP), every
//!   request carrying a bearer token made fresh each launch. Where it is
//!   and the token are in `<config>/fts/studio-mcp.json` (mode `0600`),
//!   Architect's discovery file, so a client finds the running app.
//! - **The control socket** (`architect-control`), `<runtime dir>/fts/
//!   studio.sock`, this user only: the `actions` command line's door.
//! - **Luau** (`architect-scripting`): `SCRIPT_RUN` runs a script over
//!   every action as one step; a saved script is an action of its own.
//!
//! An action's handler runs wherever its caller is (an MCP thread, the
//! socket's thread, a script); the app's state is the UI thread's
//! (signals, documents). So each `STUDIO_*` action checks its arguments,
//! hands the call to [`ActionHost`] — mounted in the shell, inside the
//! router — and awaits the answer it sends back.

pub use imp::*;

#[cfg(not(feature = "native"))]
mod imp {
    use dioxus::prelude::*;

    /// Nothing to host without the native doors.
    #[component]
    pub fn ActionHost() -> Element {
        rsx! {}
    }
}

#[cfg(feature = "native")]
mod imp {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::str::FromStr as _;
    use std::sync::{Arc, Mutex, OnceLock};

    use architect::action::{ActionError, ActionFuture, ActionList, ActionMeta, Effect};
    use dioxus::prelude::*;
    use facet::Facet;
    use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use futures_channel::oneshot;
    use futures_util::StreamExt as _;
    use serde_json::{Value, json};

    use crate::Route;
    use crate::state::use_app;
    use crate::{orgs, setlist, songs};

    /// The name the app's doors go by (`studio-mcp.json`, `studio.sock`):
    /// [`crate::instance::name`], so a second instance has its own.
    fn door_name() -> &'static str {
        crate::instance::name()
    }

    /// Whether this build serves MCP. MCP is the desktop's door; on iPhone
    /// and iPad only a run that asks (`FTS_MCP=1`: the simulator's test,
    /// apps/studio/ios/sim-test.py) opens it, still on loopback with its
    /// token.
    fn mcp_here() -> bool {
        !cfg!(target_os = "ios") || std::env::var("FTS_MCP").is_ok_and(|v| v == "1")
    }

    /// One call, on its way to the UI thread.
    struct Call {
        id: &'static str,
        args: Vec<u8>,
        answer: oneshot::Sender<Result<Value, String>>,
    }

    struct Calls {
        send: UnboundedSender<Call>,
        take: Mutex<Option<UnboundedReceiver<Call>>>,
    }

    static LIST: OnceLock<ActionList> = OnceLock::new();
    static CALLS: OnceLock<Calls> = OnceLock::new();
    /// Whether [`ActionHost`] is mounted: the app is past Drive's sign-in.
    /// Until then a call for the UI is refused at once, not held.
    static HOSTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    fn calls() -> &'static Calls {
        CALLS.get_or_init(|| {
            let (send, take) = unbounded();
            Calls {
                send,
                take: Mutex::new(Some(take)),
            }
        })
    }

    // ── the actions ─────────────────────────────────────────────────────

    macro_rules! meta {
        ($name:ident, $id:literal, $display:literal, $category:literal, $desc:literal) => {
            static $name: ActionMeta = ActionMeta {
                id: $id,
                trait_name: "",
                method_name: "",
                display_name: $display,
                description: $desc,
                category: $category,
                group: "Studio",
                shortcut: "",
                toggleable: false,
                undo: false,
            };
        };
    }

    meta!(
        NAVIGATE,
        "STUDIO_NAVIGATE",
        "Go to a page",
        "Navigation",
        "Opens the page at `path` (a route of the app: `/`, `/setlists`, `/set/<id>`, `/library`, `/now/chart`, `/drive/<space>/<location>/<path…>`). Answers the page now showing."
    );
    meta!(
        ROUTE,
        "STUDIO_ROUTE",
        "The page showing",
        "Navigation",
        "The route of the page the app shows now, and the setlist file it shows (`shown`: its `name` and `songs`, once read), if any."
    );
    meta!(
        ORGS,
        "STUDIO_ORGS",
        "Orgs",
        "Orgs",
        "The org Studio is in (`here`) and every org this person is in."
    );
    meta!(
        ORG_SWITCH,
        "STUDIO_ORG_SWITCH",
        "Switch org",
        "Orgs",
        "Puts Studio in org `org` (one of STUDIO_ORGS' `orgs`): its sets, library and team. Studio goes into it just after answering (on desktop it starts again in it, as after STUDIO_SIGN_IN)."
    );
    meta!(
        ORG_CREATE,
        "STUDIO_ORG_CREATE",
        "Create an organization",
        "Orgs",
        "Creates an organization at the account server, as the account signed in here, which becomes its owner: `name`, and `slug` (its id in links and documents; from the name when left out). STUDIO_ORGS lists it, and Studio goes into it just after answering (on desktop it starts again in it, as after STUDIO_SIGN_IN). Answers its `org` (the slug), `name` and the account's `role` (owner)."
    );
    meta!(
        ACCOUNT,
        "STUDIO_ACCOUNT",
        "Account",
        "Orgs",
        "Who Studio is signed in as, asked of its Drive node (answers signed in or out): `node` (where it is), `signed_in`, `signed_out` (the node wants a sign-in), `who`, `issuer` (the account server) and the `orgs` the node lists for the account."
    );
    meta!(
        SIGN_IN,
        "STUDIO_SIGN_IN",
        "Sign in",
        "Orgs",
        "Signs in through the account server the Drive node names: opens it in the system's browser and waits (up to 5 minutes) for it to come back on a loopback port. Studio then starts again, signed in (`restarting: true`). Already signed in, answers so (`already: true`)."
    );
    meta!(
        FIRST_RUN,
        "STUDIO_FIRST_RUN",
        "First run",
        "Orgs",
        "Where this person is on the way from signing in to an open setlist, as Home shows it: `step` (`no-organization`, `no-setlist` or `ready`), the org Studio is in (`here`), and each org's setlists (`orgs: [{org, name, setlists: [{title, route}]}]`), each opened by STUDIO_NAVIGATE with its `route`."
    );
    meta!(
        ORG_MEMBERS,
        "STUDIO_ORG_MEMBERS",
        "An organization's members",
        "Orgs",
        "Who is in organization `org` (one of STUDIO_ORGS'; the one Studio is in when left out), from the account server, by account: each one's `account` (its id there), `name`, `email` and `role` (owner, admin or member). Also the asker's own `role` there and whether they `manage` it (invite and remove)."
    );
    meta!(
        ORG_INVITE,
        "STUDIO_ORG_INVITE",
        "Invite someone",
        "Orgs",
        "Invites someone into organization `org` (the one Studio is in when left out) as a member: to `email` when given, else by a link anyone who has it may follow. Answers the `link` to send them; whoever opens it accepts with any account (or pastes it into STUDIO_ORG_JOIN). Only an owner or an admin invites."
    );
    meta!(
        ORG_JOIN,
        "STUDIO_ORG_JOIN",
        "Join an organization",
        "Orgs",
        "Joins the organization an invitation `link` (from STUDIO_ORG_INVITE, or the email) invites into, as the account signed in here. STUDIO_ORGS lists it, and Studio goes into it just after answering (on desktop it starts again in it, as after STUDIO_SIGN_IN). Answers its `org` and the `role` given."
    );
    meta!(
        ORG_REMOVE,
        "STUDIO_ORG_REMOVE",
        "Remove a member",
        "Orgs",
        "Removes the member whose `account` is given (from STUDIO_ORG_MEMBERS) from organization `org` (the one Studio is in when left out): their access to it ends. Only an owner or an admin removes; the last owner stays."
    );
    meta!(
        SETLIST_FILES,
        "STUDIO_SETLIST_FILES",
        "Setlist files in Drive",
        "Setlists",
        "The `.setlist` files Drive has in the orgs this person is in, each with the `space`, `location` and `path` STUDIO_SETLIST_FILE_OPEN takes. Empty until the app reaches Drive."
    );
    meta!(
        RECORDS,
        "STUDIO_RECORDS",
        "Records",
        "Records",
        "The records (albums: setlist files with `# kind: studio`) in Studio's home and in Drive, each with its `id` (its page is `/records/<id>`), `title`, `org`, the file's `space`, `location` and `path`, and its `tracks` in album order: each one's `title` and `state` (`session`, `no-session`: `= Title`, or `missing`: its folder is not on this computer). Empty until the files are read."
    );
    meta!(
        SETLIST_FILE_OPEN,
        "STUDIO_SETLIST_FILE_OPEN",
        "Open a setlist file",
        "Setlists",
        "Opens the setlist file at `path` in `location` of `space` (from STUDIO_SETLIST_FILES) as a set page."
    );
    meta!(
        NOW_PLAYING,
        "STUDIO_NOW_PLAYING",
        "Now Playing",
        "Playback",
        "What plays: the list's titles and where it is from, the song (`i`, from 0) and whether it plays, its position and length in seconds, and the section playing."
    );
    meta!(
        PLAYBACK,
        "STUDIO_PLAYBACK",
        "Play or pause",
        "Playback",
        "Plays (`playing`: true) or pauses (false) what Now Playing holds; flips it when `playing` is left out."
    );
    meta!(
        NEXT,
        "STUDIO_NEXT",
        "Next song",
        "Playback",
        "Goes to the next song of what plays, from its start. Answers false at the end of the list."
    );
    meta!(
        PREVIOUS,
        "STUDIO_PREVIOUS",
        "Previous song",
        "Playback",
        "Goes to the song before, from its start; at the first song, back to its start."
    );
    meta!(
        SEEK,
        "STUDIO_SEEK",
        "Jump in the song",
        "Playback",
        "Moves the playing song to `seconds` from its start."
    );
    meta!(
        SETS,
        "STUDIO_SETS",
        "Sets",
        "Setlists",
        "The sets in the org's index: each one's `id`, title, kind, date, song count and first songs, and the org's recurring events (`id`, `name`, `days` it meets, 0 for Sunday, `size` in songs, room and times)."
    );
    meta!(
        SET_CREATE,
        "STUDIO_SET_CREATE",
        "New set",
        "Setlists",
        "Makes a set in the org: `title`, `date` (YYYY-MM-DD), `kind` (service, rehearsal, show, template), and optionally `starts` and `call` (times, `10:30`), `place`, `notes` and `size` (songs it wants). With a recurring event's `series` (STUDIO_SETS lists them, STUDIO_SERIES_PUT makes one) and a `date`, it is that day's meeting: its id is `<series>_<date>`, and what is not given (title, room, times, size) comes from the event. Answers its `id`; a meeting already made is answered with its id and `already: true`, unchanged."
    );
    meta!(
        SET_UPDATE,
        "STUDIO_SET_UPDATE",
        "Change a set's details",
        "Setlists",
        "Changes set `id`'s details: any of `title`, `date` (YYYY-MM-DD), `starts`, `call`, `place`, `notes` and `size` (songs it wants). What is not given stays. Answers the set's details."
    );
    meta!(
        SERIES_PUT,
        "STUDIO_SERIES_PUT",
        "Make or change a recurring event",
        "Setlists",
        "Makes recurring event `id` in the org (a weekly service, a youth night), or changes the one with that id: `name`, the `days` it meets (weekday names, `sunday`, or numbers, 0 for Sunday), and optionally `size` (songs a set), `room`, `starts` and `call` (times, `10:30`), `hue` (0 to 359) and `note` (what one of its days is called, `wednesday: Wednesday night`). Its sets are made with STUDIO_SET_CREATE's `series`."
    );
    meta!(
        LIBRARY,
        "STUDIO_LIBRARY",
        "Library",
        "Setlists",
        "The org's song library: each song's `id`, `title`, `artist`, `key` and `tempo`, those whose title or artist has `query` in it when given."
    );
    meta!(
        LIBRARY_SONG_PUT,
        "STUDIO_LIBRARY_SONG_PUT",
        "Add a song to the library",
        "Setlists",
        "Adds the song `title` to the org's library, with its `artist`, `key` and `tempo` (BPM) when given, or changes those of the song already there with that title (its id is the title's slug). Answers its `id` and whether it was `added`. STUDIO_SET_SONG_ADD then adds it to a set by its title."
    );
    meta!(
        SET_SONGS,
        "STUDIO_SET_SONGS",
        "A set's running order",
        "Setlists",
        "Set `id`'s running order: each entry's `entry` id, kind, title, artist, key (the set's over the song's) and tempo."
    );
    meta!(
        SET_SONG_ADD,
        "STUDIO_SET_SONG_ADD",
        "Add a song to a set",
        "Setlists",
        "Adds the song titled `title` to set `id` (the library's song of that title when there is one), at position `at` (from 0; the end when left out), in `key` when given. Answers its `entry` id."
    );
    meta!(
        SET_SONG_REMOVE,
        "STUDIO_SET_SONG_REMOVE",
        "Remove a song from a set",
        "Setlists",
        "Takes entry `entry` out of set `id`."
    );
    meta!(
        SET_DELETE,
        "STUDIO_SET_DELETE",
        "Delete a set",
        "Setlists",
        "Takes set `id` out of the org's list of sets. Its document is kept, and a setlist file it was written to stays on disk as a plain file (its path is given back)."
    );
    meta!(
        SET_SONG_MOVE,
        "STUDIO_SET_SONG_MOVE",
        "Move a song in a set",
        "Setlists",
        "Moves entry `entry` of set `id` by `by` places (negative: earlier)."
    );
    meta!(
        SET_SONG_KEY,
        "STUDIO_SET_SONG_KEY",
        "Set a song's key",
        "Setlists",
        "Plays entry `entry` of set `id` in `key` (`E`, `F#m`, …); an empty key goes back to the song's own."
    );
    meta!(
        SET_PLAY,
        "STUDIO_SET_PLAY",
        "Play a set",
        "Playback",
        "Plays set `id`'s songs in order from song `from` (from 0; the first when left out)."
    );

    meta!(
        ARRANGEMENT,
        "STUDIO_ARRANGEMENT",
        "Show a song's arrangement",
        "Playback",
        "Opens the arrangement page (tracks, clips and sections over time, with a playhead that follows playback) for `song`: a title (or its number, from 0) in what Now Playing holds, else in the setlist file the page shows; the song playing when left out. `play` true plays it, false pauses; left out, it plays as it did."
    );
    meta!(
        SESSION_OPEN,
        "STUDIO_SESSION_OPEN",
        "Open the session",
        "Session",
        "Opens a set as the session, the whole window: the setlist bar along the top (the set's progress, a tab per song with its own progress), the view in the middle (the arrangement first), the views and the way back to the sets at the foot; natively every song's file is loaded into the engine. `set` a setlist file's `path` (in `location`, `studio-disk` when left out, of `space`, the org Studio is in when left out), else the set already playing or the setlist file shown; `song` the one to start at (a title or a number from 0); `play` true to play; `view` overview, chart, lyrics, editor, arrangement, mixer, fx or setup."
    );
    meta!(
        SESSION_CLOSE,
        "STUDIO_SESSION_CLOSE",
        "Back to the sets",
        "Session",
        "Leaves the session for the launcher, where it was opened from. The set plays on."
    );
    meta!(
        HOME,
        "STUDIO_HOME",
        "Home",
        "Session",
        "Back to Studio's home, the launcher (⌘⇧H): the session's Lighting and Chart windows close, the main window shows the launcher. The engine keeps the set loaded, so going back in is instant."
    );
    meta!(
        LAUNCHER_WINDOW,
        "STUDIO_LAUNCHER_WINDOW",
        "The launcher's window",
        "Session",
        "Opens the launcher in a window of its own, titled \"Launcher\" (⌘⇧L), beside the session that plays on."
    );
    meta!(
        RIG_WINDOW,
        "STUDIO_RIG_WINDOW",
        "The rig's window",
        "Session",
        "Opens Signal's rig in a window beside the session, titled \"Rig\": `rig` guitar (the default), bass (the guitar rig on the bass) or keys, laid out as the iPad's screen (status, setlist, macros, the grid with its FX row, Edit and the browser, the switches and tuner; or the keys' browser, rack, keyboard and switches). With `audio` (true unless said), the rig's audio opens: the interface's input reaches the outputs at the rig's last patch. Showing the other rig replaces it. STUDIO_RIG_* drive what it shows."
    );
    meta!(
        UI_MODE,
        "SESSION_MODE",
        "Mode",
        "View",
        "Put this Studio's windows in a mode: Organize, Write, Produce, Record, Edit, Mix, Master, Live, Video or Scoring. The mode is the client's, not the engine's: it decides what the views draw (Edit shows every cut and the hit markers on a folder's row; Live and Mix a folder's row whole) and which keys do what. Another client on the same engine keeps its own."
    );
    meta!(
        SCREENSET,
        "SESSION_SCREENSET",
        "Screenset",
        "View",
        "Recall a screenset of this Studio's window by its number or name: 1 Performance (the lighting), 2 Overview, 3 Session (the arrangement and mixer), 4 Mix, 5 Edit (the editor), 6 Charts (the chart, filling the main window), 7 Signal (FX)."
    );
    meta!(
        SESSION_VIEW,
        "STUDIO_SESSION_VIEW",
        "Show a session view",
        "Session",
        "Shows `view` of the session: overview, chart, lyrics, editor, arrangement, mixer, fx or setup."
    );
    meta!(
        ENGINE,
        "STUDIO_ENGINE",
        "The engine",
        "Playback",
        "Studio's engine (`studio engine`, which plays natively): its status (off, linking, opening, ready with its pid, failed with why) and whether its transport drives Now Playing (else a timer does)."
    );

    #[derive(Facet)]
    struct SessionArgs {
        #[facet(default)]
        set: Option<String>,
        #[facet(default)]
        space: Option<String>,
        #[facet(default)]
        location: Option<String>,
        #[facet(default)]
        song: Option<String>,
        #[facet(default)]
        play: Option<bool>,
        #[facet(default)]
        view: Option<String>,
    }
    #[derive(Facet)]
    struct RigWindowArgs {
        rig: Option<String>,
        audio: Option<bool>,
    }
    #[derive(Facet)]
    struct ViewArgs {
        view: String,
    }

    #[derive(Facet)]
    struct ScreensetArgs {
        screenset: String,
    }

    #[derive(Facet)]
    struct ModeArgs {
        mode: String,
    }

    #[derive(Facet)]
    struct ArrangementArgs {
        #[facet(default)]
        song: Option<String>,
        #[facet(default)]
        play: Option<bool>,
    }

    #[derive(Facet)]
    struct NavigateArgs {
        path: String,
    }
    #[derive(Facet)]
    struct OrgArgs {
        org: String,
    }
    #[derive(Facet)]
    struct OrgCreateArgs {
        name: String,
        #[facet(default)]
        slug: Option<String>,
    }
    #[derive(Facet)]
    struct OrgOfArgs {
        #[facet(default)]
        org: Option<String>,
    }
    #[derive(Facet)]
    struct OrgInviteArgs {
        #[facet(default)]
        org: Option<String>,
        #[facet(default)]
        email: Option<String>,
    }
    #[derive(Facet)]
    struct OrgJoinArgs {
        link: String,
    }
    #[derive(Facet)]
    struct OrgRemoveArgs {
        #[facet(default)]
        org: Option<String>,
        account: String,
    }
    #[derive(Facet)]
    struct FileArgs {
        space: String,
        location: String,
        path: String,
    }
    #[derive(Facet)]
    struct PlaybackArgs {
        #[facet(default)]
        playing: Option<bool>,
    }
    #[derive(Facet)]
    struct SeekArgs {
        seconds: f64,
    }
    #[derive(Facet)]
    struct CreateArgs {
        #[facet(default)]
        title: Option<String>,
        #[facet(default)]
        date: Option<String>,
        #[facet(default)]
        kind: Option<String>,
        #[facet(default)]
        series: Option<String>,
        #[facet(default)]
        starts: Option<String>,
        #[facet(default)]
        call: Option<String>,
        #[facet(default)]
        place: Option<String>,
        #[facet(default)]
        notes: Option<String>,
        #[facet(default)]
        size: Option<usize>,
    }
    #[derive(Facet)]
    struct UpdateArgs {
        id: String,
        #[facet(default)]
        title: Option<String>,
        #[facet(default)]
        date: Option<String>,
        #[facet(default)]
        starts: Option<String>,
        #[facet(default)]
        call: Option<String>,
        #[facet(default)]
        place: Option<String>,
        #[facet(default)]
        notes: Option<String>,
        #[facet(default)]
        size: Option<usize>,
    }
    #[derive(Facet)]
    struct SeriesArgs {
        id: String,
        name: String,
        days: Vec<String>,
        #[facet(default)]
        size: Option<usize>,
        #[facet(default)]
        room: Option<String>,
        #[facet(default)]
        starts: Option<String>,
        #[facet(default)]
        call: Option<String>,
        #[facet(default)]
        hue: Option<u32>,
        #[facet(default)]
        note: Option<String>,
    }
    #[derive(Facet)]
    struct LibraryArgs {
        #[facet(default)]
        query: Option<String>,
    }
    #[derive(Facet)]
    struct SongPutArgs {
        title: String,
        #[facet(default)]
        artist: Option<String>,
        #[facet(default)]
        key: Option<String>,
        #[facet(default)]
        tempo: Option<u32>,
    }
    #[derive(Facet)]
    struct SetArgs {
        id: String,
    }
    #[derive(Facet)]
    struct AddArgs {
        id: String,
        title: String,
        #[facet(default)]
        at: Option<usize>,
        #[facet(default)]
        key: Option<String>,
    }
    #[derive(Facet)]
    struct EntryArgs {
        id: String,
        entry: String,
    }
    #[derive(Facet)]
    struct MoveArgs {
        id: String,
        entry: String,
        by: i32,
    }
    #[derive(Facet)]
    struct KeyArgs {
        id: String,
        entry: String,
        key: String,
    }
    #[derive(Facet)]
    struct PlaySetArgs {
        id: String,
        #[facet(default)]
        from: Option<usize>,
    }

    /// Put an action on the list whose work is the UI thread's: its
    /// arguments checked against `A` here, the call answered there.
    fn forward<A: Facet<'static>>(
        list: &ActionList,
        meta: &'static ActionMeta,
        effect: Effect,
        takes: bool,
    ) {
        let id = meta.id;
        let handler = Arc::new(move |args: &[u8]| -> Result<ActionFuture, ActionError> {
            let args = if args.is_empty() {
                b"{}".as_slice()
            } else {
                args
            };
            if takes {
                facet_json::from_slice::<A>(args).map_err(|e| ActionError::BadArgs {
                    id: id.to_owned(),
                    message: e.to_string(),
                    expected: None,
                })?;
            }
            if !HOSTED.load(std::sync::atomic::Ordering::Acquire) {
                return Err(failed(
                    id,
                    "Studio is not past signing in yet: STUDIO_ACCOUNT says why, STUDIO_SIGN_IN signs in",
                ));
            }
            let (answer, answered) = oneshot::channel();
            calls()
                .send
                .unbounded_send(Call {
                    id,
                    args: args.to_vec(),
                    answer,
                })
                .map_err(|_| failed(id, "the app's window is gone"))?;
            Ok(Box::pin(async move {
                match answered.await {
                    Ok(Ok(v)) => serde_json::to_vec(&v).map_err(|e| failed(id, &e.to_string())),
                    Ok(Err(e)) => Err(failed(id, &e)),
                    Err(_) => Err(failed(id, "the app's window did not answer")),
                }
            }) as ActionFuture)
        });
        let params = takes.then_some(A::SHAPE);
        if let Err(e) = list.register_dynamic_async(meta, effect, params, None, handler) {
            tracing::warn!(action.id = id, error = %e, "an action could not be registered");
        }
    }

    /// Put an action on the list that needs no UI (it asks Drive's node
    /// itself): answered even while Drive's sign-in screen shows.
    fn direct<F, Fut>(list: &ActionList, meta: &'static ActionMeta, effect: Effect, run: F)
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<Value, String>> + Send + 'static,
    {
        let id = meta.id;
        let handler = Arc::new(move |_: &[u8]| -> Result<ActionFuture, ActionError> {
            let fut = run();
            Ok(Box::pin(async move {
                match fut.await {
                    Ok(v) => serde_json::to_vec(&v).map_err(|e| failed(id, &e.to_string())),
                    Err(e) => Err(failed(id, &e)),
                }
            }) as ActionFuture)
        });
        if let Err(e) = list.register_dynamic_async(meta, effect, None, None, handler) {
            tracing::warn!(action.id = id, error = %e, "an action could not be registered");
        }
    }

    /// The node's `/orgs`, asked with this app's sign-in when it has one.
    /// The token refreshed first when it runs out within a minute, as
    /// Drive's boot does, so this says what the app's pages see.
    async fn node_orgs() -> Result<Value, String> {
        let token = drive_dioxus::auth::fresh_token(60_000.0).await;
        let bearer = token.map(|t| format!("Bearer {t}"));
        let headers: Vec<(&str, &str)> = bearer
            .iter()
            .map(|b| ("authorization", b.as_str()))
            .collect();
        let at = drive_dioxus::env::origin();
        match drive_dioxus::auth::fetch("GET", "/orgs", &headers, None).await {
            Some((200, v)) => Ok(v),
            Some((status, _)) => Err(format!("the Drive node at {at} answered {status}")),
            None => Err(format!("the Drive node at {at} did not answer")),
        }
    }

    /// STUDIO_ACCOUNT: who the node says this is.
    async fn account() -> Result<Value, String> {
        let v = node_orgs().await?;
        let a = crate::first_run::Account::read(&v);
        Ok(json!({
            "node": drive_dioxus::env::origin(),
            "signed_in": a.signed_in(),
            "signed_out": a.signed_out,
            "who": a.who,
            "issuer": a.issuer,
            "orgs": a.orgs,
        }))
    }

    /// STUDIO_SIGN_IN: Drive's native sign-in (the issuer in the system's
    /// browser, back on a loopback port), then Studio again, signed in, as
    /// Drive starts an app again when it signs out.
    async fn sign_in() -> Result<Value, String> {
        let v = node_orgs().await?;
        let a = crate::first_run::Account::read(&v);
        if !a.signed_out {
            return Ok(json!({ "signed_in": a.signed_in(), "who": a.who, "already": true }));
        }
        let issuer: drive_dioxus::auth::Issuer = serde_json::from_value(v["auth"].clone())
            .map_err(|_| {
                "the Drive node wants a sign-in but names no account server".to_string()
            })?;
        drive_dioxus::auth::sign_in(&issuer).await?;
        // Once this answer is on its way (it is sent when this returns).
        architect::platform::spawn(async {
            architect::platform::sleep(std::time::Duration::from_millis(750)).await;
            drive_dioxus::env::reload();
        });
        Ok(json!({ "signed_in": true, "restarting": true }))
    }

    fn failed(id: &str, message: &str) -> ActionError {
        ActionError::Failed {
            id: id.to_owned(),
            message: message.to_owned(),
        }
    }

    /// The app's Action List: Studio's actions and the scripts' (made once).
    pub fn list() -> ActionList {
        LIST.get_or_init(|| {
            let list = ActionList::new();
            use Effect::{Mutating as M, ReadOnly as R};
            forward::<NavigateArgs>(&list, &NAVIGATE, M, true);
            forward::<()>(&list, &ROUTE, R, false);
            forward::<()>(&list, &ORGS, R, false);
            forward::<OrgArgs>(&list, &ORG_SWITCH, M, true);
            forward::<OrgCreateArgs>(&list, &ORG_CREATE, M, true);
            direct(&list, &ACCOUNT, R, account);
            direct(&list, &SIGN_IN, M, sign_in);
            forward::<()>(&list, &FIRST_RUN, R, false);
            forward::<OrgOfArgs>(&list, &ORG_MEMBERS, R, true);
            forward::<OrgInviteArgs>(&list, &ORG_INVITE, M, true);
            forward::<OrgJoinArgs>(&list, &ORG_JOIN, M, true);
            forward::<OrgRemoveArgs>(&list, &ORG_REMOVE, Effect::Destructive, true);
            forward::<()>(&list, &SETLIST_FILES, R, false);
            forward::<()>(&list, &RECORDS, R, false);
            forward::<FileArgs>(&list, &SETLIST_FILE_OPEN, M, true);
            forward::<()>(&list, &NOW_PLAYING, R, false);
            forward::<PlaybackArgs>(&list, &PLAYBACK, M, true);
            forward::<()>(&list, &NEXT, M, false);
            forward::<()>(&list, &PREVIOUS, M, false);
            forward::<SeekArgs>(&list, &SEEK, M, true);
            forward::<()>(&list, &SETS, R, false);
            forward::<CreateArgs>(&list, &SET_CREATE, M, true);
            forward::<UpdateArgs>(&list, &SET_UPDATE, M, true);
            forward::<SeriesArgs>(&list, &SERIES_PUT, M, true);
            forward::<LibraryArgs>(&list, &LIBRARY, R, true);
            forward::<SongPutArgs>(&list, &LIBRARY_SONG_PUT, M, true);
            forward::<SetArgs>(&list, &SET_SONGS, R, true);
            forward::<AddArgs>(&list, &SET_SONG_ADD, M, true);
            forward::<EntryArgs>(&list, &SET_SONG_REMOVE, Effect::Destructive, true);
            forward::<SetArgs>(&list, &SET_DELETE, Effect::Destructive, true);
            forward::<MoveArgs>(&list, &SET_SONG_MOVE, M, true);
            forward::<KeyArgs>(&list, &SET_SONG_KEY, M, true);
            forward::<PlaySetArgs>(&list, &SET_PLAY, M, true);
            forward::<ArrangementArgs>(&list, &ARRANGEMENT, M, true);
            forward::<()>(&list, &ENGINE, R, false);
            forward::<SessionArgs>(&list, &SESSION_OPEN, M, true);
            forward::<()>(&list, &SESSION_CLOSE, M, false);
            forward::<()>(&list, &HOME, M, false);
            forward::<()>(&list, &LAUNCHER_WINDOW, M, false);
            forward::<RigWindowArgs>(&list, &RIG_WINDOW, M, true);
            forward::<ViewArgs>(&list, &SESSION_VIEW, M, true);
            forward::<ScreensetArgs>(&list, &SCREENSET, M, true);
            forward::<ModeArgs>(&list, &UI_MODE, M, true);
            // The views' theme packs, and the one chosen last shown again.
            crate::themes::install_actions(&list);
            crate::themes::restore();
            // Desktop Studio's update: check, or install now.
            #[cfg(not(target_os = "ios"))]
            crate::self_update::install_actions(&list);
            let scripting = architect_scripting::actions::Scripting::new(
                list.clone(),
                architect_scripting::Library::new(architect_scripting::MemoryStore::default()),
            );
            if let Err(e) = scripting.install() {
                tracing::warn!(error = %e, "scripts could not be put on the list");
            }
            // How process extensions' views keep up: their frames' times.
            if let Err(e) = app_shell_extensions::install_view_actions(&list) {
                tracing::warn!(error = %e, "no EXT_VIEWS");
            }
            list
        })
        .clone()
    }

    // ── the doors ───────────────────────────────────────────────────────

    /// What keeps the doors open for the app's life.
    struct Doors {
        _control: Option<architect_control::server::Serving>,
    }

    static DOORS: Mutex<Option<Doors>> = Mutex::new(None);

    /// A fresh token: 32 random bytes, hex.
    fn token() -> std::io::Result<String> {
        use std::io::Read as _;
        let mut bytes = [0u8; 32];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// Open the doors once a run, from wherever is first: the app's root
    /// (so an agent reaches a Studio still at Drive's sign-in) or the
    /// shell.
    pub fn open_doors_once() {
        static OPENED: std::sync::Once = std::sync::Once::new();
        OPENED.call_once(|| open_doors(list()));
    }

    /// Open MCP (loopback, a token, published) and the control socket.
    /// On the app's Tokio runtime (app-shell-native enters one).
    fn open_doors(list: ActionList) {
        let version = env!("CARGO_PKG_VERSION");
        let control = architect_control::server::Control::new(
            door_name(),
            architect_control::Surface::new(door_name(), version, list.clone()),
        )
        // Whatever reaches the socket is a model, the CLI or a script: never
        // the app's own UI. Said on each call, so the engine renders such a
        // call's audio in its render worker, apart from the person's song
        // (`studio_engine::render_worker`).
        .map(|c| {
            c.with_caller(|_| {
                architect::action::ActionCaller::app().with_invocation(
                    architect::action::Invocation::new(architect::action::InvocationSource::Agent),
                )
            })
        })
        .and_then(architect_control::server::Control::serve);
        let control = match control {
            Ok(s) => Some(s),
            Err(e) => {
                tracing::warn!(error = %e, "no control socket");
                None
            }
        };
        if let Ok(mut d) = DOORS.lock() {
            *d = Some(Doors { _control: control });
        }
        if architect_mcp::discovery::disabled() || !mcp_here() {
            return;
        }
        let token = match token() {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(error = %e, "no token, so no MCP server");
                return;
            }
        };
        let server = architect_mcp::Server::new(door_name(), version, list).with_instructions(
            "This is Studio, the app the person has open: their orgs, setlists, the songs of \
             each set, and what plays. Every STUDIO_* action is what the app's own pages do. \
             `actions` lists them, `describe` says what one takes; SCRIPT_RUN runs a Luau \
             script over every action as one step (SCRIPT_DESCRIBE has its API).",
        );
        tokio::spawn(async move {
            let listener =
                match tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await {
                    Ok(l) => l,
                    Err(e) => {
                        tracing::warn!(error = %e, "MCP could not bind");
                        return;
                    }
                };
            let url = match listener.local_addr() {
                Ok(a) => format!("http://{a}/mcp"),
                Err(_) => return,
            };
            match architect_mcp::publish(door_name(), &url, Some(&token)) {
                Ok(path) => tracing::info!(mcp.url = %url, mcp.discovery = %path.display(), "MCP"),
                Err(e) => tracing::warn!(error = %e, "MCP's discovery file could not be written"),
            }
            if let Err(e) = architect_mcp::http::serve(listener, server, Some(token)).await {
                tracing::warn!(error = %e, "MCP stopped");
            }
        });
    }

    // ── the UI side ─────────────────────────────────────────────────────

    /// Answers the actions' calls with the app's state; opens the doors.
    /// Mounted once, in the shell (inside the router: it navigates).
    #[component]
    pub fn ActionHost() -> Element {
        let app = use_app();
        let route = use_route::<Route>();
        let index = crate::sets::use_index();
        let library = crate::songs::use_library();
        // What the calls read: the latest of each, kept past this render.
        let now = use_hook(|| {
            Rc::new(RefCell::new(
                None::<(String, crate::sets::Index, crate::songs::Library)>,
            ))
        });
        *now.borrow_mut() = Some((route.to_string(), index, library));
        use_hook(|| {
            open_doors_once();
            HOSTED.store(true, std::sync::atomic::Ordering::Release);
        });
        let held = now.clone();
        use_future(move || {
            let held = held.clone();
            async move {
                let Some(mut calls) = calls().take.lock().ok().and_then(|mut t| t.take()) else {
                    return;
                };
                while let Some(call) = calls.next().await {
                    // Asks the account server: answered when it has.
                    if call.id == ORG_CREATE.id {
                        spawn(async move {
                            let _ = call.answer.send(create_org(app, &call.args).await);
                        });
                        continue;
                    }
                    if [ORG_MEMBERS.id, ORG_INVITE.id, ORG_JOIN.id, ORG_REMOVE.id]
                        .contains(&call.id)
                    {
                        spawn(async move {
                            let _ = call.answer.send(org_people(app, call.id, &call.args).await);
                        });
                        continue;
                    }
                    let Some((route, index, library)) = held.borrow().clone() else {
                        let _ = call.answer.send(Err("the app is starting".into()));
                        continue;
                    };
                    let answer = answer(app, &route, &index, &library, call.id, &call.args);
                    let _ = call.answer.send(answer);
                }
            }
        });
        rsx! {}
    }

    /// STUDIO_ORG_CREATE: the org made at the issuer, then Studio in it.
    async fn create_org(app: crate::state::AppState, raw: &[u8]) -> Result<Value, String> {
        let a: OrgCreateArgs = args(raw)?;
        let made = crate::org_create::create_here(&a.name, a.slug.as_deref())
            .await
            .map_err(|e| e.to_string())?;
        crate::org_create::joined(app, &made);
        switch_after_answer(app, made.org.clone());
        Ok(json!({ "org": made.org, "name": made.name, "role": made.role }))
    }

    /// Studio into `org` once the answer that says so is on its way:
    /// going into another org starts a desktop Studio again (Drive's
    /// reload), and an answer sent after that never arrives.
    fn switch_after_answer(app: crate::state::AppState, org: String) {
        spawn(async move {
            architect::platform::sleep(std::time::Duration::from_millis(750)).await;
            app.switch_org(&org);
        });
    }

    /// STUDIO_ORG_MEMBERS, _INVITE, _JOIN and _REMOVE: an org's people,
    /// at the issuer, as the account signed in here.
    async fn org_people(
        app: crate::state::AppState,
        id: &str,
        raw: &[u8],
    ) -> Result<Value, String> {
        use crate::org_members as m;
        let here = |org: Option<String>| {
            org.filter(|o| !o.trim().is_empty())
                .unwrap_or_else(|| app.here.peek().clone())
        };
        let refused = |e: m::Refused| e.to_string();
        match id {
            "STUDIO_ORG_MEMBERS" => {
                let a: OrgOfArgs = args(raw)?;
                let slug = here(a.org);
                let (org, people) = m::members_here(&slug).await.map_err(refused)?;
                Ok(json!({
                    "org": slug,
                    "role": org.role,
                    "manage": org.manages(),
                    "members": people.iter().map(|p| json!({
                        "account": p.account, "name": p.name, "email": p.email, "role": p.role,
                    })).collect::<Vec<_>>(),
                }))
            }
            "STUDIO_ORG_INVITE" => {
                let a: OrgInviteArgs = args(raw)?;
                let slug = here(a.org);
                let made = m::invite_here(&slug, a.email.as_deref())
                    .await
                    .map_err(refused)?;
                Ok(json!({ "org": slug, "link": made.link, "email": made.email }))
            }
            "STUDIO_ORG_JOIN" => {
                let a: OrgJoinArgs = args(raw)?;
                let joined = m::join_here(&a.link).await.map_err(refused)?;
                m::joined(app, &joined);
                switch_after_answer(app, joined.slug.clone());
                Ok(json!({ "org": joined.slug, "role": joined.role }))
            }
            "STUDIO_ORG_REMOVE" => {
                let a: OrgRemoveArgs = args(raw)?;
                let slug = here(a.org);
                m::remove_here(&slug, &a.account).await.map_err(refused)?;
                Ok(json!({ "org": slug, "removed": a.account }))
            }
            _ => Err(format!("{id} is not an org's people action")),
        }
    }

    fn args<T: Facet<'static>>(bytes: &[u8]) -> Result<T, String> {
        facet_json::from_slice::<T>(bytes).map_err(|e| e.to_string())
    }

    /// A set's document in the org, brought to its version (as a set's
    /// page does when it opens it).
    fn set_doc(org: &str, id: &str) -> loro::LoroDoc {
        songs::backing::create(&orgs::qualified(org, &setlist::setlist_doc(id)), |d| {
            if drive_spine::schema::version(d) < setlist::SETLIST_STEPS.len() as i64 {
                setlist::stamp_set(d, org, id);
                drive_spine::schema::upgrade(d, setlist::SETLIST_STEPS);
            }
        })
    }

    /// After an edit: its face in the index, so the pages list it so.
    fn edited(doc: &loro::LoroDoc, index: &crate::sets::Index) {
        doc.commit();
        index.put_face(&setlist::face_of(doc));
    }

    fn entry_json(e: &setlist::Entry) -> Value {
        json!({
            "entry": e.id,
            "kind": format!("{:?}", e.kind).to_lowercase(),
            "title": e.title,
            "artist": e.artist,
            "key": e.over.key.clone().or_else(|| e.key.clone()),
            "tempo": e.over.tempo.or(e.tempo),
        })
    }

    fn answer(
        app: crate::state::AppState,
        route: &str,
        index: &crate::sets::Index,
        library: &crate::songs::Library,
        id: &str,
        raw: &[u8],
    ) -> Result<Value, String> {
        let here = (app.here)();
        let mut np = app.np;
        match id {
            "STUDIO_NAVIGATE" => {
                let a: NavigateArgs = args(raw)?;
                let to =
                    Route::from_str(&a.path).map_err(|e| format!("no page at {}: {e}", a.path))?;
                navigator().push(to.clone());
                Ok(json!({ "route": to.to_string() }))
            }
            "STUDIO_ROUTE" => Ok(json!({
                "route": route,
                "shown": app.shown_set.peek().as_ref().map(|(name, list)| json!({
                    "name": name,
                    "songs": list.iter().map(|(s, _)| s.title).collect::<Vec<_>>(),
                })),
            })),
            "STUDIO_FIRST_RUN" => {
                // The UI is up: Drive let this app in, so it is past signing in.
                let files = (app.drive_sets)().unwrap_or_default();
                let (step, listed) =
                    crate::first_run::on_home(&(app.orgs)(), &here, &index.faces(), &files);
                Ok(crate::first_run::answer(step, &here, &listed))
            }
            "STUDIO_ORGS" => Ok(json!({ "here": here, "orgs": (app.orgs)() })),
            "STUDIO_ORG_SWITCH" => {
                let a: OrgArgs = args(raw)?;
                if !(app.orgs)().contains(&a.org) {
                    return Err(format!("not in org {} (STUDIO_ORGS lists them)", a.org));
                }
                switch_after_answer(app, a.org.clone());
                Ok(json!({ "here": a.org }))
            }
            "STUDIO_SETLIST_FILES" => Ok(Value::Array(
                (app.drive_sets)()
                    .unwrap_or_default()
                    .iter()
                    .map(|h| {
                        json!({
                            "name": crate::setfile::name_of(&h.name),
                            "space": h.space, "location": h.location, "path": h.path,
                            "location_name": h.location_name, "device_name": h.device_name,
                        })
                    })
                    .collect(),
            )),
            "STUDIO_RECORDS" => Ok(Value::Array(
                (app.records)()
                    .unwrap_or_default()
                    .iter()
                    .map(|r| {
                        json!({
                            "id": r.id, "title": r.title, "org": r.org,
                            "space": r.file.space, "location": r.file.location, "path": r.file.path,
                            "tracks": r.tracks.iter().map(|t| json!({
                                "title": t.title, "state": t.state.slug(),
                            })).collect::<Vec<_>>(),
                        })
                    })
                    .collect(),
            )),
            "STUDIO_SETLIST_FILE_OPEN" => {
                let a: FileArgs = args(raw)?;
                let to = Route::DriveSet {
                    space: a.space,
                    location: a.location,
                    path: a.path.split('/').map(str::to_string).collect(),
                };
                navigator().push(to.clone());
                Ok(json!({ "route": to.to_string() }))
            }
            "STUDIO_NOW_PLAYING" => Ok(match np() {
                Some(n) => {
                    let (at, len) = n.secs();
                    json!({
                        "from": n.from,
                        "list": n.list.iter().map(|s| s.title).collect::<Vec<_>>(),
                        "i": n.i,
                        "title": n.song().map(|s| s.title),
                        "playing": n.playing,
                        "seconds": at,
                        "length": len,
                        "section": n.timeline.at(at).map(|s| s.name.clone()),
                    })
                }
                None => Value::Null,
            }),
            "STUDIO_PLAYBACK" => {
                let a: PlaybackArgs = args(raw)?;
                let mut now = false;
                np.with_mut(|n| {
                    if let Some(n) = n {
                        n.playing = a.playing.unwrap_or(!n.playing);
                        now = n.playing;
                    }
                });
                Ok(json!({ "playing": now }))
            }
            "STUDIO_NEXT" => {
                let mut moved = false;
                np.with_mut(|n| {
                    if let Some(n) = n {
                        moved = n.next();
                    }
                });
                Ok(json!(moved))
            }
            "STUDIO_PREVIOUS" => {
                np.with_mut(|n| {
                    if let Some(n) = n {
                        n.i = n.i.saturating_sub(1);
                        n.pos = 0.0;
                        n.dur = 0.0;
                        n.timeline = Default::default();
                    }
                });
                Ok(json!(true))
            }
            "STUDIO_SEEK" => {
                let a: SeekArgs = args(raw)?;
                let mut seek = app.seek;
                seek.set(Some(a.seconds.max(0.0)));
                np.with_mut(|n| {
                    if let Some(n) = n {
                        let (_, len) = n.secs();
                        if len > 0.0 {
                            n.pos = (a.seconds / len).clamp(0.0, 1.0);
                        }
                    }
                });
                Ok(json!({ "seconds": a.seconds }))
            }
            "STUDIO_SETS" => Ok(json!({
                "org": index.org,
                "sets": index.faces().iter().map(|f| json!({
                    "id": f.id, "title": f.title,
                    "kind": format!("{:?}", f.kind).to_lowercase(),
                    "date": f.date, "series": f.series, "songs": f.songs, "first": f.first,
                })).collect::<Vec<_>>(),
                "recurring": index.series().iter().map(|s| json!({
                    "id": s.id, "name": s.name, "every": s.every(), "room": s.room,
                    "starts": s.starts, "call": s.call,
                })).collect::<Vec<_>>(),
            })),
            "STUDIO_SET_CREATE" => {
                let a: CreateArgs = args(raw)?;
                let kind = match a.kind.as_deref().map(str::to_lowercase).as_deref() {
                    None | Some("service") => setlist::Kind::Service,
                    Some("rehearsal") => setlist::Kind::Rehearsal,
                    Some("show") => setlist::Kind::Show,
                    Some("template") => setlist::Kind::Template,
                    Some(k) => {
                        return Err(format!("no kind {k} (service, rehearsal, show, template)"));
                    }
                };
                let given = setlist::Given {
                    title: a.title,
                    starts: a.starts,
                    call: a.call,
                    place: a.place,
                    notes: a.notes,
                    size: a.size,
                };
                let series = a.series.filter(|s| !s.trim().is_empty());
                let info = match series {
                    // A recurring event's meeting: one set a day, whoever makes it.
                    Some(series) => {
                        if !index.ready() {
                            return Err(format!(
                                "{}'s sets are still loading: ask again in a moment",
                                index.org
                            ));
                        }
                        let event = index.series_of(&series).ok_or_else(|| {
                            format!(
                                "no recurring event {series} in {} (STUDIO_SERIES_PUT makes one)",
                                index.org
                            )
                        })?;
                        let day = a
                            .date
                            .as_deref()
                            .and_then(setlist::parse_day)
                            .ok_or("a meeting needs its `date` (YYYY-MM-DD)")?;
                        let id = setlist::meeting_id(&series, day);
                        if index.face(&id).is_some() {
                            return Ok(json!({ "id": id, "already": true }));
                        }
                        setlist::Info {
                            kind,
                            ..given.over(event.meeting(day))
                        }
                    }
                    None => {
                        let mut info = given.over(setlist::Info {
                            id: crate::sets::new_id(),
                            kind,
                            date: a.date.unwrap_or_default(),
                            ..Default::default()
                        });
                        if info.title.trim().is_empty() {
                            return Err(
                                "a set needs its `title` (or a recurring event's `series`)".into(),
                            );
                        }
                        info.title = info.title.trim().to_string();
                        info
                    }
                };
                let id = crate::sets::create(&index.org, &info, None, index);
                Ok(json!({ "id": id }))
            }
            "STUDIO_SET_UPDATE" => {
                let a: UpdateArgs = args(raw)?;
                if index.face(&a.id).is_none() {
                    return Err(format!(
                        "no set {} in {} (STUDIO_SETS lists them)",
                        a.id, index.org
                    ));
                }
                let doc = set_doc(&index.org, &a.id);
                let mut info = setlist::Given {
                    title: a.title,
                    starts: a.starts,
                    call: a.call,
                    place: a.place,
                    notes: a.notes,
                    size: a.size,
                }
                .over(setlist::info(&doc));
                if let Some(d) = a.date.filter(|d| !d.trim().is_empty()) {
                    let day = setlist::parse_day(&d)
                        .ok_or_else(|| format!("{d} is not a date (YYYY-MM-DD)"))?;
                    info.date = day.iso();
                }
                setlist::put_info(&doc, &info).map_err(|e| e.to_string())?;
                edited(&doc, index);
                Ok(json!({
                    "id": info.id, "title": info.title, "date": info.date, "starts": info.starts,
                    "call": info.call, "place": info.place, "notes": info.notes,
                    "size": info.size, "series": info.series,
                }))
            }
            "STUDIO_SERIES_PUT" => {
                let a: SeriesArgs = args(raw)?;
                let id = a.id.trim().to_string();
                if id.is_empty() || id.contains(['/', '_']) {
                    return Err(format!(
                        "{:?} is not a recurring event's id (no `/` or `_`: a meeting's id is `<id>_<date>`)",
                        a.id
                    ));
                }
                let mut days = Vec::new();
                for d in &a.days {
                    let n = setlist::weekday(d).ok_or_else(|| format!("{d} is not a weekday"))?;
                    if !days.contains(&n) {
                        days.push(n);
                    }
                }
                if days.is_empty() {
                    return Err("a recurring event meets on at least one of `days`".into());
                }
                let note = match a.note.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                    None => None,
                    Some(n) => {
                        let (d, name) = n
                            .split_once(':')
                            .ok_or_else(|| format!("{n}: a note is `<weekday>: <name>`"))?;
                        let d =
                            setlist::weekday(d).ok_or_else(|| format!("{d} is not a weekday"))?;
                        Some((d, name.trim().to_string()))
                    }
                };
                let had = index.series_of(&id).unwrap_or_default();
                let x = setlist::Series {
                    id: id.clone(),
                    name: a.name.trim().to_string(),
                    days,
                    hue: a.hue.map_or(had.hue, |h| h % 360),
                    size: a.size.unwrap_or(if had.size > 0 { had.size } else { 4 }),
                    room: a.room.unwrap_or(had.room),
                    starts: a.starts.unwrap_or(had.starts),
                    call: a.call.unwrap_or(had.call),
                    note: note.or(had.note),
                    group: had.group,
                };
                index.put_series(&x)?;
                Ok(json!({ "id": x.id, "name": x.name, "every": x.every(), "size": x.size }))
            }
            "STUDIO_LIBRARY" => {
                let a: LibraryArgs = args(raw)?;
                let q = a.query.unwrap_or_default().to_lowercase();
                Ok(Value::Array(
                    library
                        .entries()
                        .iter()
                        .filter(|s| {
                            q.is_empty()
                                || s.title.to_lowercase().contains(&q)
                                || s.artist.as_deref().is_some_and(|x| x.to_lowercase().contains(&q))
                        })
                        .map(|s| json!({
                            "id": s.id, "title": s.title, "artist": s.artist, "key": s.key, "tempo": s.tempo,
                        }))
                        .collect(),
                ))
            }
            "STUDIO_LIBRARY_SONG_PUT" => {
                let a: SongPutArgs = args(raw)?;
                let title = a.title.trim().to_string();
                let id = session_sync::slug::slugify(&title);
                if id.is_empty() {
                    return Err(format!("{:?} is not a song's title", a.title));
                }
                let had = library.get(&id);
                let added = had.is_none();
                let given =
                    |v: Option<String>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
                let mut e = had.unwrap_or_else(|| crate::songs::Entry {
                    id: id.clone(),
                    title: title.clone(),
                    ..Default::default()
                });
                e.title = title;
                if let Some(v) = given(a.artist) {
                    e.artist = Some(v);
                }
                if let Some(v) = given(a.key) {
                    e.key = Some(v);
                }
                if let Some(t) = a.tempo.filter(|t| *t > 0) {
                    e.tempo = Some(t);
                }
                library.put(&e);
                Ok(json!({ "id": e.id, "added": added }))
            }
            "STUDIO_SET_SONGS" => {
                let a: SetArgs = args(raw)?;
                let doc = set_doc(&index.org, &a.id);
                let info = setlist::info(&doc);
                Ok(json!({
                    "id": a.id, "title": info.title,
                    "songs": setlist::entries(&doc).iter().map(entry_json).collect::<Vec<_>>(),
                }))
            }
            "STUDIO_SET_SONG_ADD" => {
                let a: AddArgs = args(raw)?;
                let doc = set_doc(&index.org, &a.id);
                let mut e = library
                    .entries()
                    .into_iter()
                    .find(|s| s.title.eq_ignore_ascii_case(&a.title))
                    .map(|s| setlist::Entry::of_song(&index.org, &s))
                    .unwrap_or_else(|| setlist::Entry {
                        kind: setlist::ItemKind::Song,
                        title: a.title.clone(),
                        ..Default::default()
                    });
                if let Some(k) = a.key.filter(|k| !k.is_empty()) {
                    e.over.key = Some(k);
                }
                let entry = setlist::insert_entry(&doc, a.at, &e).map_err(|e| e.to_string())?;
                edited(&doc, index);
                Ok(json!({ "entry": entry }))
            }
            "STUDIO_SET_SONG_REMOVE" => {
                let a: EntryArgs = args(raw)?;
                let doc = set_doc(&index.org, &a.id);
                setlist::entry(&doc, &a.entry)
                    .ok_or_else(|| format!("no entry {} in set {}", a.entry, a.id))?;
                setlist::remove_entry(&doc, &a.entry).map_err(|e| e.to_string())?;
                edited(&doc, index);
                Ok(json!({ "removed": a.entry }))
            }
            "STUDIO_SET_DELETE" => {
                let a: SetArgs = args(raw)?;
                let face = index
                    .face(&a.id)
                    .ok_or_else(|| format!("no set {} in {}", a.id, index.org))?;
                let when = format!("{:.0}", drive_dioxus::env::now_ms());
                index.remove(&a.id, &when);
                let file = crate::storage::setlists()
                    .and_then(|dir| crate::set_files::file_of(&dir, &a.id))
                    .map(|p| p.display().to_string());
                Ok(json!({ "deleted": a.id, "title": face.title, "file": file }))
            }
            "STUDIO_SET_SONG_MOVE" => {
                let a: MoveArgs = args(raw)?;
                let doc = set_doc(&index.org, &a.id);
                setlist::entry(&doc, &a.entry)
                    .ok_or_else(|| format!("no entry {} in set {}", a.entry, a.id))?;
                setlist::move_by(&doc, &a.entry, a.by).map_err(|e| e.to_string())?;
                edited(&doc, index);
                Ok(json!({
                    "order": setlist::entries(&doc).iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
                }))
            }
            "STUDIO_SET_SONG_KEY" => {
                let a: KeyArgs = args(raw)?;
                let doc = set_doc(&index.org, &a.id);
                let mut e = setlist::entry(&doc, &a.entry)
                    .ok_or_else(|| format!("no entry {} in set {}", a.entry, a.id))?;
                e.over.key = Some(a.key.clone()).filter(|k| !k.is_empty());
                setlist::update_entry(&doc, &e).map_err(|e| e.to_string())?;
                edited(&doc, index);
                Ok(entry_json(&e))
            }
            "STUDIO_SET_PLAY" => {
                let a: PlaySetArgs = args(raw)?;
                let doc = set_doc(&index.org, &a.id);
                let info = setlist::info(&doc);
                let titles: Vec<String> = setlist::songs_of(&doc)
                    .iter()
                    .map(|e| e.title.clone())
                    .collect();
                let first = titles
                    .get(a.from.unwrap_or(0))
                    .cloned()
                    .ok_or_else(|| format!("set {} has no song {}", a.id, a.from.unwrap_or(0)))?;
                app.play_titles(&titles, info.title, Some(&first));
                Ok(json!({ "playing": first, "of": titles.len() }))
            }
            "STUDIO_ARRANGEMENT" | "STUDIO_SESSION_OPEN" => {
                let a: SessionArgs = if id == "STUDIO_ARRANGEMENT" {
                    let a: ArrangementArgs = args(raw)?;
                    SessionArgs {
                        set: None,
                        space: None,
                        location: None,
                        song: a.song,
                        play: a.play,
                        view: Some("arrangement".into()),
                    }
                } else {
                    args(raw)?
                };
                let view = match a.view.as_deref() {
                    None => crate::session::View::Arrangement,
                    Some(v) => {
                        crate::session::View::parse(v).ok_or_else(|| format!("no view {v}"))?
                    }
                };
                // Where the way back goes: the launcher page showing.
                if let Ok(r) = Route::from_str(route)
                    && !matches!(r, Route::SessionPage { .. })
                {
                    let mut back = app.session_from;
                    back.set(Some(r));
                }
                // A setlist file not playing yet: its page reads it, and
                // goes into the session once it has (`pending_session`).
                if let Some(path) = a.set.clone() {
                    let name = crate::setfile::name_of(path.rsplit('/').next().unwrap_or(&path));
                    let playing_it = np().is_some_and(|n| n.from == name && !n.list.is_empty());
                    if !playing_it {
                        let mut pending = app.pending_session;
                        pending.set(Some((a.song.clone(), a.play.unwrap_or(false))));
                        let to = Route::DriveSet {
                            space: a.space.unwrap_or_else(|| here.clone()),
                            location: a.location.unwrap_or_else(|| crate::files::DISK.to_string()),
                            path: path.split('/').map(str::to_string).collect(),
                        };
                        let mut back = app.session_from;
                        back.set(Some(to.clone()));
                        navigator().push(to.clone());
                        return Ok(json!({ "opening": name, "via": to.to_string() }));
                    }
                }
                let mut span = crate::trace::Span::root("studio.session.show");
                let picked = pick_song(app, a.song.as_deref(), a.play);
                match &picked {
                    Ok(t) => span.set("studio.song", t.clone()),
                    Err(e) => span.fail(e.clone()),
                }
                span.set("studio.session.view", view.slug());
                let title = picked?;
                let to = crate::session::route(view);
                navigator().push(to.clone());
                let n = np();
                Ok(json!({
                    "route": to.to_string(),
                    "set": n.as_ref().map(|n| n.from.clone()),
                    "song": title,
                    "i": n.as_ref().map(|n| n.i),
                    "playing": n.as_ref().is_some_and(|n| n.playing),
                    "engine": (app.engine)().line(),
                }))
            }
            "STUDIO_SESSION_CLOSE" | "STUDIO_HOME" => {
                crate::session::leave(app);
                Ok(json!({ "to": app.session_from.peek().as_ref().map(ToString::to_string) }))
            }
            "SESSION_MODE" => {
                let a: ModeArgs = args(raw)?;
                let mode = crate::session::ask_mode(&a.mode)?;
                Ok(json!({ "mode": mode }))
            }
            "SESSION_SCREENSET" => {
                let a: ScreensetArgs = args(raw)?;
                let (name, v) = crate::session::screenset(&a.screenset)?;
                let to = crate::session::route(v);
                navigator().push(to.clone());
                Ok(json!({ "screenset": name, "route": to.to_string() }))
            }
            "STUDIO_SESSION_VIEW" => {
                let a: ViewArgs = args(raw)?;
                let v = crate::session::View::parse(&a.view)
                    .ok_or_else(|| format!("no view {}", a.view))?;
                let to = crate::session::route(v);
                navigator().push(to.clone());
                Ok(json!({ "route": to.to_string() }))
            }
            "STUDIO_LAUNCHER_WINDOW" => {
                if crate::hosted::open_launcher_window() {
                    Ok(json!({ "window": "Launcher" }))
                } else {
                    Err("the launcher's window opens beside a session: open one first".into())
                }
            }
            "STUDIO_RIG_WINDOW" => {
                let a: RigWindowArgs = args(raw)?;
                let audio = a.audio.unwrap_or(true);
                let layout = crate::hosted::open_rig(a.rig.as_deref().unwrap_or("guitar"), audio)?;
                Ok(json!({ "window": "Rig", "rig": layout.slug(), "audio": audio }))
            }
            "STUDIO_ENGINE" => Ok(json!({
                "status": format!("{:?}", (app.engine)()),
                "line": (app.engine)().line(),
                "drives": (app.engine_drives)(),
                "playing": np().is_some_and(|n| n.playing),
                "seconds": np().map(|n| n.secs().0),
            })),
            other => Err(format!("{other} is not one of Studio's actions")),
        }
    }

    /// Song `song` (a title or a number) of Now Playing's list, else of the
    /// setlist file shown, made the one Now Playing holds; the playing one
    /// when none is named. Its title.
    fn pick_song(
        app: crate::state::AppState,
        song: Option<&str>,
        play: Option<bool>,
    ) -> Result<String, String> {
        let mut np = app.np;
        let find = |titles: &[&str]| -> Option<usize> {
            let s = song?;
            s.parse::<usize>()
                .ok()
                .filter(|i| *i < titles.len())
                .or_else(|| titles.iter().position(|t| t.eq_ignore_ascii_case(s)))
                .or_else(|| {
                    let s = s.to_lowercase();
                    titles.iter().position(|t| t.to_lowercase().contains(&s))
                })
        };
        let now = np.peek().clone();
        let in_now = now.as_ref().and_then(|n| {
            let titles: Vec<&str> = n.list.iter().map(|s| s.title).collect();
            find(&titles)
        });
        match (song, in_now) {
            (None, _) => {
                let n = now
                    .filter(|n| n.song().is_some())
                    .ok_or("nothing is playing")?;
                if let Some(p) = play {
                    np.with_mut(|n| {
                        if let Some(n) = n {
                            n.playing = p;
                        }
                    });
                }
                Ok(n.song().map(|s| s.title.to_string()).unwrap_or_default())
            }
            (Some(_), Some(i)) => {
                np.with_mut(|n| {
                    if let Some(n) = n {
                        if n.i != i {
                            n.i = i;
                            n.pos = 0.0;
                            n.dur = 0.0;
                            n.timeline = Default::default();
                        }
                        if let Some(p) = play {
                            n.playing = p;
                        }
                    }
                });
                Ok(np
                    .peek()
                    .as_ref()
                    .and_then(|n| n.song())
                    .map(|s| s.title.to_string())
                    .unwrap_or_default())
            }
            (Some(s), None) => {
                let (from, list) = app.shown_set.peek().clone().ok_or_else(|| {
                    format!("no song {s} in what plays, and no setlist file is shown")
                })?;
                let titles: Vec<&str> = list.iter().map(|(s, _)| s.title).collect();
                let i = find(&titles).ok_or_else(|| format!("no song {s} in {from}"))?;
                let title = titles[i].to_string();
                app.select_places(list, from, i, play.unwrap_or(false));
                Ok(title)
            }
        }
    }
}
