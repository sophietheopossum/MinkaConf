//! One MinkaConf window in a session, and that window brought to the front
//! when MinkaConf is started again.
//!
//! Two windows would each write the whole settings file over the other's
//! changes, which the QML allowed. So the window claims
//! `$XDG_RUNTIME_DIR/minkaconf.lock` (`minka_instance`) before it reads
//! anything, as MinkaMon and MinkaSyu's window claim theirs. Only the
//! window claims: a picture (`--shot`), the help and a usage error end
//! before it (`cli::run_as`), so they run beside an open window and are
//! never turned away.
//!
//! A launch that finds the lock held ends at once with status 0 and one
//! note ([`already_open`]). The window that holds the lock hears it
//! (`Event::TurnedAway`) and raises itself ([`raise_on_launch`]): a Wayland
//! client cannot activate its own window, so it asks the compositor, which
//! `minka_ipc::raise` does. That is `workspaces.get`, then
//! `windows.activate` for the window whose app id is `frame::APP_ID`,
//! unless that window is in front already (focused, not minimised, on the
//! workspace that is shown, and not a tile), which an activate would
//! minimise.
//!
//! The claim is held while the window is open, not while the process runs.
//! When the window has closed, the process may still wait for the job of
//! the default apps page that ran when it closed
//! (`pages::defaults::finish`): a pick's `xdg-mime default`, then the
//! `xdg-mime query` runs that read what is set. That job has no time limit,
//! and the process has no window to raise by then. So the claim is given
//! up first (`cli::run_as`, `minka_instance::Lock::give_up`): a launch in
//! that time opens a window of its own and no longer ends having shown
//! nothing, and an xdg-mime that hangs no longer keeps MinkaConf from
//! opening until the old process is killed. The process that waits has no
//! window and no store left: it writes no settings, applies nothing to the
//! session and starts no `xdg-mime default`. The picks that had not started
//! when its window closed are dropped, each said in its log (Sophie's
//! decision, 4/12/2026): made beside the new window, one could land after
//! a newer pick made there. What is left beside the new window is the one
//! job that was running already. Its set can change `mimeapps.list` under
//! the new window, whose default apps page shows what it read when it was
//! first shown, and a pick made in the new window while that set runs is a
//! second `xdg-mime default` at once, which the page otherwise never starts
//! (both write `mimeapps.list.new`). And for a launch that was turned away
//! just before the claim was given up it still asks the compositor for a
//! MinkaConf window to raise, which is then the new one or none.
//!
//! `--no-apply` does not hold a raise back. It keeps settings and display
//! changes from the session; a raise changes neither, and without it a
//! second launch beside a window opened with `--no-apply` would show
//! nothing at all. The raise goes on a connection of its own, so the
//! link's rule (`ipc::READS`) is as it was.

use crate::frame;
use crate::state::Options;
use minka_instance::{Claim, Instance};
use minka_ipc::RequestError;
use minka_ipc::raise::{self, Raise};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The lock's name: `$XDG_RUNTIME_DIR/minkaconf.lock`.
pub const NAME: &str = "minkaconf";

/// Claims the lock for this process, which is then the one MinkaConf of
/// the session, or learns that another holds it.
pub fn claim() -> Claim {
    minka_instance::claim(NAME)
}

/// How long one raise may take, both requests together. The compositor
/// answers in a few milliseconds; this is for one that is stalled, as the
/// 2 s MinkaSyu gives each of its reads is.
const RAISE_WAIT: Duration = Duration::from_secs(2);

/// What a launch says when a MinkaConf is already open, and it ends: the
/// options it was given, if any, were not used, since the open window
/// keeps the ones it was started with.
pub fn already_open(options: &Options) -> String {
    let given: Vec<&str> = [
        ("--settings", options.settings.is_some()),
        ("--no-apply", options.no_apply),
        ("--geometry", options.geometry.is_some()),
    ]
    .into_iter()
    .filter_map(|(flag, given)| given.then_some(flag))
    .collect();
    let unused = match given.as_slice() {
        [] => String::new(),
        [one] => format!("; {one} was not used"),
        [rest @ .., last] => format!("; {} and {last} were not used", rest.join(", ")),
    };
    format!("a MinkaConf is already open and raises its window, so this launch ends{unused}")
}

/// Raises this window for every launch that is turned away from now on,
/// until the claim is given up. `held` is the claim, and `socket` the
/// session's IPC socket. Each raise waits for the compositor, so they are
/// made on a thread of their own, one after another
/// (`Instance::on_turned_away`).
///
/// With no socket there is no session to ask and nothing is started; the
/// lock is held all the same. A claim that runs unguarded has no events.
/// A request is not for MinkaConf: dropping it closes its connection.
pub fn raise_on_launch(held: Instance, socket: Option<PathBuf>) {
    let Some(socket) = socket else {
        return;
    };
    let spawned = held.on_turned_away("minkaconf-raise", move || {
        if let Some(why) = trouble(&raise_window(&socket)) {
            minka_note::note!("minkaconf: {why}");
        }
    });
    if let Err(e) = spawned {
        minka_note::note!("minkaconf: a second launch will not raise this window: {e}");
    }
}

/// One raise: asks the compositor on `socket` for its windows and, unless
/// this window is in front already, to activate it.
fn raise_window(socket: &Path) -> Result<Raise, RequestError> {
    raise::raise_at(socket, raise::app_id(frame::APP_ID), RAISE_WAIT)
}

/// What the log says of a raise that did not bring the window to the
/// front; `None` for one that did, or had no need to.
fn trouble(raised: &Result<Raise, RequestError>) -> Option<String> {
    raise::trouble(raised, &format!("app id {}", frame::APP_ID))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli;
    use crate::ipc::tests::{socket_in, wait};
    use crate::store::Store;
    use crate::store::tests::Scratch;
    use minka_ipc::fake::Fake;
    use serde_json::{Value, json};
    use std::cell::Cell;
    use std::ffi::OsString;
    use std::io::{BufRead, BufReader, Lines, Read};
    use std::os::unix::fs::FileTypeExt;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    /// In place of the window: a test that reaches it has failed.
    fn no_window(_: Store, _: Options, _: Option<PathBuf>, _: frame::Places) -> Result<(), String> {
        panic!("a window would have opened")
    }

    /// In place of the wait, once the window has closed, for the xdg-mime
    /// that still ran: none did.
    fn no_wait() {}

    #[test]
    fn a_launch_that_is_turned_away_says_so_and_which_options_it_did_not_use() {
        assert_eq!(
            already_open(&Options::default()),
            "a MinkaConf is already open and raises its window, so this launch ends"
        );
        let said = |settings: bool, no_apply, geometry: bool| {
            already_open(&Options {
                settings: settings.then(|| "s.json".into()),
                no_apply,
                geometry: geometry.then(|| "o.json".into()),
            })
        };
        assert!(said(false, true, false).ends_with("launch ends; --no-apply was not used"));
        assert!(said(true, false, false).ends_with("launch ends; --settings was not used"));
        assert!(
            said(true, true, false)
                .ends_with("launch ends; --settings and --no-apply were not used")
        );
        assert!(
            said(true, true, true)
                .ends_with("launch ends; --settings, --no-apply and --geometry were not used")
        );
    }

    #[test]
    fn a_launch_that_finds_minkaconf_open_ends_with_status_0_and_opens_nothing() {
        // Before it reads a settings file: the one named here is never made.
        let s = Scratch::new("instance-duplicate");
        let named = s.0.join("s.json");
        let with_options = ["--settings", named.to_str().unwrap(), "--no-apply"];
        for list in [&[][..], &with_options[..]] {
            assert_eq!(
                cli::run_as(&args(list), || Claim::Duplicate, no_window, no_wait),
                0,
                "{list:?}"
            );
        }
        assert!(!named.exists());
    }

    #[test]
    fn a_picture_the_help_and_a_usage_error_never_claim() {
        let s = Scratch::new("instance-shot");
        let png = s.0.join("input.png");
        let claims = Cell::new(0);
        let claim = || {
            claims.set(claims.get() + 1);
            Claim::Duplicate
        };
        let shot = ["--shot", "input", png.to_str().unwrap()];
        assert_eq!(cli::run_as(&args(&shot), claim, no_window, no_wait), 0);
        assert!(png.is_file());
        assert_eq!(
            cli::run_as(&args(&["--help"]), claim, no_window, no_wait),
            0
        );
        assert_eq!(
            cli::run_as(&args(&["--no-aply"]), claim, no_window, no_wait),
            2
        );
        assert_eq!(claims.get(), 0);
        // The window is what claims, once.
        assert_eq!(cli::run_as(&[], claim, no_window, no_wait), 0);
        assert_eq!(claims.get(), 1);
    }

    /// A session with a MinkaConf window, focused or not, beside another
    /// app's, which is focused when MinkaConf's is not.
    fn session(focused: bool) -> impl Fn(&Value) -> Option<Value> + Send + 'static {
        move |request| match request["method"].as_str() {
            Some("workspaces.get") => Some(json!({ "result": {
                "currentMonitor": "eDP-1",
                "monitors": [{ "name": "eDP-1", "workspaces": [{ "index": 1, "windows": [
                    { "id": "w1", "appId": "firefox", "title": "Mozilla Firefox",
                      "focused": !focused, "minimized": false },
                    { "id": "w7", "appId": frame::APP_ID, "title": frame::TITLE,
                      "focused": focused, "minimized": false },
                ] }] }],
            } })),
            // A command's answer has no result.
            Some("windows.activate") => Some(json!({})),
            _ => Some(json!({ "error": "unknown method" })),
        }
    }

    /// What a raise sends: both requests on one connection, the second for
    /// MinkaConf's window.
    fn assert_raised(received: &[(usize, Value)], connection: usize) {
        assert_eq!(received.len(), 2, "{received:?}");
        assert_eq!((received[0].0, received[1].0), (connection, connection));
        assert_eq!(
            received[0].1,
            json!({ "id": 1, "method": "workspaces.get", "params": {} })
        );
        assert_eq!(
            received[1].1,
            json!({ "id": 2, "method": "windows.activate", "params": { "windowId": "w7" } })
        );
    }

    #[test]
    fn the_window_is_found_by_its_app_id_and_activated() {
        let server = Fake::new("instance-raise", session(false));
        let raised = raise_window(&server.socket);
        assert_eq!(raised.as_ref().unwrap(), &Raise::Activate("w7".into()));
        assert_eq!(trouble(&raised), None);
        assert_raised(&server.received(), 1);
    }

    #[test]
    fn a_window_in_front_is_asked_about_and_left_alone() {
        let server = Fake::new("instance-front", session(true));
        let raised = raise_window(&server.socket);
        assert_eq!(raised.as_ref().unwrap(), &Raise::InFront);
        assert_eq!(trouble(&raised), None);
        assert_eq!(server.methods(), ["workspaces.get"]);
    }

    #[test]
    fn with_no_compositor_or_no_window_nothing_is_raised_and_the_log_says_why() {
        // No compositor listens on the socket.
        let s = Scratch::new("instance-none");
        let raised = raise_window(&s.0.join("shojiwm-test.sock"));
        assert!(matches!(raised, Err(RequestError::Io(_))), "{raised:?}");
        assert!(
            trouble(&raised)
                .unwrap()
                .starts_with("started again, and this window could not be raised: ")
        );
        // One does, and has no window of this app id.
        let server = Fake::new("instance-absent", |request| {
            (request["method"] == "workspaces.get").then(|| json!({ "result": { "monitors": [] } }))
        });
        let raised = raise_window(&server.socket);
        assert_eq!(raised.as_ref().unwrap(), &Raise::NoWindow);
        assert_eq!(
            trouble(&raised).as_deref(),
            Some("started again, and the session has no window of app id MinkaConf to raise")
        );
        assert_eq!(server.methods(), ["workspaces.get"]);
    }

    /// What a child process is told to be, and with which arguments, one to
    /// a line.
    const ROLE: &str = "MINKACONF_TEST_ROLE";
    const ARGS: &str = "MINKACONF_TEST_ARGS";
    /// What a child that holds the lock says once its window would be open.
    const HOLDING: &str = "minkaconf-test: holding";
    /// What a child whose window has closed says once it waits, as
    /// MinkaConf waits for the xdg-mime that still ran when its window
    /// closed.
    const WAITING: &str = "minkaconf-test: waiting";

    /// Not a test of its own: what [`child`] runs this test binary again
    /// for, and nothing without [`ROLE`]. It is MinkaConf's command line
    /// with the real claim, in the runtime directory the test gave it, and
    /// never the real window or the real xdg-mime: "hold" stays where the
    /// window would run until its stdin closes, "linger" stays there until
    /// it is sent a line and then where the wait for the xdg-mime that
    /// still ran would be until its stdin closes, and "launch" fails if it
    /// gets as far as its window.
    #[test]
    fn in_a_child() {
        let Some(role) = std::env::var_os(ROLE) else {
            return;
        };
        let list = std::env::var(ARGS).unwrap_or_default();
        let args: Vec<OsString> = list.lines().map(OsString::from).collect();
        let window_until_stdin_closes = |_, _, _, _| {
            println!("{HOLDING}");
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
            Ok(())
        };
        let window_until_a_line = |_, _, _, _| {
            println!("{HOLDING}");
            let _ = std::io::stdin().read_line(&mut String::new());
            Ok(())
        };
        let wait_until_stdin_closes = || {
            println!("{WAITING}");
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
        };
        let status = match role.to_str() {
            Some("hold") => cli::run_as(&args, claim, window_until_stdin_closes, no_wait),
            Some("linger") => {
                cli::run_as(&args, claim, window_until_a_line, wait_until_stdin_closes)
            }
            Some("launch") => cli::run_as(
                &args,
                claim,
                |_, _, _, _| Err("a window would have opened".into()),
                no_wait,
            ),
            _ => 9,
        };
        std::process::exit(status.into());
    }

    /// This test binary again, for [`in_a_child`] alone, as `role` with
    /// `args`: a MinkaConf in a process of its own whose runtime directory
    /// and home are `runtime` and whose session socket is the one the
    /// stand-in session of that directory listens on ([`session_in`]).
    /// Nothing of the session it is run from reaches it: not its lock, its
    /// settings or its compositor.
    fn child(role: &str, runtime: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "instance::tests::in_a_child", "--nocapture"])
            .env(ROLE, role)
            .env(ARGS, args.join("\n"))
            .env("XDG_RUNTIME_DIR", runtime)
            .env("HOME", runtime)
            .env("WAYLAND_DISPLAY", "test")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY");
        command
    }

    /// A MinkaConf that holds the lock of a runtime directory, in a process
    /// of its own. Dropping it closes its window.
    struct Holder {
        child: Child,
        stdin: Option<ChildStdin>,
        /// What it says. Kept open, so nothing it says later is written to
        /// a closed pipe.
        said: Lines<BufReader<ChildStdout>>,
    }

    impl Holder {
        /// Starts one with `args` and waits until its window would be open.
        fn start(runtime: &Path, args: &[&str]) -> Holder {
            Holder::start_as("hold", runtime, args)
        }

        /// The same as `role`: "hold", or "linger", whose window closes
        /// when it is told ([`Holder::close_the_window`]) and which then
        /// waits.
        fn start_as(role: &str, runtime: &Path, args: &[&str]) -> Holder {
            let mut child = child(role, runtime, args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let stdin = child.stdin.take();
            let mut said = BufReader::new(child.stdout.take().unwrap()).lines();
            assert!(
                said.any(|line| line.unwrap().ends_with(HOLDING)),
                "the holder ended before its window would open: {:?}",
                child.wait()
            );
            let lock = runtime.join("minkaconf.lock");
            assert!(
                std::fs::symlink_metadata(&lock).is_ok_and(|meta| meta.file_type().is_socket()),
                "{lock:?} is not held"
            );
            Holder { child, stdin, said }
        }

        /// Closes the window of one that lingers, and returns when it has
        /// begun the wait that follows, which lasts until [`Holder::close`].
        fn close_the_window(&mut self) {
            use std::io::Write;
            let stdin = self.stdin.as_mut().unwrap();
            stdin.write_all(b"close\n").unwrap();
            stdin.flush().unwrap();
            assert!(
                self.said.any(|line| line.unwrap().ends_with(WAITING)),
                "the holder ended before it waited: {:?}",
                self.child.wait()
            );
        }

        /// Closes its window, or ends its wait, and gives its exit status.
        fn close(mut self) -> Option<i32> {
            drop(self.stdin.take());
            self.child.wait().unwrap().code()
        }
    }

    impl Drop for Holder {
        fn drop(&mut self) {
            drop(self.stdin.take());
            let _ = self.child.wait();
        }
    }

    /// A launch with `args` beside what holds `runtime`'s lock: its exit
    /// status and what it noted.
    fn launch(runtime: &Path, args: &[&str]) -> (Option<i32>, String) {
        let done = child("launch", runtime, args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            done.status.code(),
            String::from_utf8_lossy(&done.stderr).into_owned(),
        )
    }

    /// A stand-in session and the runtime directory it listens in, which is
    /// the test's. The session is the first field, so it is dropped first:
    /// its thread has ended and its socket is gone before the directory is
    /// removed.
    struct Session {
        fake: Fake,
        _dir: Scratch,
    }

    impl std::ops::Deref for Session {
        type Target = Fake;

        fn deref(&self) -> &Fake {
            &self.fake
        }
    }

    /// A stand-in session in a runtime directory of its own, which it
    /// gives too.
    fn session_in(name: &str, focused: bool) -> (Session, PathBuf) {
        let dir = Scratch::new(name);
        let runtime = dir.0.clone();
        let fake = Fake::at(socket_in(&dir), session(focused));
        (Session { fake, _dir: dir }, runtime)
    }

    #[test]
    fn a_second_launch_ends_at_once_and_the_first_raises_its_window() {
        let (server, runtime) = session_in("instance-second", false);
        let holder = Holder::start(&runtime, &[]);

        let (status, said) = launch(&runtime, &[]);
        assert_eq!(status, Some(0), "{said}");
        assert!(
            said.contains("minkaconf: a MinkaConf is already open and raises its window"),
            "{said}"
        );
        assert!(!said.contains("not used"), "{said}");
        wait("the raise", || server.received().len() >= 2);
        assert_raised(&server.received(), 1);

        // One with options is turned away as well, and says they were not
        // used; its settings file is never made.
        let named = runtime.join("other.json");
        let (status, said) = launch(
            &runtime,
            &["--settings", named.to_str().unwrap(), "--no-apply"],
        );
        assert_eq!(status, Some(0), "{said}");
        assert!(
            said.contains("so this launch ends; --settings and --no-apply were not used"),
            "{said}"
        );
        assert!(!named.exists());
        wait("the second raise", || server.received().len() >= 4);
        assert_raised(&server.received()[2..], 2);

        assert_eq!(holder.close(), Some(0));
    }

    #[test]
    fn a_launch_after_the_window_has_closed_opens_a_window_while_the_old_process_waits() {
        let (_server, runtime) = session_in("instance-given-up", false);
        let mut holder = Holder::start_as("linger", &runtime, &[]);
        // While its window is open a launch is turned away.
        let (status, said) = launch(&runtime, &[]);
        assert_eq!(status, Some(0), "{said}");
        assert!(said.contains("a MinkaConf is already open"), "{said}");

        // Its window closes and it waits, as MinkaConf does for the
        // xdg-mime that still ran (the picks that had not started are
        // dropped then, `pages::defaults::finish`, and start nothing). The
        // process is still there, and a launch now gets as far as its own
        // window: the claim was given up before the wait.
        holder.close_the_window();
        let (status, said) = launch(&runtime, &[]);
        assert_eq!(status, Some(1), "{said}");
        assert!(
            said.contains("minkaconf: a window would have opened"),
            "{said}"
        );
        assert!(!said.contains("already open"), "{said}");
        // That launch has ended, and its claim with it: the next is no
        // duplicate of it or of the one that waits.
        let (status, said) = launch(&runtime, &[]);
        assert_eq!(status, Some(1), "{said}");

        // The wait ends, and the old process with it.
        assert_eq!(holder.close(), Some(0));
    }

    #[test]
    fn no_apply_does_not_hold_a_raise_back() {
        let (server, runtime) = session_in("instance-no-apply", false);
        let holder = Holder::start(&runtime, &["--no-apply"]);
        let (status, said) = launch(&runtime, &[]);
        assert_eq!(status, Some(0), "{said}");
        wait("the raise", || server.received().len() >= 2);
        assert_raised(&server.received(), 1);
        assert_eq!(holder.close(), Some(0));
    }
}
