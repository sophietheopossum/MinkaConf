//! The input page (modules/InputPage.qml): the pointer, the touchpad and
//! the keyboard, with the QML's rows in the QML's order, words and sizes,
//! each the kit's row with its md3e control (`kit.rs`). Every row reads its
//! key's default from `defaults.rs` while the settings lack it.
//!
//! What it does that the QML does not, besides what the kit's rows do:
//! - Picking a layout writes it and sets the variant back to the default in
//!   one write, so the compositor is sent the two together; the QML wrote
//!   twice (InputPage.qml:171-176). Picking the layout that is chosen
//!   writes nothing and keeps the variant.
//! - The layouts and variants are read when the page is built (`xkb.rs`),
//!   so the dropdowns have their labels from the first frame.
//!
//! The page is taller than the window as it opens (its rows and their
//! gaps come to 655.8 against 540, parity-kit.md D4), so it scrolls, and
//! the keyboard rows are below the fold until it does.

use crate::defaults;
use crate::kit::{
    DropdownRow, Setting, SliderRow, SwitchRow, choice_row, dropdown_row, note, section_break,
    slider_row, switch_row,
};
use crate::pages::{column, first_section};
use crate::state::{AppState, Page};
use crate::store::Store;
use crate::theme::*;
use crate::xkb::{self, Xkb};
use anti_webui::prelude::*;
use serde_json::{Value, json};
use std::rc::Rc;

/// The room the page gives its dropdown rows' labels, so their fields start
/// at one x: its widest, "variant", is 38.99 at 13 px (the hmtx table of
/// Roboto Flex, its default instance, 27/11/2026), and a whole pixel more
/// leaves room for the toolkit's rounding.
pub const LABEL_W: f32 = 40.0;

/// The keyboard's layout and variant.
const LAYOUT: &str = "input.keyboard.layout";
const VARIANT: &str = "input.keyboard.variant";

/// The input page, with the system's layouts and variants. `layout_input`,
/// if given, gets the input of the layout field.
pub fn page(state: AppState, layout_input: Option<NodeRef>) -> Div {
    page_with(state, xkb::system(), layout_input)
}

/// The layout the settings choose, or the default one while they name none
/// (`currentLayout`, InputPage.qml:17).
fn current_layout(store: &Store) -> Value {
    store
        .get(LAYOUT)
        .cloned()
        .unwrap_or_else(|| defaults::of(LAYOUT))
}

/// The input page over the layouts and variants of `xkb`: the page the
/// window has, and the kit's sample with a list of its own.
pub fn page_with(state: AppState, xkb: Rc<Xkb>, layout_input: Option<NodeRef>) -> Div {
    let key = move |path: &'static str| Setting::defaulted(state, path);
    // A layout is written with the variant set back to the default, in one
    // write.
    let layout = Setting::stored(state, current_layout, |store, layout| {
        store.patch_many([
            (LAYOUT, layout),
            (VARIANT, Value::from(xkb::DEFAULT_VARIANT)),
        ])
    });
    let labels = DropdownRow::new().label_width(LABEL_W);
    let layout_row = match layout_input {
        Some(input) => labels.input_ref(input),
        None => labels,
    };
    let layouts = xkb.clone();
    column(Page::Input)
        .child(section_label(first_section(Page::Input)))
        .child(slider_row(
            "pointer speed",
            key("input.pointerAccel"),
            SliderRow::new(-1.0..=1.0),
        ))
        .child(choice_row(
            "acceleration profile",
            key("input.accelProfile"),
            vec![("adaptive", json!("adaptive")), ("flat", json!("flat"))],
        ))
        .child(switch_row(
            "natural scrolling (mouse)",
            key("input.naturalScroll"),
            SwitchRow::new().hint("scroll content, not the viewport"),
        ))
        .child(section_break())
        .child(section_label("touchpad"))
        .child(switch_row(
            "natural scrolling (touchpad)",
            key("input.touchpad.naturalScroll"),
            SwitchRow::new(),
        ))
        .child(switch_row(
            "tap to click",
            key("input.touchpad.tapToClick"),
            SwitchRow::new(),
        ))
        .child(switch_row(
            "disable while typing",
            key("input.touchpad.disableWhileTyping"),
            SwitchRow::new(),
        ))
        .child(slider_row(
            "touchpad scroll speed",
            key("input.touchpad.scrollFactor"),
            SliderRow::new(0.1..=1.0),
        ))
        .child(section_break())
        .child(section_label("keyboard"))
        .child(dropdown_row(
            "layout",
            layout,
            move || layouts.layouts(),
            layout_row,
        ))
        .child(dropdown_row(
            "variant",
            key(VARIANT),
            // The chosen layout's, so the list follows a pick of the layout.
            move || xkb.variant_options(&state.read(current_layout)),
            labels,
        ))
        .child(note(
            "applies to every keyboard; per-device overrides live in the ShojiWM config",
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::*;
    use crate::kit::{SETTLE, fixed, rounded};
    use crate::store::tests::{SEEDED_TAP_OFF, Scratch, writes as saves};
    use anti_webui::core::event::NamedKey;
    use anti_webui::core::geometry::RectI;
    use anti_webui::core::scene::Scene;
    use std::path::Path;

    /// A few layouts and variants of evdev.lst.
    fn excerpt() -> Rc<Xkb> {
        Rc::new(Xkb::new(
            [
                ("us", "English (US)"),
                ("gb", "English (UK)"),
                ("cz", "Czech"),
            ],
            [
                ("us", "intl", "English (US, intl., with dead keys)"),
                ("us", "dvorak", "English (Dvorak)"),
                ("gb", "extd", "English (UK, extended, Windows)"),
                ("gb", "intl", "English (UK, intl., with dead keys)"),
            ],
        ))
    }

    /// The input page over the excerpt, in a window as wide as the frame's
    /// pages (780 less the column of 172) and `height` high, over the
    /// settings file at `path`, and the input of its layout field.
    fn open(path: &Path, height: i32) -> (Open, NodeRef) {
        let input = node_ref();
        let o = Open::page(Store::load(path), height, move |state| {
            page_with(state, excerpt(), Some(input))
        });
        (o, input)
    }

    /// The rows of the page, top to bottom.
    fn rows(o: &mut Open) -> Vec<RectI> {
        rows_of(&o.settle())
    }

    /// What a slider row's position `x` is worth, from `from` to `to`.
    fn worth(row: RectI, x: f32, from: f64, to: f64) -> f64 {
        let (start, end) = slider_track(row);
        from + (to - from) * ((x - start) / (end - start)) as f64
    }

    /// The middle of a row's label: a click there is a click on the row.
    fn on_label(row: RectI) -> (f32, f32) {
        (row.x as f32 + 40.0, row.y as f32 + row.height as f32 / 2.0)
    }

    #[test]
    fn the_page_has_the_qmls_rows_in_its_order_at_its_heights() {
        let s = Scratch::new("input-rows");
        let (mut o, _) = open(&s.file("{}"), 1000);
        let scene = o.settle();
        let rows = rows_of(&scene);
        let heights: Vec<i32> = rows.iter().map(|r| r.height).collect();
        assert_eq!(heights, [64, 46, 54, 42, 42, 42, 64, 46, 46], "{rows:?}");
        assert!(rows.iter().all(|r| r.x == 16 && r.width == W as i32));
        // 8 apart within a section, and a section break and a label more
        // between two.
        for i in [1, 2, 4, 5, 6, 8] {
            assert_eq!(rows[i].y, rows[i - 1].bottom() + 8, "row {i}");
        }
        for i in [3, 7] {
            assert!(rows[i].y > rows[i - 1].bottom() + 8 + 8 + 8, "row {i}");
        }
        // The three section labels, and the note under the rows.
        for label in ["pointer", "touchpad", "keyboard"] {
            assert!(says(&scene, RED, 11.0, label), "{label}");
        }
        assert_eq!(
            runs(&scene)
                .iter()
                .filter(|r| r.size == 11.0 && r.color == color(RED).snapped())
                .count(),
            3
        );
        let notes: Vec<_> = runs(&scene)
            .into_iter()
            .filter(|r| r.color == color(TEXT_MUTED).snapped() && r.size == 11.0)
            .collect();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].glyphs[0].y > rows[8].bottom() as f32);
        // The defaults, with nothing in the file: 0.40 and 1.00.
        assert!(says(&scene, TEXT_MUTED, 12.0, "0.40"));
        assert!(says(&scene, TEXT_MUTED, 12.0, "1.00"));
        assert!(says(&scene, TEXT, 13.0, "English (US)  —  us"));
        assert!(says(&scene, TEXT, 13.0, "default"));
        assert_eq!(o.writes(), 0);
    }

    #[test]
    fn a_drag_of_the_pointer_speed_writes_once_and_a_press_writes_where_it_was() {
        let s = Scratch::new("input-speed");
        let path = s.file(r#"{"input": {"pointerAccel": 0}}"#);
        let (mut o, _) = open(&path, 1000);
        let row = rows(&mut o)[0];
        let (x, y) = slider_at(row, 0.25);
        o.move_to(x, y);
        o.button(x, y, true);
        for t in [0.3, 0.4, 0.5, 0.6] {
            let (x, _) = slider_at(row, t);
            o.move_to(x, y);
        }
        assert_eq!(o.writes(), 0, "nothing while it is held");
        let (end, _) = slider_at(row, 0.6);
        o.button(end, y, false);
        assert_eq!(o.writes(), 1);
        let want = rounded(worth(row, end, -1.0, 1.0), 2);
        assert_eq!(file(&path)["input"]["pointerAccel"].as_f64(), Some(want));
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        // A press that does not move, at three quarters: 0.5.
        let (x, y) = slider_at(row, 0.75);
        o.click(x, y);
        assert_eq!(o.writes(), 2);
        assert_eq!(file(&path)["input"]["pointerAccel"], json!(0.5));
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "0.50"));
    }

    #[test]
    fn the_profile_is_written_once_and_the_chosen_one_writes_nothing() {
        let s = Scratch::new("input-profile");
        let path = s.file("{}");
        let (mut o, _) = open(&path, 1000);
        let (all, chosen) = chips(&o.settle());
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(chosen, Some(0), "adaptive, the default");
        let flat = all[1].rect;
        let (x, y) = ((flat.x + flat.width / 2) as f32, (flat.y + 16) as f32);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(file(&path), json!({ "input": { "accelProfile": "flat" } }));
        assert_eq!(chips(&o.settle()).1, Some(1));
        let before = stamp(&path);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(stamp(&path), before, "not written again");
    }

    #[test]
    fn each_switch_writes_its_key_turned_once() {
        let s = Scratch::new("input-switches");
        let path = s.file("{}");
        let (mut o, _) = open(&path, 1000);
        let rows = rows(&mut o);
        for (i, (row, key, was)) in [
            (2, "naturalScroll", false),
            (3, "touchpad.naturalScroll", false),
            (4, "touchpad.tapToClick", true),
            (5, "touchpad.disableWhileTyping", false),
        ]
        .into_iter()
        .enumerate()
        {
            let (x, y) = on_label(rows[row]);
            o.click(x, y);
            assert_eq!(o.writes(), i + 1, "{key}");
            let path_of = format!("input.{key}");
            assert_eq!(o.stored(&path_of), Some(json!(!was)), "{key}");
            let saved = file(&path);
            let at = key
                .split('.')
                .fold(&saved["input"], |node, part| &node[part]);
            assert_eq!(at, &json!(!was), "{key} in the file");
        }
    }

    #[test]
    fn the_keys_on_the_scroll_speed_write_once_after_they_settle() {
        let s = Scratch::new("input-scroll-speed");
        let path = s.file(r#"{"input": {"pointerAccel": 0}}"#);
        let (mut o, _) = open(&path, 1000);
        o.settle();
        // The pointer speed, the two chips and the four switches come first.
        for _ in 0..8 {
            o.key(NamedKey::Tab);
        }
        let armed = std::time::Instant::now();
        for k in [NamedKey::Home, NamedKey::ArrowRight, NamedKey::ArrowRight] {
            o.key(k);
        }
        o.at(armed + SETTLE - std::time::Duration::from_millis(50));
        assert_eq!(o.writes(), 0);
        // 0.1 and two twentieths of 0.9.
        let scene = o.settle();
        assert!(says(&scene, TEXT_MUTED, 12.0, "0.19"));
        assert!(
            says(&scene, TEXT_MUTED, 12.0, "0.00"),
            "the pointer speed is as it was"
        );
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        assert_eq!(
            file(&path),
            json!({ "input": { "pointerAccel": 0, "touchpad": { "scrollFactor": 0.19 } } })
        );
        o.after(2 * SETTLE.as_millis() as u64);
        assert_eq!(o.writes(), 1, "once");
    }

    /// Opens the layout menu by the keys and shows it.
    fn open_layouts(o: &mut Open, input: NodeRef) {
        input.focus();
        o.ui.update();
        open_by_keys(o);
        o.settle();
    }

    /// Opens the variant menu with a press on its field and shows it.
    fn open_variants(o: &mut Open) {
        let row = rows(o)[8];
        o.click(row.x as f32 + 200.0, row.y as f32 + 23.0);
        let shown = o.popups();
        assert_eq!(shown.len(), 1, "the variant menu");
        o.place(&shown[0]);
        o.settle();
    }

    #[test]
    fn a_layout_is_written_with_the_default_variant_in_one_write() {
        let s = Scratch::new("input-layout");
        let path = s.file(r#"{"input": {"keyboard": {"layout": "us", "variant": "intl"}}}"#);
        let (mut o, input) = open(&path, 1000);
        let scene = o.settle();
        assert!(says(&scene, TEXT, 13.0, "English (US)  —  us"));
        assert!(says(
            &scene,
            TEXT,
            13.0,
            "English (US, intl., with dead keys)  —  intl"
        ));
        // It opens on English (US), the last of three; Up is English (UK).
        open_layouts(&mut o, input);
        o.key(NamedKey::ArrowUp);
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 1, "one change");
        assert_eq!(saves(), 1, "one write of the file");
        assert_eq!(
            file(&path),
            json!({ "input": { "keyboard": { "layout": "gb", "variant": "" } } })
        );
        assert_eq!(o.written.borrow()[0], file(&path), "what is handed on");
        let scene = o.settle();
        assert!(says(&scene, TEXT, 13.0, "English (UK)  —  gb"));
        assert!(says(&scene, TEXT, 13.0, "default"));
        // The variants are the UK's now: the first after the default.
        open_variants(&mut o);
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 2);
        assert_eq!(
            file(&path),
            json!({ "input": { "keyboard": { "layout": "gb", "variant": "extd" } } })
        );
        assert!(says(
            &o.settle(),
            TEXT,
            13.0,
            "English (UK, extended, Windows)  —  extd"
        ));
        // The layout that is chosen, picked again: no write, and the
        // variant stays. The pointer is taken off the variant field first:
        // the layout menu opens over it, and an item under the pointer is
        // lit as the pointer lights it, so Enter would choose that one.
        let before = stamp(&path);
        o.move_to(4.0, 4.0);
        open_layouts(&mut o, input);
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 2, "{:?}", o.written.borrow());
        assert_eq!(stamp(&path), before);
        assert_eq!(o.stored(VARIANT), Some(json!("extd")));
    }

    #[test]
    fn a_variant_is_written_alone() {
        let s = Scratch::new("input-variant");
        let path = s.file(r#"{"input": {"keyboard": {"layout": "us", "variant": ""}}, "kept": 1}"#);
        let (mut o, _) = open(&path, 1000);
        // Default, then the variants of English (US): Dvorak, then intl.
        open_variants(&mut o);
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 1);
        assert_eq!(saves(), 1);
        assert_eq!(
            file(&path),
            json!({ "input": { "keyboard": { "layout": "us", "variant": "intl" } }, "kept": 1 })
        );
        // The default again writes "".
        open_variants(&mut o);
        o.key(NamedKey::ArrowUp);
        o.key(NamedKey::ArrowUp);
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 2);
        assert_eq!(o.stored(VARIANT), Some(json!("")));
        assert_eq!(o.stored(LAYOUT), Some(json!("us")));
    }

    #[test]
    fn a_layout_no_option_has_is_shown_as_it_is_with_the_default_variant_alone() {
        let s = Scratch::new("input-unlisted");
        let path = s.file(r#"{"input": {"keyboard": {"layout": "xx", "variant": "yy"}}}"#);
        let (mut o, _) = open(&path, 1000);
        let scene = o.settle();
        assert!(says(&scene, TEXT, 13.0, "xx"));
        assert!(says(&scene, TEXT, 13.0, "yy"));
        open_variants(&mut o);
        let frame =
            o.ui.paint_frame(std::time::Instant::now() + std::time::Duration::from_secs(2));
        assert_eq!(frame.popups.len(), 1);
        let said = runs(&frame.popups[0].1);
        assert_eq!(said.len(), 1, "one option: {said:?}");
        let glyphs: Vec<u32> = said[0].glyphs.iter().map(|g| g.id).collect();
        assert_eq!(glyphs, mono_glyphs("default", said[0].size));
        assert_eq!(o.writes(), 0);
    }

    #[test]
    fn a_missing_file_shows_the_defaults_and_writes_them_with_the_first_change() {
        let s = Scratch::new("input-seeded");
        let path = s.0.join("minka-settings.json");
        let (mut o, _) = open(&path, 1000);
        let scene = o.settle();
        assert!(!path.exists(), "opening writes nothing");
        assert!(says(&scene, TEXT_MUTED, 12.0, "0.40"));
        assert!(says(&scene, TEXT_MUTED, 12.0, "1.00"));
        assert_eq!(o.writes(), 0);
        let (x, y) = on_label(rows(&mut o)[4]);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), SEEDED_TAP_OFF);
    }

    /// The window asks the session for its settings once it is connected,
    /// which is after the pages are built (ipc.rs, `Event::Connected`): the
    /// page shows them, and nothing is written until a change is made, not
    /// even once a slider's wait for the keys and the wheel has passed.
    #[test]
    fn a_seed_that_comes_once_the_page_is_built_is_shown_and_writes_nothing() {
        let s = Scratch::new("input-seeded-later");
        let path = s.0.join("minka-settings.json");
        let (mut o, _) = open(&path, 1000);
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "0.40"));
        o.state.seed(&json!({
            "input": { "pointerAccel": 0.7, "keyboard": { "layout": "gb" } }
        }));
        o.ui.update();
        let scene = o.settle();
        assert!(says(&scene, TEXT_MUTED, 12.0, "0.70"));
        assert!(says(&scene, TEXT, 13.0, "English (UK)  —  gb"));
        assert!(says(&scene, TEXT, 13.0, "default"));
        o.after(SETTLE.as_millis() as u64 + 100);
        assert!(!path.exists(), "seeding writes nothing");
        assert_eq!(o.writes(), 0);
        assert_eq!(saves(), 0);
        // The first change writes the session's values with it.
        let (x, y) = on_label(rows(&mut o)[4]);
        o.click(x, y);
        assert_eq!(o.writes(), 1);
        let saved = file(&path);
        assert_eq!(saved["input"]["pointerAccel"], json!(0.7));
        assert_eq!(saved["input"]["keyboard"]["layout"], json!("gb"));
        assert_eq!(saved["input"]["keyboard"]["variant"], json!(""));
        assert_eq!(saved["input"]["touchpad"]["tapToClick"], json!(false));
    }

    /// The window as it opens: the page is taller, so the wheel over a
    /// label scrolls it, and a row still takes a click at its right end
    /// once it has, for the page keeps its rows 16 from its right edge,
    /// clear of the 12 there that would take the scroll bar.
    #[test]
    fn the_page_scrolls_and_its_rows_still_take_clicks_at_their_right_end() {
        let s = Scratch::new("input-scroll");
        let path = s.file("{}");
        let (mut o, _) = open(&path, 540);
        let top = rows(&mut o);
        assert!(
            top[8].bottom() > 540,
            "the keyboard rows are below the fold"
        );
        // A notch over the pointer speed's label, down.
        o.wheel(top[0].x as f32 + 30.0, top[0].y as f32 + 14.0, false);
        let once = rows(&mut o);
        assert!(once[0].y < top[0].y, "{top:?} {once:?}");
        // The rest of the way over the page's margin, where no slider comes
        // under the pointer as the rows move up.
        for _ in 0..20 {
            o.wheel(8.0, 300.0, false);
        }
        let scrolled = rows(&mut o);
        let by = top[0].y - scrolled[0].y;
        assert!(scrolled.iter().zip(&top).all(|(a, b)| b.y - a.y == by));
        // The whole page in view: its last row and the note under it.
        assert!(scrolled[8].bottom() <= 540 - 8, "{scrolled:?}");
        assert_eq!(o.writes(), 0, "the wheel over a label writes nothing");
        // "disable while typing": on its switch, 12 from the row's end, and
        // 2 from the row's end.
        let row = scrolled[5];
        let y = (row.y + 21) as f32;
        o.click((row.right() - 12 - 20) as f32, y);
        assert_eq!(
            o.stored("input.touchpad.disableWhileTyping"),
            Some(json!(true))
        );
        o.click((row.right() - 2) as f32, y);
        assert_eq!(
            o.stored("input.touchpad.disableWhileTyping"),
            Some(json!(false))
        );
        assert_eq!(o.writes(), 2);
        assert_eq!(
            rows(&mut o)[0].y,
            scrolled[0].y,
            "the clicks scrolled nothing"
        );
    }

    #[test]
    fn with_a_read_only_store_the_page_writes_nothing() {
        let s = Scratch::new("input-read-only");
        let path = s.file("{ not settings");
        let (mut o, input) = open(&path, 1000);
        let rows = rows(&mut o);
        for row in [2, 3, 4, 5] {
            let (x, y) = on_label(rows[row]);
            o.click(x, y);
        }
        open_layouts(&mut o, input);
        o.key(NamedKey::ArrowUp);
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 0);
        assert_eq!(std::fs::read(&path).unwrap(), b"{ not settings");
        let scene: Scene = o.settle();
        assert!(says(&scene, TEXT, 13.0, "English (US)  —  us"));
        assert!(says(&scene, TEXT_MUTED, 12.0, &fixed(0.4, 2)));
    }
}
