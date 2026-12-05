# MinkaConf

MinkaDE's settings window. It is an AntiWebUI app in Rust: the `minkaconf`
library crate here (`Cargo.toml`, `src/`), with md3e's compact controls in
the Proustite palette, run by MinkaDE's one binary under the name
`minkaconf`. The window is 780x540 and its app id is `MinkaConf`. Closing it
ends the app. `src/lib.rs` says which file does what.

## Pages

- **input**: pointer speed and acceleration profile, natural scrolling for
  the mouse and for the touchpad, tap to click, disable while typing,
  touchpad scroll speed, and the keyboard's layout and variant (from
  evdev.lst).
- **cursor**: the cursor's size (16, 20, 24, 32 or 48) and its theme, each
  installed theme a card with a picture of its cursors.
- **displays**: the outputs as tiles to drag into place, with snapping, and
  for the selected output its mode, scale, mirroring, on or off, HDR and
  subpixel layout. A risky change (a mode, mirroring, turning an output on
  or off, HDR) counts down 12 seconds and is undone unless it is kept.
- **layout**: which outputs carry the shell (auto, zenbook duo or general)
  and whether there are virtual desktops.
- **wallpaper**: the pictures in `~/Pictures/wallpapers`,
  `/usr/share/backgrounds` and `/usr/share/wallpapers`, or no wallpaper.
- **default apps**: the application that opens each of eight kinds of file
  (web browser, email, file manager, text editor, pdf viewer, image viewer,
  video player, music player), read and set with `xdg-mime` (xdg-utils).

## Starting it

- **From the start menu**: the minkade package installs
  `dist/MinkaConf.desktop`, whose `Exec` is
  `/usr/lib/minka/minka-keep --once minkaconf`. The keeper runs it once,
  does not restart it, and appends what it notes to
  `~/.local/state/minka/minkaconf.log`. An entry of the same name in
  `~/.local/share/applications` takes the package's place in the menu.
- **In a terminal**: `minkaconf` (`/usr/bin/minkaconf`, a link to
  `/usr/bin/minka`). Its notes, `--help` and a usage error print there.
- **From a build**: `cargo build --profile release-fast -p minka`, then
  `target/release-fast/minka minkaconf`. Give it `--settings <file>` and
  `--no-apply` to try it without touching the settings in use or the
  session.

## Flags

`minkaconf --help` prints the whole usage (`src/cli.rs`). An argument it
does not know, a flag without its value or a flag given twice is an error
with exit status 2, and nothing is started.

- `--settings <file>`: read and write this settings file instead of
  `~/.config/minka-settings.json`. Changes are still sent to the session.
- `--no-apply`: send the compositor nothing that changes its settings or
  its displays, write no file but the one `--settings` names (with none,
  changes stay in memory), and set no default application. The compositor
  is still asked for its revision and its settings, and to raise the window
  when MinkaConf is started again.
- `--geometry <file>`: take the outputs from a saved reply to `outputs.get`
  or `debug.geometry` instead of the session.
- `--shot <page> <file.png>`: draw one page into a PNG and exit, for
  checking the look. It opens no window, talks to no compositor and never
  draws `~/.config/minka-settings.json`. It takes `--scale`, `--height`,
  `--state`, `--outputs`, `--wallpapers`, `--cursors`, `--session-cursor`
  and `--select`, and the three flags above.

Exit status: 0 done, or a window was already open; 1 the window or the
picture failed; 2 usage.

## The settings file and the session

The settings are `~/.config/minka-settings.json`, the file the compositor
reads when a session starts. MinkaConf reads it when the window opens, and
opening the window writes nothing. Every change writes the file, whole or
not at all, and keeps the keys MinkaConf does not know, except a display
change on trial (below), which is written when it is kept. A file that cannot
be read as settings is never written: a bar across the window says so. A
file that is not there, or holds nothing, starts from the session's
settings (MinkaConf's defaults when offline) for the keys of the input,
cursor, layout and wallpaper pages, and the first change writes those with
it.

The session is the compositor's IPC socket,
`$XDG_RUNTIME_DIR/shojiwm-$WAYLAND_DISPLAY.sock`. On every connection
MinkaConf asks `minka.revision` and `settings.get`. After every change that
was saved it sends the whole settings object as `settings.apply`, so the
change is in effect at once; nothing is applied when the window opens or
connects. The displays page also asks for the outputs and sends its risky
changes as described below. With no socket, or no compositor on it, the dot
in the column says "offline — saved only", and the settings take effect at
the next session. A default application is not a setting: a pick runs
`xdg-mime default`, which writes `mimeapps.list`.

A session whose config is revision 6 has `outputs.get` and `displays.try`,
`displays.keep` and `displays.undo`: the displays page takes the outputs
and whether each mode fits its link from the compositor, and a risky change
is held on trial by the compositor, which undoes it at the deadline or when
MinkaConf goes away, closed or crashed. A session of revision 5 has
neither: the page reads `debug.geometry`, works out the link fits itself,
and guards a risky change with its own countdown, which undoes it when the
window is closed but not if MinkaConf crashes. Below revision 5 a bar says
the session is older than MinkaConf; the settings are still sent.

## One window

One MinkaConf window is open in a session at a time: the window holds
`$XDG_RUNTIME_DIR/minkaconf.lock` (`minka-instance`), whichever build it
is. Started while one is open, MinkaConf ends at once with status 0 and
says so in two notes: that one is running, with its PID, and that this
launch ends, with the options it was given and did not use. The window
that is open then raises itself: it asks the compositor for its window by
app id (`workspaces.get`) and activates it (`windows.activate`), which
restores it when it is minimised and switches to its desktop when another
is shown. Nothing is sent when it is in front already (focused, not
minimised, on the desktop that is shown, and not a tile), since an activate
would then minimise it. `--no-apply` does not hold this back. `--shot`,
`--help` and a usage error never take the lock, so they run beside an open
window.

The lock is held while the window is open, not while the process runs.
When the window has closed, MinkaConf may still wait for the default apps
job that ran at that moment (a pick's `xdg-mime default`, then the
`xdg-mime query` runs that read what is set), and it gives the lock up
before that wait: started in that time, MinkaConf opens a new window. The
process that waits writes no settings, applies nothing to the session and
starts no `xdg-mime default`. Picks that were still waiting their turn
when the window closed are not made (4/12/2026): each is a line in the log
(`~/.local/state/minka/minkaconf.log`) that says which application was not
set for which types because the window closed first. Made after it, one
could land after a newer pick in a window opened since.

## The QML app

The Quickshell app this crate is the port of was in this directory
(`shell.qml`, `modules/`, `services/`, `scripts/` and the `Proustite`
link) and installed as `/usr/share/minka/MinkaConf`. It was deleted on
5/12/2026, and the minkade package installs only the desktop entry from
here. The comments in `src/` cite the QML by file and line
(`InputPage.qml:95`): each is a line of that tree as it was in MinkaConf's
commit 9d8be76, the last that holds it
(`git show 9d8be76:modules/InputPage.qml`).
