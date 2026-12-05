//! The cursor page (modules/CursorPage.qml): the cursor's size, as a choice
//! row, and a card for each cursor theme installed with a picture of each of
//! its cursors. A click on a card sets `cursor.theme` to the theme's name,
//! and a size chip sets `cursor.size`, each in one write. The window hands
//! the saved settings to the compositor (`settings.apply`), whose
//! `apply_cursor_settings` (ShojiWM's minka/session.rs:60-86, run by every
//! apply, main.rs:105-114) changes its cursor at once and gives
//! XCURSOR_THEME and XCURSOR_SIZE to what it starts afterwards.
//!
//! What it does as the QML does:
//! - The section label, the size row (16, 20, 24, 32 and 48, the chip of 24
//!   chosen while the settings have no size), the note, and the cards, 8
//!   apart, in the order of the themes' names (CursorPage.qml:72-114).
//! - A card (:117-201) is as wide as the page, `surface` with a corner of 8
//!   and a border of 1: `red` for the theme in use, `redDim` under the
//!   pointer, `line` otherwise. 12 in from its edge, its name (Roboto Flex at
//!   13, `text`, semibold for the theme in use), "<n> cursors" and, for the
//!   theme in use, "in use" (monospace at 10, `textFaint` and `red`), 8
//!   apart; 10 under them, a picture of each cursor in a slot of 26, the
//!   slots 6 apart both ways and wrapping, 17 to a row in the window's first
//!   size. A picture keeps its shape and is centred in its slot
//!   (`PreserveAspectFit`).
//! - The theme in use is the one the settings name, compared as it is
//!   written, and "Adwaita" while they name none (:27, :122-123), unless
//!   the session is known to run another then (below).
//! - The themes, cursors and pictures are those the QML's script found and
//!   picked (`xcursor.rs`).
//! - "scanning installed cursor themes…" while it looks and "no cursor
//!   themes found" when it found none, Roboto Flex at 12, `textFaint`
//!   (:104-112). The themes are looked for once: one installed meanwhile
//!   shows in a new window.
//!
//! What it does that the QML does not:
//! - The themes are looked for the first time the page is shown, not when
//!   the window opens (the plan's RISKS 12), and with the pictures read on a
//!   thread of its own, in memory: no python3, no Pillow and no PNG cache.
//! - "scanning…" waits 200 ms, as the wallpaper page's progress bar does,
//!   and has md3e's progress bar under it; a scan that ends sooner shows
//!   neither.
//! - A click on the card of the theme the settings file names writes
//!   nothing while the session runs it or is not known to run another, and
//!   neither does the chip of the size shown (the QML wrote again). While
//!   the session is known to run another theme, the click writes it again,
//!   so it is sent to the session (M6), but not under `--no-apply`, which
//!   sends nothing. The card shown in use only because
//!   the file names no theme, or because the file is not there or holds
//!   nothing and was seeded, does write: the compositor then runs a
//!   fallback of its own.
//! - While the file names no theme the compositor would take, the card in
//!   use is the theme the session runs, when it is known to run one, and
//!   "Adwaita" otherwise: the compositor's own fallback from minkade's
//!   revision 6 config (its minka/session.rs; an older session's is
//!   Bibata-Modern-Ice, which is not installed, and it is then not known to
//!   run one).
//! - A size picked while the settings name no theme the compositor takes
//!   writes a theme with it ([`size`]).
//! - A line in `warnAmber` says which theme the session runs when the
//!   settings name another, or none ([`session_says`]).
//! - md3e's cards and chips: the pointer, a state layer, the keyboard's
//!   focus, Enter and Space; the chosen chip red with md3e's check.
//! - A colour of a cursor above its alpha is drawn at the alpha, which is
//!   about what the QML drew (`xcursor::Frame`).

use crate::defaults;
use crate::kit::{Setting, choice_row, note, shown_when};
use crate::pages::scan::Kind;
use crate::pages::{column, first_section};
use crate::state::{AppState, Page, SessionTheme, usable_theme};
use crate::store::Store;
use crate::theme::*;
use crate::xcursor::{self, Dirs, Found, Preview, Theme};
use anti_webui::prelude::*;
use anti_webui_md3e::components::{CardKind, indeterminate_linear_progress, styled_clickable_card};
use serde_json::{Value, json};
use std::rc::Rc;

/// The keys the page sets (CursorPage.qml:89-90, :138).
pub const SIZE_KEY: &str = "cursor.size";
pub const THEME_KEY: &str = "cursor.theme";

/// The sizes the row offers, label and value (CursorPage.qml:82-88).
pub const SIZES: [(&str, u32); 5] = [("16", 16), ("20", 20), ("24", 24), ("32", 32), ("48", 48)];

/// The page's words (:95-97, :107-108, :172).
pub const NOTE: &str = "pick a theme below — applies immediately to the compositor cursor and \
                        to newly launched apps; apps already running keep their own cursor \
                        until restarted";
pub const SCANNING: &str = "scanning installed cursor themes…";
pub const NONE_FOUND: &str = "no cursor themes found";
pub const IN_USE: &str = "in use";
/// What the line on the session's theme says after it under `--no-apply`.
pub const NOT_APPLIED: &str = " — not applied (--no-apply)";

/// A cursor's slot, and between slots both ways (:181, :189-190).
pub const SLOT: f32 = 26.0;
pub const SLOT_GAP: f32 = 6.0;
/// A card's corners and border (:127-129), and how far in its content is
/// (`anchors.margins: 12`, :147): the toolkit puts what a box holds inside
/// its border, so the padding is that less the border.
pub const CARD_RADIUS: f32 = 8.0;
const CARD_BORDER: f32 = 1.0;
pub const CARD_INSET: f32 = 12.0;
/// Between the name, the count and "in use" (:151), and between them and
/// the pictures (:148).
const HEAD_GAP: f32 = 8.0;
pub const PICTURES_TOP: f32 = 10.0;
/// Between the cards: the page's spacing, which the QML's Repeater's cards
/// had in its column (:70).
const CARD_GAP: f32 = 8.0;
/// Between "scanning…" and the progress bar under it.
const BAR_GAP: f32 = 6.0;

/// How the page begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    /// It looks for the themes the first time it is shown.
    #[default]
    Scan,
    /// It is looking and goes on for ever, and has been for longer than
    /// `pages::scan::SLOW`: what `--shot cursor-scanning` draws. No place
    /// is read.
    Held,
}

/// What makes the scan: a scan of the places, made on the UI thread when
/// the scan starts and run on a thread of its own. The page's reads the
/// places (`xcursor::scan`); a test's can hold it back, or note where it
/// ran.
type Jobs = crate::pages::scan::Jobs<Dirs, Found>;
/// The page's scan (`pages::scan`), which is started once: the themes are
/// looked for the first time the page shows.
type Scan = crate::pages::scan::Scan<Dirs, Found>;

/// What the page's scan is and says.
const SCAN: Kind<Dirs, Found> = Kind {
    page: Page::Cursor,
    thread: "minkaconf-cursors",
    none: Dirs::is_none,
    left_out: note_left_out,
    failed: "the cursor themes could not be looked for",
};

/// The cursor page, begun as `start` says: the window's is [`Start::Scan`].
pub fn page_with(state: AppState, start: Start) -> Div {
    build(
        state,
        start,
        Rc::new(|| Box::new(|dirs: &Dirs| xcursor::scan(dirs))),
    )
}

/// The size row's options.
pub fn size_options() -> Vec<(&'static str, Value)> {
    SIZES
        .iter()
        .map(|&(label, size)| (label, json!(size)))
        .collect()
}

/// The setting the size chips read and write: `cursor.size`, or 24 while
/// the settings have none (the compositor runs 24 for a missing or null
/// size too, `cursor_size` in its minka/shared.rs).
///
/// A size pick writes `cursor.size`, and, when the settings name no theme
/// the compositor takes (none, not text, blank, or holding a NUL:
/// `state::usable_theme`), a theme with it in the same write: ShojiWM's
/// `apply_cursor_settings` (minka/session.rs:65-69) does nothing without
/// one, so the size alone would not change the cursor the session draws
/// (the plan's CRITIQUE 1, #13). The theme is the one the session runs, as
/// its `settings.get` or the last apply it took said (`state::SessionTheme`),
/// so the cursor keeps its look; offline, before the session has said, or
/// when it runs none it was given, it is defaults.rs's "Adwaita", and the
/// cursor changes to that.
pub fn size(state: AppState) -> Setting {
    Setting::stored(
        state,
        |store| {
            store
                .get(SIZE_KEY)
                .cloned()
                .unwrap_or_else(|| defaults::of(SIZE_KEY))
        },
        move |store, size| {
            if usable_theme(store.get(THEME_KEY)).is_some() {
                return store.set(SIZE_KEY, size);
            }
            let theme = match state.session_theme.get_untracked() {
                SessionTheme::Named(theme) => Value::from(theme),
                SessionTheme::Unknown | SessionTheme::Unnamed => defaults::of(THEME_KEY),
            };
            store.patch_many([(SIZE_KEY, size), (THEME_KEY, theme)])
        },
    )
}

/// The theme the cards show in use: the settings', as it is, while it is
/// one the compositor takes (`state::usable_theme`); otherwise the theme the
/// session runs, when it is known to run one, and "Adwaita" when it is not
/// (M6).
fn shown_theme(store: &Store, session: &SessionTheme) -> Value {
    if usable_theme(store.get(THEME_KEY)).is_some() {
        return store.get(THEME_KEY).cloned().unwrap_or(Value::Null);
    }
    match session {
        SessionTheme::Named(theme) => Value::from(theme.clone()),
        SessionTheme::Unknown | SessionTheme::Unnamed => defaults::of(THEME_KEY),
    }
}

/// A click on the card of `name`: one write of `cursor.theme`, unless the
/// file holds that name already. This asks the file, not what the cards
/// show: the card shown in use while the settings have no theme writes its
/// name.
///
/// A store that may still be seeded (`Store::seedable`: its file was not
/// there or held nothing, and nothing has been written) holds the seeded
/// "Adwaita", or the session's theme, though its file names none, so its
/// card writes too, with the seeded keys. Its first write ends the seeding,
/// and a second click writes nothing (slice 9 check, 29/11/2026).
///
/// A click on the file's theme while the session is known to run another
/// writes it again, which sends it to the session (M6). Not under
/// `--no-apply`: nothing is sent then, the session goes on running the
/// other theme, and every click would write the same file again.
fn pick(state: AppState, name: &str) {
    let mine = json!(name);
    let elsewhere = !state.no_apply
        && untrack(
            || matches!(state.session_theme.get(), SessionTheme::Named(runs) if runs != name),
        );
    if !elsewhere
        && untrack(|| state.read(|store| !store.seedable() && store.get(THEME_KEY) == Some(&mine)))
    {
        return;
    }
    // A refusal is noted in the log by `edit`, and the bar over the pages
    // says why.
    let _ = state.edit(|store| store.set(THEME_KEY, mine));
}

/// What the line on the session's theme says, if anything: `saved` is the
/// theme the settings name (`state::usable_theme`), and the line says only
/// when the session is known to run another. Its words are in the style of
/// the QML's notes on what the session runs (DisplaysPage.qml:779-798).
pub fn session_says(saved: Option<&str>, session: &SessionTheme, no_apply: bool) -> Option<String> {
    let SessionTheme::Named(runs) = session else {
        return None;
    };
    let said = match saved {
        Some(saved) if saved == runs => return None,
        Some(saved) => format!("saved {saved}, but the session runs {runs}"),
        None => format!("no theme saved; the session runs {runs}"),
    };
    Some(if no_apply {
        format!("{said}{NOT_APPLIED}")
    } else {
        said
    })
}

/// The line on the session's theme: Roboto Flex at 10, `warnAmber`,
/// wrapping; no room while it says nothing.
fn session_line(state: AppState) -> Div {
    let says = move || {
        let session = state.session_theme.get();
        state.read(|store| {
            session_says(usable_theme(store.get(THEME_KEY)), &session, state.no_apply)
        })
    };
    let shown = says;
    shown_when(
        div().child(ui_text(
            move || says().unwrap_or_default(),
            FONT_SIZE - 3.0,
            WARN_AMBER,
        )),
        move || shown().is_some(),
    )
}

/// Says in the log what a scan left out, if anything. Aliases are not
/// said: every theme has them.
fn note_left_out(found: &Found) {
    let plural = |n: usize, one: &'static str, more: &'static str| if n == 1 { one } else { more };
    if found.unreadable > 0 {
        minka_note::note!(
            "minkaconf: {} {} of the cursor themes could not be read",
            found.unreadable,
            plural(found.unreadable, "folder or file", "folders or files")
        );
    }
    if found.not_xcursor > 0 {
        minka_note::note!(
            "minkaconf: {} {} in the cursor themes left out: no Xcursor picture of 1 to 1024 \
             pixels a side in it",
            found.not_xcursor,
            plural(found.not_xcursor, "file", "files")
        );
    }
    if found.not_utf8 > 0 {
        minka_note::note!(
            "minkaconf: {} {} left out: the name is not UTF-8",
            found.not_utf8,
            plural(
                found.not_utf8,
                "cursor theme or cursor",
                "cursor themes or cursors"
            )
        );
    }
}

/// The page, begun as `start` says, its scan made by `jobs`.
fn build(state: AppState, start: Start, jobs: Jobs) -> Div {
    // A test counts the scans that are started: one is made as each is.
    #[cfg(test)]
    let jobs: Jobs = Rc::new(move || {
        tests::SCANS.with(|n| n.set(n.get() + 1));
        jobs()
    });
    let scan = Scan::new(state.cursor_dirs, jobs, SCAN);
    match start {
        Start::Scan => scan.on_first_visit(state.page),
        Start::Held => scan.hold(),
    }
    let (found, slow) = (scan.found, scan.slow);
    let themes = move || found.with(|f| f.as_ref().map(|f| f.themes.clone()).unwrap_or_default());
    let any = move || found.with(|f| f.as_ref().is_some_and(|f| !f.themes.is_empty()));
    let none = move || found.with(|f| f.as_ref().is_some_and(|f| f.themes.is_empty()));
    column(Page::Cursor)
        .child(section_label(first_section(Page::Cursor)))
        .child(choice_row("cursor size", size(state), size_options()))
        .child(note(NOTE))
        .child(session_line(state))
        .child(shown_when(
            div()
                .flex()
                .flex_col()
                .gap(BAR_GAP)
                .child(ui_text(
                    move || if slow.get() { SCANNING } else { NONE_FOUND },
                    FONT_SIZE - 1.0,
                    TEXT_FAINT,
                ))
                .child(show(move || slow.get(), indeterminate_linear_progress)),
            move || slow.get() || none(),
        ))
        .child(shown_when(
            div().flex().flex_col().gap(CARD_GAP).child(for_each(
                themes,
                |theme: &Theme| theme.name.clone(),
                move |theme| card(state, theme),
            )),
            any,
        ))
}

/// One theme's card (`themeCard`, :117-201): md3e's outlined card that
/// takes clicks, in the QML's corners, fill and border.
fn card(state: AppState, theme: Theme) -> Div {
    let Theme { name, cursors } = theme;
    let mine = json!(name);
    let in_use = move || {
        let session = state.session_theme.get();
        state.read(|store| shown_theme(store, &session)) == mine
    };
    let (lit, bold, tagged) = (in_use.clone(), in_use.clone(), in_use);
    let hovered = signal(false);
    let picked = name.clone();
    let count = format!("{} cursors", cursors.len());
    styled_clickable_card(CardKind::Outlined, None)
        .on_hover(move |inside| hovered.set(inside))
        // After the card's own, so these win over its corners of 12, its
        // `surface` (ground) and its border.
        .dyn_style(move |s| {
            let border = if lit() {
                RED
            } else if hovered.get() {
                RED_DIM
            } else {
                LINE
            };
            s.rounded(CARD_RADIUS)
                .bg(color(SURFACE))
                .border(CARD_BORDER)
                .border_color(color(border))
                .p(CARD_INSET - CARD_BORDER)
        })
        .on_click(move |_| pick(state, &picked))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(HEAD_GAP)
                .child(ui_text(name, FONT_SIZE, TEXT).dyn_style(move |s| {
                    s.font_weight(if bold() {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                }))
                .child(mono_text(count, FONT_SIZE - 3.0, TEXT_FAINT))
                .child(shown_when(
                    div().child(mono_text(IN_USE, FONT_SIZE - 3.0, RED)),
                    tagged,
                )),
        )
        .child(
            div()
                .mt(PICTURES_TOP)
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(SLOT_GAP)
                .children(cursors.iter().map(slot)),
        )
}

/// The size a picture of `width` by `height` is drawn at in its slot: as
/// large as fits, its shape kept.
pub fn fitted(width: u32, height: u32) -> (f32, f32) {
    let (w, h) = (width as f32, height as f32);
    let k = (SLOT / w).min(SLOT / h);
    (w * k, h * k)
}

/// A cursor's slot, with its picture in the middle. The pixels are drawn as
/// they are: no decode, no scaling on the CPU, no cache (`bitmap_view`).
fn slot(cursor: &Preview) -> Div {
    let (w, h) = fitted(cursor.width, cursor.height);
    let (bitmap, name) = (cursor.bitmap.clone(), cursor.name.clone());
    div()
        .flex_none()
        .w(SLOT)
        .h(SLOT)
        .flex()
        .items_center()
        .justify_center()
        .child(
            bitmap_view(move || Some(bitmap.clone()))
                .flex_none()
                .w(w)
                .h(h)
                // The cursor's name, for a screen reader: the QML's pictures
                // had none.
                .access(move |a| a.label(name.clone())),
        )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::drive::*;
    use crate::store::tests::Scratch;
    use crate::xcursor::FIXTURE;
    use crate::xcursor::tests::{cursor, picture, xcur};
    use anti_webui::core::Ui;
    use anti_webui::core::event::{NamedKey, WindowEvent};
    use anti_webui::core::geometry::{RectI, Scale, SizeI};
    use anti_webui::core::scene::{GlyphRun, Primitive, Quad, Scene};
    use std::cell::{Cell, RefCell};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    thread_local! {
        /// How many scans this thread's pages have started.
        pub(crate) static SCANS: Cell<usize> = const { Cell::new(0) };
    }

    fn scans() -> usize {
        SCANS.with(Cell::get)
    }

    /// Three themes in the last place: "Adwaita" of 3 cursors,
    /// "Breeze_Light" of 20 and "breeze_cursors" of 2, all 32 by 32; and
    /// "Wide" in the second, of one cursor 32 by 16. Each theme's in a
    /// colour of its own.
    fn places(s: &Scratch) -> PathBuf {
        let root = s.0.join("fx");
        let [_, local, _, usr] = FIXTURE.map(|name| root.join(name));
        for (theme, n, blue) in [
            ("Adwaita", 3, 40),
            ("Breeze_Light", 20, 120),
            ("breeze_cursors", 2, 200),
        ] {
            for i in 0..n {
                cursor(
                    &usr.join(theme).join("cursors"),
                    &format!("c{i:02}"),
                    [blue, 0, 0, 255],
                );
            }
        }
        let wide = local.join("Wide/cursors");
        std::fs::create_dir_all(&wide).unwrap();
        std::fs::write(
            wide.join("wide"),
            xcur(&[picture(32, 32, 16, [0, 0, 255, 255])]),
        )
        .unwrap();
        root
    }

    /// The page in a window as wide as the frame's pages and `height` high,
    /// over the settings file at `settings`, looking in `dirs`, shown.
    fn open(settings: &Path, dirs: Dirs, height: i32) -> Open {
        open_over(Store::load(settings), dirs, height)
    }

    fn open_over(store: Store, dirs: Dirs, height: i32) -> Open {
        Open::page(store, height, move |state| {
            state.cursor_dirs.set(dirs);
            state.page.set(Page::Cursor);
            page_with(state, Start::Scan)
        })
    }

    /// Waits for the scan, then plays the frames.
    fn waited(o: &mut Open) -> Scene {
        o.ui.wait_for_images(Duration::from_secs(10));
        o.ui.update();
        o.settle()
    }

    /// The cards, top to bottom: `surface`, the page's width, the corners
    /// and border of a card, and taller than the size row.
    fn cards(scene: &Scene) -> Vec<Quad> {
        let mut all: Vec<Quad> = quads(scene)
            .into_iter()
            .filter(|q| {
                q.background == color(SURFACE).snapped()
                    && q.rect.width == W as i32
                    && q.radii == [CARD_RADIUS; 4]
                    && q.border_widths == [1; 4]
                    && q.rect.height > 46
            })
            .collect();
        all.sort_by_key(|q| q.rect.y);
        all
    }

    /// Where the pictures are drawn, top to bottom and left to right.
    fn pictures(scene: &Scene) -> Vec<RectI> {
        fn of(scene: &Scene, all: &mut Vec<RectI>, dx: i32, dy: i32) {
            for p in &scene.primitives {
                match p {
                    Primitive::Image(i) => all.push(i.rect.translate(dx, dy)),
                    Primitive::Layer(l) => of(&l.content, all, dx + l.origin.x, dy + l.origin.y),
                    _ => {}
                }
            }
        }
        let mut all = Vec::new();
        of(scene, &mut all, 0, 0);
        all.sort_by_key(|r| (r.y, r.x));
        all
    }

    fn inside(rect: RectI, outer: RectI) -> bool {
        rect.x >= outer.x
            && rect.y >= outer.y
            && rect.right() <= outer.right()
            && rect.bottom() <= outer.bottom()
    }

    /// The runs `line` is drawn with in Roboto Flex at `size`, alone in a
    /// window: their glyphs, run by run.
    fn ui_glyphs(line: &str, size: f32) -> Vec<Vec<u32>> {
        let line = line.to_owned();
        let mut ui = Ui::new(move || {
            install();
            div().child(ui_text(line, size, TEXT))
        });
        ui.handle_event(WindowEvent::Resized {
            size: SizeI::new(1200, 100),
            scale: Scale::ONE,
        });
        ui.update();
        ui.animate(Instant::now());
        ui.update();
        runs(&ui.paint(Instant::now()))
            .iter()
            .map(|r| r.glyphs.iter().map(|g| g.id).collect())
            .collect()
    }

    /// The runs of `hex` at `size` in the scene.
    fn runs_of(scene: &Scene, hex: u32, size: f32) -> Vec<GlyphRun> {
        placed_runs(scene)
            .into_iter()
            .filter(|r| r.color == color(hex).snapped() && r.size == size)
            .collect()
    }

    /// Whether the scene has `line` in Roboto Flex, in `hex` at `size`, as
    /// runs that follow each other.
    fn ui_says(scene: &Scene, hex: u32, size: f32, line: &str) -> bool {
        let wanted = ui_glyphs(line, size);
        let have: Vec<Vec<u32>> = runs_of(scene, hex, size)
            .iter()
            .map(|r| r.glyphs.iter().map(|g| g.id).collect())
            .collect();
        have.windows(wanted.len()).any(|w| w == wanted.as_slice())
    }

    /// The run of a card's name, by its glyphs.
    fn name_run(scene: &Scene, name: &str) -> GlyphRun {
        let wanted = ui_glyphs(name, 13.0);
        assert_eq!(wanted.len(), 1, "{name} in one run");
        runs_of(scene, TEXT, 13.0)
            .into_iter()
            .find(|r| r.glyphs.iter().map(|g| g.id).collect::<Vec<_>>() == wanted[0])
            .unwrap_or_else(|| panic!("no name {name:?}"))
    }

    /// Which card is outlined in `hex`, by index.
    fn outlined(scene: &Scene, hex: u32) -> Vec<usize> {
        cards(scene)
            .iter()
            .enumerate()
            .filter(|(_, q)| q.border_color == color(hex).snapped())
            .map(|(i, _)| i)
            .collect()
    }

    fn middle(r: RectI) -> (f32, f32) {
        ((r.x + r.width / 2) as f32, (r.y + r.height / 2) as f32)
    }

    /// The middle of a card's top strip, over its name and clear of its
    /// pictures.
    fn on_card(q: &Quad) -> (f32, f32) {
        ((q.rect.x + q.rect.width / 2) as f32, (q.rect.y + 8) as f32)
    }

    #[test]
    fn scanned_the_page_has_the_qmls_items_and_a_card_of_each_theme() {
        let s = Scratch::new("cursor-page");
        let root = places(&s);
        let mut o = open(&s.file("{}"), Dirs::fixture(&root), 900);
        let scene = waited(&mut o);
        assert!(says(&scene, RED, 11.0, "cursor"));
        let (chips, filled) = chips(&scene);
        assert_eq!(chips.len(), 5, "{chips:?}");
        assert_eq!(filled, Some(2), "24 while the settings have no size");
        // The note, in two lines.
        let note = runs_of(&scene, TEXT_MUTED, 11.0);
        let start = &ui_glyphs("pick a theme below", 11.0)[0];
        let first: Vec<u32> = note[0].glyphs.iter().map(|g| g.id).collect();
        assert!(first.starts_with(start), "{first:?}");
        let lines: std::collections::BTreeSet<i32> = note
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.y.round() as i32))
            .collect();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            runs_of(&scene, TEXT_FAINT, 12.0).is_empty(),
            "no placeholder"
        );
        // Four cards, as wide as the page's rows, in the order of their
        // names, 8 apart.
        let cards = cards(&scene);
        assert_eq!(cards.len(), 4, "{cards:?}");
        for (q, name) in cards
            .iter()
            .zip(["Adwaita", "Breeze_Light", "Wide", "breeze_cursors"])
        {
            assert_eq!((q.rect.x, q.rect.width), (16, 576), "{name}");
            let run = name_run(&scene, name);
            let (x, y) = (run.glyphs[0].x, run.glyphs[0].y);
            assert!(
                inside(RectI::new(x as i32, y as i32 - 10, 1, 10), q.rect),
                "{name}"
            );
            // 12 in from the card's edge.
            assert!((x - (q.rect.x + 12) as f32).abs() < 1.5, "{name}: {x}");
        }
        for pair in cards.windows(2) {
            let gap = pair[1].rect.y - pair[0].rect.bottom();
            assert!((7..=9).contains(&gap), "{gap}");
        }
        // Under the note, where the QML's first card is: 16, the label of
        // 14.98, 8, the row of 46, 8, the note's two lines of 12.89, 8.
        assert!((cards[0].rect.y - 127).abs() <= 1, "{:?}", cards[0].rect);
        for count in ["3 cursors", "20 cursors", "1 cursors", "2 cursors"] {
            assert!(says(&scene, TEXT_FAINT, 10.0, count), "{count}");
        }
        // A card of one row of slots is 12 + 15.23 + 10 + 26 + 12 high, of
        // two 32 more.
        assert!(
            (cards[0].rect.height - 75).abs() <= 1,
            "{:?}",
            cards[0].rect
        );
        assert!(
            (cards[1].rect.height - 107).abs() <= 1,
            "{:?}",
            cards[1].rect
        );
        // The pictures: 26 by 26, 17 to a row, 32 apart, from 12 in.
        let all = pictures(&scene);
        assert_eq!(all.len(), 3 + 20 + 1 + 2);
        let breeze: Vec<RectI> = all
            .iter()
            .copied()
            .filter(|r| inside(*r, cards[1].rect))
            .collect();
        assert_eq!(breeze.len(), 20);
        let top = breeze[0].y;
        assert!(((top - cards[1].rect.y) - 37).abs() <= 1, "{top}");
        for (k, r) in breeze.iter().enumerate() {
            let (row, col) = (k / 17, k % 17);
            assert_eq!((r.width, r.height), (26, 26), "{k}");
            assert_eq!(r.x, 28 + 32 * col as i32, "{k}");
            assert_eq!(r.y, top + 32 * row as i32, "{k}");
        }
        // The picture of 32 by 16, as large as fits and in the middle.
        let wide: Vec<RectI> = all
            .iter()
            .copied()
            .filter(|r| inside(*r, cards[2].rect))
            .collect();
        assert_eq!(wide.len(), 1);
        let slot_top = cards[2].rect.y + 37;
        assert_eq!((wide[0].x, wide[0].width, wide[0].height), (28, 26, 13));
        assert!(
            (wide[0].y - (slot_top + 6)).abs() <= 1,
            "{:?} {slot_top}",
            wide[0]
        );
        assert_eq!(fitted(32, 16), (26.0, 13.0));
        assert_eq!(fitted(16, 48), (26.0 / 3.0, 26.0));
        assert_eq!(scans(), 1);
        assert_eq!(o.writes(), 0);
    }

    #[test]
    fn the_theme_in_use_is_outlined_in_red_named_in_semibold_and_said() {
        let s = Scratch::new("cursor-in-use");
        let root = places(&s);
        let path = s.file(r#"{"cursor": {"theme": "Breeze_Light"}}"#);
        let mut o = open(&path, Dirs::fixture(&root), 900);
        let scene = waited(&mut o);
        assert_eq!(outlined(&scene, RED), [1]);
        assert_eq!(outlined(&scene, LINE), [0, 2, 3]);
        assert!(says(&scene, RED, 10.0, IN_USE));
        assert_eq!(runs_of(&scene, RED, 10.0).len(), 1, "one card is in use");
        // Its name at the weight of 600, the others' not.
        let bold = name_run(&scene, "Breeze_Light").normalized_coords;
        let plain = name_run(&scene, "Adwaita").normalized_coords;
        assert_ne!(bold, plain);
        assert_eq!(plain, name_run(&scene, "Wide").normalized_coords);
        // Under the pointer: `redDim`, and away again: `line`.
        let wide = cards(&scene)[2].clone();
        let (x, y) = on_card(&wide);
        o.move_to(x, y);
        assert_eq!(outlined(&o.settle(), RED_DIM), [2]);
        o.move_to(600.0, 890.0);
        assert_eq!(outlined(&o.settle(), RED_DIM), Vec::<usize>::new());
        // The theme in use's own card under the pointer stays red.
        let (x, y) = on_card(&cards(&scene)[1]);
        o.move_to(x, y);
        assert_eq!(outlined(&o.settle(), RED), [1]);

        // With no theme in the settings the compositor takes, a null
        // included, "Adwaita" (M6: a session not known to run one); with one
        // it takes that no card is, none.
        for (text, red) in [
            ("{}", vec![0]),
            (r#"{"cursor": {"size": 24}}"#, vec![0]),
            (r#"{"cursor": {"theme": null}}"#, vec![0]),
            (r#"{"cursor": {"theme": "breeze_cursors "}}"#, vec![]),
            (r#"{"cursor": {"theme": "breeze_cursors"}}"#, vec![3]),
        ] {
            let mut o = open(&s.file(text), Dirs::fixture(&root), 900);
            let scene = waited(&mut o);
            assert_eq!(outlined(&scene, RED), red, "{text}");
            assert_eq!(runs_of(&scene, RED, 10.0).len(), red.len(), "{text}");
        }
    }

    /// While the file names no theme the compositor takes, the card in use
    /// is the one the session runs when it is known to run one, else
    /// "Adwaita" (M6).
    #[test]
    fn with_no_theme_saved_the_card_in_use_is_the_sessions() {
        let s = Scratch::new("cursor-session-in-use");
        let root = places(&s);
        for (session, red) in [
            (SessionTheme::Named("breeze_cursors".into()), vec![3]),
            (SessionTheme::Named("Not_Installed".into()), vec![]),
            (SessionTheme::Unknown, vec![0]),
            (SessionTheme::Unnamed, vec![0]),
        ] {
            for text in ["{}", r#"{"cursor": {"theme": "  "}}"#] {
                let mut o = open(&s.file(text), Dirs::fixture(&root), 900);
                o.state.session_theme.set(session.clone());
                let scene = waited(&mut o);
                assert_eq!(outlined(&scene, RED), red, "{session:?} {text}");
            }
        }
        // A theme saved is the one in use, whatever the session runs.
        let mut o = open(
            &s.file(r#"{"cursor": {"theme": "Wide"}}"#),
            Dirs::fixture(&root),
            900,
        );
        o.state
            .session_theme
            .set(SessionTheme::Named("breeze_cursors".into()));
        assert_eq!(outlined(&waited(&mut o), RED), [2]);
    }

    /// A click on the card of the theme the file names writes it again, and
    /// so hands it on, while the session is known to run another; while it
    /// runs that one, or is not known to run one, nothing (M6).
    #[test]
    fn the_saved_themes_card_is_sent_again_while_the_session_runs_another() {
        let s = Scratch::new("cursor-resend");
        let root = places(&s);
        let path = s.file(r#"{"cursor": {"size": 24, "theme": "Breeze_Light"}}"#);
        let mut o = open(&path, Dirs::fixture(&root), 900);
        waited(&mut o);
        // A place on the saved theme's card, the one in use. It is looked
        // for again after each change of the session's theme: the line that
        // says the session runs another moves the cards down by 20, and a
        // place measured before it is then on the card above.
        let saved_card = |o: &mut Open| {
            let scene = o.settle();
            assert_eq!(outlined(&scene, RED), [1]);
            on_card(&cards(&scene)[1])
        };
        for (session, writes) in [
            (SessionTheme::Unknown, 0),
            (SessionTheme::Unnamed, 0),
            (SessionTheme::Named("Breeze_Light".into()), 0),
            (SessionTheme::Named("Adwaita".into()), 1),
        ] {
            o.state.session_theme.set(session.clone());
            o.ui.update();
            let (x, y) = saved_card(&mut o);
            let before = o.writes();
            o.click(x, y);
            assert_eq!(o.writes() - before, writes, "{session:?}");
            assert_eq!(file(&path)["cursor"]["theme"], json!("Breeze_Light"));
        }
        // Each click, once.
        let (x, y) = saved_card(&mut o);
        o.click(x, y);
        assert_eq!(o.writes(), 2);
        assert_eq!(o.written.borrow()[1], file(&path));
        assert_eq!(file(&path)["cursor"]["theme"], json!("Breeze_Light"));

        // Under --no-apply nothing would be sent, so nothing is written
        // again either: not even the file is touched.
        let path = s.file(r#"{"cursor": {"size": 24, "theme": "Breeze_Light"}}"#);
        let dirs = Dirs::fixture(&root);
        let mut o = Open::page(Store::load(&path), 900, move |mut state| {
            state.no_apply = true;
            state.cursor_dirs.set(dirs);
            state.page.set(Page::Cursor);
            page_with(state, Start::Scan)
        });
        waited(&mut o);
        o.state
            .session_theme
            .set(SessionTheme::Named("Adwaita".into()));
        o.ui.update();
        let (x, y) = saved_card(&mut o);
        let before = stamp(&path);
        o.click(x, y);
        assert_eq!(o.writes(), 0);
        assert_eq!(stamp(&path), before);
    }

    #[test]
    fn a_click_on_a_card_writes_its_theme_once() {
        let s = Scratch::new("cursor-click");
        let root = places(&s);
        let path = s.file(r#"{"cursor": {"size": 32, "theme": "Adwaita"}, "kept": [1]}"#);
        let mut o = open(&path, Dirs::fixture(&root), 900);
        let scene = waited(&mut o);
        let (x, y) = on_card(&cards(&scene)[1]);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(
            file(&path),
            json!({ "cursor": { "size": 32, "theme": "Breeze_Light" }, "kept": [1] })
        );
        assert_eq!(o.written.borrow()[0], file(&path));
        let scene = o.settle();
        assert_eq!(outlined(&scene, RED), [1]);
        // Again on it: nothing, not even the file touched.
        let before = stamp(&path);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(stamp(&path), before);
        // On the picture of a cursor: the card's click too.
        let first = pictures(&scene)[0];
        let (x, y) = middle(first);
        o.click(x, y);
        assert_eq!(o.writes(), 2);
        assert_eq!(file(&path)["cursor"]["theme"], json!("Adwaita"));
    }

    #[test]
    fn the_card_in_use_only_by_default_writes_its_theme() {
        let s = Scratch::new("cursor-default-click");
        let root = places(&s);
        let path = s.file(r#"{"input": {}}"#);
        let mut o = open(&path, Dirs::fixture(&root), 900);
        let scene = waited(&mut o);
        assert_eq!(outlined(&scene, RED), [0]);
        let (x, y) = on_card(&cards(&scene)[0]);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(
            file(&path),
            json!({ "input": {}, "cursor": { "theme": "Adwaita" } })
        );
        o.click(x, y);
        assert_eq!(o.writes(), 1);
    }

    /// The settings a store over `path` holds once seeded with the defaults
    /// alone, as the window's state seeds it (`AppState::new`).
    fn seeded(path: &Path) -> Value {
        let mut store = Store::load(path);
        assert!(store.seedable(), "{path:?}");
        store.seed(None);
        store.value().clone()
    }

    /// A file that is not there, or holds nothing, names no theme, though the
    /// store is seeded with "Adwaita": a click on that card writes it, with
    /// every seeded key, once (the slice 9 check's t4a, 29/11/2026).
    #[test]
    fn the_card_in_use_only_by_seeding_writes_its_theme_with_the_seeded_keys() {
        let s = Scratch::new("cursor-seeded-click");
        let root = places(&s);
        let missing = s.0.join("absent.json");
        for path in [missing, s.file("  \n")] {
            let wanted = seeded(&path);
            assert_eq!(
                wanted["cursor"],
                json!({ "size": 24, "theme": "Adwaita" }),
                "{path:?}"
            );
            assert!(wanted["input"].is_object(), "{wanted}");
            let mut o = open(&path, Dirs::fixture(&root), 900);
            let scene = waited(&mut o);
            assert_eq!(outlined(&scene, RED), [0], "{path:?}");
            let (x, y) = on_card(&cards(&scene)[0]);
            o.click(x, y);
            assert_eq!(o.writes(), 1, "{path:?}");
            assert_eq!(file(&path), wanted, "{path:?}");
            assert_eq!(o.written.borrow()[0], wanted, "{path:?}");
            assert_eq!(outlined(&o.settle(), RED), [0], "{path:?}");
            // The file names it now: nothing, not even the file touched.
            let before = stamp(&path);
            o.click(x, y);
            assert_eq!(o.writes(), 1, "{path:?}");
            assert_eq!(stamp(&path), before, "{path:?}");
        }
    }

    /// The same with a session whose settings name no cursor, as the
    /// compositor's `defaults()` for a missing file has none: it runs its
    /// own fallback, and the click writes "Adwaita" and hands it on (the
    /// slice 9 check's t4d, 29/11/2026).
    #[test]
    fn with_a_session_the_card_in_use_only_by_seeding_writes_and_applies_its_theme() {
        use crate::ipc::tests::{idle, session, wait};
        use crate::ipc::{Applied, REVISION};
        use minka_ipc::fake::Fake;
        let s = Scratch::new("cursor-seeded-online");
        let root = places(&s);
        let path = s.0.join("minka-settings.json");
        let wanted = seeded(&path);
        let server = Fake::new("cursor-seeded", session(REVISION));
        let mut o = open(&path, Dirs::fixture(&root), 900);
        let state = o.state;
        let link = crate::ipc::start(state, Some(server.socket.clone()));
        wait("both answers", || {
            server.methods().len() == 2 && idle(&link)
        });
        assert_eq!(state.session_theme.get_untracked(), SessionTheme::Unnamed);
        let scene = waited(&mut o);
        assert_eq!(outlined(&scene, RED), [0]);
        assert!(runs_of(&scene, WARN_AMBER, 10.0).is_empty());
        let (x, y) = on_card(&cards(&scene)[0]);
        o.click(x, y);
        wait("the apply's answer", || {
            state.applied.get_untracked() != Applied::Sent
        });
        assert_eq!(state.applied.get_untracked(), Applied::Taken);
        let applies = || -> Vec<Value> {
            server
                .received()
                .into_iter()
                .filter(|(_, r)| r["method"] == "settings.apply")
                .map(|(_, r)| r["params"].clone())
                .collect()
        };
        assert_eq!(applies(), std::slice::from_ref(&wanted));
        assert_eq!(file(&path), wanted);
        assert_eq!(
            state.session_theme.get_untracked(),
            SessionTheme::Named("Adwaita".into())
        );
        // Again: nothing written, nothing handed on. An apply sent would
        // be waiting for its answer, so it has been received by then.
        let before = stamp(&path);
        o.click(x, y);
        wait("no request waiting", || idle(&link));
        assert_eq!(applies().len(), 1);
        assert_eq!(stamp(&path), before);
    }

    #[test]
    fn with_a_read_only_store_a_click_writes_nothing() {
        let s = Scratch::new("cursor-read-only");
        let root = places(&s);
        let mut o = open_over(Store::sample_unparseable(), Dirs::fixture(&root), 900);
        let scene = waited(&mut o);
        let (x, y) = on_card(&cards(&scene)[1]);
        o.click(x, y);
        let (all, _) = chips(&scene);
        let (x, y) = middle(all[4].rect);
        o.click(x, y);
        assert_eq!(o.writes(), 0);
        assert_eq!(o.stored(THEME_KEY), None);
        assert_eq!(o.stored(SIZE_KEY), None);
    }

    /// The chip of `label`'s middle.
    fn chip(scene: &Scene, label: &str) -> (f32, f32) {
        let at = SIZES.iter().position(|(l, _)| *l == label).unwrap();
        let (all, _) = chips(scene);
        middle(all[at].rect)
    }

    #[test]
    fn a_size_chip_writes_the_size_once_beside_a_theme_of_the_settings() {
        let s = Scratch::new("cursor-size");
        let path = s.file(r#"{"cursor": {"theme": "X"}}"#);
        let mut o = open(&path, Dirs::none(), 540);
        let scene = waited(&mut o);
        let (x, y) = chip(&scene, "32");
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(
            file(&path),
            json!({ "cursor": { "size": 32, "theme": "X" } })
        );
        let size = o.stored(SIZE_KEY).unwrap();
        assert!(size.is_u64(), "{size}");
        assert_eq!(chips(&o.settle()).1, Some(3));
        // The chosen one: nothing.
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        // The size shown while the settings have none: nothing either.
        let path = s.file(r#"{"cursor": {"theme": "X"}}"#);
        let mut o = open(&path, Dirs::none(), 540);
        let scene = waited(&mut o);
        let (x, y) = chip(&scene, "24");
        o.click(x, y);
        assert_eq!(o.writes(), 0);
    }

    /// C2: offline, a size picked while the settings name no theme the
    /// compositor takes writes "Adwaita" with it, in one write; with the
    /// session's theme known, that one.
    #[test]
    fn a_size_picked_without_a_theme_writes_a_theme_with_it() {
        let s = Scratch::new("cursor-size-theme");
        for text in [
            "{}",
            r#"{"cursor": {}}"#,
            r#"{"cursor": {"theme": null}}"#,
            r#"{"cursor": {"theme": 5}}"#,
            r#"{"cursor": {"theme": ""}}"#,
            r#"{"cursor": {"theme": "  "}}"#,
            r#"{"cursor": {"theme": "a\u0000b"}}"#,
        ] {
            for (session, theme) in [
                (SessionTheme::Unknown, "Adwaita"),
                (SessionTheme::Unnamed, "Adwaita"),
                (
                    SessionTheme::Named("breeze_cursors".into()),
                    "breeze_cursors",
                ),
            ] {
                let path = s.file(text);
                let mut o = open(&path, Dirs::none(), 540);
                o.state.session_theme.set(session.clone());
                let scene = waited(&mut o);
                let (x, y) = chip(&scene, "48");
                o.click(x, y);
                assert_eq!(o.writes(), 1, "{text} {session:?}");
                assert_eq!(
                    file(&path)["cursor"],
                    json!({ "size": 48, "theme": theme }),
                    "{text} {session:?}"
                );
            }
        }
        // A theme the compositor takes, padded: the size alone.
        let path = s.file(r#"{"cursor": {"theme": " X "}}"#);
        let mut o = open(&path, Dirs::none(), 540);
        o.state
            .session_theme
            .set(SessionTheme::Named("breeze_cursors".into()));
        let scene = waited(&mut o);
        let (x, y) = chip(&scene, "48");
        o.click(x, y);
        assert_eq!(file(&path)["cursor"], json!({ "size": 48, "theme": " X " }));
    }

    #[test]
    fn the_line_on_the_sessions_theme_says_only_when_it_runs_another() {
        let named = |t: &str| SessionTheme::Named(t.into());
        assert_eq!(
            session_says(Some("t"), &named("s"), false).as_deref(),
            Some("saved t, but the session runs s")
        );
        assert_eq!(
            session_says(None, &named("s"), false).as_deref(),
            Some("no theme saved; the session runs s")
        );
        assert_eq!(session_says(Some("s"), &named("s"), false), None);
        for session in [SessionTheme::Unknown, SessionTheme::Unnamed] {
            assert_eq!(session_says(Some("t"), &session, false), None);
            assert_eq!(session_says(None, &session, true), None);
        }
        assert_eq!(
            session_says(Some("t"), &named("s"), true).as_deref(),
            Some("saved t, but the session runs s — not applied (--no-apply)")
        );
        assert_eq!(
            session_says(None, &named("s"), true).as_deref(),
            Some("no theme saved; the session runs s — not applied (--no-apply)")
        );
    }

    /// The line drawn: Roboto Flex at 10, `warnAmber`, under the note and
    /// over the cards, which it moves down; none for a theme that is the
    /// session's once trimmed.
    #[test]
    fn the_line_on_the_sessions_theme_is_drawn_over_the_cards() {
        let s = Scratch::new("cursor-session-line");
        let root = places(&s);
        let saved_other = "saved Adwaita, but the session runs breeze_cursors";
        for (text, no_apply, said) in [
            (
                r#"{"cursor": {"theme": "Adwaita"}}"#,
                false,
                Some(saved_other.to_owned()),
            ),
            (
                r#"{"cursor": {"theme": "Adwaita"}}"#,
                true,
                Some(format!("{saved_other}{NOT_APPLIED}")),
            ),
            (
                r#"{"cursor": {"size": 24}}"#,
                false,
                Some("no theme saved; the session runs breeze_cursors".to_owned()),
            ),
            (r#"{"cursor": {"theme": " breeze_cursors "}}"#, false, None),
        ] {
            let path = s.file(text);
            let dirs = Dirs::fixture(&root);
            // The page's own copy of the state says --no-apply.
            let mut o = Open::page(Store::load(&path), 900, move |mut state| {
                state.no_apply = no_apply;
                state.cursor_dirs.set(dirs);
                state.page.set(Page::Cursor);
                page_with(state, Start::Scan)
            });
            let scene = waited(&mut o);
            let plain = cards(&scene)[0].rect.y;
            o.state
                .session_theme
                .set(SessionTheme::Named("breeze_cursors".into()));
            o.ui.update();
            let scene = o.settle();
            let lines = runs_of(&scene, WARN_AMBER, 10.0);
            match &said {
                Some(said) => {
                    assert!(ui_says(&scene, WARN_AMBER, 10.0, said), "{text}");
                    // One line of 11.72, and the spacing of 8.
                    let moved = cards(&scene)[0].rect.y - plain;
                    assert!((19..=21).contains(&moved), "{text}: {moved}");
                    let y = lines[0].glyphs[0].y;
                    assert!(
                        y > (plain - 8) as f32 && y < cards(&scene)[0].rect.y as f32,
                        "{y}"
                    );
                }
                None => {
                    assert!(lines.is_empty(), "{text}: {lines:?}");
                    assert_eq!(cards(&scene)[0].rect.y, plain, "{text}");
                }
            }
            // Unknown again: no line.
            o.state.session_theme.set(SessionTheme::Unknown);
            o.ui.update();
            let scene = o.settle();
            assert!(runs_of(&scene, WARN_AMBER, 10.0).is_empty(), "{text}");
            assert_eq!(cards(&scene)[0].rect.y, plain, "{text}");
            assert_eq!(o.writes(), 0);
        }
    }

    /// Scans that wait until the test lets each go.
    #[derive(Clone, Default)]
    struct Gates(Rc<RefCell<Vec<mpsc::Sender<()>>>>);

    impl Gates {
        fn jobs(&self) -> Jobs {
            let gates = self.0.clone();
            Rc::new(move || {
                let (go, wait) = mpsc::channel::<()>();
                gates.borrow_mut().push(go);
                Box::new(move |dirs: &Dirs| {
                    let _ = wait.recv();
                    xcursor::scan(dirs)
                })
            })
        }

        fn open(&self, n: usize) {
            self.0.borrow()[n].send(()).unwrap();
        }
    }

    fn open_gated(settings: &Path, dirs: Dirs, gates: &Gates) -> Open {
        let jobs = gates.jobs();
        Open::page(Store::load(settings), 900, move |state| {
            state.cursor_dirs.set(dirs);
            state.page.set(Page::Cursor);
            build(state, Start::Scan, jobs)
        })
    }

    /// The progress bar: md3e's straight one, 240 by 4, a shader.
    fn bar(scene: &Scene) -> bool {
        shader_rects(scene)
            .iter()
            .any(|r| (r.width, r.height) == (240, 4))
    }

    #[test]
    fn while_it_scans_nothing_shows_and_after_200_ms_the_bar_and_scanning() {
        let s = Scratch::new("cursor-scanning");
        let root = places(&s);
        let gates = Gates::default();
        let before = Instant::now();
        let mut o = open_gated(&s.file("{}"), Dirs::fixture(&root), &gates);
        let built = Instant::now();
        let scanning = |scene: &Scene| ui_says(scene, TEXT_FAINT, 12.0, SCANNING);
        let scene = o.ui.paint(Instant::now());
        assert!(cards(&scene).is_empty());
        assert!(!bar(&scene) && !scanning(&scene), "not at once");
        o.at(before + Duration::from_millis(150));
        let scene = o.ui.paint(Instant::now());
        assert!(!bar(&scene) && !scanning(&scene), "not at 150 ms");
        o.at(built + Duration::from_millis(250));
        let scene = o.ui.paint(Instant::now());
        assert!(bar(&scene), "after 200 ms");
        assert!(scanning(&scene));
        assert!(!ui_says(&scene, TEXT_FAINT, 12.0, NONE_FOUND));
        gates.open(0);
        let scene = waited(&mut o);
        assert!(!bar(&scene) && !scanning(&scene));
        assert_eq!(cards(&scene).len(), 4);
    }

    #[test]
    fn with_nothing_found_the_page_says_so_once_it_has_looked() {
        let s = Scratch::new("cursor-none");
        let gates = Gates::default();
        let mut o = open_gated(&s.file("{}"), Dirs::fixture(&s.0.join("empty")), &gates);
        let none = |scene: &Scene| ui_says(scene, TEXT_FAINT, 12.0, NONE_FOUND);
        assert!(!none(&o.ui.paint(Instant::now())));
        gates.open(0);
        let scene = waited(&mut o);
        assert!(none(&scene));
        assert!(!bar(&scene));
        assert!(cards(&scene).is_empty());
        // Right under the note: 8, as any item of the page.
        let note = runs_of(&scene, TEXT_MUTED, 11.0);
        let said = runs_of(&scene, TEXT_FAINT, 12.0);
        assert!(said[0].glyphs[0].y > note.last().unwrap().glyphs[0].y + 12.0);
        // And with no place at all, as a picture without --cursors has it.
        let mut o = open(&s.file("{}"), Dirs::none(), 540);
        assert!(none(&waited(&mut o)));
    }

    #[test]
    fn the_themes_are_looked_for_on_the_first_visit_only_and_off_the_ui_thread() {
        let s = Scratch::new("cursor-first-visit");
        let root = places(&s);
        let path = s.file("{}");
        let mut o = Open::sized(
            Store::load(&path),
            SizeI::new(crate::frame::WIDTH, crate::frame::HEIGHT),
            move |state| {
                state.cursor_dirs.set(Dirs::fixture(&root));
                crate::frame::root(state)
            },
        );
        waited(&mut o);
        assert_eq!(scans(), 0, "the window opens on the input page");
        o.state.page.set(Page::Cursor);
        o.ui.update();
        assert_eq!(scans(), 1);
        let scene = waited(&mut o);
        assert_eq!(cards(&scene).len(), 4);
        for page in [
            Page::Input,
            Page::Wallpaper,
            Page::Cursor,
            Page::Layout,
            Page::Cursor,
        ] {
            o.state.page.set(page);
            o.ui.update();
        }
        waited(&mut o);
        assert_eq!(scans(), 1);
        // The thread a scan runs on.
        let ran_on: Arc<Mutex<Option<String>>> = Arc::default();
        let kept = ran_on.clone();
        let jobs: Jobs = Rc::new(move || {
            let kept = kept.clone();
            Box::new(move |dirs: &Dirs| {
                *kept.lock().unwrap() = std::thread::current().name().map(str::to_owned);
                xcursor::scan(dirs)
            })
        });
        let root = s.0.join("fx");
        let mut o = Open::page(Store::load(&path), 900, move |state| {
            state.cursor_dirs.set(Dirs::fixture(&root));
            state.page.set(Page::Cursor);
            build(state, Start::Scan, jobs)
        });
        assert_eq!(cards(&waited(&mut o)).len(), 4);
        assert_eq!(ran_on.lock().unwrap().as_deref(), Some("minkaconf-cursors"));
        assert_ne!(std::thread::current().name(), Some("minkaconf-cursors"));
    }

    #[test]
    fn a_held_scan_reads_no_place_and_shows_the_bar() {
        let s = Scratch::new("cursor-held");
        let root = places(&s);
        let mut o = Open::page(Store::load(s.file("{}")), 900, move |state| {
            state.cursor_dirs.set(Dirs::fixture(&root));
            state.page.set(Page::Cursor);
            page_with(state, Start::Held)
        });
        let scene = o.settle();
        assert!(bar(&scene));
        assert!(ui_says(&scene, TEXT_FAINT, 12.0, SCANNING));
        assert!(cards(&scene).is_empty());
        assert_eq!(scans(), 0);
    }

    #[test]
    fn the_keys_reach_the_cards() {
        let s = Scratch::new("cursor-keys");
        let root = places(&s);
        let path = s.file(r#"{"cursor": {"theme": "Wide"}}"#);
        let mut o = open(&path, Dirs::fixture(&root), 900);
        waited(&mut o);
        // The five chips, then the first card.
        for _ in 0..6 {
            o.key(NamedKey::Tab);
        }
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 1);
        assert_eq!(file(&path)["cursor"]["theme"], json!("Adwaita"));
        o.key(NamedKey::Tab);
        o.key(NamedKey::Space);
        assert_eq!(o.writes(), 2);
        assert_eq!(file(&path)["cursor"]["theme"], json!("Breeze_Light"));
    }

    #[test]
    fn the_last_card_of_a_long_page_is_reached_with_the_wheel_and_picked() {
        let s = Scratch::new("cursor-scroll");
        let root = places(&s);
        // Three themes of three rows more, so the page is taller than 540.
        for theme in ["Zeta1", "Zeta2", "Zeta3"] {
            for i in 0..40 {
                cursor(
                    &root.join("usr").join(theme).join("cursors"),
                    &format!("c{i:02}"),
                    [9, 9, 9, 255],
                );
            }
        }
        let path = s.file("{}");
        let mut o = open(&path, Dirs::fixture(&root), 540);
        waited(&mut o);
        for _ in 0..20 {
            o.wheel(300.0, 300.0, false);
        }
        let scene = o.settle();
        let last = cards(&scene).last().unwrap().clone();
        assert!(last.rect.bottom() <= 540, "{:?}", last.rect);
        let name = name_run(&scene, "breeze_cursors").glyphs[0].y as i32;
        assert!(
            name > last.rect.y && name < last.rect.bottom(),
            "{name} {:?}",
            last.rect
        );
        let (x, y) = on_card(&last);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(file(&path)["cursor"]["theme"], json!("breeze_cursors"));
    }

    /// C2 and C3 with a session: its theme from settings.get, the size and
    /// that theme in one write and one apply, the line on it gone once it
    /// runs what the file names, and once it is gone. A session that runs
    /// none it was given, or gives no settings, has "Adwaita" written.
    #[test]
    fn with_a_session_a_size_writes_its_theme_and_the_line_follows_it() {
        use crate::ipc::tests::{idle, session, wait};
        use crate::ipc::{Applied, REVISION};
        use minka_ipc::fake::Fake;
        let s = Scratch::new("cursor-online");
        let root = places(&s);
        // A link lasts as long as the process, and its events land on this
        // thread whenever it waits: each window is kept, with its session,
        // until the test ends, so no link outlives the state it sets.
        let mut kept = Vec::new();
        for (name, answer, said, theme) in [
            (
                "cursor-online-named",
                json!({ "result": { "cursor": { "theme": "breeze_cursors", "size": 48 } } }),
                SessionTheme::Named("breeze_cursors".into()),
                "breeze_cursors",
            ),
            (
                "cursor-online-unnamed",
                json!({ "result": { "cursor": { "theme": "", "size": 48 } } }),
                SessionTheme::Unnamed,
                "Adwaita",
            ),
            (
                "cursor-online-error",
                json!({ "error": "unknown method: settings.get" }),
                SessionTheme::Unknown,
                "Adwaita",
            ),
        ] {
            let rest = session(REVISION);
            let server = Fake::new(name, move |request| match request["method"].as_str() {
                Some("settings.get") => Some(answer.clone()),
                _ => rest(request),
            });
            let path = s.file(r#"{"input": {}}"#);
            let mut o = open(&path, Dirs::fixture(&root), 900);
            let state = o.state;
            // In place of the writes `Open` keeps: what is saved goes to
            // the session.
            let link = crate::ipc::start(state, Some(server.socket.clone()));
            wait("both answers", || {
                server.methods().len() == 2 && idle(&link)
            });
            assert_eq!(state.session_theme.get_untracked(), said, "{name}");
            let scene = waited(&mut o);
            let line = format!("no theme saved; the session runs {theme}");
            assert_eq!(
                ui_says(&scene, WARN_AMBER, 10.0, &line),
                theme != "Adwaita",
                "{name}"
            );
            let (x, y) = chip(&scene, "32");
            o.click(x, y);
            wait("the apply's answer", || {
                state.applied.get_untracked() != Applied::Sent
            });
            assert_eq!(state.applied.get_untracked(), Applied::Taken, "{name}");
            let applies: Vec<Value> = server
                .received()
                .into_iter()
                .filter(|(_, r)| r["method"] == "settings.apply")
                .map(|(_, r)| r["params"].clone())
                .collect();
            assert_eq!(applies.len(), 1, "{name}");
            let cursor = json!({ "size": 32, "theme": theme });
            assert_eq!(applies[0]["cursor"], cursor, "{name}");
            assert_eq!(
                file(&path),
                json!({ "input": {}, "cursor": cursor }),
                "{name}"
            );
            o.ui.update();
            let scene = o.settle();
            assert!(runs_of(&scene, WARN_AMBER, 10.0).is_empty(), "{name}");
            assert_eq!(
                state.session_theme.get_untracked(),
                SessionTheme::Named(theme.into()),
                "{name}"
            );
            if theme == "breeze_cursors" {
                // Another theme: once the session has taken it, it runs that
                // one, and there is no line.
                let (x, y) = on_card(&cards(&scene)[1]);
                o.click(x, y);
                wait("the second apply's answer", || {
                    state.applied.get_untracked() == Applied::Taken
                        && state.session_theme.get_untracked()
                            == SessionTheme::Named("Breeze_Light".into())
                });
                o.ui.update();
                assert!(runs_of(&o.settle(), WARN_AMBER, 10.0).is_empty());
                // The session goes: nothing is known of it, and no line.
                server.leave();
                wait("the disconnect", || !state.connected.get_untracked());
                assert_eq!(state.session_theme.get_untracked(), SessionTheme::Unknown);
                o.ui.update();
                assert!(runs_of(&o.settle(), WARN_AMBER, 10.0).is_empty());
            }
            kept.push((o, server, link));
        }
    }
}
