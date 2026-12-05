//! What the window holds for as long as it is open. It is made once, in the
//! window's root, so nothing in it ends when a page is hidden: the pages
//! read it, and change the settings through [`AppState::edit`]. What it
//! says of the session is set by the link to the compositor (`ipc.rs`).

use crate::displays::DisplaysState;
use crate::ipc::{Applied, Failed, MINIMUM_REVISION, Reply};
use crate::mime::{AppSource, MimeEnv};
use crate::store::{Refused, Store};
use crate::wallpapers::Roots;
use crate::xcursor::Dirs;
use anti_webui::prelude::*;
use anti_webui::shell::Output;
use anti_webui_md3e::components::{Snackbars, snackbars};
use minka_settings::shared;
use serde_json::Value;
use std::path::PathBuf;
use std::rc::Rc;

/// What the command line says about files and the compositor, for trying
/// the window without touching the session or the settings in use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// `--settings`: the settings file to read and write, in place of the
    /// one the compositor reads.
    pub settings: Option<PathBuf>,
    /// `--no-apply`: send the compositor nothing that changes its settings
    /// or its displays, and write no file but the one `--settings` names.
    /// A raise is still asked for (`instance.rs`).
    pub no_apply: bool,
    /// `--geometry`: a saved reply to `debug.geometry` or `outputs.get` to
    /// take the outputs from, in place of the session's. The displays page
    /// reads it at its first visit and at every refresh.
    pub geometry: Option<PathBuf>,
}

/// A page of the window, in the order the navigation column lists them
/// (shell.qml:76-83).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    /// The page the window opens on (shell.qml:29). It is not remembered
    /// between launches.
    #[default]
    Input,
    Cursor,
    Displays,
    Layout,
    Wallpaper,
    Defaults,
}

impl Page {
    pub const ALL: [Page; 6] = [
        Page::Input,
        Page::Cursor,
        Page::Displays,
        Page::Layout,
        Page::Wallpaper,
        Page::Defaults,
    ];

    /// The QML's id for the page, which is also the name `--shot` takes.
    pub fn id(self) -> &'static str {
        match self {
            Page::Input => "input",
            Page::Cursor => "cursor",
            Page::Displays => "displays",
            Page::Layout => "layout",
            Page::Wallpaper => "wallpaper",
            Page::Defaults => "defaults",
        }
    }

    /// What the navigation column calls the page, in lower case as the QML
    /// writes it.
    pub fn label(self) -> &'static str {
        match self {
            Page::Defaults => "default apps",
            other => other.id(),
        }
    }

    pub fn from_id(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.id() == id)
    }
}

/// Which cursor theme the session runs, as far as this window knows: what
/// the compositor did with the settings it was last given, worked out from
/// those settings as its `apply_cursor_settings` works it out
/// ([`session_cursor`]). `settings.get` says which settings it has, and a
/// `settings.apply` it took that it ran with ours.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SessionTheme {
    /// Not connected, or not answered yet, or the answer was no settings.
    #[default]
    Unknown,
    /// Its settings name no cursor it would take: it runs the cursor it had
    /// before them, which is its own fallback when they are the first.
    Unnamed,
    /// It runs this theme.
    Named(String),
}

impl SessionTheme {
    /// What the settings the session has say of its cursor.
    pub fn of(settings: &Value) -> SessionTheme {
        match session_cursor(settings) {
            Some(theme) => SessionTheme::Named(theme),
            None => SessionTheme::Unnamed,
        }
    }
}

/// A theme the compositor takes: text, not blank once trimmed, and with no
/// NUL, trimmed. The rule is the compositor's config's own
/// (`shared::usable_theme`, in the file of it that `minka-settings` builds):
/// what its `apply_cursor_settings` names (minka/session.rs) less what
/// `CursorController::configure` then ignores (shojiwm_rs's compositor.rs).
/// A value that is missing is no theme.
pub fn usable_theme(value: Option<&Value>) -> Option<&str> {
    value.and_then(shared::usable_theme)
}

/// The theme the compositor runs once it has `settings`, or `None` when it
/// keeps the cursor it had: its `apply_cursor_settings` (minka/session.rs)
/// takes the cursor only with a [`usable_theme`] and a size it takes
/// (`shared::cursor_size`, the function it asks): one that is missing or
/// null (24), or a whole number from 1 to 512.
pub fn session_cursor(settings: &Value) -> Option<String> {
    let cursor = settings.get("cursor");
    let theme = usable_theme(cursor.and_then(|cursor| cursor.get("theme")))?;
    let size = cursor
        .and_then(|cursor| cursor.get("size"))
        .unwrap_or(&Value::Null);
    shared::cursor_size(size).map(|_| theme.to_owned())
}

/// The window's state: signals, so it is `Copy` and every view reads the
/// same ones.
#[derive(Clone, Copy)]
pub struct AppState {
    /// The page that shows. The other five stay built.
    pub page: Signal<Page>,
    /// Whether the compositor's socket is connected (`Ipc.connected`,
    /// Ipc.qml:18). False when the window opens, as in the QML, and for
    /// good when there is no socket to connect to.
    pub connected: Signal<bool>,
    /// The revision the session's config gave when it was asked
    /// (`sessionRevision`, Ipc.qml:26): `None` until the connection has
    /// answered and again once it is lost, where the QML holds -1; 0 for a
    /// session that does not know the question.
    pub revision: Signal<Option<u32>>,
    /// Whether the session is too old for this window (`revisionStale`,
    /// Ipc.qml:27-28): connected, and its revision known and below the one
    /// needed. The settings are still sent to such a session, as in the
    /// QML; the bar over the pages only says it.
    pub stale: Memo<bool>,
    /// What became of the last `settings.apply`. Nothing shows it yet.
    pub applied: Signal<Applied>,
    /// `--no-apply` was given.
    pub no_apply: bool,
    /// The outputs there are, for the layout page's note on what "auto"
    /// picks (`screens.rs`). None when the window opens; the window keeps
    /// them the toolkit's (`screens::follow`), and a picture or a test sets
    /// them.
    pub outputs: Signal<Vec<Output>>,
    /// Where the wallpaper page looks for pictures. None of the places when
    /// the state is made: only the window sets the real ones
    /// (`frame::open`), a picture those of `--wallpapers`, and a test its
    /// own, so nothing else ever reads the machine's.
    pub wallpaper_roots: Signal<Roots>,
    /// Where the default apps page takes the applications it offers from,
    /// and the environment it runs xdg-mime in. None of either when the
    /// state is made: only the window sets the toolkit's index and its own
    /// environment (`frame::open`), a picture the same over the XDG
    /// directories its caller sets, and a test its own, so nothing else ever
    /// reads the machine's applications or runs xdg-mime where a pick would
    /// write the user's mimeapps.list.
    pub app_source: Signal<AppSource>,
    pub mime_env: Signal<MimeEnv>,
    /// Where the cursor page looks for themes. None of the places when the
    /// state is made: only the window sets the real ones (`frame::open`), a
    /// picture those of `--cursors`, and a test its own.
    pub cursor_dirs: Signal<Dirs>,
    /// Which cursor theme the session runs (`ipc.rs` sets it), for the
    /// cursor page's note and its size chips. Unknown when the state is
    /// made; a picture sets it from `--session-cursor`.
    pub session_theme: Signal<SessionTheme>,
    /// What the displays page holds: the outputs, the working copy, the
    /// selection, a change on trial and its countdown (`displays.rs`). Made
    /// here, so a page switch ends none of it, and the countdown's dialog
    /// shows over every page.
    pub displays: DisplaysState,
    /// Where the window's snackbars show (md3e's), its view in the frame.
    pub snackbars: Snackbars,
    /// The settings. Read with [`AppState::read`] and changed with
    /// [`AppState::edit`], and in no other way.
    store: Signal<Store>,
    /// What is done with the settings once a change to them is made.
    saved: Signal<Option<Saved>>,
    /// Where a request to the session goes ([`AppState::request`]).
    requests: Signal<Option<Requests>>,
}

/// What [`AppState::on_saved`] is given.
type Saved = Rc<dyn Fn(&Value)>;

/// What [`AppState::on_request`] is given: a method, its params and what to
/// call with the reply.
type Requests = Rc<dyn Fn(&str, Value, Box<dyn FnOnce(Reply)>)>;

impl AppState {
    /// Makes the state, showing `page`, with the settings in `store`. Call
    /// it in the window's root: the signals then belong to the window and
    /// not to a page.
    ///
    /// A store whose file is not there or holds nothing is seeded with
    /// MinkaConf's defaults here (`Store::seed`), so the pages show them
    /// from the first frame; the link to the session seeds it again from
    /// the session's settings once it has them. Nothing is written by that,
    /// nor handed on.
    pub fn new(page: Page, mut store: Store, options: &Options) -> Self {
        store.seed(None);
        let connected = signal(false);
        let revision = signal(None);
        let state = Self {
            page: signal(page),
            connected,
            revision,
            stale: memo(move || {
                connected.get() && revision.get().is_some_and(|r| r < MINIMUM_REVISION)
            }),
            applied: signal(Applied::NotYet),
            no_apply: options.no_apply,
            outputs: signal(Vec::new()),
            wallpaper_roots: signal(Roots::none()),
            app_source: signal(AppSource::None),
            mime_env: signal(MimeEnv::None),
            cursor_dirs: signal(Dirs::none()),
            session_theme: signal(SessionTheme::Unknown),
            displays: DisplaysState::new(options),
            snackbars: snackbars(),
            store: signal(store),
            saved: signal(None),
            requests: signal(None),
        };
        crate::displays::follow(state);
        state
    }

    /// Seeds the settings with `session`, the settings the compositor runs
    /// with, if the store may still be seeded (`Store::seedable`): its file
    /// was not there or held nothing, and no change has been made. Nothing
    /// is written, nor handed on; what reads the settings runs again if
    /// they changed.
    pub fn seed(self, session: &Value) {
        if self.store.with_untracked(Store::seedable)
            && self
                .store
                .update_untracked(|store| store.seed(Some(session)))
        {
            self.store.notify();
        }
    }

    /// Reads the settings. What reads them here is run again when they
    /// change.
    pub fn read<R>(self, read: impl FnOnce(&Store) -> R) -> R {
        self.store.with(read)
    }

    /// Sets what is done with the settings each time a change to them is
    /// made: it is given the whole settings object, once for a call of
    /// [`AppState::edit`] that changed them. The link to the compositor
    /// sets this, to send them as `settings.apply`; where nothing is set
    /// (a picture) they go nowhere but the file.
    pub fn on_saved(self, saved: impl Fn(&Value) + 'static) {
        self.saved
            .update_untracked(|slot| *slot = Some(Rc::new(saved)));
    }

    /// Sets where [`AppState::request`] sends a request: the link to the
    /// compositor sets this (`ipc::start`), and a test its stand-in.
    pub fn on_request(self, requests: impl Fn(&str, Value, Box<dyn FnOnce(Reply)>) + 'static) {
        self.requests
            .update_untracked(|slot| *slot = Some(Rc::new(requests)));
    }

    /// Whether requests go anywhere: false for a picture, which talks to no
    /// session.
    pub fn linked(self) -> bool {
        self.requests.with_untracked(Option::is_some)
    }

    /// Asks the session for `method` with `params`, as `ipc::Link::request`
    /// does: `on_reply` is called once, at once when the request is not sent
    /// (with no link, [`Failed::NotConnected`]), and never when the
    /// connection is lost first.
    pub fn request(self, method: &str, params: Value, on_reply: impl FnOnce(Reply) + 'static) {
        match self.requests.with_untracked(Clone::clone) {
            Some(requests) => requests(method, params, Box::new(on_reply)),
            None => on_reply(Err(Failed::NotConnected)),
        }
    }

    /// The settings as the session has them while a display change is on
    /// trial: the file's, with the trial's `displays` in place of the file's
    /// (`displays.rs`). What the displays page shows. Tracked.
    pub fn effective(self) -> Value {
        let trial = self.displays.tentative();
        self.read(|store| {
            let mut settings = store.value().clone();
            if let (Some(displays), Value::Object(root)) = (trial, &mut settings) {
                root.insert("displays".into(), displays);
            }
            settings
        })
    }
}

impl AppState {
    /// Changes the settings: the one way a control does. `change` is given
    /// the store and makes its changes there; what the store refuses is
    /// noted in the log, and the window shows it (`Store::trouble`). The
    /// store is held while `change` runs, so `change` reads the settings
    /// from the store it is given and not through [`AppState::read`].
    ///
    /// If a change was made, which for a store with a file means it was
    /// written, the whole settings are then handed to what
    /// [`AppState::on_saved`] was given. A change that was refused hands
    /// nothing on, so the compositor is never sent what the file does not
    /// hold.
    pub fn edit<R>(
        self,
        change: impl FnOnce(&mut Store) -> Result<R, Refused>,
    ) -> Result<R, Refused> {
        let (done, changed) = self.store.update(|store| {
            let before = store.changes();
            let done = change(store);
            let changed = (store.changes() != before).then(|| store.value().clone());
            (done, changed)
        });
        if let Err(why) = &done {
            minka_note::note!("minkaconf: {why}");
        }
        // After the update, so what this calls may read the settings.
        if let Some(settings) = changed
            && let Some(saved) = self.saved.with_untracked(Clone::clone)
        {
            saved(&settings);
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::REVISION;
    use crate::store::tests::Scratch;
    use serde_json::json;
    use std::cell::RefCell;
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    /// The state over the settings file of a test, and what was handed on.
    fn over(store: Store) -> (AppState, Rc<RefCell<Vec<Value>>>) {
        let state = AppState::new(Page::default(), store, &Options::default());
        let handed: Rc<RefCell<Vec<Value>>> = Rc::default();
        let seen = handed.clone();
        state.on_saved(move |settings| seen.borrow_mut().push(settings.clone()));
        (state, handed)
    }

    #[test]
    fn a_change_that_was_made_is_handed_on_once_with_the_whole_settings() {
        let s = Scratch::new("state-handed-on");
        let path = s.file(r#"{"cursor": {"size": 24}, "kept": [1.5]}"#);
        let (state, handed) = over(Store::load(&path));
        assert_eq!(
            state.edit(|store| store.set("cursor.size", json!(32))),
            Ok(())
        );
        let whole = json!({ "cursor": { "size": 32 }, "kept": [1.5] });
        assert_eq!(*handed.borrow(), std::slice::from_ref(&whole));
        // It is what the file holds by then.
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written, whole);
        // Several values in one write are handed on once.
        assert_eq!(
            state.edit(|store| store.patch_many([("a", json!(1)), ("b", json!(2))])),
            Ok(())
        );
        assert_eq!(handed.borrow().len(), 2);
        assert_eq!(handed.borrow()[1]["b"], json!(2));
        // And two changes in one edit once, as they are after the second.
        assert_eq!(
            state.edit(|store| {
                store.set("a", json!(3))?;
                store.set("b", json!(4))
            }),
            Ok(())
        );
        assert_eq!(handed.borrow().len(), 3);
        assert_eq!(handed.borrow()[2]["a"], json!(3));
        assert_eq!(handed.borrow()[2]["b"], json!(4));
        assert_eq!(state.read(|store| store.changes()), 4);
    }

    #[test]
    fn what_changes_nothing_hands_nothing_on() {
        let s = Scratch::new("state-nothing");
        let (state, handed) = over(Store::load(s.file(r#"{"displays": {}}"#)));
        // A revert with none pending, and a risky change confirmed.
        assert_eq!(state.edit(Store::revert_now), Ok(false));
        assert!(handed.borrow().is_empty());
        assert_eq!(
            state.edit(|store| store.risky(|s| s.patch_display("DP-1", [("enabled", json!(false))]))),
            Ok(())
        );
        assert_eq!(handed.borrow().len(), 1);
        state
            .edit(|store| {
                store.confirm_risky();
                Ok(())
            })
            .unwrap();
        assert_eq!(handed.borrow().len(), 1);
        // A revert that runs is a change, and is handed on.
        state
            .edit(|store| store.risky(|s| s.patch_display("DP-1", [("hdr", json!(true))])))
            .unwrap();
        assert_eq!(state.edit(Store::revert_now), Ok(true));
        assert_eq!(handed.borrow().len(), 3);
        assert_eq!(
            handed.borrow()[2],
            json!({ "displays": { "DP-1": { "enabled": false } } })
        );
    }

    #[test]
    fn a_change_that_was_refused_hands_nothing_on() {
        let s = Scratch::new("state-refused");
        // A file that cannot be used.
        let path = s.file("{ not settings");
        let (state, handed) = over(Store::load(&path));
        assert_eq!(
            state.edit(|store| store.set("cursor.size", json!(32))),
            Err(Refused::ReadOnly)
        );
        assert!(handed.borrow().is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), b"{ not settings");

        // A file that cannot be saved.
        let path = s.file(r#"{"cursor": {"size": 24}}"#);
        let (state, handed) = over(Store::load(&path));
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o500)).unwrap();
        let refused = state.edit(|store| store.set("cursor.size", json!(32)));
        assert!(matches!(refused, Err(Refused::NotSaved(_))), "{refused:?}");
        assert!(handed.borrow().is_empty());
        assert_eq!(
            state.read(|store| store.get("cursor.size").cloned()),
            Some(json!(24))
        );
        assert!(state.read(|store| store.trouble()).is_some());
    }

    #[test]
    fn what_is_handed_the_settings_may_read_them_and_what_reads_them_runs_again() {
        let (state, _) = over(Store::sample());
        let sizes: Rc<RefCell<Vec<Value>>> = Rc::default();
        let seen = sizes.clone();
        // Under no owner, so it lasts as long as the test.
        effect(move || {
            let size = state.read(|store| store.get("cursor.size").cloned());
            seen.borrow_mut().extend(size);
        });
        assert_eq!(*sizes.borrow(), [json!(24)]);
        let agreed = Rc::new(std::cell::Cell::new(false));
        let out = agreed.clone();
        state.on_saved(move |settings| {
            out.set(state.read(|store| store.value() == settings));
        });
        state
            .edit(|store| store.set("cursor.size", json!(48)))
            .unwrap();
        assert!(agreed.get());
        assert_eq!(*sizes.borrow(), [json!(24), json!(48)]);
    }

    #[test]
    fn a_missing_file_is_seeded_as_the_state_is_made_and_again_by_the_session() {
        let s = Scratch::new("state-seed");
        let path = s.0.join("minka-settings.json");
        let (state, handed) = over(Store::load(&path));
        let speed = move || state.read(|store| store.get("input.pointerAccel").cloned());
        // MinkaConf's defaults at once.
        assert_eq!(speed(), Some(json!(0.4)));
        assert_eq!(state.read(|store| store.changes()), 0);
        let seen: Rc<RefCell<Vec<Option<Value>>>> = Rc::default();
        let kept = seen.clone();
        // Under no owner, so it lasts as long as the test.
        effect(move || kept.borrow_mut().push(speed()));
        // The session's, and what reads them runs again.
        let session = json!({ "input": { "pointerAccel": 0.7 } });
        state.seed(&session);
        assert_eq!(*seen.borrow(), [Some(json!(0.4)), Some(json!(0.7))]);
        // The same again changes nothing, and runs nothing.
        state.seed(&session);
        assert_eq!(seen.borrow().len(), 2);
        // Nothing was written or handed on.
        assert!(!path.exists());
        assert!(handed.borrow().is_empty());
        // The first change writes them, and hands them on, once.
        state
            .edit(|store| store.set("cursor.size", json!(24)))
            .unwrap();
        assert_eq!(handed.borrow().len(), 1);
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["input"]["pointerAccel"], json!(0.7));
        assert_eq!(written, handed.borrow()[0]);
        // After it, a session's settings change nothing.
        state.seed(&json!({ "input": { "pointerAccel": -1 } }));
        assert_eq!(speed(), Some(json!(0.7)));
        assert_eq!(handed.borrow().len(), 1);
    }

    #[test]
    fn a_file_that_is_there_is_not_seeded() {
        let s = Scratch::new("state-no-seed");
        let path = s.file("{}");
        let (state, _) = over(Store::load(&path));
        state.seed(&json!({ "input": { "pointerAccel": 0.7 } }));
        assert_eq!(state.read(|store| store.value().clone()), json!({}));
        let (state, _) = over(Store::sample_unparseable());
        state.seed(&json!({ "input": { "pointerAccel": 0.7 } }));
        assert_eq!(state.read(|store| store.value().clone()), json!({}));
        assert!(
            state.outputs.get_untracked().is_empty(),
            "no outputs until told"
        );
        assert_eq!(
            state.wallpaper_roots.get_untracked(),
            Roots::none(),
            "no wallpaper places until told"
        );
        assert_eq!(
            state.app_source.get_untracked(),
            AppSource::None,
            "no applications until told"
        );
        assert_eq!(
            state.mime_env.get_untracked(),
            MimeEnv::None,
            "no xdg-mime until told"
        );
        assert_eq!(
            state.cursor_dirs.get_untracked(),
            Dirs::none(),
            "no cursor places until told"
        );
        assert_eq!(
            state.session_theme.get_untracked(),
            SessionTheme::Unknown,
            "no session's cursor until told"
        );
    }

    #[test]
    fn the_session_runs_the_cursor_the_compositor_takes_from_its_settings() {
        let named = |theme: &str| SessionTheme::Named(theme.into());
        for (settings, runs) in [
            (
                json!({"cursor": {"theme": "Adwaita", "size": 24}}),
                named("Adwaita"),
            ),
            (
                json!({"cursor": {"theme": " breeze_cursors "}}),
                named("breeze_cursors"),
            ),
            (json!({"cursor": {"theme": "B", "size": null}}), named("B")),
            (json!({"cursor": {"theme": "B", "size": 48.0}}), named("B")),
            (json!({"cursor": {"theme": "B", "size": 1}}), named("B")),
            (json!({"cursor": {"theme": "B", "size": 512}}), named("B")),
            // What its apply_cursor_settings ignores, keeping its cursor.
            (
                json!({"cursor": {"theme": "B", "size": 513}}),
                SessionTheme::Unnamed,
            ),
            (
                json!({"cursor": {"theme": "B", "size": 0}}),
                SessionTheme::Unnamed,
            ),
            (
                json!({"cursor": {"theme": "B", "size": 24.5}}),
                SessionTheme::Unnamed,
            ),
            (
                json!({"cursor": {"theme": "B", "size": "24"}}),
                SessionTheme::Unnamed,
            ),
            (json!({"cursor": {"theme": ""}}), SessionTheme::Unnamed),
            (json!({"cursor": {"theme": "  "}}), SessionTheme::Unnamed),
            (
                json!({"cursor": {"theme": "a\u{0}b"}}),
                SessionTheme::Unnamed,
            ),
            (json!({"cursor": {"theme": 5}}), SessionTheme::Unnamed),
            (json!({"cursor": {"theme": null}}), SessionTheme::Unnamed),
            (json!({"cursor": {"size": 24}}), SessionTheme::Unnamed),
            (json!({"cursor": "Adwaita"}), SessionTheme::Unnamed),
            (json!({"displays": {}}), SessionTheme::Unnamed),
            (json!({}), SessionTheme::Unnamed),
        ] {
            assert_eq!(SessionTheme::of(&settings), runs, "{settings}");
        }
        assert_eq!(usable_theme(Some(&json!(" T "))), Some("T"));
        assert_eq!(usable_theme(Some(&json!(["T"]))), None);
        assert_eq!(usable_theme(None), None);
    }

    #[test]
    fn a_session_is_stale_only_while_connected_with_a_revision_below_the_one_needed() {
        let state = AppState::new(Page::Input, Store::sample(), &Options::default());
        // As the window opens.
        assert!(!state.connected.get_untracked());
        assert_eq!(state.revision.get_untracked(), None);
        assert_eq!(state.applied.get_untracked(), Applied::NotYet);
        assert!(!state.stale.get());
        // Connected, and the question not answered yet.
        state.connected.set(true);
        assert!(!state.stale.get());
        for (revision, stale) in [
            (0, true),
            (MINIMUM_REVISION - 1, true),
            (MINIMUM_REVISION, false),
            (REVISION, false),
            (u32::MAX, false),
        ] {
            state.revision.set(Some(revision));
            assert_eq!(state.stale.get(), stale, "revision {revision}");
        }
        // Never while offline, whatever revision is held.
        state.revision.set(Some(0));
        assert!(state.stale.get());
        state.connected.set(false);
        assert!(!state.stale.get());
    }

    #[test]
    fn the_state_carries_no_apply() {
        let apply = AppState::new(Page::Input, Store::sample(), &Options::default());
        assert!(!apply.no_apply);
        let options = Options {
            no_apply: true,
            ..Options::default()
        };
        assert!(AppState::new(Page::Input, Store::sample(), &options).no_apply);
    }

    #[test]
    fn the_pages_are_the_qmls_six_in_its_order() {
        let ids: Vec<&str> = Page::ALL.iter().map(|page| page.id()).collect();
        assert_eq!(
            ids,
            [
                "input",
                "cursor",
                "displays",
                "layout",
                "wallpaper",
                "defaults"
            ]
        );
        let labels: Vec<&str> = Page::ALL.iter().map(|page| page.label()).collect();
        assert_eq!(
            labels,
            [
                "input",
                "cursor",
                "displays",
                "layout",
                "wallpaper",
                "default apps"
            ]
        );
        assert_eq!(Page::default(), Page::Input);
    }

    #[test]
    fn the_desktop_entrys_keywords_find_every_page_by_its_name() {
        // The start menu finds an app by a keyword when one keyword holds
        // what was typed, in lower case (`rank` in AntiWebUI/src/
        // anti-webui-wayland-shell/src/apps.rs). So each page's name, as
        // the navigation column shows it, is within one keyword, whole:
        // then every start of it that is typed finds MinkaConf too.
        let entry = include_str!("../dist/MinkaConf.desktop");
        let keywords: Vec<String> = entry
            .lines()
            .find_map(|line| line.strip_prefix("Keywords="))
            .expect("the entry has keywords")
            .split(';')
            .filter(|keyword| !keyword.is_empty())
            .map(str::to_lowercase)
            .collect();
        for page in Page::ALL {
            let typed = page.label();
            assert!(
                keywords.iter().any(|keyword| keyword.contains(typed)),
                "{typed:?} is in none of {keywords:?}"
            );
        }
    }

    #[test]
    fn a_page_is_found_by_its_id_and_by_nothing_else() {
        for page in Page::ALL {
            assert_eq!(Page::from_id(page.id()), Some(page));
        }
        for other in ["", "Input", "default apps", "input ", "all"] {
            assert_eq!(Page::from_id(other), None, "{other:?}");
        }
    }
}
