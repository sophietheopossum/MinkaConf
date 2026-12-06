//! `--shot`: one page of the window drawn into a PNG file, for checking the
//! look. It builds the view tree the window builds (`frame::root`), with no
//! window and no compositor: what the window shows of a session is drawn
//! from the state `--state` names, and no socket is opened. The settings it
//! draws are those of the file `--settings` names, and built-in ones when
//! no file is named: never the settings in use. It writes the PNG and
//! nothing else.
//!
//! `--shot kit` draws the setting rows' sample (`kit::sample`) in the frame
//! in place of the pages, in a picture taller than the window, and
//! `--shot kit-open` the same with the menu of its layout field open, as
//! Down opens it from the keys, over the rows under it. `--shot input-open`
//! draws the input page with its layout menu open that way, as tall.
//!
//! The outputs the layout page's note follows are a Zenbook Duo's
//! (`screens::sample`), or those of the file `--outputs` names: a picture
//! opens no Wayland connection for them. `--height` draws a page taller
//! than the window, to show all of a page that scrolls.
//!
//! The wallpaper page looks in no place unless `--wallpapers` names a
//! folder holding the three (`wallpapers::Roots::fixture`), so a picture
//! never reads the machine's. It is drawn once its scan has ended and its
//! pictures are decoded and faded in: the toolkit's headless render waits
//! for the scan's thread and for the decodes (`Ui::wait_for_images`).
//! `--shot wallpaper-scanning` draws it while it looks, for ever.
//!
//! The cursor page looks in no place either unless `--cursors` names a
//! folder holding the four (`xcursor::Dirs::fixture`). It is drawn once its
//! scan has ended, which the headless render waits for as it does the
//! wallpaper page's. `--shot cursor-scanning` draws it while it looks, for
//! ever, and `--session-cursor` names the theme a connected session runs,
//! which the page says when the settings name another.
//!
//! The default apps page reads the applications through the toolkit's index
//! and asks xdg-mime for the defaults in the process's environment, as the
//! window does, so a picture of it is drawn only where the caller has set
//! XDG_CONFIG_HOME, XDG_DATA_HOME and XDG_DATA_DIRS to absolute paths of
//! directories of its own: the index takes a path that is not absolute for
//! none, as the XDG Base Directory spec says, and reads `$HOME`'s in its
//! place. It waits for the index to have been read, and is drawn once the
//! defaults have been asked. `--shot defaults-open` draws it with the menu of
//! its pdf viewer field open, as Down opens it, and `--shot defaults-picked`
//! once Down and Enter have picked the next application in it, which only
//! `--no-apply` keeps from xdg-mime. A picture never sets a default.

use crate::displays;
use crate::frame;
use crate::ipc::{MINIMUM_REVISION, REVISION};
use crate::mime::{AppSource, MimeEnv};
use crate::pages::{Extras, cursor, wallpaper};
use crate::screens;
use crate::state::{AppState, Options, Page, SessionTheme};
use crate::store::{Found, Store};
use crate::theme;
use crate::wallpapers::Roots;
use crate::xcursor::Dirs;
use anti_webui::app::headless;
use anti_webui::core::Ui;
use anti_webui::core::event::{Key, KeyEvent, Modifiers, NamedKey, WindowEvent};
use anti_webui::core::geometry::{PointI, Scale};
use anti_webui::core::platform::{PlatformRequest, PopupParams};
use anti_webui::prelude::{Div, NodeRef, node_ref};
use anti_webui::shell::Output;
use std::cell::Cell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The scales a shot can be drawn at. The window is 780 by 540 logical
/// pixels, so these are pictures from 390 by 270 to 3120 by 2160.
pub const SCALES: std::ops::RangeInclusive<f64> = 0.5..=4.0;

/// What `--shot` takes for the setting rows' sample in place of a page.
pub const KIT: &str = "kit";

/// What `--shot` takes for the sample with its layout field's menu open.
pub const KIT_OPEN: &str = "kit-open";

/// What `--shot` takes for the input page with its layout field's menu
/// open.
pub const INPUT_OPEN: &str = "input-open";

/// What `--shot` takes for the wallpaper page while it looks for pictures.
pub const WALLPAPER_SCANNING: &str = "wallpaper-scanning";

/// What `--shot` takes for the cursor page while it looks for themes.
pub const CURSOR_SCANNING: &str = "cursor-scanning";

/// What `--shot` takes for the default apps page with the menu of its pdf
/// viewer field open.
pub const DEFAULTS_OPEN: &str = "defaults-open";

/// What `--shot` takes for the same once Down and Enter have picked the next
/// application in it.
pub const DEFAULTS_PICKED: &str = "defaults-picked";

/// What `--shot` takes for the displays page during the countdown of a
/// risky change: the TV's 1920x1080 @ 50Hz picked, three seconds in.
pub const DISPLAYS_COUNTDOWN: &str = "displays-countdown";

/// What `--shot` takes for the displays page once HDR has been turned on
/// for the selected output and kept.
pub const DISPLAYS_HDR: &str = "displays-hdr";

/// What a picture of the displays page does before it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplaysAct {
    /// [`DISPLAYS_COUNTDOWN`].
    Countdown,
    /// [`DISPLAYS_HDR`].
    Hdr,
}

/// What a picture of the default apps page needs set in the environment.
pub const XDG_NEEDED: [&str; 3] = ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_DATA_DIRS"];

/// How long a picture of the default apps page waits for the toolkit to have
/// read the applications. It reads them on a thread of its own as it is
/// first asked.
const APPS_WAIT: Duration = Duration::from_secs(5);

/// How high the picture of the setting rows' sample is, in logical pixels:
/// enough for all of its rows, which are taller than the window. A picture
/// of the input page with its layout menu open is as high, for the menu
/// opens under the layout row, 280 high.
pub const KIT_HEIGHT: i32 = 1000;

/// The heights `--height` takes, in logical pixels: from the window's own
/// up.
pub const HEIGHTS: std::ops::RangeInclusive<i32> = frame::HEIGHT..=2000;

/// What `--state` names: what the window is shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotState {
    /// As the window is when it opens: no session connected yet.
    Default,
    /// No session connected, which is the same picture.
    Offline,
    /// A session connected, as new as this window needs.
    Connected,
    /// A session connected whose config is older than this window needs.
    Stale,
    /// The settings file cannot be read as settings.
    Unparseable,
    /// A session connected whose config is older than this window is built
    /// with, and as new as it needs: revision 5, which has no `outputs.get`
    /// and no change on trial (M3).
    OldSession,
}

impl ShotState {
    /// Every state, with the name `--state` takes for it.
    pub const ALL: [(&'static str, ShotState); 6] = [
        ("default", ShotState::Default),
        ("offline", ShotState::Offline),
        ("connected", ShotState::Connected),
        ("stale", ShotState::Stale),
        ("unparseable", ShotState::Unparseable),
        ("old-session", ShotState::OldSession),
    ];

    pub fn named(name: &str) -> Option<ShotState> {
        ShotState::ALL
            .iter()
            .find_map(|&(known, state)| (known == name).then_some(state))
    }

    /// The names `--state` takes, for a usage error.
    pub fn names() -> String {
        ShotState::ALL.map(|(name, _)| name).join(", ")
    }
}

/// A picture the command line asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    /// The page, which is the input page's row for the kit.
    pub page: Page,
    /// `--shot kit`: the setting rows' sample in place of the page.
    pub kit: bool,
    /// `--shot kit-open`, `--shot input-open`, `--shot defaults-open` and
    /// `--shot defaults-picked`: the menu of the layout field open, the
    /// sample's with `kit` and the input page's without, or of the default
    /// apps page's pdf viewer field on that page.
    pub open: bool,
    /// `--shot wallpaper-scanning` and `--shot cursor-scanning`: the page
    /// while it looks.
    pub scanning: bool,
    /// `--shot defaults-picked`: with `open`, the next application of the
    /// default apps page's open menu picked.
    pub picked: bool,
    /// Where the PNG goes.
    pub file: PathBuf,
    /// The output's scale: physical pixels to a logical one.
    pub scale: f64,
    pub state: ShotState,
    /// `--outputs`: a file of the outputs to draw the window with, in place
    /// of a Zenbook Duo's (`screens::read_fixture`).
    pub outputs: Option<PathBuf>,
    /// `--height`: how high the picture is, in logical pixels, in place of
    /// the window's height, or [`KIT_HEIGHT`] for the kit and an open menu.
    pub height: Option<i32>,
    /// `--wallpapers`: the folder holding the wallpaper page's three places
    /// (`wallpapers::Roots::fixture`). With none it looks in no place.
    pub wallpapers: Option<PathBuf>,
    /// `--cursors`: the folder holding the cursor page's four places
    /// (`xcursor::Dirs::fixture`). With none it looks in no place.
    pub cursors: Option<PathBuf>,
    /// `--session-cursor`: the cursor theme the connected session runs.
    pub session_cursor: Option<String>,
    /// `--select`: the output the displays page has selected, in place of
    /// the first it selects by itself.
    pub select: Option<String>,
    /// `--shot displays-countdown` and `displays-hdr`.
    pub act: Option<DisplaysAct>,
    /// The safe mode flags. Of these a picture reads the settings file.
    pub options: Options,
}

/// The picture's size in physical pixels, and the scale as the toolkit holds
/// it (in 120ths, as Wayland's fractional scale is), so the two agree.
pub fn size(scale: f64) -> (u32, u32, f64) {
    sized(scale, frame::HEIGHT)
}

/// The same for the kit: the window's width, and [`KIT_HEIGHT`] high.
pub fn kit_size(scale: f64) -> (u32, u32, f64) {
    sized(scale, KIT_HEIGHT)
}

/// The same for a picture `height` logical pixels high.
pub fn sized(scale: f64, height: i32) -> (u32, u32, f64) {
    let scale = Scale::from_f64(scale).as_f64();
    let px = |logical: i32| (logical as f64 * scale).round() as u32;
    (px(frame::WIDTH), px(height), scale)
}

/// The settings a shot draws. The file `--settings` names is read as the
/// window reads it and is not written. With no file the settings are
/// built in: a sample, or for [`ShotState::Unparseable`] a sample of a file
/// that is cut off.
///
/// A state the file does not give is an error: a picture of a file that is
/// fine does not show what the window does with one that is not.
pub fn settings(state: ShotState, options: &Options) -> Result<Store, String> {
    let Some(file) = &options.settings else {
        return Ok(match state {
            ShotState::Unparseable => Store::sample_unparseable(),
            _ => Store::sample(),
        });
    };
    let store = Store::load(file).unwritten();
    // Why the file gives no unparseable state, if it gives none.
    let no_such_state = match store.what_was_found() {
        Found::Unusable(_) => None,
        Found::Settings => Some("can be read as settings"),
        Found::Missing => Some("is not there"),
        Found::Empty => Some("has nothing in it"),
    };
    match (state, no_such_state) {
        (ShotState::Unparseable, Some(why)) => Err(format!(
            "{} {why}, so there is no unparseable state of it to draw",
            file.display()
        )),
        _ => Ok(store),
    }
}

/// The window's view tree on `page`, over the settings in `store` and with
/// `outputs`, with what `state` says of the session already in the window's
/// state, so it is drawn settled. No link to a session is started, and the
/// wallpaper page and the cursor page look in no place.
pub fn view(
    state: ShotState,
    page: Page,
    store: Store,
    options: &Options,
    outputs: Vec<Output>,
) -> Div {
    frame::root(window_state(state, page, store, options, outputs))
}

/// The same on the displays page, with `select` selected if it is given.
/// `made` is given the window's state, for what the picture does before it
/// is drawn ([`act`]).
pub fn displays_view(
    state: ShotState,
    store: Store,
    options: &Options,
    select: Option<&str>,
    made: &Cell<Option<AppState>>,
) -> Div {
    let app = window_state(state, Page::Displays, store, options, Vec::new());
    if let Some(name) = select {
        app.displays.selected.set(name.to_owned());
    }
    made.set(Some(app));
    frame::root(app)
}

/// What a picture of the displays page does before it is drawn, on the
/// window `ui` whose state is `app`. A picture talks to no session, so a
/// risky change is the store's, and counts down as on an older session.
pub fn act(ui: &mut Ui, app: AppState, act: DisplaysAct) -> Result<(), String> {
    match act {
        DisplaysAct::Countdown => {
            let made = crate::pages::displays::pick_mode(
                app,
                "HDMI-A-3",
                serde_json::json!({ "width": 1920, "height": 1080, "refreshRate": 50 }),
            );
            if !made {
                return Err("the TV's 1920x1080 @ 50Hz could not be picked".into());
            }
            let anchor = app
                .displays
                .guard
                .with_untracked(|guard| guard.as_ref().map(|guard| guard.anchor))
                .ok_or("no countdown ran")?;
            // Each tick half a second after it is due, which is half a
            // second before the next: the toolkit arms a timer from the real
            // time it is armed at, later than the tick's own time by as long
            // as this thread was kept waiting in between.
            for k in 1..=3 {
                ui.tick(anchor + displays::TICK * k + displays::TICK / 2);
                ui.update();
            }
        }
        DisplaysAct::Hdr => {
            if !crate::pages::displays::hdr_toggled(app, true) {
                return Err("HDR could not be turned on for the selected output".into());
            }
            ui.update();
            displays::keep(app);
            ui.update();
        }
    }
    Ok(())
}

/// The same, with the wallpaper page looking in the three places of the
/// folder `wallpapers` names, and begun as `start` says.
pub fn wallpaper_view(
    state: ShotState,
    store: Store,
    options: &Options,
    wallpapers: Option<&Path>,
    start: wallpaper::Start,
) -> Div {
    let app = window_state(state, Page::Wallpaper, store, options, Vec::new());
    if let Some(dir) = wallpapers {
        app.wallpaper_roots.set(Roots::fixture(dir));
    }
    frame::root_with(
        app,
        Extras {
            wallpaper: start,
            ..Extras::default()
        },
    )
}

/// The same on the cursor page, looking in the four places of the folder
/// `cursors` names and begun as `start` says, with the session running
/// `session_cursor` if one is given.
pub fn cursor_view(
    state: ShotState,
    store: Store,
    options: &Options,
    cursors: Option<&Path>,
    session_cursor: Option<&str>,
    start: cursor::Start,
) -> Div {
    let app = window_state(state, Page::Cursor, store, options, Vec::new());
    if let Some(dir) = cursors {
        app.cursor_dirs.set(Dirs::fixture(dir));
    }
    if let Some(theme) = session_cursor {
        app.session_theme.set(SessionTheme::Named(theme.to_owned()));
    }
    frame::root_with(
        app,
        Extras {
            cursor: start,
            ..Extras::default()
        },
    )
}

/// The same on the default apps page, which takes the applications from
/// `apps` and runs xdg-mime in `mime`, the input of its pdf viewer field
/// given to `input` if there is one. It is shown, so it starts asking at
/// once.
pub fn defaults_view(
    state: ShotState,
    store: Store,
    options: &Options,
    apps: AppSource,
    mime: MimeEnv,
    input: Option<NodeRef>,
) -> Div {
    let app = window_state(state, Page::Defaults, store, options, Vec::new());
    app.app_source.set(apps);
    app.mime_env.set(mime);
    frame::root_with(
        app,
        Extras {
            defaults_input: input,
            ..Extras::default()
        },
    )
}

/// Whether the environment `var` reads has what a picture of the default
/// apps page needs: [`XDG_NEEDED`], each set to an absolute path, and every
/// entry of XDG_DATA_DIRS one, so none is empty. The toolkit's index takes
/// a path that is not absolute for none (anti-webui-wayland-shell apps.rs,
/// `env_dir` and `data_dirs`) and reads the user's directories in its place,
/// where xdg-mime would read it from the working directory. The error says
/// which are not.
pub fn xdg_set(var: impl Fn(&str) -> Option<OsString>) -> Result<(), String> {
    let absolute = |key: &str| {
        var(key).is_some_and(|value| {
            if key == "XDG_DATA_DIRS" {
                std::env::split_paths(&value).all(|dir| dir.is_absolute())
            } else {
                Path::new(&value).is_absolute()
            }
        })
    };
    let wrong: Vec<&str> = XDG_NEEDED
        .into_iter()
        .filter(|key| !absolute(key))
        .collect();
    if wrong.is_empty() {
        return Ok(());
    }
    Err(format!(
        "a picture of the default apps page reads the applications and the defaults of the \
         XDG directories in the environment: set XDG_CONFIG_HOME, XDG_DATA_HOME and \
         XDG_DATA_DIRS to absolute paths ({} {} not)",
        wrong.join(", "),
        if wrong.len() == 1 { "is" } else { "are" }
    ))
}

/// Waits until `loaded` says that the applications have been read, for
/// `wait` at most.
pub fn wait_for_apps(loaded: impl Fn() -> bool, wait: Duration) -> Result<(), String> {
    let end = Instant::now() + wait;
    while !loaded() {
        if Instant::now() >= end {
            return Err(format!(
                "the applications were not read within {} s",
                wait.as_secs_f32()
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Shows the popup `p` asks for as a platform would: below its anchor, by
/// its gap, as wide and high as it wants. Nothing moves one that does not
/// fit (anti-webui-app headless.rs).
pub fn place(ui: &mut Ui, p: &PopupParams) {
    ui.handle_event(WindowEvent::PopupConfigured {
        id: p.id,
        origin: PointI::new(
            p.anchor.x - p.geometry.x,
            p.anchor.bottom() + p.gap - p.geometry.y,
        ),
        size: p.wanted,
    });
}

/// Shows the menu that [`open_menu`] opened as a platform would, below its
/// field ([`place`]), then picks the option after the one lit, as Down and
/// Enter do.
pub fn pick_next(ui: &mut Ui) {
    for request in ui.take_requests() {
        if let PlatformRequest::ShowPopup(p) = request {
            place(ui, &p);
        }
    }
    ui.update();
    let key = |ui: &mut Ui, named: NamedKey, pressed: bool| {
        ui.handle_event(WindowEvent::Key(KeyEvent {
            key: Key::Named(named),
            text: None,
            modifiers: Modifiers::default(),
            pressed,
            repeat: false,
        }));
        ui.update();
    };
    // The Down that opened it is let go first.
    key(ui, NamedKey::ArrowDown, false);
    for named in [NamedKey::ArrowDown, NamedKey::Enter] {
        key(ui, named, true);
        key(ui, named, false);
    }
}

/// The same on the input page, the input of its layout field given to
/// `layout_input`.
pub fn input_view(
    state: ShotState,
    store: Store,
    options: &Options,
    outputs: Vec<Output>,
    layout_input: NodeRef,
) -> Div {
    frame::root_with(
        window_state(state, Page::Input, store, options, outputs),
        Extras {
            layout_input: Some(layout_input),
            ..Extras::default()
        },
    )
}

/// The same with the setting rows' sample in place of the pages, the input
/// of its layout field given to `layout_input` if there is one.
pub fn kit_view(
    state: ShotState,
    store: Store,
    options: &Options,
    layout_input: Option<NodeRef>,
) -> Div {
    frame::kit_root(
        window_state(state, Page::Input, store, options, Vec::new()),
        layout_input,
    )
}

/// Opens the menu of the dropdown whose input is `input` as the keys open
/// it: the focus on the field, then Down. The menu opens on the option of
/// the value, in view.
pub fn open_menu(ui: &mut Ui, input: NodeRef) {
    input.focus();
    ui.update();
    ui.handle_event(WindowEvent::Key(KeyEvent {
        key: Key::Named(NamedKey::ArrowDown),
        text: None,
        modifiers: Modifiers::default(),
        pressed: true,
        repeat: false,
    }));
    ui.update();
}

/// The window's state for a picture, as `state` says, with `outputs`.
fn window_state(
    state: ShotState,
    page: Page,
    store: Store,
    options: &Options,
    outputs: Vec<Output>,
) -> AppState {
    theme::install();
    let app = AppState::new(page, store, options);
    app.outputs.set(outputs);
    match state {
        ShotState::Connected => {
            app.connected.set(true);
            app.revision.set(Some(REVISION));
        }
        ShotState::Stale => {
            app.connected.set(true);
            app.revision.set(Some(MINIMUM_REVISION - 1));
        }
        ShotState::OldSession => {
            app.connected.set(true);
            app.revision.set(Some(MINIMUM_REVISION));
        }
        ShotState::Default | ShotState::Offline | ShotState::Unparseable => {}
    }
    app
}

/// The size of the picture `shot` draws, as [`size`] gives it: as high as
/// `--height` says, or else as the window, or as [`KIT_HEIGHT`] for the kit
/// and for a layout menu that is open. The default apps page's pdf viewer
/// menu opens inside the window's height while it is short: its field ends
/// about 410 down the 540, which leaves room for three compact rows, and
/// nothing moves a menu that does not fit ([`place`]), so a longer one needs
/// `--height`.
pub fn picture_size(shot: &Shot) -> (u32, u32, f64) {
    match shot.height {
        Some(height) => sized(shot.scale, height),
        None if shot.kit || (shot.open && shot.page == Page::Input) => kit_size(shot.scale),
        None => size(shot.scale),
    }
}

/// Draws the shot and writes its file. The error says what failed, and
/// names the file.
pub fn write(shot: &Shot) -> Result<(), String> {
    write_with(shot, |key| std::env::var_os(key))
}

/// The same, with the environment that `var` reads in place of the
/// process's for what a picture of the default apps page needs of it.
fn write_with(shot: &Shot, var: impl Fn(&str) -> Option<OsString>) -> Result<(), String> {
    let (width, height, scale) = picture_size(shot);
    let defaults = shot.page == Page::Defaults && !shot.kit;
    if defaults {
        xdg_set(var)?;
        if shot.picked && !shot.options.no_apply {
            return Err(format!(
                "{DEFAULTS_PICKED} draws a pick, which only --no-apply keeps from xdg-mime"
            ));
        }
        wait_for_apps(|| AppSource::Index.loaded(), APPS_WAIT)?;
    }
    let store = settings(shot.state, &shot.options)?;
    let outputs = match &shot.outputs {
        Some(file) => screens::read_fixture(file)?,
        None => screens::sample(),
    };
    let (state, page, kit, options) = (shot.state, shot.page, shot.kit, &shot.options);
    let (start, cursor_start) = if shot.scanning {
        (wallpaper::Start::Held, cursor::Start::Held)
    } else {
        (wallpaper::Start::Scan, cursor::Start::Scan)
    };
    let wallpapers = shot.wallpapers.as_deref();
    let (cursors, session_cursor) = (shot.cursors.as_deref(), shot.session_cursor.as_deref());
    let picked = shot.picked;
    let select = shot.select.clone();
    let drawn = if page == Page::Displays && !kit && (shot.act.is_some() || select.is_some()) {
        let made: Rc<Cell<Option<AppState>>> = Rc::default();
        let app = made.clone();
        let wanted = shot.act;
        let failed: Rc<Cell<Option<String>>> = Rc::default();
        let failure = failed.clone();
        let view = move || displays_view(state, store, options, select.as_deref(), &made);
        let drive = move |ui: &mut Ui| {
            if let (Some(app), Some(wanted)) = (app.get(), wanted)
                && let Err(why) = act(ui, app, wanted)
            {
                failure.set(Some(why));
            }
        };
        let drawn = if wanted == Some(DisplaysAct::Countdown) {
            // A moment: three seconds in, and a second of frames on, which the dialog opens in.
            headless::render_driven_rgba(width, height, scale, view, move |ui| {
                drive(ui);
                let start = Instant::now();
                for frame in 1..=60 {
                    let now = start + Duration::from_millis(16 * frame);
                    ui.animate(now);
                    ui.update();
                    ui.paint(now);
                }
            })
        } else {
            headless::render_with_popups_rgba(width, height, scale, view, drive)
        };
        drawn.and_then(|rgba| match failed.take() {
            Some(why) => Err(why.into()),
            None => Ok(rgba),
        })
    } else if shot.open {
        // The input is made with the view, in its tree, and focused once
        // the view is built.
        let input: Rc<Cell<Option<NodeRef>>> = Rc::default();
        let (made, opened) = (input.clone(), Rc::new(Cell::new(false)));
        let done = opened.clone();
        headless::render_with_popups_rgba(
            width,
            height,
            scale,
            move || {
                let field = node_ref();
                made.set(Some(field));
                if kit {
                    kit_view(state, store, options, Some(field))
                } else if defaults {
                    defaults_view(
                        state,
                        store,
                        options,
                        AppSource::Index,
                        MimeEnv::Process,
                        Some(field),
                    )
                } else {
                    input_view(state, store, options, outputs, field)
                }
            },
            move |ui| {
                if let Some(field) = input.get() {
                    if defaults {
                        // The defaults first, so the menu opens on the
                        // application its row shows.
                        ui.wait_for_images(Duration::from_secs(30));
                    }
                    open_menu(ui, field);
                    if picked {
                        pick_next(ui);
                    }
                    done.set(true);
                }
            },
        )
        .and_then(|rgba| {
            if opened.get() {
                Ok(rgba)
            } else if defaults {
                Err("the pdf viewer field was not built".into())
            } else {
                Err("the layout field was not built".into())
            }
        })
    } else {
        headless::render_rgba(width, height, scale, move || {
            if kit {
                kit_view(state, store, options, None)
            } else if page == Page::Wallpaper {
                wallpaper_view(state, store, options, wallpapers, start)
            } else if page == Page::Cursor {
                cursor_view(state, store, options, cursors, session_cursor, cursor_start)
            } else if defaults {
                defaults_view(
                    state,
                    store,
                    options,
                    AppSource::Index,
                    MimeEnv::Process,
                    None,
                )
            } else {
                view(state, page, store, options, outputs)
            }
        })
    };
    let rgba = drawn.map_err(|e| {
        if kit {
            format!("the kit could not be drawn: {e}")
        } else {
            format!("the {} page could not be drawn: {e}", page.id())
        }
    })?;
    headless::write_png(&shot.file, width, height, &rgba)
        .map_err(|e| format!("{} could not be written: {e}", shot.file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Scratch;

    /// A picture of the displays page over a geometry fixture, the TV
    /// selected, and what each act does to it before it is drawn: the
    /// countdown three seconds in, the store's way (a picture talks to no
    /// session), and HDR on and kept.
    #[test]
    fn a_picture_of_the_displays_page_acts_before_it_is_drawn() {
        use anti_webui::core::geometry::SizeI;
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/src/fixtures");
        for (act_on, geometry) in [
            (DisplaysAct::Countdown, "outputs.json"),
            (DisplaysAct::Hdr, "outputs-tv4k.json"),
        ] {
            let options = Options {
                settings: Some(format!("{fixtures}/settings-displays.json").into()),
                geometry: Some(format!("{fixtures}/{geometry}").into()),
                ..Options::default()
            };
            let store = settings(ShotState::Connected, &options).unwrap();
            let made: Rc<Cell<Option<AppState>>> = Rc::default();
            let into = made.clone();
            let opts = options.clone();
            let mut ui = Ui::new(move || {
                displays_view(ShotState::Connected, store, &opts, Some("HDMI-A-3"), &into)
            });
            ui.handle_event(WindowEvent::Resized {
                size: SizeI::new(780, 1000),
                scale: Scale::ONE,
            });
            ui.update();
            let app = made.get().unwrap();
            assert_eq!(app.displays.selected.get_untracked(), "HDMI-A-3");
            assert!(app.displays.live.get_untracked().is_some());
            act(&mut ui, app, act_on).unwrap();
            match act_on {
                DisplaysAct::Countdown => {
                    assert_eq!(app.displays.seconds_left(), 9);
                    assert_eq!(
                        app.effective()["displays"]["HDMI-A-3"]["resolution"]["refreshRate"],
                        serde_json::json!(50)
                    );
                }
                DisplaysAct::Hdr => {
                    assert!(!app.displays.counting());
                    assert_eq!(
                        app.effective()["displays"]["HDMI-A-3"]["hdr"],
                        serde_json::json!(true)
                    );
                    assert!(!app.displays.hdr_note.get_untracked().is_empty());
                }
            }
            // The file is never written.
            let file = std::fs::read(format!("{fixtures}/settings-displays.json")).unwrap();
            assert_eq!(file, include_bytes!("fixtures/settings-displays.json"));
        }
    }
    use crate::theme::*;

    #[test]
    fn a_shot_is_the_windows_size_at_its_scale() {
        assert_eq!(size(1.0), (780, 540, 1.0));
        assert_eq!(size(1.25), (975, 675, 1.25));
        assert_eq!(size(2.0), (1560, 1080, 2.0));
        // A scale the toolkit cannot hold is the nearest it can: 160/120.
        let (width, height, scale) = size(1.33);
        assert_eq!((width, height), (1040, 720));
        assert!((scale - 4.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn the_kit_is_the_windows_width_and_taller() {
        assert_eq!(kit_size(1.0), (780, KIT_HEIGHT as u32, 1.0));
        assert_eq!(kit_size(1.25), (975, 1250, 1.25));
        const { assert!(KIT_HEIGHT > frame::HEIGHT) };
    }

    /// A shot of `page` as the command line makes it, writing `file`.
    fn shot_of(page: Page, file: PathBuf) -> Shot {
        Shot {
            page,
            kit: false,
            open: false,
            scanning: false,
            picked: false,
            file,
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
        }
    }

    #[test]
    fn a_picture_is_as_high_as_it_is_asked_to_be() {
        assert_eq!(sized(1.25, 700), (975, 875, 1.25));
        assert_eq!(sized(1.0, 2000), (780, 2000, 1.0));
        assert_eq!(*HEIGHTS.start(), frame::HEIGHT);
        let page = shot_of(Page::Input, "i.png".into());
        assert_eq!(picture_size(&page), size(1.0));
        let open = Shot {
            open: true,
            ..page.clone()
        };
        assert_eq!(picture_size(&open), kit_size(1.0));
        let kit = Shot {
            kit: true,
            ..page.clone()
        };
        assert_eq!(picture_size(&kit), kit_size(1.0));
        // The default apps page's menu opens inside the window.
        let defaults = Shot {
            open: true,
            ..shot_of(Page::Defaults, "d.png".into())
        };
        assert_eq!(picture_size(&defaults), size(1.0));
        let picked = Shot {
            picked: true,
            ..defaults.clone()
        };
        assert_eq!(picture_size(&picked), size(1.0));
        for shot in [page, open, kit, defaults, picked] {
            let tall = Shot {
                height: Some(700),
                scale: 1.25,
                ..shot
            };
            assert_eq!(picture_size(&tall), (975, 875, 1.25));
        }
    }

    #[test]
    fn outputs_that_cannot_be_read_are_an_error_that_names_their_file() {
        let s = Scratch::new("shot-outputs");
        let (picture, outputs) = (s.0.join("layout.png"), s.0.join("outputs.json"));
        std::fs::write(&outputs, "[{\"name\": \"DP-1\"}]").unwrap();
        let shot = Shot {
            outputs: Some(outputs.clone()),
            ..shot_of(Page::Layout, picture.clone())
        };
        let err = write(&shot).unwrap_err();
        assert!(
            err.starts_with(&format!("{}: output 1 needs", outputs.display())),
            "{err}"
        );
        assert!(!picture.exists());
        let missing = Shot {
            outputs: Some(s.0.join("missing.json")),
            ..shot_of(Page::Layout, picture.clone())
        };
        assert!(write(&missing).unwrap_err().contains("missing.json"));
        assert!(!picture.exists());
    }

    #[test]
    fn a_picture_shows_the_outputs_it_is_given() {
        use crate::pages::layout::{DUO, GENERAL};
        let drawn = |outputs: Vec<Output>| {
            let mut ui = Ui::new(move || {
                view(
                    ShotState::Default,
                    Page::Layout,
                    Store::sample(),
                    &Options::default(),
                    outputs,
                )
            });
            ui.handle_event(WindowEvent::Resized {
                size: anti_webui::core::geometry::SizeI::new(frame::WIDTH, frame::HEIGHT),
                scale: Scale::ONE,
            });
            ui.update();
            ui.paint(std::time::Instant::now())
        };
        let says = crate::drive::says;
        let duo = drawn(screens::sample());
        assert!(says(&duo, TEXT_FAINT, 10.0, DUO));
        assert!(!says(&duo, TEXT_FAINT, 10.0, GENERAL));
        let general = drawn(vec![screens::output("eDP-1", 1536, 864)]);
        assert!(says(&general, TEXT_FAINT, 10.0, GENERAL));
        assert_eq!(crate::ipc::tests::STARTED.get(), 0, "no link");
    }

    /// What the wallpaper page draws with no GPU in a picture of the
    /// window's size, once its scan and its pictures are done: how many
    /// tiles, lines of notes and progress bars.
    fn wallpaper_drawn(
        wallpapers: Option<PathBuf>,
        start: wallpaper::Start,
    ) -> (usize, usize, usize) {
        use crate::drive::{quads, runs, shader_rects};
        let mut ui = Ui::new(move || {
            wallpaper_view(
                ShotState::Default,
                Store::sample(),
                &Options::default(),
                wallpapers.as_deref(),
                start,
            )
        });
        ui.handle_event(WindowEvent::Resized {
            size: anti_webui::core::geometry::SizeI::new(frame::WIDTH, frame::HEIGHT),
            scale: Scale::ONE,
        });
        ui.update();
        ui.wait_for_images(std::time::Duration::from_secs(10));
        ui.update();
        let scene = ui.paint(std::time::Instant::now());
        let tiles = quads(&scene)
            .iter()
            .filter(|q| (q.rect.width, q.rect.height) == (172, 104))
            .count();
        let notes: std::collections::BTreeSet<i32> = runs(&scene)
            .iter()
            .filter(|r| r.color == color(TEXT_MUTED).snapped() && r.size == 11.0)
            .flat_map(|r| r.glyphs.iter().map(|g| g.y.round() as i32))
            .collect();
        let bars = shader_rects(&scene)
            .iter()
            .filter(|r| (r.width, r.height) == (240, 4))
            .count();
        (tiles, notes.len(), bars)
    }

    #[test]
    fn a_picture_of_the_wallpaper_page_looks_only_where_it_is_told() {
        use crate::pages::wallpaper::{Start, tests::WALKS};
        let walks = || WALKS.with(Cell::get);
        let s = Scratch::new("shot-wallpapers");
        // No folder named: no place, nothing found, and no walk at all.
        assert_eq!(wallpaper_drawn(None, Start::Scan), (0, 2, 0));
        assert_eq!(walks(), 0);
        // A folder that is not there is not an error: it has nothing in it.
        let missing = s.0.join("missing");
        assert_eq!(
            wallpaper_drawn(Some(missing.clone()), Start::Scan),
            (0, 2, 0)
        );
        assert_eq!(walks(), 1);
        assert!(!missing.exists());
        // What is in the folder named.
        crate::wallpapers::tests::touch(&s.0, "places/user/A.png");
        crate::wallpapers::tests::touch(&s.0, "places/wallpapers/P/contents/images/1x1.png");
        let places = s.0.join("places");
        assert_eq!(
            wallpaper_drawn(Some(places.clone()), Start::Scan),
            (2, 0, 0)
        );
        assert_eq!(walks(), 2);
        // Held: looking, with the bar, no note, and no place read.
        assert_eq!(wallpaper_drawn(Some(places), Start::Held), (0, 0, 1));
        assert_eq!(walks(), 2);
        assert_eq!(crate::ipc::tests::STARTED.get(), 0, "no link");
    }

    /// What the cursor page draws with no GPU in a picture of the window's
    /// size, once its scan is done, over the sample settings (Adwaita): how
    /// many cards, progress bars and lines in `warnAmber`.
    fn cursor_drawn(
        cursors: Option<PathBuf>,
        session: Option<&str>,
        start: cursor::Start,
    ) -> (usize, usize, usize) {
        use crate::drive::{quads, runs, shader_rects};
        let session = session.map(str::to_owned);
        let mut ui = Ui::new(move || {
            cursor_view(
                ShotState::Connected,
                Store::sample(),
                &Options::default(),
                cursors.as_deref(),
                session.as_deref(),
                start,
            )
        });
        ui.handle_event(WindowEvent::Resized {
            size: anti_webui::core::geometry::SizeI::new(frame::WIDTH, frame::HEIGHT),
            scale: Scale::ONE,
        });
        ui.update();
        ui.wait_for_images(Duration::from_secs(10));
        ui.update();
        let scene = ui.paint(Instant::now());
        let cards = quads(&scene)
            .iter()
            .filter(|q| {
                q.background == color(SURFACE).snapped()
                    && q.rect.width == 576
                    && q.radii == [8.0; 4]
                    && q.rect.height > 46
            })
            .count();
        let bars = shader_rects(&scene)
            .iter()
            .filter(|r| (r.width, r.height) == (240, 4))
            .count();
        let amber = runs(&scene)
            .iter()
            .filter(|r| r.color == color(WARN_AMBER).snapped() && r.size == 10.0)
            .count();
        (cards, bars, amber)
    }

    #[test]
    fn a_picture_of_the_cursor_page_looks_only_where_it_is_told() {
        use crate::pages::cursor::{Start, tests::SCANS};
        let scans = || SCANS.with(Cell::get);
        let s = Scratch::new("shot-cursors");
        // No folder named: no place, nothing found, and no scan at all.
        assert_eq!(cursor_drawn(None, None, Start::Scan), (0, 0, 0));
        assert_eq!(scans(), 0);
        // A folder that is not there is not an error: it has nothing in it.
        let missing = s.0.join("missing");
        assert_eq!(
            cursor_drawn(Some(missing.clone()), None, Start::Scan),
            (0, 0, 0)
        );
        assert_eq!(scans(), 1);
        assert!(!missing.exists());
        // What is in the folder named: one theme.
        crate::xcursor::tests::cursor(&s.0.join("fx/usr/T/cursors"), "a", [1, 2, 3, 255]);
        let fx = s.0.join("fx");
        assert_eq!(cursor_drawn(Some(fx.clone()), None, Start::Scan), (1, 0, 0));
        // A session that runs another theme than the settings' Adwaita.
        assert_eq!(
            cursor_drawn(Some(fx.clone()), Some("T"), Start::Scan),
            (1, 0, 1)
        );
        assert_eq!(
            cursor_drawn(Some(fx.clone()), Some("Adwaita"), Start::Scan),
            (1, 0, 0)
        );
        assert_eq!(scans(), 4);
        // Held: looking, with the bar, and no place read.
        assert_eq!(cursor_drawn(Some(fx), None, Start::Held), (0, 1, 0));
        assert_eq!(scans(), 4);
        assert_eq!(crate::ipc::tests::STARTED.get(), 0, "no link");
    }

    #[test]
    fn a_state_is_found_by_its_name() {
        assert_eq!(ShotState::named("default"), Some(ShotState::Default));
        assert_eq!(
            ShotState::named("unparseable"),
            Some(ShotState::Unparseable)
        );
        assert_eq!(ShotState::named("Default"), None);
        assert_eq!(ShotState::named(""), None);
        let names: Vec<&str> = ShotState::ALL.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                "default",
                "offline",
                "connected",
                "stale",
                "unparseable",
                "old-session"
            ]
        );
        for (name, state) in ShotState::ALL {
            assert_eq!(ShotState::named(name), Some(state));
        }
    }

    /// The boxes of a colour that a state's view paints, with no GPU: each
    /// with its place and size in a window at scale 1.
    fn boxes(state: ShotState, hex: u32) -> Vec<(i32, i32, i32, i32)> {
        use anti_webui::core::Ui;
        use anti_webui::core::event::WindowEvent;
        use anti_webui::core::geometry::SizeI;
        use anti_webui::core::scene::{Primitive, Scene};
        fn of(scene: &Scene, hex: u32, all: &mut Vec<(i32, i32, i32, i32)>) {
            for p in &scene.primitives {
                match p {
                    Primitive::Quad(q)
                        if q.background == color(hex).snapped() && !q.rect.is_empty() =>
                    {
                        all.push((q.rect.x, q.rect.y, q.rect.width, q.rect.height));
                    }
                    Primitive::Layer(l) => of(&l.content, hex, all),
                    _ => {}
                }
            }
        }
        let store = settings(state, &Options::default()).unwrap();
        let mut ui = Ui::new(move || {
            view(
                state,
                Page::Input,
                store,
                &Options::default(),
                screens::sample(),
            )
        });
        ui.handle_event(WindowEvent::Resized {
            size: SizeI::new(frame::WIDTH, frame::HEIGHT),
            scale: Scale::from_f64(1.0),
        });
        ui.update();
        // The one frame a picture is drawn from: nothing is played first.
        let mut all = Vec::new();
        of(&ui.paint(std::time::Instant::now()), hex, &mut all);
        all
    }

    #[test]
    fn a_state_of_the_session_is_drawn_settled_and_from_no_socket() {
        // The dot is the box 7 by 7, and a bar over the pages starts at the
        // column's right edge.
        let dot =
            |boxes: &[(i32, i32, i32, i32)]| boxes.iter().any(|b| (b.0, b.2, b.3) == (14, 7, 7));
        let bar = |boxes: &[(i32, i32, i32, i32)]| boxes.contains(&(172, 0, 608, 34));
        for (state, connected, stale) in [
            (ShotState::Default, false, false),
            (ShotState::Offline, false, false),
            (ShotState::Connected, true, false),
            (ShotState::Stale, true, true),
            (ShotState::Unparseable, false, false),
        ] {
            let (red, dim) = (boxes(state, RED), boxes(state, RED_DIM));
            assert_eq!(dot(&dim), connected, "{state:?}: {dim:?}");
            assert_eq!(dot(&red), !connected, "{state:?}: {red:?}");
            // The bar of a file that cannot be used is the same box.
            assert_eq!(
                bar(&dim),
                stale || state == ShotState::Unparseable,
                "{state:?}: {dim:?}"
            );
        }
        // And no link to a session was started for any of them, with a
        // socket or without: the ten views above are all this thread built.
        assert_eq!(crate::ipc::tests::STARTED.get(), 0);
    }

    #[test]
    fn with_no_file_a_shot_draws_built_in_settings() {
        let none = Options::default();
        for state in [
            ShotState::Default,
            ShotState::Offline,
            ShotState::Connected,
            ShotState::Stale,
        ] {
            let store = settings(state, &none).unwrap();
            assert_eq!(store.path(), None);
            assert_eq!(store.trouble(), None);
            assert!(store.get("input.touchpad.tapToClick").is_some());
        }
        let store = settings(ShotState::Unparseable, &none).unwrap();
        assert!(store.read_only());
        assert!(store.trouble().is_some());
        // --no-apply and --geometry change nothing in that.
        let safe = Options {
            settings: None,
            no_apply: true,
            geometry: Some("outputs.json".into()),
        };
        assert_eq!(settings(ShotState::Default, &safe).unwrap().path(), None);
    }

    #[test]
    fn a_shot_draws_the_file_it_is_given_and_never_writes_it() {
        let s = Scratch::new("shot-settings");
        let named = |file: &std::path::Path| Options {
            settings: Some(file.to_owned()),
            ..Options::default()
        };
        // A file that is fine: drawn as it opens, and no unparseable state.
        let fine = s.0.join("fine.json");
        std::fs::write(&fine, "{\"cursor\": {\"size\": 32}}").unwrap();
        let mut store = settings(ShotState::Default, &named(&fine)).unwrap();
        assert_eq!(store.get("cursor.size"), Some(&serde_json::json!(32)));
        assert_eq!(store.set("cursor.size", serde_json::json!(48)), Ok(()));
        assert_eq!(
            std::fs::read(&fine).unwrap(),
            b"{\"cursor\": {\"size\": 32}}"
        );
        assert_eq!(
            settings(ShotState::Unparseable, &named(&fine)).unwrap_err(),
            format!(
                "{} can be read as settings, so there is no unparseable state of it to draw",
                fine.display()
            )
        );
        // A file that is missing is not unparseable either, and the error
        // says that it is missing: a mistyped name is the likely cause.
        let missing = s.0.join("missing.json");
        assert_eq!(
            settings(ShotState::Unparseable, &named(&missing)).unwrap_err(),
            format!(
                "{} is not there, so there is no unparseable state of it to draw",
                missing.display()
            )
        );
        assert!(settings(ShotState::Default, &named(&missing)).is_ok());
        assert!(!missing.exists());
        // Nor is a file of nothing but blank space, which the window opens
        // over as over a missing one.
        let blank = s.0.join("blank.json");
        std::fs::write(&blank, " \n").unwrap();
        assert_eq!(
            settings(ShotState::Unparseable, &named(&blank)).unwrap_err(),
            format!(
                "{} has nothing in it, so there is no unparseable state of it to draw",
                blank.display()
            )
        );
        assert!(settings(ShotState::Default, &named(&blank)).is_ok());
        assert_eq!(std::fs::read(&blank).unwrap(), b" \n");

        // A file that is not settings: the state it gives, under either name.
        let bad = s.0.join("bad.json");
        std::fs::write(&bad, "{ \"cursor\": ").unwrap();
        for state in [ShotState::Unparseable, ShotState::Default] {
            let store = settings(state, &named(&bad)).unwrap();
            assert!(store.read_only());
            assert_eq!(
                store.trouble().as_deref(),
                Some(
                    "bad.json:1:12 is not valid JSON \
                     — nothing can be changed: fix it and reopen MinkaConf"
                )
            );
        }
        assert_eq!(std::fs::read(&bad).unwrap(), b"{ \"cursor\": ");
    }

    /// What an open menu's picture opens, with no GPU, in a picture as high
    /// as the kit's: the menu of the layout field `view` gives the input of
    /// to its argument, by the keys, on the layout of the settings, English
    /// (US), in view and in the chosen colour; and below its field, as wide
    /// as it, and in the picture.
    fn opens_the_layout_menu_on_its_layout_in_view(view: impl FnOnce(NodeRef) -> Div + 'static) {
        use crate::drive::quads;
        use anti_webui::core::geometry::SizeI;
        let input: Rc<Cell<Option<NodeRef>>> = Rc::default();
        let made = input.clone();
        let mut ui = Ui::new(move || {
            let layout = node_ref();
            made.set(Some(layout));
            view(layout)
        });
        let (width, height, _) = kit_size(1.0);
        ui.handle_event(WindowEvent::Resized {
            size: SizeI::new(width as i32, height as i32),
            scale: Scale::ONE,
        });
        ui.handle_event(WindowEvent::Focused(true));
        ui.update();
        open_menu(&mut ui, input.get().expect("the layout field was built"));
        let shown: Vec<_> = ui
            .take_requests()
            .into_iter()
            .filter_map(|r| match r {
                PlatformRequest::ShowPopup(p) => Some(p),
                _ => None,
            })
            .collect();
        assert_eq!(shown.len(), 1, "the menu");
        let p = &shown[0];
        assert!(p.wanted.height <= 280, "{:?}", p.wanted);
        assert!(p.anchor.width > 280, "{:?}", p.anchor);
        assert!(p.anchor.bottom() + p.gap + p.wanted.height <= height as i32);
        place(&mut ui, p);
        ui.update();
        let start = std::time::Instant::now();
        let mut frame = None;
        for t in (0..=1500).step_by(16) {
            let now = start + std::time::Duration::from_millis(t);
            ui.animate(now);
            ui.update();
            frame = Some(ui.paint_frame(now));
        }
        let popups = frame.expect("a frame").popups;
        assert_eq!(popups.len(), 1);
        let fill = anti_webui_md3e::color_scheme().tertiary_container.snapped();
        let chosen: Vec<_> = quads(&popups[0].1)
            .into_iter()
            .filter(|q| q.background == fill && q.rect.height == 32)
            .collect();
        assert_eq!(chosen.len(), 1, "{chosen:?}");
        let (g, q) = (p.geometry, chosen[0].rect);
        assert!(
            q.x >= g.x
                && q.y >= g.y
                && q.right() <= g.right()
                && q.bottom() <= g.y + p.wanted.height,
            "{q:?} in {g:?}, {} high",
            p.wanted.height
        );
        assert!(crate::drive::says(
            &popups[0].1,
            GROUND,
            13.0,
            "English (US)  —  us"
        ));
    }

    /// `--shot kit-open`: the sample's menu, on English (US), the 15th of
    /// its 27 layouts, which is past the menu's 280 unless it scrolls.
    #[test]
    fn the_open_kit_shows_the_layout_menu_on_its_layout_in_view() {
        opens_the_layout_menu_on_its_layout_in_view(|layout| {
            kit_view(
                ShotState::Default,
                Store::sample(),
                &Options::default(),
                Some(layout),
            )
        });
    }

    /// `--shot input-open`: the input page's menu, of every layout of
    /// evdev.lst, on English (US), the 35th of 99 on 28/11/2026. Where the
    /// machine has no evdev.lst the menu has nothing to open.
    #[test]
    fn the_open_input_page_shows_the_layout_menu_on_its_layout_in_view() {
        if !std::path::Path::new(crate::xkb::EVDEV_LST).exists() {
            println!("{} is not there: no menu to open", crate::xkb::EVDEV_LST);
            return;
        }
        opens_the_layout_menu_on_its_layout_in_view(|layout| {
            input_view(
                ShotState::Default,
                Store::sample(),
                &Options::default(),
                screens::sample(),
                layout,
            )
        });
    }

    #[test]
    fn a_picture_of_the_default_apps_page_needs_the_xdg_directories_set() {
        let all = |key: &str| Some(OsString::from(format!("/scratch/{key}")));
        assert_eq!(xdg_set(all), Ok(()));
        // More than one data directory, each absolute.
        let two = |key: &str| match key {
            "XDG_DATA_DIRS" => Some(OsString::from("/scratch/a:/scratch/b")),
            _ => all(key),
        };
        assert_eq!(xdg_set(two), Ok(()));
        let err = xdg_set(|_| None).unwrap_err();
        assert_eq!(
            err,
            "a picture of the default apps page reads the applications and the defaults of the \
             XDG directories in the environment: set XDG_CONFIG_HOME, XDG_DATA_HOME and \
             XDG_DATA_DIRS to absolute paths (XDG_CONFIG_HOME, XDG_DATA_HOME, XDG_DATA_DIRS \
             are not)"
        );
        for wrong in XDG_NEEDED {
            // Unset, empty, and a path that is not absolute, which the
            // toolkit's index would take for none and read the user's.
            let mut values = vec![None, Some(OsString::new()), Some("data".into())];
            if wrong == "XDG_DATA_DIRS" {
                // An entry that is not absolute, or empty, among others.
                values.extend(
                    ["/scratch/a:data", "/scratch/a::/scratch/b", "/scratch/a:"]
                        .map(|v| Some(v.into())),
                );
            }
            for value in values {
                let err = xdg_set(|key| {
                    if key == wrong {
                        value.clone()
                    } else {
                        all(key)
                    }
                })
                .unwrap_err();
                assert!(
                    err.ends_with(&format!("({wrong} is not)")),
                    "{value:?}: {err}"
                );
            }
        }
    }

    #[test]
    fn a_picture_waits_for_the_applications_and_gives_up() {
        let start = Instant::now();
        let calls = Cell::new(0);
        assert_eq!(
            wait_for_apps(
                || {
                    calls.set(calls.get() + 1);
                    calls.get() > 3
                },
                Duration::from_secs(5)
            ),
            Ok(())
        );
        assert_eq!(calls.get(), 4);
        let err = wait_for_apps(|| false, Duration::from_millis(30)).unwrap_err();
        assert_eq!(err, "the applications were not read within 0.03 s");
        assert!(start.elapsed() >= Duration::from_millis(30));
    }

    /// `write` refuses a picture of the default apps page before it reads
    /// anything: with the XDG directories not set to absolute paths, and
    /// for `defaults-picked` without `--no-apply`. Were it not to, it would
    /// panic where the applications are read (`AppSource::loaded` in a test).
    #[test]
    fn a_picture_of_the_default_apps_page_is_refused_before_anything_is_read() {
        let s = Scratch::new("shot-defaults-refused");
        let picture = s.0.join("defaults.png");
        let all = |key: &str| Some(s.0.join(key).into_os_string());
        for open in [false, true] {
            let shot = Shot {
                open,
                ..shot_of(Page::Defaults, picture.clone())
            };
            let err = write_with(&shot, |_| None).unwrap_err();
            assert!(
                err.starts_with("a picture of the default apps page reads"),
                "{err}"
            );
            let err = write_with(&shot, |key| {
                if key == "XDG_DATA_HOME" {
                    Some("data".into())
                } else {
                    all(key)
                }
            })
            .unwrap_err();
            assert!(err.ends_with("(XDG_DATA_HOME is not)"), "{err}");
            assert!(!picture.exists());
        }
        let picked = Shot {
            open: true,
            picked: true,
            ..shot_of(Page::Defaults, picture.clone())
        };
        assert_eq!(
            write_with(&picked, all).unwrap_err(),
            format!("{DEFAULTS_PICKED} draws a pick, which only --no-apply keeps from xdg-mime")
        );
        assert!(!picture.exists());
    }

    /// `--shot defaults-open` and `defaults-picked` with no GPU, over the
    /// fixture's applications and xdg-mime run in its directories: the pdf
    /// viewer's menu opens on the default, the long name, and Down and Enter
    /// then pick Vellum, which `--no-apply` keeps from xdg-mime.
    #[test]
    fn the_default_apps_menu_opens_on_the_default_and_the_next_is_picked() {
        use crate::drive::says;
        use crate::mime::tests::{Fixture, candidates};
        use crate::pages::defaults::NOT_WRITTEN;
        use anti_webui::core::geometry::SizeI;
        let f = Fixture::new("shot-defaults-menu");
        f.defaults(&[("application/pdf", "aardvark.desktop")]);
        let before = std::fs::read(f.mimeapps()).unwrap();
        for picked in [false, true] {
            let options = Options {
                no_apply: true,
                ..Options::default()
            };
            let (apps, mime) = (AppSource::Fixed(Rc::new(candidates())), f.env());
            let input: Rc<Cell<Option<NodeRef>>> = Rc::default();
            let made = input.clone();
            let mut ui = Ui::new(move || {
                let field = node_ref();
                made.set(Some(field));
                defaults_view(
                    ShotState::Default,
                    Store::sample(),
                    &options,
                    apps,
                    mime,
                    Some(field),
                )
            });
            ui.handle_event(WindowEvent::Resized {
                size: SizeI::new(frame::WIDTH, frame::HEIGHT),
                scale: Scale::ONE,
            });
            ui.handle_event(WindowEvent::Focused(true));
            ui.update();
            ui.wait_for_images(Duration::from_secs(30));
            open_menu(&mut ui, input.get().expect("the pdf viewer field"));
            if picked {
                pick_next(&mut ui);
            } else {
                let shown: Vec<_> = ui
                    .take_requests()
                    .into_iter()
                    .filter_map(|r| match r {
                        PlatformRequest::ShowPopup(p) => Some(p),
                        _ => None,
                    })
                    .collect();
                assert_eq!(shown.len(), 1, "the menu");
                let p = &shown[0];
                // Below the pdf viewer's field, in the window.
                assert!(p.anchor.y > 370 && p.anchor.y < 420, "{:?}", p.anchor);
                assert!((290..=298).contains(&p.anchor.x), "{:?}", p.anchor);
                assert!(p.anchor.bottom() + p.gap + p.wanted.height <= frame::HEIGHT);
                place(&mut ui, p);
            }
            let start = Instant::now();
            let mut frame = None;
            for t in (0..=1500).step_by(16) {
                let now = start + Duration::from_millis(t);
                ui.animate(now);
                ui.update();
                frame = Some(ui.paint_frame(now));
            }
            let frame = frame.expect("a frame");
            if picked {
                assert!(frame.popups.is_empty(), "the menu closed");
                assert!(says(&frame.window, TEXT, 13.0, "Vellum"));
                assert!(says(
                    &frame.window,
                    TEXT_FAINT,
                    10.0,
                    &format!("pdf documents{NOT_WRITTEN}")
                ));
            } else {
                assert_eq!(frame.popups.len(), 1);
                let menu = &frame.popups[0].1;
                // The default lit, as a menu opened by the keys has it (its
                // name is longer than the menu is wide), and the ghost that
                // is not to be shown not offered.
                let aardvark = crate::drive::mono_glyphs("Aardvark Document", 13.0);
                assert!(
                    crate::drive::runs(menu)
                        .iter()
                        .any(|r| r.color == color(GROUND).snapped()
                            && r.size == 13.0
                            && r.glyphs
                                .iter()
                                .map(|g| g.id)
                                .collect::<Vec<_>>()
                                .starts_with(&aardvark)),
                    "the default, lit"
                );
                assert!(says(menu, TEXT, 13.0, "Vellum"));
                assert!(!says(menu, TEXT, 13.0, "Ghost"));
            }
        }
        // Nothing was written.
        assert_eq!(std::fs::read(f.mimeapps()).unwrap(), before);
    }

    /// The colour of a pixel, as 0xRRGGBB.
    fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> u32 {
        let i = ((y * width + x) * 4) as usize;
        (rgba[i] as u32) << 16 | (rgba[i + 1] as u32) << 8 | rgba[i + 2] as u32
    }

    // This one draws on a GPU device, so it is ignored in a plain
    // `cargo test`. Run it alone and in software:
    //
    //   env -u WAYLAND_DISPLAY -u DISPLAY WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 \
    //       __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
    //       cargo test -p minkaconf -- --ignored --test-threads=1 shot::tests::render
    #[test]
    #[ignore = "renders on the GPU: run alone, as the comment says"]
    fn render_the_frame_in_the_qmls_colours() {
        let (width, height, scale) = size(1.0);
        let rgba = headless::render_rgba(width, height, scale, || {
            view(
                ShotState::Default,
                Page::Input,
                Store::sample(),
                &Options::default(),
                screens::sample(),
            )
        })
        .expect("a picture");
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        // The first destination starts at 50: the margin, the brand row and
        // the gap. It is 36 high, with ends of a radius of 18.
        let y0 = 50;
        for (x, y, token, what) in [
            (5, 5, SURFACE, "the column"),
            (170, 300, SURFACE, "the column beside its line"),
            (171, 300, LINE, "the column's line"),
            (172, 300, GROUND, "the page beside the line"),
            (476, 3, GROUND, "the top of the page"),
            (100, y0 + 3, RED, "the destination that shows"),
            (17, y0 + 17, RED, "its round left end"),
            (16, y0 + 2, SURFACE, "outside its round left end"),
            (12, y0, SURFACE, "outside its corner"),
            (100, y0 + 43, SURFACE, "the next destination, not lit"),
            (17, 518, RED, "the dot, with no session"),
        ] {
            assert_eq!(
                pixel(&rgba, width, x, y),
                token,
                "{what}, at ({x}, {y}): #{:06x} and not #{token:06x}",
                pixel(&rgba, width, x, y)
            );
        }
    }

    // Ignored and run as the one above, for the same reason.
    #[test]
    #[ignore = "renders on the GPU: run alone, as the comment says"]
    fn render_the_bar_over_a_file_that_cannot_be_used() {
        let (width, height, scale) = size(1.0);
        let rgba = headless::render_rgba(width, height, scale, || {
            view(
                ShotState::Unparseable,
                Page::Input,
                Store::sample_unparseable(),
                &Options::default(),
                screens::sample(),
            )
        })
        .expect("a picture");
        for (x, y, token, what) in [
            (172, 0, RED_DIM, "the bar's first pixel, beside the column"),
            (779, 0, RED_DIM, "the bar's last pixel"),
            (476, 3, RED_DIM, "the bar"),
            (190, 33, RED_DIM, "the bar's last row"),
            (190, 34, GROUND, "the page under the bar"),
            (476, 36, GROUND, "the page under the bar"),
            (171, 3, LINE, "the column's line beside the bar"),
            (170, 3, SURFACE, "the column beside its line"),
            (100, 53, RED, "the destination that shows"),
            (17, 518, RED, "the dot, with no session"),
        ] {
            assert_eq!(
                pixel(&rgba, width, x, y),
                token,
                "{what}, at ({x}, {y}): #{:06x} and not #{token:06x}",
                pixel(&rgba, width, x, y)
            );
        }
    }

    // Ignored and run as the two above, for the same reason. The pixels are
    // those of parity-frame.md, section G: the dot at (17, 518), the bar at
    // (476, 3) and the page under it at (476, 36).
    #[test]
    #[ignore = "renders on the GPU: run alone, as the comment says"]
    fn render_the_states_of_the_session() {
        let (width, height, scale) = size(1.0);
        for (state, dot, top, what) in [
            (ShotState::Offline, RED, GROUND, "offline"),
            (ShotState::Connected, RED_DIM, GROUND, "connected"),
            (ShotState::Stale, RED_DIM, RED_DIM, "stale"),
        ] {
            let rgba = headless::render_rgba(width, height, scale, || {
                view(
                    state,
                    Page::Input,
                    Store::sample(),
                    &Options::default(),
                    screens::sample(),
                )
            })
            .expect("a picture");
            for (x, y, token, part) in [
                (17, 518, dot, "the dot"),
                (476, 3, top, "the top of the page"),
                (476, 36, GROUND, "the page 36 down"),
                (172, 0, top, "the first pixel right of the column"),
                (779, 33, top, "the last pixel of where the bar is"),
                (779, 34, GROUND, "under where the bar is"),
                (171, 3, LINE, "the column's line"),
                (100, 53, RED, "the destination that shows"),
            ] {
                assert_eq!(
                    pixel(&rgba, width, x, y),
                    token,
                    "{what}: {part}, at ({x}, {y}): #{:06x} and not #{token:06x}",
                    pixel(&rgba, width, x, y)
                );
            }
        }
    }
}
