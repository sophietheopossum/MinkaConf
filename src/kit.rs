//! The setting rows every page is made of: what the QML's
//! `modules/SettingSwitch.qml`, `SettingSlider.qml`, `OptionChips.qml` and
//! `DropdownPicker.qml` are. A row is the QML's row (its height, its
//! `surface` with a border of `line` and a radius of 8, its label and hint)
//! with an md3e control in it where the QML drew its own: a switch, a
//! slider, a row of filter chips and a dropdown field, in their compact
//! sizes.
//!
//! A row shows what its [`Setting`] reads, which for a setting of the file
//! is the store's value, and asks the setting for a change; a change that is
//! refused (a read-only store, a save that failed) leaves the control
//! showing the value it had. Values are compared as the QML's pickers
//! compare them ([`same`]): numbers by their worth, so a 1 in the file is
//! the option 1.0.
//!
//! Each row says what it does as the QML does, and what it does that the QML
//! does not. What all of them do that the QML does not: the md3e controls
//! take the keyboard's focus and answer its keys, and choosing what is
//! chosen already writes nothing (the QML wrote again, which for the
//! keyboard layout also reset the variant, InputPage.qml:171-176).
//!
//! [`sample`] is the input page with a few layouts of its own, then a row of
//! each other kind: what `--shot kit` draws and the tests drive. It is no
//! page of the window.

use crate::defaults;
use crate::pages::input::{self, LABEL_W};
use crate::pages::layout;
use crate::state::AppState;
use crate::store::{Refused, Store};
use crate::theme::*;
use crate::xkb::Xkb;
use anti_webui::prelude::*;
use anti_webui_md3e::components::{
    ChipStyle, SliderStyle, SwitchStyle, TextFieldStyle, styled_filter_chip, styled_slider,
    styled_switch, typed_dropdown_field,
};
use serde_json::{Number, Value, json};
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::time::Duration;

/// Every row's corners and border (SettingSwitch.qml:16-19,
/// SettingSlider.qml:26-29, OptionChips.qml:17-20,
/// DropdownPicker.qml:46-49).
pub(crate) const RADIUS: f32 = 8.0;
const BORDER: f32 = 1.0;
/// Where a row's label starts and its control ends: 12 from the row's edges
/// (SettingSwitch.qml:23, :47), of which the border is the first pixel, for
/// the toolkit puts what a box holds inside its border and Qt draws a border
/// inside the box.
const INSET: f32 = 12.0 - BORDER;
/// A choice row's chips end 10 from its edge, not 12 (OptionChips.qml:34).
const CHOICE_END: f32 = 10.0 - BORDER;
/// The rows' heights: a switch 42, or 54 with a hint (SettingSwitch.qml:15),
/// a slider 64 (SettingSlider.qml:25), a choice and a closed dropdown 46
/// (OptionChips.qml:16, DropdownPicker.qml:45).
const SWITCH_H: f32 = 42.0;
const SWITCH_HINT_H: f32 = 54.0;
const SLIDER_H: f32 = 64.0;
const CHOICE_H: f32 = 46.0;
const DROPDOWN_H: f32 = 46.0;
/// Between a switch's label and its hint (SettingSwitch.qml:25).
const HINT_GAP: f32 = 2.0;
/// A slider row's label and readout are 8 from its top
/// (SettingSlider.qml:41, :51), and the middle of the band that takes the
/// pointer is 45 from it (18 high, 10 from the bottom of 64,
/// SettingSlider.qml:63-66).
const SLIDER_TEXT_TOP: f32 = 8.0 - BORDER;
const BAND_MIDDLE: f32 = 45.0 - BORDER;
/// How deep the compact md3e slider is across its track (anti-webui-md3e
/// components/slider.rs:93), so it is placed with its middle on the QML's
/// band.
const SLIDER_BOX: f32 = 28.0;
/// Between a dropdown row's label, or the column its page gives the labels,
/// and its field. The QML had none: its value was text at the row's right
/// end, where the md3e field takes the rest of the row, so a page gives its
/// dropdown rows one width for their labels ([`DropdownRow::label_width`])
/// and their fields start at one x.
const FIELD_GAP: f32 = 16.0;
/// Between chips (OptionChips.qml:36).
const CHIP_GAP: f32 = 6.0;
/// How long a slider waits after the last key or wheel step before it writes
/// (`settleTimer`, SettingSlider.qml:124-128).
pub const SETTLE: Duration = Duration::from_millis(350);

/// Where a row's value comes from and where a change goes. Most are a key of
/// the settings file ([`Setting::key`]); [`Setting::stored`] reads and
/// writes the store in any other way (a path worked out when it is read,
/// several keys in one write, a change under the revert guard), and
/// [`Setting::new`] is for a value kept elsewhere (the default apps, which
/// the MIME database holds).
#[derive(Clone)]
pub struct Setting {
    /// The value now. What it reads is tracked, so a control follows it.
    get: Rc<dyn Fn() -> Value>,
    /// Asks for the value to be this, and says whether it now is.
    set: Rc<dyn Fn(Value) -> bool>,
}

impl Setting {
    /// The value at `path` in the settings, or `default` while the key is
    /// missing; a change sets that key, in one write. A null stored at
    /// `path` is the value null, as in the QML's `Settings.get`
    /// (Settings.qml:39-47).
    pub fn key(state: AppState, path: &'static str, default: Value) -> Setting {
        Setting::stored(
            state,
            move |store| store.get(path).cloned().unwrap_or_else(|| default.clone()),
            move |store, value| store.set(path, value),
        )
    }

    /// [`Setting::key`] with the key's default from `defaults.rs`, where
    /// every key of a ported page has its default.
    pub fn defaulted(state: AppState, path: &'static str) -> Setting {
        Setting::key(state, path, defaults::of(path))
    }

    /// A value `read` takes from the store and `write` changes there,
    /// through [`AppState::edit`]: what the store refuses is not made.
    pub fn stored(
        state: AppState,
        read: impl Fn(&Store) -> Value + 'static,
        write: impl Fn(&mut Store, Value) -> Result<(), Refused> + 'static,
    ) -> Setting {
        Setting {
            get: Rc::new(move || state.read(&read)),
            set: Rc::new(move |value| state.edit(|store| write(store, value)).is_ok()),
        }
    }

    /// A value kept somewhere other than the settings: `get` reads it,
    /// tracking what it reads, and `set` asks for it to change and says
    /// whether it did.
    pub fn new(
        get: impl Fn() -> Value + 'static,
        set: impl Fn(Value) -> bool + 'static,
    ) -> Setting {
        Setting {
            get: Rc::new(get),
            set: Rc::new(set),
        }
    }

    pub fn get(&self) -> Value {
        (self.get)()
    }

    /// Asks for the value to be `value`; true if it now is.
    pub fn set(&self, value: Value) -> bool {
        (self.set)(value)
    }

    /// Sets `value` unless it is the value already ([`same`]): a pick of
    /// what is picked writes nothing.
    pub(crate) fn choose(&self, value: &Value) {
        if !same(&untrack(|| self.get()), value) {
            self.set(value.clone());
        }
    }
}

/// Whether two values are the same setting, as the QML's pickers tell:
/// numbers by their worth (1 and 1.0 are one, and so are 0 and -0), text,
/// true, false and null only as themselves, lists item by item, and objects
/// key by key whatever their order. DropdownPicker.qml:25-43 compares keys
/// made that way, and OptionChips.qml:46 compares with `===`, which is the
/// same for the text and numbers its options hold.
pub fn same(a: &Value, b: &Value) -> bool {
    same_with(a, b, &|a, b| a.as_f64() == b.as_f64())
}

/// [`same`], but for how two numbers are told to be one, which `numbers`
/// says: lists and objects are gone through alike, and the rest is the
/// same only as itself. The test against the QML's own answers takes two
/// numbers a step of the last bit apart for one with it (arrange.rs,
/// `agree`).
pub fn same_with(a: &Value, b: &Value, numbers: &dyn Fn(&Number, &Number) -> bool) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => numbers(a, b),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_with(a, b, numbers))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same_with(a, b, numbers)))
        }
        _ => a == b,
    }
}

/// A value as a dropdown holds it: two are equal when they are [`same`].
#[derive(Clone, Debug)]
pub struct Json(pub Value);

impl PartialEq for Json {
    fn eq(&self, other: &Json) -> bool {
        same(&self.0, &other.0)
    }
}

/// What a dropdown says for a value that no option has
/// (DropdownPicker.qml:39-42): "—" for none, "(custom)" for an object or a
/// list, and otherwise the value itself: text as it is, true or false, and a
/// number in the shortest digits that read back as it, with no fraction when
/// it is whole, as JavaScript writes the numbers a setting holds.
pub fn unlisted(value: &Value) -> String {
    match value {
        Value::Null => "—".into(),
        Value::Object(_) | Value::Array(_) => "(custom)".into(),
        Value::String(text) => text.clone(),
        Value::Bool(on) => on.to_string(),
        Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), _, _) => i.to_string(),
            (_, Some(u), _) => u.to_string(),
            // Rust writes a float's shortest digits, and a whole one without
            // a fraction.
            (_, _, Some(f)) => f.to_string(),
            _ => n.to_string(),
        },
    }
}

/// How a switch row takes its value for on or off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reading {
    /// The value as it is: true or false, and anything else as JavaScript
    /// tests it, so 0, "" and null are off (`checked: Settings.get(..)`,
    /// InputPage.qml:110-146).
    #[default]
    Raw,
    /// On unless it is false (`!== false`: "enabled",
    /// DisplaysPage.qml:668-679, and "virtual desktops",
    /// LayoutPage.qml:84-92).
    UnlessFalse,
    /// On only when it is true (`=== true`: "HDR",
    /// DisplaysPage.qml:681-727).
    OnlyTrue,
}

impl Reading {
    pub fn on(self, value: &Value) -> bool {
        match self {
            Reading::Raw => match value {
                Value::Null => false,
                Value::Bool(on) => *on,
                Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
                Value::String(text) => !text.is_empty(),
                Value::Array(_) | Value::Object(_) => true,
            },
            Reading::UnlessFalse => *value != Value::Bool(false),
            Reading::OnlyTrue => *value == Value::Bool(true),
        }
    }
}

/// What a switch row has besides its label and its setting.
#[derive(Clone, Default)]
pub struct SwitchRow {
    hint: Option<String>,
    reading: Reading,
    disabled: Option<Rc<dyn Fn() -> bool>>,
}

impl SwitchRow {
    pub fn new() -> Self {
        Self::default()
    }

    /// A line under the label, which makes the row 54 high.
    pub fn hint(mut self, text: impl Into<String>) -> Self {
        self.hint = Some(text.into());
        self
    }

    pub fn reading(mut self, reading: Reading) -> Self {
        self.reading = reading;
        self
    }

    /// Takes no click and does not light under the pointer while `f` returns
    /// true, as the QML's `enabled: false` row (LayoutPage.qml:87). The md3e
    /// switch fades meanwhile, where the QML's looked the same either way.
    pub fn disabled_when(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.disabled = Some(Rc::new(f));
        self
    }
}

/// A row's box, `height` high, in `surface` with its border.
fn surface(height: f32) -> Div {
    div()
        .flex_none()
        .h(height)
        .rounded(RADIUS)
        .border(BORDER)
        .border_color(color(LINE))
        .bg(color(SURFACE))
}

/// A row's label: Roboto Flex at `fontSize` (13), `text`.
fn label_text(label: String) -> Text {
    ui_text(label, FONT_SIZE, TEXT)
}

/// An on and off setting (SettingSwitch.qml): the label, the hint if there
/// is one, and the md3e switch 12 from the right end. A click anywhere on
/// the row turns it over and writes once; the row lights in `surfaceRaised`
/// while the pointer is over it.
pub fn switch_row(label: impl Into<String>, setting: Setting, row: SwitchRow) -> Div {
    let SwitchRow {
        hint,
        reading,
        disabled,
    } = row;
    let off: Rc<dyn Fn() -> bool> = match disabled {
        Some(off) => off,
        None => Rc::new(|| false),
    };
    let on = {
        let setting = setting.clone();
        move || reading.on(&setting.get())
    };
    let turn = {
        let (on, setting) = (on.clone(), setting.clone());
        move || {
            setting.set(Value::Bool(!untrack(&on)));
        }
    };
    let binding = Binding::new(on, move |on: bool| {
        setting.set(Value::Bool(on));
    });
    let hovered = signal(false);
    let (lit_off, row_off, switch_off) = (off.clone(), off.clone(), off);
    let height = if hint.is_some() {
        SWITCH_HINT_H
    } else {
        SWITCH_H
    };
    surface(height)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .pl(INSET)
        .pr(INSET)
        .on_hover(move |inside| hovered.set(inside))
        .dyn_style(move |s| {
            s.bg(color(if hovered.get() && !lit_off() {
                SURFACE_RAISED
            } else {
                SURFACE
            }))
        })
        .disabled(move || row_off())
        .on_click(move |_| turn())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(HINT_GAP)
                .min_w(0.0_f32)
                .child(label_text(label.into()))
                .children(hint.map(|hint| ui_text(hint, FONT_SIZE - 3.0, TEXT_FAINT))),
        )
        .child(
            styled_switch(
                binding,
                SwitchStyle::new().disabled_when(move || switch_off()),
            )
            // The switch has turned itself over: the row is not to do it
            // again.
            .on_click(|e| e.stop_propagation()),
        )
}

/// What a slider row goes between and how it moves.
#[derive(Clone)]
pub struct SliderRow {
    range: RangeInclusive<f64>,
    wheel_step: f64,
    decimals: u32,
    centered: bool,
}

impl SliderRow {
    /// From one end of `range` to the other, a wheel step of 0.05 and 2
    /// decimals, the QML's defaults, which no page changes
    /// (SettingSlider.qml:9-16).
    pub fn new(range: RangeInclusive<f64>) -> Self {
        Self {
            range,
            wheel_step: 0.05,
            decimals: 2,
            centered: false,
        }
    }

    /// How far one step of the wheel moves it. No page changes it, as none
    /// did in the QML: for the tests of what the row does with another.
    #[cfg(test)]
    pub fn wheel_step(mut self, step: f64) -> Self {
        self.wheel_step = step;
        self
    }

    /// How many decimals a value is written and shown with. For the tests,
    /// as [`SliderRow::wheel_step`].
    #[cfg(test)]
    pub fn decimals(mut self, decimals: u32) -> Self {
        self.decimals = decimals;
        self
    }

    /// Filled from the middle, md3e's centred slider. The QML has none: its
    /// fill always starts at the left end (SettingSlider.qml:81-87). For
    /// the tests, as [`SliderRow::wheel_step`].
    #[cfg(test)]
    pub fn centered(mut self) -> Self {
        self.centered = true;
        self
    }
}

/// A number setting (SettingSlider.qml): the label, the value right of it in
/// monospace, and the md3e slider under them where the QML's band was.
///
/// It writes as the QML does. A drag writes once, when it is let go,
/// wherever it ends, and a press that does not move writes the value where
/// it was pressed. A stored value outside the range is written as the nearer
/// end, as the QML's press does. Keys and the wheel move it at once and
/// write 350 ms after the last of them; the inertia after a flick on a
/// touchpad moves nothing. What is written is the value rounded as
/// JavaScript's `Math.round(v * 100) / 100` rounds it (to `decimals`), and
/// it is written even when that is the value already. The readout shows the
/// value as it moves, as `toFixed(2)` writes it. A value from outside is
/// taken only while the slider is not held and not waiting to write.
///
/// What it does that the QML does not: a press gives its handle the
/// keyboard's focus, and the keys move it, an arrow a twentieth of the
/// range, Page Up and Page Down a quarter and Home and End to its ends
/// (anti-webui-widgets slider.rs:229-245), which on the pointer speed is 0.1
/// and 0.5; presses and the wheel act on md3e's compact box, 28 high at y 31
/// to 59 of the row, where the QML's band is 18 high at y 36 to 54
/// (SettingSlider.qml:62-68), so the wheel 1 to 5 above or below the band
/// moves the slider instead of scrolling the page; a drag the platform ends
/// by itself (Escape, the window losing the focus) puts back the value of
/// the file instead of keeping where it got to; a press while a write is
/// waiting makes one write, the drag's, where the QML wrote twice; a wheel
/// event that moves neither way changes nothing, where the QML lowered the
/// value for it.
pub fn slider_row(label: impl Into<String>, setting: Setting, row: SliderRow) -> Div {
    let SliderRow {
        range,
        wheel_step,
        decimals,
        centered,
    } = row;
    let (from, to) = (*range.start(), *range.end());
    // A value that is not a number is shown as the QML's `value` is when its
    // binding fails: 0.
    let stored = {
        let setting = setting.clone();
        move || setting.get().as_f64().unwrap_or(0.0)
    };
    let live = signal(untrack(&stored));
    let holding = signal(false);
    // The write that waits for the keys or the wheel to settle: 0 while none
    // waits, and a new number each time one is set off. The effect below
    // owns its timer, so a new one ends the last, and none outlives the row.
    let settle = signal(0u64);
    let commit: Rc<dyn Fn()> = {
        let stored = stored.clone();
        Rc::new(move || {
            settle.set(0);
            let value = rounded(live.get_untracked().clamp(from, to), decimals);
            if !setting.set(Value::from(value)) {
                // Refused: it shows what the settings hold.
                live.set(untrack(&stored));
            }
        })
    };
    {
        let commit = commit.clone();
        effect(move || {
            let armed = settle.get();
            if armed != 0 {
                let commit = commit.clone();
                set_timeout(SETTLE, move || {
                    if settle.get_untracked() == armed {
                        commit();
                    }
                });
            }
        });
    }
    let arm = move || settle.update(|n| *n = n.wrapping_add(1).max(1));
    // What the settings hold, while nothing here is under way
    // (SettingSlider.qml:20-23).
    let outside = stored.clone();
    effect(move || {
        let now = outside();
        if untrack(|| !holding.get() && settle.get() == 0) {
            live.set_if_changed(now);
        }
    });
    let binding = Binding::new(
        move || live.get().clamp(from, to) as f32,
        move |value: f32| {
            live.set(value as f64);
            // The keys; a drag writes when it is let go.
            if !holding.get_untracked() {
                arm();
            }
        },
    );
    let mut style = SliderStyle::new().range(from as f32..=to as f32);
    if centered {
        style = style.centered();
    }
    let slider = styled_slider(binding, style)
        .w_full()
        // After the slider's own: at the start it has set the value, which
        // set off a write that the drag replaces.
        .on_grab(move |g| match g.phase {
            GrabPhase::Start => {
                holding.set(true);
                settle.set(0);
                // A press where the slider is already at an end sets nothing
                // in it, so a stored value past that end is brought in here,
                // as the QML's press brings it.
                live.set_if_changed(live.get_untracked().clamp(from, to));
            }
            GrabPhase::Move => {}
            GrabPhase::End => {
                holding.set(false);
                commit();
            }
            GrabPhase::Cancel => {
                holding.set(false);
                live.set(untrack(&stored));
            }
        })
        // A step a wheel event, up for a wheel turned away; the page does
        // not scroll meanwhile (SettingSlider.qml:114-119). Inertia is taken
        // and dropped.
        .on_scroll(move |e| {
            if e.phase == ScrollPhase::Momentum {
                // The toolkit's after `Lifted { fling: true }`, or the
                // platform's: the QML gets none, and the page must not take
                // it either.
                e.stop_propagation();
                return;
            }
            if e.delta_x == 0.0 && e.delta_y == 0.0 {
                return;
            }
            e.stop_propagation();
            let step = if e.delta_y < 0.0 {
                wheel_step
            } else {
                -wheel_step
            };
            live.set((live.get_untracked() + step).clamp(from, to));
            arm();
        });
    surface(SLIDER_H)
        .relative()
        .child(
            div()
                .absolute()
                .left(INSET)
                .top(SLIDER_TEXT_TOP)
                .child(label_text(label.into())),
        )
        .child(
            div()
                .absolute()
                .right(INSET)
                .top(SLIDER_TEXT_TOP)
                .child(mono_text(
                    move || fixed(live.get(), decimals),
                    FONT_SIZE - 1.0,
                    TEXT_MUTED,
                )),
        )
        .child(
            div()
                .absolute()
                .left(INSET)
                .right(INSET)
                .top(BAND_MIDDLE - SLIDER_BOX / 2.0)
                .h(SLIDER_BOX)
                .flex()
                .items_center()
                .child(slider),
        )
}

/// One of a few values (OptionChips.qml): the label, and md3e's filter
/// chips, one for each option, 6 apart and 10 from the right end, their
/// labels in monospace. The chip of the value is chosen, and none is when no
/// option has it. A click on another writes its value; a click on the chosen
/// one writes nothing, and it stays chosen.
///
/// What it does that the QML does not: the chosen chip shows md3e's check
/// in front of its label, which makes it wider, and the chips left of it
/// move over with md3e's motion.
pub fn choice_row(
    label: impl Into<String>,
    setting: Setting,
    options: Vec<(&'static str, Value)>,
) -> Div {
    let chips: Vec<Div> = options
        .into_iter()
        .map(|(label, value)| {
            let (seen, chosen) = (setting.clone(), setting.clone());
            let shown = value.clone();
            styled_filter_chip(
                label,
                Binding::new(
                    move || same(&seen.get(), &shown),
                    move |_| chosen.choose(&value),
                ),
                ChipStyle::new().font_family(MONO_FAMILY),
            )
        })
        .collect();
    surface(CHOICE_H)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .pl(INSET)
        .pr(CHOICE_END)
        .child(label_text(label.into()))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(CHIP_GAP)
                .children(chips),
        )
}

/// What a dropdown row has besides its label, its setting and its options.
#[derive(Clone, Copy, Default)]
pub struct DropdownRow {
    label_width: Option<f32>,
    input: Option<NodeRef>,
    every_pick: bool,
}

impl DropdownRow {
    pub fn new() -> Self {
        Self::default()
    }

    /// The room for the label, at least: a page gives all its dropdown rows
    /// the width of its widest dropdown label, so their fields start at one
    /// x. A longer label pushes its field on.
    pub fn label_width(mut self, width: f32) -> Self {
        self.label_width = Some(width);
        self
    }

    /// Gives the field's input to `input`, so that it can be focused from
    /// code (`input.focus()`); Down then opens its menu.
    pub fn input_ref(mut self, input: NodeRef) -> Self {
        self.input = Some(input);
        self
    }

    /// Hands every pick to the setting, the value already chosen included,
    /// where a row writes nothing for that by default: the default apps
    /// page's rows, whose value is that of one type of several
    /// (DefaultAppsPage.qml:184), all of which a pick sets. That page
    /// writes for every pick, the application shown included (M6), or
    /// holds and says it under `--no-apply` (`pages/defaults.rs`, `pick`).
    pub fn every_pick(mut self) -> Self {
        self.every_pick = true;
        self
    }
}

/// One of a list of values that may change (DropdownPicker.qml): the label,
/// and md3e's outlined dropdown field in the rest of the row, saying in
/// monospace what the option of the value says, or [`unlisted`] for a value
/// that no option has. Its menu opens below it, as wide as it, and scrolls
/// past 280; the keys open it as a press does. `options` is read again when
/// what it reads changes, and a menu open then closes. A value chosen in it
/// is written.
///
/// In DropdownPicker.qml:56-71 the label and the value were held to the top,
/// 14 down, so that they stayed there while the row grew open. This row
/// never grows, so its label is centred, as the field is: its baseline is
/// then 27 at scale 1 and the field's text's 28, worked out from the fonts'
/// metrics and not measured.
///
/// What it does that the QML does not: the list opens over the page instead
/// of pushing the rows under it down, closes on a press outside and on
/// Escape, and only one is open at a time. While it is open it takes the
/// pointer: a press outside it only closes it, so the row under the pointer
/// does not take the press, and the wheel does nothing outside it, the page
/// included (anti-webui-core ui.rs:1144-1152, :1466-1475). The QML's list
/// stayed open, and a click elsewhere did what it does.
pub fn dropdown_row(
    label: impl Into<String>,
    setting: Setting,
    options: impl Fn() -> Vec<(Value, String)> + 'static,
    row: DropdownRow,
) -> Div {
    let seen = setting.clone();
    let every_pick = row.every_pick;
    let value = Binding::new(
        move || Json(seen.get()),
        move |Json(value): Json| {
            if every_pick {
                setting.set(value);
            } else {
                setting.choose(&value);
            }
        },
    );
    let mut style = TextFieldStyle::new().font_family(MONO_FAMILY);
    if let Some(input) = row.input {
        style = style.input_ref(input);
    }
    let field = typed_dropdown_field(
        value,
        move || {
            options()
                .into_iter()
                .map(|(value, label)| (Json(value), label))
                .collect()
        },
        |Json(value): &Json| unlisted(value),
        style,
        true,
    )
    .flex_1()
    .min_w(0.0_f32)
    .ml(FIELD_GAP)
    // Its menu takes this, where the page's own thumb is hidden.
    .scrollbar_color(scrollbar_fg());
    let mut name = div().flex_none().child(label_text(label.into()));
    if let Some(width) = row.label_width {
        name = name.min_w(width);
    }
    surface(DROPDOWN_H)
        .flex()
        .flex_row()
        .items_center()
        .pl(INSET)
        .pr(INSET)
        .child(name)
        .child(field)
}

/// A note among the rows: Roboto Flex at 11, `textMuted`, wrapping at the
/// page's width (InputPage.qml:187-194, CursorPage.qml:93-102,
/// LayoutPage.qml:64-71, :94-101, DefaultAppsPage.qml:160-167).
pub fn note(source: impl IntoTextSource) -> Text {
    ui_text(source, FONT_SIZE - 2.0, TEXT_MUTED)
}

/// Small print: Roboto Flex at 10, `textFaint` (DisplaysPage.qml:556-577,
/// :767-809). The monospace small print is `theme::caption`.
pub fn small_note(source: impl IntoTextSource) -> Text {
    ui_text(source, FONT_SIZE - 3.0, TEXT_FAINT)
}

/// The room before a section after the first: 8, with the page's spacing on
/// both sides (`Item { width: 1; height: 8 }`, InputPage.qml:118, :157).
pub fn section_break() -> Div {
    div().flex_none().h(8.0_f32)
}

/// `view`, there only while `when` says so: a row or a note that is not
/// shown takes no room, as in a QML `Column` (DisplaysPage.qml:540-543,
/// :689-691).
pub fn shown_when(view: Div, when: impl Fn() -> bool + 'static) -> Div {
    view.dyn_style(move |s| if when() { s } else { s.hidden() })
}

/// JavaScript's `Math.round(value * 10^decimals) / 10^decimals`: to the
/// nearest, and a half up, so -0.125 is -0.12 where Rust's `round` gives
/// -0.13.
pub fn rounded(value: f64, decimals: u32) -> f64 {
    let scale = 10f64.powi(decimals as i32);
    let x = value * scale;
    let r = x.round();
    // `round` takes a half away from zero; the subtraction is exact.
    let n = if x - r == 0.5 { r + 1.0 } else { r };
    n / scale
}

/// `Math.round(value)` as a whole number ([`rounded`] to no decimals): the
/// number a template prints, and a position in whole pixels.
pub fn whole(value: f64) -> i64 {
    rounded(value, 0) as i64
}

/// JavaScript's `value.toFixed(decimals)`: the digits of the value's exact
/// worth, a half rounded up, and a minus for every value below 0, so -0.001
/// is "-0.00" and -0 is "0.00". Rust's `{:.2}` takes a half to the even
/// digit instead: 0.125 is "0.12" there and "0.13" here.
pub fn fixed(value: f64, decimals: u32) -> String {
    let decimals = decimals as usize;
    // Every digit of a double's worth: there are never more than 1074 after
    // the point.
    let exact = format!("{:.1100}", value.abs());
    let (whole, fraction) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut digits: Vec<u8> = whole
        .bytes()
        .chain(fraction.bytes().take(decimals))
        .map(|b| b - b'0')
        .collect();
    if fraction
        .as_bytes()
        .get(decimals)
        .is_some_and(|b| *b >= b'5')
    {
        let mut at = digits.len();
        loop {
            if at == 0 {
                digits.insert(0, 1);
                break;
            }
            at -= 1;
            if digits[at] == 9 {
                digits[at] = 0;
            } else {
                digits[at] += 1;
                break;
            }
        }
    }
    let point = digits.len() - decimals;
    let text = |part: &[u8]| part.iter().map(|d| (b'0' + d) as char).collect::<String>();
    let sign = if value < 0.0 { "-" } else { "" };
    if decimals == 0 {
        format!("{sign}{}", text(&digits))
    } else {
        format!(
            "{sign}{}.{}",
            text(&digits[..point]),
            text(&digits[point..])
        )
    }
}

/// Layouts and variants for the sample, each a code and a description, as
/// evdev.lst has them (`xkb.rs` labels them as the QML does and sorts them).
/// The input page reads all of them from evdev.lst. The layouts are 27 of
/// its 99, the 13 before English (UK) in the QML's order and the 13 after it
/// (evdev.lst of xkeyboard-config, 28/11/2026), so that the menu has to
/// scroll to show the layout the sample's settings choose. The variants are
/// two of English (UK)'s.
const SAMPLE_LAYOUTS: [(&str, &str); 27] = [
    ("hr", "Croatian"),
    ("cz", "Czech"),
    ("dk", "Danish"),
    ("af", "Dari"),
    ("mv", "Dhivehi"),
    ("nl", "Dutch"),
    ("bt", "Dzongkha"),
    ("au", "English (Australia)"),
    ("cm", "English (Cameroon)"),
    ("gh", "English (Ghana)"),
    ("nz", "English (New Zealand)"),
    ("ng", "English (Nigeria)"),
    ("za", "English (South Africa)"),
    ("gb", "English (UK)"),
    ("us", "English (US)"),
    ("epo", "Esperanto"),
    ("ee", "Estonian"),
    ("fo", "Faroese"),
    ("ph", "Filipino"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("ca", "French (Canada)"),
    ("cd", "French (Democratic Republic of the Congo)"),
    ("tg", "French (Togo)"),
    ("ge", "Georgian"),
    ("de", "German"),
    ("at", "German (Austria)"),
];
const SAMPLE_VARIANTS: [(&str, &str, &str); 2] = [
    ("gb", "extd", "English (UK, extended, Windows)"),
    ("gb", "intl", "English (UK, intl., with dead keys)"),
];

/// The sample's layouts and variants.
fn sample_xkb() -> Xkb {
    Xkb::new(SAMPLE_LAYOUTS, SAMPLE_VARIANTS)
}

/// The options of a picker, label to value.
#[cfg(test)]
fn options<const N: usize>(list: [(&'static str, Value); N]) -> Vec<(&'static str, Value)> {
    list.into()
}

/// The input page (`pages/input.rs`) over a few layouts and variants of its
/// own, then a row of each other kind: a switch that is disabled, a choice
/// of numbers, and a dropdown whose value no option has. It reads and
/// writes the settings the window was given, as a page does; it is drawn
/// only by `--shot kit` and `--shot kit-open` and built only there and in
/// the tests. `layout_input`, if given, gets the input of the layout field,
/// which `--shot kit-open` focuses to open its menu.
pub fn sample(state: AppState, layout_input: Option<NodeRef>) -> Div {
    let labels = DropdownRow::new().label_width(LABEL_W);
    input::page_with(state, std::rc::Rc::new(sample_xkb()), layout_input)
        .child(section_break())
        .child(section_label("more rows"))
        // The layout page's, as it is while the settings have no `input`
        // (LayoutPage.qml:87).
        .child(layout::desktops_row(state, || true))
        .child(choice_row(
            "cursor size",
            Setting::key(state, "cursor.size", json!(24)),
            crate::pages::cursor::size_options(),
        ))
        .child(dropdown_row(
            "mode",
            Setting::key(state, "displays.HDMI-A-3.resolution", json!("best")),
            || {
                vec![
                    (json!("best"), "best (auto)".to_owned()),
                    (
                        json!({"width": 1920, "height": 1080, "refreshRate": 60}),
                        "1920x1080 @ 60Hz".to_owned(),
                    ),
                    (
                        json!({"width": 1280, "height": 720, "refreshRate": 60}),
                        "1280x720 @ 60Hz".to_owned(),
                    ),
                ]
            },
            labels,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::*;
    use crate::pages;
    use crate::state::{Options, Page};
    use crate::store::tests::Scratch;
    use anti_webui::core::Ui;
    use anti_webui::core::event::{NamedKey, WindowEvent};
    use anti_webui::core::geometry::{PointF, RectI, Scale, SizeI};
    use anti_webui::core::scene::{GlyphRun, Primitive, Quad, Scene};
    use std::cell::{Cell, RefCell};
    use std::time::Instant;

    fn natural(state: AppState) -> Div {
        switch_row(
            "natural scrolling (mouse)",
            Setting::key(state, "input.naturalScroll", json!(false)),
            SwitchRow::new().hint("scroll content, not the viewport"),
        )
    }

    #[test]
    fn a_click_on_a_switch_row_writes_the_turned_value_once() {
        let mut o = Open::row(Store::sample(), natural);
        assert!(!switch_on(&o.settle()));
        // On the label.
        o.click(60.0, 20.0);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("input.naturalScroll"), Some(json!(true)));
        assert!(switch_on(&o.settle()));
        // On the switch, 12 from the row's right end.
        o.click(W - 12.0 - 20.0, 27.0);
        assert_eq!(o.writes(), 2);
        assert_eq!(o.stored("input.naturalScroll"), Some(json!(false)));
        // Between the label and the switch.
        o.click(W / 2.0, 27.0);
        assert_eq!(o.writes(), 3);
        assert_eq!(o.stored("input.naturalScroll"), Some(json!(true)));
        // Outside the row is not on it.
        o.click(60.0, 54.0 + 4.0);
        assert_eq!(o.writes(), 3);
    }

    #[test]
    fn a_switch_row_lights_under_the_pointer_unless_it_is_disabled() {
        let flag = signal(false);
        let mut o = Open::row(Store::sample(), move |state| {
            switch_row(
                "virtual desktops",
                Setting::key(state, "workspaces.enabled", json!(true)),
                SwitchRow::new()
                    .reading(Reading::UnlessFalse)
                    .disabled_when(move || flag.get()),
            )
        });
        assert_eq!(of(&o.settle(), SURFACE).len(), 1);
        o.move_to(60.0, 20.0);
        let scene = o.settle();
        assert_eq!(of(&scene, SURFACE_RAISED), [RectI::new(0, 0, W as i32, 42)]);
        flag.set(true);
        o.ui.update();
        let scene = o.settle();
        assert!(of(&scene, SURFACE_RAISED).is_empty());
        assert_eq!(of(&scene, SURFACE), [RectI::new(0, 0, W as i32, 42)]);
    }

    #[test]
    fn a_click_on_a_disabled_row_writes_nothing() {
        let mut o = Open::row(Store::sample(), |state| {
            switch_row(
                "virtual desktops",
                Setting::key(state, "workspaces.enabled", json!(true)),
                SwitchRow::new()
                    .reading(Reading::UnlessFalse)
                    .disabled_when(|| true),
            )
        });
        // In md3e's disabled colours, which are neither of the two.
        let before = track(&o.settle());
        let scheme = anti_webui_md3e::color_scheme();
        assert_ne!(before.background, scheme.primary.snapped(), "not on's");
        assert_ne!(before.background, color(LINE).snapped(), "not off's");
        for x in [60.0, W / 2.0, W - 12.0 - 20.0] {
            o.click(x, 21.0);
        }
        o.key(NamedKey::Tab);
        o.key(NamedKey::Space);
        assert_eq!(o.writes(), 0);
        assert_eq!(o.stored("workspaces.enabled"), None);
        assert_eq!(track(&o.settle()), before);
    }

    #[test]
    fn a_switch_reads_its_value_in_three_ways() {
        for (value, raw, unless_false, only_true) in [
            (json!(true), true, true, true),
            (json!(false), false, false, false),
            (Value::Null, false, true, false),
            (json!(0), false, true, false),
            (json!(1), true, true, false),
            (json!(""), false, true, false),
            (json!("no"), true, true, false),
            (json!({}), true, true, false),
        ] {
            assert_eq!(Reading::Raw.on(&value), raw, "{value}");
            assert_eq!(Reading::UnlessFalse.on(&value), unless_false, "{value}");
            assert_eq!(Reading::OnlyTrue.on(&value), only_true, "{value}");
        }
    }

    /// A click writes the opposite of what the row reads: a key missing
    /// under `UnlessFalse` is on, so it writes false (LayoutPage.qml:84-92).
    #[test]
    fn a_click_writes_the_opposite_of_the_reading() {
        let mut o = Open::row(Store::sample(), |state| {
            switch_row(
                "virtual desktops",
                Setting::key(state, "test.missing", Value::Null),
                SwitchRow::new().reading(Reading::UnlessFalse),
            )
        });
        assert!(switch_on(&o.settle()));
        o.click(60.0, 21.0);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("test.missing"), Some(json!(false)));
    }

    fn pointer_speed(state: AppState) -> Div {
        slider_row(
            "pointer speed",
            Setting::key(state, "input.pointerAccel", json!(0.4)),
            SliderRow::new(-1.0..=1.0),
        )
    }

    /// Where the md3e slider of a row of [`W`] at the top left takes the
    /// pointer across for a fraction `t` of its range (`drive::slider_at`).
    fn slider_x(t: f32) -> f32 {
        slider_at(RectI::new(0, 0, W as i32, 64), t).0
    }

    #[test]
    fn a_drag_writes_once_when_it_is_let_go_and_writes_the_rounded_value() {
        let mut o = Open::row(Store::sample(), pointer_speed);
        let scene = o.settle();
        // The file's 0 (the sample's), as the QML shows it.
        assert!(says(&scene, TEXT_MUTED, 12.0, "0.00"));
        o.move_to(slider_x(0.25), BAND_Y);
        o.button(slider_x(0.25), BAND_Y, true);
        for x in [0.3, 0.4, 0.5, 0.55, 0.6] {
            o.move_to(slider_x(x), BAND_Y);
        }
        let end = 350.0;
        o.move_to(end, BAND_Y);
        assert_eq!(o.writes(), 0, "nothing while it is held");
        // The readout follows, unrounded.
        let t = (end - slider_x(0.0)) / (slider_x(1.0) - slider_x(0.0));
        let live = (-1.0 + 2.0 * t) as f64;
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, &fixed(live, 2)));
        o.button(end, BAND_Y, false);
        assert_eq!(o.writes(), 1);
        let written = o.stored("input.pointerAccel").unwrap();
        assert_eq!(written.as_f64(), Some(rounded(live, 2)));
        assert_eq!(written, json!(0.23), "{live}");
        // The settle that the press set off was replaced by the drag.
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "0.23"));
    }

    #[test]
    fn a_press_that_does_not_move_writes_where_it_was_pressed() {
        let mut o = Open::row(Store::sample(), pointer_speed);
        o.click(slider_x(0.75), BAND_Y);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(0.5)));
    }

    #[test]
    fn three_arrow_keys_write_once_after_the_settle() {
        let mut o = Open::row(Store::sample(), pointer_speed);
        o.key(NamedKey::Tab);
        let armed = Instant::now();
        for _ in 0..3 {
            o.key(NamedKey::ArrowRight);
        }
        // Before the settle is up: not the write, which is due 350 ms after
        // the last key at the soonest, however long the keys took.
        o.at(armed + SETTLE - Duration::from_millis(50));
        assert_eq!(o.writes(), 0);
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "0.30"));
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(0.3)));
        o.after(2 * SETTLE.as_millis() as u64);
        assert_eq!(o.writes(), 1, "once");
    }

    #[test]
    fn the_wheel_steps_005_and_writes_once_after_the_settle() {
        let mut o = Open::row(Store::sample(), pointer_speed);
        let armed = Instant::now();
        o.wheel(slider_x(0.5), BAND_Y, true);
        o.wheel(slider_x(0.5), BAND_Y, true);
        o.wheel(slider_x(0.5), BAND_Y, false);
        o.wheel(slider_x(0.5), BAND_Y, true);
        o.at(armed + SETTLE - Duration::from_millis(50));
        assert_eq!(o.writes(), 0);
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(0.1)));
        // At an end it stays there, and writes that.
        for _ in 0..30 {
            o.wheel(slider_x(0.5), BAND_Y, true);
        }
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 2);
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(1)));
    }

    /// The pointer speed row on a page that scrolls, 1000 of room under it:
    /// where the page tells every offset it scrolls to, and what moves the
    /// slider at the middle of its band, which the page's margins of 16
    /// (pages.rs, `MARGIN`) put 16 right and down.
    fn paged(store: Store) -> (Open, Rc<RefCell<Vec<PointF>>>, (f32, f32)) {
        let seen: Rc<RefCell<Vec<PointF>>> = Rc::default();
        let kept = seen.clone();
        let o = Open::rooted(store, move |state| {
            div().size_full().flex().flex_col().child(
                pages::column(Page::Input)
                    .w(W + 32.0)
                    .on_scrolled(move |p| kept.borrow_mut().push(p))
                    .child(pointer_speed(state))
                    .child(div().flex_none().h(1000.0_f32)),
            )
        });
        (o, seen, (slider_x(0.5) + 16.0, BAND_Y + 16.0))
    }

    /// Over the band the wheel moves the slider and not the page; over the
    /// rest of the row it scrolls the page (SettingSlider.qml:114-119).
    /// Down, for the page starts at its top.
    #[test]
    fn the_wheel_over_the_band_moves_the_slider_and_over_the_label_the_page() {
        let (mut o, seen, (x, y)) = paged(Store::sample());
        o.settle();
        o.wheel(x, y, false);
        o.settle();
        assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(-0.05)));
        // Over the label.
        o.wheel(16.0 + 30.0, 16.0 + 14.0, false);
        o.settle();
        assert!(
            seen.borrow().iter().any(|p| p.y > 0.0),
            "{:?}",
            seen.borrow()
        );
        assert_eq!(o.writes(), 1);
    }

    /// A flick on a touchpad steps once for each move of the fingers, and
    /// the inertia after it moves neither the slider nor the page.
    #[test]
    fn the_inertia_after_a_flick_moves_nothing() {
        let (mut o, seen, (x, y)) = paged(Store::sample());
        o.settle();
        // Down, which lowers it: three moves from the file's 0.
        o.flick(x, y, 30.0);
        let scene = o.settle();
        assert!(says(&scene, TEXT_MUTED, 12.0, "-0.15"));
        assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(-0.15)));
    }

    /// A row over a settings file whose pointer speed is `speed`.
    fn speed_of(speed: f64) -> (Scratch, Open) {
        let s = Scratch::new("kit-out-of-range");
        let path = s.file(&json!({"input": {"pointerAccel": speed}}).to_string());
        let o = Open::row(Store::load(&path), pointer_speed);
        (s, o)
    }

    /// A stored value past an end shows as it is, and what it writes is the
    /// nearer end: a press at the end itself (the last 2 of the slider's
    /// box, past its track), and a wheel step either way
    /// (SettingSlider.qml:20-35, :103-119).
    #[test]
    fn a_value_past_an_end_is_written_as_that_end() {
        for (speed, x, end) in [
            (1.5, slider_x(1.0) + 1.0, 1.0),
            (-1.5, slider_x(0.0) - 1.0, -1.0),
        ] {
            let (_s, mut o) = speed_of(speed);
            assert!(says(&o.settle(), TEXT_MUTED, 12.0, &fixed(speed, 2)));
            o.move_to(x, BAND_Y);
            o.button(x, BAND_Y, true);
            assert!(says(&o.settle(), TEXT_MUTED, 12.0, &fixed(end, 2)), "held");
            o.button(x, BAND_Y, false);
            assert_eq!(o.writes(), 1);
            let written = o.stored("input.pointerAccel").unwrap();
            assert_eq!(written.as_f64(), Some(end), "{written}");
        }
        for up in [true, false] {
            let (_s, mut o) = speed_of(1.5);
            o.wheel(slider_x(0.5), BAND_Y, up);
            o.after(SETTLE.as_millis() as u64 + 100);
            assert_eq!(o.writes(), 1);
            let written = o.stored("input.pointerAccel").unwrap();
            assert_eq!(written.as_f64(), Some(1.0), "up {up}: {written}");
        }
    }

    /// A drag the platform ends by itself, here by the window losing the
    /// focus, writes nothing and shows the file's value again.
    #[test]
    fn a_drag_the_platform_ends_writes_nothing() {
        let mut o = Open::row(Store::sample(), pointer_speed);
        o.move_to(slider_x(0.25), BAND_Y);
        o.button(slider_x(0.25), BAND_Y, true);
        o.move_to(slider_x(0.75), BAND_Y);
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "0.50"));
        o.ui.handle_event(WindowEvent::Focused(false));
        o.ui.update();
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "0.00"));
        o.button(slider_x(0.75), BAND_Y, false);
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 0);
    }

    /// A wheel event that moves only across lowers it, as any that is not up
    /// does in the QML (SettingSlider.qml:114-119); one that moves neither
    /// way changes nothing.
    #[test]
    fn the_wheel_across_lowers_it_and_a_still_one_does_nothing() {
        let mut o = Open::row(Store::sample(), pointer_speed);
        o.wheel_by(slider_x(0.5), BAND_Y, 0.0, 0.0);
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 0);
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "0.00"));
        o.wheel_by(slider_x(0.5), BAND_Y, 1.0, 0.0);
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(-0.05)));
    }

    #[test]
    fn a_value_from_outside_is_taken_only_while_the_slider_is_idle() {
        let mut o = Open::row(Store::sample(), pointer_speed);
        let state = o.state;
        // Idle: taken at once.
        state
            .edit(|store| store.set("input.pointerAccel", json!(-0.5)))
            .unwrap();
        o.ui.update();
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "-0.50"));
        // While a key's write waits: not taken.
        o.key(NamedKey::Tab);
        o.key(NamedKey::ArrowRight);
        state
            .edit(|store| store.set("input.pointerAccel", json!(0.9)))
            .unwrap();
        o.ui.update();
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "-0.40"));
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(-0.4)));
    }

    #[test]
    fn a_value_from_outside_is_not_taken_while_the_slider_is_held() {
        let mut o = Open::row(Store::sample(), pointer_speed);
        let state = o.state;
        o.move_to(slider_x(0.25), BAND_Y);
        o.button(slider_x(0.25), BAND_Y, true);
        o.move_to(slider_x(0.75), BAND_Y);
        state
            .edit(|store| store.set("input.pointerAccel", json!(-0.9)))
            .unwrap();
        o.ui.update();
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "0.50"), "the drag's");
        o.button(slider_x(0.75), BAND_Y, false);
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 2, "the edit from outside, then the drag's");
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(0.5)));
    }

    #[test]
    fn math_round_and_to_fixed_are_javascripts() {
        for (value, want) in [
            (0.125, 0.13),
            (-0.125, -0.12),
            (0.226_277_35, 0.23),
            (-0.004, 0.0),
            (1.005, 1.0), // 1.005 is 1.00499999999999989... as a double
            (0.555, 0.56),
        ] {
            assert_eq!(rounded(value, 2), want, "{value}");
        }
        for (value, want) in [
            (0.0, "0.00"),
            (-0.0, "0.00"),
            (-0.001, "-0.00"),
            (0.125, "0.13"),
            (0.375, "0.38"),
            (0.625, "0.63"),
            (1.005, "1.00"),
            (0.995, "0.99"), // 0.99499999999999999555...
            (9.999, "10.00"),
            (-1.0, "-1.00"),
            (1.5, "1.50"),
        ] {
            assert_eq!(fixed(value, 2), want, "{value}");
        }
        assert_eq!(fixed(2.5, 0), "3");
        assert_eq!(fixed(0.05, 1), "0.1"); // 0.05000000000000000277...
    }

    fn scales(state: AppState) -> Div {
        choice_row(
            "scale",
            Setting::key(state, "displays.DP-1.scale", json!(1.0)),
            options([
                ("100%", json!(1.0)),
                ("125%", json!(1.25)),
                ("150%", json!(1.5)),
                ("175%", json!(1.75)),
                ("200%", json!(2.0)),
            ]),
        )
    }

    #[test]
    fn a_value_that_is_1_in_the_file_checks_the_option_1_0() {
        // The sample's DP-1 has `"scale": 1`.
        let mut o = Open::row(Store::sample(), scales);
        let (all, filled) = chips(&o.settle());
        assert_eq!(all.len(), 5);
        assert_eq!(filled, Some(0));
        // The chips end 10 from the row's right end.
        assert_eq!(all[4].rect.right(), W as i32 - 10);
        assert!(same(&json!(1), &json!(1.0)));
        assert!(Json(json!({"a": 1, "b": [2.0]})) == Json(json!({"b": [2], "a": 1.0})));
        assert!(Json(json!("60")) != Json(json!(60)));
        assert!(Json(json!({"a": 1})) != Json(json!({"a": 1, "b": 2})));
        assert!(Json(Value::Null) == Json(Value::Null));
    }

    #[test]
    fn a_click_on_a_choice_writes_its_typed_value() {
        let mut o = Open::row(Store::sample(), |state| {
            choice_row(
                "cursor size",
                Setting::key(state, "cursor.size", json!(24)),
                crate::pages::cursor::size_options(),
            )
        });
        // The chip of the value is the one filled. The colours are
        // `the_controls_are_coloured_as_she_picked`'s.
        let (all, filled) = chips(&o.settle());
        assert_eq!(all.len(), 5, "{all:?}");
        assert_eq!(filled, Some(2), "24");
        // The others have a border of `line`.
        let lined = all
            .iter()
            .filter(|q| q.border_color == color(LINE).snapped())
            .count();
        assert_eq!(lined, 4);
        let last = all[4].rect;
        o.click((last.x + last.width / 2) as f32, (last.y + 16) as f32);
        assert_eq!(o.writes(), 1);
        let size = o.stored("cursor.size").unwrap();
        assert!(size.is_u64(), "a number, not text: {size}");
        assert_eq!(size, json!(48));
        assert_eq!(chips(&o.settle()).1, Some(4));
        // The one that is chosen writes nothing, and stays chosen.
        o.click((last.x + last.width / 2) as f32, (last.y + 16) as f32);
        assert_eq!(o.writes(), 1);
        assert_eq!(chips(&o.settle()).1, Some(4));
        // A value no option has chooses none.
        o.state
            .edit(|store| store.set("cursor.size", json!(36)))
            .unwrap();
        o.ui.update();
        assert_eq!(chips(&o.settle()).1, None);
    }

    /// The labels of the choices are monospace, as the QML's chips are
    /// (OptionChips.qml:57-64): every letter as far from the next. Their
    /// glyphs cannot tell, for Roboto Flex and Noto Sans Mono give the
    /// letters of Basic Latin the same glyph ids.
    #[test]
    fn the_labels_of_the_choices_are_monospace() {
        let mut o = Open::row(Store::sample(), |state| {
            choice_row(
                "pointer",
                Setting::key(state, "input.accelProfile", json!("adaptive")),
                options([("adaptive", json!("adaptive")), ("flat", json!("flat"))]),
            )
        });
        let scene = o.settle();
        let spread = anti_webui::app::headless::spread;
        let of_length = |n: usize| -> Vec<GlyphRun> {
            runs(&scene)
                .into_iter()
                .filter(|r| r.glyphs.len() == n)
                .collect()
        };
        // "adaptive", on its chip.
        let adaptive = of_length(8);
        assert_eq!(adaptive.len(), 1, "{adaptive:?}");
        for run in &adaptive {
            assert!(spread(run) < 0.05, "{}", spread(run));
        }
        // That this can tell: the row's label, "pointer", is Roboto Flex.
        let labels = of_length(7);
        assert_eq!(labels.len(), 1, "{labels:?}");
        for run in &labels {
            assert!(spread(run) > 1.0, "{}", spread(run));
        }
    }

    /// The options of [`typed`].
    fn mirrors() -> Vec<(Value, String)> {
        vec![
            (Value::Null, "off (extend)".to_owned()),
            (json!(1.5), "one and a half".to_owned()),
            (json!("DP-2"), "DP-2".to_owned()),
        ]
    }

    /// A dropdown of typed values, as the displays page's mirror and
    /// subpixel rows have them.
    fn typed(state: AppState) -> Div {
        dropdown_row(
            "mirror",
            Setting::key(state, "displays.DP-1.mirror", json!("DP-2")),
            mirrors,
            DropdownRow::new(),
        )
    }

    #[test]
    fn a_dropdown_pick_by_keys_writes_the_typed_value() {
        let mut o = Open::row(Store::sample(), typed);
        let scene = o.settle();
        // The field says the label in monospace: md3e's compact field text,
        // 13, in `text`.
        assert!(says(&scene, TEXT, 13.0, "DP-2"));
        o.key(NamedKey::Tab);
        open_by_keys(&mut o);
        o.settle();
        // It opened on DP-2, the third; Down goes round to the first.
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 1);
        assert_eq!(
            o.stored("displays.DP-1.mirror"),
            Some(Value::Null),
            "null stays null"
        );
        let scene = o.settle();
        assert!(says(&scene, TEXT, 13.0, "off (extend)"));
        // The field has the keys again once the menu has gone.
        open_by_keys(&mut o);
        o.settle();
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 2);
        let mirror = o.stored("displays.DP-1.mirror").unwrap();
        assert!(mirror.is_f64(), "a number stays a number: {mirror}");
        assert_eq!(mirror, json!(1.5));
        o.settle();
        // What is chosen already writes nothing.
        open_by_keys(&mut o);
        o.settle();
        o.key(NamedKey::Enter);
        assert_eq!(o.writes(), 2);
    }

    #[test]
    fn a_value_in_no_option_shows_the_fallback_text() {
        for (stored, said) in [
            (
                json!({"width": 2000, "height": 1125, "refreshRate": 50}),
                "(custom)",
            ),
            (json!([1, 2]), "(custom)"),
            (Value::Null, "—"),
            (json!("intl"), "intl"),
            (json!(7), "7"),
            (json!(59.94), "59.94"),
            (json!(true), "true"),
        ] {
            let s = Scratch::new("kit-fallback");
            let mut file = serde_json::Map::new();
            file.insert("value".into(), stored.clone());
            let path = s.file(&Value::Object(file).to_string());
            let mut o = Open::row(Store::load(&path), |state| {
                dropdown_row(
                    "mode",
                    Setting::key(state, "value", json!("best")),
                    || {
                        vec![
                            (json!("best"), "best (auto)".to_owned()),
                            (
                                json!({"width": 1920, "height": 1080, "refreshRate": 60}),
                                "1920x1080 @ 60Hz".to_owned(),
                            ),
                            (json!(60), "60".to_owned()),
                        ]
                    },
                    DropdownRow::new(),
                )
            });
            assert!(says(&o.settle(), TEXT, 13.0, said), "{stored} says {said}");
            assert_eq!(unlisted(&stored), said);
        }
        // An object with its keys in another order, and its numbers written
        // otherwise, is the option.
        let s = Scratch::new("kit-object");
        let path = s.file(r#"{"value": {"refreshRate": 60.0, "height": 1080, "width": 1920}}"#);
        let mut o = Open::row(Store::load(&path), |state| {
            dropdown_row(
                "mode",
                Setting::key(state, "value", json!("best")),
                || {
                    vec![(
                        json!({"width": 1920, "height": 1080, "refreshRate": 60}),
                        "1920x1080 @ 60Hz".to_owned(),
                    )]
                },
                DropdownRow::new(),
            )
        });
        assert!(says(&o.settle(), TEXT, 13.0, "1920x1080 @ 60Hz"));
    }

    #[test]
    fn a_dropdown_follows_options_that_change() {
        let layout = signal("gb");
        let mut o = Open::row(Store::sample(), move |state| {
            dropdown_row(
                "variant",
                Setting::key(state, "input.keyboard.variant", json!("")),
                move || {
                    let mut list = vec![(json!(""), "default".to_owned())];
                    if layout.get() == "gb" {
                        list.push((json!("extd"), "English (UK, extended)".to_owned()));
                    }
                    list
                },
                DropdownRow::new(),
            )
        });
        assert!(says(&o.settle(), TEXT, 13.0, "default"));
        o.state
            .edit(|store| store.set("input.keyboard.variant", json!("extd")))
            .unwrap();
        o.ui.update();
        assert!(says(&o.settle(), TEXT, 13.0, "English (UK, extended)"));
        // The options of another layout have no such variant: the field says
        // the value.
        layout.set("us");
        o.ui.update();
        assert!(says(&o.settle(), TEXT, 13.0, "extd"));
        assert_eq!(o.writes(), 1, "the dropdown changes nothing by itself");
    }

    /// A key of the settings as [`Setting::key`] makes it, counting in
    /// `asked` every change asked of the store, made or refused.
    fn counted(
        state: AppState,
        path: &'static str,
        default: Value,
        asked: Rc<Cell<usize>>,
    ) -> Setting {
        Setting::stored(
            state,
            move |store| store.get(path).cloned().unwrap_or_else(|| default.clone()),
            move |store, value| {
                asked.set(asked.get() + 1);
                store.set(path, value)
            },
        )
    }

    #[test]
    fn with_a_read_only_store_nothing_is_written_and_every_control_shows_what_it_showed() {
        let asked = Rc::new(Cell::new(0));
        let n = asked.clone();
        let mut o = Open::new(Store::sample_unparseable(), move |state| {
            let key = |path, default| counted(state, path, default, n.clone());
            vec![
                switch_row(
                    "natural scrolling (mouse)",
                    key("input.naturalScroll", json!(false)),
                    SwitchRow::new().hint("scroll content, not the viewport"),
                ),
                slider_row(
                    "pointer speed",
                    key("input.pointerAccel", json!(0.4)),
                    SliderRow::new(-1.0..=1.0),
                ),
                choice_row(
                    "cursor size",
                    key("cursor.size", json!(24)),
                    crate::pages::cursor::size_options(),
                ),
                dropdown_row(
                    "mirror",
                    key("displays.DP-1.mirror", json!("DP-2")),
                    mirrors,
                    DropdownRow::new(),
                ),
            ]
        });
        // Rows of 54, 64, 46 and 46, 8 apart.
        let (switch_y, slider_y, choice_y) = (21.0, 54.0 + 8.0 + BAND_Y, 54.0 + 8.0 + 64.0 + 8.0);
        let scene = o.settle();
        assert!(!switch_on(&scene));
        assert!(
            says(&scene, TEXT_MUTED, 12.0, "0.40"),
            "the compositor's default"
        );
        assert_eq!(chips(&scene).1, Some(2));
        assert!(says(&scene, TEXT, 13.0, "DP-2"));
        // Each step asks the store once, and the store refuses.
        o.click(60.0, switch_y);
        assert_eq!(asked.get(), 1, "the switch's label");
        o.click(W - 32.0, switch_y);
        assert_eq!(asked.get(), 2, "the switch");
        o.move_to(slider_x(0.1), slider_y);
        o.button(slider_x(0.1), slider_y, true);
        o.move_to(slider_x(0.9), slider_y);
        assert_eq!(asked.get(), 2, "a drag under way");
        o.button(slider_x(0.9), slider_y, false);
        assert_eq!(asked.get(), 3, "the drag let go");
        let armed = Instant::now();
        o.key(NamedKey::ArrowRight);
        o.at(armed + SETTLE - Duration::from_millis(50));
        assert_eq!(asked.get(), 3, "a key, before the settle is up");
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(asked.get(), 4, "the key");
        let (all, _) = chips(&o.settle());
        let b = all[4].rect;
        o.click((b.x + b.width / 2) as f32, (b.y + b.height / 2) as f32);
        assert_eq!(asked.get(), 5, "a choice");
        // The dropdown: a press opens its menu, which takes the keys
        // (anti-webui-widgets menu.rs:511), and Down and Enter pick the
        // first option, round from DP-2.
        o.ui.update();
        let field_y = choice_y + 46.0 + 8.0 + 23.0;
        o.click(300.0, field_y);
        let shown = o.popups();
        assert_eq!(shown.len(), 1);
        o.place(&shown[0]);
        o.settle();
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::Enter);
        assert_eq!(asked.get(), 6, "the dropdown");
        // For a read-only store, no write is the store's doing (store.rs,
        // `Store::change`).
        assert_eq!(o.writes(), 0);
        let scene = o.settle();
        assert!(!switch_on(&scene));
        assert!(says(&scene, TEXT_MUTED, 12.0, "0.40"));
        assert_eq!(chips(&scene).1, Some(2));
        assert!(says(&scene, TEXT, 13.0, "DP-2"));
        assert_eq!(o.state.read(|store| store.value().clone()), json!({}));
    }

    #[test]
    fn hiding_and_showing_the_page_keeps_a_rows_state() {
        let shown = signal(true);
        let mut o = Open::row(Store::sample(), move |state| {
            shown_when(div().child(pointer_speed(state)), move || shown.get())
        });
        o.key(NamedKey::Tab);
        o.key(NamedKey::ArrowRight);
        o.key(NamedKey::ArrowRight);
        // Hidden while its write waits: the write is made all the same,
        // once.
        shown.set(false);
        o.ui.update();
        let scene = o.settle();
        assert!(runs(&scene).is_empty(), "hidden");
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("input.pointerAccel"), Some(json!(0.2)));
        shown.set(true);
        o.ui.update();
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "0.20"));
        o.after(10 * SETTLE.as_millis() as u64);
        assert_eq!(o.writes(), 1);
    }

    #[test]
    fn a_setting_kept_elsewhere_is_set_through_its_own_setter() {
        // As the default apps keep theirs: a value that is no setting of the
        // file.
        let held = signal(json!("one.desktop"));
        let taken = signal(true);
        let mut o = Open::row(Store::sample(), move |_| {
            let setting = Setting::new(
                move || held.get(),
                move |value| {
                    if taken.get_untracked() {
                        held.set(value);
                    }
                    taken.get_untracked()
                },
            );
            choice_row(
                "web browser",
                setting,
                options([("one", json!("one.desktop")), ("two", json!("two.desktop"))]),
            )
        });
        let (all, filled) = chips(&o.settle());
        assert_eq!(filled, Some(0));
        let b = all[1].rect;
        o.click((b.x + b.width / 2) as f32, (b.y + b.height / 2) as f32);
        assert_eq!(held.get_untracked(), json!("two.desktop"));
        assert_eq!(o.writes(), 0, "the settings are not written");
        // A change that is not taken leaves the row as it was.
        taken.set(false);
        let (all, _) = chips(&o.settle());
        let b = all[0].rect;
        o.click((b.x + b.width / 2) as f32, (b.y + b.height / 2) as f32);
        assert_eq!(held.get_untracked(), json!("two.desktop"));
        assert_eq!(chips(&o.settle()).1, Some(1));
    }

    #[test]
    fn a_row_that_takes_every_pick_hands_on_the_value_already_chosen() {
        for every in [false, true] {
            let asked: Rc<RefCell<Vec<Value>>> = Rc::default();
            let held = signal(json!("one.desktop"));
            let seen = asked.clone();
            let mut o = Open::row(Store::sample(), move |_| {
                let setting = Setting::new(
                    move || held.get(),
                    move |value| {
                        seen.borrow_mut().push(value.clone());
                        held.set(value);
                        true
                    },
                );
                let row = if every {
                    DropdownRow::new().every_pick()
                } else {
                    DropdownRow::new()
                };
                dropdown_row(
                    "web browser",
                    setting,
                    || {
                        vec![
                            (json!("one.desktop"), "One".to_owned()),
                            (json!("two.desktop"), "Two".to_owned()),
                        ]
                    },
                    row,
                )
            });
            o.key(NamedKey::Tab);
            // The value already chosen: handed on only with every_pick.
            open_by_keys(&mut o);
            o.settle();
            o.key(NamedKey::Enter);
            let wanted: &[Value] = if every { &[json!("one.desktop")] } else { &[] };
            assert_eq!(*asked.borrow(), wanted, "every_pick {every}");
            o.settle();
            // Another: handed on either way, once.
            open_by_keys(&mut o);
            o.settle();
            o.key(NamedKey::ArrowDown);
            o.key(NamedKey::Enter);
            assert_eq!(asked.borrow().len(), wanted.len() + 1, "every_pick {every}");
            assert_eq!(asked.borrow().last(), Some(&json!("two.desktop")));
            assert!(says(&o.settle(), TEXT, 13.0, "Two"));
            assert_eq!(o.writes(), 0, "the settings are not written");
        }
    }

    #[test]
    fn a_slider_takes_another_range_wheel_step_and_decimals() {
        let mut o = Open::row(Store::sample(), |state| {
            slider_row(
                "brightness",
                Setting::key(state, "test.level", json!(5)),
                SliderRow::new(0.0..=10.0)
                    .wheel_step(0.25)
                    .decimals(1)
                    .centered(),
            )
        });
        assert!(says(&o.settle(), TEXT_MUTED, 12.0, "5.0"));
        for _ in 0..3 {
            o.wheel(slider_x(0.5), BAND_Y, true);
        }
        assert!(
            says(&o.settle(), TEXT_MUTED, 12.0, "5.8"),
            "5.75, a half up"
        );
        o.after(SETTLE.as_millis() as u64 + 100);
        assert_eq!(o.writes(), 1);
        assert_eq!(o.stored("test.level"), Some(json!(5.8)));
    }

    #[test]
    fn notes_are_the_qmls_three_kinds_of_small_text() {
        let mut o = Open::new(Store::sample(), |_| {
            vec![
                div().child(note("notes")),
                // No "fi" in it: Roboto Flex draws those two letters as one
                // glyph.
                div().child(small_note("small print")),
                div().child(caption("mono print")),
            ]
        });
        let scene = o.settle();
        let found: Vec<(Color, f32, usize)> = runs(&scene)
            .iter()
            .map(|r| (r.color, r.size, r.glyphs.len()))
            .collect();
        assert!(
            found.contains(&(color(TEXT_MUTED).snapped(), 11.0, 5)),
            "{found:?}"
        );
        assert!(
            found.contains(&(color(TEXT_FAINT).snapped(), 10.0, 11)),
            "{found:?}"
        );
        assert!(says(&scene, TEXT_FAINT, 10.0, "mono print"));
    }

    /// The sample's layouts and variants are as the machine's evdev.lst has
    /// them, when it has one: each with its description there, and the
    /// layouts the 13 before English (UK) in the QML's order, English (UK)
    /// and the 13 after it.
    #[test]
    fn the_samples_layouts_and_variants_are_evdev_lsts() {
        let path = std::path::Path::new(crate::xkb::EVDEV_LST);
        if !path.exists() {
            println!("{} is not there: nothing to compare", path.display());
            return;
        }
        let system = Xkb::read(path);
        let sample = sample_xkb();
        let all = system.layouts();
        let uk = all.iter().position(|(code, _)| code == "gb").unwrap();
        assert_eq!(sample.layouts(), all[uk - 13..=uk + 13]);
        for (layout, _, _) in SAMPLE_VARIANTS {
            let theirs = system.variant_options(&json!(layout));
            for option in sample.variant_options(&json!(layout)) {
                assert!(theirs.contains(&option), "{option:?} in {theirs:?}");
            }
        }
    }

    /// The sample in the frame, as `--shot kit` draws it, after everything
    /// that moves has stopped.
    fn sample() -> Scene {
        let mut ui = Ui::new(|| {
            install();
            let state = AppState::new(Page::default(), Store::sample(), &Options::default());
            crate::frame::kit_root(state, None)
        });
        let (width, height, _) = crate::shot::kit_size(1.0);
        ui.handle_event(WindowEvent::Resized {
            size: SizeI::new(width as i32, height as i32),
            scale: Scale::ONE,
        });
        ui.update();
        let start = Instant::now();
        for t in (0..=1500).step_by(16) {
            ui.animate(start + Duration::from_millis(t));
            ui.update();
        }
        ui.paint(start + Duration::from_millis(1500))
    }

    #[test]
    fn the_sample_has_the_qmls_rows_at_the_qmls_heights() {
        let scene = sample();
        let (_, height, _) = crate::shot::kit_size(1.0);
        let rows = rows_of(&scene);
        let heights: Vec<i32> = rows.iter().map(|r| r.height).collect();
        assert_eq!(
            heights,
            [64, 46, 54, 42, 42, 42, 64, 46, 46, 54, 46, 46],
            "{rows:?}"
        );
        // All in the page's column: 16 in from the window's column of 172.
        assert!(rows.iter().all(|r| r.x == 172 + 16));
        // 8 apart within a section.
        assert_eq!(rows[1].y, rows[0].bottom() + 8);
        assert_eq!(rows[4].y, rows[3].bottom() + 8);
        // Everything is in the picture.
        assert!(rows.last().unwrap().bottom() <= height as i32 - 8);
    }

    /// The sample's dropdown fields (layout, variant and mode, the 8th, 9th
    /// and 12th rows) start at one x, the labels' room and the gap past the
    /// row's inset, so no label is wider than that room, and end 12 from
    /// their rows' right ends.
    #[test]
    fn the_samples_dropdown_fields_start_at_one_x_and_end_12_from_the_end() {
        let scene = sample();
        let rows = rows_of(&scene);
        let outlines = shader_rects(&scene);
        for i in [7, 8, 11] {
            let row = rows[i];
            let field: Vec<RectI> = outlines
                .iter()
                .copied()
                .filter(|r| r.height == 36 && r.y >= row.y && r.bottom() <= row.bottom())
                .collect();
            assert_eq!(field.len(), 1, "row {i}: {field:?}");
            let field = field[0];
            assert_eq!(
                field.x,
                row.x + 12 + (LABEL_W + FIELD_GAP) as i32,
                "row {i}"
            );
            assert_eq!(field.right(), row.right() - 12, "row {i}");
        }
    }

    /// The runs of text whose first glyph is in `rect`.
    fn runs_in(scene: &Scene, rect: RectI) -> Vec<GlyphRun> {
        runs(scene)
            .into_iter()
            .filter(|r| {
                r.glyphs.first().is_some_and(|g| {
                    (rect.x as f32..rect.right() as f32).contains(&g.x)
                        && (rect.y as f32..rect.bottom() as f32).contains(&g.y)
                })
            })
            .collect()
    }

    /// The draws of the shader named `name` in a scene and its layers: where
    /// each is, and its parameters.
    fn painted(scene: &Scene, name: &str) -> Vec<(RectI, Vec<u8>)> {
        let mut all = Vec::new();
        for p in &scene.primitives {
            match p {
                Primitive::Shader(d) if d.paint.source().name == name => {
                    all.push((d.rect, d.paint.params().to_vec()));
                }
                Primitive::Layer(l) => all.extend(
                    painted(&l.content, name)
                        .into_iter()
                        .map(|(r, params)| (r.translate(l.origin.x, l.origin.y), params)),
                ),
                _ => {}
            }
        }
        all
    }

    /// The `index`th colour of a shader's parameters, the colours being
    /// its first fields: four floats each, premultiplied
    /// (anti-webui-core shader.rs), which an opaque colour is already.
    fn colour_at(params: &[u8], index: usize) -> Color {
        let f = |i: usize| {
            let at = (4 * index + i) * 4;
            f32::from_ne_bytes(params[at..at + 4].try_into().unwrap())
        };
        Color::new(f(0), f(1), f(2), f(3)).snapped()
    }

    /// A control of each kind, each chosen or on, and what each of its
    /// parts is painted with, by part: the switch, the slider (whose track
    /// and handle are one shader's, `Track` in anti-webui-md3e
    /// components/slider.rs), a chosen and an unchosen chip, the field's
    /// outline (a shader too), the ring the keyboard's focus draws, and the
    /// dropdown with its menu open on its chosen option. The drawer's
    /// colours are frame.rs's (`the_drawer_is_md3es_compact_items_without_icons`).
    fn chosen_parts() -> Vec<(&'static str, Color)> {
        let mut o = Open::new(Store::sample(), |state| {
            vec![
                // On while the key is missing: rows of 42, 64, 46 and 46, 8
                // apart.
                switch_row(
                    "on",
                    Setting::key(state, "test.on", json!(true)),
                    SwitchRow::new(),
                ),
                pointer_speed(state),
                choice_row(
                    "cursor size",
                    Setting::key(state, "cursor.size", json!(24)),
                    crate::pages::cursor::size_options(),
                ),
                typed(state),
            ]
        });
        let scene = o.settle();
        let mut parts = Vec::new();
        let track = track(&scene);
        parts.push(("switch track", track.background));
        let knob: Vec<Quad> = quads(&scene)
            .into_iter()
            .filter(|q| (q.rect.width, q.rect.height) == (16, 16))
            .filter(|q| q.rect.x >= track.rect.x && q.rect.right() <= track.rect.right())
            .collect();
        assert_eq!(knob.len(), 1, "{knob:?}");
        parts.push(("switch knob", knob[0].background));
        let slider = painted(&scene, "slider");
        assert_eq!(slider.len(), 1, "the slider");
        parts.push(("slider's filled track", colour_at(&slider[0].1, 0)));
        parts.push(("slider's empty track", colour_at(&slider[0].1, 1)));
        parts.push(("slider's handle", colour_at(&slider[0].1, 2)));
        let (all, filled) = chips(&scene);
        assert_eq!(all.len(), 5, "{all:?}");
        let at = filled.expect("one chosen");
        let (chosen, unchosen) = (&all[at], &all[(at + 1) % all.len()]);
        parts.push(("chosen chip", chosen.background));
        parts.push(("chosen chip's border", border(chosen)));
        // Its check and its label.
        let said = runs_in(&scene, chosen.rect);
        assert_eq!(said.len(), 2, "{said:?}");
        assert_eq!(said[0].color, said[1].color);
        parts.push(("chosen chip's label", said[1].color));
        parts.push(("unchosen chip", unchosen.background));
        parts.push(("unchosen chip's border", border(unchosen)));
        parts.push((
            "unchosen chip's label",
            runs_in(&scene, unchosen.rect)[0].color,
        ));
        let field = painted(&scene, "outline_field");
        assert_eq!(field.len(), 1, "the field");
        parts.push(("field's outline", colour_at(&field[0].1, 0)));
        // The first control the keys reach is the switch.
        o.key(NamedKey::Tab);
        let rings: Vec<Quad> = quads(&o.settle())
            .into_iter()
            .filter(|q| q.border_widths == [3; 4])
            .collect();
        assert_eq!(rings.len(), 1, "{rings:?}");
        parts.push(("focus ring", rings[0].border_color));
        // The dropdown's menu, open on DP-2.
        o.click(300.0, 176.0 + 23.0);
        let shown = o.popups();
        assert_eq!(shown.len(), 1, "the menu");
        o.place(&shown[0]);
        o.settle();
        let frame = o.ui.paint_frame(Instant::now() + Duration::from_secs(2));
        let field = painted(&frame.window, "outline_field");
        assert_eq!(field.len(), 1, "the field");
        parts.push(("open field's outline", colour_at(&field[0].1, 0)));
        assert_eq!(frame.popups.len(), 1);
        let menu = &frame.popups[0].1;
        let rows: Vec<Quad> = quads(menu)
            .into_iter()
            .filter(|q| q.rect.height == 32 && q.background != Color::TRANSPARENT.snapped())
            .collect();
        let chosen: Vec<&Quad> = rows
            .iter()
            .filter(|q| q.background != color(SURFACE).snapped())
            .collect();
        assert_eq!(chosen.len(), 1, "{rows:?}");
        parts.push(("menu's chosen row", chosen[0].background));
        let said = runs_in(menu, chosen[0].rect);
        parts.push(("menu's chosen row's label", said[said.len() - 1].color));
        parts
    }

    /// Red marks what is chosen, on or active, with `ground` on what it
    /// fills, and what is not chosen is `line` (Sophie's pick, 28/11/2026:
    /// Proustite/src/lib.rs, `scheme`). The focus ring is `text`.
    #[test]
    fn the_controls_are_coloured_as_she_picked() {
        let token = |hex: u32| color(hex).snapped();
        let none = Color::TRANSPARENT.snapped();
        assert_eq!(
            chosen_parts(),
            [
                ("switch track", token(RED)),
                ("switch knob", token(GROUND)),
                ("slider's filled track", token(RED)),
                ("slider's empty track", token(LINE)),
                ("slider's handle", token(RED)),
                ("chosen chip", token(RED)),
                ("chosen chip's border", none),
                ("chosen chip's label", token(GROUND)),
                ("unchosen chip", none),
                ("unchosen chip's border", token(LINE)),
                ("unchosen chip's label", token(TEXT_MUTED)),
                ("field's outline", token(TEXT_FAINT)),
                ("focus ring", token(TEXT)),
                ("open field's outline", token(RED)),
                ("menu's chosen row", token(RED)),
                ("menu's chosen row's label", token(GROUND)),
            ]
        );
    }
}
