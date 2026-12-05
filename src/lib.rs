//! MinkaConf, Minka's settings window, on AntiWebUI.
//!
//! This crate is the port of the Quickshell app that was beside it
//! (`shell.qml`, `modules/`, `services/`, `scripts/`) until it was deleted
//! on 5/12/2026, which is "the QML" in these comments. A file and line they
//! cite (`InputPage.qml:95`, `xcursor-previews.py:21`) is of that tree as it
//! was in MinkaConf's commit 9d8be76, the last that holds it. The desktop
//! entry (`dist/MinkaConf.desktop`) starts this crate, through
//! `minka-keep --once`, which keeps what it notes in
//! `~/.local/state/minka/minkaconf.log`. The port is to look and behave as
//! the QML did, so the sizes, colours and motion here are the QML's, each
//! with the line it comes from.
//!
//! The window's frame (`frame.rs`) has the navigation column with its six
//! destinations, the session dot with its caption, and the six pages
//! (`pages.rs`), which are all built when the window opens and hidden while
//! another shows. The input page, the cursor page, the layout page, the
//! wallpaper page and the default apps page are ported (`pages/input.rs`,
//! `pages/cursor.rs`, `pages/layout.rs`, `pages/wallpaper.rs`,
//! `pages/defaults.rs`), and so is the displays page (`pages/displays.rs`),
//! whose state and changes are `displays.rs` and its maths the outputs, the
//! drag of a tile and what it commits (`arrange.rs`), and the modes, the
//! link and HDR, and the subpixel layout (`modes.rs`). A risky display
//! change is held on trial by a session of revision 6, which undoes it if
//! the window goes, and guarded by the store's countdown otherwise; the
//! countdown is an md3e dialog in the frame. The cursor page
//! looks for cursor themes and reads a picture of each cursor
//! (`xcursor.rs`) the first time it is shown, off the UI thread, and so
//! does the wallpaper page for pictures (`wallpapers.rs`);
//! the default apps page reads the applications and asks xdg-mime for the
//! defaults (`mime.rs`) then too. What lasts as long as the window
//! (`state.rs`) is made in the window's root, so hiding a page ends
//! nothing. The colours are Proustite's and the controls md3e's compact
//! ones (`theme.rs`).
//!
//! The pages are made of the setting rows in `kit.rs`: a switch, a slider,
//! a choice and a dropdown, each the QML's row with an md3e control in it,
//! reading the store and changing it as the QML's components did. A row
//! shows its key's default from `defaults.rs` while the settings lack the
//! key. The input page's layouts come from evdev.lst (`xkb.rs`), and the
//! layout page's note on what "auto" picks from the outputs (`screens.rs`).
//! `--shot kit` draws the rows on the input page with a row of each other
//! kind under it.
//!
//! The settings (`store.rs`) are read from the file the compositor reads,
//! `~/.config/minka-settings.json`, when the window opens, and every change
//! writes it: whole or not at all, and a file that cannot be read as
//! settings is never written, which the window says in a bar over the
//! pages. Opening the window writes nothing. A file that is not there, or
//! holds nothing, starts from the session's settings, or from the defaults,
//! for the keys of the ported pages (the wallpaper from the session's only),
//! and its first change writes those with it.
//!
//! The session (`ipc.rs`) is talked to on the compositor's IPC socket: the
//! dot in the column says whether it is connected, a bar over the pages
//! says when its config is older than this window needs, and every change
//! that was saved is sent to it whole as `settings.apply`. With no socket
//! in the environment the window is offline and the settings are saved
//! only.
//!
//! The command line (`cli.rs`): with no arguments the window opens, and
//! closing it ends the process. `--shot <page> <file.png>` draws one page of
//! the same view tree into a picture instead (`shot.rs`), with no window and
//! no compositor, for checking the look. `--settings <file>`, `--no-apply`
//! and `--geometry <file>` are for trying the window without touching the
//! settings in use or the session. An argument it does not know is an
//! error, so a mistyped flag never opens the window.
//!
//! What the window must agree on with the compositor's config and with the
//! shell is not written here a second time. It comes from the
//! `minka-settings` crate: where the settings file is, the ScreenPad rule
//! and how `shell.wallpaper` and `workspaces.enabled` are read, and, in a
//! file of the compositor's config that the crate builds too
//! (`minka_settings::shared`), the config's revision, the input defaults,
//! the dock's names and the cursor's fallback and rules.
//!
//! One window is open in a session at a time (`instance.rs`): the window
//! claims `$XDG_RUNTIME_DIR/minkaconf.lock`, a launch that finds it held
//! ends at once, and the window that holds it raises itself by asking the
//! compositor (`minka_ipc::raise`). The claim is given up when the window
//! has closed, so a launch opens a window even while the process still
//! waits for xdg-mime. A picture never claims.

mod arrange;
mod cli;
mod defaults;
mod displays;
#[cfg(test)]
mod drive;
mod frame;
mod instance;
mod ipc;
mod kit;
mod mime;
mod modes;
mod pages;
mod screens;
mod shot;
mod state;
mod store;
mod theme;
mod wallpapers;
mod xcursor;
mod xkb;

use std::process::ExitCode;

/// What MinkaDE's one binary runs as `minkaconf`.
pub fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    ExitCode::from(cli::run(&args))
}
