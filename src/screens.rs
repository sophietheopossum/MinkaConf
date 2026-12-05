//! The outputs, for what the layout page says "auto" picks: the Zenbook
//! Duo's layout while a ScreenPad is connected, and the general one while
//! none is (LayoutPage.qml:16-19, :53-62).
//!
//! The window takes them from the toolkit (`anti_webui::shell::outputs`),
//! which has a Wayland connection of its own for them, made the first time
//! they are asked for. Those are the outputs the compositor advertises, by
//! their logical sizes, as Quickshell's screens were for the QML: an output
//! that is turned off is not among them and a mirrored one is. The IPC
//! socket has nothing to do with them, so the page says the same online and
//! offline. A picture and a test set them in the state instead
//! ([`sample`], [`read_fixture`]), so neither opens a Wayland connection.

use crate::state::AppState;
use anti_webui::core::geometry::SizeI;
use anti_webui::prelude::*;
use anti_webui::shell::Output;
use serde_json::Value;
use std::path::Path;

/// Whether `output` is a ScreenPad: wide and short, by its logical size and
/// never by its connector. The rule is `minka_settings::is_screenpad`, the
/// one MinkaShell places its bar by and MinkaMon itself ("UX482:
/// 1920x515"), and it is the QML's (`s.height <= 600 && s.width >= 1600`,
/// LayoutPage.qml:18-19).
pub fn is_screenpad(output: &Output) -> bool {
    minka_settings::is_screenpad(output.logical_size.width, output.logical_size.height)
}

/// Whether any of `all` is a ScreenPad, as MinkaShell asks it
/// (`screenpad_present` in MinkaShell/src/settings.rs).
pub fn screenpad_present(all: &[Output]) -> bool {
    all.iter().any(is_screenpad)
}

/// Keeps the state's outputs the toolkit's, as they come and go. In the
/// window's root, once.
pub fn follow(state: AppState) {
    effect(move || {
        let now = anti_webui::shell::outputs();
        state.outputs.set_if_changed(now);
    });
}

/// An output of this name and logical size, as a picture or a test has it.
pub fn output(name: &str, width: i32, height: i32) -> Output {
    Output {
        name: name.to_owned(),
        logical_size: SizeI::new(width, height),
        ..Output::default()
    }
}

/// The outputs a picture is drawn with when it is given none: a Zenbook
/// Duo's, its main display (1920x1080 at a scale of 1.25) and its ScreenPad
/// (1920x515).
pub fn sample() -> Vec<Output> {
    vec![output("eDP-1", 1536, 864), output("DP-1", 1920, 515)]
}

/// The outputs in the file at `path`, for `--outputs`: a JSON list of
/// objects, each with the output's `name` and its logical `width` and
/// `height` in whole pixels (`[{"name": "eDP-1", "width": 1536, "height":
/// 864}]`). The error names the file.
pub fn read_fixture(path: &Path) -> Result<Vec<Output>, String> {
    let fail = |why: String| format!("{}: {why}", path.display());
    let bytes = std::fs::read(path).map_err(|e| fail(e.to_string()))?;
    let list: Value = serde_json::from_slice(&bytes).map_err(|e| fail(e.to_string()))?;
    let Value::Array(items) = list else {
        return Err(fail("not a list of outputs".into()));
    };
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let name = item.get("name").and_then(Value::as_str);
            let size = |key: &str| {
                item.get(key)
                    .and_then(Value::as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                    .filter(|n| *n > 0)
            };
            match (name, size("width"), size("height")) {
                (Some(name), Some(width), Some(height)) => Ok(output(name, width, height)),
                _ => Err(fail(format!(
                    "output {} needs a \"name\" and a whole \"width\" and \"height\" above 0: {item}",
                    i + 1
                ))),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Scratch;

    #[test]
    fn a_screenpad_is_wide_and_short_by_its_logical_size() {
        for (width, height, pad) in [
            (1920, 515, true),
            (1920, 600, true),
            (1600, 600, true),
            (3840, 550, true),
            (1599, 515, false),
            (1920, 601, false),
            (1536, 864, false),
            (515, 1920, false),
        ] {
            assert_eq!(
                is_screenpad(&output("DP-1", width, height)),
                pad,
                "{width}x{height}"
            );
        }
        // The mode is not looked at: a ScreenPad at a scale of 2 is one by
        // its logical size, and a big mode at a scale of 3 is none.
        let mut pad = output("DP-1", 1920, 515);
        pad.mode = SizeI::new(3840, 1030);
        assert!(is_screenpad(&pad));
        let mut big = output("DP-1", 1280, 720);
        big.mode = SizeI::new(3840, 515);
        assert!(!is_screenpad(&big));
        // Nor is the connector's name.
        assert!(is_screenpad(&output("HDMI-A-1", 1920, 515)));
        assert!(!is_screenpad(&output("DP-1", 1920, 1080)));
    }

    #[test]
    fn a_screenpad_among_the_outputs_is_found() {
        assert!(screenpad_present(&sample()));
        assert!(!screenpad_present(&sample()[..1]));
        assert!(!screenpad_present(&[]));
    }

    #[test]
    fn the_outputs_of_a_picture_are_read_from_a_list() {
        let s = Scratch::new("screens-fixture");
        let path = s.0.join("outputs.json");
        std::fs::write(
            &path,
            r#"[{"name": "eDP-1", "width": 1536, "height": 864}, {"name": "DP-1", "width": 1920, "height": 515}]"#,
        )
        .unwrap();
        assert_eq!(read_fixture(&path), Ok(sample()));
        std::fs::write(&path, "[]").unwrap();
        assert_eq!(read_fixture(&path), Ok(Vec::new()));
        // Each error names the file, and the output that is wrong.
        let named = |why: &str| format!("{}: {why}", path.display());
        let needs = r#"needs a "name" and a whole "width" and "height" above 0: "#;
        for (text, why) in [
            ("{}", "not a list of outputs".to_owned()),
            (
                r#"[{"name": "eDP-1", "width": 1536}]"#,
                format!("output 1 {needs}"),
            ),
            (
                r#"[{"name": "a", "width": 1, "height": 1}, {"width": 1.5, "height": 1, "name": "b"}]"#,
                format!("output 2 {needs}"),
            ),
            (
                r#"[{"name": "a", "width": 0, "height": 1}]"#,
                format!("output 1 {needs}"),
            ),
            (
                r#"[{"width": 1, "height": 1}]"#,
                format!("output 1 {needs}"),
            ),
        ] {
            std::fs::write(&path, text).unwrap();
            let err = read_fixture(&path).unwrap_err();
            assert!(err.starts_with(&named(&why)), "{text}: {err}");
        }
        std::fs::write(&path, "[").unwrap();
        let err = read_fixture(&path).unwrap_err();
        assert!(err.starts_with(&named("EOF while parsing")), "{err}");
        let missing = s.0.join("missing.json");
        let err = read_fixture(&missing).unwrap_err();
        assert!(
            err.starts_with(&format!("{}: No such file", missing.display())),
            "{err}"
        );
    }
}
