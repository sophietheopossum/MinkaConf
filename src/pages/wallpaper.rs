//! The wallpaper page (modules/WallpaperPage.qml): the pictures found in
//! the wallpaper places (`wallpapers.rs`), as tiles in two sections, the
//! user's and the system's, and a click on one sets `shell.wallpaper` to its
//! path, in one write. MinkaShell reads the file again when its time of
//! change does (MinkaShell/src/settings.rs:1-6), so the background swaps.
//! The QML's items in its order, words and sizes, with md3e's chips, cards
//! and pictures where the QML drew its own.
//!
//! What it does as the QML does:
//! - A tile is 172 by 104 with a corner of 7, in `surface`, with a border of
//!   1 in `line`, or of 2 in `red` for the wallpaper that is set (the path
//!   the same, :94-101). Its picture fills it 2 in from its edge, cut to
//!   fill (:103-111), and a strip 20 high across the picture's foot holds
//!   the name, 6 in from each end, monospace at 10 in `text` (:113-132).
//! - Tiles are 10 apart both ways and wrap at the page's width (:221-230):
//!   three to a row in the window's first size.
//! - "no wallpaper" is chosen while the setting is "" or not set, and sets
//!   it to "" (:160-185); it is not a removal of the key.
//! - A section with no tiles takes no room and says so in a note (:232-238,
//!   :259-265).
//!
//! What it does that the QML does not:
//! - The places are looked in the first time the page is shown, not when
//!   the window opens (the plan's RISKS 12), and again on "rescan". The
//!   walk and every decode are off the UI thread: the walk on a thread of
//!   its own, the decodes on the toolkit's workers, each of the whole
//!   picture, then halved to the smallest half no smaller than its painted
//!   size (anti-webui-core images/decode.rs, `planned_size`, `still`).
//! - A rescan while one runs is not lost: the later result is the one shown
//!   (the QML cleared its list while its scan ran on, and built from what
//!   came after).
//! - The notes that say a section is empty wait for the first result; the
//!   QML showed both while it scanned. A scan that takes longer than 200 ms
//!   shows md3e's progress bar under the chips meanwhile.
//! - The strip is `ground` at 0.69, where the QML had a literal of its own,
//!   #101319 at 176/255 (:119), and ends a name too long for it in "…", as
//!   the QML's `elide` did.
//! - The picture's corners are rounded (5, the tile's less its inset); the
//!   QML's were square. A picture that cannot be shown has md3e's broken
//!   picture icon; the QML's tile was blank.
//! - Choosing what is chosen writes nothing (the QML wrote again), and so
//!   does "no wallpaper" while there is none; the tiles and the chips take
//!   the keyboard's focus, Enter and Space, and show the pointer and the
//!   focus.
//! - A setting that is not text (a null, a number) reads as "", as
//!   MinkaShell reads it, so "no wallpaper" is chosen; the QML's string
//!   property matched no tile and no chip.
//! - md3e's chips are 32 high where the QML's were 26, so all below them is
//!   6 lower.

use crate::kit::{Setting, note, shown_when};
use crate::pages::scan::Kind;
use crate::pages::{column, first_section};
use crate::state::{AppState, Page};
use crate::theme::*;
use crate::wallpapers::{self, Found, Roots, Wallpaper};
use anti_webui::prelude::*;
use anti_webui_md3e::components::{
    CardKind, ChipStyle, image, indeterminate_linear_progress, styled_assist_chip,
    styled_clickable_card, styled_filter_chip,
};
use anti_webui_md3e::icons;
use serde_json::{Value, json};
use std::rc::Rc;

/// The key a tile sets (WallpaperPage.qml:20, :137).
pub const KEY: &str = "shell.wallpaper";

/// A tile (WallpaperPage.qml:96-101).
pub const TILE_W: f32 = 172.0;
pub const TILE_H: f32 = 104.0;
const TILE_RADIUS: f32 = 7.0;
/// Between tiles, both ways (`spacing: 10`, :223, :250).
pub const TILE_GAP: f32 = 10.0;
/// The picture's place in its tile: 2 in from the tile's edge, whatever the
/// border's width (`anchors.margins: 2`, :105). The toolkit puts what a box
/// holds inside its border, so that is 2 less the border.
const PICTURE_INSET: f32 = 2.0;
const PICTURE_W: f32 = TILE_W - 2.0 * PICTURE_INSET;
const PICTURE_H: f32 = TILE_H - 2.0 * PICTURE_INSET;
/// The tile's border: 1, and 2 for the wallpaper that is set (:100).
const BORDER: f32 = 1.0;
const CHOSEN_BORDER: f32 = 2.0;
/// The strip over the foot of the picture, and its name's room from each
/// end (:118, :124-125).
pub const STRIP_H: f32 = 20.0;
pub const STRIP_PAD: f32 = 6.0;
/// The name's room in the strip: the picture's width less the two pads.
const NAME_W: f32 = PICTURE_W - 2.0 * STRIP_PAD;
/// The strip's opacity: the QML's `#b0` (:119), 176/255.
pub const STRIP_ALPHA: f32 = 0.69;
/// Between the chips (`spacing: 8`, :158), and over each section's caption
/// (`topPadding: 8`, :214, :241).
const CHIP_GAP: f32 = 8.0;
const CAPTION_TOP: f32 = 8.0;

/// The captions and notes of the two sections (:215, :234, :242, :261).
pub const USER_CAPTION: &str = "~/Pictures/wallpapers";
pub const NO_USER: &str = "no images found — drop some in ~/Pictures/wallpapers";
pub const SYSTEM_CAPTION: &str = "system & packages";
pub const NO_SYSTEM: &str = "no wallpaper packages installed";

/// How the page begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    /// It looks in the places the first time it is shown.
    #[default]
    Scan,
    /// It is looking and goes on for ever, and has been for longer than
    /// `pages::scan::SLOW`: what `--shot wallpaper-scanning` draws. No
    /// place is read.
    Held,
}

/// What makes the walk of each scan: a walk of the places, made on the UI
/// thread when the scan starts and run on a thread of its own. The page's
/// walks the places (`wallpapers::scan`); a test's can hold one back.
type Walks = crate::pages::scan::Jobs<Roots, Found>;
/// The page's scans (`pages::scan`): the places are looked in the first
/// time the page shows and again on "rescan", and of two that run the
/// later is the one shown.
type Scan = crate::pages::scan::Scan<Roots, Found>;

/// What the page's scan is and says.
const SCAN: Kind<Roots, Found> = Kind {
    page: Page::Wallpaper,
    thread: "minkaconf-wallpapers",
    none: Roots::is_none,
    left_out: note_left_out,
    failed: "the wallpaper places could not be looked in",
};

/// The wallpaper page, begun as `start` says: the window's is
/// [`Start::Scan`].
pub fn page_with(state: AppState, start: Start) -> Div {
    build(
        state,
        start,
        Rc::new(|| Box::new(|roots: &Roots| wallpapers::scan(roots))),
    )
}

/// The setting the tiles and "no wallpaper" read and write: the path of the
/// wallpaper, or "" for none, which is also what a missing key or one that
/// is not text reads as. It is read by the rule MinkaShell draws the
/// background by (`minka_settings::wallpaper`).
pub fn wallpaper(state: AppState) -> Setting {
    Setting::stored(
        state,
        |store| Value::from(minka_settings::wallpaper(store.value())),
        |store, value| store.set(KEY, value),
    )
}

/// Says in the log what a scan left out, if anything.
fn note_left_out(found: &Found) {
    if found.unreadable > 0 {
        minka_note::note!(
            "minkaconf: {} {} under the wallpaper places could not be read",
            found.unreadable,
            if found.unreadable == 1 {
                "folder"
            } else {
                "folders"
            }
        );
    }
    if found.not_utf8 > 0 {
        minka_note::note!(
            "minkaconf: {} {} under the wallpaper places left out: the path is not UTF-8",
            found.not_utf8,
            if found.not_utf8 == 1 {
                "picture"
            } else {
                "pictures"
            }
        );
    }
}

/// The tiles of one section of the last result of a scan.
fn section_tiles(
    found: Signal<Option<Found>>,
    section: fn(&Found) -> &Vec<Wallpaper>,
) -> impl Fn() -> Vec<Wallpaper> + 'static {
    move || found.with(|f| f.as_ref().map(|f| section(f).clone()).unwrap_or_default())
}

/// Whether the last result of a scan has tiles in a section, and none when
/// there is no result yet.
fn section_has(
    found: Signal<Option<Found>>,
    section: fn(&Found) -> &Vec<Wallpaper>,
    any: bool,
) -> impl Fn() -> bool + 'static {
    move || found.with(|f| f.as_ref().is_some_and(|f| section(f).is_empty() != any))
}

fn user(found: &Found) -> &Vec<Wallpaper> {
    &found.user
}

fn system(found: &Found) -> &Vec<Wallpaper> {
    &found.system
}

/// The page, begun as `start` says, its scans walking what `walks` makes.
fn build(state: AppState, start: Start, walks: Walks) -> Div {
    let setting = wallpaper(state);
    // A test counts the walks that are started: one is made as each is.
    #[cfg(test)]
    let walks: Walks = Rc::new(move || {
        tests::WALKS.with(|n| n.set(n.get() + 1));
        walks()
    });
    let scan = Scan::new(state.wallpaper_roots, walks, SCAN);
    match start {
        Start::Scan => scan.on_first_visit(state.page),
        Start::Held => scan.hold(),
    }
    let (found, slow) = (scan.found, scan.slow);
    column(Page::Wallpaper)
        .child(section_label(first_section(Page::Wallpaper)))
        .child(pills(setting.clone(), scan.clone()))
        .child(
            div()
                .relative()
                .pt(CAPTION_TOP)
                // In the room over the caption, so nothing moves when it
                // comes and goes.
                .child(show(
                    move || slow.get(),
                    || {
                        div()
                            .absolute()
                            .top(2.0_f32)
                            .left(0.0_f32)
                            .child(indeterminate_linear_progress())
                    },
                ))
                .child(caption(USER_CAPTION)),
        )
        .child(tiles(
            setting.clone(),
            section_tiles(found, user),
            section_has(found, user, true),
        ))
        .child(empty(NO_USER, section_has(found, user, false)))
        .child(div().pt(CAPTION_TOP).child(caption(SYSTEM_CAPTION)))
        .child(tiles(
            setting,
            section_tiles(found, system),
            section_has(found, system, true),
        ))
        .child(empty(NO_SYSTEM, section_has(found, system, false)))
}

/// "no wallpaper" and "rescan" (:157-211): md3e's filter chip, chosen as a
/// choice row's chip is (red, with md3e's check), and its assist chip with
/// the refresh icon. Their labels are Roboto Flex, as the QML's were
/// (`Theme.fontFamily`, :174, :199).
fn pills(setting: Setting, scan: Scan) -> Div {
    let (seen, chosen) = (setting.clone(), setting);
    let none = styled_filter_chip(
        "no wallpaper",
        Binding::new(
            move || seen.get() == json!(""),
            move |_| chosen.choose(&json!("")),
        ),
        ChipStyle::new(),
    );
    let rescan = styled_assist_chip("rescan", ChipStyle::new().icon(icons::REFRESH))
        .on_click(move |_| scan.start());
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(CHIP_GAP)
        .child(none)
        .child(rescan)
}

/// A section's tiles, which take no room while `any` says there are none.
fn tiles(
    setting: Setting,
    list: impl Fn() -> Vec<Wallpaper> + 'static,
    any: impl Fn() -> bool + 'static,
) -> Div {
    shown_when(
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(TILE_GAP)
            .child(for_each(
                list,
                |tile: &Wallpaper| tile.path.clone(),
                move |found| tile(setting.clone(), found),
            )),
        any,
    )
}

/// A section's note while it has no tiles: Roboto Flex at 11, `textMuted`.
fn empty(says: &'static str, when: impl Fn() -> bool + 'static) -> Div {
    shown_when(div().child(note(says)), when)
}

/// One tile (`WallTile`, :89-139): md3e's outlined card that takes clicks,
/// in the QML's corners, fill and border, holding md3e's picture with the
/// name across its foot. A click sets the wallpaper to its path, unless it
/// is the one already.
fn tile(setting: Setting, found: Wallpaper) -> Div {
    let Wallpaper { path, name } = found;
    let seen = setting.clone();
    let mine = json!(path);
    let chosen = mine.clone();
    styled_clickable_card(CardKind::Outlined, None)
        .flex_none()
        .w(TILE_W)
        .h(TILE_H)
        // After the card's own, so these win over its corners of 12, its
        // `surface` (ground) and its border.
        .dyn_style(move |s| {
            let border = if seen.get() == chosen {
                CHOSEN_BORDER
            } else {
                BORDER
            };
            s.rounded(TILE_RADIUS)
                .bg(color(SURFACE))
                .border(border)
                .border_color(color(if border == CHOSEN_BORDER { RED } else { LINE }))
                .p(PICTURE_INSET - border)
        })
        .on_click(move |_| setting.choose(&mine))
        .child(
            image(path)
                .flex_none()
                .w(PICTURE_W)
                .h(PICTURE_H)
                .rounded(TILE_RADIUS - PICTURE_INSET)
                .child(strip(name)),
        )
}

/// The strip over the foot of a picture, with the name in it, ending in
/// "…" when it is too long for it (`elide: Text.ElideRight`, :131): 26
/// characters fit in its 156 (Noto Sans Mono at 10 is 6 wide each,
/// kit-parity/metrics.txt). The name's room is given as one length, so it
/// is rounded to the pixel once: the picture's 168 less the two pads of 6,
/// each rounded on its own, is 194 at 1.25 (210 less 8 and 8), where 156
/// is 195 and 26 characters of 7.5 fit, as in the QML. Its lower corners
/// are the picture's.
fn strip(name: String) -> Div {
    let corner = TILE_RADIUS - PICTURE_INSET;
    div()
        .absolute()
        .left(0.0_f32)
        .right(0.0_f32)
        .bottom(0.0_f32)
        .h(STRIP_H)
        .rounded_b(corner)
        .bg(color_alpha(GROUND, STRIP_ALPHA))
        .px(STRIP_PAD)
        .flex()
        .flex_row()
        .items_center()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(mono_text(name, FONT_SIZE - 3.0, TEXT).flex_none().w(NAME_W))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::drive::*;
    use crate::store::Store;
    use crate::store::tests::Scratch;
    use crate::wallpapers::tests::touch;
    use anti_webui::app::headless::encode_png;
    use anti_webui::core::event::NamedKey;
    use anti_webui::core::geometry::{PointF, RectI, Scale, SizeI};
    use anti_webui::core::scene::{GlyphRun, Primitive, Quad, Scene};
    use std::cell::{Cell, RefCell};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    thread_local! {
        /// How many walks of places this thread's pages have started.
        pub(crate) static WALKS: Cell<usize> = const { Cell::new(0) };
    }

    fn walks() -> usize {
        WALKS.with(Cell::get)
    }

    /// A PNG of `w` by `h` in one colour.
    pub(crate) fn png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let pixels: Vec<u8> = (0..w * h)
            .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
            .collect();
        encode_png(w, h, &pixels).unwrap()
    }

    /// A small tree of the three places: four of the user's and three of
    /// the system's, among them a KDE package, a dark set and a name too
    /// long for its strip.
    pub(crate) const LONG: &str = "Aurora_borealis_over_the_northern_fjords_at_dawn";

    fn places(s: &Scratch) -> PathBuf {
        let dir = s.0.join("places");
        let picture = png(32, 18, [200, 60, 40]);
        for rel in [
            "user/Aurora.png".to_owned(),
            "user/beach.png".to_owned(),
            format!("user/{LONG}.png"),
            "user/sub/Five.png".to_owned(),
            "user/images_dark/Dark.png".to_owned(),
            "backgrounds/Mountains.png".to_owned(),
            "wallpapers/Next/contents/images/1440x2960.png".to_owned(),
            "wallpapers/Next/contents/images/7680x2160.png".to_owned(),
            "wallpapers/loose/apple.png".to_owned(),
        ] {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, &picture).unwrap();
        }
        dir
    }

    fn path_of(dir: &Path, rel: &str) -> String {
        dir.join(rel).to_str().unwrap().to_owned()
    }

    /// The page in a window as wide as the frame's pages and `height` high,
    /// over the settings file at `settings`, looking in `roots`, shown.
    fn open(settings: &Path, roots: Roots, height: i32) -> Open {
        open_over(Store::load(settings), roots, height)
    }

    fn open_over(store: Store, roots: Roots, height: i32) -> Open {
        Open::page(store, height, move |state| {
            state.wallpaper_roots.set(roots);
            state.page.set(Page::Wallpaper);
            page_with(state, Start::Scan)
        })
    }

    /// The tiles, top to bottom and left to right.
    fn tiles_of(scene: &Scene) -> Vec<Quad> {
        tiles_at(scene, Scale::ONE)
    }

    /// The tiles of a scene painted at `scale`.
    fn tiles_at(scene: &Scene, scale: Scale) -> Vec<Quad> {
        let mut all: Vec<Quad> = quads(scene)
            .into_iter()
            .filter(|q| {
                (q.rect.width, q.rect.height) == (scale.px(TILE_W), scale.px(TILE_H))
                    && q.background == color(SURFACE).snapped()
            })
            .collect();
        all.sort_by_key(|q| (q.rect.y, q.rect.x));
        all
    }

    fn middle(r: RectI) -> (f32, f32) {
        ((r.x + r.width / 2) as f32, (r.y + r.height / 2) as f32)
    }

    /// The runs of `hex` at `size` whose first glyph is in `rect`.
    fn runs_in(scene: &Scene, rect: RectI, hex: u32, size: f32) -> Vec<GlyphRun> {
        placed_runs(scene)
            .into_iter()
            .filter(|r| {
                r.color == color(hex).snapped()
                    && r.size == size
                    && r.glyphs.first().is_some_and(|g| {
                        g.x >= rect.x as f32
                            && g.x < rect.right() as f32
                            && g.y >= rect.y as f32
                            && g.y <= rect.bottom() as f32
                    })
            })
            .collect()
    }

    /// The glyphs of a tile's name, in the order they are drawn.
    fn name_glyphs(scene: &Scene, tile: RectI) -> Vec<(u32, f32)> {
        name_glyphs_at(scene, tile, Scale::ONE)
    }

    /// The same in a scene painted at `scale`.
    fn name_glyphs_at(scene: &Scene, tile: RectI, scale: Scale) -> Vec<(u32, f32)> {
        runs_in(scene, tile, TEXT, scale.pxf(10.0))
            .into_iter()
            .flat_map(|r| r.glyphs.into_iter().map(|g| (g.id, g.x)))
            .collect()
    }

    /// The tile that shows `name`, by the glyphs of its strip.
    fn tile_named(scene: &Scene, name: &str) -> RectI {
        let wanted = mono_glyphs(name, 10.0);
        tiles_of(scene)
            .into_iter()
            .map(|q| q.rect)
            .find(|r| {
                name_glyphs(scene, *r)
                    .iter()
                    .map(|(id, _)| *id)
                    .collect::<Vec<_>>()
                    == wanted
            })
            .unwrap_or_else(|| panic!("no tile says {name:?}"))
    }

    /// The chip "no wallpaper" and whether it is chosen: the first chip,
    /// filled RED while it is.
    fn none_chosen(scene: &Scene) -> bool {
        let (all, filled) = chips(scene);
        assert_eq!(all.len(), 2, "{all:?}");
        match filled {
            Some(0) => {
                assert_eq!(all[0].background, color(RED).snapped());
                true
            }
            None => false,
            other => panic!("the rescan chip is never chosen: {other:?}"),
        }
    }

    #[test]
    fn scanned_the_page_has_the_qmls_sections_and_tiles_in_rows_of_three() {
        let s = Scratch::new("wall-page");
        let dir = places(&s);
        let mut o = open(&s.file("{}"), Roots::fixture(&dir), 900);
        let scene = o.wait();
        assert!(says(&scene, RED, 11.0, "wallpaper"));
        assert!(says(&scene, TEXT_FAINT, 10.0, USER_CAPTION));
        assert!(says(&scene, TEXT_FAINT, 10.0, SYSTEM_CAPTION));
        let tiles = tiles_of(&scene);
        assert_eq!(tiles.len(), 7, "{tiles:?}");
        // Four of the user's in two rows, then three of the system's in one.
        let at: Vec<(i32, i32)> = tiles.iter().map(|q| (q.rect.x, q.rect.y)).collect();
        let (y0, y2) = (at[0].1, at[4].1);
        assert_eq!(
            at,
            [
                (16, y0),
                (198, y0),
                (380, y0),
                (16, y0 + 114),
                (16, y2),
                (198, y2),
                (380, y2)
            ]
        );
        // The order of each section, by the names in the strips.
        for (name, index) in [
            ("Aurora", 0),
            ("Aurora_borealis_over_the_…", 1),
            ("beach", 2),
            ("Five", 3),
            ("apple", 4),
            ("Mountains", 5),
            ("Next", 6),
        ] {
            assert_eq!(tile_named(&scene, name), tiles[index].rect, "{name}");
        }
        // No note says a section is empty.
        assert_eq!(note_lines(&scene), 0);
        // Between the sections: the caption of the system's, 8 over it and
        // the column's spacing, so the rows are 10 apart only within one.
        assert!(y2 > y0 + 114 + 104 + 8, "{y0} {y2}");
        // No tile is chosen: the settings have no wallpaper, so "no
        // wallpaper" is.
        assert!(none_chosen(&scene));
        assert!(tiles.iter().all(|q| q.border_widths == [1; 4]));
        assert_eq!(walks(), 1);
    }

    #[test]
    fn with_nothing_found_both_notes_show_and_no_tile() {
        let s = Scratch::new("wall-empty");
        let mut o = open(&s.file("{}"), Roots::fixture(&s.0.join("nothing")), 540);
        let scene = o.wait();
        assert!(tiles_of(&scene).is_empty());
        assert_eq!(note_lines(&scene), 2, "two notes of one line each");
    }

    /// Scans whose walks wait until the test lets each go, in the order they
    /// were started.
    #[derive(Clone, Default)]
    struct Gates(Rc<RefCell<Vec<mpsc::Sender<()>>>>);

    impl Gates {
        fn walks(&self) -> Walks {
            let gates = self.0.clone();
            Rc::new(move || {
                let (go, wait) = mpsc::channel::<()>();
                gates.borrow_mut().push(go);
                Box::new(move |roots: &Roots| {
                    let _ = wait.recv();
                    wallpapers::scan(roots)
                })
            })
        }

        /// Lets the walk of the `n`th scan go.
        fn open(&self, n: usize) {
            self.0.borrow()[n].send(()).unwrap();
        }
    }

    fn open_gated(settings: &Path, roots: Roots, gates: &Gates) -> Open {
        let walks = gates.walks();
        Open::page(Store::load(settings), 900, move |state| {
            state.wallpaper_roots.set(roots);
            state.page.set(Page::Wallpaper);
            build(state, Start::Scan, walks)
        })
    }

    /// Takes in what has come and updates until `done` says so, for five
    /// seconds at most.
    fn until(o: &mut Open, done: impl Fn(&mut Open) -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !done(o) {
            assert!(Instant::now() < end, "it never happened");
            std::thread::sleep(Duration::from_millis(2));
            o.ui.poll_images();
            o.ui.update();
        }
    }

    /// The progress bar: md3e's straight one, 240 by 4, a shader.
    fn bar(scene: &Scene) -> bool {
        shader_rects(scene)
            .iter()
            .any(|r| (r.width, r.height) == (240, 4))
    }

    #[test]
    fn while_it_scans_no_note_shows_and_the_bar_only_after_200_ms() {
        let s = Scratch::new("wall-scanning");
        let dir = places(&s);
        let gates = Gates::default();
        // The timer is set between these two.
        let before = Instant::now();
        let mut o = open_gated(&s.file("{}"), Roots::fixture(&dir), &gates);
        let built = Instant::now();
        let quiet = |scene: &Scene| note_lines(scene) == 0;
        let scene = o.ui.paint(Instant::now());
        assert!(tiles_of(&scene).is_empty());
        assert!(quiet(&scene));
        assert!(!bar(&scene), "not at once");
        o.at(before + Duration::from_millis(150));
        assert!(!bar(&o.ui.paint(Instant::now())), "not at 150 ms");
        o.at(built + Duration::from_millis(250));
        let scene = o.ui.paint(Instant::now());
        assert!(bar(&scene), "after 200 ms");
        assert!(quiet(&scene));
        gates.open(0);
        let scene = o.wait();
        assert!(!bar(&scene));
        assert_eq!(tiles_of(&scene).len(), 7);
    }

    #[test]
    fn of_two_rescans_the_later_is_shown_whichever_ends_first() {
        let s = Scratch::new("wall-rescans");
        let (a, b, c) = (s.0.join("a"), s.0.join("b"), s.0.join("c"));
        touch(&a, "user/A.png");
        touch(&b, "user/B.png");
        touch(&c, "user/C1.png");
        touch(&c, "user/C2.png");
        let gates = Gates::default();
        let mut o = open_gated(&s.file("{}"), Roots::fixture(&a), &gates);
        gates.open(0);
        let scene = o.wait();
        assert_eq!(tiles_of(&scene).len(), 1);
        let (_, rescan) = {
            let (all, _) = chips(&scene);
            (all[0].rect, all[1].rect)
        };
        let (x, y) = middle(rescan);
        o.state.wallpaper_roots.set(Roots::fixture(&b));
        o.click(x, y);
        o.state.wallpaper_roots.set(Roots::fixture(&c));
        o.click(x, y);
        assert_eq!(walks(), 3);
        // The later ends first and is shown.
        gates.open(2);
        until(&mut o, |o| tiles_of(&o.ui.paint(Instant::now())).len() == 2);
        // The earlier ends, and is dropped.
        gates.open(1);
        let scene = o.wait();
        assert_eq!(tiles_of(&scene).len(), 2);
        tile_named(&scene, "C1");
        tile_named(&scene, "C2");
    }

    #[test]
    fn the_places_are_looked_in_on_the_first_visit_and_only_then() {
        let s = Scratch::new("wall-first-visit");
        let dir = places(&s);
        let path = s.file("{}");
        let mut o = Open::sized(
            Store::load(&path),
            SizeI::new(crate::frame::WIDTH, crate::frame::HEIGHT),
            move |state| {
                state.wallpaper_roots.set(Roots::fixture(&dir));
                crate::frame::root(state)
            },
        );
        o.wait();
        assert_eq!(walks(), 0, "the window opens on the input page");
        o.state.page.set(Page::Wallpaper);
        o.ui.update();
        assert_eq!(walks(), 1);
        let scene = o.wait();
        assert_eq!(tiles_of(&scene).len(), 7);
        for page in [
            Page::Input,
            Page::Layout,
            Page::Wallpaper,
            Page::Input,
            Page::Wallpaper,
        ] {
            o.state.page.set(page);
            o.ui.update();
        }
        o.wait();
        assert_eq!(walks(), 1);
    }

    #[test]
    fn a_page_with_no_places_looks_nowhere_and_finds_nothing() {
        let s = Scratch::new("wall-no-places");
        let mut o = Open::sized(
            Store::load(s.file("{}")),
            SizeI::new(crate::frame::WIDTH, crate::frame::HEIGHT),
            |state| {
                assert_eq!(state.wallpaper_roots.get_untracked(), Roots::none());
                state.page.set(Page::Wallpaper);
                crate::frame::root(state)
            },
        );
        let scene = o.wait();
        assert_eq!(walks(), 0);
        assert!(tiles_of(&scene).is_empty());
        assert_eq!(note_lines(&scene), 2, "both notes");
    }

    /// How many lines of notes are drawn: Roboto Flex 11 in `textMuted`.
    fn note_lines(scene: &Scene) -> usize {
        let lines: std::collections::BTreeSet<i32> = runs(scene)
            .iter()
            .filter(|r| r.color == color(TEXT_MUTED).snapped() && r.size == 11.0)
            .flat_map(|r| r.glyphs.iter().map(|g| g.y.round() as i32))
            .collect();
        lines.len()
    }

    #[test]
    fn a_click_on_a_tile_writes_its_path_once_and_outlines_it_in_red() {
        let s = Scratch::new("wall-click");
        let dir = places(&s);
        let path = s.file(r#"{"shell": {"layout": "duo"}}"#);
        let mut o = open(&path, Roots::fixture(&dir), 900);
        let scene = o.wait();
        let next = tile_named(&scene, "Next");
        let (x, y) = middle(next);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        let chosen = path_of(&dir, "wallpapers/Next/contents/images/7680x2160.png");
        assert_eq!(
            file(&path),
            json!({ "shell": { "layout": "duo", "wallpaper": chosen } })
        );
        let scene = o.settle();
        for q in tiles_of(&scene) {
            if q.rect == next {
                assert_eq!(q.border_widths, [2; 4]);
                assert_eq!(q.border_color, color(RED).snapped());
            } else {
                assert_eq!(q.border_widths, [1; 4]);
                assert_eq!(q.border_color, color(LINE).snapped());
            }
            assert_eq!(q.radii, [TILE_RADIUS; 4]);
        }
        assert!(!none_chosen(&scene));
        // Again on it: nothing is written, nor the file touched.
        let before = stamp(&path);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(stamp(&path), before);
        // Another: one more write.
        let (x, y) = middle(tile_named(&scene, "apple"));
        o.click(x, y);
        assert_eq!(o.writes(), 2);
        assert_eq!(
            file(&path)["shell"]["wallpaper"],
            json!(path_of(&dir, "wallpapers/loose/apple.png"))
        );
    }

    #[test]
    fn no_wallpaper_writes_an_empty_path_once_and_is_chosen_while_there_is_none() {
        let s = Scratch::new("wall-none");
        let dir = places(&s);
        let aurora = path_of(&dir, "user/Aurora.png");
        let path = s.file(&format!(r#"{{"shell": {{"wallpaper": "{aurora}"}}}}"#));
        let mut o = open(&path, Roots::fixture(&dir), 900);
        let scene = o.wait();
        assert!(!none_chosen(&scene));
        let aurora_tile = tile_named(&scene, "Aurora");
        assert!(
            tiles_of(&scene)
                .iter()
                .any(|q| q.rect == aurora_tile && q.border_widths == [2; 4])
        );
        let (all, _) = chips(&scene);
        let (x, y) = middle(all[0].rect);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(file(&path), json!({ "shell": { "wallpaper": "" } }));
        let scene = o.settle();
        assert!(none_chosen(&scene));
        assert!(tiles_of(&scene).iter().all(|q| q.border_widths == [1; 4]));
        // Again: nothing.
        let before = stamp(&path);
        let (all, _) = chips(&scene);
        let (x, y) = middle(all[0].rect);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(stamp(&path), before);
        assert!(none_chosen(&o.settle()));
    }

    #[test]
    fn a_wallpaper_that_is_missing_or_not_text_is_none() {
        let s = Scratch::new("wall-not-text");
        let dir = places(&s);
        for text in [
            "{}",
            r#"{"shell": {}}"#,
            r#"{"shell": {"wallpaper": null}}"#,
            r#"{"shell": {"wallpaper": 5}}"#,
        ] {
            let path = s.file(text);
            let mut o = open(&path, Roots::fixture(&dir), 900);
            let scene = o.wait();
            assert!(none_chosen(&scene), "{text}");
            assert!(
                tiles_of(&scene).iter().all(|q| q.border_widths == [1; 4]),
                "{text}"
            );
            // "no wallpaper" writes nothing; a tile writes its path.
            let before = stamp(&path);
            let (all, _) = chips(&scene);
            let (x, y) = middle(all[0].rect);
            o.click(x, y);
            assert_eq!(o.writes(), 0, "{text}");
            assert_eq!(stamp(&path), before, "{text}");
            let (x, y) = middle(tile_named(&scene, "beach"));
            o.click(x, y);
            assert_eq!(o.writes(), 1, "{text}");
            assert_eq!(
                file(&path)["shell"]["wallpaper"],
                json!(path_of(&dir, "user/beach.png")),
                "{text}"
            );
        }
    }

    #[test]
    fn the_keys_reach_the_tiles() {
        let s = Scratch::new("wall-keys");
        let dir = places(&s);
        let path = s.file("{}");
        let mut o = open(&path, Roots::fixture(&dir), 900);
        o.wait();
        // "no wallpaper", "rescan", then the first tile.
        for _ in 0..3 {
            o.key(NamedKey::Tab);
        }
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 1);
        assert_eq!(
            file(&path)["shell"]["wallpaper"],
            json!(path_of(&dir, "user/Aurora.png"))
        );
        o.key(NamedKey::Tab);
        o.key(NamedKey::Space);
        assert_eq!(o.writes(), 2);
        let long = format!("user/{LONG}.png");
        assert_eq!(
            file(&path)["shell"]["wallpaper"],
            json!(path_of(&dir, &long))
        );
    }

    #[test]
    fn with_a_read_only_store_a_click_writes_nothing_and_changes_nothing() {
        let s = Scratch::new("wall-read-only");
        let dir = places(&s);
        let mut o = open_over(Store::sample_unparseable(), Roots::fixture(&dir), 900);
        let scene = o.wait();
        let (x, y) = middle(tile_named(&scene, "Next"));
        o.click(x, y);
        let (all, _) = chips(&scene);
        let (cx, cy) = middle(all[0].rect);
        o.click(cx, cy);
        assert_eq!(o.writes(), 0);
        let scene = o.settle();
        assert!(none_chosen(&scene));
        assert!(tiles_of(&scene).iter().all(|q| q.border_widths == [1; 4]));
        assert_eq!(o.stored(KEY), None);
    }

    #[test]
    fn a_new_picture_shows_after_a_rescan() {
        let s = Scratch::new("wall-rescan");
        let dir = places(&s);
        let mut o = open(&s.file("{}"), Roots::fixture(&dir), 900);
        let scene = o.wait();
        assert_eq!(tiles_of(&scene).len(), 7);
        std::fs::write(dir.join("user/Zebra.png"), png(32, 18, [0, 0, 0])).unwrap();
        let (all, _) = chips(&scene);
        let (x, y) = middle(all[1].rect);
        o.click(x, y);
        let scene = o.wait();
        assert_eq!(tiles_of(&scene).len(), 8);
        tile_named(&scene, "Zebra");
        assert_eq!(walks(), 2);
        assert_eq!(o.writes(), 0);
    }

    /// At 1 and at 1.25 (her eDP-1's scale), as in the QML, which lays its
    /// text out in logical pixels: 26 characters fit in the strip, 156 at 6
    /// each (195 at 7.5), and a longer name keeps 25 and the mark.
    #[test]
    fn a_long_name_ends_in_an_ellipsis_inside_its_strip_and_a_short_one_is_whole() {
        let s = Scratch::new("wall-ellipsis");
        let dir = s.0.join("places");
        let fits = "abcdefghijklmnopqrstuvwxyz";
        touch(&dir, &format!("user/{LONG}.png"));
        touch(&dir, &format!("user/{fits}.png"));
        let mark = mono_glyphs("…", 10.0)[0];
        for scale in [Scale::ONE, Scale(150)] {
            let mut o = open(&s.file("{}"), Roots::fixture(&dir), 540);
            rescale(&mut o, scale, 540);
            let scene = o.wait();
            let tiles = tiles_at(&scene, scale);
            assert_eq!(tiles.len(), 2, "{scale:?}");
            let advance = scale.pxf(6.0);
            let mut cut = 0;
            for q in &tiles {
                let glyphs = name_glyphs_at(&scene, q.rect, scale);
                // The picture is 2 in at a border of 1 (1 and 1 at 1.25),
                // and the name 6 in from it.
                let start = q.rect.x
                    + scale.px_min1(BORDER)
                    + scale.px(PICTURE_INSET - BORDER)
                    + scale.px(STRIP_PAD);
                let first = glyphs[0].1;
                assert!(
                    (first - start as f32).abs() < 1.0,
                    "{first} {start} {scale:?}"
                );
                let room = first + scale.px(NAME_W) as f32;
                let (last, x) = *glyphs.last().unwrap();
                assert!(x + advance <= room + 0.01, "{x} and {room}, {scale:?}");
                let ids: Vec<u32> = glyphs.iter().map(|(id, _)| *id).collect();
                if last == mark {
                    cut += 1;
                    // 25 letters and the mark.
                    assert_eq!(ids.len(), 26, "{scale:?}: {glyphs:?}");
                    assert_eq!(
                        ids[..25].to_vec(),
                        mono_glyphs(&LONG[..25], 10.0),
                        "{scale:?}"
                    );
                } else {
                    assert_eq!(ids, mono_glyphs(fits, 10.0), "{scale:?}");
                }
            }
            assert_eq!(cut, 1, "{scale:?}");
        }
    }

    #[test]
    fn the_strip_is_ground_at_069_and_the_picture_is_2_in_at_either_border() {
        let s = Scratch::new("wall-strip");
        let dir = places(&s);
        let aurora = path_of(&dir, "user/Aurora.png");
        let path = s.file(&format!(r#"{{"shell": {{"wallpaper": "{aurora}"}}}}"#));
        let mut o = open(&path, Roots::fixture(&dir), 900);
        let scene = o.wait();
        let strip = color_alpha(GROUND, STRIP_ALPHA).snapped();
        let strips: Vec<Quad> = quads(&scene)
            .into_iter()
            .filter(|q| q.background == strip)
            .collect();
        let tiles = tiles_of(&scene);
        assert_eq!(strips.len(), tiles.len());
        // The pictures: md3e's, each on its box of `line`, and all there.
        let pictures: Vec<RectI> = quads(&scene)
            .into_iter()
            .filter(|q| q.background == color(LINE).snapped() && q.rect.width == 168)
            .map(|q| q.rect)
            .collect();
        assert_eq!(pictures.len(), tiles.len(), "{pictures:?}");
        assert_eq!(images(&scene).len(), tiles.len(), "every picture is there");
        for q in &tiles {
            let wanted = RectI::new(q.rect.x + 2, q.rect.y + 2, 168, 100);
            assert!(pictures.contains(&wanted), "{wanted:?} in {pictures:?}");
            let foot = RectI::new(q.rect.x + 2, q.rect.y + 82, 168, 20);
            let on = strips.iter().find(|s| s.rect == foot).expect("a strip");
            assert_eq!(on.radii, [0.0, 0.0, 5.0, 5.0]);
            // The name: monospace at 10, `text`, 6 in.
            let first = name_glyphs(&scene, q.rect)[0].1;
            assert!((first - (q.rect.x + 8) as f32).abs() < 1.0, "{first}");
        }
        assert!(
            tiles.iter().any(|q| q.border_widths == [2; 4]),
            "one chosen"
        );
        assert!(says(&scene, TEXT, 10.0, "Aurora"));
    }

    /// Where the pictures are drawn.
    fn images(scene: &Scene) -> Vec<RectI> {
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
        all
    }

    #[test]
    fn a_file_that_is_no_picture_shows_the_broken_picture_icon_and_still_takes_a_click() {
        let s = Scratch::new("wall-corrupt");
        let dir = s.0.join("places");
        touch(&dir, "user/Corrupt.png");
        std::fs::write(dir.join("user/Corrupt.png"), b"not a picture").unwrap();
        let path = s.file("{}");
        let mut o = open(&path, Roots::fixture(&dir), 540);
        let scene = o.wait();
        let tile = tile_named(&scene, "Corrupt");
        assert!(images(&scene).is_empty());
        // md3e's icon, 24 in `on_surface_variant` (textMuted).
        let icon = runs(&scene)
            .into_iter()
            .any(|r| r.size == 24.0 && r.color == color(TEXT_MUTED).snapped());
        assert!(icon, "the broken picture icon");
        let (x, y) = middle(tile);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
    }

    #[test]
    fn the_last_tile_of_a_long_page_is_reached_with_the_wheel_and_picked() {
        let s = Scratch::new("wall-scroll");
        let dir = s.0.join("places");
        for n in 0..18 {
            touch(&dir, &format!("backgrounds/{n:02}.png"));
        }
        let path = s.file("{}");
        let mut o = open(&path, Roots::fixture(&dir), 540);
        o.wait();
        for _ in 0..30 {
            o.wheel(300.0, 300.0, false);
        }
        let scene = o.settle();
        let last = tile_named(&scene, "17");
        assert!(last.bottom() <= 540, "{last:?}");
        // On its right part.
        o.click((last.right() - 4) as f32, (last.y + 20) as f32);
        assert_eq!(o.writes(), 1);
        assert_eq!(
            file(&path)["shell"]["wallpaper"],
            json!(path_of(&dir, "backgrounds/17.png"))
        );
    }

    /// The decoders the `minka` binary already has (AntiWebUI/Cargo.toml:77:
    /// image with png, jpeg, gif and webp) read all four extensions: a JPEG
    /// and a WebP of 16 by 9 made with Pillow (src/fixtures/), and a PNG.
    #[test]
    fn every_extension_the_page_takes_is_decoded() {
        use anti_webui::core::images::decode_bitmap;
        let s = Scratch::new("wall-decoders");
        for (name, bytes) in [
            ("tile.jpg", include_bytes!("../fixtures/tile.jpg").to_vec()),
            ("tile.JPEG", include_bytes!("../fixtures/tile.jpg").to_vec()),
            (
                "tile.webp",
                include_bytes!("../fixtures/tile.webp").to_vec(),
            ),
            ("tile.png", png(16, 9, [1, 2, 3])),
        ] {
            let path = s.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            let bitmap = decode_bitmap(path, (16, 9)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((bitmap.width(), bitmap.height()), (16, 9), "{name}");
        }
    }

    /// The timings of W2, over the large generated pictures `make_fixture.py
    /// perf` makes in the folder `MINKACONF_PERF` names: the scan, each
    /// decode at a tile's size at scales 1 and 1.25, and the longest frame
    /// of the page while its pictures come. It asserts only that no frame
    /// hangs. Run it alone:
    ///
    ///   MINKACONF_PERF=<dir> cargo test -p minkaconf --release -- --ignored \
    ///       --nocapture pages::wallpaper::tests::the_timings_of_large_pictures
    #[test]
    #[ignore = "needs the large pictures of MINKACONF_PERF: run alone, as the comment says"]
    fn the_timings_of_large_pictures() {
        use anti_webui::core::images::decode_bitmap;
        let dir = PathBuf::from(std::env::var_os("MINKACONF_PERF").expect("MINKACONF_PERF"));
        let roots = Roots::fixture(&dir);
        let mut scans = Vec::new();
        let mut found = Found::default();
        for _ in 0..7 {
            let start = Instant::now();
            found = wallpapers::scan(&roots);
            scans.push(start.elapsed());
        }
        let mut sorted = scans.clone();
        sorted.sort();
        println!(
            "scan of {} user and {} system tiles: median {:?} (all {scans:?})",
            found.user.len(),
            found.system.len(),
            sorted[sorted.len() / 2]
        );
        // The sizes make_fixture.py gives each kind of file.
        let size_of = |file: &str| -> (f32, f32) {
            if file.starts_with("big-") {
                (5120.0, 2880.0)
            } else if file == "7680x2160.png" {
                (7680.0, 2160.0)
            } else if file.starts_with("grad-") || file.starts_with("web-") {
                (3840.0, 2160.0)
            } else {
                panic!("{file} is not make_fixture.py's")
            }
        };
        // What a tile's cover-fit picture needs, in physical pixels: the
        // picture's box is 168 by 100, times the scale, filled.
        for scale in [1.0_f32, 1.25] {
            let (w, h) = (168.0 * scale, 100.0 * scale);
            for tile in found.user.iter().chain(&found.system) {
                let file = tile.path.rsplit('/').next().unwrap();
                let (pw, ph) = size_of(file);
                let fill = (w / pw).max(h / ph);
                let needed = ((pw * fill).ceil() as u32, (ph * fill).ceil() as u32);
                let start = Instant::now();
                let bitmap = decode_bitmap(tile.path.as_str(), needed).unwrap();
                println!(
                    "decode at {scale}: {file} ({}x{}, needs {}x{}): {:?}, kept {}x{}",
                    pw,
                    ph,
                    needed.0,
                    needed.1,
                    start.elapsed(),
                    bitmap.width(),
                    bitmap.height()
                );
            }
        }
        // The page while the pictures come: every frame's update and paint,
        // until every tile in view has its picture, and for as long again as
        // md3e's fade in takes (300 ms, anti-webui-md3e components/image.rs).
        const FADE: Duration = Duration::from_millis(300);
        let s = Scratch::new("wall-perf");
        let mut o = open(&s.file("{}"), roots, 540);
        let begun = Instant::now();
        let mut longest = Duration::ZERO;
        let mut frames = 0;
        let mut filled = None;
        let mut in_view = (0, 0);
        while begun.elapsed() < Duration::from_secs(20) {
            let start = Instant::now();
            o.ui.animate(Instant::now());
            o.ui.update();
            let scene = o.ui.paint(Instant::now());
            longest = longest.max(start.elapsed());
            frames += 1;
            let tiles: Vec<RectI> = tiles_of(&scene).iter().map(|q| q.rect).collect();
            in_view = pictured(&tiles, &images(&scene), 540);
            if filled.is_none() && in_view.0 > 0 && in_view.1 == in_view.0 {
                filled = Some((begun.elapsed(), frames));
            }
            if filled.is_some_and(|(at, _)| begun.elapsed() >= at + FADE) {
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        let (at, by) = filled.unwrap_or_else(|| {
            panic!(
                "after 20 s, {} of the {} tiles in view have their picture",
                in_view.1, in_view.0
            )
        });
        println!(
            "the page: all {} tiles in view had their picture after {at:?} ({by} frames); \
             {frames} frames in all, to 300 ms after that; the longest update and paint \
             {longest:?}",
            in_view.0
        );
        assert!(longest < Duration::from_millis(250), "{longest:?}");
    }

    /// How many of the `tiles` are in a view `height` high, and how many of
    /// those have their picture: the one whose middle is in the tile. A
    /// picture cut to fill is drawn wider than its box (a 32:9 one is 356
    /// across a box of 168 at scale 1), so it reaches into the tiles beside
    /// its own.
    fn pictured(tiles: &[RectI], pictures: &[RectI], height: i32) -> (usize, usize) {
        let in_view: Vec<&RectI> = tiles.iter().filter(|t| t.y < height).collect();
        let with = in_view
            .iter()
            .filter(|t| {
                pictures.iter().any(|p| {
                    let (x, y) = middle(*p);
                    t.contains(PointF::new(x, y))
                })
            })
            .count();
        (in_view.len(), with)
    }

    /// The page fills when every tile in view has its picture, not when as
    /// many pictures are painted as there are tiles in view: the toolkit
    /// paints, and so decodes, a screen below the view too, and those can
    /// come first.
    #[test]
    fn the_page_fills_when_each_tile_in_view_has_its_own_picture() {
        let tile = |x: i32, y: i32| RectI::new(x, y, 172, 104);
        let tiles = [tile(16, 100), tile(198, 100), tile(380, 100), tile(16, 600)];
        // A 32:9 picture on the middle tile, cut to fill: 356 across.
        let wide = RectI::new(198 + 2 - 94, 102, 356, 100);
        let own = |t: RectI| RectI::new(t.x + 2, t.y + 2, 168, 100);
        // The first tile's picture has not come; the one below the view's
        // has.
        let pictures = [wide, own(tiles[3])];
        assert_eq!(pictured(&tiles, &pictures, 540), (3, 1));
        // As many pictures as tiles in view, so a count would say it is
        // full.
        let pictures = [own(tiles[0]), wide, own(tiles[3])];
        assert_eq!(pictured(&tiles, &pictures, 540), (3, 2));
        let pictures = [own(tiles[0]), wide, own(tiles[2])];
        assert_eq!(pictured(&tiles, &pictures, 540), (3, 3));
    }

    #[test]
    fn the_settings_value_is_read_as_minkashell_reads_it() {
        let s = Scratch::new("wall-reading");
        for (text, read) in [
            ("{}", json!("")),
            (r#"{"shell": {"wallpaper": "/w.png"}}"#, json!("/w.png")),
            (r#"{"shell": {"wallpaper": ""}}"#, json!("")),
            (r#"{"shell": {"wallpaper": null}}"#, json!("")),
            (r#"{"shell": {"wallpaper": [1]}}"#, json!("")),
            (r#"{"shell": 5}"#, json!("")),
        ] {
            let o = open(&s.file(text), Roots::none(), 540);
            let value: Value = wallpaper(o.state).get();
            assert_eq!(value, read, "{text}");
        }
    }
}
