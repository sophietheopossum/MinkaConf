//! The displays page (modules/DisplaysPage.qml): the canvas of tiles to
//! arrange the outputs on, the snap switch, and the selected output's
//! controls, notes and footer, in the QML's order, words and sizes. What it
//! holds and does is `displays.rs`; the countdown's dialog is the frame's
//! ([`countdown_dialog`]), so it shows over every page.
//!
//! What it does as the QML does (DisplaysPage.qml, by line):
//! - "displays" (:307-312); the note while no session is connected
//!   (:314-322); the canvas while an output is in the layout (:325-479):
//!   210 high, a corner of 10, `ground` with a border of `line`, the
//!   outputs fitted at 92 % into it 18 in from its edge, each a tile with a
//!   corner of 4, `surfaceRaised` and a border of 2 in `red` when selected,
//!   `surface` and 1 of `line` otherwise, at 45 % while it is out of the
//!   layout, the selected one in front, then those in the layout; its name
//!   (12, `text` when selected, `textMuted`), its mode (monospace 9,
//!   `textFaint`) and, out of the layout, why (9, `textFaint`); the hint
//!   at the bottom right, monospace 9, `textFaint`.
//! - "snap displays" (:483-489); the selected output's name and model, the
//!   link line, mode, scale, mirror, enabled, HDR and subpixel rows and the
//!   status line (:540-788), the HDR note (:791-799), and the footer while
//!   connected (:801-809).
//!
//! What it does that the QML does not:
//! - A press selects any tile; only a tile in the layout can be dragged
//!   (O1), after the toolkit's 4 px (D1). A release under a pixel from
//!   where the drag started, and a drag the platform ends (Escape), put the
//!   tile back (O11). The canvas keeps its fit while a tile is held (D3).
//!   A commit that changes no stored position writes nothing (O14). The
//!   canvas clips (O2), and fits a tile out of the layout that lies outside
//!   the others' bounds (`displays::tiles_world`); one that would lie under
//!   another's, as every mirror's would, is drawn beside the layout
//!   (`displays::drawn`). So every tile is in view and can be pressed, and
//!   one out of the layout stays where it is when the others are moved.
//! - A tile out of the layout says "mirror" for a mirror (O4, CRITIQUE 1
//!   #8) and "docked" for a panel the dock turns off, and a line under the
//!   canvas says why (CRITIQUE 1 #5); where it is too short for three
//!   lines the reason takes the mode's place. An output the compositor
//!   keeps on because every output is turned off says so under its name.
//! - The saved mode is an entry of its own when no option is it (O8); the
//!   HDR note goes with a change of selection (O9); HDR's step-down works,
//!   from the mode the output runs (Q1).
//! - On an older session a note says what it lacks (M3).
//! - A drop or a push-out that moved an output says so in a snackbar (M4).

use crate::arrange::{self, Placement};
use crate::displays::{self, Becomes, Canvas, Grab};
use crate::ipc::REVISION;
use crate::kit::{
    DropdownRow, Reading, Setting, SwitchRow, choice_row, dropdown_row, shown_when, small_note,
    switch_row,
};
use crate::modes;
use crate::pages::{column, first_section};
use crate::state::{AppState, Page};
use crate::store::Edit;
use crate::theme::*;
use anti_webui::prelude::*;
use anti_webui_md3e::components::{
    ButtonSize, ButtonStyle, dialog, styled_button, wavy_progress_eased,
};
use anti_webui_md3e::typography::TextStyle;
use serde_json::{Value, json};

/// While no session is connected (DisplaysPage.qml:318).
pub const OFFLINE: &str = "not connected to a ShojiWM session — arrangement needs the live \
                           compositor; settings edits still save for next boot";
/// Under the page while connected (:805).
pub const FOOTER: &str = "changes apply immediately and persist; mode, mirror, enable and HDR \
                          changes auto-revert unless kept";
/// The snap switch's hint (:486).
pub const SNAP_HINT: &str = "snap edges together, centre on the other axis, and never overlap";
/// The HDR switch's hint (:684).
pub const HDR_HINT: &str = "this display's EDID advertises HDR support";
/// The canvas's hint, snapping on and off (:473-474).
pub const HINT_SNAP: &str = "drag to arrange · snapping on · click to select";
pub const HINT_FREE: &str = "drag to arrange · free positioning · click to select";
/// The dialog's title (the QML's banner, :505).
pub const KEEP_TITLE: &str = "keep these display settings?";
/// Under the name of an output the compositor keeps showing although its
/// settings turn it off, because they turn every output off (`keptOn`,
/// ipc-contract.md 2.2; ShojiWM state.rs:4141-4149).
pub const KEPT_ON: &str = "every output is turned off, so the session keeps this one on";

/// The note for a session older than this window is built with (M3).
pub fn old_session(revision: u32) -> String {
    format!(
        "session config {revision}: a crash during the countdown keeps the change, and link \
         limits are MinkaConf's own estimate — log in again once minkade is installed"
    )
}

/// The line under the canvas while docked (CRITIQUE 1 #5).
pub fn docked_line(docked: &arrange::Docked) -> String {
    format!(
        "docked: {} is connected, so {} are off whatever their settings say; they come back \
         when it is unplugged",
        docked.by,
        displays::listed(&docked.off)
    )
}

/// The dialog's body.
pub fn reverting(seconds: u32) -> String {
    format!("reverting in {seconds}s; closing MinkaConf reverts too")
}

/// The dialog's width. md3e's dialog is as wide as what it holds, and the
/// widest line it holds is the body, which is 8 px narrower once the
/// seconds have one digit: 296.84 wide for "12s" to "10s" and 288.73 from
/// "9s" on (Roboto Flex 14 with md3e's 0.2 letter spacing, measured with
/// PIL on md3e's RobotoFlex.ttf, 30/11/2026), so the dialog was 345 wide
/// for three seconds and 337 after (shots/s11-r1/s11-displays-countdown-1
/// .png), and "keep" moved with its edge. This is the longer line and the
/// padding of 24 on each side, with 3 to spare for the rounding at 125 %.
const DIALOG_W: f32 = 348.0;

/// Where the countdown's bar is to be a second from now, with
/// `seconds_left` on the dialog: what is then left of the 12 seconds.
pub(crate) fn bar_at(seconds_left: u32) -> f32 {
    seconds_left.saturating_sub(1) as f32 / displays::TICKS as f32
}

/// What the countdown's bar is given, value by value: full the first time
/// it is asked, which is what md3e's bar is made with and draws without
/// moving (anti-webui-md3e progress.rs, `wavy_bar`: its first value is read
/// once, untracked), and from then on [`bar_at`] the seconds left, which
/// the bar takes a second to reach (the timing the dialog gives it). So it
/// starts to drain as it opens, shows the time that is left as it passes,
/// and is empty when the countdown runs out. Given the seconds left
/// themselves it stood full through the first second and ran a second late
/// from there, a twelfth of it left at the end.
pub(crate) fn bar_values(d: displays::DisplaysState) -> impl Fn() -> f32 + 'static {
    let first = std::cell::Cell::new(true);
    move || {
        let next = bar_at(d.seconds_left());
        if first.replace(false) { 1.0 } else { next }
    }
}

/// The canvas's frame (:325-334): 210 high.
const FRAME_H: f32 = 210.0;
const FRAME_RADIUS: f32 = 10.0;
/// The canvas is 18 in from the frame's edge (:340), of which the border is
/// the first pixel, for the toolkit places what a box holds inside its
/// border.
const CANVAS_IN: f32 = 18.0 - 1.0;
/// The hint is 8 in from the frame's edge (:472).
const HINT_IN: f32 = 8.0 - 1.0;
/// A tile needs this height for its three lines (the name at 12, the mode
/// and the reason at 9, 2 between them, inside a border of 2: 45 px as
/// drawn at scale 1, shots/s11-displays-mirror-apart-1.png of 30/11/2026).
/// The QML drew all three whatever the height, the first and the last over
/// the tile's edges on a ScreenPad's (1920x515, 34 px high here); a shorter
/// tile out of the layout says its name and why, and leaves out its mode.
const THREE_LINES_H: f32 = 45.0;
/// The canvas in the window's first size: 576 less twice 18, and 210 less
/// twice 18. It follows the frame's size (`on_resized`).
const CANVAS_W: f64 = 540.0;
const CANVAS_H: f64 = 174.0;
/// The dropdown rows' label column: "subpixel layout" is 86.00 px at 13 in
/// Roboto Flex's default instance (spec-page.md 3), and a pixel more leaves
/// room for the toolkit's rounding, as input.rs's does.
pub const LABEL_W: f32 = 87.0;
/// The scale chips (:632-638).
const SCALES: [(&str, f64); 5] = [
    ("100%", 1.0),
    ("125%", 1.25),
    ("150%", 1.5),
    ("175%", 1.75),
    ("200%", 2.0),
];

/// The displays page.
pub fn page(state: AppState) -> Div {
    let d = state.displays;
    let connected = move || state.connected.get();
    let older = move || {
        connected()
            && state
                .revision
                .get()
                .is_some_and(|revision| revision < REVISION)
    };
    column(Page::Displays)
        .child(section_label(first_section(Page::Displays)))
        .child(shown_when(
            div().child(ui_text(
                move || {
                    if connected() {
                        old_session(state.revision.get().unwrap_or(0))
                    } else {
                        OFFLINE.to_owned()
                    }
                },
                FONT_SIZE - 2.0,
                TEXT_FAINT,
            )),
            move || !connected() || older(),
        ))
        .child(canvas(state))
        .child(shown_when(
            div().child(small_note(move || {
                d.live
                    .with(|live| live.as_ref().and_then(displays::Outputs::docked_by))
                    .map(|docked| docked_line(&docked))
                    .unwrap_or_default()
            })),
            move || {
                d.live
                    .with(|live| live.as_ref().and_then(displays::Outputs::docked_by))
                    .is_some()
            },
        ))
        .child(switch_row(
            "snap displays",
            Setting::key(state, "minkaconf.snapDisplays", json!(true)),
            SwitchRow::new().hint(SNAP_HINT).reading(Reading::Raw),
        ))
        .child(details(state))
        .child(shown_when(
            div().child(ui_text(
                move || format!("{}{}", modes::HDR_NOTE_LEAD, d.hdr_note.get()),
                FONT_SIZE - 3.0,
                WARN_AMBER,
            )),
            move || !d.hdr_note.get().is_empty(),
        ))
        .child(shown_when(div().child(small_note(FOOTER)), connected))
}

/// The canvas and its tiles (:325-479).
fn canvas(state: AppState) -> Div {
    let d = state.displays;
    let size = signal((CANVAS_W, CANVAS_H));
    // The canvas as it is, or as it was when the tile held was grabbed.
    let shown = memo(move || match d.grab.get() {
        Some(grab) => grab.canvas,
        None => {
            let (width, height) = size.get();
            d.live.with(|live| {
                let list = live.as_ref().map_or(&[][..], |live| &live.list[..]);
                d.working
                    .with(|working| Canvas::of(list, working, width, height))
            })
        }
    });
    let names = move || {
        d.live.with(|live| {
            live.as_ref()
                .map(|live| {
                    live.list
                        .iter()
                        .filter(|output| output.resolution.is_some())
                        .map(|output| output.name.clone())
                        .collect::<Vec<String>>()
                })
                .unwrap_or_default()
        })
    };
    let any_laid = move || {
        d.live.with(|live| {
            live.as_ref()
                .is_some_and(|live| live.list.iter().any(|output| output.in_layout()))
        })
    };
    shown_when(
        div()
            .flex_none()
            .relative()
            .h(FRAME_H)
            .rounded(FRAME_RADIUS)
            .bg(color(GROUND))
            .border(1.0_f32)
            .border_color(color(LINE))
            .overflow_clip()
            .child(
                div()
                    .absolute()
                    .left(CANVAS_IN)
                    .top(CANVAS_IN)
                    .right(CANVAS_IN)
                    .bottom(CANVAS_IN)
                    .on_resized(move |width, height| {
                        size.set_if_changed((f64::from(width), f64::from(height)))
                    })
                    .child(for_each(names, String::clone, move |name| {
                        tile(state, name, shown)
                    })),
            )
            .child(
                div()
                    .absolute()
                    .right(HINT_IN)
                    .bottom(HINT_IN)
                    .whitespace_nowrap()
                    .child(mono_text(
                        move || {
                            if arrange::snap_enabled(&state.effective()) {
                                HINT_SNAP
                            } else {
                                HINT_FREE
                            }
                        },
                        FONT_SIZE - 4.0,
                        TEXT_FAINT,
                    )),
            ),
        any_laid,
    )
}

/// The tile of the output `name` (:370-465).
fn tile(state: AppState, name: String, shown: Memo<Canvas>) -> Div {
    let d = state.displays;
    let output = {
        let name = name.clone();
        move || d.live.with(|live| live.as_ref()?.find(&name).cloned())
    };
    let selected = {
        let name = name.clone();
        move || d.selected.with(|selected| *selected == name)
    };
    let laid = {
        let output = output.clone();
        move || output().is_some_and(|output| output.in_layout())
    };
    let place = {
        let (name, output) = (name.clone(), output.clone());
        move || {
            let output = output()?;
            let size = output.logical_size()?;
            let canvas = shown.get();
            let at = d
                .working
                .with(|working| working.get(&name).copied().unwrap_or_default());
            let corner = canvas.place(at);
            Some((
                corner.x as f32,
                corner.y as f32,
                (size.width * canvas.fit) as f32,
                (size.height * canvas.fit) as f32,
            ))
        }
    };
    let why = {
        let output = output.clone();
        move || {
            let output = output()?;
            if output.in_layout() {
                return None;
            }
            let all = d
                .live
                .with(|live| live.as_ref().map(|live| live.list.clone()))?;
            Some(
                match arrange::placement(&output, &all, &state.effective()) {
                    Placement::Mirror { .. } => "mirror",
                    Placement::Disabled { docked: true } => "docked",
                    _ => "disabled",
                },
            )
        }
    };
    let mode = {
        let output = output.clone();
        move || {
            output()
                .and_then(|output| output.resolution)
                .map(|mode| format!("{}x{}", mode.width, mode.height))
                .unwrap_or_default()
        }
    };
    // The mode's line gives way to the reason's on a tile too short for
    // all three.
    let mode_shown = {
        let (place, why) = (place.clone(), why.clone());
        move || {
            !(why().is_some() && place().is_some_and(|(_, _, _, height)| height < THREE_LINES_H))
        }
    };
    let (look_selected, look_laid) = (selected.clone(), laid.clone());
    let (name_selected, grab_laid) = (selected.clone(), laid.clone());
    let why_shown = why.clone();
    let (pressed, grabbed) = (name.clone(), name.clone());
    div()
        .absolute()
        .rounded(4.0_f32)
        .dyn_style(move |s| {
            let (x, y, w, h) = place().unwrap_or_default();
            let chosen = look_selected();
            let laid = look_laid();
            s.left(x)
                .top(y)
                .w(w)
                .h(h)
                .bg(color(if chosen { SURFACE_RAISED } else { SURFACE }))
                .border(if chosen { 2.0_f32 } else { 1.0_f32 })
                .border_color(color(if chosen { RED } else { LINE }))
                .opacity(if laid { 1.0_f32 } else { 0.45_f32 })
                .z_index(if chosen {
                    2
                } else if laid {
                    1
                } else {
                    0
                })
        })
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(2.0_f32)
        .whitespace_nowrap()
        .child(
            text(name.clone())
                .font_family(FONT_FAMILY)
                .text_size(FONT_SIZE - 1.0)
                .dyn_style(move |s| {
                    s.text_color(color(if name_selected() { TEXT } else { TEXT_MUTED }))
                }),
        )
        .child(shown_when(
            div().child(mono_text(mode, FONT_SIZE - 4.0, TEXT_FAINT)),
            mode_shown,
        ))
        .child(shown_when(
            div().child(ui_text(
                move || why().unwrap_or_default(),
                FONT_SIZE - 4.0,
                TEXT_FAINT,
            )),
            move || why_shown().is_some(),
        ))
        .on_pointer_down(move |_| d.selected.set_if_changed(pressed.clone()))
        .on_grab(move |g| grab(state, &grabbed, g, grab_laid(), shown))
}

/// A grab of the tile of `name` (:427-464): only a tile in the layout
/// moves (O1).
fn grab(state: AppState, name: &str, g: &GrabEvent, laid: bool, shown: Memo<Canvas>) {
    let d = state.displays;
    let held = d
        .grab
        .with_untracked(|grab| grab.as_ref().filter(|grab| grab.name == name).cloned());
    let to = |grab: &Grab| arrange::Point {
        x: grab.from.x + f64::from(g.total.x) / grab.canvas.fit,
        y: grab.from.y + f64::from(g.total.y) / grab.canvas.fit,
    };
    match g.phase {
        GrabPhase::Start => {
            if !laid {
                return;
            }
            let from = d
                .working
                .with_untracked(|working| working.get(name).copied().unwrap_or_default());
            // The canvas as the tiles are drawn on it, kept until the
            // release (D3).
            let grab = Grab {
                name: name.to_owned(),
                from,
                canvas: untrack(|| shown.get()),
            };
            let at = to(&grab);
            d.grab.set(Some(grab));
            d.working.update(|working| {
                working.insert(name.to_owned(), at);
            });
        }
        GrabPhase::Move => {
            if let Some(grab) = held {
                let at = to(&grab);
                d.working.update(|working| {
                    working.insert(name.to_owned(), at);
                });
            }
        }
        GrabPhase::End => {
            if let Some(grab) = held {
                d.grab.set(None);
                let at = d
                    .working
                    .with_untracked(|working| working.get(name).copied().unwrap_or_default());
                if arrange::moved_enough(at, grab.from) {
                    displays::commit(state, name, grab.from);
                } else {
                    d.working.update(|working| {
                        working.insert(name.to_owned(), grab.from);
                    });
                }
            }
        }
        GrabPhase::Cancel => {
            if let Some(grab) = held {
                d.grab.set(None);
                d.working.update(|working| {
                    working.insert(name.to_owned(), grab.from);
                });
            }
        }
    }
}

/// The selected output's controls (:540-788).
fn details(state: AppState) -> Div {
    let d = state.displays;
    let sel = move || d.selected_output();
    let name = move || d.selected.get_untracked();
    let title = move || {
        sel()
            .map(|output| match output.model {
                Some(model) if !model.is_empty() => format!("{}  ·  {model}", output.name),
                _ => output.name,
            })
            .unwrap_or_default()
    };
    let link = move || modes::link_line(sel().as_ref(), &state.effective());
    let link_shown = link;
    let mode = Setting::new(
        move || modes::mode_current(sel().as_ref(), &state.effective()),
        move |value| pick_mode(state, &name(), value),
    );
    let mode_options = move || {
        let output = sel();
        let settings = state.effective();
        let mut options = modes::mode_options(output.as_ref(), &settings);
        if let Some(saved) = modes::saved_mode_entry(output.as_ref(), &settings, &options) {
            options.insert(1.min(options.len()), saved);
        }
        options
    };
    let scale = Setting::new(
        move || {
            sel()
                .and_then(|output| {
                    arrange::display_setting(&state.effective(), &output.name, "scale").cloned()
                })
                .unwrap_or(json!(1.0))
        },
        move |value| {
            let name = name();
            let becomes = value.as_f64().map(Becomes::Scale);
            displays::change_pushed(
                state,
                &name,
                becomes,
                vec![Edit::key(&name, "scale", value)],
                false,
                false,
            )
        },
    );
    let mirror = Setting::new(
        move || {
            sel()
                .and_then(|output| {
                    arrange::display_setting(&state.effective(), &output.name, "mirror").cloned()
                })
                .unwrap_or(Value::Null)
        },
        move |value| {
            let name = name();
            let back = value.is_null().then_some(Becomes::Back);
            displays::change_pushed(
                state,
                &name,
                back,
                vec![Edit::key(&name, "mirror", value)],
                true,
                true,
            )
        },
    );
    let mirror_options = move || {
        let name = d.selected.get();
        d.live.with(|live| {
            arrange::mirror_options(live.as_ref().map_or(&[][..], |live| &live.list[..]), &name)
        })
    };
    let enabled = Setting::new(
        move || {
            sel()
                .and_then(|output| {
                    arrange::display_setting(&state.effective(), &output.name, "enabled").cloned()
                })
                .unwrap_or(json!(true))
        },
        move |value| {
            let name = name();
            let back = (value == Value::Bool(true)).then_some(Becomes::Back);
            displays::change_pushed(
                state,
                &name,
                back,
                vec![Edit::key(&name, "enabled", value)],
                true,
                true,
            )
        },
    );
    let hdr = Setting::new(
        move || {
            sel()
                .and_then(|output| {
                    arrange::display_setting(&state.effective(), &output.name, "hdr").cloned()
                })
                .unwrap_or(json!(false))
        },
        move |value| hdr_toggled(state, value == Value::Bool(true)),
    );
    let hdr_shown = move || modes::hdr_switch_shown(sel().as_ref(), &state.effective());
    let subpixel = Setting::new(
        move || modes::subpixel_current(sel().as_ref(), &state.effective()),
        move |value| pick_subpixel(state, &name(), value),
    );
    let kept_on = move || sel().is_some_and(|output| output.kept_on);
    let mismatch = move || {
        modes::subpixel_mismatch(sel().as_ref(), &state.effective(), d.subpixel_pending.get())
    };
    let status = move || {
        modes::subpixel_status(sel().as_ref(), &state.effective(), d.subpixel_pending.get())
            .unwrap_or_default()
    };
    shown_when(
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(8.0_f32)
            .child(ui_text(title, FONT_SIZE, TEXT))
            .child(shown_when(
                div().child(small_note(move || link().unwrap_or_default())),
                move || link_shown().is_some(),
            ))
            .child(shown_when(div().child(small_note(KEPT_ON)), kept_on))
            .child(dropdown_row(
                "mode",
                mode,
                mode_options,
                DropdownRow::new().label_width(LABEL_W),
            ))
            .child(choice_row(
                "scale",
                scale,
                SCALES.map(|(label, value)| (label, json!(value))).to_vec(),
            ))
            .child(dropdown_row(
                "mirror",
                mirror,
                mirror_options,
                DropdownRow::new().label_width(LABEL_W),
            ))
            .child(switch_row(
                "enabled",
                enabled,
                SwitchRow::new().reading(Reading::UnlessFalse),
            ))
            .child(shown_when(
                switch_row(
                    "HDR (HDR10 / PQ)",
                    hdr,
                    SwitchRow::new().hint(HDR_HINT).reading(Reading::OnlyTrue),
                ),
                hdr_shown,
            ))
            .child(dropdown_row(
                "subpixel layout",
                subpixel,
                move || modes::subpixel_options(sel().as_ref()),
                DropdownRow::new().label_width(LABEL_W),
            ))
            .child(
                div()
                    .dyn_style(move |s| {
                        s.text_color(color(if mismatch() { WARN_AMBER } else { TEXT_FAINT }))
                    })
                    .child(
                        text(status)
                            .font_family(FONT_FAMILY)
                            .text_size(FONT_SIZE - 3.0),
                    ),
            ),
        move || sel().is_some(),
    )
}

/// A mode picked for the output `name` (:622-626): a risky change.
pub(crate) fn pick_mode(state: AppState, name: &str, value: Value) -> bool {
    displays::change_pushed(
        state,
        name,
        None,
        vec![Edit::key(name, "resolution", value)],
        true,
        true,
    )
}

/// A subpixel layout picked for the output `name` (:757-761): written at
/// once, not guarded. The status line waits for the next reply before it
/// says the session tells apps something else (`subpixelRefreshPending`,
/// set before the change as the QML set it); a change that was not made
/// has no reply to wait for.
pub(crate) fn pick_subpixel(state: AppState, name: &str, value: Value) -> bool {
    let pending = state.displays.subpixel_pending;
    pending.set(true);
    let made = displays::change_pushed(
        state,
        name,
        None,
        vec![Edit::key(name, "subpixel", value)],
        false,
        false,
    );
    if !made {
        pending.set(false);
    }
    made
}

/// The HDR switch turned (:695-726): one risky change, which on turning on
/// steps the mode down to the best that fits at 10 bits when the mode the
/// output runs does not (Q1: the mode it runs, with its clock, from the
/// reply's `runningMode`, else found among its modes).
pub(crate) fn hdr_toggled(state: AppState, on: bool) -> bool {
    let d = state.displays;
    let Some(output) = untrack(|| d.selected_output()) else {
        return false;
    };
    let current = output
        .current_mode
        .clone()
        .or_else(|| modes::running_mode(&output).cloned());
    let toggle = modes::hdr_toggle(Some(&output), current.as_ref(), on);
    let patch = Edit::Patch {
        name: output.name.clone(),
        patch: toggle
            .patch
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    };
    let made = displays::change_pushed(state, &output.name, None, vec![patch], true, true);
    if made {
        match toggle.note {
            modes::Note::Set(note) => d.hdr_note.set(note),
            modes::Note::Clear => d.hdr_note.set(String::new()),
            modes::Note::Keep => {}
        }
    }
    made
}

/// The countdown of a risky change (H2): md3e's dialog laid out as its
/// alert dialog is (anti-webui-md3e modal.rs:174-218), with the seconds
/// left, a bar that drains with them ([`bar_values`]), and "keep". It has no
/// revert button (H1); Escape and a click outside do nothing, so only keep
/// or the end of the countdown closes it. Keep is not focused when it
/// opens: an Enter meant for something else must not keep a mode that may
/// have blanked the screen. It keeps one width while it counts
/// ([`DIALOG_W`]).
pub fn countdown_dialog(state: AppState) -> Show {
    let d = state.displays;
    dialog(
        move || d.counting(),
        || {},
        move || {
            let bar = wavy_progress_eased(bar_values(d), Transition::ms(1000).linear());
            div()
                .flex()
                .flex_col()
                .w(DIALOG_W)
                .p(24.0_f32)
                .child(
                    TextStyle::HEADLINE_SMALL
                        .apply(div().mb(16.0_f32).child(text(KEEP_TITLE)))
                        .dyn_style(|s| s.text_color(anti_webui_md3e::color_scheme().on_surface)),
                )
                .child(
                    TextStyle::BODY_MEDIUM
                        .apply(
                            div()
                                .mb(24.0_f32)
                                .child(text(move || reverting(d.seconds_left()))),
                        )
                        .dyn_style(|s| {
                            s.text_color(anti_webui_md3e::color_scheme().on_surface_variant)
                        }),
                )
                .child(bar.w_full().mb(24.0_f32))
                .child(
                    div().flex().flex_row().justify_end().gap(8.0_f32).child(
                        styled_button(
                            "keep",
                            ButtonStyle::filled()
                                .size(ButtonSize::ExtraSmall)
                                .font_family(MONO_FAMILY),
                        )
                        .on_click(move |_| displays::keep(state)),
                    ),
                )
        },
    )
}

/// Whether the countdown on screen undoes on trial. For the tests.
#[cfg(test)]
pub(crate) fn on_trial(state: AppState) -> bool {
    state.displays.guard.with_untracked(|guard| {
        matches!(
            guard,
            Some(displays::Guard {
                route: displays::Route::Trial(_),
                ..
            })
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrange::Point;
    use crate::arrange::tests::{FIXTURE, OUTPUTS};
    use crate::displays::tests::{armed, said};
    use crate::displays::{MODESET_REFRESH_AFTER, REFRESH_AFTER, TICK};
    use crate::drive::*;
    use crate::ipc::{Failed, MINIMUM_REVISION, Reply};
    use crate::state::Options;
    use crate::store::Store;
    use crate::store::tests::Scratch;
    use anti_webui::core::event::{Key, KeyEvent, Modifiers, NamedKey, WindowEvent};
    use anti_webui::core::geometry::RectI;
    use anti_webui::core::platform::PlatformRequest;
    use anti_webui::core::scene::{Quad, Scene};
    use std::path::PathBuf;
    use std::time::Instant;

    const SETTINGS: &str = include_str!("../fixtures/settings-displays.json");
    const MIRRORED: &str = include_str!("../fixtures/settings-mirror.json");
    const DOCKED: &str = include_str!("../fixtures/outputs-docked.json");
    const MIRROR: &str = include_str!("../fixtures/outputs-mirror.json");
    const TV4K: &str = include_str!("../fixtures/outputs-tv4k.json");

    /// The window on the displays page, over a settings file of its own,
    /// with the stand-in session.
    struct Win {
        o: Open,
        fake: FakeSession,
        path: PathBuf,
        scale: f32,
        _dir: Scratch,
    }

    /// The window over a settings file holding `settings`, connected at
    /// `revision` (offline with none), on the displays page.
    fn open(name: &str, settings: &str, revision: Option<u32>, options: Options) -> Win {
        scaled(name, settings, revision, options, 1.0)
    }

    fn scaled(
        name: &str,
        settings: &str,
        revision: Option<u32>,
        options: Options,
        scale: f64,
    ) -> Win {
        let dir = Scratch::new(name);
        let path = dir.file(settings);
        let mut o = Open::window(Store::load(&path), options, scale, 1000);
        let fake = FakeSession::install(&o);
        if let Some(revision) = revision {
            FakeSession::connect(&mut o, revision);
        }
        o.state.page.set(Page::Displays);
        o.ui.update();
        said();
        armed();
        Win {
            o,
            fake,
            path,
            scale: scale as f32,
            _dir: dir,
        }
    }

    fn reply(text: &str) -> Reply {
        Ok(serde_json::from_str(text).unwrap())
    }

    fn ok() -> Reply {
        Ok(json!({ "ok": true, "token": 1, "timeoutMs": 14000, "ignored": [] }))
    }

    impl Win {
        /// Answers every outputs.get that waits with `text`.
        fn outputs(&mut self, text: &str) {
            self.fake
                .answer_all(&mut self.o, "outputs.get", reply(text));
        }

        fn state(&self) -> AppState {
            self.o.state
        }

        fn file(&self) -> Value {
            file(&self.path)
        }

        /// The countdown's anchor.
        fn anchor(&self) -> Instant {
            self.state()
                .displays
                .guard
                .with_untracked(|guard| guard.as_ref().map(|guard| guard.anchor))
                .expect("a countdown")
        }

        /// Runs the countdown's ticks up to the `k`th.
        fn tick_to(&mut self, k: u32) {
            let anchor = self.anchor();
            let done = self.state().displays.ticks.get_untracked();
            // Half a second after each is due, which is half a second before
            // the next: the toolkit arms a timer from the real time it is
            // armed at (anti-webui-core animation.rs:102), later than the
            // tick's own time by as long as this thread was kept waiting in
            // between.
            for n in done + 1..=k {
                self.o.at(anchor + TICK * n + TICK / 2);
            }
        }

        fn select(&mut self, name: &str) {
            self.state().displays.selected.set(name.to_owned());
            self.o.ui.update();
        }

        /// A point given in logical pixels, where the window's events have it.
        fn at(&self, x: f32, y: f32) -> (f32, f32) {
            (x * self.scale, y * self.scale)
        }

        /// A drag with the primary button from (x, y) by (dx, dy), logical,
        /// through the toolkit's threshold first; `escape` ends it with
        /// Escape before the release.
        fn drag(&mut self, (x, y): (f32, f32), (dx, dy): (f32, f32), escape: bool) {
            let (px, py) = self.at(x, y);
            self.o.move_to(px, py);
            self.o.button(px, py, true);
            for step in [(5.0, 0.0), (dx, dy)] {
                let (sx, sy) = self.at(x + step.0, y + step.1);
                self.o.move_to(sx, sy);
            }
            if escape {
                self.o.ui.handle_event(WindowEvent::Key(KeyEvent {
                    key: Key::Named(NamedKey::Escape),
                    text: None,
                    modifiers: Modifiers::default(),
                    pressed: true,
                    repeat: false,
                }));
                self.o.ui.update();
            }
            let (ex, ey) = self.at(x + dx, y + dy);
            self.o.button(ex, ey, false);
        }

        fn close(&mut self) -> bool {
            self.o.ui.take_requests();
            self.o.ui.handle_event(WindowEvent::CloseRequested);
            self.o.ui.update();
            self.closed()
        }

        fn closed(&mut self) -> bool {
            self.o.ui.update();
            self.o
                .ui
                .take_requests()
                .iter()
                .any(|request| matches!(request, PlatformRequest::Close))
        }
    }

    /// The canvas's frame: the box of `line` with a corner of 10.
    fn frame_of(scene: &Scene, scale: f32) -> RectI {
        let found: Vec<RectI> = quads(scene)
            .into_iter()
            .filter(|q| q.radii == [10.0 * scale; 4] && q.border_color == color(LINE).snapped())
            .map(|q| q.rect)
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        found[0]
    }

    /// The tiles, inside the frame with a corner of 4, by their height:
    /// DP-1's 34, eDP-1's 56, the TV's 70 at scale 1.
    fn tiles(scene: &Scene, scale: f32) -> Vec<Quad> {
        let frame = frame_of(scene, scale);
        let mut all: Vec<Quad> = quads(scene)
            .into_iter()
            .filter(|q| {
                (q.radii[0] - 4.0 * scale).abs() < 0.01
                    && q.rect.x >= frame.x
                    && q.rect.y >= frame.y
                    && q.rect.right() <= frame.right()
                    && q.rect.bottom() <= frame.bottom()
            })
            .collect();
        all.sort_by_key(|q| q.rect.height);
        all
    }

    fn middle(r: RectI) -> (f32, f32) {
        (
            r.x as f32 + r.width as f32 / 2.0,
            r.y as f32 + r.height as f32 / 2.0,
        )
    }

    /// The middle of the tile of `index` (by height), logical.
    fn tile_middle(w: &mut Win, index: usize) -> (f32, f32) {
        let scene = w.o.settle();
        let (x, y) = middle(tiles(&scene, w.scale)[index].rect);
        (x / w.scale, y / w.scale)
    }

    fn positions(settings: &Value) -> Vec<(String, Value)> {
        settings["displays"]
            .as_object()
            .map(|displays| {
                displays
                    .iter()
                    .filter_map(|(name, entry)| {
                        Some((name.clone(), entry.get("position")?.clone()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn try_params(w: &Win) -> Vec<Value> {
        w.fake.sent("displays.try")
    }

    /// Whether two boxes overlap; touching edges do not.
    fn overlap(a: RectI, b: RectI) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    /// The dialog's box: md3e's surface with a corner of 28.
    fn dialog_box(scene: &Scene, scale: f32) -> RectI {
        let surface = anti_webui_md3e::color_scheme()
            .surface_container_high
            .snapped();
        let found: Vec<RectI> = quads(scene)
            .into_iter()
            .filter(|q| q.background == surface && (q.radii[0] - 28.0 * scale).abs() < 0.01)
            .map(|q| q.rect)
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        found[0]
    }

    /// The glyphs `line` is drawn with in md3e's text style `style`, alone.
    fn styled_glyphs(line: &str, style: TextStyle) -> Vec<u32> {
        use anti_webui::core::Ui;
        use anti_webui::core::geometry::{Scale, SizeI};
        let line = line.to_owned();
        let mut ui = Ui::new(move || {
            install();
            div().child(style.apply(div().child(text(line))))
        });
        ui.handle_event(WindowEvent::Resized {
            size: SizeI::new(600, 100),
            scale: Scale::ONE,
        });
        ui.update();
        ui.animate(Instant::now());
        ui.update();
        runs(&ui.paint(Instant::now()))
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.id))
            .collect()
    }

    /// Whether a run of text in md3e's `style` starts with `words`.
    fn text_starts(scene: &Scene, style: TextStyle, words: &str) -> bool {
        let wanted = styled_glyphs(words, style);
        runs(scene).iter().any(|r| {
            r.size == style.size
                && r.glyphs.len() >= wanted.len()
                && r.glyphs[..wanted.len()]
                    .iter()
                    .map(|g| g.id)
                    .eq(wanted.iter().copied())
        })
    }

    /// How full the countdown's bar is drawn: the `progress` md3e's wavy
    /// bar hands its shader (anti-webui-md3e progress.rs, `Wave`), found by
    /// the field's name in the shader's own layout.
    fn bar_drawn(scene: &Scene) -> f32 {
        use anti_webui::core::scene::Primitive;
        fn find(scene: &Scene) -> Option<f32> {
            scene.primitives.iter().find_map(|p| match p {
                Primitive::Shader(draw) if draw.paint.source().name == "wavy_progress" => {
                    let mut at = 0usize;
                    for field in draw.paint.source().fields {
                        let (align, size) = field.ty.layout();
                        at = at.next_multiple_of(align);
                        if field.name == "progress" {
                            let bytes: [u8; 4] = draw.paint.params()[at..at + 4].try_into().ok()?;
                            return Some(f32::from_ne_bytes(bytes));
                        }
                        at += size;
                    }
                    None
                }
                Primitive::Layer(layer) => find(&layer.content),
                _ => None,
            })
        }
        find(scene).expect("the countdown's bar")
    }

    #[test]
    fn the_outputs_come_from_outputs_get_or_debug_geometry_by_the_revision() {
        // Revision 6: outputs.get, once, at the first visit.
        let mut w = open("displays-six", SETTINGS, Some(REVISION), Options::default());
        assert_eq!(w.fake.methods(), ["outputs.get"]);
        assert_eq!(w.fake.sent("outputs.get"), [json!({})]);
        w.outputs(OUTPUTS);
        let live = w.state().displays.live.get_untracked().unwrap();
        assert_eq!(live.list.len(), 3);
        assert_eq!(w.state().displays.selected.get_untracked(), "DP-1");
        // Revision 5: debug.geometry.
        let w = open(
            "displays-five",
            SETTINGS,
            Some(MINIMUM_REVISION),
            Options::default(),
        );
        assert_eq!(w.fake.methods(), ["debug.geometry"]);
        assert_eq!(w.fake.sent("debug.geometry"), [Value::Null]);
        // Connected, the revision not said: nothing yet; then it is said.
        let dir = Scratch::new("displays-unsaid");
        let mut o = Open::window(
            Store::load(dir.file(SETTINGS)),
            Options::default(),
            1.0,
            1000,
        );
        let fake = FakeSession::install(&o);
        o.state.connected.set(true);
        o.state.page.set(Page::Displays);
        o.ui.update();
        assert!(fake.methods().is_empty());
        o.state.revision.set(Some(REVISION));
        o.ui.update();
        assert_eq!(fake.methods(), ["outputs.get"]);
        // Offline: nothing, and no canvas.
        let mut w = open("displays-offline", SETTINGS, None, Options::default());
        assert!(w.fake.methods().is_empty());
        let scene = w.o.settle();
        assert!(
            quads(&scene)
                .iter()
                .all(|q| q.radii != [10.0; 4] || q.border_color != color(LINE).snapped())
        );
        // Never visited: nothing.
        let dir = Scratch::new("displays-unvisited");
        let mut o = Open::window(
            Store::load(dir.file(SETTINGS)),
            Options::default(),
            1.0,
            1000,
        );
        let fake = FakeSession::install(&o);
        FakeSession::connect(&mut o, REVISION);
        assert!(fake.methods().is_empty());
    }

    #[test]
    fn a_reply_with_no_outputs_and_a_late_reply_change_nothing() {
        let mut w = open(
            "displays-bad-reply",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        w.select("HDMI-A-3");
        let before = (
            w.state().displays.live.get_untracked(),
            w.state().displays.working.get_untracked(),
        );
        for bad in [
            Ok(json!({ "nothing": 1 })),
            Err(Failed::Refused(json!("unknown method: outputs.get"))),
        ] {
            displays::refresh(w.state());
            w.fake.answer(&mut w.o, "outputs.get", bad);
            assert_eq!(
                (
                    w.state().displays.live.get_untracked(),
                    w.state().displays.working.get_untracked(),
                ),
                before
            );
            assert_eq!(w.state().displays.selected.get_untracked(), "HDMI-A-3");
        }
        // Two asked; the older answered last is dropped.
        displays::refresh(w.state());
        displays::refresh(w.state());
        w.fake.answer(&mut w.o, "outputs.get", reply(MIRROR));
        assert_eq!(w.state().displays.live.get_untracked(), before.0);
        w.fake.answer(&mut w.o, "outputs.get", reply(TV4K));
        let tv = w.state().displays.live.get_untracked().unwrap();
        assert_eq!(
            tv.find("HDMI-A-3")
                .unwrap()
                .resolution
                .as_ref()
                .unwrap()
                .width,
            3840
        );
    }

    #[test]
    fn a_geometry_file_of_either_shape_is_read_at_the_first_visit_and_each_refresh() {
        let dir = Scratch::new("displays-geometry-file");
        let geometry = dir.0.join("outputs.json");
        // A whole reply line of debug.geometry's.
        let line = json!({ "id": 1, "result": serde_json::from_str::<Value>(FIXTURE).unwrap() });
        std::fs::write(&geometry, line.to_string()).unwrap();
        let options = Options {
            geometry: Some(geometry.clone()),
            ..Options::default()
        };
        let mut w = open("displays-geometry", SETTINGS, None, options);
        let live = w.state().displays.live.get_untracked().unwrap();
        assert_eq!(live.list.len(), 3);
        assert_eq!(live.docked, None);
        assert!(w.fake.methods().is_empty());
        // outputs.get's, read again at a refresh.
        std::fs::write(&geometry, DOCKED).unwrap();
        displays::refresh(w.state());
        w.o.ui.update();
        let live = w.state().displays.live.get_untracked().unwrap();
        assert!(live.find("HDMI-A-1").is_some());
        assert!(live.docked_by().is_some());
        assert!(w.fake.methods().is_empty(), "the session is not asked");
    }

    /// The tiles where spec-page.md section 3 has them, at both scales.
    #[test]
    fn the_tiles_are_the_qmls_on_the_canvas() {
        for scale in [1.0, 1.25] {
            let mut w = scaled(
                &format!("displays-tiles-{scale}"),
                SETTINGS,
                Some(REVISION),
                Options::default(),
                scale,
            );
            w.outputs(OUTPUTS);
            let scene = w.o.settle();
            let s = scale as f32;
            let frame = frame_of(&scene, s);
            // 576 wide from the page's margin, 210 high.
            assert_eq!(frame.x, (188.0 * s).round() as i32, "{scale}");
            assert!((frame.width as f32 - 576.0 * s).abs() <= 1.0, "{frame:?}");
            assert!((frame.height as f32 - 210.0 * s).abs() <= 1.0, "{frame:?}");
            let all = tiles(&scene, s);
            assert_eq!(all.len(), 3, "{all:?}");
            let canvas = (frame.x as f32 + 18.0 * s, frame.y as f32 + 18.0 * s);
            for (q, (x, y, width, height)) in all.iter().zip([
                (207.50, 133.51, 124.99, 33.53),
                (220.00, 77.27, 99.99, 56.25),
                (207.50, 6.96, 124.99, 70.31),
            ]) {
                let want = (canvas.0 + x * s, canvas.1 + y * s, width * s, height * s);
                let got = (
                    q.rect.x as f32,
                    q.rect.y as f32,
                    q.rect.width as f32,
                    q.rect.height as f32,
                );
                for (g, w) in [got.0, got.1, got.2, got.3]
                    .iter()
                    .zip([want.0, want.1, want.2, want.3])
                {
                    assert!((g - w).abs() <= 1.5, "{scale}: {got:?} not {want:?}");
                }
            }
            // DP-1 is selected: surfaceRaised with 2 of red; the others
            // surface with 1 of line.
            assert_eq!(all[0].background, color(SURFACE_RAISED).snapped());
            assert_eq!(border(&all[0]), color(RED).snapped());
            for q in &all[1..] {
                assert_eq!(q.background, color(SURFACE).snapped());
                assert_eq!(border(q), color(LINE).snapped());
            }
            if scale == 1.0 {
                assert_eq!(all[0].border_widths, [2; 4]);
                assert_eq!(all[1].border_widths, [1; 4]);
                assert!(says(&scene, TEXT_FAINT, 9.0, HINT_SNAP));
                // The hint ends 8 in from the frame's right edge and stands
                // 8 up from its bottom (:472): its last glyph starts one
                // advance of the monospace 9 before that, and its baseline
                // is the font's descent over it.
                let wanted = mono_glyphs(HINT_SNAP, 9.0);
                let hint = placed_runs(&scene)
                    .into_iter()
                    .find(|r| r.glyphs.iter().map(|g| g.id).collect::<Vec<_>>() == wanted)
                    .expect("the hint");
                let last = hint.glyphs.last().unwrap();
                let advance = last.x - hint.glyphs[hint.glyphs.len() - 2].x;
                let right = last.x + advance;
                assert!(
                    (right - (frame.right() as f32 - 8.0)).abs() <= 1.0,
                    "{right} {frame:?}"
                );
                let under = frame.bottom() as f32 - 8.0 - last.y;
                assert!((0.5..=5.0).contains(&under), "{under}");
            }
        }
    }

    #[test]
    fn the_hint_follows_the_snap_switch_which_opens_no_dialog() {
        let mut w = open(
            "displays-snap",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        let scene = w.o.settle();
        assert!(says(&scene, TEXT_FAINT, 9.0, HINT_SNAP));
        let snap = rows_of(&scene)[0];
        let (x, y) = middle(snap);
        w.o.click(x, y);
        assert_eq!(w.file()["minkaconf"]["snapDisplays"], json!(false));
        assert!(!w.state().displays.counting());
        assert!(says(&w.o.settle(), TEXT_FAINT, 9.0, HINT_FREE));
        w.o.click(x, y);
        assert_eq!(w.file()["minkaconf"]["snapDisplays"], json!(true));
        assert!(w.fake.sent("displays.try").is_empty());
        assert_eq!(w.fake.sent("settings.apply").len(), 2);
    }

    /// The QML's worked drag: DP-1 dropped near the bottom left of eDP-1
    /// snaps flush below it and centres, to (0, 1944) (slice10/spec.md test
    /// 16), at scale 1 and 1.25; over settings with no positions, so the
    /// commit writes them, once.
    #[test]
    fn a_drag_commits_the_snapped_layout_in_one_write() {
        for scale in [1.0, 1.25] {
            let mut w = scaled(
                &format!("displays-drag-{scale}"),
                r#"{"displays": {}}"#,
                Some(REVISION),
                Options::default(),
                scale,
            );
            w.outputs(OUTPUTS);
            let dp = tile_middle(&mut w, 0);
            w.drag(dp, (6.5, 0.4), false);
            assert_eq!(w.o.writes(), 1, "{scale}");
            let written = w.file();
            assert_eq!(
                positions(&written),
                [
                    ("DP-1".to_owned(), json!({"x": 0, "y": 1944})),
                    ("HDMI-A-3".to_owned(), json!({"x": 0, "y": 0})),
                    ("eDP-1".to_owned(), json!({"x": 192, "y": 1080})),
                ],
                "{scale}"
            );
            assert_eq!(w.fake.sent("settings.apply"), [written]);
            assert!(w.fake.sent("displays.try").is_empty(), "not risky");
            assert!(!w.state().displays.counting());
            assert_eq!(
                w.state().displays.working.get_untracked()["DP-1"],
                Point { x: 0.0, y: 1944.0 }
            );
            assert!(said().is_empty());
        }
    }

    /// eDP-1 docked and disabled, where the docked fixture has it: between
    /// the TV and DP-1, clear of both on the canvas; and mirroring the TV,
    /// which puts it where the TV is, so its tile is beside the layout.
    #[test]
    fn a_tile_out_of_the_layout_is_selected_and_does_not_move() {
        let docked: Value = serde_json::from_str(DOCKED).unwrap();
        let mut disabled = docked.clone();
        disabled["outputs"]["eDP-1"]["forcedOff"] = Value::Null;
        let mut mirror = docked.clone();
        mirror["outputs"]["eDP-1"]["configured"] = json!("mirror");
        mirror["outputs"]["eDP-1"]["mirrorOf"] = json!("HDMI-A-1");
        mirror["outputs"]["eDP-1"]["forcedOff"] = Value::Null;
        for (fixture, settings, name, index) in [
            (docked, SETTINGS, "eDP-1", 1),
            (disabled, SETTINGS, "eDP-1", 1),
            (mirror, MIRRORED, "eDP-1", 1),
        ] {
            let mut w = open("displays-o1", settings, Some(REVISION), Options::default());
            w.outputs(&fixture.to_string());
            w.select("HDMI-A-3");
            w.select("");
            let before = w.state().displays.working.get_untracked();
            let at = tile_middle(&mut w, index);
            w.drag(at, (30.0, 20.0), false);
            assert_eq!(w.state().displays.selected.get_untracked(), name);
            assert_eq!(w.state().displays.working.get_untracked(), before);
            let scene = w.o.settle();
            let said = ["docked", "disabled", "mirror"]
                .into_iter()
                .filter(|word| tile_says(&scene, word))
                .collect::<Vec<_>>();
            assert_eq!(said.len(), 1, "{said:?}");
            assert_eq!(w.o.writes(), 0);
            assert!(w.fake.sent("settings.apply").is_empty());
        }
    }

    #[test]
    fn a_release_short_of_a_pixel_and_a_cancelled_drag_put_the_tile_back() {
        let mut w = open("displays-o11", SETTINGS, Some(REVISION), Options::default());
        w.outputs(OUTPUTS);
        let before = w.state().displays.working.get_untracked();
        let dp = tile_middle(&mut w, 0);
        // Out past the threshold and back to 0.05 canvas px: under a layout
        // pixel.
        w.drag(dp, (0.05, 0.0), false);
        assert_eq!(w.state().displays.working.get_untracked(), before);
        assert_eq!(w.o.writes(), 0);
        // Escape while held.
        w.drag(dp, (30.0, 30.0), true);
        assert_eq!(w.state().displays.working.get_untracked(), before);
        assert_eq!(w.state().displays.grab.get_untracked(), None);
        assert_eq!(w.o.writes(), 0);
    }

    #[test]
    fn a_commit_that_changes_no_stored_position_writes_nothing() {
        // The stored positions are the live ones: the drop snaps back to
        // where DP-1 is.
        let mut w = open("displays-o14", SETTINGS, Some(REVISION), Options::default());
        w.outputs(OUTPUTS);
        let dp = tile_middle(&mut w, 0);
        w.drag(dp, (6.5, 0.4), false);
        assert_eq!(w.o.writes(), 0);
        assert!(w.fake.sent("settings.apply").is_empty());
        // Further down, clear of every edge's pull, it does write, once.
        w.drag(dp, (0.0, 30.0), false);
        assert_eq!(w.o.writes(), 1);
    }

    /// The oscillation case of slice10/spec.md test 17, as the page commits
    /// it: back where it was, its positions those stored, so nothing is
    /// written, and the note names what was in the way.
    #[test]
    fn a_drop_sent_back_says_so() {
        let reply = json!({ "outputs": {
            "eDP-1": geometry_output(1920, 1080, 1.25, 384, 2129),
            "DP-1": geometry_output(1920, 515, 1.0, 1458, 7719),
            "HDMI-A-3": geometry_output(3840, 2160, 2.0, 0, 0),
            "HDMI-A-1": geometry_output(2560, 1440, 1.0, 6262, 2593),
        }});
        let stored = json!({ "displays": {
            "eDP-1": {"position": {"x": 384, "y": 2129}},
            "DP-1": {"position": {"x": 1458, "y": 7719}},
            "HDMI-A-3": {"position": {"x": 0, "y": 0}},
            "HDMI-A-1": {"position": {"x": 6262, "y": 2593}},
        }});
        let mut w = open(
            "displays-back",
            &stored.to_string(),
            Some(MINIMUM_REVISION),
            Options::default(),
        );
        w.fake.answer(&mut w.o, "debug.geometry", Ok(reply));
        let d = w.state().displays;
        d.working.update(|working| {
            working.insert(
                "HDMI-A-1".into(),
                Point {
                    x: 6782.75,
                    y: 681.625,
                },
            );
        });
        displays::commit(
            w.state(),
            "HDMI-A-1",
            Point {
                x: 6262.0,
                y: 2593.0,
            },
        );
        assert_eq!(w.o.writes(), 0, "the stored positions");
        let note = said();
        assert_eq!(note.len(), 1, "{note:?}");
        assert!(
            note[0].starts_with("moved back: HDMI-A-1 would overlap "),
            "{note:?}"
        );
        assert_eq!(
            d.working.get_untracked()["HDMI-A-1"],
            Point {
                x: 6262.0,
                y: 2593.0
            }
        );
    }

    fn geometry_output(width: i64, height: i64, scale: f64, x: i64, y: i64) -> Value {
        json!({
            "enabled": true,
            "resolution": {"width": width, "height": height, "refreshRate": 60, "clockKhz": null},
            "position": {"x": x, "y": y},
            "scale": scale,
            "transform": "normal",
            "availableModes": [],
        })
    }

    /// A tile out of the layout stays where the session has it when a
    /// commit moves the others: the compositor does not move an output
    /// that is off, and its saved place is not written, so that is where
    /// the reply after the commit has it (it once moved with the others,
    /// by the commit's shift, and jumped back at the reply). The frame cuts
    /// what is outside it (O2).
    #[test]
    fn a_tile_out_of_the_layout_stays_put_when_the_rest_move_and_the_frame_clips() {
        let mut off: Value = serde_json::from_str(OUTPUTS).unwrap();
        off["outputs"]["DP-1"]["enabled"] = json!(false);
        off["outputs"]["DP-1"]["configured"] = json!("disabled");
        let mut w = open(
            "displays-o2",
            r#"{"displays": {}, "minkaconf": {"snapDisplays": false}}"#,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(&off.to_string());
        let d = w.state().displays;
        let dp = Point { x: 0.0, y: 1944.0 };
        assert_eq!(d.working.get_untracked()["DP-1"], dp);
        // The TV from the top of the stack to its bottom, flush under
        // eDP-1: the layout's corner is then eDP-1's, 1080 down, and the
        // commit moves both up by that.
        d.working.update(|working| {
            working.insert("HDMI-A-3".into(), Point { x: 0.0, y: 1944.0 });
        });
        displays::commit(w.state(), "HDMI-A-3", Point { x: 0.0, y: 0.0 });
        assert_eq!(w.o.writes(), 1);
        let working = d.working.get_untracked();
        assert_eq!(working["eDP-1"], Point { x: 192.0, y: 0.0 });
        assert_eq!(working["HDMI-A-3"], Point { x: 0.0, y: 864.0 });
        assert_eq!(working["DP-1"], dp, "not moved with them");
        // The reply after it: the two where they were committed, and DP-1
        // where it was. Nothing jumps.
        let mut next = off.clone();
        next["outputs"]["eDP-1"]["position"] = json!({"x": 192, "y": 0});
        next["outputs"]["HDMI-A-3"]["position"] = json!({"x": 0, "y": 864});
        displays::refresh(w.state());
        w.outputs(&next.to_string());
        assert_eq!(d.working.get_untracked(), working);
        // The frame cuts what is outside it: every tile is clipped to it.
        let scene = w.o.settle();
        let frame = frame_of(&scene, 1.0);
        let near = |a: i32, b: i32| (a - b).abs() <= 2;
        let all = tiles(&scene, 1.0);
        assert_eq!(all.len(), 3);
        for q in all {
            let clip = q.clip.rect;
            assert!(
                near(clip.x, frame.x)
                    && near(clip.y, frame.y)
                    && near(clip.right(), frame.right())
                    && near(clip.bottom(), frame.bottom()),
                "{clip:?} is not {frame:?}"
            );
        }
    }

    /// A mirror is where its source is (the compositor keeps it there,
    /// ShojiWM state.rs:4308-4349), so its tile would lie under its
    /// source's, unseen and out of the pointer's reach, and a press on a
    /// tile is the only way to select an output. It is drawn beside the
    /// layout: clear of every other tile, inside the frame, and a press on
    /// it selects it. Nothing is written for that.
    #[test]
    fn a_mirrors_tile_is_beside_the_layout_and_takes_a_press() {
        for scale in [1.0, 1.25] {
            let mut w = scaled(
                &format!("displays-mirror-press-{scale}"),
                MIRRORED,
                Some(REVISION),
                Options::default(),
                scale,
            );
            w.outputs(MIRROR);
            let d = w.state().displays;
            // The first output in the layout is selected, not the mirror.
            assert_eq!(d.selected.get_untracked(), "eDP-1");
            // Right of the TV and eDP-1, level with the layout's top.
            assert_eq!(
                d.working.get_untracked()["DP-1"],
                Point { x: 1920.0, y: 0.0 }
            );
            let s = scale as f32;
            let scene = w.o.settle();
            // By height: the mirror (DP-1 at eDP-1's scale), eDP-1, the TV.
            // `tiles` takes only those whole inside the frame.
            let all = tiles(&scene, s);
            assert_eq!(all.len(), 3, "{scale}: {all:?}");
            let mirror = all[0].rect;
            for other in &all[1..] {
                assert!(
                    !overlap(mirror, other.rect),
                    "{scale}: {mirror:?} lies under {:?}",
                    other.rect
                );
            }
            if scale == 1.0 {
                assert!(tile_says(&scene, "mirror"));
            }
            let (x, y) = middle(mirror);
            w.o.click(x, y);
            assert_eq!(d.selected.get_untracked(), "DP-1", "{scale}");
            assert_eq!(w.o.writes(), 0);
            assert_eq!(w.fake.methods(), ["outputs.get"]);
        }
    }

    /// A reply that has a panel in the layout and docked at once (the
    /// compositor's own test snapshots say `enabled` whatever its config
    /// asked of the output, ipc-contract.md 10) is no undock, at the first
    /// reply or at a later one of a `--geometry` file read again: nothing
    /// is pushed out, written or said.
    #[test]
    fn a_panel_docked_and_in_the_layout_at_once_is_no_undock() {
        let mut both: Value = serde_json::from_str(DOCKED).unwrap();
        both["outputs"]["eDP-1"]["enabled"] = json!(true);
        // At 100 % it is 1920 by 1080 at (192, 1080): over DP-1.
        both["outputs"]["eDP-1"]["scale"] = json!(1);
        let mut w = open(
            "displays-docked-laid",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(&both.to_string());
        let live = w.state().displays.live.get_untracked().unwrap();
        let panel = live.find("eDP-1").unwrap();
        assert!(panel.in_layout());
        assert_eq!(
            arrange::placement(panel, &live.list, &w.state().effective()),
            Placement::Disabled { docked: true }
        );
        for _ in 0..2 {
            displays::refresh(w.state());
            w.outputs(&both.to_string());
        }
        assert_eq!(w.o.writes(), 0);
        assert!(said().is_empty());
        assert!(w.fake.sent("settings.apply").is_empty());
    }

    /// The glyphs `line` is drawn with in Roboto Flex at `size`, alone.
    fn ui_glyphs(line: &str, size: f32) -> Vec<u32> {
        use anti_webui::core::Ui;
        use anti_webui::core::geometry::{Scale, SizeI};
        let line = line.to_owned();
        let mut ui = Ui::new(move || {
            install();
            div().child(ui_text(line, size, TEXT))
        });
        ui.handle_event(WindowEvent::Resized {
            size: SizeI::new(600, 100),
            scale: Scale::ONE,
        });
        ui.update();
        ui.animate(Instant::now());
        ui.update();
        runs(&ui.paint(Instant::now()))
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.id))
            .collect()
    }

    /// Whether a tile's third line says `word` (Roboto Flex 9, textFaint).
    fn tile_says(scene: &Scene, word: &str) -> bool {
        let wanted = ui_glyphs(word, 9.0);
        runs(scene).iter().any(|r| {
            r.size == 9.0
                && r.color == color(TEXT_FAINT).snapped()
                && r.glyphs.iter().map(|g| g.id).collect::<Vec<_>>() == wanted
        })
    }

    #[test]
    fn a_refresh_while_a_tile_is_held_leaves_it_and_the_canvas_as_they_are() {
        let mut w = open(
            "displays-held",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        let dp = tile_middle(&mut w, 0);
        let (px, py) = w.at(dp.0, dp.1);
        w.o.move_to(px, py);
        w.o.button(px, py, true);
        w.o.move_to(px + 40.0, py + 20.0);
        let d = w.state().displays;
        let held = d.working.get_untracked()["DP-1"];
        let canvas = d.grab.get_untracked().unwrap().canvas;
        assert_ne!(held, Point { x: 0.0, y: 1944.0 });
        displays::refresh(w.state());
        w.outputs(OUTPUTS);
        assert_eq!(d.working.get_untracked()["DP-1"], held);
        assert_eq!(d.grab.get_untracked().unwrap().canvas, canvas);
        w.o.move_to(px + 41.0, py + 20.0);
        assert_eq!(d.grab.get_untracked().unwrap().canvas, canvas);
        w.o.button(px + 41.0, py + 20.0, false);
        assert_eq!(d.grab.get_untracked(), None);
    }

    /// A risky change goes on trial: the tentative displays are sent, the
    /// file is untouched, and the dialog counts from 12.
    #[test]
    fn a_mode_goes_on_trial_and_the_dialog_counts_down() {
        let mut w = open("displays-try", SETTINGS, Some(REVISION), Options::default());
        w.outputs(OUTPUTS);
        let before = stamp(&w.path);
        w.select("HDMI-A-3");
        let mode = json!({"width": 1920, "height": 1080, "refreshRate": 50});
        assert!(pick_mode(w.state(), "HDMI-A-3", mode.clone()));
        let tries = try_params(&w);
        assert_eq!(tries.len(), 1);
        assert_eq!(tries[0]["timeoutMs"], json!(14000));
        let mut want = w.file()["displays"].clone();
        want["HDMI-A-3"]["resolution"] = mode.clone();
        assert_eq!(tries[0]["displays"], want);
        assert_eq!(stamp(&w.path), before);
        assert!(on_trial(w.state()));
        assert_eq!(w.state().displays.seconds_left(), 12);
        // What the rows read is the trial's.
        assert_eq!(
            w.state().effective()["displays"]["HDMI-A-3"]["resolution"],
            mode
        );
        assert_eq!(
            w.state()
                .read(|store| store.get("displays.HDMI-A-3.resolution").cloned()),
            None
        );
        // The dialog is up: md3e's surface with a corner of 28.
        let scene = w.o.settle();
        let dialog = anti_webui_md3e::color_scheme()
            .surface_container_high
            .snapped();
        assert!(
            quads(&scene)
                .iter()
                .any(|q| q.background == dialog && q.radii == [28.0; 4]),
            "the dialog"
        );
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.tick_to(3);
        assert_eq!(w.state().displays.seconds_left(), 9);
        // Escape does not close it.
        w.o.key(NamedKey::Escape);
        assert!(w.state().displays.counting());
        // The first visit's, and the reloads 900 ms and 3000 ms on.
        assert_eq!(w.fake.sent("outputs.get").len(), 3);
    }

    #[test]
    fn keep_writes_and_applies_before_it_keeps() {
        let mut w = open(
            "displays-keep",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        let mode = json!({"width": 1920, "height": 1080, "refreshRate": 50});
        pick_mode(w.state(), "HDMI-A-3", mode.clone());
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.tick_to(5);
        let tentative = try_params(&w)[0]["displays"].clone();
        w.fake.clear();
        armed();
        displays::keep(w.state());
        w.o.ui.update();
        assert_eq!(w.fake.methods(), ["settings.apply", "displays.keep"]);
        assert_eq!(w.fake.sent("displays.keep"), [json!({})]);
        assert_eq!(w.file()["displays"], tentative);
        assert_eq!(w.fake.sent("settings.apply")[0], w.file());
        assert!(!w.state().displays.counting());
        assert!(armed().is_empty(), "no refresh after a keep");
        // The rest of the countdown does nothing.
        w.o.at(Instant::now() + TICK * 20);
        assert!(w.fake.sent("displays.undo").is_empty());
    }

    #[test]
    fn the_countdowns_end_undoes_the_trial_and_asks_twice() {
        let mut w = open(
            "displays-run-out",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        let before = stamp(&w.path);
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.tick_to(11);
        assert!(w.fake.sent("displays.undo").is_empty());
        armed();
        w.tick_to(12);
        assert_eq!(w.fake.sent("displays.undo"), [json!({})]);
        assert!(!w.state().displays.counting());
        assert!(w.fake.sent("settings.apply").is_empty());
        assert_eq!(stamp(&w.path), before);
        assert_eq!(armed(), [REFRESH_AFTER, MODESET_REFRESH_AFTER]);
        w.fake.clear();
        w.o.at(Instant::now() + TICK * 30);
        assert_eq!(w.fake.methods(), ["outputs.get", "outputs.get"]);
    }

    #[test]
    fn closing_during_a_trial_undoes_it_and_is_not_held() {
        let mut w = open(
            "displays-close",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        w.fake.answer(&mut w.o, "displays.try", ok());
        assert!(w.close(), "the window closes at once");
        assert_eq!(w.fake.sent("displays.undo"), [json!({})]);
        assert!(w.fake.sent("settings.apply").is_empty());
        // With nothing counting a close is a close.
        let mut w = open(
            "displays-close-idle",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        assert!(w.close());
        assert!(w.fake.sent("displays.undo").is_empty());
    }

    #[test]
    fn a_lost_connection_ends_the_trial_and_the_next_one_asks_again() {
        let mut w = open(
            "displays-lost",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        w.fake.lose(&mut w.o);
        assert!(!w.state().displays.counting());
        assert_eq!(
            said(),
            ["display change undone: the connection to the session was lost"]
        );
        w.fake.clear();
        w.tick_to_none();
        assert!(w.fake.methods().is_empty(), "{:?}", w.fake.methods());
        FakeSession::connect(&mut w.o, REVISION);
        assert_eq!(w.fake.methods(), ["outputs.get"]);
    }

    impl Win {
        /// Runs every timer due in the next 20 seconds.
        fn tick_to_none(&mut self) {
            self.o.at(Instant::now() + TICK * 20);
        }
    }

    #[test]
    fn a_second_change_goes_on_the_same_trial() {
        let mut w = open(
            "displays-second",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.tick_to(5);
        // A risky one: both changes, and the countdown from 12 again.
        let mirror = Edit::key("DP-1", "mirror", json!("eDP-1"));
        assert!(displays::change_pushed(
            w.state(),
            "DP-1",
            None,
            vec![mirror],
            true,
            true
        ));
        let tries = try_params(&w);
        assert_eq!(tries.len(), 2);
        assert_eq!(tries[1]["timeoutMs"], json!(14000));
        assert_eq!(
            tries[1]["displays"]["HDMI-A-3"]["resolution"]["width"],
            json!(1280)
        );
        assert_eq!(tries[1]["displays"]["DP-1"]["mirror"], json!("eDP-1"));
        assert_eq!(w.state().displays.seconds_left(), 12);
        w.fake.answer(&mut w.o, "displays.try", ok());
        // One that is not: on the same trial, the countdown going on.
        w.tick_to(5);
        let scale = Edit::key("eDP-1", "scale", json!(2.0));
        assert!(displays::change_pushed(
            w.state(),
            "eDP-1",
            None,
            vec![scale],
            false,
            false
        ));
        let tries = try_params(&w);
        assert_eq!(tries.len(), 3);
        assert_eq!(tries[2]["timeoutMs"], json!(9000));
        assert_eq!(tries[2]["displays"]["eDP-1"]["scale"], json!(2));
        assert_eq!(w.state().displays.seconds_left(), 7);
        assert_eq!(w.o.writes(), 0, "nothing written while on trial");
        // The undo at the end takes all of it.
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.tick_to(12);
        assert_eq!(w.fake.sent("displays.undo").len(), 1);
        assert_eq!(w.o.writes(), 0);
    }

    #[test]
    fn a_try_refused_is_said_and_goes_back_to_what_the_session_took() {
        let mut w = open(
            "displays-refused",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        w.fake.answer(
            &mut w.o,
            "displays.try",
            Ok(json!({ "ok": false, "error": "x" })),
        );
        assert!(!w.state().displays.counting());
        assert_eq!(said(), ["not applied: x"]);
        assert_eq!(w.o.writes(), 0);
        // A later one refused: back to the first, which was taken.
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        w.fake.answer(&mut w.o, "displays.try", ok());
        let taken = w.state().displays.tentative().unwrap();
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 720, "height": 576, "refreshRate": 50}),
        );
        w.fake
            .answer(&mut w.o, "displays.try", Err(Failed::Refused(json!("y"))));
        assert_eq!(said(), ["not applied: y"]);
        assert!(w.state().displays.counting());
        assert_eq!(w.state().displays.tentative(), Some(taken));
    }

    #[test]
    fn a_keep_that_cannot_be_saved_undoes() {
        use std::fs::Permissions;
        use std::os::unix::fs::PermissionsExt;
        let mut w = open(
            "displays-keep-unsaved",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        w.fake.answer(&mut w.o, "displays.try", ok());
        std::fs::set_permissions(&w._dir.0, Permissions::from_mode(0o500)).unwrap();
        w.fake.clear();
        displays::keep(w.state());
        std::fs::set_permissions(&w._dir.0, Permissions::from_mode(0o700)).unwrap();
        assert_eq!(w.fake.methods(), ["displays.undo"]);
        assert_eq!(said(), ["not kept: the settings could not be saved"]);
        assert!(w.state().read(|store| store.trouble()).is_some());
        assert!(!w.state().displays.counting());
    }

    #[test]
    fn a_change_of_another_setting_during_a_trial_sends_the_files_displays() {
        let mut w = open(
            "displays-other",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.fake.clear();
        w.state()
            .edit(|store| store.set("cursor.size", json!(48)))
            .unwrap();
        assert_eq!(w.fake.methods(), ["settings.apply"]);
        let applied = &w.fake.sent("settings.apply")[0];
        assert_eq!(applied["displays"], w.file()["displays"]);
        assert!(applied["displays"]["HDMI-A-3"].get("resolution").is_none());
        assert!(on_trial(w.state()));
    }

    #[test]
    fn under_no_apply_nothing_is_tried_and_the_store_counts_down() {
        let options = Options {
            no_apply: true,
            ..Options::default()
        };
        let mut w = open("displays-no-apply", SETTINGS, Some(REVISION), options);
        w.outputs(OUTPUTS);
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        assert!(w.fake.sent("displays.try").is_empty());
        assert!(w.state().displays.counting());
        assert!(!on_trial(w.state()));
        assert_eq!(
            w.file()["displays"]["HDMI-A-3"]["resolution"]["width"],
            json!(1280)
        );
    }

    /// An older session: the store's countdown, as the QML's.
    #[test]
    fn an_older_session_writes_at_the_change_and_reverts_at_the_end() {
        let mut w = open(
            "displays-old",
            SETTINGS,
            Some(MINIMUM_REVISION),
            Options::default(),
        );
        w.fake.answer(
            &mut w.o,
            "debug.geometry",
            Ok(serde_json::from_str(FIXTURE).unwrap()),
        );
        let before = w.file();
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        assert_eq!(w.o.writes(), 1);
        assert_eq!(
            w.file()["displays"]["HDMI-A-3"]["resolution"]["width"],
            json!(1280)
        );
        assert_eq!(w.fake.sent("settings.apply").len(), 1);
        assert!(w.fake.sent("displays.try").is_empty());
        assert!(w.state().displays.counting());
        // Another setting meanwhile stays; the displays go back.
        w.state()
            .edit(|store| store.set("cursor.size", json!(48)))
            .unwrap();
        w.tick_to(11);
        armed();
        w.tick_to(12);
        assert!(!w.state().displays.counting());
        assert_eq!(w.file()["displays"], before["displays"]);
        assert_eq!(w.file()["cursor"]["size"], json!(48));
        assert_eq!(w.fake.sent("settings.apply").len(), 3);
        assert_eq!(armed(), [REFRESH_AFTER, MODESET_REFRESH_AFTER]);
        // Keep: nothing more written.
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        let writes = w.o.writes();
        displays::keep(w.state());
        assert_eq!(w.o.writes(), writes);
        assert!(!w.state().displays.counting());
        assert_eq!(
            w.file()["displays"]["HDMI-A-3"]["resolution"]["width"],
            json!(1280)
        );
    }

    #[test]
    fn closing_on_an_older_session_reverts_first() {
        let mut w = open(
            "displays-old-close",
            SETTINGS,
            Some(MINIMUM_REVISION),
            Options::default(),
        );
        w.fake.answer(
            &mut w.o,
            "debug.geometry",
            Ok(serde_json::from_str(FIXTURE).unwrap()),
        );
        let before = w.file();
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        w.fake
            .answer(&mut w.o, "settings.apply", Ok(json!({ "ok": true })));
        assert!(!w.close(), "held for the revert");
        assert_eq!(w.file()["displays"], before["displays"]);
        assert_eq!(w.fake.sent("settings.apply").len(), 2);
        assert!(!w.closed());
        w.fake
            .answer(&mut w.o, "settings.apply", Ok(json!({ "ok": true })));
        assert!(w.closed(), "closed once the session answered");
        // With no answer: a second later.
        let mut w = open(
            "displays-old-close-2",
            SETTINGS,
            Some(MINIMUM_REVISION),
            Options::default(),
        );
        w.fake.answer(
            &mut w.o,
            "debug.geometry",
            Ok(serde_json::from_str(FIXTURE).unwrap()),
        );
        pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1280, "height": 720, "refreshRate": 60}),
        );
        assert!(!w.close());
        let start = Instant::now();
        w.o.at(start + displays::CLOSE_WAIT + TICK);
        assert!(w.closed());
        // Offline: at once, the revert written.
        let mut w = open("displays-offline-close", SETTINGS, None, Options::default());
        pick_mode(
            w.state(),
            "DP-1",
            json!({"width": 1920, "height": 515, "refreshRate": 60}),
        );
        assert!(w.state().displays.counting());
        assert!(w.close());
        assert!(w.file()["displays"]["DP-1"].get("resolution").is_none());
    }

    #[test]
    fn the_older_sessions_note_and_the_stale_bar() {
        // How each note starts, in Roboto Flex 11, `textFaint`.
        let old =
            |revision: u32| format!("session config {revision}: a crash during the countdown");
        let offline = "not connected to a ShojiWM session";
        assert!(old_session(5).starts_with(&old(5)));
        assert!(OFFLINE.starts_with(offline));
        for (revision, note, stale) in [
            (REVISION, false, false),
            (MINIMUM_REVISION, true, false),
            (MINIMUM_REVISION - 1, true, true),
        ] {
            let mut w = open(
                "displays-note",
                SETTINGS,
                Some(revision),
                Options::default(),
            );
            let scene = w.o.settle();
            assert_eq!(
                faint_starts(&scene, 11.0, &old(revision)),
                note,
                "{revision}"
            );
            assert!(!faint_starts(&scene, 11.0, offline), "{revision}");
            assert_eq!(w.state().stale.get(), stale, "{revision}");
        }
        // Offline: the QML's note, and not the older session's.
        let mut w = open("displays-note-offline", SETTINGS, None, Options::default());
        let scene = w.o.settle();
        assert!(faint_starts(&scene, 11.0, offline));
        assert!(!faint_starts(&scene, 11.0, "session config"));
    }

    /// H4: eDP-1 at 125 % to 100 % would overlap DP-1, and goes aside, all
    /// in one write with its scale; to 150 % it fits, and the scale alone is
    /// written. Neither is risky.
    #[test]
    fn a_scale_change_pushes_the_output_out_first() {
        let mut w = open(
            "displays-h4-scale",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        w.select("eDP-1");
        let scene = w.o.settle();
        let (all, filled) = chips(&scene);
        assert_eq!(filled, Some(1), "125 %");
        let (x, y) = middle(all[0].rect);
        w.o.click(x, y);
        assert_eq!(w.o.writes(), 1);
        let written = w.file();
        assert_eq!(written["displays"]["eDP-1"]["scale"], json!(1));
        assert_eq!(
            positions(&written),
            [
                ("DP-1".to_owned(), json!({"x": 0, "y": 1944})),
                ("HDMI-A-3".to_owned(), json!({"x": 0, "y": 0})),
                ("eDP-1".to_owned(), json!({"x": 1920, "y": 0})),
            ]
        );
        assert_eq!(said(), ["moved eDP-1 aside: it would overlap DP-1"]);
        assert!(!w.state().displays.counting());
        assert!(w.fake.sent("displays.try").is_empty());
        // 150 % on the fixture as it was: the scale alone.
        let mut w = open(
            "displays-h4-scale-2",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        w.select("eDP-1");
        let (all, _) = chips(&w.o.settle());
        let (x, y) = middle(all[2].rect);
        w.o.click(x, y);
        let written = w.file();
        assert_eq!(written["displays"]["eDP-1"]["scale"], json!(1.5));
        assert_eq!(
            written["displays"]["eDP-1"]["position"],
            json!({"x": 192, "y": 1080})
        );
        assert!(said().is_empty());
    }

    /// H4: DP-1 turned on again, by its "enabled" switch, at its saved
    /// place, over eDP-1 at 100 %, is pushed down out of it, on trial with
    /// the change; undone with it.
    #[test]
    fn an_output_turned_on_again_is_pushed_out_on_trial_with_it() {
        let mut settings: Value = serde_json::from_str(SETTINGS).unwrap();
        settings["displays"]["eDP-1"]["scale"] = json!(1);
        settings["displays"]["DP-1"]["enabled"] = json!(false);
        let mut w = open(
            "displays-h4-on",
            &settings.to_string(),
            Some(REVISION),
            Options::default(),
        );
        let mut reply: Value = serde_json::from_str(OUTPUTS).unwrap();
        reply["outputs"]["eDP-1"]["scale"] = json!(1);
        reply["outputs"]["DP-1"]["enabled"] = json!(false);
        reply["outputs"]["DP-1"]["configured"] = json!("disabled");
        w.outputs(&reply.to_string());
        w.select("DP-1");
        let before = stamp(&w.path);
        // The row's switch, which is off: snap displays, mode, scale,
        // mirror, enabled.
        let scene = w.o.settle();
        assert!(!on(&tracks(&scene)[1]), "off");
        let (x, y) = middle(rows_of(&scene)[4]);
        w.o.click(x, y);
        let tries = try_params(&w);
        assert_eq!(tries.len(), 1);
        assert_eq!(tries[0]["displays"]["DP-1"]["enabled"], json!(true));
        assert_eq!(
            tries[0]["displays"]["DP-1"]["position"],
            json!({"x": 0, "y": 2160})
        );
        assert_eq!(stamp(&w.path), before);
        assert_eq!(said(), ["moved DP-1: it would overlap eDP-1"]);
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.tick_to(12);
        assert_eq!(w.fake.sent("displays.undo").len(), 1);
        assert_eq!(stamp(&w.path), before, "its positions undone with it");
    }

    #[test]
    fn an_output_no_longer_mirroring_is_pushed_out_and_a_mirror_says_so() {
        let mut w = open(
            "displays-mirror",
            MIRRORED,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(MIRROR);
        w.select("DP-1");
        let scene = w.o.settle();
        // The tile says "mirror"; its enabled switch reads the settings: on.
        let enabled = tracks(&scene);
        assert!(on(&enabled[1]), "enabled");
        assert_eq!(
            arrange::mirror_options(
                &w.state().displays.live.get_untracked().unwrap().list,
                "DP-1"
            )
            .into_iter()
            .map(|(_, label)| label)
            .collect::<Vec<_>>(),
            ["off (extend)", "eDP-1", "HDMI-A-3"]
        );
        // DP-1 mirrors, so nothing can mirror it.
        assert_eq!(
            arrange::mirror_options(
                &w.state().displays.live.get_untracked().unwrap().list,
                "HDMI-A-3"
            )
            .into_iter()
            .map(|(_, label)| label)
            .collect::<Vec<_>>(),
            ["off (extend)", "eDP-1"]
        );
        assert!(tile_says(&scene, "mirror"));
        assert!(!tile_says(&scene, "disabled"));
        // Back to extending, through the row's menu, where "off (extend)"
        // is the one above the source shown: on trial, and over nothing at
        // (0, 1944), so nothing moves.
        w.open_menu(rows_of(&scene)[3]);
        w.o.key(NamedKey::ArrowUp);
        w.o.key(NamedKey::Enter);
        let tries = try_params(&w);
        assert_eq!(tries.len(), 1);
        assert_eq!(tries[0]["displays"]["DP-1"]["mirror"], Value::Null);
        assert_eq!(
            positions(&json!({ "displays": tries[0]["displays"] })),
            positions(&w.file())
        );
        assert!(on_trial(w.state()));
        assert!(said().is_empty());
    }

    /// The "enabled" switch, through the row itself: turning an output off
    /// is a risky change that can set a mode, so on a session of revision 6
    /// it goes on trial with the countdown, and the file is not written.
    #[test]
    fn the_enabled_switch_turned_off_goes_on_trial() {
        let mut w = open(
            "displays-enabled-off",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        assert_eq!(w.state().displays.selected.get_untracked(), "DP-1");
        let before = stamp(&w.path);
        let scene = w.o.settle();
        assert!(on(&tracks(&scene)[1]), "on, with nothing saved");
        armed();
        // snap displays, mode, scale, mirror, enabled.
        let (x, y) = middle(rows_of(&scene)[4]);
        w.o.click(x, y);
        let tries = try_params(&w);
        assert_eq!(tries.len(), 1);
        assert_eq!(tries[0]["displays"]["DP-1"]["enabled"], json!(false));
        assert_eq!(tries[0]["timeoutMs"], json!(14000));
        assert_eq!(stamp(&w.path), before, "not written");
        assert!(on_trial(w.state()));
        assert_eq!(w.state().displays.seconds_left(), 12);
        assert!(
            armed().contains(&MODESET_REFRESH_AFTER),
            "it can set a mode"
        );
        assert!(said().is_empty());
    }

    /// The mirror row through its menu: an output picked for one that
    /// extends is a risky change that can set a mode, on trial with the
    /// countdown. No position rides with it: the output leaves the layout.
    #[test]
    fn a_mirror_picked_in_the_menu_goes_on_trial() {
        let mut w = open(
            "displays-mirror-pick",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        let before = stamp(&w.path);
        let scene = w.o.settle();
        armed();
        // Down from "off (extend)" is the first other output in the layout.
        w.open_menu(rows_of(&scene)[3]);
        w.o.key(NamedKey::ArrowDown);
        w.o.key(NamedKey::Enter);
        let tries = try_params(&w);
        assert_eq!(tries.len(), 1);
        assert_eq!(tries[0]["displays"]["DP-1"]["mirror"], json!("eDP-1"));
        assert_eq!(tries[0]["timeoutMs"], json!(14000));
        assert_eq!(
            positions(&json!({ "displays": tries[0]["displays"] })),
            positions(&w.file())
        );
        assert_eq!(stamp(&w.path), before, "not written");
        assert!(on_trial(w.state()));
        assert_eq!(w.state().displays.seconds_left(), 12);
        assert!(
            armed().contains(&MODESET_REFRESH_AFTER),
            "it can set a mode"
        );
        assert!(said().is_empty());
    }

    /// The HDR switch, through the row itself, on the TV running 4K60: one
    /// risky change that steps the mode down, on trial, with its note.
    #[test]
    fn the_hdr_switch_turned_on_goes_on_trial_with_its_step_down() {
        let mut w = open(
            "displays-hdr-switch",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(TV4K);
        w.select("HDMI-A-3");
        let before = stamp(&w.path);
        let scene = w.o.settle();
        // snap displays, enabled, HDR; and the rows: snap displays, mode,
        // scale, mirror, enabled, HDR.
        let switches = tracks(&scene);
        assert_eq!(switches.len(), 3);
        assert!(!on(&switches[2]), "HDR is off");
        let (x, y) = middle(rows_of(&scene)[5]);
        w.o.click(x, y);
        let tries = try_params(&w);
        assert_eq!(tries.len(), 1);
        let tried = &tries[0]["displays"]["HDMI-A-3"];
        assert_eq!(tried["hdr"], json!(true));
        assert_eq!(
            tried["resolution"],
            json!({"width": 3840, "height": 2160, "refreshRate": 30})
        );
        assert_eq!(stamp(&w.path), before, "not written");
        assert!(on_trial(w.state()));
        assert_eq!(
            w.state().displays.hdr_note.get_untracked(),
            "3840x2160@60 needs 22.3 Gbps at 10-bit; dropped to 3840x2160@30"
        );
    }

    /// H4 pushes out only an output that comes back. One turned on while
    /// its settings still name a mirror becomes a mirror, and one no longer
    /// mirroring while they turn it off stays off (ShojiWM's
    /// minka/displays.rs, `display_entry`): neither is given a position or
    /// said to have moved, though its saved place is under another output.
    #[test]
    fn an_output_that_does_not_come_back_is_not_pushed_out() {
        // DP-1 off and a mirror by its settings; its saved place, (0, 1944),
        // is under eDP-1 at 100 %: 1920 by 1080 at (192, 1080).
        let mut settings: Value = serde_json::from_str(SETTINGS).unwrap();
        settings["displays"]["eDP-1"]["scale"] = json!(1);
        settings["displays"]["DP-1"]["enabled"] = json!(false);
        settings["displays"]["DP-1"]["mirror"] = json!("eDP-1");
        let mut reply: Value = serde_json::from_str(OUTPUTS).unwrap();
        reply["outputs"]["eDP-1"]["scale"] = json!(1);
        reply["outputs"]["DP-1"]["enabled"] = json!(false);
        reply["outputs"]["DP-1"]["configured"] = json!("disabled");
        for (key, value) in [("enabled", json!(true)), ("mirror", Value::Null)] {
            let mut w = open(
                "displays-h4-not-back",
                &settings.to_string(),
                Some(REVISION),
                Options::default(),
            );
            w.outputs(&reply.to_string());
            w.select("DP-1");
            let before = w.state().displays.working.get_untracked();
            assert!(displays::change_pushed(
                w.state(),
                "DP-1",
                Some(Becomes::Back),
                vec![Edit::key("DP-1", key, value.clone())],
                true,
                true,
            ));
            let tries = try_params(&w);
            assert_eq!(tries.len(), 1, "{key}");
            assert_eq!(tries[0]["displays"]["DP-1"][key], value, "{key}");
            // The positions on trial are the file's: none was added.
            assert_eq!(
                positions(&json!({ "displays": tries[0]["displays"] })),
                positions(&w.file()),
                "{key}"
            );
            assert!(said().is_empty(), "{key}");
            assert_eq!(w.state().displays.working.get_untracked(), before, "{key}");
        }
    }

    /// The HDR note goes with the change it was set for when that change is
    /// not kept: at the countdown's end on either way, and when the session
    /// refuses the try. What it was before the change is then the note
    /// again, so one of a change kept earlier is back.
    #[test]
    fn the_hdr_note_goes_when_its_change_is_not_kept() {
        const NOTE: &str = "3840x2160@60 needs 22.3 Gbps at 10-bit; dropped to 3840x2160@30";
        let note = |w: &Win| w.state().displays.hdr_note.get_untracked();
        let tv = |name: &str| {
            let mut w = open(name, SETTINGS, Some(REVISION), Options::default());
            w.outputs(TV4K);
            w.select("HDMI-A-3");
            w
        };
        // The countdown runs out.
        let mut w = tv("displays-hdr-run-out");
        assert!(hdr_toggled(w.state(), true));
        assert_eq!(note(&w), NOTE);
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.tick_to(12);
        assert!(!w.state().displays.counting());
        assert_eq!(note(&w), "", "undone with the change");

        // The session refuses the try.
        let mut w = tv("displays-hdr-refused");
        assert!(hdr_toggled(w.state(), true));
        assert_eq!(note(&w), NOTE);
        w.fake.answer(
            &mut w.o,
            "displays.try",
            Ok(json!({ "ok": false, "error": "x" })),
        );
        assert!(!w.state().displays.counting());
        assert_eq!(note(&w), "", "nothing was changed");

        // Kept, the note stays. HDR then turned off and that not kept: HDR
        // is on again, and so is its note.
        let mut w = tv("displays-hdr-kept");
        assert!(hdr_toggled(w.state(), true));
        w.fake.answer(&mut w.o, "displays.try", ok());
        displays::keep(w.state());
        assert_eq!(note(&w), NOTE, "kept with the change");
        assert!(hdr_toggled(w.state(), false));
        assert_eq!(note(&w), "");
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.tick_to(12);
        assert_eq!(note(&w), NOTE, "HDR is on again");

        // The same with another output selected meanwhile: the note went
        // with the selection (O9), and is not put back for that output.
        let mut w = tv("displays-hdr-kept-other");
        assert!(hdr_toggled(w.state(), true));
        w.fake.answer(&mut w.o, "displays.try", ok());
        displays::keep(w.state());
        assert!(hdr_toggled(w.state(), false));
        w.fake.answer(&mut w.o, "displays.try", ok());
        w.select("DP-1");
        w.tick_to(12);
        assert!(!w.state().displays.counting());
        assert_eq!(note(&w), "");

        // A later change of the same countdown refused: the note of the
        // change the session took, and the countdown goes on.
        let mut w = tv("displays-hdr-later-refused");
        assert!(hdr_toggled(w.state(), true));
        w.fake.answer(&mut w.o, "displays.try", ok());
        assert!(hdr_toggled(w.state(), false));
        assert_eq!(note(&w), "");
        w.fake
            .answer(&mut w.o, "displays.try", Err(Failed::Refused(json!("y"))));
        assert!(w.state().displays.counting());
        assert_eq!(note(&w), NOTE);

        // The store's way, on an older session: the same at its end.
        let mut w = open(
            "displays-hdr-old-run-out",
            SETTINGS,
            Some(MINIMUM_REVISION),
            Options::default(),
        );
        let mut older: Value = serde_json::from_str(FIXTURE).unwrap();
        older["outputs"]["HDMI-A-3"]["resolution"] =
            json!({"width": 3840, "height": 2160, "refreshRate": 60, "clockKhz": null});
        w.fake.answer(&mut w.o, "debug.geometry", Ok(older));
        w.select("HDMI-A-3");
        assert!(hdr_toggled(w.state(), true));
        assert_eq!(note(&w), NOTE);
        w.tick_to(12);
        assert!(!w.state().displays.counting());
        assert_eq!(note(&w), "");
    }

    #[test]
    fn hdr_steps_down_on_trial_and_its_note_goes_with_the_selection() {
        let mut w = open("displays-hdr", SETTINGS, Some(REVISION), Options::default());
        w.outputs(TV4K);
        w.select("HDMI-A-3");
        assert!(hdr_toggled(w.state(), true));
        let tried = &try_params(&w)[0]["displays"]["HDMI-A-3"];
        assert_eq!(tried["hdr"], json!(true));
        assert_eq!(
            tried["resolution"],
            json!({"width": 3840, "height": 2160, "refreshRate": 30})
        );
        assert_eq!(
            w.state().displays.hdr_note.get_untracked(),
            "3840x2160@60 needs 22.3 Gbps at 10-bit; dropped to 3840x2160@30"
        );
        w.fake.answer(&mut w.o, "displays.try", ok());
        // Off: the note goes.
        assert!(hdr_toggled(w.state(), false));
        assert_eq!(w.state().displays.hdr_note.get_untracked(), "");
        // On again, then another output: the note goes (O9).
        hdr_toggled(w.state(), true);
        assert_ne!(w.state().displays.hdr_note.get_untracked(), "");
        w.select("DP-1");
        assert_eq!(w.state().displays.hdr_note.get_untracked(), "");
        // The same through debug.geometry, by running_mode.
        let mut w = open(
            "displays-hdr-old",
            SETTINGS,
            Some(MINIMUM_REVISION),
            Options::default(),
        );
        let mut older: Value = serde_json::from_str(FIXTURE).unwrap();
        older["outputs"]["HDMI-A-3"]["resolution"] =
            json!({"width": 3840, "height": 2160, "refreshRate": 60, "clockKhz": null});
        w.fake.answer(&mut w.o, "debug.geometry", Ok(older));
        w.select("HDMI-A-3");
        assert!(hdr_toggled(w.state(), true));
        assert_eq!(
            w.file()["displays"]["HDMI-A-3"]["resolution"],
            json!({"width": 3840, "height": 2160, "refreshRate": 30})
        );
    }

    #[test]
    fn a_subpixel_pick_is_pending_until_the_next_reply() {
        let mut w = open(
            "displays-subpixel",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        w.select("eDP-1");
        let state = w.state();
        let d = state.displays;
        assert!(pick_subpixel(state, "eDP-1", json!("horizontal-bgr")));
        assert!(d.subpixel_pending.get_untracked(), "until the next reply");
        let mismatch = move || {
            modes::subpixel_mismatch(
                d.selected_output().as_ref(),
                &state.effective(),
                d.subpixel_pending.get_untracked(),
            )
        };
        assert!(!mismatch());
        assert_eq!(w.o.writes(), 1, "written at once, not on trial");
        displays::refresh(w.state());
        w.outputs(OUTPUTS);
        assert!(!d.subpixel_pending.get_untracked());
        assert!(mismatch(), "the session still tells apps unknown");
        // A pick that is not made waits for no reply.
        let mut w = open(
            "displays-subpixel-refused",
            "{ not settings",
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        assert!(!pick_subpixel(w.state(), "eDP-1", json!("horizontal-bgr")));
        assert!(!w.state().displays.subpixel_pending.get_untracked());
        assert!(w.fake.sent("settings.apply").is_empty());
    }

    #[test]
    fn a_docked_panel_says_so_and_comes_back_clear_of_the_rest() {
        let mut w = open(
            "displays-docked",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(DOCKED);
        let live = w.state().displays.live.get_untracked().unwrap();
        let docked = live.docked_by().unwrap();
        assert_eq!(
            docked_line(&docked),
            "docked: HDMI-A-1 is connected, so eDP-1 and eDP-2 are off whatever their \
             settings say; they come back when it is unplugged"
        );
        let scene = w.o.settle();
        assert!(note_starts(&scene, "docked: HDMI-A-1 is connected"));
        assert!(tile_says(&scene, "docked"));
        // Undocked, and eDP-1 back at 100 % over DP-1: pushed out, written once.
        let mut back: Value = serde_json::from_str(OUTPUTS).unwrap();
        back["outputs"]["eDP-1"]["scale"] = json!(1);
        displays::refresh(w.state());
        w.outputs(&back.to_string());
        assert_eq!(w.o.writes(), 1);
        assert_eq!(said(), ["moved eDP-1 aside: it would overlap DP-1"]);
        assert!(!w.state().displays.counting());
        // Undocked with nothing in the way: nothing.
        let mut w = open(
            "displays-docked-2",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(DOCKED);
        displays::refresh(w.state());
        w.outputs(OUTPUTS);
        assert_eq!(w.o.writes(), 0);
        assert!(said().is_empty());
        let scene = w.o.settle();
        assert!(!note_starts(&scene, "docked: "), "no longer docked");
        // An older session's, by the config's rule.
        let mut w = open(
            "displays-docked-old",
            SETTINGS,
            Some(MINIMUM_REVISION),
            Options::default(),
        );
        let mut older: Value = serde_json::from_str(FIXTURE).unwrap();
        let tv = older["outputs"]["HDMI-A-3"].take();
        older["outputs"].as_object_mut().unwrap().remove("HDMI-A-3");
        older["outputs"]["HDMI-A-1"] = tv;
        older["outputs"]["eDP-1"]["enabled"] = json!(false);
        w.fake.answer(&mut w.o, "debug.geometry", Ok(older));
        let live = w.state().displays.live.get_untracked().unwrap();
        assert!(live.docked_by().is_some());
        assert_eq!(
            arrange::placement(
                live.find("eDP-1").unwrap(),
                &live.list,
                &w.state().effective()
            ),
            arrange::Placement::Disabled { docked: true }
        );
    }

    /// Whether a note (Roboto Flex 10, textFaint) starts with `words`.
    fn note_starts(scene: &Scene, words: &str) -> bool {
        faint_starts(scene, 10.0, words)
    }

    /// Whether a run of Roboto Flex at `size` in `textFaint` starts with
    /// `words`.
    fn faint_starts(scene: &Scene, size: f32, words: &str) -> bool {
        let wanted = ui_glyphs(words, size);
        runs(scene).iter().any(|r| {
            r.size == size
                && r.color == color(TEXT_FAINT).snapped()
                && r.glyphs.len() >= wanted.len()
                && r.glyphs[..wanted.len()]
                    .iter()
                    .map(|g| g.id)
                    .eq(wanted.iter().copied())
        })
    }

    /// Every tile's box in the order it is painted, with the opacity it is
    /// painted at: a tile that is not opaque is a layer of its own.
    fn painted_tiles(scene: &Scene, scale: f32) -> Vec<(RectI, f32)> {
        use anti_webui::core::scene::Primitive;
        fn walk(
            scene: &Scene,
            (dx, dy): (i32, i32),
            opacity: f32,
            radius: f32,
            out: &mut Vec<(RectI, f32)>,
        ) {
            for p in &scene.primitives {
                match p {
                    Primitive::Quad(q) if (q.radii[0] - radius).abs() < 0.01 => {
                        out.push((q.rect.translate(dx, dy), opacity))
                    }
                    Primitive::Layer(l) => walk(
                        &l.content,
                        (dx + l.origin.x, dy + l.origin.y),
                        opacity * l.opacity,
                        radius,
                        out,
                    ),
                    _ => {}
                }
            }
        }
        let frame = frame_of(scene, scale);
        let mut all = Vec::new();
        walk(scene, (0, 0), 1.0, 4.0 * scale, &mut all);
        all.retain(|(r, _)| {
            r.x >= frame.x
                && r.y >= frame.y
                && r.right() <= frame.right()
                && r.bottom() <= frame.bottom()
        });
        all
    }

    /// The selected tile is painted last, the tiles in the layout before
    /// it, and those out of it first, at 45 % (:394-395).
    #[test]
    fn the_selected_tile_is_in_front_and_one_out_of_the_layout_is_faint() {
        let mut w = open("displays-z", SETTINGS, Some(REVISION), Options::default());
        w.outputs(DOCKED);
        // By height: DP-1's 34, the docked eDP-1's 56, the TV's 70.
        let heights = |w: &mut Win| -> Vec<(i32, f32)> {
            painted_tiles(&w.o.settle(), 1.0)
                .into_iter()
                .map(|(r, opacity)| (r.height, opacity))
                .collect()
        };
        let order = |painted: &[(i32, f32)]| -> Vec<&'static str> {
            painted
                .iter()
                .map(|(height, _)| match *height {
                    30..=40 => "DP-1",
                    50..=60 => "eDP-1",
                    _ => "HDMI-A-1",
                })
                .collect()
        };
        assert_eq!(w.state().displays.selected.get_untracked(), "DP-1");
        let painted = heights(&mut w);
        assert_eq!(order(&painted), ["eDP-1", "HDMI-A-1", "DP-1"]);
        let opacities: Vec<i32> = painted
            .iter()
            .map(|(_, o)| (o * 100.0).round() as i32)
            .collect();
        assert_eq!(opacities, [45, 100, 100]);
        w.select("HDMI-A-1");
        assert_eq!(order(&heights(&mut w)), ["eDP-1", "DP-1", "HDMI-A-1"]);
        // Selected, the docked panel is in front, still at 45 %.
        w.select("eDP-1");
        let painted = heights(&mut w);
        assert_eq!(order(&painted), ["DP-1", "HDMI-A-1", "eDP-1"]);
        assert_eq!((painted[2].1 * 100.0).round() as i32, 45);
    }

    /// A tile out of the layout that lies outside the others' bounds is
    /// fitted into the canvas, so it is whole inside the frame and takes a
    /// press; with none such the canvas is the QML's (`tiles_world`).
    #[test]
    fn a_tile_outside_the_layouts_bounds_is_in_view_and_selectable() {
        use crate::arrange::{parse_geometry, world};
        let mut off: Value = serde_json::from_str(OUTPUTS).unwrap();
        off["outputs"]["DP-1"]["enabled"] = json!(false);
        off["outputs"]["DP-1"]["configured"] = json!("disabled");
        let outputs = parse_geometry(&off).unwrap();
        let working = arrange::live_positions(&outputs);
        // The TV and eDP-1 end at y 1944, where the disabled DP-1 starts.
        let laid = world(&outputs, &working);
        assert_eq!((laid.y, laid.height), (0.0, 1944.0));
        let all = displays::tiles_world(&outputs, &working);
        assert_eq!(
            (all.x, all.y, all.width, all.height),
            (0.0, 0.0, 1920.0, 2459.0)
        );
        // Every output in the layout, or the tile inside the bounds: the
        // QML's world as it is.
        let whole = parse_geometry(&serde_json::from_str(OUTPUTS).unwrap()).unwrap();
        assert_eq!(
            displays::tiles_world(&whole, &working),
            world(&whole, &working)
        );
        let docked = parse_geometry(&serde_json::from_str(DOCKED).unwrap()).unwrap();
        let docked_at = arrange::live_positions(&docked);
        assert_eq!(
            displays::tiles_world(&docked, &docked_at),
            world(&docked, &docked_at)
        );
        // On the page: three tiles whole inside the frame, and a press on
        // the disabled one selects it.
        let mut w = open(
            "displays-out-of-bounds",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(&off.to_string());
        w.select("HDMI-A-3");
        let scene = w.o.settle();
        assert_eq!(tiles(&scene, 1.0).len(), 3);
        assert!(tile_says(&scene, "disabled"));
        // DP-1's tile is 34 high: no room for three lines, so its mode
        // gives way to "disabled"; eDP-1's and the TV's are still said.
        assert!(!says(&scene, TEXT_FAINT, 9.0, "1920x515"));
        assert!(says(&scene, TEXT_FAINT, 9.0, "1920x1080"));
        let (x, y) = tile_middle(&mut w, 0);
        w.o.click(x, y);
        assert_eq!(w.state().displays.selected.get_untracked(), "DP-1");
    }

    /// An output kept on although every output is turned off says so under
    /// its name (`keptOn`); no output is in the layout, so there is no
    /// canvas, as in the QML.
    #[test]
    fn an_output_kept_on_says_so() {
        let mut all_off: Value = serde_json::from_str(OUTPUTS).unwrap();
        for name in ["DP-1", "HDMI-A-3", "eDP-1"] {
            all_off["outputs"][name]["enabled"] = json!(false);
            all_off["outputs"][name]["configured"] = json!("disabled");
        }
        all_off["outputs"]["DP-1"]["keptOn"] = json!(true);
        let mut w = open(
            "displays-kept-on",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(&all_off.to_string());
        assert_eq!(w.state().displays.selected.get_untracked(), "DP-1");
        let scene = w.o.settle();
        assert!(note_starts(&scene, KEPT_ON));
        assert!(
            quads(&scene)
                .iter()
                .all(|q| q.radii != [10.0; 4] || q.border_color != color(LINE).snapped()),
            "no canvas"
        );
        w.select("eDP-1");
        assert!(!note_starts(&w.o.settle(), KEPT_ON));
    }

    /// H4 pushes out of an overlap and does nothing else: a rescale with
    /// nothing in the way writes the scale alone, also over a layout whose
    /// least x and y are not 0, which a drag's commit would move.
    #[test]
    fn a_scale_change_with_nothing_in_the_way_moves_nothing() {
        let mut settings: Value = serde_json::from_str(SETTINGS).unwrap();
        let mut reply: Value = serde_json::from_str(OUTPUTS).unwrap();
        for (name, x, y) in [
            ("DP-1", 100, 1994),
            ("HDMI-A-3", 100, 50),
            ("eDP-1", 292, 1130),
        ] {
            settings["displays"][name]["position"] = json!({"x": x, "y": y});
            reply["outputs"][name]["position"] = json!({"x": x, "y": y});
        }
        let mut w = open(
            "displays-h4-offset",
            &settings.to_string(),
            Some(REVISION),
            Options::default(),
        );
        w.outputs(&reply.to_string());
        let before = positions(&w.file());
        assert!(displays::change_pushed(
            w.state(),
            "eDP-1",
            Some(Becomes::Scale(1.5)),
            vec![Edit::key("eDP-1", "scale", json!(1.5))],
            false,
            false,
        ));
        assert_eq!(w.o.writes(), 1);
        assert_eq!(w.file()["displays"]["eDP-1"]["scale"], json!(1.5));
        assert_eq!(positions(&w.file()), before);
        assert!(said().is_empty());
        // To 100 % it would overlap DP-1: pushed aside, the layout's corner
        // brought to (0, 0) as a drag's commit brings it, and said.
        assert!(displays::change_pushed(
            w.state(),
            "eDP-1",
            Some(Becomes::Scale(1.0)),
            vec![Edit::key("eDP-1", "scale", json!(1))],
            false,
            false,
        ));
        assert_eq!(
            positions(&w.file()),
            [
                ("DP-1".to_owned(), json!({"x": 0, "y": 1944})),
                ("HDMI-A-3".to_owned(), json!({"x": 0, "y": 0})),
                ("eDP-1".to_owned(), json!({"x": 1920, "y": 0})),
            ]
        );
        assert_eq!(said(), ["moved eDP-1 aside: it would overlap DP-1"]);
    }

    /// H4 where the layout that runs is not at its saved place: with the TV
    /// that owns the saved corner unplugged, the config has eDP-1 at (0, 0)
    /// (saved (192, 1080)), and DP-1 comes back as far from its saved (0,
    /// 1944): at (-192, 864), over eDP-1 at 100 %, so it is pushed down.
    #[test]
    fn an_output_comes_back_where_the_running_layout_puts_it() {
        let mut settings: Value = serde_json::from_str(SETTINGS).unwrap();
        settings["displays"]["eDP-1"]["scale"] = json!(1);
        settings["displays"]["DP-1"]["enabled"] = json!(false);
        let mut reply: Value = serde_json::from_str(OUTPUTS).unwrap();
        reply["outputs"].as_object_mut().unwrap().remove("HDMI-A-3");
        reply["outputs"]["eDP-1"]["scale"] = json!(1);
        reply["outputs"]["eDP-1"]["position"] = json!({"x": 0, "y": 0});
        reply["outputs"]["DP-1"]["enabled"] = json!(false);
        reply["outputs"]["DP-1"]["configured"] = json!("disabled");
        let mut w = open(
            "displays-h4-anchored",
            &settings.to_string(),
            Some(REVISION),
            Options::default(),
        );
        w.outputs(&reply.to_string());
        assert!(displays::change_pushed(
            w.state(),
            "DP-1",
            Some(Becomes::Back),
            vec![Edit::key("DP-1", "enabled", json!(true))],
            true,
            true,
        ));
        let tried = &try_params(&w)[0]["displays"];
        assert_eq!(tried["DP-1"]["enabled"], json!(true));
        assert_eq!(tried["DP-1"]["position"], json!({"x": 0, "y": 1080}));
        assert_eq!(tried["eDP-1"]["position"], json!({"x": 192, "y": 0}));
        // The TV, not connected, keeps what was saved for it.
        assert_eq!(tried["HDMI-A-3"]["position"], json!({"x": 0, "y": 0}));
        assert_eq!(said(), ["moved DP-1: it would overlap eDP-1"]);
    }

    /// The mode row through its menu: Enter on the mode shown asks nothing
    /// (the kit's rows write no pick of what is picked), and the next one
    /// down goes on trial.
    #[test]
    fn the_mode_shown_picked_again_asks_nothing_and_another_goes_on_trial() {
        let mut w = open(
            "displays-mode-menu",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        let scene = w.o.settle();
        let mode = rows_of(&scene)[1];
        w.fake.clear();
        w.open_menu(mode);
        w.o.key(NamedKey::Enter);
        assert!(w.fake.methods().is_empty(), "{:?}", w.fake.methods());
        assert_eq!(w.o.writes(), 0);
        assert!(!w.state().displays.counting());
        // In a window of its own: Down from "best (auto)" is DP-1's one
        // mode.
        let mut w = open(
            "displays-mode-menu-2",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        let scene = w.o.settle();
        w.open_menu(rows_of(&scene)[1]);
        w.o.key(NamedKey::ArrowDown);
        w.o.key(NamedKey::Enter);
        let tries = try_params(&w);
        assert_eq!(tries.len(), 1);
        assert_eq!(
            tries[0]["displays"]["DP-1"]["resolution"],
            json!({"width": 1920, "height": 515, "refreshRate": 60})
        );
        assert!(on_trial(w.state()));
        assert_eq!(w.o.writes(), 0);
    }

    impl Win {
        /// Opens the menu of the dropdown row whose box is `row`, with a
        /// press on its field, and shows it.
        fn open_menu(&mut self, row: RectI) {
            let (x, y) = (
                row.right() as f32 - 120.0,
                row.y as f32 + row.height as f32 / 2.0,
            );
            self.o.click(x, y);
            let shown = self.o.popups();
            assert_eq!(shown.len(), 1, "the menu");
            self.o.place(&shown[0]);
            self.o.settle();
        }
    }

    /// O8 on the page: a saved mode that no option is has an entry of its
    /// own, which the field shows, and a pick of it asks nothing.
    #[test]
    fn a_saved_mode_no_option_is_shows_as_an_entry_of_its_own() {
        let mut settings: Value = serde_json::from_str(SETTINGS).unwrap();
        settings["displays"]["HDMI-A-3"]["resolution"] =
            json!({"width": 1920, "height": 1080, "refreshRate": 59.94});
        let mut w = open(
            "displays-o8",
            &settings.to_string(),
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        w.select("HDMI-A-3");
        let scene = w.o.settle();
        let shows = |scene: &Scene, label: &str| {
            let wanted = mono_glyphs(label, 13.0);
            runs(scene)
                .iter()
                .any(|r| r.glyphs.iter().map(|g| g.id).collect::<Vec<_>>() == wanted)
        };
        assert!(shows(&scene, "1920x1080 @ 59.94Hz   saved"));
        w.fake.clear();
        w.open_menu(rows_of(&scene)[1]);
        w.o.key(NamedKey::Enter);
        assert!(w.fake.methods().is_empty(), "{:?}", w.fake.methods());
        assert_eq!(w.o.writes(), 0);
        // With a listed mode saved the field shows that option.
        let mut w = open(
            "displays-o8-listed",
            SETTINGS,
            Some(REVISION),
            Options::default(),
        );
        w.outputs(OUTPUTS);
        w.select("HDMI-A-3");
        let scene = w.o.settle();
        assert!(shows(&scene, "best (auto)"));
        assert!(!shows(&scene, "1920x1080 @ 59.94Hz   saved"));
    }

    /// In the window's own height the page is taller than its place and
    /// scrolls: the wheel brings the footer, its last line, into view.
    #[test]
    fn the_page_scrolls_to_its_footer_in_the_windows_height() {
        let dir = Scratch::new("displays-scroll");
        let mut o = Open::window(
            Store::load(dir.file(SETTINGS)),
            Options::default(),
            1.0,
            crate::frame::HEIGHT,
        );
        let fake = FakeSession::install(&o);
        FakeSession::connect(&mut o, REVISION);
        o.state.page.set(Page::Displays);
        o.ui.update();
        fake.answer_all(&mut o, "outputs.get", reply(OUTPUTS));
        o.state.displays.selected.set("HDMI-A-3".to_owned());
        o.ui.update();
        let footer = ui_glyphs("changes apply immediately", 10.0);
        let baseline = |scene: &Scene| -> Option<f32> {
            placed_runs(scene)
                .into_iter()
                .find(|r| {
                    r.glyphs.len() >= footer.len()
                        && r.glyphs[..footer.len()]
                            .iter()
                            .map(|g| g.id)
                            .eq(footer.iter().copied())
                })
                .map(|r| r.glyphs[0].y)
        };
        let height = crate::frame::HEIGHT as f32;
        let before = baseline(&o.settle());
        assert!(before.is_none_or(|y| y > height), "{before:?}");
        for _ in 0..20 {
            o.wheel(470.0, 300.0, false);
        }
        let after = baseline(&o.settle()).expect("the footer");
        assert!(after < height - 8.0, "{after}");
    }

    /// The dialog says what it asks and how long is left, in the words of
    /// the QML's banner, and keeps its box while it counts: it was as wide
    /// as its body, 8 px less from "9s" on. At both scales.
    #[test]
    fn the_dialog_says_the_seconds_left_and_keeps_its_width() {
        let (title, body) = (TextStyle::HEADLINE_SMALL, TextStyle::BODY_MEDIUM);
        for scale in [1.0, 1.25] {
            let mut w = scaled(
                &format!("displays-dialog-words-{scale}"),
                SETTINGS,
                Some(REVISION),
                Options::default(),
                scale,
            );
            w.outputs(OUTPUTS);
            w.select("HDMI-A-3");
            assert!(pick_mode(
                w.state(),
                "HDMI-A-3",
                json!({"width": 1920, "height": 1080, "refreshRate": 50})
            ));
            w.fake.answer(&mut w.o, "displays.try", ok());
            let s = scale as f32;
            let scene = w.o.settle();
            let at_12 = dialog_box(&scene, s);
            assert!(
                (at_12.width as f32 - DIALOG_W * s).abs() <= 1.0,
                "{scale}: {at_12:?}"
            );
            if scale == 1.0 {
                assert!(text_starts(&scene, title, "keep these display settings?"));
                assert!(text_starts(
                    &scene,
                    body,
                    "reverting in 12s; closing MinkaConf reverts too"
                ));
                assert!(!text_starts(&scene, body, "reverting in 9s"));
            }
            w.tick_to(3);
            let scene = w.o.settle();
            assert_eq!(dialog_box(&scene, s), at_12, "{scale}: the same box at 9 s");
            if scale == 1.0 {
                assert!(text_starts(
                    &scene,
                    body,
                    "reverting in 9s; closing MinkaConf reverts too"
                ));
                assert!(!text_starts(&scene, body, "reverting in 12s"));
            }
        }
    }

    /// The bar drains with the time left: it is made full, and a second
    /// after each tick it is where the seconds then left put it, empty when
    /// the countdown runs out. Given the seconds left themselves it was a
    /// twelfth further at every step, and stood full through the first.
    #[test]
    fn the_dialogs_bar_drains_with_the_seconds_left() {
        let twelfths = |n: u32| n as f32 / 12.0;
        assert_eq!(bar_at(12), twelfths(11));
        assert_eq!(bar_at(1), 0.0);
        assert_eq!(bar_at(0), 0.0);
        // What the bar is given, value by value.
        let state = AppState::new(Page::Displays, Store::sample(), &Options::default());
        let d = state.displays;
        let bar = bar_values(d);
        assert_eq!(bar(), 1.0, "made full");
        assert_eq!(bar(), twelfths(11), "then where it is to be a second on");
        for (ticks, left) in [(1, 10), (3, 8), (10, 1), (11, 0), (12, 0), (0, 11)] {
            d.ticks.set(ticks);
            assert_eq!(bar(), twelfths(left), "{ticks} ticks");
        }

        // On the dialog, once each step has run its second.
        let mut w = open("displays-bar", SETTINGS, Some(REVISION), Options::default());
        w.outputs(OUTPUTS);
        assert!(pick_mode(
            w.state(),
            "HDMI-A-3",
            json!({"width": 1920, "height": 1080, "refreshRate": 50})
        ));
        w.fake.answer(&mut w.o, "displays.try", ok());
        let drawn = |w: &mut Win| bar_drawn(&w.o.settle());
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        let first = drawn(&mut w);
        assert!(near(first, twelfths(11)), "{first}");
        w.tick_to(3);
        let third = drawn(&mut w);
        assert!(near(third, twelfths(8)), "{third}");
        w.tick_to(11);
        let last = drawn(&mut w);
        assert!(near(last, 0.0), "{last}");
        assert!(w.state().displays.counting(), "a second is left");
    }

    /// The countdown's dialog is in every page's frame, over the page.
    #[test]
    fn the_dialog_shows_over_another_page_and_keep_closes_it() {
        let mut w = open("displays-dialog", SETTINGS, None, Options::default());
        pick_mode(
            w.state(),
            "DP-1",
            json!({"width": 1920, "height": 515, "refreshRate": 60}),
        );
        w.state().page.set(Page::Input);
        let scene = w.o.settle();
        let dialog = anti_webui_md3e::color_scheme()
            .surface_container_high
            .snapped();
        let boxes: Vec<RectI> = quads(&scene)
            .into_iter()
            .filter(|q| q.background == dialog && q.radii == [28.0; 4])
            .map(|q| q.rect)
            .collect();
        assert_eq!(boxes.len(), 1, "{boxes:?}");
        // Keep is the filled button in it: its middle takes the click.
        let primary = anti_webui_md3e::color_scheme().primary.snapped();
        // The lowest box of `primary` in it (the bar's line is above).
        let keep = quads(&scene)
            .into_iter()
            .filter(|q| {
                q.background == primary
                    && q.rect.x >= boxes[0].x
                    && q.rect.bottom() <= boxes[0].bottom()
                    && q.rect.height >= 20
            })
            .max_by_key(|q| q.rect.y)
            .expect("keep");
        let (x, y) = middle(keep.rect);
        w.o.click(x, y);
        assert!(!w.state().displays.counting());
        assert!(
            w.file()["displays"]["DP-1"]["resolution"].is_object(),
            "kept"
        );
    }
}
