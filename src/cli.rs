//! The command line: `minkaconf` opens the window, and
//! `minkaconf --shot <page> <file.png>` draws a page into a picture instead.
//! `--settings`, `--no-apply` and `--geometry` are for trying either without
//! touching the settings in use or the session.
//!
//! The arguments are read strictly. One that is not known, a flag without
//! its value or a flag given twice is a usage error with exit status 2, and
//! nothing is started: a mistyped `--no-apply` must never open the window
//! as if it had not been given.
//!
//! Only the window claims the one-instance lock (`instance.rs`), and before
//! it reads anything: a second launch ends at once with status 0, and a
//! picture, the help and a usage error never claim, so they run beside an
//! open window. The claim is given up when the window has closed, before
//! the wait for the xdg-mime that still runs for a pick.
//!
//! This is also the one place that works out where the settings in use are
//! (`$HOME/.config/minka-settings.json`) and where the session's socket is
//! (`$XDG_RUNTIME_DIR/shojiwm-$WAYLAND_DISPLAY.sock`), and only for the
//! window: the store and the link are always handed a path, and a picture
//! never draws that file or opens that socket.

use crate::frame;
use crate::instance;
use crate::ipc;
use crate::mime::{AppSource, MimeEnv};
use crate::pages;
use crate::shot::{self, DisplaysAct, HEIGHTS, SCALES, Shot, ShotState};
use crate::state::{Options, Page};
use crate::store::Store;
use crate::wallpapers::Roots;
use crate::xcursor::Dirs;
use minka_instance::Claim;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "\
usage: minkaconf [--settings <file>] [--no-apply] [--geometry <file>]
       minkaconf --shot <page> <file.png> [--scale <n>] [--state <name>]
                 [--height <n>] [--outputs <file>] [--wallpapers <dir>]
                 [--cursors <dir>] [--session-cursor <theme>] [--select <name>]
                 [--settings <file>] [--no-apply] [--geometry <file>]
       minkaconf --help

Minka's settings window. With no arguments it opens the window, and closing
the window ends it.

One window is open in a session at a time: the window holds
$XDG_RUNTIME_DIR/minkaconf.lock. Started while one is open, minkaconf ends
at once with status 0 and that window comes to the front; the options this
one was given are not used, which it says. --shot and --help open no
window, so they run beside one that is open.

The window talks to the session's compositor on
$XDG_RUNTIME_DIR/shojiwm-$WAYLAND_DISPLAY.sock: every change that was saved
is sent to it. With XDG_RUNTIME_DIR unset, or no compositor on that socket,
the window is offline and settings are saved only. With WAYLAND_DISPLAY
unset no window can open: minkaconf says that the window could not run and
exits with status 1. The cursor page looks for cursor themes in ~/.icons,
~/.local/share/icons, /usr/local/share/icons and /usr/share/icons the first
time it is shown. The wallpaper page looks in ~/Pictures/wallpapers,
/usr/share/backgrounds and /usr/share/wallpapers the first time it is shown,
and again on rescan. The default apps page lists the applications the start
menu lists (their .desktop files in $XDG_DATA_HOME/applications and
$XDG_DATA_DIRS) and asks xdg-mime (xdg-utils) for the defaults the first
time it is shown; a pick runs xdg-mime default, which writes
$XDG_CONFIG_HOME/mimeapps.list.

To try it: --settings keeps changes out of ~/.config/minka-settings.json,
and --no-apply keeps them from the session. Give both to touch neither.

  --settings <file>  read and write this settings file instead of
                     ~/.config/minka-settings.json. A file that is not there
                     or holds nothing is made by the first change, holding
                     that change and the settings of the ported pages
                     (input, cursor, layout, wallpaper) and the touchpad's
                     scroll method as the session runs them, or MinkaConf's
                     defaults while offline (no wallpaper is set then, and
                     the cursor theme is Adwaita); nothing falls back
                     to the other file. Changes are still sent to the session,
                     which then runs with this file's settings until
                     others are sent to it or a new session starts;
                     --no-apply sends none
  --no-apply        send the compositor nothing that changes its settings or
                     its displays, and write no file but the one --settings
                     names: with no --settings, changes stay in memory. It is
                     still asked for its revision, and for its settings, and
                     to bring this window to the front when minkaconf is
                     started again, which changes neither. It also sets no
                     default application: a pick stays in the window
  --geometry <file>  take the outputs from a saved reply to outputs.get or
                     debug.geometry instead of the session, read again at
                     every refresh of the displays page. Its changes still
                     go to the session, unless --no-apply is given

A settings file that is there and cannot be read as settings is never
written: the window says so across its top, and changes nothing until the
file is fixed and the window is opened again.

--shot draws one page of the window into a PNG file and exits, for checking
the look. It opens no window, talks to no compositor and writes nothing but
the PNG. It draws the settings in the file --settings names, and built-in
sample settings when there is none, never ~/.config/minka-settings.json.

  <page>          input, cursor, displays, layout, wallpaper or defaults;
                  or kit: the setting rows the pages are made of, on the
                  input page with a sample of layouts and a row of each
                  other kind, in a picture 1000 logical pixels high;
                  or kit-open: the same with the menu of its layout field
                  open, as Down opens it; or input-open: the input page
                  with the menu of its layout field open that way, 1000
                  logical pixels high; or wallpaper-scanning: the
                  wallpaper page while it looks for pictures; or
                  cursor-scanning: the cursor page while it looks for
                  cursor themes; or
                  defaults-open: the default apps page with the menu of
                  its pdf viewer field open, as Down opens it; or
                  defaults-picked: the same once Down and Enter have picked
                  the next application, which needs --no-apply; or
                  displays-countdown: the displays page three seconds into
                  the countdown of a risky change, the 1920x1080 @ 50Hz of
                  HDMI-A-3 picked; or displays-hdr: the displays page once
                  HDR has been turned on for the selected output and kept.
                  The displays page takes its outputs from --geometry. A
                  picture
                  of the default apps page reads the applications and the
                  defaults of the XDG directories in the environment, so
                  XDG_CONFIG_HOME, XDG_DATA_HOME and XDG_DATA_DIRS must be
                  set to absolute paths of directories of the caller's own
  <file.png>      where the picture goes; a file of that name is replaced
  --scale <n>     the output's scale, from 0.5 to 4; 1 when left out. The
                  window is 780x540 logical pixels, so 1.25 draws 975x675
  --height <n>    how high the picture is, in logical pixels, from 540 to
                  2000, to show the whole of a page that scrolls; the
                  window's 540, or 1000 for kit, kit-open and input-open,
                  when left out
  --outputs <file>  the outputs to draw the window with, for the layout
                  page's note on what auto picks: a JSON list of objects,
                  each with an output's name and its logical width and
                  height. A Zenbook Duo's when left out: eDP-1 at 1536x864
                  and its ScreenPad, DP-1, at 1920x515
  --wallpapers <dir>  the wallpaper page's three places: <dir>/user for
                  ~/Pictures/wallpapers, <dir>/backgrounds for
                  /usr/share/backgrounds and <dir>/wallpapers for
                  /usr/share/wallpapers. When it is left out a picture looks
                  in no place and the page says it found nothing: a picture
                  never reads the real places
  --cursors <dir>  the cursor page's four places: <dir>/icons for ~/.icons,
                  <dir>/local for ~/.local/share/icons, <dir>/usr-local for
                  /usr/local/share/icons and <dir>/usr for /usr/share/icons.
                  When it is left out a picture looks in no place and the
                  page says it found no themes
  --session-cursor <theme>  the cursor theme the connected session runs,
                  which the cursor page says when the settings name
                  another; only with --state connected, stale or
                  old-session
  --select <name>  the output the displays page has selected, in place of
                  the first one it selects
  --state <name>  what the window is shown in:
                    default      as it opens, before a session is connected
                    offline      no session connected: the same picture
                    connected    a session connected, as new as MinkaConf
                                 needs
                    stale        a session connected whose config is older
                                 than MinkaConf needs
                    unparseable  its settings file cannot be read as
                                 settings. With --settings, that file has to
                                 be such a file
                    old-session  a session connected whose config is older
                                 than MinkaConf is built with (revision 5),
                                 which it still works with

Exit status: 0 done, or a window was already open; 1 the window or the
picture failed; 2 usage.";

/// What the arguments ask for.
#[derive(Debug, PartialEq)]
pub enum Request {
    /// Open the window.
    Window(Options),
    /// Draw a page into a file.
    Shot(Shot),
    Help,
}

/// Reads the arguments after the program's name. The error says what is
/// wrong with them.
pub fn parse(args: &[OsString]) -> Result<Request, String> {
    let mut help = false;
    let mut shot: Option<(Page, bool, bool, bool, bool, PathBuf)> = None;
    let mut scale: Option<f64> = None;
    let mut state: Option<ShotState> = None;
    let mut height: Option<i32> = None;
    let mut outputs: Option<PathBuf> = None;
    let mut wallpapers: Option<PathBuf> = None;
    let mut cursors: Option<PathBuf> = None;
    let mut session_cursor: Option<String> = None;
    let mut select: Option<String> = None;
    let mut act: Option<DisplaysAct> = None;
    let mut options = Options::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        // What follows a flag, which has to be there.
        let mut value =
            |flag: &str, what: &str| rest.next().ok_or_else(|| format!("{flag} needs {what}"));
        let text = |given: &OsString, what: &str| {
            given
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("the {what} is not UTF-8"))
        };
        let once = |given: bool, flag: &str| {
            if given {
                Err(format!("{flag} is given twice"))
            } else {
                Ok(())
            }
        };
        match arg.to_str() {
            Some("--help" | "-h") => help = true,
            Some("--shot") => {
                once(shot.is_some(), "--shot")?;
                let name = text(value("--shot", "a page and a file")?, "page")?;
                let picked = name == shot::DEFAULTS_PICKED;
                let open = name == shot::KIT_OPEN
                    || name == shot::INPUT_OPEN
                    || name == shot::DEFAULTS_OPEN
                    || picked;
                let kit = name == shot::KIT || name == shot::KIT_OPEN;
                let scanning = name == shot::WALLPAPER_SCANNING || name == shot::CURSOR_SCANNING;
                act = match name.as_str() {
                    shot::DISPLAYS_COUNTDOWN => Some(DisplaysAct::Countdown),
                    shot::DISPLAYS_HDR => Some(DisplaysAct::Hdr),
                    _ => None,
                };
                let page = if act.is_some() {
                    Page::Displays
                } else if kit || name == shot::INPUT_OPEN {
                    Page::Input
                } else if name == shot::WALLPAPER_SCANNING {
                    Page::Wallpaper
                } else if name == shot::CURSOR_SCANNING {
                    Page::Cursor
                } else if open {
                    Page::Defaults
                } else {
                    Page::from_id(&name).ok_or_else(|| {
                        format!(
                            "no page is named {name:?}; the pages are: {}; {} and {} draw \
                             the setting rows, {} the input page with its layout menu open, \
                             {} the wallpaper page while it looks for pictures, {} the \
                             cursor page while it looks for themes, {} and {} the default \
                             apps page with its pdf viewer menu open and after a pick in it, \
                             and {} and {} the displays page during a countdown and with HDR \
                             turned on",
                            pages(),
                            shot::KIT,
                            shot::KIT_OPEN,
                            shot::INPUT_OPEN,
                            shot::WALLPAPER_SCANNING,
                            shot::CURSOR_SCANNING,
                            shot::DEFAULTS_OPEN,
                            shot::DEFAULTS_PICKED,
                            shot::DISPLAYS_COUNTDOWN,
                            shot::DISPLAYS_HDR
                        )
                    })?
                };
                let file = file(
                    value("--shot", "a file after the page")?,
                    "the file --shot is to write has no name",
                    "--shot needs a file after the page",
                )?;
                shot = Some((page, kit, open, scanning, picked, file));
            }
            Some("--settings") => {
                once(options.settings.is_some(), "--settings")?;
                options.settings = Some(file(
                    value("--settings", "a file")?,
                    "the file --settings names has no name",
                    "--settings needs a file",
                )?);
            }
            Some("--geometry") => {
                once(options.geometry.is_some(), "--geometry")?;
                options.geometry = Some(file(
                    value("--geometry", "a file")?,
                    "the file --geometry names has no name",
                    "--geometry needs a file",
                )?);
            }
            Some("--no-apply") => {
                once(options.no_apply, "--no-apply")?;
                options.no_apply = true;
            }
            Some("--scale") => {
                once(scale.is_some(), "--scale")?;
                let given = text(value("--scale", "a number")?, "scale")?;
                scale = Some(
                    given
                        .parse::<f64>()
                        .ok()
                        .filter(|n| SCALES.contains(n))
                        .ok_or_else(|| {
                            format!(
                                "--scale takes a number from {} to {}, not {given:?}",
                                SCALES.start(),
                                SCALES.end()
                            )
                        })?,
                );
            }
            Some("--height") => {
                once(height.is_some(), "--height")?;
                let given = text(value("--height", "a number")?, "height")?;
                height = Some(
                    given
                        .parse::<i32>()
                        .ok()
                        .filter(|n| HEIGHTS.contains(n))
                        .ok_or_else(|| {
                            format!(
                                "--height takes a whole number from {} to {}, not {given:?}",
                                HEIGHTS.start(),
                                HEIGHTS.end()
                            )
                        })?,
                );
            }
            Some("--outputs") => {
                once(outputs.is_some(), "--outputs")?;
                outputs = Some(file(
                    value("--outputs", "a file")?,
                    "the file --outputs names has no name",
                    "--outputs needs a file",
                )?);
            }
            Some("--wallpapers") => {
                once(wallpapers.is_some(), "--wallpapers")?;
                wallpapers = Some(file(
                    value("--wallpapers", "a folder")?,
                    "the folder --wallpapers names has no name",
                    "--wallpapers needs a folder",
                )?);
            }
            Some("--cursors") => {
                once(cursors.is_some(), "--cursors")?;
                cursors = Some(file(
                    value("--cursors", "a folder")?,
                    "the folder --cursors names has no name",
                    "--cursors needs a folder",
                )?);
            }
            Some("--session-cursor") => {
                once(session_cursor.is_some(), "--session-cursor")?;
                let given = text(value("--session-cursor", "a theme")?, "theme")?;
                if given.len() > 1 && given.starts_with('-') {
                    return Err(format!(
                        "--session-cursor needs a theme, and {given:?} is spelt as a flag"
                    ));
                }
                let theme = crate::state::usable_theme(Some(&given.as_str().into()))
                    .ok_or_else(|| {
                        format!(
                            "--session-cursor takes a theme the compositor would run, not \
                             {given:?}"
                        )
                    })?
                    .to_owned();
                session_cursor = Some(theme);
            }
            Some("--select") => {
                once(select.is_some(), "--select")?;
                let given = text(value("--select", "an output")?, "output")?;
                if given.is_empty() || (given.len() > 1 && given.starts_with('-')) {
                    return Err(format!(
                        "--select needs the name of an output, not {given:?}"
                    ));
                }
                select = Some(given);
            }
            Some("--state") => {
                once(state.is_some(), "--state")?;
                let name = text(value("--state", "a name")?, "state")?;
                state = Some(ShotState::named(&name).ok_or_else(|| {
                    format!(
                        "no state is named {name:?}; the states are: {}",
                        ShotState::names()
                    )
                })?);
            }
            _ => return Err(format!("unknown argument {:?}", arg.to_string_lossy())),
        }
    }
    if help {
        return Ok(Request::Help);
    }
    let connected = matches!(
        state,
        Some(ShotState::Connected | ShotState::Stale | ShotState::OldSession)
    );
    match shot {
        Some((_, _, _, _, true, _)) if !options.no_apply => Err(format!(
            "{} draws a pick, which only --no-apply keeps from xdg-mime: give --no-apply",
            shot::DEFAULTS_PICKED
        )),
        Some(_) if session_cursor.is_some() && !connected => Err(
            "--session-cursor goes with --state connected, stale or old-session: only a \
             session that is connected runs a cursor"
                .into(),
        ),
        Some((page, kit, open, scanning, picked, file)) => Ok(Request::Shot(Shot {
            page,
            kit,
            open,
            scanning,
            picked,
            file,
            scale: scale.unwrap_or(1.0),
            state: state.unwrap_or(ShotState::Default),
            outputs,
            height,
            wallpapers,
            cursors,
            session_cursor,
            select,
            act,
            options,
        })),
        None if scale.is_some() => Err("--scale goes with --shot".into()),
        None if state.is_some() => Err("--state goes with --shot".into()),
        None if height.is_some() => Err("--height goes with --shot".into()),
        None if outputs.is_some() => Err("--outputs goes with --shot".into()),
        None if wallpapers.is_some() => Err("--wallpapers goes with --shot".into()),
        None if cursors.is_some() => Err("--cursors goes with --shot".into()),
        None if session_cursor.is_some() => Err("--session-cursor goes with --shot".into()),
        None if select.is_some() => Err("--select goes with --shot".into()),
        None => Ok(Request::Window(options)),
    }
}

/// The file an argument names. An empty name is an error (`empty`), and so
/// is a name spelt as a flag is, with one dash or with two (`needs`): that
/// is a file left out with the next flag in its place, and taking it for
/// the file would also lose the flag, which for `--settings --no-apply`
/// and for `--settings -no-apply` is safe mode itself. A dash alone is a
/// name.
fn file(given: &OsString, empty: &str, needs: &str) -> Result<PathBuf, String> {
    if given.is_empty() {
        return Err(empty.into());
    }
    let bytes = given.as_encoded_bytes();
    if bytes.len() > 1 && bytes[0] == b'-' {
        return Err(format!(
            "{needs}, and {:?} is spelt as a flag (a file of that name is ./{})",
            given.to_string_lossy(),
            given.to_string_lossy()
        ));
    }
    Ok(PathBuf::from(given))
}

/// The pages' names, as `--shot` takes them.
fn pages() -> String {
    Page::ALL.map(Page::id).join(", ")
}

/// Runs the command line and returns the exit status.
pub fn run(args: &[OsString]) -> u8 {
    run_as(args, instance::claim, frame::open, pages::defaults::finish)
}

/// [`run`], with the claim of the one-instance lock, the opening of the
/// window and what is left to do once it has closed handed in. `run` hands
/// in the session's lock, the real window and the default apps page's
/// `finish`, which waits for the job that still runs and starts no set;
/// a test hands in its own, so it never claims the session's lock, never
/// opens a window and never runs xdg-mime.
///
/// Only the window claims, and before it reads anything. A picture, the
/// help and a usage error end without `claim` being called, so they run
/// beside an open MinkaConf and are never turned away. A window that finds
/// the lock held ends at once with status 0 and one note
/// (`instance::already_open`).
///
/// The claim is given up when `open` returns, which is when the window has
/// closed, and before `finish`: from then on a launch opens a window of its
/// own, though this process may still wait (`instance.rs`).
pub(crate) fn run_as(
    args: &[OsString],
    claim: impl FnOnce() -> Claim,
    open: impl FnOnce(Store, Options, Option<PathBuf>, frame::Places) -> Result<(), String>,
    finish: impl FnOnce(),
) -> u8 {
    let request = match parse(args) {
        Ok(request) => request,
        Err(why) => {
            minka_note::note!("minkaconf: {why}\n{USAGE}");
            return 2;
        }
    };
    let done = match request {
        Request::Help => {
            let _ = writeln!(std::io::stdout().lock(), "{USAGE}");
            return 0;
        }
        Request::Shot(shot) => shot::write(&shot),
        Request::Window(options) => {
            let held = match claim() {
                Claim::Primary(held) => held,
                Claim::Duplicate => {
                    minka_note::note!("minkaconf: {}", instance::already_open(&options));
                    return 0;
                }
            };
            let store = settings(&options, std::env::var_os("HOME"));
            if let Some(why) = store.complaint() {
                minka_note::note!("minkaconf: {why}");
            }
            let socket = ipc::session_socket();
            if let Some(what) = sent_to_the_session(&options, socket.as_deref()) {
                minka_note::note!("minkaconf: {what}");
            }
            // What gives the claim up, taken here: the claim's events go to
            // the thread that raises.
            let lock = held.lock();
            // From here on a launch that is turned away raises this window,
            // under --no-apply too (`instance.rs`).
            instance::raise_on_launch(held, socket.clone());
            let ran = open(
                store,
                options,
                socket,
                frame::Places {
                    wallpapers: Roots::system(std::env::var_os("HOME")),
                    cursors: Dirs::system(std::env::var_os("HOME")),
                    apps: AppSource::Index,
                    mime: MimeEnv::Process,
                },
            );
            // The window has gone, so a launch has nothing here to raise:
            // the claim is given up, and that launch opens a window. Before
            // `finish`, which waits for the xdg-mime that still runs and
            // has no time limit.
            lock.give_up();
            finish();
            ran
        }
    };
    match done {
        Ok(()) => 0,
        Err(e) => {
            minka_note::note!("minkaconf: {e}");
            1
        }
    }
}

/// What the log says when `--settings` is given without `--no-apply` and
/// there is a socket to talk to: the changes made to that file go to the
/// session all the same, which is easy to miss when the file was named to
/// try something. `None` in every other case. It says where the socket is,
/// not that a compositor listens there.
fn sent_to_the_session(options: &Options, socket: Option<&Path>) -> Option<String> {
    let file = options.settings.as_deref().filter(|_| !options.no_apply)?;
    Some(format!(
        "changes are saved in {} and sent to the session on {}, which then runs with that \
         file's settings; --no-apply sends none",
        file.display(),
        socket?.display()
    ))
}

/// The settings the window opens over. `home` is `$HOME`, which says where
/// the settings in use are when `--settings` names no file
/// (`minka_settings::path_for`: `$HOME/.config/minka-settings.json`, where
/// the compositor reads them, and no file when there is no home).
///
/// A file `--settings` names is the file, whether it is there or not, and
/// is written. The settings in use are written too, as the window is for,
/// unless `--no-apply` is given: no file was then named to write, so none
/// is, and changes stay in memory.
fn settings(options: &Options, home: Option<OsString>) -> Store {
    match &options.settings {
        Some(file) => Store::load(file),
        None => match minka_settings::path_for(home) {
            Some(file) if options.no_apply => Store::load(file).unwritten(),
            Some(file) => Store::load(file),
            None => Store::homeless(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Found;
    use crate::store::tests::Scratch;
    use serde_json::json;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    fn shot(page: Page, file: &str, scale: f64) -> Request {
        Request::Shot(Shot {
            page,
            kit: false,
            open: false,
            scanning: false,
            picked: false,
            file: PathBuf::from(file),
            scale,
            state: ShotState::Default,
            outputs: None,
            height: None,
            wallpapers: None,
            cursors: None,
            session_cursor: None,
            select: None,
            act: None,
            options: Options::default(),
        })
    }

    #[test]
    fn no_arguments_open_the_window() {
        assert_eq!(parse(&[]), Ok(Request::Window(Options::default())));
        assert_eq!(
            Options::default(),
            Options {
                settings: None,
                no_apply: false,
                geometry: None
            }
        );
    }

    #[test]
    fn the_safe_mode_flags_are_carried_to_the_window() {
        assert_eq!(
            parse(&args(&["--no-apply"])),
            Ok(Request::Window(Options {
                no_apply: true,
                ..Options::default()
            }))
        );
        assert_eq!(
            parse(&args(&["--settings", "/tmp/s.json"])),
            Ok(Request::Window(Options {
                settings: Some("/tmp/s.json".into()),
                ..Options::default()
            }))
        );
        let all = Options {
            settings: Some("s.json".into()),
            no_apply: true,
            geometry: Some("outputs.json".into()),
        };
        for list in [
            [
                "--settings",
                "s.json",
                "--no-apply",
                "--geometry",
                "outputs.json",
            ],
            [
                "--geometry",
                "outputs.json",
                "--settings",
                "s.json",
                "--no-apply",
            ],
            [
                "--no-apply",
                "--geometry",
                "outputs.json",
                "--settings",
                "s.json",
            ],
        ] {
            assert_eq!(
                parse(&args(&list)),
                Ok(Request::Window(all.clone())),
                "{list:?}"
            );
        }
    }

    #[test]
    fn the_safe_mode_flags_are_carried_to_a_shot() {
        let wanted = Request::Shot(Shot {
            page: Page::Displays,
            kit: false,
            open: false,
            scanning: false,
            picked: false,
            file: "d.png".into(),
            scale: 1.25,
            state: ShotState::Unparseable,
            outputs: None,
            height: None,
            wallpapers: None,
            cursors: None,
            session_cursor: None,
            select: None,
            act: None,
            options: Options {
                settings: Some("bad.json".into()),
                no_apply: true,
                geometry: Some("outputs.json".into()),
            },
        });
        for list in [
            [
                "--shot",
                "displays",
                "d.png",
                "--scale",
                "1.25",
                "--state",
                "unparseable",
                "--settings",
                "bad.json",
                "--no-apply",
                "--geometry",
                "outputs.json",
            ],
            [
                "--settings",
                "bad.json",
                "--no-apply",
                "--geometry",
                "outputs.json",
                "--state",
                "unparseable",
                "--scale",
                "1.25",
                "--shot",
                "displays",
                "d.png",
            ],
        ] {
            assert_eq!(parse(&args(&list)).as_ref(), Ok(&wanted), "{list:?}");
        }
    }

    #[test]
    fn a_shot_names_a_page_and_a_file() {
        assert_eq!(
            parse(&args(&["--shot", "input", "/tmp/a.png"])),
            Ok(shot(Page::Input, "/tmp/a.png", 1.0))
        );
        for page in Page::ALL {
            assert_eq!(
                parse(&args(&["--shot", page.id(), "a.png"])),
                Ok(shot(page, "a.png", 1.0))
            );
        }
    }

    #[test]
    fn a_shot_of_the_kit_is_the_setting_rows_on_the_input_page() {
        for list in [
            &["--shot", "kit", "k.png"][..],
            &[
                "--shot", "kit", "k.png", "--scale", "1.25", "--state", "stale",
            ][..],
        ] {
            let Ok(Request::Shot(shot)) = parse(&args(list)) else {
                panic!("{list:?}");
            };
            assert!(shot.kit);
            assert!(!shot.open);
            assert_eq!(shot.page, Page::Input);
            assert_eq!(shot.file, PathBuf::from("k.png"));
        }
        assert!(USAGE.contains("or kit: the setting rows"));
        // A page is not the kit, and the kit is no page of the window.
        assert_eq!(Page::from_id("kit"), None);
        for page in Page::ALL {
            let Ok(Request::Shot(shot)) = parse(&args(&["--shot", page.id(), "a.png"])) else {
                panic!("{page:?}");
            };
            assert!(!shot.kit);
            assert!(!shot.open);
        }
    }

    #[test]
    fn a_shot_of_the_open_kit_is_the_kit_with_its_menu_open() {
        for list in [
            &["--shot", "kit-open", "o.png"][..],
            &["--scale", "1.25", "--shot", "kit-open", "o.png"][..],
        ] {
            let Ok(Request::Shot(shot)) = parse(&args(list)) else {
                panic!("{list:?}");
            };
            assert!(shot.kit && shot.open, "{list:?}");
            assert_eq!(shot.page, Page::Input);
            assert_eq!(shot.file, PathBuf::from("o.png"));
        }
        assert!(USAGE.contains("or kit-open: the same with the menu"));
        assert_eq!(Page::from_id("kit-open"), None);
        // Named strictly, as a page is.
        for name in ["kit_open", "Kit-open", "kit-opened", "open"] {
            let err = parse(&args(&["--shot", name, "o.png"])).unwrap_err();
            assert!(err.starts_with("no page is named"), "{name}: {err}");
        }
        assert_eq!(
            parse(&args(&["--shot", "kit-open"])),
            Err("--shot needs a file after the page".to_owned())
        );
    }

    #[test]
    fn a_shot_takes_the_wallpaper_places_and_the_page_while_it_scans() {
        let Ok(Request::Shot(shot)) = parse(&args(&[
            "--shot",
            "wallpaper",
            "w.png",
            "--wallpapers",
            "fixture",
        ])) else {
            panic!("a shot");
        };
        assert_eq!(shot.page, Page::Wallpaper);
        assert_eq!(shot.wallpapers, Some(PathBuf::from("fixture")));
        assert!(!shot.scanning && !shot.kit && !shot.open);
        // None when left out: the page then looks in no place.
        let Ok(Request::Shot(shot)) = parse(&args(&["--shot", "wallpaper", "w.png"])) else {
            panic!("a shot");
        };
        assert_eq!(shot.wallpapers, None);
        for list in [
            &["--shot", "wallpaper-scanning", "s.png"][..],
            &["--wallpapers", "f", "--shot", "wallpaper-scanning", "s.png"][..],
        ] {
            let Ok(Request::Shot(shot)) = parse(&args(list)) else {
                panic!("{list:?}");
            };
            assert!(shot.scanning, "{list:?}");
            assert_eq!(shot.page, Page::Wallpaper);
            assert!(!shot.kit && !shot.open);
        }
        assert_eq!(Page::from_id("wallpaper-scanning"), None);
        for name in ["wallpaper_scanning", "wallpaper-scan", "scanning"] {
            let err = parse(&args(&["--shot", name, "s.png"])).unwrap_err();
            assert!(err.starts_with("no page is named"), "{name}: {err}");
        }
        for (list, start) in [
            (
                &["--shot", "wallpaper", "w.png", "--wallpapers"][..],
                "--wallpapers needs a folder",
            ),
            (
                &["--shot", "wallpaper", "w.png", "--wallpapers", ""][..],
                "the folder --wallpapers names has no name",
            ),
            (
                &["--shot", "wallpaper", "w.png", "--wallpapers", "--no-apply"][..],
                "--wallpapers needs a folder, and \"--no-apply\" is spelt as a flag",
            ),
            (
                &[
                    "--shot",
                    "wallpaper",
                    "w.png",
                    "--wallpapers",
                    "a",
                    "--wallpapers",
                    "a",
                ][..],
                "--wallpapers is given twice",
            ),
            (&["--wallpapers", "f"][..], "--wallpapers goes with --shot"),
            (
                &["--settings", "s.json", "--no-apply", "--wallpapers", "f"][..],
                "--wallpapers goes with --shot",
            ),
        ] {
            let err = parse(&args(list)).unwrap_err();
            assert!(err.starts_with(start), "{list:?}: {err}");
        }
        for said in [
            "[--wallpapers <dir>]",
            "--wallpapers <dir>  the wallpaper page's three places",
            "or wallpaper-scanning: the",
            "a picture\n                  never reads the real places",
            "The wallpaper page looks in ~/Pictures/wallpapers",
        ] {
            assert!(USAGE.contains(said), "{said}");
        }
    }

    #[test]
    fn a_shot_takes_the_cursor_places_the_sessions_cursor_and_the_page_while_it_scans() {
        let Ok(Request::Shot(shot)) = parse(&args(&[
            "--shot",
            "cursor",
            "c.png",
            "--cursors",
            "fixture",
            "--state",
            "connected",
            "--session-cursor",
            " breeze_cursors ",
        ])) else {
            panic!("a shot");
        };
        assert_eq!(shot.page, Page::Cursor);
        assert_eq!(shot.cursors, Some(PathBuf::from("fixture")));
        assert_eq!(shot.session_cursor.as_deref(), Some("breeze_cursors"));
        assert!(!shot.scanning && !shot.kit && !shot.open);
        let Ok(Request::Shot(shot)) = parse(&args(&[
            "--session-cursor",
            "B",
            "--state",
            "stale",
            "--shot",
            "cursor",
            "c.png",
        ])) else {
            panic!("a stale session");
        };
        assert_eq!(shot.session_cursor.as_deref(), Some("B"));
        // Neither when left out: the page then looks in no place.
        let Ok(Request::Shot(shot)) = parse(&args(&["--shot", "cursor", "c.png"])) else {
            panic!("a shot");
        };
        assert_eq!((shot.cursors, shot.session_cursor), (None, None));
        for list in [
            &["--shot", "cursor-scanning", "s.png"][..],
            &["--cursors", "f", "--shot", "cursor-scanning", "s.png"][..],
        ] {
            let Ok(Request::Shot(shot)) = parse(&args(list)) else {
                panic!("{list:?}");
            };
            assert!(shot.scanning, "{list:?}");
            assert_eq!(shot.page, Page::Cursor);
            assert!(!shot.kit && !shot.open);
        }
        assert_eq!(Page::from_id("cursor-scanning"), None);
        for name in ["cursor_scanning", "cursors-scanning", "cursor-scan"] {
            let err = parse(&args(&["--shot", name, "s.png"])).unwrap_err();
            assert!(err.starts_with("no page is named"), "{name}: {err}");
        }
        let needs_connected = "--session-cursor goes with --state connected, stale or old-session";
        for (list, start) in [
            (
                &["--shot", "cursor", "c.png", "--cursors"][..],
                "--cursors needs a folder",
            ),
            (
                &["--shot", "cursor", "c.png", "--cursors", ""][..],
                "the folder --cursors names has no name",
            ),
            (
                &["--shot", "cursor", "c.png", "--cursors", "--no-apply"][..],
                "--cursors needs a folder, and \"--no-apply\" is spelt as a flag",
            ),
            (
                &[
                    "--shot",
                    "cursor",
                    "c.png",
                    "--cursors",
                    "a",
                    "--cursors",
                    "a",
                ][..],
                "--cursors is given twice",
            ),
            (&["--cursors", "f"][..], "--cursors goes with --shot"),
            (
                &["--settings", "s.json", "--no-apply", "--cursors", "f"][..],
                "--cursors goes with --shot",
            ),
            (
                &["--shot", "cursor", "c.png", "--session-cursor"][..],
                "--session-cursor needs a theme",
            ),
            (
                &[
                    "--shot",
                    "cursor",
                    "c.png",
                    "--state",
                    "connected",
                    "--session-cursor",
                    "--no-apply",
                ][..],
                "--session-cursor needs a theme, and \"--no-apply\" is spelt as a flag",
            ),
            (
                &[
                    "--state",
                    "connected",
                    "--shot",
                    "cursor",
                    "c.png",
                    "--session-cursor",
                    " ",
                ][..],
                "--session-cursor takes a theme the compositor would run, not \" \"",
            ),
            (
                &[
                    "--shot",
                    "cursor",
                    "c.png",
                    "--state",
                    "connected",
                    "--session-cursor",
                    "a",
                    "--session-cursor",
                    "a",
                ][..],
                "--session-cursor is given twice",
            ),
            (
                &["--shot", "cursor", "c.png", "--session-cursor", "B"][..],
                needs_connected,
            ),
            (
                &[
                    "--shot",
                    "cursor",
                    "c.png",
                    "--session-cursor",
                    "B",
                    "--state",
                    "offline",
                ][..],
                needs_connected,
            ),
            (
                &[
                    "--shot",
                    "cursor",
                    "c.png",
                    "--session-cursor",
                    "B",
                    "--state",
                    "default",
                ][..],
                needs_connected,
            ),
            (
                &["--session-cursor", "B"][..],
                "--session-cursor goes with --shot",
            ),
        ] {
            let err = parse(&args(list)).unwrap_err();
            assert!(err.starts_with(start), "{list:?}: {err}");
        }
        for said in [
            "[--cursors <dir>] [--session-cursor <theme>]",
            "--cursors <dir>  the cursor page's four places",
            "--session-cursor <theme>  the cursor theme the connected session runs",
            "or\n                  cursor-scanning: the cursor page",
            "The cursor page looks for cursor themes in ~/.icons,\n~/.local/share/icons, \
             /usr/local/share/icons and /usr/share/icons",
        ] {
            assert!(USAGE.contains(said), "{said}");
        }
    }

    #[test]
    fn a_shot_of_the_open_input_page_is_the_input_page_with_its_menu_open() {
        for list in [
            &["--shot", "input-open", "o.png"][..],
            &["--scale", "1.25", "--shot", "input-open", "o.png"][..],
        ] {
            let Ok(Request::Shot(shot)) = parse(&args(list)) else {
                panic!("{list:?}");
            };
            assert!(shot.open && !shot.kit, "{list:?}");
            assert_eq!(shot.page, Page::Input);
        }
        assert!(USAGE.contains("or input-open: the input page"));
        assert_eq!(Page::from_id("input-open"), None);
        for name in ["input_open", "Input-open", "input-opened"] {
            let err = parse(&args(&["--shot", name, "o.png"])).unwrap_err();
            assert!(err.starts_with("no page is named"), "{name}: {err}");
        }
    }

    #[test]
    fn a_shot_of_the_default_apps_page_open_or_picked() {
        let Ok(Request::Shot(shot)) = parse(&args(&["--shot", "defaults", "d.png"])) else {
            panic!("a shot");
        };
        assert_eq!(shot.page, Page::Defaults);
        assert!(!shot.open && !shot.picked && !shot.kit && !shot.scanning);
        for list in [
            &["--shot", "defaults-open", "o.png"][..],
            &["--scale", "1.25", "--shot", "defaults-open", "o.png"][..],
        ] {
            let Ok(Request::Shot(shot)) = parse(&args(list)) else {
                panic!("{list:?}");
            };
            assert!(shot.open && !shot.picked && !shot.kit, "{list:?}");
            assert_eq!(shot.page, Page::Defaults);
        }
        let Ok(Request::Shot(shot)) =
            parse(&args(&["--shot", "defaults-picked", "p.png", "--no-apply"]))
        else {
            panic!("a shot");
        };
        assert!(shot.open && shot.picked && !shot.kit, "{shot:?}");
        assert_eq!(shot.page, Page::Defaults);
        assert!(shot.options.no_apply);
        // A pick drawn without --no-apply would ask xdg-mime to write.
        for list in [
            &["--shot", "defaults-picked", "p.png"][..],
            &["--settings", "s.json", "--shot", "defaults-picked", "p.png"][..],
        ] {
            let err = parse(&args(list)).unwrap_err();
            assert_eq!(
                err,
                "defaults-picked draws a pick, which only --no-apply keeps from xdg-mime: \
                 give --no-apply",
                "{list:?}"
            );
        }
        for name in [
            "defaults-opened",
            "default-open",
            "defaults_picked",
            "picked",
        ] {
            let err = parse(&args(&["--shot", name, "o.png"])).unwrap_err();
            assert!(err.starts_with("no page is named"), "{name}: {err}");
        }
        for said in [
            "or\n                  defaults-open: the default apps page",
            "defaults-picked: the same once Down and Enter",
            "XDG_CONFIG_HOME, XDG_DATA_HOME and XDG_DATA_DIRS must be",
            "a pick runs xdg-mime default, which writes\n$XDG_CONFIG_HOME/mimeapps.list",
            "It also sets no\n                     default application",
        ] {
            assert!(USAGE.contains(said), "{said}");
        }
    }

    #[test]
    fn a_shot_takes_a_height_and_a_file_of_outputs() {
        let Ok(Request::Shot(shot)) = parse(&args(&[
            "--outputs",
            "o.json",
            "--shot",
            "layout",
            "l.png",
            "--height",
            "700",
        ])) else {
            panic!("a shot");
        };
        assert_eq!(shot.height, Some(700));
        assert_eq!(shot.outputs, Some(PathBuf::from("o.json")));
        assert_eq!(shot.page, Page::Layout);
        // Neither when left out.
        let Ok(Request::Shot(shot)) = parse(&args(&["--shot", "layout", "l.png"])) else {
            panic!("a shot");
        };
        assert_eq!((shot.height, shot.outputs), (None, None));
        for height in ["540", "2000", "1000"] {
            let Ok(Request::Shot(shot)) =
                parse(&args(&["--shot", "input", "a.png", "--height", height]))
            else {
                panic!("{height}");
            };
            assert_eq!(shot.height, height.parse().ok());
        }
        for height in ["539", "2001", "700.5", "-1", "", "x", "1e3", "0"] {
            let err = parse(&args(&["--shot", "input", "a.png", "--height", height])).unwrap_err();
            assert_eq!(
                err,
                format!("--height takes a whole number from 540 to 2000, not {height:?}")
            );
        }
        for (list, start) in [
            (
                &["--shot", "input", "a.png", "--height"][..],
                "--height needs a number",
            ),
            (
                &["--shot", "input", "a.png", "--outputs"][..],
                "--outputs needs a file",
            ),
            (
                &["--shot", "input", "a.png", "--outputs", ""][..],
                "the file --outputs names has no name",
            ),
            (
                &["--shot", "input", "a.png", "--outputs", "--no-apply"][..],
                "--outputs needs a file, and \"--no-apply\" is spelt as a flag",
            ),
            (
                &[
                    "--shot", "input", "a.png", "--height", "700", "--height", "700",
                ][..],
                "--height is given twice",
            ),
            (
                &[
                    "--shot",
                    "input",
                    "a.png",
                    "--outputs",
                    "a",
                    "--outputs",
                    "a",
                ][..],
                "--outputs is given twice",
            ),
            (&["--height", "700"][..], "--height goes with --shot"),
            (&["--outputs", "o.json"][..], "--outputs goes with --shot"),
            (
                &["--settings", "s.json", "--no-apply", "--outputs", "o.json"][..],
                "--outputs goes with --shot",
            ),
        ] {
            let err = parse(&args(list)).unwrap_err();
            assert!(err.starts_with(start), "{list:?}: {err}");
        }
        for flag in ["--height <n>", "--outputs <file>"] {
            assert!(USAGE.contains(flag), "{flag}");
        }
    }

    #[test]
    fn scale_and_state_go_before_or_after_the_shot() {
        let wanted = Ok(shot(Page::Displays, "d.png", 1.25));
        for list in [
            [
                "--shot", "displays", "d.png", "--scale", "1.25", "--state", "default",
            ],
            [
                "--scale", "1.25", "--shot", "displays", "d.png", "--state", "default",
            ],
            [
                "--state", "default", "--scale", "1.25", "--shot", "displays", "d.png",
            ],
        ] {
            assert_eq!(parse(&args(&list)), wanted, "{list:?}");
        }
        assert_eq!(
            parse(&args(&["--shot", "layout", "l.png", "--scale", "2"])),
            Ok(shot(Page::Layout, "l.png", 2.0))
        );
    }

    #[test]
    fn a_file_name_need_not_be_utf8_or_look_like_a_file() {
        use std::os::unix::ffi::OsStringExt;
        let odd = OsString::from_vec(vec![b'a', 0xff, b'.', b'p', b'n', b'g']);
        let list = vec!["--shot".into(), "cursor".into(), odd.clone()];
        assert_eq!(
            parse(&list),
            Ok(Request::Shot(Shot {
                page: Page::Cursor,
                kit: false,
                open: false,
                scanning: false,
                picked: false,
                file: PathBuf::from(odd.clone()),
                scale: 1.0,
                state: ShotState::Default,
                outputs: None,
                height: None,
                wallpapers: None,
                cursors: None,
                session_cursor: None,
                select: None,
                act: None,
                options: Options::default(),
            }))
        );
        // Nor need the files the other flags name.
        assert_eq!(
            parse(&[
                "--settings".into(),
                odd.clone(),
                "--geometry".into(),
                odd.clone()
            ]),
            Ok(Request::Window(Options {
                settings: Some(PathBuf::from(odd.clone())),
                no_apply: false,
                geometry: Some(PathBuf::from(odd)),
            }))
        );
        assert_eq!(
            parse(&args(&["--settings", "-", "--geometry", "./--no-apply"])),
            Ok(Request::Window(Options {
                settings: Some("-".into()),
                no_apply: false,
                geometry: Some("./--no-apply".into()),
            }))
        );
        assert_eq!(
            parse(&args(&["--shot", "cursor", "-"])),
            Ok(shot(Page::Cursor, "-", 1.0))
        );
        assert_eq!(
            parse(&args(&["--shot", "cursor", "./--scale"])),
            Ok(shot(Page::Cursor, "./--scale", 1.0))
        );
    }

    #[test]
    fn what_is_not_known_is_an_error_and_never_the_window() {
        let cases: [&[&str]; 17] = [
            // These went when Sophie picked the look (28/11/2026).
            &["--shot", "input", "a.png", "--selection", "red"],
            &["--nav", "drawer"],
            &["--no-aply"],
            &["--noapply"],
            &["--no-apply=1"],
            &["--settings=/tmp/s.json"],
            &["--settings", "/tmp/s.json", "/tmp/t.json"],
            &["--geometry=outputs.json"],
            &["--page", "cursor"],
            &["input"],
            &["--shot=input", "a.png"],
            &["--shot", "input", "a.png", "extra"],
            &["--shot", "input", "a.png", "--page", "cursor"],
            &["--scale=1.25"],
            &["-s"],
            &[""],
            &["--"],
        ];
        for list in cases {
            let err = parse(&args(list)).unwrap_err();
            assert!(err.starts_with("unknown argument "), "{list:?}: {err}");
        }
        // An unknown argument is an error even beside --help.
        assert!(parse(&args(&["--help", "--bogus"])).is_err());
        assert!(parse(&args(&["--bogus", "--help"])).is_err());
    }

    #[test]
    fn a_flag_without_its_value_is_an_error() {
        let cases: [(&[&str], &str); 20] = [
            (&["--settings"], "--settings needs a file"),
            (&["--no-apply", "--settings"], "--settings needs a file"),
            (&["--geometry"], "--geometry needs a file"),
            (&["--settings", ""], "the file --settings names has no name"),
            (&["--geometry", ""], "the file --geometry names has no name"),
            // The file left out, with the flag that follows in its place:
            // taking it for the file would run without --no-apply.
            (
                &["--settings", "--no-apply"],
                "--settings needs a file, and \"--no-apply\" is spelt as a flag",
            ),
            (
                &["--geometry", "--settings", "s.json"],
                "--geometry needs a file, and \"--settings\" is spelt as a flag",
            ),
            (
                &["--settings", "-h"],
                "--settings needs a file, and \"-h\" is spelt as a flag",
            ),
            (
                &["--settings", "--help"],
                "--settings needs a file, and \"--help\" is spelt as a flag",
            ),
            // One dash is as two: this would open the window over a file
            // called -no-apply, with applying on.
            (
                &["--settings", "-no-apply"],
                "--settings needs a file, and \"-no-apply\" is spelt as a flag \
                 (a file of that name is ./-no-apply)",
            ),
            (
                &["--geometry", "-no-apply"],
                "--geometry needs a file, and \"-no-apply\" is spelt as a flag",
            ),
            (
                &["--shot", "input", "-no-apply"],
                "--shot needs a file after the page, and \"-no-apply\" is spelt as a flag",
            ),
            (
                &["--shot", "input", "--settings", "s.json"],
                "--shot needs a file after the page, and \"--settings\" is spelt as a flag",
            ),
            (&["--shot"], "--shot needs a page and a file"),
            (&["--shot", "input"], "--shot needs a file after the page"),
            (
                &["--shot", "input", ""],
                "the file --shot is to write has no name",
            ),
            // The file left out, with a flag where it should be.
            (
                &["--shot", "input", "--scale", "1.25"],
                "--shot needs a file after the page, and",
            ),
            (
                &["--shot", "input", "--scale"],
                "--shot needs a file after the page, and",
            ),
            (
                &["--shot", "input", "a.png", "--scale"],
                "--scale needs a number",
            ),
            (
                &["--shot", "input", "a.png", "--state"],
                "--state needs a name",
            ),
        ];
        for (list, start) in cases {
            let err = parse(&args(list)).unwrap_err();
            assert!(err.starts_with(start), "{list:?}: {err}");
        }
    }

    #[test]
    fn a_shot_of_the_displays_page_takes_its_acts_and_a_selection() {
        for (name, act) in [
            ("displays-countdown", DisplaysAct::Countdown),
            ("displays-hdr", DisplaysAct::Hdr),
        ] {
            let Ok(Request::Shot(shot)) = parse(&args(&[
                "--shot",
                name,
                "d.png",
                "--select",
                "HDMI-A-3",
                "--state",
                "old-session",
            ])) else {
                panic!("{name}");
            };
            assert_eq!(shot.page, Page::Displays);
            assert_eq!(shot.act, Some(act));
            assert_eq!(shot.select.as_deref(), Some("HDMI-A-3"));
            assert_eq!(shot.state, ShotState::OldSession);
            assert!(USAGE.contains(name), "{name}");
        }
        let Ok(Request::Shot(shot)) = parse(&args(&["--shot", "displays", "d.png"])) else {
            panic!("displays");
        };
        assert_eq!((shot.act, shot.select), (None, None));
        for (list, said) in [
            (
                &["--shot", "displays", "d.png", "--select"][..],
                "--select needs an output",
            ),
            (
                &["--shot", "displays", "d.png", "--select", "-x"][..],
                "--select needs the name",
            ),
            (
                &["--shot", "displays", "d.png", "--select", ""][..],
                "--select needs the name",
            ),
            (
                &[
                    "--shot", "displays", "d.png", "--select", "A", "--select", "B",
                ][..],
                "--select is given twice",
            ),
            (&["--select", "A"][..], "--select goes with --shot"),
        ] {
            let err = parse(&args(list)).unwrap_err();
            assert!(err.starts_with(said), "{list:?}: {err}");
        }
        assert!(USAGE.contains("--select <name>"));
        assert!(USAGE.contains("old-session"));
    }

    #[test]
    fn a_page_a_scale_or_a_state_that_does_not_exist_is_an_error() {
        let err = parse(&args(&["--shot", "inputs", "a.png"])).unwrap_err();
        assert_eq!(
            err,
            "no page is named \"inputs\"; the pages are: \
             input, cursor, displays, layout, wallpaper, defaults; kit and kit-open draw \
             the setting rows, input-open the input page with its layout menu open, \
             wallpaper-scanning the wallpaper page while it looks for pictures, \
             cursor-scanning the cursor page while it looks for themes, \
             defaults-open and defaults-picked the default apps page with its pdf viewer \
             menu open and after a pick in it, and displays-countdown and displays-hdr the \
             displays page during a countdown and with HDR turned on"
        );
        // A page is named by its id, not by its label.
        assert!(parse(&args(&["--shot", "default apps", "a.png"])).is_err());
        for scale in [
            "0", "0.49", "4.01", "-1", "nan", "inf", "1,25", "", "big", "1x",
        ] {
            let err = parse(&args(&["--shot", "input", "a.png", "--scale", scale])).unwrap_err();
            assert!(
                err.starts_with("--scale takes a number from 0.5 to 4, not "),
                "{scale:?}: {err}"
            );
        }
        for scale in ["0.5", "4", "1.5", "1e0"] {
            assert!(
                parse(&args(&["--shot", "input", "a.png", "--scale", scale])).is_ok(),
                "{scale:?}"
            );
        }
        let err = parse(&args(&["--shot", "input", "a.png", "--state", "online"])).unwrap_err();
        assert_eq!(
            err,
            "no state is named \"online\"; the states are: \
             default, offline, connected, stale, unparseable, old-session"
        );
    }

    #[test]
    fn a_shot_takes_each_state_by_its_name() {
        for (name, state) in ShotState::ALL {
            assert_eq!(
                parse(&args(&["--shot", "input", "a.png", "--state", name])),
                Ok(Request::Shot(Shot {
                    page: Page::Input,
                    kit: false,
                    open: false,
                    scanning: false,
                    picked: false,
                    file: "a.png".into(),
                    scale: 1.0,
                    state,
                    outputs: None,
                    height: None,
                    wallpapers: None,
                    cursors: None,
                    session_cursor: None,
                    select: None,
                    act: None,
                    options: Options::default(),
                })),
                "{name}"
            );
        }
        assert_eq!(ShotState::ALL.len(), 6);
    }

    #[test]
    fn a_flag_given_twice_is_an_error() {
        let cases: [(&[&str], &str); 7] = [
            (&["--no-apply", "--no-apply"], "--no-apply"),
            (
                &["--settings", "a.json", "--settings", "b.json"],
                "--settings",
            ),
            (
                &["--settings", "a.json", "--no-apply", "--settings", "a.json"],
                "--settings",
            ),
            (
                &["--geometry", "a.json", "--geometry", "b.json"],
                "--geometry",
            ),
            (
                &["--shot", "input", "a.png", "--shot", "cursor", "b.png"],
                "--shot",
            ),
            (
                &["--shot", "input", "a.png", "--scale", "1", "--scale", "2"],
                "--scale",
            ),
            (
                &[
                    "--shot", "input", "a.png", "--state", "default", "--state", "default",
                ],
                "--state",
            ),
        ];
        for (list, flag) in cases {
            assert_eq!(parse(&args(list)), Err(format!("{flag} is given twice")));
        }
    }

    #[test]
    fn scale_and_state_are_only_for_a_shot() {
        assert_eq!(
            parse(&args(&["--scale", "1.25"])),
            Err("--scale goes with --shot".into())
        );
        assert_eq!(
            parse(&args(&["--state", "default"])),
            Err("--state goes with --shot".into())
        );
        assert_eq!(
            parse(&args(&[
                "--settings",
                "s.json",
                "--no-apply",
                "--state",
                "unparseable"
            ])),
            Err("--state goes with --shot".into())
        );
    }

    #[test]
    fn help_is_asked_for_alone_or_beside_what_is_valid() {
        assert_eq!(parse(&args(&["--help"])), Ok(Request::Help));
        assert_eq!(parse(&args(&["-h"])), Ok(Request::Help));
        assert_eq!(
            parse(&args(&["--shot", "input", "a.png", "--help"])),
            Ok(Request::Help)
        );
    }

    #[test]
    fn the_usage_names_every_page_and_every_state() {
        for page in Page::ALL {
            assert!(USAGE.contains(page.id()), "{}", page.id());
        }
        for (name, _) in ShotState::ALL {
            assert!(USAGE.contains(name), "{name}");
        }
        assert!(USAGE.contains(&format!("{}x{}", frame::WIDTH, frame::HEIGHT)));
        for flag in ["--settings <file>", "--no-apply", "--geometry <file>"] {
            assert!(USAGE.contains(flag), "{flag}");
        }
    }

    /// The first change over a file that is not there, or holds nothing,
    /// writes the seeded keys with it (`Store::seed`), and the session is
    /// asked for them under --no-apply too, for `settings.get` only reads.
    #[test]
    fn the_usage_says_what_a_new_file_holds_and_what_no_apply_still_asks() {
        assert!(USAGE.contains("or holds nothing is made by the first change"));
        assert!(USAGE.contains("that change and the settings of the ported pages"));
        assert!(USAGE.contains("(input, cursor, layout, wallpaper) and the touchpad's"));
        assert!(USAGE.contains("the cursor theme is Adwaita"));
        assert!(USAGE.contains("still asked for its revision, and for its settings"));
        assert!(crate::ipc::READS.contains(&"settings.get"));
        // And for a raise, which changes neither settings nor displays
        // (`instance.rs`): what it withholds is said as those two.
        assert!(USAGE.contains("nothing that changes its settings or"));
        assert!(USAGE.contains("to bring this window to the front when minkaconf is"));
    }

    /// The one-instance rule (`instance.rs`), and what a second launch
    /// comes to.
    #[test]
    fn the_usage_says_that_one_window_is_open_at_a_time() {
        assert!(USAGE.contains(&format!("$XDG_RUNTIME_DIR/{}.lock", instance::NAME)));
        assert!(USAGE.contains("ends\nat once with status 0 and that window comes to the front"));
        assert!(USAGE.contains("--shot and --help open no\nwindow"));
        assert!(USAGE.contains("0 done, or a window was already open"));
    }

    #[test]
    fn a_named_file_whose_changes_go_to_the_session_is_noted() {
        let socket = Path::new("/run/user/0/shojiwm-test-0.sock");
        let named = |no_apply| Options {
            settings: Some("scratch.json".into()),
            no_apply,
            geometry: None,
        };
        // The one case: a file was named, applying is on, and there is a
        // socket.
        assert_eq!(
            sent_to_the_session(&named(false), Some(socket)).as_deref(),
            Some(
                "changes are saved in scratch.json and sent to the session on \
                 /run/user/0/shojiwm-test-0.sock, which then runs with that file's settings; \
                 --no-apply sends none"
            )
        );
        // Not under --no-apply, not with no socket, and not over the
        // settings in use, which is what the window is for.
        assert_eq!(sent_to_the_session(&named(true), Some(socket)), None);
        assert_eq!(sent_to_the_session(&named(false), None), None);
        assert_eq!(sent_to_the_session(&Options::default(), Some(socket)), None);
        // The usage says the same of --settings.
        assert!(USAGE.contains("Changes are still sent to the session"));
        assert!(USAGE.contains("Give both to touch neither."));
    }

    /// A home directory of a test, with a settings file where the settings
    /// in use would be.
    fn home(s: &Scratch, text: &str) -> (OsString, PathBuf) {
        std::fs::create_dir(s.0.join(".config")).unwrap();
        let file = s.0.join(".config/minka-settings.json");
        std::fs::write(&file, text).unwrap();
        (s.0.clone().into_os_string(), file)
    }

    const SOME: &str = "{\n  \"cursor\": {\n    \"size\": 24\n  }\n}\n";
    const CHANGED: &str = "{\n  \"cursor\": {\n    \"size\": 48\n  }\n}\n";

    fn read(path: &std::path::Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_window_opens_over_the_settings_in_use_and_writes_them() {
        let s = Scratch::new("cli-in-use");
        let (home, file) = home(&s, SOME);
        let mut store = settings(&Options::default(), Some(home));
        assert_eq!(store.path(), Some(file.as_path()));
        assert_eq!(store.what_was_found(), &Found::Settings);
        assert_eq!(store.set("cursor.size", json!(48)), Ok(()));
        assert_eq!(read(&file), CHANGED);
    }

    #[test]
    fn no_apply_alone_writes_no_file() {
        let s = Scratch::new("cli-no-apply");
        let (home, file) = home(&s, SOME);
        let options = Options {
            no_apply: true,
            ..Options::default()
        };
        let mut store = settings(&options, Some(home));
        // The settings in use are what it shows.
        assert_eq!(store.path(), Some(file.as_path()));
        assert_eq!(store.get("cursor.size"), Some(&json!(24)));
        // A change is made, in memory.
        assert_eq!(store.set("cursor.size", json!(48)), Ok(()));
        assert_eq!(store.get("cursor.size"), Some(&json!(48)));
        assert_eq!(read(&file), SOME);
    }

    #[test]
    fn a_settings_file_that_is_named_is_the_one_read_and_written() {
        let s = Scratch::new("cli-named");
        let (home, in_use) = home(&s, SOME);
        let named = s.0.join("scratch.json");
        std::fs::write(&named, "{\"cursor\": {\"size\": 32}}").unwrap();
        for no_apply in [false, true] {
            let options = Options {
                settings: Some(named.clone()),
                no_apply,
                geometry: None,
            };
            let mut store = settings(&options, Some(home.clone()));
            assert_eq!(store.path(), Some(named.as_path()));
            assert_eq!(store.set("cursor.size", json!(48)), Ok(()));
            assert_eq!(read(&named), CHANGED);
            assert_eq!(read(&in_use), SOME);
            std::fs::write(&named, "{\"cursor\": {\"size\": 32}}").unwrap();
        }
        // One that is not there is a missing file at that path. The
        // settings in use are no stand-in for it, and it needs no home.
        let missing = s.0.join("not-there.json");
        let options = Options {
            settings: Some(missing.clone()),
            ..Options::default()
        };
        for home in [Some(home), None] {
            let mut store = settings(&options, home);
            assert_eq!(store.what_was_found(), &Found::Missing);
            assert_eq!(store.get("cursor.size"), None);
            assert_eq!(store.set("cursor.size", json!(48)), Ok(()));
            assert_eq!(read(&missing), CHANGED);
            std::fs::remove_file(&missing).unwrap();
        }
        assert_eq!(read(&in_use), SOME);
    }

    #[test]
    fn without_a_home_and_without_a_file_nothing_can_be_changed() {
        for home in [None, Some(OsString::new())] {
            for no_apply in [false, true] {
                let options = Options {
                    no_apply,
                    ..Options::default()
                };
                let mut store = settings(&options, home.clone());
                assert!(store.read_only());
                assert_eq!(store.path(), None);
                assert!(store.set("cursor.size", json!(48)).is_err());
                assert_eq!(
                    store.complaint().as_deref(),
                    Some(
                        "the settings file has no place: HOME is not set. \
                         No setting can be changed."
                    )
                );
            }
        }
    }
}
