//! What a row shows for a key the settings lack, and what a settings file
//! that is not there, or holds nothing, is seeded with (`Store::seed`). The
//! values are Sophie's (28/11/2026): pointer speed 0.4, disable while
//! typing off and touchpad scroll speed 1, where the QML showed 0, on and
//! 0.3 (InputPage.qml:95, :144, :153); every other value is the QML's.
//!
//! The table holds the keys of the pages that are ported, the input page's,
//! the cursor page's, the layout page's and the wallpaper page's. Every key
//! in it is seeded ([`Seed::Always`]) but `shell.wallpaper`, which is seeded
//! only with what the session gives ([`Seed::FromSession`]): a file
//! MinkaConf makes then holds the wallpaper the session reports, and never
//! one from this table, whose "" is no wallpaper. One key in it has no row:
//! `input.touchpad.scrollMethod`, "twoFinger", seeded so that a file
//! MinkaConf makes keeps the compositor's two-finger scrolling (her call,
//! 29/11/2026). A page that is ported later brings its keys here. The
//! cursor page's `cursor.theme` is "Adwaita" (her call) and its
//! `cursor.size` 24 (CursorPage.qml:89). A file MinkaConf makes therefore
//! names a cursor theme, the session's or "Adwaita", and the session takes
//! it as that file is applied.
//!
//! The input keys' defaults are the compositor's. Its `defaults()` and this
//! table take them from one list, `INPUT_DEFAULTS` in the file of its
//! config that the `minka-settings` crate builds too (ShojiWM's
//! `examples/default_config/minka/shared.rs`), so the two cannot differ.
//! Until 4/12/2026 each side wrote its own and a test here read the
//! compositor's source. The cursor's are that file's as well
//! (`CURSOR_THEME`, `CURSOR_SIZE`): the compositor's defaults have no
//! `cursor`, its session sets that theme at that size before it reads the
//! file (minka/session.rs, `configure_session`) and keeps that while the
//! file names no theme it takes. Until 29/11/2026 it set
//! "Bibata-Modern-Ice", which is not installed, and a session of a package
//! older than that change still does. The compositor's defaults have no
//! `shell.layout`, which MinkaShell reads as "auto" when it is missing
//! (`minka_settings::Layout::of`), no `workspaces.enabled`, which only an
//! explicit false turns off (`minka_settings::workspaces_enabled`), and no
//! `shell.wallpaper`, which MinkaShell reads as no wallpaper when it is
//! missing or not text (`minka_settings::wallpaper`). The compositor uses
//! its `defaults()` only when it cannot read the file (minka/settings.rs,
//! `load`). A file it reads that lacks a key gives libinput no value for
//! that key, so for such a file a row shows this table's value while the
//! device runs libinput's own: the pointer speed row shows 0.40 while the
//! device runs 0.

use minka_settings::shared::{CURSOR_SIZE, CURSOR_THEME};
use minka_settings::{Layout, input_default};
use serde_json::Value;

/// A default, of the kind of value its key holds: the compositor's type
/// for its own (`shared.rs`). Its `value` is as the store keeps one, a whole
/// number without a fraction.
pub use minka_settings::shared::Fallback;

/// What a settings file that is not there, or holds nothing, is seeded with
/// for a key (`Store::seed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// The session's value if it is of the default's kind, and the default
    /// otherwise.
    Always,
    /// The session's value if it is of the default's kind, and nothing
    /// otherwise: the key is left out.
    FromSession,
}

/// A key of the settings and its default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyDefault {
    pub key: &'static str,
    pub fallback: Fallback,
    pub seed: Seed,
}

const fn entry(key: &'static str, fallback: Fallback) -> KeyDefault {
    KeyDefault {
        key,
        fallback,
        seed: Seed::Always,
    }
}

const fn from_session(key: &'static str, fallback: Fallback) -> KeyDefault {
    KeyDefault {
        key,
        fallback,
        seed: Seed::FromSession,
    }
}

/// An input key, with the compositor's default (`shared::INPUT_DEFAULTS`).
/// A key the compositor has no default for does not build.
const fn input(key: &'static str) -> KeyDefault {
    entry(key, input_default(key))
}

/// The keys of the ported pages, in the order of their rows, and
/// `input.touchpad.scrollMethod`, which has none.
pub const DEFAULTS: [KeyDefault; 15] = [
    // The input page (InputPage.qml:90-185): the compositor's values.
    input("input.pointerAccel"),
    input("input.accelProfile"),
    input("input.naturalScroll"),
    input("input.touchpad.naturalScroll"),
    input("input.touchpad.tapToClick"),
    input("input.touchpad.disableWhileTyping"),
    input("input.touchpad.scrollFactor"),
    // No row (the QML has none either): seeded with the compositor's
    // default, which it passes to libinput as it is (minka/input.rs:36).
    input("input.touchpad.scrollMethod"),
    input("input.keyboard.layout"),
    input("input.keyboard.variant"),
    // The cursor page: its size row (CursorPage.qml:89), then its cards,
    // "Adwaita" (CursorPage.qml:27, and her call). Both are what the
    // compositor's session starts with.
    entry("cursor.size", Fallback::Number(CURSOR_SIZE as f64)),
    entry("cursor.theme", Fallback::Text(CURSOR_THEME)),
    // The layout page (LayoutPage.qml:41-92).
    entry("shell.layout", Fallback::Text(Layout::Auto.name())),
    entry("workspaces.enabled", Fallback::Bool(true)),
    // The wallpaper page (WallpaperPage.qml:20, :183): "" is no wallpaper.
    from_session("shell.wallpaper", Fallback::Text("")),
];

/// The default of `key`. A key that is not in the table is a mistake in a
/// page, so it panics, naming the key: every page is built by a test.
pub fn of(key: &str) -> Value {
    DEFAULTS
        .iter()
        .find(|entry| entry.key == key)
        .map(|entry| entry.fallback.value())
        .unwrap_or_else(|| panic!("{key:?} has no default in defaults.rs"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn the_table_is_her_values_and_the_qmls() {
        let keys: HashSet<&str> = DEFAULTS.iter().map(|entry| entry.key).collect();
        assert_eq!(keys.len(), DEFAULTS.len(), "a key twice");
        let table: Vec<(&str, Value)> = DEFAULTS
            .iter()
            .map(|entry| (entry.key, of(entry.key)))
            .collect();
        assert_eq!(
            table,
            [
                ("input.pointerAccel", json!(0.4)),
                ("input.accelProfile", json!("adaptive")),
                ("input.naturalScroll", json!(false)),
                ("input.touchpad.naturalScroll", json!(false)),
                ("input.touchpad.tapToClick", json!(true)),
                ("input.touchpad.disableWhileTyping", json!(false)),
                ("input.touchpad.scrollFactor", json!(1)),
                ("input.touchpad.scrollMethod", json!("twoFinger")),
                ("input.keyboard.layout", json!("us")),
                ("input.keyboard.variant", json!("")),
                ("cursor.size", json!(24)),
                ("cursor.theme", json!("Adwaita")),
                ("shell.layout", json!("auto")),
                ("workspaces.enabled", json!(true)),
                ("shell.wallpaper", json!("")),
            ]
        );
        // Only the wallpaper waits for the session.
        let from_session: Vec<&str> = DEFAULTS
            .iter()
            .filter(|entry| entry.seed == Seed::FromSession)
            .map(|entry| entry.key)
            .collect();
        assert_eq!(from_session, ["shell.wallpaper"]);
        // A whole number is kept as the store keeps it: 1, not 1.0.
        let scroll = of("input.touchpad.scrollFactor");
        assert!(scroll.is_u64(), "{scroll}");
        assert_eq!(scroll.to_string(), "1");
        assert!(of("input.pointerAccel").is_f64());
        assert!(of("cursor.size").is_u64());
    }

    /// The input keys' defaults are the compositor's list, so the two
    /// agree by construction; this is what is left to say: at every key of
    /// this table that the compositor's `defaults()` has, it has this
    /// table's value, and the keys it lacks are these five.
    #[test]
    fn the_compositors_defaults_are_the_same_where_it_has_the_key() {
        let theirs = minka_settings::shared::defaults();
        let mut missing = Vec::new();
        for entry in &DEFAULTS {
            match crate::store::at(&theirs, entry.key) {
                Some(value) => assert!(
                    crate::kit::same(value, &of(entry.key)),
                    "{}: the compositor's {value} and MinkaConf's {}",
                    entry.key,
                    of(entry.key)
                ),
                None => missing.push(entry.key),
            }
        }
        assert_eq!(
            missing,
            [
                "cursor.size",
                "cursor.theme",
                "shell.layout",
                "workspaces.enabled",
                "shell.wallpaper"
            ]
        );
        // And every input key the compositor has a default for is in the
        // table, so a file MinkaConf makes lacks none of them.
        for (key, _) in minka_settings::shared::INPUT_DEFAULTS {
            assert!(DEFAULTS.iter().any(|entry| entry.key == key), "{key}");
        }
    }

    /// The keys the compositor's defaults lack, which the shell or the
    /// compositor reads by a rule of `minka-settings`: the table's value is
    /// what that rule takes a missing key for, so a row shows what runs.
    #[test]
    fn a_default_is_what_a_missing_key_is_read_as() {
        let none = json!({});
        assert_eq!(of("shell.layout"), json!(Layout::of(&none).name()));
        assert_eq!(
            of("workspaces.enabled"),
            json!(minka_settings::workspaces_enabled(&none))
        );
        assert_eq!(
            of("shell.wallpaper"),
            json!(minka_settings::wallpaper(&none))
        );
        // The cursor a session starts with, which it keeps while its
        // settings name none.
        assert_eq!(of("cursor.theme"), json!(CURSOR_THEME));
        assert_eq!(of("cursor.size"), json!(CURSOR_SIZE));
    }

    #[test]
    #[should_panic(expected = "\"no.such.key\" has no default in defaults.rs")]
    fn a_key_with_no_default_is_a_mistake() {
        of("no.such.key");
    }
}
