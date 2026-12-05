//! The link to the session: what `services/Ipc.qml` is in the QML. It talks
//! to the compositor on its IPC socket, a line of JSON to a request and to a
//! reply, and keeps in the window's state whether the socket is connected,
//! which revision of its config the session has, and what became of the
//! last `settings.apply`.
//!
//! The socket is MinkaIPC's business: its thread connects, reads, and after
//! a failed attempt or a lost connection tries again a second later, for as
//! long as the app runs (Ipc.qml:88-93 did the same with a timer). It hands
//! each thing it reads, as it reads it, to the UI thread through the
//! toolkit's channel (the sink the thread is started with sends into it),
//! which is made in the window's root, so everything here runs on the UI
//! thread and may set signals.
//!
//! What it does as the QML does (Ipc.qml, by line):
//! - On every connection it asks `minka.revision` (:81-84). An error for an
//!   answer, or an answer with no revision in it, counts as revision 0. The
//!   session is stale while it is connected and its revision is below
//!   [`MINIMUM_REVISION`] (:27-28).
//! - A request made while not connected is answered at once, with
//!   [`Failed::NotConnected`], and is not sent later (:34-37).
//! - A request has no time limit (:39-46). Losing the connection forgets
//!   every request that is waiting, without calling back, and the revision
//!   with them (:75-80).
//! - A broadcast, a reply to an id that is not waiting, an empty line and a
//!   line of text that is not JSON change nothing (:55-72).
//! - After every change to the settings that was saved, the whole settings
//!   object goes to the compositor as `settings.apply` (Settings.qml:96-100).
//!   Nothing is applied when the window opens or when the socket connects.
//!
//! What it does that the QML does not:
//! - With `XDG_RUNTIME_DIR` or `WAYLAND_DISPLAY` unset there is no socket
//!   and the window is offline for good. The QML had a fallback for each:
//!   `/tmp` for the directory and `wayland-0` for the display (:12-16).
//! - The revision is asked once for a connection. The QML asked again every
//!   two seconds while stale (:98-105), for a config that could be reloaded
//!   in place; the Rust config cannot, so only a new session, which is a new
//!   connection, has another answer.
//! - Under `--no-apply` only the requests that read are sent
//!   ([`READS`]); any other is answered at once with [`Failed::Withheld`].
//! - A change whose save failed is not sent: the store refuses it, so there
//!   is nothing to hand on (`AppState::edit`).
//! - Every connection also asks `settings.get` (under `--no-apply` too: it
//!   only reads). While the settings file is not there or holds nothing,
//!   and nothing has been changed, the settings the session runs with seed
//!   the keys of the ported pages (`Store::seed`): those are what the window
//!   shows and what its first change writes. An answer that comes after the
//!   first change seeds nothing. Whatever the file, the answer says which
//!   cursor theme the session runs (`state::SessionTheme`), for the cursor
//!   page, and so does every `settings.apply` it takes after that; the
//!   theme is forgotten when the connection is lost. The QML read only the
//!   file, and showed its own defaults for a file that was not there.
//! - An apply that is waiting when the connection is lost is kept as not
//!   taken. The QML left its `liveApplied` as the apply before had set it.
//! - Which lines are a reply is MinkaIPC's rule (`parse_line`), and it
//!   differs from the QML's (:65-71) for three kinds of line the compositor
//!   does not write, its lines being serde_json text in which a reply
//!   carries the request's own id and a broadcast carries none. A line with
//!   both `event` and the id of a waiting request is a broadcast here, and
//!   was a reply there. An id that is not a whole number of 0 or more
//!   (`"5"`, `5.0`) answers nothing here, and matched there. A line that is
//!   not UTF-8 ends the connection here, and it is made again a second
//!   later.

use crate::state::{AppState, SessionTheme, session_cursor};
use crate::store::Store;
use anti_webui::prelude::*;
use minka_ipc::{IpcClient, IpcEvent};
use serde_json::Value;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// The revision of the session's config this window is built with: the
/// compositor's `MINKA_CONFIG_REVISION` itself, from the file of its config
/// that `minka-settings` builds too (`minka/shared.rs` in ShojiWM's
/// `examples/default_config`), so the two are one number in a build. When
/// the settings or what reads them change on the compositor's side, that
/// number is bumped there, and MinkaConf is changed to match in the same
/// commit ([`MINIMUM_REVISION`] too, when it no longer works with the older
/// one). A session of this revision or newer has `outputs.get` and
/// `displays.try`, `keep` and `undo`, which the displays page uses
/// (revision 6, 29/11/2026).
pub const REVISION: u32 = minka_settings::shared::MINKA_CONFIG_REVISION;

/// The oldest session's config this window works with (`requiredRevision`,
/// Ipc.qml:25): below it the bar over the pages says the session is too old.
/// A session of revision 5 has neither of revision 6's methods: the displays
/// page then reads `debug.geometry`, guards a change with the store's
/// countdown, and says so in one note (M3).
pub const MINIMUM_REVISION: u32 = 5;
// The oldest session this window works with is never newer than its own.
const _: () = assert!(MINIMUM_REVISION <= REVISION);

/// The requests that only read. Under `--no-apply` these are the ones that
/// are sent.
pub const READS: [&str; 4] = [
    "minka.revision",
    "debug.geometry",
    "settings.get",
    "outputs.get",
];

/// The session's socket, `$XDG_RUNTIME_DIR/shojiwm-$WAYLAND_DISPLAY.sock`,
/// from the environment; `None` when either variable is unset. Only the
/// command line asks, and only for the window: a picture and a test are
/// never given the session's socket.
pub fn session_socket() -> Option<PathBuf> {
    IpcClient::socket_path()
}

/// Why a request got no result.
#[derive(Clone, Debug, PartialEq)]
pub enum Failed {
    /// The socket is not connected, or there is none.
    NotConnected,
    /// `--no-apply` is given and the request is not one that only reads.
    Withheld,
    /// The compositor answered with this error.
    Refused(Value),
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // The QML's words (Ipc.qml:36).
            Failed::NotConnected => f.write_str("not connected to ShojiWM"),
            Failed::Withheld => f.write_str(
                "--no-apply is given, so the compositor is sent nothing that changes its \
                 settings or its displays",
            ),
            Failed::Refused(Value::String(why)) => f.write_str(why),
            Failed::Refused(why) => write!(f, "{why}"),
        }
    }
}

/// What a request is answered with: the reply's `result`, or why there is
/// none.
pub type Reply = Result<Value, Failed>;

/// What is kept for a request that is waiting: called once, with its reply.
type OnReply = Box<dyn FnOnce(Reply)>;

/// What became of the last `settings.apply`.
#[derive(Clone, Debug, PartialEq)]
pub enum Applied {
    /// No change has been made since the window opened, so none was sent.
    NotYet,
    /// Sent, and not answered yet.
    Sent,
    /// The compositor took the settings (`{"ok": true}`).
    Taken,
    /// It did not, or was not sent them: why, in its words or in
    /// [`Failed`]'s.
    NotTaken(String),
}

/// What reaches the UI thread from the socket's thread.
enum Event {
    Connected,
    Disconnected,
    Answer {
        id: u64,
        result: Result<Value, Value>,
    },
}

/// The link. It is made by [`start`], in the window's root.
pub struct Link {
    /// The window's state, whose signals this sets.
    state: AppState,
    /// The socket's client, or `None` when there is no socket to talk to.
    client: Option<Arc<IpcClient>>,
    /// What to call with the reply to each request that is waiting, by the
    /// request's id. MinkaIPC's ids start at 1 and never repeat, so a reply
    /// that comes late cannot be taken for another request's.
    pending: RefCell<HashMap<u64, OnReply>>,
    /// How many times the settings were handed on. Only the reply to the
    /// last of them says what became of the settings.
    applies: Rc<Cell<u64>>,
}

/// Starts the link for the window whose state is `state`, on `socket`, and
/// from then on hands every saved change of the settings to the compositor.
/// With no socket nothing is started and the window stays offline: the
/// settings are saved only.
///
/// Call it in the window's root, once: the way to the UI thread then lasts
/// as long as the window. MinkaIPC's thread lasts as long as the process.
pub fn start(state: AppState, socket: Option<PathBuf>) -> Rc<Link> {
    #[cfg(test)]
    tests::STARTED.with(|started| started.set(started.get() + 1));
    // MinkaIPC's thread is started with the way to the UI thread, and the
    // link is made with the client that starting it gives. So the way is
    // made first and given the link last, below: nothing comes down it in
    // between, since what was sent is only handled once this thread is back
    // in its loop.
    let handler: Rc<OnceCell<Rc<Link>>> = Rc::default();
    let client = match socket {
        Some(socket) => {
            let link = handler.clone();
            let inbox = ui_channel(move |event: Event| {
                if let Some(link) = link.get() {
                    link.handle(event);
                }
            });
            // MinkaIPC's thread calls this with each event as its line
            // arrives, and the send wakes the UI thread: nothing polls.
            let sink = move |event: IpcEvent| {
                inbox.send(match event {
                    IpcEvent::Connected => Event::Connected,
                    IpcEvent::Disconnected => Event::Disconnected,
                    IpcEvent::Response { id, result } => Event::Answer { id, result },
                    // The compositor sends every client every broadcast
                    // and this window listens for none, so they end here
                    // and do not wake it.
                    IpcEvent::Broadcast { .. } => return ControlFlow::Continue(()),
                });
                ControlFlow::Continue(())
            };
            match IpcClient::spawn_to(socket, sink) {
                Ok(client) => Some(client),
                Err(e) => {
                    // Nothing will say "connected", so every request is
                    // answered "not connected".
                    minka_note::note!(
                        "minkaconf: no way to the session, settings are saved only: {e}"
                    );
                    None
                }
            }
        }
        None => {
            minka_note::note!(
                "minkaconf: XDG_RUNTIME_DIR or WAYLAND_DISPLAY is not set, so there is no \
                 session to talk to: settings are saved only"
            );
            None
        }
    };
    let link = Rc::new(Link {
        state,
        client,
        pending: RefCell::default(),
        applies: Rc::default(),
    });
    // Set once, here: the cell was made empty above.
    let _ = handler.set(link.clone());
    let apply = link.clone();
    state.on_saved(move |settings| apply.apply(settings));
    let asking = link.clone();
    state.on_request(move |method, params, on_reply| asking.request(method, params, on_reply));
    link
}

impl Link {
    /// Asks the compositor for `method` with `params`. `on_reply` is called
    /// once, on the UI thread: with the reply when it comes, or at once when
    /// the request is not sent. It is never called if the connection is
    /// lost first.
    pub fn request(&self, method: &str, params: Value, on_reply: impl FnOnce(Reply) + 'static) {
        if self.state.no_apply && !READS.contains(&method) {
            return on_reply(Err(Failed::Withheld));
        }
        let sent = self
            .client
            .as_ref()
            .filter(|_| self.state.connected.get_untracked())
            .and_then(|client| client.request(method, params));
        match sent {
            Some(id) => {
                self.pending.borrow_mut().insert(id, Box::new(on_reply));
            }
            None => on_reply(Err(Failed::NotConnected)),
        }
    }

    /// Hands the whole settings to the compositor, and keeps what it says.
    fn apply(&self, settings: &Value) {
        let nth = self.applies.get() + 1;
        self.applies.set(nth);
        let (state, applies) = (self.state, self.applies.clone());
        // The cursor the compositor runs once it has taken these, if they
        // name one it takes; otherwise it keeps the one it had
        // (minka/session.rs:60-86, run by every settings.apply).
        let cursor = session_cursor(settings);
        state.applied.set(Applied::Sent);
        self.request("settings.apply", settings.clone(), move |reply| {
            let applied = applied_of(reply);
            // Before the check below: every apply it took ran with its own
            // settings, and replies come in the order the applies went.
            if applied == Applied::Taken
                && let Some(theme) = cursor
            {
                state.session_theme.set(SessionTheme::Named(theme));
            }
            if applies.get() != nth {
                // The settings have been handed on again since.
                return;
            }
            if let Applied::NotTaken(why) = &applied
                && state.connected.get_untracked()
                && !state.no_apply
            {
                minka_note::note!("minkaconf: the compositor did not take the settings: {why}");
            }
            state.applied.set(applied);
        });
    }

    fn handle(&self, event: Event) {
        let state = self.state;
        match event {
            Event::Connected => {
                state.connected.set(true);
                self.request("minka.revision", Value::Null, move |reply| {
                    let Some(revision) = revision_of(&reply) else {
                        return;
                    };
                    if revision < MINIMUM_REVISION {
                        minka_note::note!(
                            "minkaconf: the session's config is revision {revision} and MinkaConf \
                             needs {MINIMUM_REVISION}: log in again, or publish and install \
                             minkade first"
                        );
                    } else if revision < REVISION {
                        minka_note::note!(
                            "minkaconf: the session's config is revision {revision}: the displays \
                             page undoes a change if it is closed but not if it crashes, and works \
                             out link fits itself; log in again once minkade is installed"
                        );
                    }
                    state.revision.set(Some(revision));
                });
                // Asked on every connection, so a new session is asked
                // again: its settings seed a store that may still be seeded
                // (an answer that comes once a change is made finds it no
                // longer seedable), and say which cursor it runs.
                self.request("settings.get", Value::Null, move |reply| {
                    // What the log adds when the answer was for seeding.
                    let seeding = if state.read(Store::seedable) {
                        ": the settings file, which is not there or holds nothing, starts \
                         from MinkaConf's defaults"
                    } else {
                        ""
                    };
                    match reply {
                        Ok(session @ Value::Object(_)) => {
                            state.seed(&session);
                            state.session_theme.set(SessionTheme::of(&session));
                        }
                        Ok(other) => minka_note::note!(
                            "minkaconf: the session answered settings.get with {other}, which is \
                             not settings{seeding}"
                        ),
                        Err(why) => minka_note::note!(
                            "minkaconf: the session did not give its settings ({why}){seeding}"
                        ),
                    }
                });
            }
            Event::Disconnected => {
                // Taken out first and dropped after, so that whatever a
                // callback owns may ask again as it is dropped.
                let forgotten = self.pending.take();
                drop(forgotten);
                batch(|| {
                    state.revision.set(None);
                    state.connected.set(false);
                    // The next session may run another.
                    state.session_theme.set(SessionTheme::Unknown);
                    if state
                        .applied
                        .with_untracked(|applied| *applied == Applied::Sent)
                    {
                        let why = "the session went away before it answered";
                        minka_note::note!(
                            "minkaconf: the compositor did not take the settings: {why}"
                        );
                        state.applied.set(Applied::NotTaken(why.into()));
                    }
                });
            }
            Event::Answer { id, result } => {
                let waiting = self.pending.borrow_mut().remove(&id);
                if let Some(on_reply) = waiting {
                    on_reply(result.map_err(Failed::Refused));
                }
            }
        }
    }
}

/// The revision a reply to `minka.revision` gives: the result's `revision`,
/// and 0 for an error or for a result with no number there (Ipc.qml:83), so
/// a session that does not know the method is as old as can be. `None` when
/// the question was not sent, which says nothing about the session.
fn revision_of(reply: &Reply) -> Option<u32> {
    match reply {
        Ok(result) => Some(
            result
                .get("revision")
                .and_then(Value::as_f64)
                .map_or(0, |revision| revision as u32),
        ),
        Err(Failed::Refused(_)) => Some(0),
        Err(Failed::NotConnected | Failed::Withheld) => None,
    }
}

/// What a reply to `settings.apply` says. The compositor answers
/// `{"ok": true}`, or `{"ok": false, "error": "..."}` for something that is
/// not settings: a result either way, not an error (its `settings.rs`).
pub(crate) fn applied_of(reply: Reply) -> Applied {
    match reply {
        Ok(result) if result.get("ok") == Some(&Value::Bool(true)) => Applied::Taken,
        Ok(result) => Applied::NotTaken(match result.get("error").and_then(Value::as_str) {
            Some(why) => why.to_owned(),
            None => format!("the compositor answered {result}"),
        }),
        Err(failed) => Applied::NotTaken(failed.to_string()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::drive::file;
    use crate::state::{Options, Page};
    use crate::store::tests::Scratch;
    use crate::store::{Refused, Store};
    use minka_ipc::fake::{Fake, until};
    use serde_json::json;
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    thread_local! {
        /// How many links this thread has started, with a socket or with
        /// none: a window starts one, and a picture none.
        pub(crate) static STARTED: Cell<usize> = const { Cell::new(0) };
    }

    // The session these tests talk to is MinkaIPC's stand-in compositor
    // (`minka_ipc::fake::Fake`, which the other apps' tests use too): a
    // socket under the temporary directory, never a session's, that keeps
    // every request and answers each with what the test gave it.

    /// Where a session's socket is in the runtime directory `dir`: the name
    /// `IpcClient::socket_path` gives there to a process whose
    /// `WAYLAND_DISPLAY` is "test". For a path that is fixed before anything
    /// listens on it: a stand-in session then listens there with
    /// [`Fake::at`], and the directory stays the test's.
    pub(crate) fn socket_in(dir: &Scratch) -> PathBuf {
        let socket = dir.0.join("shojiwm-test.sock");
        // What a socket's address holds.
        assert!(socket.as_os_str().len() < 108, "{socket:?} is too long");
        socket
    }

    /// A session of this revision: the answers of the compositor's config.
    /// Its settings are an object with no cursor in it, as the compositor's
    /// `defaults()` is.
    pub(crate) fn session(revision: u32) -> impl Fn(&Value) -> Option<Value> + Send + 'static {
        move |request| match request["method"].as_str() {
            Some("minka.revision") => Some(json!({ "result": { "revision": revision } })),
            Some("settings.get") => Some(json!({ "result": { "displays": {} } })),
            Some("settings.apply") => Some(json!({ "result": { "ok": true } })),
            Some("debug.geometry") => Some(json!({ "result": { "outputs": {} } })),
            Some(other) => Some(json!({ "error": format!("unknown method: {other}") })),
            None => None,
        }
    }

    /// Whether no request of `link` is waiting for its answer.
    pub(crate) fn idle(link: &Link) -> bool {
        link.pending.borrow().is_empty()
    }

    /// Lets what has come from the socket's thread reach this one, until
    /// `done` says so. A test fails if that takes ten seconds.
    pub(crate) fn wait(what: &str, mut done: impl FnMut() -> bool) {
        until(what, || {
            anti_webui::core::channel::pump();
            done()
        });
    }

    /// A window's state over `store`, linked to the socket at `socket`.
    fn linked(store: Store, socket: Option<&Path>, no_apply: bool) -> (AppState, Rc<Link>) {
        let options = Options {
            no_apply,
            ..Options::default()
        };
        let state = AppState::new(Page::default(), store, &options);
        let link = start(state, socket.map(Path::to_owned));
        (state, link)
    }

    /// The same once the session has said its revision.
    fn greeted(server: &Fake, store: Store, no_apply: bool) -> (AppState, Rc<Link>) {
        let (state, link) = linked(store, Some(&server.socket), no_apply);
        wait("the session's revision", || {
            state.revision.get_untracked().is_some()
        });
        (state, link)
    }

    /// Asks for something that only reads and waits for its answer: every
    /// request made before it has reached the server by then, since they go
    /// down one connection in order.
    fn settle(server: &Fake, link: &Link) {
        let answered = Rc::new(Cell::new(false));
        let seen = answered.clone();
        link.request("debug.geometry", Value::Null, move |reply| {
            assert!(reply.is_ok(), "{reply:?}");
            seen.set(true);
        });
        wait("the answer to debug.geometry", || answered.get());
        assert_eq!(server.methods().last().unwrap(), "debug.geometry");
    }

    const SETTINGS: &str = r#"{
  "cursor": { "size": 24, "theme": "Sample" },
  "displays": { "DP-9": { "scale": 1.5, "kept": [1, 2] } },
  "unknown": { "to": "this window" }
}"#;

    #[test]
    fn a_session_as_new_as_needed_is_connected_and_not_stale() {
        let server = Fake::new("ipc-current", session(REVISION));
        let (state, link) = linked(Store::sample(), Some(&server.socket), false);
        // As the window opens: nothing is connected yet.
        assert!(!state.connected.get_untracked());
        assert_eq!(state.revision.get_untracked(), None);
        assert!(!state.stale.get());
        wait("the session's revision", || {
            state.revision.get_untracked().is_some()
        });
        assert!(state.connected.get_untracked());
        assert_eq!(state.revision.get_untracked(), Some(REVISION));
        assert!(!state.stale.get());
        // Both questions answered: the revision, as the QML words it but for
        // the `params` key, which MinkaIPC always sends and the compositor
        // reads as it does a missing one, then the settings.
        wait("the session's settings", || {
            link.pending.borrow().is_empty()
        });
        let received = server.received();
        assert_eq!(received.len(), 2, "{received:?}");
        assert_eq!((received[0].0, received[1].0), (1, 1));
        assert_eq!(
            received[0].1,
            json!({ "id": received[0].1["id"], "method": "minka.revision", "params": null })
        );
        assert_eq!(
            received[1].1,
            json!({ "id": received[1].1["id"], "method": "settings.get", "params": null })
        );
        assert!(received[0].1["id"].is_u64());
        // Its settings name no cursor.
        assert_eq!(state.session_theme.get_untracked(), SessionTheme::Unnamed);
        // Nothing is applied because a session connected.
        assert_eq!(state.applied.get_untracked(), Applied::NotYet);
    }

    /// What the window holds once a session answered `minka.revision` with
    /// `reply`: the revision, and whether the session is stale.
    fn after(name: &str, reply: Value) -> (Option<u32>, bool) {
        let server = Fake::new(name, move |request| {
            (request["method"] == "minka.revision").then(|| reply.clone())
        });
        let (state, _link) = greeted(&server, Store::sample(), false);
        assert!(state.connected.get_untracked());
        (state.revision.get_untracked(), state.stale.get())
    }

    #[test]
    fn a_session_below_the_required_revision_is_stale() {
        let below = MINIMUM_REVISION - 1;
        assert_eq!(
            after("ipc-below", json!({ "result": { "revision": below } })),
            (Some(below), true)
        );
        assert_eq!(
            after("ipc-first", json!({ "result": { "revision": 1 } })),
            (Some(1), true)
        );
    }

    #[test]
    fn a_session_that_does_not_know_the_question_is_stale() {
        // The compositor's own words for a method it does not have.
        assert_eq!(
            after(
                "ipc-unknown",
                json!({ "error": "unknown method: minka.revision" })
            ),
            (Some(0), true)
        );
        // Any other error, and an answer with no revision in it.
        assert_eq!(
            after("ipc-error", json!({ "error": { "code": 7 } })),
            (Some(0), true)
        );
        assert_eq!(after("ipc-bare", json!({})), (Some(0), true));
        assert_eq!(
            after("ipc-no-revision", json!({ "result": { "version": 9 } })),
            (Some(0), true)
        );
        assert_eq!(
            after("ipc-text", json!({ "result": { "revision": "5" } })),
            (Some(0), true)
        );
    }

    #[test]
    fn a_session_at_or_over_the_required_revision_is_not_stale() {
        assert_eq!(
            after(
                "ipc-at",
                json!({ "result": { "revision": MINIMUM_REVISION } })
            ),
            (Some(MINIMUM_REVISION), false)
        );
        let newer = REVISION + 1;
        assert_eq!(
            after("ipc-newer", json!({ "result": { "revision": newer } })),
            (Some(newer), false)
        );
        // A whole number written as a float is that number.
        assert_eq!(
            after("ipc-float", json!({ "result": { "revision": 5.0 } })),
            (Some(5), false)
        );
    }

    #[test]
    fn a_disconnect_forgets_what_is_waiting_and_a_new_connection_asks_again() {
        // Older than needed at first; after that as new as needed, as a new
        // session after an upgrade is. It never answers debug.geometry.
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let server = Fake::new("ipc-reconnect", move |request| {
            match request["method"].as_str() {
                Some("minka.revision") => {
                    let revision = match count.fetch_add(1, Ordering::SeqCst) {
                        0 => MINIMUM_REVISION - 1,
                        _ => REVISION,
                    };
                    Some(json!({ "result": { "revision": revision } }))
                }
                _ => None,
            }
        });
        let (state, link) = greeted(&server, Store::sample(), false);
        assert!(state.stale.get());

        // A request that gets no answer waits, as settings.get, asked on
        // connecting, does.
        let answers = Rc::new(Cell::new(0));
        let seen = answers.clone();
        link.request("debug.geometry", Value::Null, move |_| {
            seen.set(seen.get() + 1)
        });
        wait("the request to arrive", || server.received().len() == 3);
        assert_eq!(
            server.methods(),
            ["minka.revision", "settings.get", "debug.geometry"]
        );
        assert_eq!(link.pending.borrow().len(), 2);
        assert_eq!(Rc::strong_count(&answers), 2);

        // The session goes: offline, the revision with it, and what waited
        // is forgotten without being called. It stays away until this test
        // has looked.
        server.leave();
        wait("the disconnect", || !state.connected.get_untracked());
        assert_eq!(state.revision.get_untracked(), None);
        assert!(!state.stale.get());
        assert!(link.pending.borrow().is_empty());
        assert_eq!(answers.get(), 0);
        assert_eq!(Rc::strong_count(&answers), 1, "the callback was dropped");

        // While offline a request is answered at once and is not kept.
        let offline: Rc<RefCell<Option<Reply>>> = Rc::default();
        let seen = offline.clone();
        link.request("debug.geometry", Value::Null, move |reply| {
            *seen.borrow_mut() = Some(reply)
        });
        assert_eq!(*offline.borrow(), Some(Err(Failed::NotConnected)));
        assert!(link.pending.borrow().is_empty());

        // A session is there again. MinkaIPC finds it within a second of
        // its return, and the question is asked again on the new
        // connection, under an id that was not used.
        server.come_back();
        wait("the new connection's revision", || {
            state.revision.get_untracked().is_some()
        });
        assert!(state.connected.get_untracked());
        assert_eq!(state.revision.get_untracked(), Some(REVISION));
        assert!(!state.stale.get());
        let questions = server.asked("minka.revision");
        assert_eq!(questions.len(), 2, "{questions:?}");
        assert_eq!((questions[0].0, questions[1].0), (1, 2));
        assert!(questions[1].1["id"].as_u64() > questions[0].1["id"].as_u64());
        // What was asked while offline was not sent later.
        assert_eq!(server.asked("debug.geometry").len(), 1);
        assert_eq!(answers.get(), 0);
    }

    #[test]
    fn a_change_is_sent_once_as_the_whole_file() {
        let s = Scratch::new("ipc-apply-file");
        let path = s.file(SETTINGS);
        let server = Fake::new("ipc-apply", session(REVISION));
        let (state, link) = greeted(&server, Store::load(&path), false);
        // Nothing was applied by opening or by connecting.
        assert!(server.asked("settings.apply").is_empty());

        assert_eq!(
            state.edit(|store| store.set("cursor.size", json!(48))),
            Ok(())
        );
        wait("the compositor's answer", || {
            state.applied.get_untracked() != Applied::Sent
        });
        assert_eq!(state.applied.get_untracked(), Applied::Taken);
        settle(&server, &link);
        let applies = server.asked("settings.apply");
        assert_eq!(applies.len(), 1, "{applies:?}");
        // Its params are the file as it was saved: the whole of it, with
        // what this window does not know.
        let saved = file(&path);
        assert_eq!(applies[0].1["params"], saved);
        assert_eq!(saved["cursor"]["size"], json!(48));
        assert_eq!(saved["unknown"]["to"], json!("this window"));
        assert_eq!(saved["displays"]["DP-9"]["kept"], json!([1, 2]));
        assert_eq!(
            applies[0].1,
            json!({ "id": applies[0].1["id"], "method": "settings.apply", "params": saved })
        );

        // Several values in one write are one apply, and a change that
        // changes no value is sent too, as in the QML.
        state
            .edit(|store| {
                store.patch_many([("input.keyboard.layout", json!("us")), ("a", json!(1))])
            })
            .unwrap();
        state
            .edit(|store| store.set("cursor.size", json!(48)))
            .unwrap();
        settle(&server, &link);
        let applies = server.asked("settings.apply");
        assert_eq!(applies.len(), 3, "{applies:?}");
        assert_eq!(applies[2].1["params"], file(&path));
        assert_eq!(applies[1].1["params"]["input"]["keyboard"]["layout"], "us");
        assert_eq!(state.applied.get_untracked(), Applied::Taken);
    }

    /// A session of this revision that runs with `settings`, which it gives
    /// for `settings.get`.
    fn session_with(
        revision: u32,
        settings: Value,
    ) -> impl Fn(&Value) -> Option<Value> + Send + 'static {
        let rest = session(revision);
        move |request| match request["method"].as_str() {
            Some("settings.get") => Some(json!({ "result": settings })),
            _ => rest(request),
        }
    }

    /// The settings a missing file is seeded with by a session that runs
    /// with a pointer speed of 0.7 and the UK layout, as its first change,
    /// `input.naturalScroll` turned on, writes them.
    fn seeded_by_the_session() -> Value {
        json!({
            "cursor": { "size": 24, "theme": "Adwaita" },
            "input": {
                "accelProfile": "adaptive",
                "keyboard": { "layout": "gb", "variant": "" },
                "naturalScroll": true,
                "pointerAccel": 0.7,
                "touchpad": {
                    "disableWhileTyping": false,
                    "naturalScroll": false,
                    "scrollFactor": 1,
                    "scrollMethod": "twoFinger",
                    "tapToClick": true
                }
            },
            "shell": { "layout": "auto" },
            "workspaces": { "enabled": true }
        })
    }

    /// What a session gives: the compositor's defaults (its shared.rs,
    /// `defaults()`) with a pointer speed and a layout of its own.
    fn the_sessions() -> Value {
        json!({
            "input": {
                "pointerAccel": 0.7,
                "accelProfile": "adaptive",
                "naturalScroll": false,
                "touchpad": {
                    "naturalScroll": false,
                    "tapToClick": true,
                    "scrollMethod": "twoFinger",
                    "scrollFactor": 1,
                    "disableWhileTyping": false
                },
                "keyboard": { "layout": "gb", "variant": "" }
            },
            "displays": {}
        })
    }

    /// Waits until the store shows the session's pointer speed.
    fn wait_for_the_seed(state: AppState) {
        wait("the session's settings", || {
            state.read(|store| store.get("input.pointerAccel") == Some(&json!(0.7)))
        });
    }

    #[test]
    fn a_missing_file_starts_from_the_sessions_settings_and_its_first_change_writes_them() {
        let s = Scratch::new("ipc-missing-file");
        let path = s.0.join("minka-settings.json");
        let server = Fake::new("ipc-missing", session_with(REVISION, the_sessions()));
        let (state, link) = greeted(&server, Store::load(&path), false);
        wait_for_the_seed(state);
        assert_eq!(server.methods(), ["minka.revision", "settings.get"]);
        assert_eq!(server.asked("settings.get")[0].1["params"], Value::Null);
        // Seeding wrote nothing and applied nothing.
        assert!(!path.exists());
        assert_eq!(state.applied.get_untracked(), Applied::NotYet);
        assert_eq!(
            state.read(|store| store.get("input.keyboard.layout").cloned()),
            Some(json!("gb"))
        );
        // The first change writes the seeded keys with it, in one write,
        // and that is what is applied, once.
        state
            .edit(|store| store.set("input.naturalScroll", json!(true)))
            .unwrap();
        settle(&server, &link);
        assert_eq!(file(&path), seeded_by_the_session());
        let applies = server.asked("settings.apply");
        assert_eq!(applies.len(), 1);
        assert_eq!(applies[0].1["params"], file(&path));
        assert!(applies[0].1["params"].get("displays").is_none());
    }

    /// The wallpaper is seeded from the session, and from nothing else: a
    /// session that runs with one has it in the first write and the first
    /// apply, and one that does not (the test above) has none in either.
    #[test]
    fn a_missing_file_takes_the_sessions_wallpaper_and_no_other() {
        let s = Scratch::new("ipc-seed-wallpaper");
        let path = s.0.join("minka-settings.json");
        let mut theirs = the_sessions();
        theirs["shell"] = json!({ "wallpaper": "/w.png" });
        let server = Fake::new("ipc-seed-wallpaper", session_with(REVISION, theirs));
        let (state, link) = greeted(&server, Store::load(&path), false);
        wait_for_the_seed(state);
        state
            .edit(|store| store.set("input.naturalScroll", json!(true)))
            .unwrap();
        settle(&server, &link);
        let mut wanted = seeded_by_the_session();
        wanted["shell"]["wallpaper"] = json!("/w.png");
        assert_eq!(file(&path), wanted);
        let applies = server.asked("settings.apply");
        assert_eq!(applies.len(), 1);
        assert_eq!(applies[0].1["params"], wanted);
    }

    #[test]
    fn a_file_that_is_there_is_asked_for_but_never_seeded_from_the_session() {
        let s = Scratch::new("ipc-present-file");
        let path = s.file(SETTINGS);
        let mut theirs = the_sessions();
        theirs["cursor"] = json!({ "theme": "Theirs", "size": 32 });
        let server = Fake::new("ipc-present", session_with(REVISION, theirs));
        let (state, link) = greeted(&server, Store::load(&path), false);
        settle(&server, &link);
        assert_eq!(
            server.methods(),
            ["minka.revision", "settings.get", "debug.geometry"]
        );
        assert_eq!(state.read(|store| store.get("input").cloned()), None);
        assert_eq!(
            state.read(|store| store.get("cursor").cloned()),
            Some(json!({ "size": 24, "theme": "Sample" }))
        );
        // What it said of its cursor is kept all the same.
        assert_eq!(
            state.session_theme.get_untracked(),
            SessionTheme::Named("Theirs".into())
        );
    }

    /// The cursor the session runs: from its settings on connecting, then
    /// from each apply it takes that names a cursor it takes; nothing on an
    /// apply it does not take or that names none, and nothing once lost.
    #[test]
    fn the_sessions_cursor_is_kept_from_its_settings_and_the_applies_it_takes() {
        let s = Scratch::new("ipc-cursor-file");
        let path = s.file(SETTINGS);
        let mut theirs = the_sessions();
        theirs["cursor"] = json!({ "theme": "breeze_cursors", "size": 48 });
        let refuse = Arc::new(AtomicBool::new(false));
        let refusing = refuse.clone();
        let rest = session_with(REVISION, theirs);
        let server = Fake::new("ipc-cursor", move |request| {
            if request["method"] == "settings.apply" && refusing.load(Ordering::SeqCst) {
                return Some(json!({ "result": { "ok": false, "error": "no" } }));
            }
            rest(request)
        });
        let (state, link) = greeted(&server, Store::load(&path), false);
        let named = |theme: &str| SessionTheme::Named(theme.into());
        wait("the session's cursor", || {
            state.session_theme.get_untracked() == named("breeze_cursors")
        });
        let applied = |state: AppState| {
            wait("the compositor's answer", || {
                state.applied.get_untracked() != Applied::Sent
            });
        };
        // Taken, with a theme: it runs that one.
        state
            .edit(|store| store.set("cursor.theme", json!(" Adwaita ")))
            .unwrap();
        applied(state);
        assert_eq!(state.session_theme.get_untracked(), named("Adwaita"));
        // Taken, with a theme it does not take: it keeps the one it had.
        for (key, value) in [("cursor.theme", json!("")), ("cursor.size", json!(0))] {
            state
                .edit(|store| store.patch_many([("cursor.theme", json!("X")), (key, value)]))
                .unwrap();
            applied(state);
            assert_eq!(state.applied.get_untracked(), Applied::Taken);
            assert_eq!(state.session_theme.get_untracked(), named("Adwaita"));
        }
        // Not taken: the same.
        refuse.store(true, Ordering::SeqCst);
        state
            .edit(|store| {
                store.patch_many([("cursor.theme", json!("Y")), ("cursor.size", json!(24))])
            })
            .unwrap();
        applied(state);
        assert_eq!(
            state.applied.get_untracked(),
            Applied::NotTaken("no".into())
        );
        assert_eq!(state.session_theme.get_untracked(), named("Adwaita"));
        settle(&server, &link);
        // The session goes: unknown.
        server.leave();
        wait("the disconnect", || !state.connected.get_untracked());
        assert_eq!(state.session_theme.get_untracked(), SessionTheme::Unknown);
        // A new one says again.
        server.come_back();
        wait("the new session's cursor", || {
            state.session_theme.get_untracked() == named("breeze_cursors")
        });
    }

    /// An apply that is taken says which cursor the session runs even when
    /// another apply has gone since (spec 9.4): the session ran it, and the
    /// next one, which names no theme it takes, kept it. Both applies are
    /// sent before either answer is handled, which only `wait` and `settle`
    /// do on this thread, so the first answer always finds a second apply
    /// (slice 9 review, 29/11/2026).
    #[test]
    fn a_taken_apply_that_is_not_the_last_still_says_the_sessions_cursor() {
        let s = Scratch::new("ipc-cursor-order-file");
        let path = s.file(SETTINGS);
        let mut theirs = the_sessions();
        theirs["cursor"] = json!({ "theme": "breeze_cursors", "size": 48 });
        let server = Fake::new("ipc-cursor-order", session_with(REVISION, theirs));
        let (state, link) = greeted(&server, Store::load(&path), false);
        let named = |theme: &str| SessionTheme::Named(theme.into());
        wait("the session's cursor", || {
            state.session_theme.get_untracked() == named("breeze_cursors")
        });
        state
            .edit(|store| store.set("cursor.theme", json!("X")))
            .unwrap();
        state
            .edit(|store| store.set("cursor.theme", json!("")))
            .unwrap();
        settle(&server, &link);
        let applies = server
            .methods()
            .iter()
            .filter(|m| *m == "settings.apply")
            .count();
        assert_eq!(applies, 2);
        assert_eq!(state.applied.get_untracked(), Applied::Taken);
        assert_eq!(state.session_theme.get_untracked(), named("X"));
    }

    #[test]
    fn no_apply_takes_the_sessions_cursor_from_its_settings_only() {
        let s = Scratch::new("ipc-cursor-no-apply-file");
        let path = s.file(SETTINGS);
        let mut theirs = the_sessions();
        theirs["cursor"] = json!({ "theme": "breeze_cursors" });
        let server = Fake::new("ipc-cursor-no-apply", session_with(REVISION, theirs));
        let (state, link) = greeted(&server, Store::load(&path), true);
        let named = |theme: &str| SessionTheme::Named(theme.into());
        wait("the session's cursor", || {
            state.session_theme.get_untracked() == named("breeze_cursors")
        });
        state
            .edit(|store| store.set("cursor.theme", json!("Adwaita")))
            .unwrap();
        assert_eq!(
            state.applied.get_untracked(),
            Applied::NotTaken(Failed::Withheld.to_string())
        );
        settle(&server, &link);
        assert_eq!(state.session_theme.get_untracked(), named("breeze_cursors"));
        assert!(server.methods().iter().all(|m| m != "settings.apply"));
    }

    #[test]
    fn a_session_that_gives_no_settings_leaves_the_defaults() {
        for (name, answer) in [
            (
                "ipc-seed-error",
                json!({ "error": "unknown method: settings.get" }),
            ),
            ("ipc-seed-list", json!({ "result": [] })),
            ("ipc-seed-null", json!({ "result": null })),
        ] {
            let s = Scratch::new(&format!("{name}-file"));
            let path = s.0.join("minka-settings.json");
            let theirs = answer.clone();
            let rest = session(REVISION);
            let server = Fake::new(name, move |request| match request["method"].as_str() {
                Some("settings.get") => Some(theirs.clone()),
                _ => rest(request),
            });
            let (state, link) = greeted(&server, Store::load(&path), false);
            settle(&server, &link);
            assert_eq!(
                server.methods(),
                ["minka.revision", "settings.get", "debug.geometry"],
                "{answer}"
            );
            assert_eq!(
                state.read(|store| store.get("input.pointerAccel").cloned()),
                Some(json!(0.4)),
                "{answer}"
            );
            state
                .edit(|store| store.set("input.touchpad.tapToClick", json!(false)))
                .unwrap();
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                crate::store::tests::SEEDED_TAP_OFF,
                "{answer}"
            );
        }
    }

    #[test]
    fn an_answer_that_comes_after_the_first_change_changes_nothing() {
        let rest = session(REVISION);
        let server = Fake::new("ipc-seed-late", move |request| {
            match request["method"].as_str() {
                // Left unanswered, to be answered by hand.
                Some("settings.get") => None,
                _ => rest(request),
            }
        });
        let s = Scratch::new("ipc-seed-late-file");
        let path = s.0.join("minka-settings.json");
        let (state, link) = greeted(&server, Store::load(&path), false);
        wait("the question", || server.asked("settings.get").len() == 1);
        state
            .edit(|store| store.set("input.touchpad.tapToClick", json!(false)))
            .unwrap();
        let written = std::fs::read(&path).unwrap();
        assert_eq!(written, crate::store::tests::SEEDED_TAP_OFF.as_bytes());
        let held = state.read(|store| store.value().clone());
        // The apply's answer first: the line said below then comes after it
        // on the socket, as the late answer it stands for does.
        wait("the apply's answer", || {
            state.applied.get_untracked() != Applied::Sent
        });
        let id = server.asked("settings.get")[0].1["id"].clone();
        server.say(json!({ "id": id, "result": the_sessions() }));
        settle(&server, &link);
        assert!(link.pending.borrow().is_empty(), "the answer was taken");
        assert_eq!(state.read(|store| store.value().clone()), held);
        assert_eq!(std::fs::read(&path).unwrap(), written);
    }

    #[test]
    fn no_apply_still_asks_for_the_settings_and_seeds_from_them() {
        let s = Scratch::new("ipc-seed-no-apply-file");
        let path = s.0.join("minka-settings.json");
        let server = Fake::new("ipc-seed-no-apply", session_with(REVISION, the_sessions()));
        let (state, link) = greeted(&server, Store::load(&path), true);
        wait_for_the_seed(state);
        state
            .edit(|store| store.set("input.naturalScroll", json!(true)))
            .unwrap();
        assert_eq!(file(&path), seeded_by_the_session());
        assert_eq!(
            state.applied.get_untracked(),
            Applied::NotTaken(Failed::Withheld.to_string())
        );
        settle(&server, &link);
        assert_eq!(
            server.methods(),
            ["minka.revision", "settings.get", "debug.geometry"]
        );
    }

    #[test]
    fn offline_a_missing_file_starts_from_the_defaults() {
        let s = Scratch::new("ipc-seed-offline");
        let path = s.0.join("minka-settings.json");
        let (state, _link) = linked(Store::load(&path), None, false);
        anti_webui::core::channel::pump();
        assert_eq!(
            state.read(|store| store.get("input.pointerAccel").cloned()),
            Some(json!(0.4))
        );
        assert!(!path.exists());
        state
            .edit(|store| store.set("input.touchpad.tapToClick", json!(false)))
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            crate::store::tests::SEEDED_TAP_OFF
        );
    }

    #[test]
    fn no_apply_sends_nothing_that_changes_the_compositor() {
        let s = Scratch::new("ipc-no-apply-file");
        let path = s.file(SETTINGS);
        let server = Fake::new("ipc-no-apply", session(REVISION));
        // The question that only reads is still asked.
        let (state, link) = greeted(&server, Store::load(&path), true);
        assert_eq!(state.revision.get_untracked(), Some(REVISION));

        // The change is made and saved, in the file that was named.
        assert_eq!(
            state.edit(|store| store.set("cursor.size", json!(48))),
            Ok(())
        );
        assert_eq!(file(&path)["cursor"]["size"], json!(48));
        assert_eq!(
            state.applied.get_untracked(),
            Applied::NotTaken(Failed::Withheld.to_string())
        );
        // Nor does anything else that is not known to only read go out.
        for method in ["settings.apply", "workspaces.switch", "settings.reload", ""] {
            let reply: Rc<RefCell<Option<Reply>>> = Rc::default();
            let seen = reply.clone();
            link.request(method, json!({}), move |reply| {
                *seen.borrow_mut() = Some(reply)
            });
            assert_eq!(*reply.borrow(), Some(Err(Failed::Withheld)), "{method:?}");
        }
        settle(&server, &link);
        assert!(link.pending.borrow().is_empty());
        assert_eq!(
            server.methods(),
            ["minka.revision", "settings.get", "debug.geometry"]
        );
        // The four that read do.
        for method in READS {
            link.request(method, Value::Null, |_| {});
        }
        settle(&server, &link);
        assert_eq!(
            server.methods(),
            [
                "minka.revision",
                "settings.get",
                "debug.geometry",
                "minka.revision",
                "debug.geometry",
                "settings.get",
                "outputs.get",
                "debug.geometry"
            ]
        );
    }

    #[test]
    fn a_change_that_could_not_be_saved_is_not_sent() {
        let s = Scratch::new("ipc-failed-save-file");
        let path = s.file(SETTINGS);
        let server = Fake::new("ipc-failed-save", session(REVISION));
        let (state, link) = greeted(&server, Store::load(&path), false);
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o500)).unwrap();
        let refused = state.edit(|store| store.set("cursor.size", json!(48)));
        assert!(matches!(refused, Err(Refused::NotSaved(_))), "{refused:?}");
        settle(&server, &link);
        assert_eq!(
            server.methods(),
            ["minka.revision", "settings.get", "debug.geometry"]
        );
        assert_eq!(state.applied.get_untracked(), Applied::NotYet);
        assert_eq!(file(&path)["cursor"]["size"], json!(24));

        // Nor is a change a read-only store refuses.
        let bad = Scratch::new("ipc-read-only-file");
        let (other, _) = linked(Store::load(bad.file("{ not settings")), None, false);
        assert_eq!(
            other.edit(|store| store.set("cursor.size", json!(48))),
            Err(Refused::ReadOnly)
        );
        assert_eq!(other.applied.get_untracked(), Applied::NotYet);

        // Once a save works again the change goes out, once.
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o700)).unwrap();
        state
            .edit(|store| store.set("cursor.size", json!(48)))
            .unwrap();
        settle(&server, &link);
        let applies = server.asked("settings.apply");
        assert_eq!(applies.len(), 1);
        assert_eq!(applies[0].1["params"], file(&path));
    }

    #[test]
    fn with_no_socket_the_window_is_offline_and_changes_are_saved_only() {
        // What the command line hands on when XDG_RUNTIME_DIR or
        // WAYLAND_DISPLAY is not set.
        let s = Scratch::new("ipc-no-socket");
        let path = s.file(SETTINGS);
        let (state, link) = linked(Store::load(&path), None, false);
        anti_webui::core::channel::pump();
        assert!(!state.connected.get_untracked());
        assert_eq!(state.revision.get_untracked(), None);
        assert!(!state.stale.get());
        // A change is saved, and kept as not taken, in the QML's words.
        assert_eq!(
            state.edit(|store| store.set("cursor.size", json!(48))),
            Ok(())
        );
        assert_eq!(file(&path)["cursor"]["size"], json!(48));
        assert_eq!(
            state.applied.get_untracked(),
            Applied::NotTaken("not connected to ShojiWM".into())
        );
        // A request is answered at once.
        let reply: Rc<RefCell<Option<Reply>>> = Rc::default();
        let seen = reply.clone();
        link.request("minka.revision", Value::Null, move |reply| {
            *seen.borrow_mut() = Some(reply)
        });
        assert_eq!(*reply.borrow(), Some(Err(Failed::NotConnected)));
        assert!(link.pending.borrow().is_empty());
    }

    #[test]
    fn a_session_that_starts_later_is_found() {
        // A socket path nothing listens on yet: offline, and no error.
        let dir = Scratch::new("ipc-later");
        let socket = socket_in(&dir);
        let (state, link) = linked(Store::sample(), Some(&socket), false);
        anti_webui::core::channel::pump();
        assert!(!state.connected.get_untracked());
        state
            .edit(|store| store.set("cursor.size", json!(48)))
            .unwrap();
        assert_eq!(
            state.applied.get_untracked(),
            Applied::NotTaken("not connected to ShojiWM".into())
        );
        // The session starts. MinkaIPC tries once a second.
        let server = Fake::at(socket, session(REVISION));
        wait("the session's revision", || {
            state.revision.get_untracked().is_some()
        });
        assert!(state.connected.get_untracked());
        assert!(!state.stale.get());
        // The change made while offline is not sent on connecting.
        settle(&server, &link);
        assert_eq!(
            server.methods(),
            ["minka.revision", "settings.get", "debug.geometry"]
        );
    }

    #[test]
    fn what_the_compositor_says_of_the_settings_is_kept() {
        // It does not take them, in a result and then in an error; then it
        // says nothing at all.
        let nth = Arc::new(AtomicUsize::new(0));
        let count = nth.clone();
        let server = Fake::new("ipc-not-taken", move |request| {
            match request["method"].as_str() {
                Some("settings.apply") => match count.fetch_add(1, Ordering::SeqCst) {
                    0 => Some(
                        json!({ "result": { "ok": false, "error": "expected a settings object" } }),
                    ),
                    1 => Some(json!({ "error": "unknown method: settings.apply" })),
                    2 => Some(json!({ "result": { "ok": 1 } })),
                    _ => None,
                },
                _ => session(REVISION)(request),
            }
        });
        let (state, _link) = greeted(&server, Store::sample(), false);
        let change = |size: u32| {
            state
                .edit(|store| store.set("cursor.size", json!(size)))
                .unwrap();
            assert_eq!(state.applied.get_untracked(), Applied::Sent);
        };
        for (size, said) in [
            (32, "expected a settings object"),
            (48, "unknown method: settings.apply"),
            (64, "the compositor answered {\"ok\":1}"),
        ] {
            change(size);
            wait("the compositor's answer", || {
                state.applied.get_untracked() != Applied::Sent
            });
            assert_eq!(
                state.applied.get_untracked(),
                Applied::NotTaken(said.into())
            );
        }
        // No answer, and the session goes: not taken.
        change(96);
        wait("the apply to arrive", || {
            server.asked("settings.apply").len() == 4
        });
        assert_eq!(state.applied.get_untracked(), Applied::Sent);
        // It stays away, so the window is offline whenever this looks.
        server.leave();
        wait("the disconnect", || !state.connected.get_untracked());
        assert_eq!(
            state.applied.get_untracked(),
            Applied::NotTaken("the session went away before it answered".into())
        );
    }

    #[test]
    fn only_the_last_apply_says_what_became_of_the_settings() {
        // The first apply is answered only once the second has come, and
        // refused; the second is taken.
        let held: Arc<Mutex<Option<Value>>> = Arc::default();
        let keep = held.clone();
        let server = Fake::new("ipc-last-apply", move |request| {
            match request["method"].as_str() {
                Some("settings.apply") => {
                    let mut held = keep.lock().unwrap();
                    if held.is_none() {
                        *held = Some(request["id"].clone());
                        None
                    } else {
                        Some(json!({ "result": { "ok": true } }))
                    }
                }
                _ => session(REVISION)(request),
            }
        });
        let (state, link) = greeted(&server, Store::sample(), false);
        for size in [32, 48] {
            state
                .edit(|store| store.set("cursor.size", json!(size)))
                .unwrap();
        }
        wait("the second apply's answer", || {
            state.applied.get_untracked() == Applied::Taken
        });
        // The late answer to the first changes nothing.
        let first = held.lock().unwrap().clone().unwrap();
        server.say(json!({ "id": first, "result": { "ok": false, "error": "late" } }));
        settle(&server, &link);
        assert_eq!(state.applied.get_untracked(), Applied::Taken);
        assert!(link.pending.borrow().is_empty());
    }

    #[test]
    fn a_line_that_answers_nothing_asked_changes_nothing() {
        let server = Fake::new("ipc-other-lines", session(REVISION));
        let (state, link) = greeted(&server, Store::sample(), false);
        // settings.get answered too, so every line this test says comes
        // after both of the session's answers.
        wait("the session's settings", || {
            link.pending.borrow().is_empty()
        });
        // A broadcast, as every client is sent; a broadcast that looks like
        // an answer; a reply to an id that was never used; a second reply to
        // the question already answered; a line that is not JSON.
        let asked = server.received()[0].1["id"].clone();
        server.say(json!({ "event": "workspaces.changed", "payload": { "revision": 1 } }));
        server.say(json!({ "event": "minka.revision", "id": asked, "result": { "revision": 1 } }));
        server.say(json!({ "id": 9_999, "result": { "revision": 1 } }));
        server.say(json!({ "id": asked, "result": { "revision": 1 } }));
        server.say("neither JSON nor an answer");
        settle(&server, &link);
        assert!(state.connected.get_untracked());
        assert_eq!(state.revision.get_untracked(), Some(REVISION));
        assert!(!state.stale.get());
        assert_eq!(state.applied.get_untracked(), Applied::NotYet);
        assert!(link.pending.borrow().is_empty());
    }

    #[test]
    fn why_a_request_failed_reads_as_a_sentence() {
        assert_eq!(Failed::NotConnected.to_string(), "not connected to ShojiWM");
        assert_eq!(
            Failed::Refused(json!("unknown method: x")).to_string(),
            "unknown method: x"
        );
        assert_eq!(
            Failed::Refused(json!({ "code": 7 })).to_string(),
            "{\"code\":7}"
        );
        assert!(
            Failed::Withheld
                .to_string()
                .starts_with("--no-apply is given")
        );
        assert_eq!(
            READS,
            [
                "minka.revision",
                "debug.geometry",
                "settings.get",
                "outputs.get"
            ]
        );
    }
}
