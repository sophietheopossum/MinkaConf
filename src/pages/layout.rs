//! The layout page (modules/LayoutPage.qml): which outputs carry the
//! shell, and whether there are virtual desktops. The QML's rows in its
//! order, words and sizes, each the kit's row with its md3e control
//! (`kit.rs`), and its notes.
//!
//! The note under the monitor roles says what "auto" picks, by the rule
//! MinkaShell follows (`screens.rs`), and follows the outputs as they come
//! and go. It is shown whatever the roles hold, as in the QML.
//!
//! The desktops switch takes no click while the settings have no `input`
//! (`Store::ready`), as the QML's (LayoutPage.qml:86-87), which feared a
//! write would drop the input and displays settings; the store here never
//! drops a key, and keeps the rule. It is not under the revert guard
//! (LayoutPage.qml:82-83). A missing settings file is seeded with the input
//! page's keys (`Store::seed`), so over one the switch takes clicks at
//! once, where the QML's did not.

use crate::kit::{Setting, SwitchRow, choice_row, note, section_break, switch_row};
use crate::pages::{column, first_section};
use crate::screens;
use crate::state::{AppState, Page};
use crate::store::Store;
use crate::theme::*;
use anti_webui::prelude::*;
use minka_settings::Layout;
use serde_json::{Value, json};

/// The key of the monitor roles.
const ROLES: &str = "shell.layout";
/// The key of the desktops switch.
const DESKTOPS: &str = "workspaces.enabled";

/// What the note says while a ScreenPad is connected, and while none is
/// (LayoutPage.qml:55-57).
pub const DUO: &str = "auto detects: zenbook duo — a ScreenPad-shaped output is connected";
pub const GENERAL: &str = "auto detects: general — no ScreenPad-shaped output connected";

/// The layout page.
pub fn page(state: AppState) -> Div {
    column(Page::Layout)
        .child(section_label(first_section(Page::Layout)))
        .child(choice_row(
            "monitor roles",
            // What MinkaShell and MinkaMon run for the stored value, read
            // by the rule they read it by (`Layout::of`): "auto" for a
            // missing key and for a value that is no layout's name (a
            // number, null, "tv"), so the chosen chip is what runs. Until
            // 4/12/2026 such a value chose no chip (Sophie's decision). A
            // click on the chosen chip writes nothing, so such a value
            // stays in the file until another chip is picked. The names
            // written are the ones the rule reads.
            Setting::stored(
                state,
                |store| json!(Layout::of(store.value()).name()),
                |store, value| store.set(ROLES, value),
            ),
            vec![
                ("auto", json!(Layout::Auto.name())),
                ("zenbook duo", json!(Layout::Duo.name())),
                ("general", json!(Layout::General.name())),
            ],
        ))
        .child(caption(move || {
            if state.outputs.with(|all| screens::screenpad_present(all)) {
                DUO
            } else {
                GENERAL
            }
        }))
        .child(note(
            "zenbook duo pins the bar, dock and menus to the ScreenPad and keeps the main \
             display clear; general lays out every output KDE-style",
        ))
        .child(section_break())
        .child(section_label("desktops"))
        .child(desktops_row(state, move || !state.read(Store::ready)))
        .child(note(
            "off: Super+Ctrl+Up/Down and Super+Shift+Up/Down reach apps instead, the vertical \
             three-finger swipe stops switching desktops, and the bar hides its desktop pills; \
             tiling (Super+S) is unaffected",
        ))
}

/// The desktops switch (LayoutPage.qml:84-91), which takes no click while
/// `disabled` says so: on the page, while the settings are not ready. The
/// kit's sample has it too (`kit::sample`).
///
/// It is on unless `workspaces.enabled` is false (`!== false` in the QML),
/// read by the function the compositor turns the desktops off by and
/// MinkaShell hides its pills by (`minka_settings::workspaces_enabled`).
pub fn desktops_row(state: AppState, disabled: impl Fn() -> bool + 'static) -> Div {
    switch_row(
        "virtual desktops",
        Setting::stored(
            state,
            |store| Value::Bool(minka_settings::workspaces_enabled(store.value())),
            |store, value| store.set(DESKTOPS, value),
        ),
        SwitchRow::new()
            .hint("off folds every monitor onto one desktop; no window closes")
            .disabled_when(disabled),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::*;
    use crate::store::tests::Scratch;
    use anti_webui::core::geometry::RectI;
    use std::path::Path;

    /// The layout page in a window as wide as the frame's pages, over the
    /// settings file at `path`, with these outputs.
    fn open(path: &Path, outputs: Vec<anti_webui::shell::Output>) -> Open {
        Open::page(Store::load(path), 540, move |state| {
            state.outputs.set(outputs);
            page(state)
        })
    }

    /// The middle of a chip.
    fn middle(chip: RectI) -> (f32, f32) {
        (
            (chip.x + chip.width / 2) as f32,
            (chip.y + chip.height / 2) as f32,
        )
    }

    #[test]
    fn the_page_has_the_qmls_rows_and_notes() {
        let s = Scratch::new("layout-rows");
        let mut o = open(&s.file(r#"{"input": {}}"#), screens::sample());
        let scene = o.settle();
        let rows = rows_of(&scene);
        let heights: Vec<i32> = rows.iter().map(|r| r.height).collect();
        assert_eq!(heights, [46, 54], "{rows:?}");
        for label in ["shell layout", "desktops"] {
            assert!(says(&scene, RED, 11.0, label), "{label}");
        }
        assert!(says(&scene, TEXT_FAINT, 10.0, DUO));
        // The two notes, in Roboto Flex at 11 and `textMuted`, under the
        // rows they are about; the second wraps at the page's width.
        let glyphs: Vec<(f32, f32)> = runs(&scene)
            .into_iter()
            .filter(|r| r.color == color(TEXT_MUTED).snapped() && r.size == 11.0)
            .flat_map(|r| r.glyphs.into_iter().map(|g| (g.x, g.y)))
            .collect();
        assert!(glyphs.iter().all(|(x, _)| *x >= 16.0 && *x < 592.0));
        let mut lines: Vec<i32> = glyphs.iter().map(|(_, y)| y.round() as i32).collect();
        lines.sort();
        lines.dedup();
        assert!(lines.len() >= 3, "{lines:?}");
        let first = lines[0] as f32;
        assert!(first > rows[0].bottom() as f32 && first < rows[1].y as f32);
        // The whole page is in the window.
        let last = lines[lines.len() - 1] as f32;
        assert!(last > rows[1].bottom() as f32 && last < 540.0, "{last}");
        // "auto", the default, is chosen.
        let (all, chosen) = chips(&scene);
        assert_eq!(all.len(), 3);
        assert_eq!(chosen, Some(0));
    }

    #[test]
    fn the_roles_are_written_once_and_the_chosen_one_writes_nothing() {
        let s = Scratch::new("layout-roles");
        let path = s.file(r#"{"input": {}, "shell": {"wallpaper": "w.png"}}"#);
        let mut o = open(&path, screens::sample());
        let (all, _) = chips(&o.settle());
        let duo = middle(all[1].rect);
        o.click(duo.0, duo.1);
        assert_eq!(o.writes(), 1);
        assert_eq!(
            file(&path),
            json!({ "input": {}, "shell": { "layout": "duo", "wallpaper": "w.png" } })
        );
        // The chips left of the chosen one move as it grows its check, so
        // they are looked for again.
        let (all, chosen) = chips(&o.settle());
        assert_eq!(chosen, Some(1));
        let general = middle(all[2].rect);
        o.click(general.0, general.1);
        assert_eq!(o.writes(), 2);
        assert_eq!(file(&path)["shell"]["layout"], json!("general"));
        let before = stamp(&path);
        let (all, chosen) = chips(&o.settle());
        assert_eq!(chosen, Some(2));
        let again = middle(all[2].rect);
        o.click(again.0, again.1);
        assert_eq!(o.writes(), 2);
        assert_eq!(stamp(&path), before);
        // A value that is no layout's name is "auto", as the shell runs it.
        o.state
            .edit(|store| store.set("shell.layout", json!("tv")))
            .unwrap();
        o.ui.update();
        assert_eq!(chips(&o.settle()).1, Some(0));
    }

    /// `shell.layout` as a file can hold it, and the chip that is chosen
    /// for it: what MinkaShell and MinkaMon run (`Layout::of`), which is
    /// "auto" for everything but the other two names. A click on that chip
    /// writes nothing, so the file keeps the value it had.
    #[test]
    fn the_chosen_role_is_what_the_shell_runs_for_the_stored_value() {
        let s = Scratch::new("layout-read");
        for (stored, chosen) in [
            (r#""auto""#, 0),
            (r#""duo""#, 1),
            (r#""general""#, 2),
            (r#""tv""#, 0),
            (r#""Duo""#, 0),
            (r#""""#, 0),
            ("7", 0),
            ("0.5", 0),
            ("null", 0),
            ("true", 0),
            (r#"["duo"]"#, 0),
            (r#"{"name": "general"}"#, 0),
        ] {
            let text = format!(r#"{{"input": {{}}, "shell": {{"layout": {stored}}}}}"#);
            let path = s.file(&text);
            let held: Value = serde_json::from_str(stored).unwrap();
            let mut o = open(&path, screens::sample());
            let (all, now) = chips(&o.settle());
            assert_eq!(now, Some(chosen), "{stored}");
            // It is the chip the shell's rule gives for the file.
            let runs = Layout::of(&file(&path));
            assert_eq!(Layout::ALL[chosen], runs, "{stored}");
            let before = stamp(&path);
            let at = middle(all[chosen].rect);
            o.click(at.0, at.1);
            assert_eq!(o.writes(), 0, "{stored}");
            assert_eq!(stamp(&path), before, "{stored}");
            assert_eq!(o.stored("shell.layout"), Some(held), "{stored}");
            assert_eq!(chips(&o.settle()).1, Some(chosen), "{stored}");
        }
        // With no `shell` at all, and with none of its keys.
        for text in [r#"{"input": {}}"#, r#"{"input": {}, "shell": {}}"#] {
            let path = s.file(text);
            let mut o = open(&path, screens::sample());
            assert_eq!(chips(&o.settle()).1, Some(0), "{text}");
        }
    }

    #[test]
    fn another_role_replaces_a_stored_value_that_is_no_layouts_name() {
        let s = Scratch::new("layout-replace");
        for stored in [r#""tv""#, "7", "null"] {
            let text = format!(r#"{{"input": {{}}, "shell": {{"layout": {stored}}}}}"#);
            let path = s.file(&text);
            let mut o = open(&path, screens::sample());
            let (all, now) = chips(&o.settle());
            assert_eq!(now, Some(0), "{stored}");
            let general = middle(all[2].rect);
            o.click(general.0, general.1);
            assert_eq!(o.writes(), 1, "{stored}");
            assert_eq!(
                file(&path),
                json!({ "input": {}, "shell": { "layout": "general" } }),
                "{stored}"
            );
            assert_eq!(chips(&o.settle()).1, Some(2), "{stored}");
        }
    }

    #[test]
    fn the_note_says_what_auto_picks_and_follows_the_outputs() {
        let s = Scratch::new("layout-note");
        let path = s.file(r#"{"input": {}}"#);
        let mut o = open(&path, screens::sample());
        assert!(says(&o.settle(), TEXT_FAINT, 10.0, DUO));
        o.state
            .outputs
            .set(vec![screens::output("eDP-1", 1536, 864)]);
        o.ui.update();
        let scene = o.settle();
        assert!(says(&scene, TEXT_FAINT, 10.0, GENERAL));
        assert!(!says(&scene, TEXT_FAINT, 10.0, DUO));
        o.state.outputs.set(Vec::new());
        o.ui.update();
        assert!(says(&o.settle(), TEXT_FAINT, 10.0, GENERAL));
        o.state
            .outputs
            .set(vec![screens::output("HDMI-A-1", 1920, 515)]);
        o.ui.update();
        assert!(says(&o.settle(), TEXT_FAINT, 10.0, DUO));
        // Whatever the roles hold.
        o.state
            .edit(|store| store.set("shell.layout", json!("general")))
            .unwrap();
        o.ui.update();
        assert!(says(&o.settle(), TEXT_FAINT, 10.0, DUO));
    }

    /// Clicks the desktops switch's row on its label, then on its switch,
    /// and says how many writes that made.
    fn try_the_switch(o: &mut Open) -> usize {
        let row = rows_of(&o.settle())[1];
        let before = o.writes();
        o.click(row.x as f32 + 60.0, (row.y + 20) as f32);
        o.click((row.right() - 12 - 20) as f32, (row.y + 27) as f32);
        o.writes() - before
    }

    #[test]
    fn the_desktops_switch_takes_nothing_until_the_settings_have_input() {
        let s = Scratch::new("layout-desktops-off");
        let path = s.file(r#"{"shell": {"layout": "auto"}}"#);
        let mut o = open(&path, screens::sample());
        assert_eq!(try_the_switch(&mut o), 0);
        assert_eq!(o.stored("workspaces.enabled"), None);
        assert_eq!(file(&path), json!({ "shell": { "layout": "auto" } }));
        // Once they have it, it does.
        o.state
            .edit(|store| store.set("input.naturalScroll", json!(false)))
            .unwrap();
        o.ui.update();
        let writes = o.writes();
        let row = rows_of(&o.settle())[1];
        o.click(row.x as f32 + 60.0, (row.y + 20) as f32);
        assert_eq!(o.writes(), writes + 1);
        assert_eq!(o.stored("workspaces.enabled"), Some(json!(false)));
    }

    #[test]
    fn the_desktops_switch_writes_false_first_and_arms_no_revert() {
        let s = Scratch::new("layout-desktops");
        let path = s.file(r#"{"input": {}}"#);
        let mut o = open(&path, screens::sample());
        let row = rows_of(&o.settle())[1];
        // On while the key is missing, so the first click writes false.
        o.click(row.x as f32 + 60.0, (row.y + 20) as f32);
        assert_eq!(o.writes(), 1);
        assert_eq!(
            file(&path),
            json!({ "input": {}, "workspaces": { "enabled": false } })
        );
        assert!(!o.state.read(Store::revert_pending));
        o.click(row.x as f32 + 60.0, (row.y + 20) as f32);
        assert_eq!(file(&path)["workspaces"]["enabled"], json!(true));
        assert!(!o.state.read(Store::revert_pending));
    }

    #[test]
    fn over_a_missing_file_the_desktops_switch_takes_clicks_at_once() {
        let s = Scratch::new("layout-desktops-seeded");
        let path = s.0.join("minka-settings.json");
        let mut o = open(&path, screens::sample());
        assert_eq!(try_the_switch(&mut o), 2);
        let saved = file(&path);
        // The seed, written with the first change, and the second change.
        assert_eq!(saved["workspaces"]["enabled"], json!(true), "turned twice");
        assert_eq!(saved["input"]["pointerAccel"], json!(0.4));
        assert_eq!(saved["shell"]["layout"], json!("auto"));
    }

    #[test]
    fn with_a_read_only_store_the_desktops_switch_takes_nothing() {
        let s = Scratch::new("layout-read-only");
        let path = s.file("{ not settings");
        let mut o = open(&path, screens::sample());
        assert_eq!(try_the_switch(&mut o), 0);
        assert_eq!(std::fs::read(&path).unwrap(), b"{ not settings");
    }
}
