//! The window and its frame, as the QML's `shell.qml` lays it out: a column
//! on the left with the brand, the six destinations and the session dot,
//! then the pages, with a bar over them while the session is too old for
//! this window, and another while something is wrong with the settings
//! file. There is no header bar, footer or menu.
//!
//! Sizes are logical pixels and every one is the QML's, with its line in
//! `shell.qml`. The six destinations are md3e's compact drawer items in
//! place of the QML's rows (Sophie's pick, 28/11/2026); the rest of the
//! column is plain views in Proustite's tokens, and the line down its side
//! is md3e's.

use crate::ipc;
use crate::kit;
use crate::mime::{AppSource, MimeEnv};
use crate::pages;
use crate::screens;
use crate::state::{AppState, Options, Page};
use crate::store::Store;
use crate::theme::*;
use crate::wallpapers::Roots;
use crate::xcursor::Dirs;
use anti_webui::prelude::*;
use anti_webui_md3e::components::{DrawerItemStyle, styled_drawer_item, vertical_divider};
use std::path::PathBuf;

/// The window's title (shell.qml:14).
pub const TITLE: &str = "MinkaConf";
/// The app id, which the dock matches against `MinkaConf.desktop`. The QML
/// sets none, so its window has Quickshell's.
pub const APP_ID: &str = "MinkaConf";
/// The window's first size (shell.qml:25-26). As in the QML it has no
/// smallest and no largest size.
pub const WIDTH: i32 = 780;
pub const HEIGHT: i32 = 540;

/// The column on the left (shell.qml:38).
const SIDEBAR_W: f32 = 172.0;
/// Around what the column holds, left, right and top (shell.qml:53).
const SIDEBAR_MARGIN: f32 = 12.0;
/// Between the brand and the destinations, and between destinations
/// (shell.qml:54).
const SIDEBAR_GAP: f32 = 4.0;

/// Between the brand's glyph and its name (shell.qml:57).
const BRAND_GAP: f32 = 7.0;
/// The font that draws the brand's glyph. The QML names no family for it
/// (shell.qml:60-64), and U+2756 is in neither Qt's default font here (Noto
/// Sans) nor Roboto Flex, so Qt goes down fontconfig's list to the first
/// font that has it, which here is DejaVu Sans (`fc-match -s sans-serif`,
/// 27/11/2026). The toolkit's own fallback takes Noto Sans CJK's glyph, which
/// is a whole em wide where DejaVu's is 0.9, so the family is named. Where
/// DejaVu Sans is not installed the toolkit's fallback draws the glyph.
const BRAND_GLYPH_FAMILY: &str = "DejaVu Sans";
/// The line Qt gives the glyph, and how far under the line's top DejaVu's own
/// line starts. Qt makes a line with a glyph from a fallback font as tall as
/// the taller of the two fonts, the font asked for and the one that draws. At
/// 16 px Noto Sans's ascent and descent are 17.10 and 4.69 and DejaVu Sans's
/// 14.85 and 3.77 (their hhea tables), so the line is 22 high with its
/// baseline 17.10 down, 2.25 lower than DejaVu alone would have it. Worked
/// out from the font files, not measured on the QML window.
const BRAND_GLYPH_LINE: f32 = 22.0;
const BRAND_GLYPH_DROP: f32 = 2.25;
/// The brand row: its taller text and the 12 under it (`bottomPadding`,
/// shell.qml:58).
const BRAND_H: f32 = BRAND_GLYPH_LINE + 12.0;

/// Where the first destination starts, down from the column's top: under
/// the margin, the brand row and the gap, which is 50, as the QML's first
/// row (shell.qml:53-54, :58).
const ITEMS_TOP: f32 = SIDEBAR_MARGIN + BRAND_H + SIDEBAR_GAP;
/// A destination is as wide as the QML's rows (shell.qml:92-94): the column
/// inside its margins, which is 148.
const ITEM_W: f32 = SIDEBAR_W - 2.0 * SIDEBAR_MARGIN;
/// Where a destination's label starts, where a QML row's does
/// (shell.qml:115), level with the session dot's caption.
const ITEM_LABEL_X: f32 = 16.0;

/// The session dot's row: this far from the column's left and bottom edges
/// (shell.qml:137), the dot and its caption this far apart (shell.qml:138).
const HEALTH_MARGIN: f32 = 14.0;
const HEALTH_GAP: f32 = 7.0;

/// A bar over the pages is this high (shell.qml:171) while its text is one
/// line. md3e has no banner, so it is a plain box.
const BANNER_H: f32 = 34.0;
/// Around a bar's text. The QML's one bar sets none and its text never
/// wraps (shell.qml:175-181 has no `wrapMode`), and the session's bar here
/// is the same: one line of 12 px in a bar of 34, so these do not show.
/// They show in the settings file's bar, which the QML does not have and
/// which can hold a long file name, once its text is longer than the bar is
/// wide: the text then wraps, stays the page's margin (16,
/// modules/InputPage.qml:76-80) from the bar's sides, and has the page's
/// spacing (8) over and under it.
const BANNER_PAD_X: f32 = 16.0;
const BANNER_PAD_Y: f32 = 8.0;

/// What the bar says while the session's config is older than this window
/// needs. The QML's bar read "session config is older than MinkaConf —
/// reinstall ShojiWM and start a new session" (shell.qml:177), from when
/// the compositor was installed by itself. It now comes with MinkaConf in
/// the minkade package, and the session keeps the build it started with:
/// so it is older when it started before the package was upgraded, which a
/// new session cures, or when this MinkaConf is a build newer than the
/// package, which has then to be published and installed first.
pub const STALE: &str =
    "session config is older than MinkaConf — log in again, or publish and install minkade first";

/// Where the pages look for what they show: the wallpaper page's places and
/// the cursor page's, the applications the default apps page offers and the
/// environment it runs xdg-mime in. The window is given the machine's; a
/// test and a picture never are.
pub struct Places {
    pub wallpapers: Roots,
    pub cursors: Dirs,
    pub apps: AppSource,
    pub mime: MimeEnv,
}

/// Opens the window over the settings in `store` and runs until it is
/// closed, which ends the app as the QML's `onClosed: Qt.quit()` does
/// (shell.qml:24). `socket` is the session's IPC socket, if there is one,
/// and `places` where the pages look. A pick of the default apps page whose
/// xdg-mime still runs is waited for once the window has gone, and the
/// picks that had not started are dropped and said in the log, by the
/// caller (`cli::run_as`, `pages::defaults::finish`), which gives the
/// one-instance lock up first. The error is the toolkit's: no compositor to
/// open a window on, or no GPU to draw with.
pub fn open(
    store: Store,
    options: Options,
    socket: Option<PathBuf>,
    places: Places,
) -> Result<(), String> {
    App::new()
        .title(TITLE)
        .app_id(APP_ID)
        .size(WIDTH, HEIGHT)
        .run(move || window(store, &options, socket, places))
        .map_err(|e| format!("the window could not run: {e}"))
}

/// What the window's root builds. The state, the link to the session and
/// the following of the outputs are made here, in the root, so they last
/// as long as the window and no page owns them. The wallpaper places, the
/// cursor places, the applications and xdg-mime's environment are set here
/// and nowhere else in the window: a test builds [`linked`] or [`root`],
/// which leave them none.
fn window(store: Store, options: &Options, socket: Option<PathBuf>, places: Places) -> Div {
    let (state, root) = linked(store, options, socket);
    let Places {
        wallpapers,
        cursors,
        apps,
        mime,
    } = places;
    state.wallpaper_roots.set(wallpapers);
    state.cursor_dirs.set(cursors);
    state.app_source.set(apps);
    state.mime_env.set(mime);
    screens::follow(state);
    root
}

/// All that [`window`] builds but the following of the outputs, which
/// opens the toolkit's own Wayland connection: the window's state, linked
/// to the session on `socket`, and its root. A test builds this, and no
/// Wayland connection.
fn linked(store: Store, options: &Options, socket: Option<PathBuf>) -> (AppState, Div) {
    install();
    let state = AppState::new(Page::default(), store, options);
    ipc::start(state, socket);
    (state, root(state))
}

/// Everything in the window. The texts take the font's own line height, as
/// Qt's do, and none can be selected or wraps in the column, as none can in
/// the QML.
pub fn root(state: AppState) -> Div {
    root_with(state, pages::Extras::default())
}

/// The same, with what a picture asks of the pages (`pages::Extras`): the
/// input of the input page's layout field given to a `NodeRef`, which
/// `--shot input-open` draws, the wallpaper page's or the cursor page's scan
/// held, which `--shot wallpaper-scanning` and `cursor-scanning` draw, or
/// the input of the default apps page's pdf viewer field, which `--shot
/// defaults-open` draws.
pub fn root_with(state: AppState, extras: pages::Extras) -> Div {
    // Closing the window while a display change counts down undoes it
    // first (H1, `displays::on_close`).
    on_close_request(move |request| crate::displays::on_close(state, request));
    framed(
        state,
        Page::ALL.map(|page| pages::page(state, page, extras)),
    )
}

/// The frame around the setting rows' sample (`kit::sample`) in place of the
/// six pages, with the input page's destination lit: what `--shot kit`
/// draws. No page is built. `layout_input` is the sample's.
pub fn kit_root(state: AppState, layout_input: Option<NodeRef>) -> Div {
    framed(state, [kit::sample(state, layout_input)])
}

/// The window around `shown`, which goes where the pages go.
fn framed(state: AppState, shown: impl IntoIterator<Item = Div>) -> Div {
    div()
        .size_full()
        .flex()
        .flex_row()
        .bg(color(GROUND))
        .text_color(color(TEXT))
        .font_family(FONT_FAMILY)
        .text_size(FONT_SIZE)
        .line_height(LineHeight::Normal)
        .select_none()
        .child(sidebar(state))
        .child(content(state, shown))
        // Over every page: the countdown of a display change, and the
        // snackbars (spec-page.md 7).
        .child(pages::displays::countdown_dialog(state))
        .child(state.snackbars.view())
}

/// The column on the left: `surface`, with a line of `line` in its last
/// pixel column (shell.qml:32-47).
fn sidebar(state: AppState) -> Div {
    div()
        .w(SIDEBAR_W)
        .flex_none()
        .relative()
        .flex()
        .flex_col()
        .bg(color(SURFACE))
        .whitespace_nowrap()
        .child(
            div()
                .flex()
                .flex_col()
                .pt(SIDEBAR_MARGIN)
                .px(SIDEBAR_MARGIN)
                .child(brand()),
        )
        .child(drawer(state))
        .child(
            vertical_divider()
                .absolute()
                .top(0.0_f32)
                .right(0.0_f32)
                .bottom(0.0_f32),
        )
        .child(health(move || state.connected.get()))
}

/// The red glyph and the app's name, their tops level (shell.qml:56-73).
fn brand() -> Div {
    div()
        .h(BRAND_H)
        .flex_none()
        .flex()
        .flex_row()
        .items_start()
        .gap(BRAND_GAP)
        .child(
            div()
                .h(BRAND_GLYPH_LINE)
                .pt(BRAND_GLYPH_DROP)
                .flex_none()
                .child(
                    text("❖")
                        .font_family(BRAND_GLYPH_FAMILY)
                        .text_size(FONT_SIZE + 3.0)
                        .text_color(color(RED)),
                ),
        )
        .child(ui_text(TITLE, FONT_SIZE + 2.0, TEXT).font_weight(FontWeight::SEMIBOLD))
}

/// The six destinations: md3e's drawer items in their compact size, 36
/// high and as wide as the QML's rows, with no icon, for the QML has none,
/// one under the other 4 apart from where the QML's first row starts. Each
/// label starts where a QML row's does, level with the session dot's
/// caption, in place of md3e's compact start of 12. The page that shows is
/// filled with `selected_container` and its label is
/// `on_selected_container` (`red` and `ground`), fading in and out as md3e
/// fades them; the others' labels are `on_surface_variant` (`textMuted`).
///
/// What they do that the QML's rows (shell.qml:85-129) do not: the pointer
/// is a hand over them, md3e's state layer lights one under the pointer
/// (where a QML row turned `surfaceRaised`) and on a press (where it had no
/// look), and each takes the keyboard's focus, where Enter or Space shows
/// its page as a click does.
fn drawer(state: AppState) -> Div {
    div()
        .absolute()
        .left(SIDEBAR_MARGIN)
        .top(ITEMS_TOP)
        .w(ITEM_W)
        .flex()
        .flex_col()
        .gap(SIDEBAR_GAP)
        .children(Page::ALL.map(|page| {
            styled_drawer_item(
                page.label(),
                move || state.page.get() == page,
                DrawerItemStyle::new(),
            )
            .pl(ITEM_LABEL_X)
            .on_click(move |_| state.page.set_if_changed(page))
        }))
}

/// The session dot and its caption, at the column's bottom left
/// (shell.qml:133-159): `redDim` and "shojiwm session" while the
/// compositor's socket is connected, `red` and "offline — saved only" while
/// it is not. It knows nothing else: a session that is too old looks
/// connected here. The dot is the one MinkaShell's bar shows
/// (`proustite::session_dot`): a disc of 7 (shell.qml:142-144) whose colour
/// changes over 200 ms at a steady rate (shell.qml:147-149). The caption and
/// where the two stand are this window's.
fn health(connected: impl Fn() -> bool + Copy + 'static) -> Div {
    div()
        .absolute()
        .left(HEALTH_MARGIN)
        .bottom(HEALTH_MARGIN)
        .flex()
        .flex_row()
        .items_center()
        .gap(HEALTH_GAP)
        .child(session_dot(connected))
        .child(caption(move || {
            if connected() {
                "shojiwm session"
            } else {
                "offline — saved only"
            }
        }))
}

/// Right of the column: the pages, each as big as this, one showing. They
/// have no fill of their own, so the window's `ground` shows. Over them, a
/// bar while the session is too old for this window, which is the QML's bar
/// (shell.qml:165-182), and under that one a bar while the settings file
/// cannot be used or could not be saved. The pages are that much lower and
/// shorter, as under the QML's bar (shell.qml:187).
///
/// The session's bar is always one line and 34 high, as the QML's: in a
/// window too narrow for the sentence the text runs past both ends of the
/// bar and the bar does not grow. The file's bar wraps its text.
fn content(state: AppState, shown: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex_1()
        .min_w(0.0_f32)
        .flex()
        .flex_col()
        .child(banner(move || state.stale.get().then(|| STALE.to_owned())).whitespace_nowrap())
        .child(banner(move || state.read(Store::trouble)))
        .children(shown)
}

/// A bar across the top of the pages that says what is wrong, while
/// `message` gives something to say; it takes no room otherwise. It looks
/// as the QML's one such bar does, the one for a session that is too old
/// (shell.qml:165-182): `redDim` from the column to the window's right
/// edge, 34 high, with its text in the middle in Roboto Flex at
/// `fontSize - 1` (12 px) and `text`. It has no button and no motion, and
/// it comes and goes at once.
///
/// A text longer than the bar is wide wraps, and the bar grows with it.
/// The QML's text does neither (shell.qml:175-181), so the bar that is the
/// QML's adds `whitespace_nowrap()` to what this returns.
///
/// The QML shows nothing for a settings file it cannot read, so its one way
/// of showing that something is wrong is used for that as well.
fn banner(message: impl Fn() -> Option<String> + Copy + 'static) -> Div {
    div()
        .flex_none()
        .min_h(BANNER_H)
        .px(BANNER_PAD_X)
        .py(BANNER_PAD_Y)
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .bg(color(RED_DIM))
        .dyn_style(move |s| if message().is_some() { s } else { s.hidden() })
        .child(
            ui_text(move || message().unwrap_or_default(), FONT_SIZE - 1.0, TEXT)
                .text_align(TextAlign::Center),
        )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use anti_webui::core::Ui;
    use anti_webui::core::event::{Key, KeyEvent, Modifiers, NamedKey, PointerButton, WindowEvent};
    use anti_webui::core::geometry::{PointF, RectI, Scale, SizeI};
    use anti_webui::core::scene::{GlyphRun, Primitive, Quad, Scene};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    /// Where the first destination starts: the margin, the brand row and the
    /// gap.
    const Y0: i32 = 50;

    /// The frame on a `Ui` with no window and no GPU, at the window's size.
    struct Open {
        ui: Ui,
        scale: f64,
        state: AppState,
    }

    impl Open {
        fn new(scale: f64) -> Open {
            Open::sized(scale, WIDTH, HEIGHT)
        }

        /// In a window of this many logical pixels, over the built-in
        /// settings.
        fn sized(scale: f64, width: i32, height: i32) -> Open {
            Open::over(Store::sample(), scale, width, height)
        }

        /// Over the settings in `store`.
        fn over(store: Store, scale: f64, width: i32, height: i32) -> Open {
            Open::built(scale, width, height, move || {
                install();
                let state = AppState::new(Page::default(), store, &Options::default());
                (state, root(state))
            })
        }

        /// What `view` builds, in a window of this many logical pixels.
        fn built(
            scale: f64,
            width: i32,
            height: i32,
            view: impl FnOnce() -> (AppState, Div) + 'static,
        ) -> Open {
            let made: Rc<Cell<Option<AppState>>> = Rc::default();
            let out = made.clone();
            let mut ui = Ui::new(move || {
                let (state, root) = view();
                out.set(Some(state));
                root
            });
            first_frame(&mut ui, scale, width, height);
            Open {
                ui,
                scale,
                state: made.get().expect("the root ran"),
            }
        }

        /// A point given in logical pixels, where the pointer's events have
        /// it.
        fn at(&self, x: f64, y: f64) -> PointF {
            PointF::new((x * self.scale) as f32, (y * self.scale) as f32)
        }

        fn move_to(&mut self, x: f64, y: f64) {
            let position = self.at(x, y);
            self.ui.handle_event(WindowEvent::PointerMoved {
                position,
                modifiers: Modifiers::default(),
            });
            self.ui.update();
        }

        fn button(&mut self, x: f64, y: f64, button: PointerButton, pressed: bool) {
            let position = self.at(x, y);
            self.ui.handle_event(WindowEvent::PointerButton {
                position,
                button,
                pressed,
                modifiers: Modifiers::default(),
                time: 0,
            });
            self.ui.update();
        }

        fn click(&mut self, x: f64, y: f64) {
            self.move_to(x, y);
            self.button(x, y, PointerButton::Primary, true);
            self.button(x, y, PointerButton::Primary, false);
        }

        fn key(&mut self, key: NamedKey) {
            for pressed in [true, false] {
                self.ui.handle_event(WindowEvent::Key(KeyEvent {
                    key: Key::Named(key),
                    text: None,
                    modifiers: Modifiers::default(),
                    pressed,
                    repeat: false,
                }));
            }
            self.ui.update();
        }

        /// What is painted now, with no frame played first.
        fn paint(&mut self) -> Scene {
            self.ui.paint(Instant::now())
        }

        /// One frame at `now`: what moves is where it is then.
        fn frame(&mut self, now: Instant) -> Scene {
            self.ui.animate(now);
            self.ui.update();
            self.ui.paint(now)
        }

        /// A frame long after everything that moves has stopped.
        fn settled(&mut self) -> Scene {
            self.frame(Instant::now() + Duration::from_secs(2))
        }

        /// Does `change`, and gives the instants just before and just after
        /// it. The toolkit starts a transition at the time it reads itself,
        /// which is between the two.
        fn around(&mut self, change: impl FnOnce(&mut Open)) -> (Instant, Instant) {
            let before = Instant::now();
            change(self);
            (before, Instant::now())
        }
    }

    /// What a window does before its first frame is drawn, in a window of
    /// this many logical pixels.
    fn first_frame(ui: &mut Ui, scale: f64, width: i32, height: i32) {
        ui.handle_event(WindowEvent::Resized {
            size: SizeI::new(
                (width as f64 * scale).round() as i32,
                (height as f64 * scale).round() as i32,
            ),
            scale: Scale::from_f64(scale),
        });
        ui.handle_event(WindowEvent::Focused(true));
        // A page's text is in the scene from the second update.
        ui.update();
        ui.animate(Instant::now());
        ui.update();
    }

    /// Whether a change took so little time that a frame a while after it
    /// shows how far a transition has got. On a machine that stalled in the
    /// middle of the change it does not, and only where the transition starts
    /// and ends is looked at.
    fn brisk((before, after): (Instant, Instant)) -> bool {
        after.duration_since(before) <= Duration::from_millis(3)
    }

    /// The boxes of a scene and of the layers in it (a page scrolls, so it
    /// is one), where they are in the window.
    fn quads(scene: &Scene) -> Vec<Quad> {
        let mut all = Vec::new();
        for p in &scene.primitives {
            match p {
                Primitive::Quad(q) => all.push(q.clone()),
                Primitive::Layer(l) => all.extend(quads(&l.content).into_iter().map(|mut q| {
                    q.rect = q.rect.translate(l.origin.x, l.origin.y);
                    q
                })),
                _ => {}
            }
        }
        all
    }

    /// The same for runs of text: each with where its first glyph starts.
    fn runs(scene: &Scene) -> Vec<(GlyphRun, f32, f32)> {
        let mut all = Vec::new();
        for p in &scene.primitives {
            match p {
                Primitive::Glyphs(g) => {
                    let (x, y) = g
                        .glyphs
                        .first()
                        .map_or((0.0, 0.0), |first| (first.x, first.y));
                    all.push((g.clone(), x, y));
                }
                Primitive::Layer(l) => all.extend(
                    runs(&l.content)
                        .into_iter()
                        .map(|(g, x, y)| (g, x + l.origin.x as f32, y + l.origin.y as f32)),
                ),
                _ => {}
            }
        }
        all
    }

    /// The boxes of a token's colour.
    fn of(scene: &Scene, hex: u32) -> Vec<RectI> {
        quads(scene)
            .into_iter()
            .filter(|q| q.background == color(hex).snapped() && !q.rect.is_empty())
            .map(|q| q.rect)
            .collect()
    }

    /// The runs of text of a token's colour at a physical font size.
    fn text_of(scene: &Scene, hex: u32, size: f32) -> Vec<(f32, f32)> {
        runs(scene)
            .into_iter()
            .filter(|(g, _, _)| g.color == color(hex).snapped() && g.size == size)
            .map(|(_, x, y)| (x, y))
            .collect()
    }

    /// The column's right edge at `scale`, in physical pixels: the pages'
    /// rows have boxes and text of the same tokens as the column, right of
    /// it.
    fn column_edge(scale: f32) -> f32 {
        (SIDEBAR_W * scale).round()
    }

    /// The boxes of a token's colour in the column, at `scale`.
    fn of_column(scene: &Scene, hex: u32, scale: f32) -> Vec<RectI> {
        of(scene, hex)
            .into_iter()
            .filter(|r| (r.x as f32) < column_edge(scale))
            .collect()
    }

    /// The runs of text of a token's colour at a physical font size that
    /// start in the column, at scale 1.
    fn text_in_column(scene: &Scene, hex: u32, size: f32) -> Vec<(f32, f32)> {
        text_of(scene, hex, size)
            .into_iter()
            .filter(|(x, _)| *x < SIDEBAR_W)
            .collect()
    }

    #[test]
    fn the_frame_is_laid_out_as_the_qml_at_scale_1() {
        let mut o = Open::new(1.0);
        let scene = o.paint();
        // The window's ground, under everything.
        assert!(of(&scene, GROUND).contains(&RectI::new(0, 0, 780, 540)));
        // The column, and the line in its last pixel column.
        assert_eq!(
            of_column(&scene, SURFACE, 1.0),
            [RectI::new(0, 0, 172, 540)]
        );
        assert_eq!(of_column(&scene, LINE, 1.0), [RectI::new(171, 0, 1, 540)]);
        // The destination that shows, already filled in the first frame,
        // and the dot: the two red boxes. The dot's row is 14 from the
        // bottom.
        let red = of_column(&scene, RED, 1.0);
        assert_eq!(red.len(), 2, "{red:?}");
        assert_eq!(red[0], RectI::new(12, Y0, 148, 36));
        assert_eq!((red[1].x, red[1].width, red[1].height), (14, 7, 7));
        assert!(red[1].y >= 512 && red[1].bottom() <= 526, "{:?}", red[1]);
    }

    /// The one run of text of a token's colour at a physical font size.
    fn run_of(scene: &Scene, hex: u32, size: f32) -> GlyphRun {
        let mut found: Vec<GlyphRun> = runs(scene)
            .into_iter()
            .filter(|(g, _, _)| g.color == color(hex).snapped() && g.size == size)
            .map(|(g, _, _)| g)
            .collect();
        assert_eq!(found.len(), 1, "runs of #{hex:06x} at {size}");
        found.remove(0)
    }

    /// The one run of text of a token's colour at a physical font size
    /// that starts in the column, at scale 1.
    fn run_in_column(scene: &Scene, hex: u32, size: f32) -> GlyphRun {
        let mut found: Vec<GlyphRun> = runs(scene)
            .into_iter()
            .filter(|(g, x, _)| g.color == color(hex).snapped() && g.size == size && *x < SIDEBAR_W)
            .map(|(g, _, _)| g)
            .collect();
        assert_eq!(found.len(), 1, "runs of #{hex:06x} at {size} in the column");
        found.remove(0)
    }

    /// How uneven a run's letters are set: the widest step from one glyph
    /// to the next, less the narrowest. Nothing in a monospace font, and
    /// pixels in a proportional one.
    pub(crate) fn spread(run: &GlyphRun) -> f32 {
        let steps: Vec<f32> = run.glyphs.windows(2).map(|g| g[1].x - g[0].x).collect();
        assert!(steps.len() > 3, "{} glyphs", run.glyphs.len());
        let widest = steps.iter().copied().fold(f32::MIN, f32::max);
        let narrowest = steps.iter().copied().fold(f32::MAX, f32::min);
        widest - narrowest
    }

    #[test]
    fn what_is_monospace_in_the_qml_is_monospace_here() {
        let mut o = Open::new(1.0);
        let scene = o.paint();
        // The section label (modules/InputPage.qml:83-88) and the dot's
        // caption (shell.qml:152-158): every letter as wide as the next.
        // Positions are not rounded, so the steps differ by a hair.
        let label = label_run(&scene, 1.0);
        assert!(spread(&label) < 0.05, "{}", spread(&label));
        let offline = run_in_column(&scene, TEXT_FAINT, 10.0);
        assert_eq!(offline.glyphs.len(), 20);
        assert!(spread(&offline) < 0.05, "{}", spread(&offline));
        o.state.connected.set(true);
        o.ui.update();
        let session = run_in_column(&o.settled(), TEXT_FAINT, 10.0);
        assert_eq!(session.glyphs.len(), 15);
        assert!(spread(&session) < 0.05, "{}", spread(&session));
        // That this can tell: the navigation labels are Roboto Flex, whose
        // letters differ by pixels.
        let labels: Vec<GlyphRun> = runs(&scene)
            .into_iter()
            .filter(|(g, x, _)| {
                g.color == color(TEXT_MUTED).snapped() && g.size == 13.0 && *x < SIDEBAR_W
            })
            .map(|(g, _, _)| g)
            .collect();
        assert_eq!(labels.len(), 5);
        for label in &labels {
            assert!(spread(label) > 1.0, "{}", spread(label));
        }
    }

    #[test]
    fn the_name_is_drawn_demibold() {
        // What draws a run: the font file, where it is on the font's axes
        // (Roboto Flex has its weight on one), and whether the toolkit
        // thickens it for want of a heavier face.
        fn face(run: &GlyphRun) -> (anti_webui::core::scene::FontData, Vec<i16>, bool) {
            (
                run.font.clone(),
                run.normalized_coords.clone(),
                run.embolden,
            )
        }
        // "MinkaConf" alone, as the frame's font and size have it, at a
        // weight or at none.
        let alone = |weight: Option<FontWeight>| {
            let mut ui = Ui::new(move || {
                install();
                let name = ui_text(TITLE, FONT_SIZE + 2.0, TEXT);
                div().child(match weight {
                    Some(weight) => name.font_weight(weight),
                    None => name,
                })
            });
            first_frame(&mut ui, 1.0, 300, 100);
            face(&run_of(&ui.paint(Instant::now()), TEXT, 15.0))
        };
        // The name in the frame, the only `text` at 15 px (shell.qml:66-72:
        // `Font.DemiBold`, which is 600).
        let name = face(&run_of(&Open::new(1.0).paint(), TEXT, 15.0));
        assert!(
            name == alone(Some(FontWeight::SEMIBOLD)),
            "the name is not drawn as weight 600 is: {:?}",
            name.1
        );
        assert!(
            name != alone(None),
            "the name is drawn as the normal weight is: {:?}",
            name.1
        );
    }

    /// The bar over the pages: the boxes of `redDim` that are not the dot.
    fn bars_over(scene: &Scene) -> Vec<RectI> {
        of(scene, RED_DIM)
            .into_iter()
            .filter(|r| r.width > 9)
            .collect()
    }

    /// The section labels of the page that shows, top to bottom: red,
    /// monospace 11 px, every one at the page's margin. The input page has
    /// three and the layout page two; the others have one.
    fn labels(scene: &Scene, scale: f32) -> Vec<(GlyphRun, f32, f32)> {
        let mut found: Vec<(GlyphRun, f32, f32)> = runs(scene)
            .into_iter()
            .filter(|(g, _, _)| g.color == color(RED).snapped() && g.size == 11.0 * scale)
            .collect();
        found.sort_by(|a, b| a.2.total_cmp(&b.2));
        assert!(!found.is_empty(), "no section label");
        let margin = 188.0 * scale;
        assert!(found.iter().all(|(_, x, _)| *x == margin), "{found:?}");
        found
    }

    /// The page's first section label, the one at the top.
    fn label_run(scene: &Scene, scale: f32) -> GlyphRun {
        labels(scene, scale).remove(0).0
    }

    /// Where the page's first section label starts: the first glyph of its
    /// run.
    fn label(scene: &Scene, scale: f32) -> (f32, f32) {
        let (_, x, y) = labels(scene, scale).remove(0);
        (x, y)
    }

    #[test]
    fn nothing_is_over_the_pages_while_the_settings_file_is_fine() {
        let mut o = Open::new(1.0);
        let scene = o.paint();
        assert!(of(&scene, RED_DIM).is_empty());
        assert!(text_of(&scene, TEXT, 12.0).is_empty());
        // The page starts at the window's top: its label 16 in and 16 down.
        let (x, y) = label(&scene, 1.0);
        assert_eq!(x, 188.0);
        assert!(y > 16.0 && y < 32.0, "{y}");
    }

    #[test]
    fn a_settings_file_that_cannot_be_used_is_said_over_the_pages() {
        let mut fine = Open::new(1.0);
        let (_, without) = label(&fine.paint(), 1.0);

        let mut o = Open::over(Store::sample_unparseable(), 1.0, WIDTH, HEIGHT);
        let scene = o.paint();
        // From the column to the window's right edge, 34 high, square.
        assert_eq!(bars_over(&scene), [RectI::new(172, 0, 608, 34)]);
        let bar = quads(&scene)
            .into_iter()
            .find(|q| q.background == color(RED_DIM).snapped())
            .unwrap();
        assert_eq!(bar.radii, [0.0; 4]);
        assert_eq!(bar.border_widths, [0; 4]);
        // Its text: one line in `text` at 12 px, inside the bar, and as far
        // from the bar's left end as from its right within a few pixels.
        let said: Vec<GlyphRun> = runs(&scene)
            .into_iter()
            .filter(|(g, _, _)| g.color == color(TEXT).snapped() && g.size == 12.0)
            .map(|(g, _, _)| g)
            .collect();
        assert_eq!(said.len(), 1);
        let glyphs = &said[0].glyphs;
        let message = o.state.read(Store::trouble).unwrap();
        assert_eq!(
            message,
            "minka-settings.json:4:0 is not valid JSON \
             — nothing can be changed: fix it and reopen MinkaConf"
        );
        // All of the message is drawn: a glyph to a character, give or take
        // the spaces, which may have none, and a pair of letters a font
        // draws as one.
        let spaces = message.chars().filter(|c| *c == ' ').count();
        let letters = message.chars().count() - spaces;
        assert!(
            (letters - 2..=letters + spaces).contains(&glyphs.len()),
            "{} glyphs for {letters} letters",
            glyphs.len()
        );
        let (first, last) = (glyphs[0], glyphs[glyphs.len() - 1]);
        assert_eq!(first.y, last.y, "one line");
        assert!(first.y > 0.0 && first.y < 34.0);
        let (left, right) = (first.x - 172.0, 780.0 - last.x);
        assert!(left > 16.0, "{left}");
        // The last glyph's own width is on the right side of the sum.
        assert!((right - left).abs() < 12.0, "{left} and {right}");
        // The page is 34 lower, and nothing else moved.
        let (x, y) = label(&scene, 1.0);
        assert_eq!((x, y), (188.0, without + 34.0));
        assert_eq!(
            of_column(&scene, SURFACE, 1.0),
            [RectI::new(0, 0, 172, 540)]
        );
        assert_eq!(of_column(&scene, LINE, 1.0), [RectI::new(171, 0, 1, 540)]);
        assert_eq!(of_column(&scene, RED, 1.0)[0], RectI::new(12, Y0, 148, 36));
        // It stays over every page.
        for (i, _) in Page::ALL.into_iter().enumerate() {
            o.click(100.0, (item_top(i) + 18) as f64);
            o.move_to(400.0, 300.0);
            let scene = o.settled();
            assert_eq!(bars_over(&scene), [RectI::new(172, 0, 608, 34)]);
            assert_eq!(label(&scene, 1.0), (188.0, without + 34.0));
        }
    }

    #[test]
    fn the_bar_scales_with_the_output_and_follows_the_window() {
        let mut o = Open::over(Store::sample_unparseable(), 1.25, WIDTH, HEIGHT);
        let scene = o.paint();
        // 172 and 34 logical pixels are 215 and 43 here (42.5, rounded).
        let bars = bars_over(&scene);
        assert_eq!(bars.len(), 1);
        assert_eq!((bars[0].x, bars[0].y, bars[0].width), (215, 0, 760));
        assert!((42..=43).contains(&bars[0].height), "{:?}", bars[0]);
        assert_eq!(text_of(&scene, TEXT, 15.0).len(), 1);

        // In a wider window it is as wide as the pages.
        let mut o = Open::over(Store::sample_unparseable(), 1.0, 1200, 800);
        assert_eq!(bars_over(&o.paint()), [RectI::new(172, 0, 1028, 34)]);
    }

    #[test]
    fn a_text_longer_than_the_bar_wraps_and_the_bar_grows() {
        // A window narrower than the text: 428 for the bar, less its sides.
        let mut o = Open::over(Store::sample_unparseable(), 1.0, 600, 400);
        let scene = o.paint();
        let bars = bars_over(&scene);
        assert_eq!(bars.len(), 1);
        assert_eq!((bars[0].x, bars[0].y, bars[0].width), (172, 0, 428));
        assert!(bars[0].height > 34, "{:?}", bars[0]);
        // Every glyph is inside the bar, its sides' 16 kept, on two lines
        // or more.
        let said: Vec<GlyphRun> = runs(&scene)
            .into_iter()
            .filter(|(g, _, _)| g.color == color(TEXT).snapped() && g.size == 12.0)
            .map(|(g, _, _)| g)
            .collect();
        let glyphs: Vec<_> = said.iter().flat_map(|g| g.glyphs.iter()).collect();
        assert!(glyphs.iter().all(|g| g.x >= 188.0 && g.x < 584.0));
        assert!(
            glyphs
                .iter()
                .all(|g| g.y > 8.0 && g.y < (bars[0].height - 8) as f32 + 4.0)
        );
        let mut lines: Vec<i32> = glyphs.iter().map(|g| g.y.round() as i32).collect();
        lines.dedup();
        assert!(lines.len() >= 2, "{lines:?}");
        // The page starts under the bar, however high that is.
        let (_, y) = label(&scene, 1.0);
        assert!(y > bars[0].height as f32 + 16.0, "{y} under {:?}", bars[0]);
    }

    #[test]
    fn a_save_that_fails_is_said_over_the_pages_until_one_is_made() {
        use crate::store::tests::Scratch;
        use std::fs::Permissions;
        use std::os::unix::fs::PermissionsExt;
        let s = Scratch::new("frame-failed-save");
        let path = s.file("{\"cursor\": {\"size\": 24}}");
        // Wide enough for the message to stay one line with the path of the
        // test's directory in it.
        let mut o = Open::over(Store::load(&path), 1.0, 2400, HEIGHT);
        assert!(bars_over(&o.paint()).is_empty());

        std::fs::set_permissions(&s.0, Permissions::from_mode(0o500)).unwrap();
        let refused = o
            .state
            .edit(|store| store.set("cursor.size", serde_json::json!(48)));
        assert!(refused.is_err());
        o.ui.update();
        let scene = o.paint();
        assert_eq!(bars_over(&scene), [RectI::new(172, 0, 2228, 34)]);
        let message = o.state.read(Store::trouble).unwrap();
        assert!(
            message.starts_with("minka-settings.json could not be saved: ")
                && message.ends_with(" — the last change was not made"),
            "{message}"
        );
        assert_eq!(text_of(&scene, TEXT, 12.0).len(), 1);

        // A change that is saved takes the bar away.
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o700)).unwrap();
        o.state
            .edit(|store| store.set("cursor.size", serde_json::json!(48)))
            .unwrap();
        o.ui.update();
        let scene = o.paint();
        assert!(bars_over(&scene).is_empty());
        assert!(text_of(&scene, TEXT, 12.0).is_empty());
    }

    #[test]
    fn the_frame_scales_with_the_output() {
        let mut o = Open::new(1.25);
        let scene = o.paint();
        assert!(of(&scene, GROUND).contains(&RectI::new(0, 0, 975, 675)));
        assert_eq!(
            of_column(&scene, SURFACE, 1.25),
            [RectI::new(0, 0, 215, 675)]
        );
        assert_eq!(of_column(&scene, LINE, 1.25), [RectI::new(214, 0, 1, 675)]);
        // The first destination starts at 50 logical pixels, which is 62.5
        // here and so 63, and is 148 by 36: 185 by 45.
        let red = of_column(&scene, RED, 1.25);
        assert_eq!(red.len(), 2, "{red:?}");
        assert_eq!(red[0], RectI::new(15, 63, 185, 45));
        assert_eq!((red[1].x, red[1].width, red[1].height), (18, 9, 9));
        assert!(red[1].bottom() <= 675 - 18, "{:?}", red[1]);
    }

    #[test]
    fn the_column_keeps_its_width_and_the_dot_its_corner_in_any_window() {
        for (width, height) in [(1200, 800), (600, 400)] {
            let mut o = Open::sized(1.0, width, height);
            let scene = o.paint();
            assert!(of(&scene, GROUND).contains(&RectI::new(0, 0, width, height)));
            assert_eq!(
                of_column(&scene, SURFACE, 1.0),
                [RectI::new(0, 0, 172, height)]
            );
            assert_eq!(
                of_column(&scene, LINE, 1.0),
                [RectI::new(171, 0, 1, height)]
            );
            let red = of_column(&scene, RED, 1.0);
            assert_eq!(red[0], RectI::new(12, Y0, 148, 36));
            assert_eq!((red[1].x, red[1].width, red[1].height), (14, 7, 7));
            assert!(
                red[1].y >= height - 28 && red[1].bottom() <= height - 14,
                "{:?} in a window {height} high",
                red[1]
            );
            // The page's first label stays 16 in from the column and 16
            // down.
            let (x, y) = label(&scene, 1.0);
            assert_eq!(x, 188.0);
            assert!(y > 16.0 && y < 32.0, "{y}");
        }
    }

    #[test]
    fn a_switch_builds_no_page_and_shows_exactly_one() {
        let mut o = Open::new(1.0);
        assert_eq!(pages::tests::BUILT.get(), 6);
        for (i, page) in Page::ALL.into_iter().enumerate().rev() {
            o.click(100.0, (item_top(i) + 18) as f64);
            let scene = o.settled();
            // That page's section labels, red, monospace 11 px, at the
            // page's margin, its first one at the top; and no other page's
            // first label.
            let shown = labels(&scene, 1.0);
            let count = match page {
                Page::Input => 3,
                Page::Layout => 2,
                _ => 1,
            };
            assert_eq!(shown.len(), count, "{page:?}: {shown:?}");
            for other in Page::ALL {
                let first = pages::first_section(other);
                assert_eq!(
                    crate::drive::says(&scene, RED, 11.0, first),
                    other == page,
                    "{page:?} shows {first:?}"
                );
            }
            let first = crate::drive::mono_glyphs(pages::first_section(page), 11.0);
            let top: Vec<u32> = shown[0].0.glyphs.iter().map(|g| g.id).collect();
            assert_eq!(top, first, "{page:?}");
        }
        assert_eq!(pages::tests::BUILT.get(), 6);
    }

    #[test]
    fn a_click_on_the_destination_that_shows_changes_nothing() {
        let mut o = Open::new(1.0);
        let changes = Rc::new(Cell::new(0));
        let seen = changes.clone();
        let state = o.state;
        // Under no owner, so it lasts as long as the test.
        effect(move || {
            state.page.get();
            seen.set(seen.get() + 1);
        });
        o.ui.update();
        assert_eq!(changes.get(), 1);
        o.click(100.0, (item_top(0) + 18) as f64);
        assert_eq!(o.state.page.get_untracked(), Page::Input);
        assert_eq!(changes.get(), 1);
    }

    #[test]
    fn only_the_left_button_switches() {
        let mut o = Open::new(1.0);
        let (x, y) = (100.0, (item_top(3) + 18) as f64);
        o.move_to(x, y);
        for button in [PointerButton::Secondary, PointerButton::Middle] {
            o.button(x, y, button, true);
            o.button(x, y, button, false);
            assert_eq!(o.state.page.get_untracked(), Page::Input);
        }
        // A press alone does nothing: the QML switches on the release.
        o.button(x, y, PointerButton::Primary, true);
        assert_eq!(o.state.page.get_untracked(), Page::Input);
        o.button(x, y, PointerButton::Primary, false);
        assert_eq!(o.state.page.get_untracked(), Page::Layout);
    }

    #[test]
    fn a_click_anywhere_on_a_destination_is_a_click_on_it() {
        let mut o = Open::new(1.0);
        // The label of "displays", then the round left end of "wallpaper".
        o.click(40.0, (item_top(2) + 18) as f64);
        assert_eq!(o.state.page.get_untracked(), Page::Displays);
        o.click(17.0, (item_top(4) + 18) as f64);
        assert_eq!(o.state.page.get_untracked(), Page::Wallpaper);
        // Between two, and under the last, is none.
        o.click(100.0, (item_top(1) - 2) as f64);
        o.click(100.0, (item_top(6) + 10) as f64);
        assert_eq!(o.state.page.get_untracked(), Page::Wallpaper);
    }

    /// A picture of a page draws what the window draws.
    #[test]
    fn a_picture_of_a_page_is_the_window() {
        let mut plain = Open::new(1.0);
        let mut shot = Open::built(1.0, WIDTH, HEIGHT, || {
            use crate::shot::{ShotState, view};
            let root = view(
                ShotState::Default,
                Page::Input,
                Store::sample(),
                &Options::default(),
                crate::screens::sample(),
            );
            (
                AppState::new(Page::Input, Store::sample(), &Options::default()),
                root,
            )
        });
        let (plain, shot) = (plain.settled(), shot.settled());
        assert_eq!(quads(&plain), quads(&shot));
        assert_eq!(runs(&plain), runs(&shot));
    }

    /// The drawer's items, at scale 1: where the `index`th starts, 40 apart
    /// from where the first does.
    fn item_top(index: usize) -> i32 {
        Y0 + 40 * index as i32
    }

    /// The boxes of a colour 148 wide: a drawer item's fill.
    fn items_of(scene: &Scene, hex: u32) -> Vec<Quad> {
        quads(scene)
            .into_iter()
            .filter(|q| q.background == color(hex).snapped() && q.rect.width == 148)
            .collect()
    }

    #[test]
    fn the_drawer_is_md3es_compact_items_without_icons() {
        let mut o = Open::new(1.0);
        let scene = o.settled();
        // The page that shows is filled `red`, 36 high with its ends round,
        // from where the QML's first row starts, as wide as a row.
        let lit = items_of(&scene, RED);
        assert_eq!(lit.len(), 1, "{lit:?}");
        assert_eq!(lit[0].rect, RectI::new(12, Y0, 148, 36));
        assert_eq!(lit[0].radii, [18.0; 4]);
        // Six labels of md3e's compact size, 16 into the item, level with
        // the dot's caption, and nothing in front of them: its label
        // `on_selected_container` (`ground`), the others'
        // `on_surface_variant` (`textMuted`).
        let lit = text_in_column(&scene, GROUND, 13.0);
        assert_eq!(lit.len(), 1, "{lit:?}");
        assert_eq!(lit[0].0, 28.0);
        assert_eq!(lit[0].0, caption(&scene).0);
        let muted = text_in_column(&scene, TEXT_MUTED, 13.0);
        assert_eq!(muted.len(), 5, "{muted:?}");
        assert!(muted.iter().all(|(x, _)| *x == 28.0), "{muted:?}");
    }

    #[test]
    fn the_drawer_switches_pages_and_marks_the_page_that_shows() {
        let mut o = Open::new(1.0);
        for (i, page) in Page::ALL.into_iter().enumerate().rev() {
            o.click(100.0, (item_top(i) + 18) as f64);
            assert_eq!(o.state.page.get_untracked(), page);
            o.move_to(400.0, 300.0);
            let scene = o.settled();
            let lit = items_of(&scene, RED);
            assert_eq!(lit.len(), 1, "{page:?}: {lit:?}");
            assert_eq!(lit[0].rect, RectI::new(12, item_top(i), 148, 36));
            let label = text_in_column(&scene, GROUND, 13.0);
            assert_eq!(label.len(), 1);
            assert!(label[0].1 > item_top(i) as f32 && label[0].1 < (item_top(i) + 36) as f32);
            // That page's first section label, at the page's margin.
            let first = crate::drive::mono_glyphs(pages::first_section(page), 11.0);
            let top: Vec<u32> = label_run(&scene, 1.0).glyphs.iter().map(|g| g.id).collect();
            assert_eq!(top, first, "{page:?}");
        }
        assert_eq!(o.state.page.get_untracked(), Page::Input);
        // Between two items is none.
        o.click(100.0, (item_top(1) + 38) as f64);
        assert_eq!(o.state.page.get_untracked(), Page::Input);
    }

    #[test]
    fn the_keyboard_reaches_the_drawer() {
        let mut o = Open::new(1.0);
        // The first two items take the focus in turn; Enter shows the
        // second one's page and Space the third one's.
        o.key(NamedKey::Tab);
        o.key(NamedKey::Tab);
        o.key(NamedKey::Enter);
        assert_eq!(o.state.page.get_untracked(), Page::Cursor);
        o.key(NamedKey::Tab);
        o.key(NamedKey::Space);
        assert_eq!(o.state.page.get_untracked(), Page::Displays);
    }

    /// The kit is drawn under the input page's destination, lit.
    #[test]
    fn the_kit_is_drawn_under_the_input_pages_destination() {
        use crate::shot::{KIT_HEIGHT, ShotState, kit_view};
        let none = Options::default;
        let mut kit = Open::built(1.0, WIDTH, KIT_HEIGHT, move || {
            let root = kit_view(ShotState::Default, Store::sample(), &none(), None);
            (AppState::new(Page::Input, Store::sample(), &none()), root)
        });
        let lit = items_of(&kit.settled(), RED);
        assert_eq!(lit.len(), 1, "{lit:?}");
        assert_eq!(lit[0].rect, RectI::new(12, Y0, 148, 36));
    }

    /// The dot: the box 7 wide and high, 14 from the column's left.
    fn dot(scene: &Scene) -> Quad {
        quads(scene)
            .into_iter()
            .find(|q| (q.rect.x, q.rect.width, q.rect.height) == (14, 7, 7))
            .expect("the dot")
    }

    /// The dot's caption, the run of `textFaint` at 10 px in the column:
    /// where it starts and how many glyphs it has, one to a character in a
    /// monospace font. That is 20 for "offline — saved only" and 15 for
    /// "shojiwm session". A switch's hint on a page is of the same token
    /// and size.
    fn caption(scene: &Scene) -> (f32, usize) {
        let found: Vec<(f32, usize)> = runs(scene)
            .into_iter()
            .filter(|(g, x, _)| {
                g.color == color(TEXT_FAINT).snapped() && g.size == 10.0 && *x < SIDEBAR_W
            })
            .map(|(g, x, _)| (x, g.glyphs.len()))
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        found[0]
    }

    /// The texts of the bars over the pages: the runs of `text` at 12 px.
    fn said(scene: &Scene) -> Vec<GlyphRun> {
        runs(scene)
            .into_iter()
            .filter(|(g, _, _)| g.color == color(TEXT).snapped() && g.size == 12.0)
            .map(|(g, _, _)| g)
            .collect()
    }

    #[test]
    fn a_session_that_is_too_old_is_said_over_the_pages() {
        let mut fine = Open::new(1.0);
        let (_, without) = label(&fine.paint(), 1.0);

        let mut o = Open::new(1.0);
        // Connected, and the session has not said its revision yet: no bar.
        o.state.connected.set(true);
        o.ui.update();
        assert!(bars_over(&o.settled()).is_empty());
        // It is older than needed. The bar is there at once: from the
        // column to the window's right edge, 34 high, square.
        o.state.revision.set(Some(ipc::MINIMUM_REVISION - 1));
        o.ui.update();
        assert_eq!(bars_over(&o.paint()), [RectI::new(172, 0, 608, 34)]);
        let scene = o.settled();
        assert_eq!(bars_over(&scene), [RectI::new(172, 0, 608, 34)]);
        let bar = quads(&scene)
            .into_iter()
            .find(|q| q.background == color(RED_DIM).snapped() && q.rect.width > 9)
            .unwrap();
        assert_eq!(bar.radii, [0.0; 4]);
        assert_eq!(bar.border_widths, [0; 4]);
        // Its text: all of the sentence, on one line in `text` at 12 px,
        // inside the bar and as far from its left end as from its right
        // within a few pixels.
        let texts = said(&scene);
        assert_eq!(texts.len(), 1);
        let glyphs = &texts[0].glyphs;
        let spaces = STALE.chars().filter(|c| *c == ' ').count();
        let letters = STALE.chars().count() - spaces;
        assert!(
            (letters - 2..=letters + spaces).contains(&glyphs.len()),
            "{} glyphs for {letters} letters",
            glyphs.len()
        );
        let (first, last) = (glyphs[0], glyphs[glyphs.len() - 1]);
        assert_eq!(first.y, last.y, "one line");
        assert!(first.y > 0.0 && first.y < 34.0);
        let (left, right) = (first.x - 172.0, 780.0 - last.x);
        assert!(left > 16.0, "{left}");
        assert!((right - left).abs() < 12.0, "{left} and {right}");
        // The column knows nothing of it: the dot and its caption are a
        // connected session's.
        assert_eq!(dot(&scene).background, color(RED_DIM).snapped());
        assert_eq!(caption(&scene), (28.0, 15));
        assert_eq!(
            of_column(&scene, SURFACE, 1.0),
            [RectI::new(0, 0, 172, 540)]
        );
        assert_eq!(of_column(&scene, LINE, 1.0), [RectI::new(171, 0, 1, 540)]);
        // The page is 34 lower, and the bar stays over every page.
        assert_eq!(label(&scene, 1.0), (188.0, without + 34.0));
        for (i, _) in Page::ALL.into_iter().enumerate() {
            o.click(100.0, (item_top(i) + 18) as f64);
            o.move_to(400.0, 300.0);
            let scene = o.settled();
            assert_eq!(bars_over(&scene), [RectI::new(172, 0, 608, 34)]);
            assert_eq!(label(&scene, 1.0), (188.0, without + 34.0));
        }
        o.click(100.0, (item_top(0) + 18) as f64);
        o.move_to(400.0, 300.0);

        // A session as new as needed: the bar is gone at once and the page
        // is back where it was.
        o.state.revision.set(Some(ipc::MINIMUM_REVISION));
        o.ui.update();
        let scene = o.paint();
        assert!(bars_over(&scene).is_empty());
        assert!(said(&scene).is_empty());
        assert_eq!(label(&scene, 1.0), (188.0, without));
        // And it goes with the connection, whatever the revision was.
        o.state.revision.set(Some(0));
        o.ui.update();
        assert_eq!(bars_over(&o.paint()), [RectI::new(172, 0, 608, 34)]);
        o.state.connected.set(false);
        o.ui.update();
        assert!(bars_over(&o.paint()).is_empty());
    }

    #[test]
    fn the_bar_for_the_session_scales_with_the_output_and_follows_the_window() {
        // At 1.25, 172 and 34 logical pixels are 215 and 43 (42.5,
        // rounded), and the sentence is still one line.
        let mut o = Open::new(1.25);
        o.state.connected.set(true);
        o.state.revision.set(Some(0));
        o.ui.update();
        let scene = o.settled();
        let bars = bars_over(&scene);
        assert_eq!(bars.len(), 1);
        assert_eq!((bars[0].x, bars[0].y, bars[0].width), (215, 0, 760));
        assert!((42..=43).contains(&bars[0].height), "{:?}", bars[0]);
        let texts: Vec<GlyphRun> = runs(&scene)
            .into_iter()
            .filter(|(g, _, _)| g.color == color(TEXT).snapped() && g.size == 15.0)
            .map(|(g, _, _)| g)
            .collect();
        assert_eq!(texts.len(), 1);
        let glyphs = &texts[0].glyphs;
        assert_eq!(glyphs[0].y, glyphs[glyphs.len() - 1].y, "one line");
        assert!(glyphs[0].x > 215.0 + 20.0 && glyphs[glyphs.len() - 1].x < 975.0 - 20.0);

        // In a wider window it is as wide as the pages, and still 34 high.
        let mut o = Open::sized(1.0, 1200, 800);
        o.state.connected.set(true);
        o.state.revision.set(Some(0));
        o.ui.update();
        assert_eq!(bars_over(&o.settled()), [RectI::new(172, 0, 1028, 34)]);
    }

    #[test]
    fn the_bar_for_the_session_stays_one_line_in_a_window_too_narrow_for_it() {
        let mut fine = Open::sized(1.0, 600, 400);
        let (_, without) = label(&fine.paint(), 1.0);

        // 428 for the bar, which the sentence is wider than.
        let mut o = Open::sized(1.0, 600, 400);
        o.state.connected.set(true);
        o.state.revision.set(Some(0));
        o.ui.update();
        let scene = o.settled();
        // The bar is the QML's 34 all the same (shell.qml:171), and its
        // text is one line (shell.qml:175-181 sets no `wrapMode`).
        assert_eq!(bars_over(&scene), [RectI::new(172, 0, 428, 34)]);
        let texts = said(&scene);
        assert_eq!(texts.len(), 1);
        let glyphs = &texts[0].glyphs;
        assert_eq!(glyphs[0].y, glyphs[glyphs.len() - 1].y, "one line");
        // So the page is 34 lower, and no more.
        assert_eq!(label(&scene, 1.0), (188.0, without + 34.0));
    }

    #[test]
    fn the_bar_for_the_session_is_over_the_bar_for_the_file() {
        // How many glyphs each sentence has, to tell the two bars apart.
        let mut stale = Open::new(1.0);
        stale.state.connected.set(true);
        stale.state.revision.set(Some(0));
        stale.ui.update();
        let session = said(&stale.settled())[0].glyphs.len();
        let mut unusable = Open::over(Store::sample_unparseable(), 1.0, WIDTH, HEIGHT);
        let scene = unusable.settled();
        let file = said(&scene)[0].glyphs.len();
        assert_ne!(session, file);
        let (_, one) = label(&scene, 1.0);

        // Both at once: two bars of 34, the session's first.
        unusable.state.connected.set(true);
        unusable.state.revision.set(Some(0));
        unusable.ui.update();
        let scene = unusable.settled();
        assert_eq!(
            bars_over(&scene),
            [RectI::new(172, 0, 608, 34), RectI::new(172, 34, 608, 34)]
        );
        let mut texts = said(&scene);
        texts.sort_by(|a, b| a.glyphs[0].y.total_cmp(&b.glyphs[0].y));
        assert_eq!(texts.len(), 2);
        assert_eq!(texts[0].glyphs.len(), session);
        assert!(texts[0].glyphs[0].y < 34.0);
        assert_eq!(texts[1].glyphs.len(), file);
        assert!(texts[1].glyphs[0].y > 34.0 && texts[1].glyphs[0].y < 68.0);
        // The page is under both.
        assert_eq!(label(&scene, 1.0), (188.0, one + 34.0));
    }

    #[test]
    fn the_dot_and_the_bar_follow_a_session() {
        use crate::ipc::tests::session;
        use minka_ipc::fake::Fake;
        // The window as it is opened, on the socket of a stand-in session
        // that is older than needed.
        let server = Fake::new("frame-session", session(ipc::MINIMUM_REVISION - 1));
        let socket = server.socket.clone();
        let mut ui = Ui::new(move || linked(Store::sample(), &Options::default(), Some(socket)).1);
        first_frame(&mut ui, 1.0, WIDTH, HEIGHT);
        // The window starts its one link to a session (a picture starts
        // none: `shot::tests` looks for 0).
        assert_eq!(ipc::tests::STARTED.get(), 1);
        // Frames as a window draws them, until `done` says so. A test fails
        // if that takes ten seconds.
        let mut until = |what: &str, done: &dyn Fn(&Scene) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let now = Instant::now();
                ui.animate(now);
                ui.update();
                let scene = ui.paint(now);
                if done(&scene) {
                    return scene;
                }
                assert!(now < deadline, "waited ten seconds for {what}");
                std::thread::sleep(Duration::from_millis(4));
            }
        };
        let red = color(RED).snapped();
        let dim = color(RED_DIM).snapped();
        let bar = [RectI::new(172, 0, 608, 34)];

        // It connects: "shojiwm session", the dot `redDim` after its 200 ms,
        // and the bar, since the session said a revision below the needed.
        // It asks its settings too, which change nothing here.
        let asked = ["minka.revision", "settings.get"];
        let scene = until("the session", &|scene| {
            dot(scene).background == dim && bars_over(scene) == bar && server.methods() == asked
        });
        assert_eq!(caption(&scene), (28.0, 15));
        assert_eq!(said(&scene).len(), 1);

        // The session ends: "offline — saved only", the dot `red`, no bar.
        // It stays away until the test has seen that, however long the
        // test takes to look.
        server.leave();
        let scene = until("the session's end", &|scene| {
            dot(scene).background == red && bars_over(scene).is_empty()
        });
        assert_eq!(caption(&scene), (28.0, 20));
        assert!(said(&scene).is_empty());

        // A session is there again: the link finds it within a second of
        // its return and asks again.
        server.come_back();
        let again = [asked, asked].concat();
        let scene = until("the session again", &|scene| {
            dot(scene).background == dim && bars_over(scene) == bar && server.methods() == again
        });
        assert_eq!(caption(&scene), (28.0, 15));
    }

    #[test]
    fn the_dot_follows_the_connection() {
        let mut o = Open::new(1.0);
        let scene = o.paint();
        let offline = dot(&scene);
        assert_eq!(offline.background, color(RED).snapped());
        assert_eq!(offline.radii, [3.5; 4]);
        // "offline — saved only", 7 after the dot.
        assert_eq!(caption(&scene), (28.0, 20));

        let times = o.around(|o| {
            o.state.connected.set(true);
            o.ui.update();
        });
        let (before, after) = times;
        // The caption is "shojiwm session" at once; the dot has yet to change.
        let scene = o.frame(before);
        assert_eq!(caption(&scene), (28.0, 15));
        assert_eq!(dot(&scene).background, color(RED).snapped());
        if brisk(times) {
            // Half of the 200 ms in it is half way between the two colours,
            // as a change at a steady rate has it. The toolkit's own easing
            // would have it four fifths of the way.
            let half = dot(&o.frame(after + Duration::from_millis(100))).background;
            let middle = color(RED).mix(color(RED_DIM), 0.5);
            for (got, want) in [(half.r, middle.r), (half.g, middle.g), (half.b, middle.b)] {
                assert!((got - want).abs() < 0.02, "{half:?} and not {middle:?}");
            }
        }
        let scene = o.frame(after + Duration::from_millis(200));
        assert_eq!(dot(&scene).background, color(RED_DIM).snapped());
        assert_eq!(dot(&scene).rect, offline.rect);
    }
}
