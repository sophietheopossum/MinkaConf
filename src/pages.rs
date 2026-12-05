//! The six pages. Every one is built when the window opens and stays built:
//! the page that does not show is hidden, not destroyed, as in the QML
//! (`visible: win.page === "<id>"`, shell.qml:184-230), so what a page holds
//! survives a switch to another.
//!
//! All six are ported: the input page (`pages/input.rs`), the cursor page
//! (`pages/cursor.rs`), the displays page (`pages/displays.rs`), the layout
//! page (`pages/layout.rs`), the wallpaper page (`pages/wallpaper.rs`) and
//! the default apps page (`pages/defaults.rs`). `pages/scan.rs` is no page:
//! it is the scan the cursor page and the wallpaper page start when they
//! are first shown.

pub(crate) mod cursor;
pub(crate) mod defaults;
pub(crate) mod displays;
pub(crate) mod input;
pub(crate) mod layout;
pub(crate) mod scan;
pub(crate) mod wallpaper;

use crate::state::{AppState, Page};
use anti_webui::prelude::*;

/// Between a page's edge and its column, left, right and top
/// (`anchors.margins: 16`, modules/InputPage.qml:76-80).
const MARGIN: f32 = 16.0;
/// Under the last item at the end of the scroll: the QML's content is its
/// column and 24 more (`contentHeight: column.implicitHeight + 24`,
/// modules/InputPage.qml:55), of which 16 are the margin over the column.
const BOTTOM: f32 = 8.0;

/// Between the items of a page's column (`spacing`): 8, and 10 on the
/// displays page (modules/DisplaysPage.qml:305).
fn spacing(page: Page) -> f32 {
    match page {
        Page::Displays => 10.0,
        _ => 8.0,
    }
}

/// The first section label of the QML page.
pub(crate) fn first_section(page: Page) -> &'static str {
    match page {
        Page::Input => "pointer",
        Page::Cursor => "cursor",
        Page::Displays => "displays",
        Page::Layout => "shell layout",
        Page::Wallpaper => "wallpaper",
        Page::Defaults => "default applications",
    }
}

/// A page's column, which is also what scrolls: the toolkit takes a
/// scroller's extent from its direct children, so a page's items go straight
/// into this. It scrolls up and down only and cuts what is outside, as the
/// QML's `Flickable` with `clip: true`, and shows no scroll bar, as the
/// QML's shows none. A dropdown's menu sets a colour of its own for its
/// thumb (`kit::dropdown_row`), for the colour is inherited.
pub(crate) fn column(page: Page) -> Div {
    div()
        .flex_1()
        .min_h(0.0_f32)
        .overflow_y_scroll()
        .scrollbar_color(Color::TRANSPARENT)
        .flex()
        .flex_col()
        .gap(spacing(page))
        .pt(MARGIN)
        .px(MARGIN)
        .pb(BOTTOM)
}

/// What a picture asks of the pages besides the window's state. The
/// window asks nothing of them: `Extras::default()`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Extras {
    /// Is given the input of the input page's layout field, which `--shot
    /// input-open` focuses to open its menu; the other pages have no such
    /// field.
    pub layout_input: Option<NodeRef>,
    /// How the wallpaper page begins: `--shot wallpaper-scanning` holds its
    /// scan.
    pub wallpaper: wallpaper::Start,
    /// How the cursor page begins: `--shot cursor-scanning` holds its scan.
    pub cursor: cursor::Start,
    /// Is given the input of the default apps page's pdf viewer field, which
    /// `--shot defaults-open` and `defaults-picked` focus to open its menu.
    pub defaults_input: Option<NodeRef>,
}

/// One page of the window, hidden unless it is the one that shows. Built
/// once for each page, by the frame, with what `extras` asks of it.
pub fn page(state: AppState, page: Page, extras: Extras) -> Div {
    #[cfg(test)]
    tests::BUILT.with(|built| built.set(built.get() + 1));
    let content = match page {
        Page::Input => input::page(state, extras.layout_input),
        Page::Cursor => cursor::page_with(state, extras.cursor),
        Page::Layout => layout::page(state),
        Page::Wallpaper => wallpaper::page_with(state, extras.wallpaper),
        Page::Defaults => defaults::page_with(state, extras.defaults_input),
        Page::Displays => displays::page(state),
    };
    content.dyn_style(move |s| {
        if state.page.get() == page {
            s
        } else {
            s.hidden()
        }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    thread_local! {
        /// How many pages this thread has built, for the frame's test that
        /// a switch builds none.
        pub(crate) static BUILT: Cell<usize> = const { Cell::new(0) };
    }
}
