//! Proustite (the `proustite` crate, generated from Proustite.qml), as
//! `services/Theme.qml` is a facade over the QML singleton, and the two text
//! styles the QML repeats on every page.
//!
//! The frame and the rows need no token of their own: every colour in
//! `shell.qml` and in the QML's row components is one of Proustite's. The
//! md3e controls colour what is chosen, on or active as every Minka app does,
//! from Proustite's scheme: `red`, where the QML's rows have `redDim`
//! (Sophie's pick, 28/11/2026).

use anti_webui::prelude::*;
use anti_webui_md3e::{Density, set_density};
pub use proustite::*;

/// How everything the window builds draws: the md3e components in their
/// compact sizes, and both widget sets in Proustite. The density and the
/// colours belong to the thread, so this is called first in the window's
/// root, in the root `--shot` renders and in the view of every test.
///
/// It also registers the Roboto Flex that comes with md3e, which the first
/// md3e control would register otherwise, so the frame's text, drawn before
/// any control is built, is in that font from the first frame wherever the
/// window runs. Here it is the same font as the system's
/// /usr/share/fonts/TTF/RobotoFlex-VF.ttf: only the head table's checksum
/// and date differ (cmp, 27/11/2026). It matters where the system has no
/// Roboto Flex, or another version of it.
pub fn install() {
    set_density(Density::Compact);
    proustite::install();
    anti_webui_md3e::ensure_ready();
}

/// The label over a section of a page: monospace, `fontSize - 2` (11 px),
/// `red` (#ff0000). The first thing on every QML page
/// (modules/InputPage.qml:83-88).
pub fn section_label(source: impl IntoTextSource) -> Text {
    mono_text(source, FONT_SIZE - 2.0, RED)
}

/// Small print: monospace, `fontSize - 3` (10 px), `textFaint` (#6e6167).
/// The session dot's caption (shell.qml:152-158).
pub fn caption(source: impl IntoTextSource) -> Text {
    mono_text(source, FONT_SIZE - 3.0, TEXT_FAINT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_puts_proustite_and_the_compact_sizes_on_the_thread() {
        set_density(Density::Standard);
        anti_webui_md3e::set_color_scheme(anti_webui_md3e::ColorScheme::light());
        set_theme(Theme::light());
        install();
        assert_eq!(anti_webui_md3e::density(), Density::Compact);
        assert_eq!(anti_webui_md3e::color_scheme(), proustite::scheme());
        assert_eq!(theme(), proustite::widget_theme());
    }
}
