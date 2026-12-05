//! The displays page's numbers for one output: what its link carries, the
//! modes the mode dropdown offers, what turning HDR on changes, the
//! subpixel layout's status, and the link line (DisplaysPage.qml:57-114,
//! :554-627, :681-799). No view and nothing written: the page
//! (`pages/displays.rs`) shows these and makes the patches a change
//! (`displays::change`).
//!
//! A mode fits the link when the sink states a ceiling and what the mode
//! needs at the bits per component it needs is at or under it: its TMDS
//! character rate against a TMDS ceiling, else its wire rate against a
//! bandwidth one. When the sink states neither, or the mode has no clock,
//! whether it fits is unknown, and an unknown mode is offered (:84-85,
//! :598-602).
//!
//! The settings are read as the QML's `Settings.get` read them
//! ([`display_setting`]). "CRITIQUE 1", the oddities O1-O18 and the
//! questions Q1-Q4 are as in `arrange.rs`.

use crate::arrange::{LiveOutput, Mode, display_setting};
use crate::kit::{self, Reading, whole};
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::collections::HashSet;

/// Whether the settings turn HDR on for `output`: only a stored `true`
/// (`=== true`, DisplaysPage.qml:72, :691, :693), which is how the page's
/// HDR switch reads it ([`Reading::OnlyTrue`]).
pub fn hdr_on(settings: &Value, output: &LiveOutput) -> bool {
    display_setting(settings, &output.name, "hdr").is_some_and(|hdr| Reading::OnlyTrue.on(hdr))
}

/// Bits per component a mode needs on `output`: 10 with HDR on, for PQ, and
/// otherwise, or with no output, 8 (`requiredBpc`, DisplaysPage.qml:68-73).
pub fn required_bpc(settings: &Value, output: Option<&LiveOutput>) -> u32 {
    match output {
        Some(output) if hdr_on(settings, output) => 10,
        _ => 8,
    }
}

/// The wire rate of `mode` in Gbit/s at `bpc`: the full pixel clock, `bpc`
/// bits on each of 3 lanes, 8b/10b encoded; None with no clock
/// (`modeBandwidthGbps`, DisplaysPage.qml:75-82). 3840x2160@60 (594000 kHz)
/// is 17.82 at 8 and 22.275 at 10.
///
/// The compositor's own test for an FRL sink counts the clock times `bpc`
/// times 3, with no 10/8 (ShojiWM drm_metadata.rs:370-381), so on an
/// FRL-only sink [`mode_fits`] hides modes the compositor would drive:
/// 3840x2160@144 (1425600 kHz) at 10 bits is 53.46 here against 48, and
/// 42.77 there (oddity O18, parity). Her TV is HDMI 2.0, TMDS.
pub fn mode_bandwidth_gbps(mode: &Mode, bpc: u32) -> Option<f64> {
    let clock = mode.clock_khz?;
    Some(clock / 1000000.0 * f64::from(bpc) * 3.0 * 10.0 / 8.0)
}

/// Whether the link of `output` carries `mode` at `bpc`: by the TMDS
/// character rate when the sink states its ceiling (the clock times bpc / 8,
/// rounded, a half up), else by bandwidth when it states that; None when it
/// is unknown: no HDMI link, no clock, or neither number (`modeFits`,
/// DisplaysPage.qml:84-96). On her TV (600000 kHz) 3840x2160@60 fits at 8
/// (594000) and not at 10 (742500).
///
/// A session of revision 6 says for every mode whether it fits at 8 and at
/// 10 bits (`fits8`, `fits10`), by its own copy of the compositor's
/// `HdmiLinkCapability::mode_fits` (ShojiWM drm_metadata.rs:370-387). Where
/// it says, its answer is taken, null as unknown: the page then offers,
/// hides and steps down by the compositor's rule, and oddities O6, O7 and
/// O18 are gone (M2). An older session says nothing, and the QML's sums
/// below are used.
pub fn mode_fits(output: &LiveOutput, mode: &Mode, bpc: u32) -> Option<bool> {
    if let Some(said) = mode.fits.and_then(|fits| fits.at(bpc)) {
        return said;
    }
    let link = output.hdmi.as_ref()?;
    let clock = mode.clock_khz?;
    if let Some(ceiling) = link.max_tmds_khz {
        return Some(kit::rounded(clock * f64::from(bpc) / 8.0, 0) <= ceiling);
    }
    let ceiling = link.max_bandwidth_gbps?;
    mode_bandwidth_gbps(mode, bpc).map(|needed| needed <= ceiling)
}

/// The modes of `output`, the largest first and, of one size, the fastest
/// first (DisplaysPage.qml:102-104, :589-592). The sort is stable, so two
/// modes of one size and rate stay in the compositor's order; QV4's sort is
/// not stable, and with it their order was not defined (oddity O10).
fn by_size_then_rate(output: &LiveOutput) -> Vec<&Mode> {
    let area = |mode: &Mode| mode.width as f64 * mode.height as f64;
    let mut modes: Vec<&Mode> = output.available_modes.iter().collect();
    modes.sort_by(|a, b| {
        area(b)
            .partial_cmp(&area(a))
            .unwrap_or(Ordering::Equal)
            .then(
                b.refresh_rate
                    .partial_cmp(&a.refresh_rate)
                    .unwrap_or(Ordering::Equal),
            )
    });
    modes
}

/// The largest, then fastest, mode of `output` that fits at `bpc`; None if
/// none is known to (`bestFittingMode`, DisplaysPage.qml:98-109).
pub fn best_fitting_mode(output: &LiveOutput, bpc: u32) -> Option<&Mode> {
    by_size_then_rate(output)
        .into_iter()
        .find(|mode| mode_fits(output, mode, bpc) == Some(true))
}

/// Whether two modes are one by size and by rate rounded to whole hertz,
/// so 59.94 is 60 (`sameMode`, DisplaysPage.qml:111-114). Only the HDR
/// step-down compares so (:709); the mode dropdown matches what is saved
/// exactly (CRITIQUE 1 claim 4).
pub fn same_mode(a: &Mode, b: &Mode) -> bool {
    a.width == b.width && a.height == b.height && whole(a.refresh_rate) == whole(b.refresh_rate)
}

/// A mode as the settings hold it: its size and its exact rate, never
/// rounded (DisplaysPage.qml:610-614, :710-714).
fn mode_value(mode: &Mode) -> Value {
    json!({
        "width": mode.width,
        "height": mode.height,
        "refreshRate": mode.refresh_rate,
    })
}

/// The mode dropdown's options (value, label) for `output`: "best (auto)",
/// then each mode the link can carry at the bits HDR needs, the largest and
/// fastest first, one of each size and whole rate, labelled
/// `1920x1080 @ 60Hz` and, with a clock, `   5.6 Gbps` after it; none with
/// no output (DisplaysPage.qml:582-618).
///
/// A mode that does not fit is left out BEFORE the size and rate are
/// counted as offered (:596-603, CRITIQUE 1 #11), so a variant that fits
/// (a reduced blanking one) is offered when the first of its size and
/// rate does not fit.
pub fn mode_options(output: Option<&LiveOutput>, settings: &Value) -> Vec<(Value, String)> {
    let Some(output) = output else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut list = vec![(Value::from("best"), "best (auto)".to_owned())];
    let bpc = required_bpc(settings, Some(output));
    for mode in by_size_then_rate(output) {
        let key = (mode.width, mode.height, whole(mode.refresh_rate));
        if seen.contains(&key) {
            continue;
        }
        // Drop only what the sink positively cannot carry.
        if mode_fits(output, mode, bpc) == Some(false) {
            continue;
        }
        seen.insert(key);
        let mut label = format!("{}x{} @ {}Hz", mode.width, mode.height, key.2);
        if let Some(gbps) = mode_bandwidth_gbps(mode, bpc) {
            label += &format!("   {} Gbps", kit::fixed(gbps, 1));
        }
        list.push((mode_value(mode), label));
    }
    list
}

/// What the mode dropdown shows as chosen: the saved mode, "best" while
/// none is saved, a stored null as null (DisplaysPage.qml:619-621). The
/// dropdown matches it to an option with `kit::same`, so a saved 59.94 is
/// no option where 60 is offered, and neither is a mode hidden at 10 bits
/// (oddity O8): [`saved_mode_entry`] gives such a mode an entry of its own.
pub fn mode_current(output: Option<&LiveOutput>, settings: &Value) -> Value {
    output
        .map(|output| {
            display_setting(settings, &output.name, "resolution")
                .cloned()
                .unwrap_or_else(|| Value::from("best"))
        })
        .unwrap_or_else(|| Value::from("best"))
}

/// The saved mode as an entry of its own (oddity O8), for when no option
/// of `options` is it (`kit::same`, as the dropdown matches): a mode not
/// listed, as 59.94 where 60 is, or one hidden at 10 bits. It goes right
/// after "best (auto)", labelled `1920x1080 @ 59.94Hz   saved` (the rate as
/// the settings hold it, `kit::unlisted`), with `, over the link at 10-bit`
/// (or 8-bit) when the link is known not to carry it at the bits it needs.
/// Its value is the saved object itself, so the field shows it and a pick
/// of it writes nothing. None while what is saved is not a mode object with
/// a whole width and height and a rate, or an option has it.
pub fn saved_mode_entry(
    output: Option<&LiveOutput>,
    settings: &Value,
    options: &[(Value, String)],
) -> Option<(Value, String)> {
    let output = output?;
    let saved = display_setting(settings, &output.name, "resolution")?;
    if options.iter().any(|(value, _)| kit::same(value, saved)) {
        return None;
    }
    let mode = Mode {
        width: saved.get("width")?.as_i64()?,
        height: saved.get("height")?.as_i64()?,
        refresh_rate: saved.get("refreshRate")?.as_f64()?,
        clock_khz: None,
        fits: None,
    };
    let mut label = format!(
        "{}x{} @ {}Hz   saved",
        mode.width,
        mode.height,
        kit::unlisted(&saved["refreshRate"])
    );
    // The listed mode it is, with its clock, to ask the link.
    let bpc = required_bpc(settings, Some(output));
    let listed = output.available_modes.iter().find(|listed| {
        listed.width == mode.width
            && listed.height == mode.height
            && listed.refresh_rate == mode.refresh_rate
    });
    if listed.is_some_and(|listed| mode_fits(output, listed, bpc) == Some(false)) {
        label += &format!(", over the link at {bpc}-bit");
    }
    Some((saved.clone(), label))
}

/// What becomes of the note under the page after a toggle of HDR.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// It stays as it was, an earlier one included (oddity O9).
    Keep,
    /// It goes (HDR off).
    Clear,
    /// The mode was stepped down, and this says why.
    Set(String),
}

/// What the page shows before a [`Note`], in amber (DisplaysPage.qml:795).
pub const HDR_NOTE_LEAD: &str = "mode changed for HDR:  ";

/// What a toggle of the HDR switch does.
#[derive(Clone, Debug, PartialEq)]
pub struct HdrToggle {
    /// The patch of the selected output's entry, which the page makes as
    /// one risky change whatever this holds (DisplaysPage.qml:696, :724).
    pub patch: Vec<(&'static str, Value)>,
    pub note: Note,
}

/// Turning HDR on (`on`) or off for `output`, which runs `current`
/// (DisplaysPage.qml:695-726). On, when `current` does not fit the link at
/// 10 bits, the patch also steps the mode down to the best that does, if
/// one does and it is not `current` by [`same_mode`], and the note says
/// so; otherwise the note stays. Off clears the note.
///
/// The QML passed the output's live `resolution` as `current`, which never
/// has a clock (state.rs:3924), so against the compositor nothing was ever
/// stepped down (CRITIQUE 1 #1). The page passes the mode the output runs
/// with its clock, so the step-down works (Q1, her answer of 29/11/2026):
/// the reply's `runningMode` from a session of revision 6, else what
/// [`running_mode`] finds.
pub fn hdr_toggle(output: Option<&LiveOutput>, current: Option<&Mode>, on: bool) -> HdrToggle {
    let mut patch = vec![("hdr", Value::Bool(on))];
    if !on {
        return HdrToggle {
            patch,
            note: Note::Clear,
        };
    }
    let mut note = Note::Keep;
    if let (Some(output), Some(current)) = (output, current)
        && mode_fits(output, current, 10) == Some(false)
        && let Some(target) = best_fitting_mode(output, 10)
        && !same_mode(target, current)
    {
        patch.push(("resolution", mode_value(target)));
        // Why, with the rate the mode needs when its clock is known. It is
        // not when the session says the mode does not fit (`fits10`) of a
        // mode it could not tell from a twin of another clock (`runningMode`
        // with a null `clockKhz`, ipc-contract.md 2.1): the QML's words had
        // no such case, for there a mode that did not fit had a clock, and
        // with them this said "needs 0.0 Gbps".
        let why = match mode_bandwidth_gbps(current, 10) {
            Some(gbps) => format!("needs {} Gbps at 10-bit", kit::fixed(gbps, 1)),
            None => "does not fit the link at 10-bit".to_owned(),
        };
        note = Note::Set(format!(
            "{}x{}@{} {why}; dropped to {}x{}@{}",
            current.width,
            current.height,
            whole(current.refresh_rate),
            target.width,
            target.height,
            whole(target.refresh_rate),
        ));
    }
    HdrToggle { patch, note }
}

/// The mode `output` runs, as its list of modes has it, with its clock: the
/// mode of the live resolution's size (turned back for an output rotated by
/// 90 or 270, for the resolution is in the output's turned orientation and
/// the list is not, state.rs:3915-3917) and the same rate, to the bit. None
/// when no mode is that, or when two are with different clocks, which
/// cannot be told apart. Not in the QML (spec.md Q1).
pub fn running_mode(output: &LiveOutput) -> Option<&Mode> {
    let now = output.resolution.as_ref()?;
    let turned = matches!(
        output.transform.as_deref(),
        Some("rotate-90" | "rotate-270" | "flipped-90" | "flipped-270")
    );
    let (width, height) = if turned {
        (now.height, now.width)
    } else {
        (now.width, now.height)
    };
    let mut found = output.available_modes.iter().filter(|mode| {
        mode.width == width && mode.height == height && mode.refresh_rate == now.refresh_rate
    });
    let first = found.next()?;
    found
        .all(|mode| mode.clock_khz == first.clock_khz)
        .then_some(first)
}

/// The line under the output's name that says what its link carries, so
/// the mode list's gaps can be explained: `link:  HDMI 2.0  ·  18.0 Gbps  ·
/// 600 MHz TMDS  ·  10-bit (HDR)`; None for an output with no HDMI link
/// (DisplaysPage.qml:554-577). A missing standard is an empty part, as
/// `[undefined].join` makes it.
pub fn link_line(output: Option<&LiveOutput>, settings: &Value) -> Option<String> {
    let output = output?;
    let link = output.hdmi.as_ref()?;
    let mut parts = vec![link.standard.clone().unwrap_or_default()];
    if let Some(gbps) = link.max_bandwidth_gbps {
        parts.push(format!("{} Gbps", kit::fixed(gbps, 1)));
    }
    if let Some(khz) = link.max_tmds_khz {
        parts.push(format!("{} MHz TMDS", whole(khz / 1000.0)));
    }
    parts.push(
        if required_bpc(settings, Some(output)) == 10 {
            "10-bit (HDR)"
        } else {
            "8-bit"
        }
        .to_owned(),
    );
    Some(format!("link:  {}", parts.join("  ·  ")))
}

/// Whether HDR's switch is shown for `output`: when its EDID says HDR, or,
/// on a session that does not say, while HDR is on, to turn it off
/// (DisplaysPage.qml:685-691).
pub fn hdr_switch_shown(output: Option<&LiveOutput>, settings: &Value) -> bool {
    output.is_some_and(|output| output.hdr_supported || hdr_on(settings, output))
}

/// Whether apps are told `output`'s subpixel layout: while it extends the
/// desktop, or while the settings have it mirror another, for a mirror
/// keeps its wl_output (DisplaysPage.qml:34, :777; CRITIQUE 1 #8). A
/// disabled output's wl_output is withdrawn.
pub fn advertised(output: &LiveOutput, settings: &Value) -> bool {
    output.enabled
        || display_setting(settings, &output.name, "mirror")
            .is_some_and(|mirror| Reading::Raw.on(mirror))
}

/// Whether the saved subpixel layout, or the kernel's while none is saved,
/// is not what apps are told (`subpixelMismatch`, DisplaysPage.qml:28-38).
/// Never with no output, on a session that does not report the layout,
/// while `pending` (from a pick until the next reply, :24-26), or while it
/// is not [`advertised`].
pub fn subpixel_mismatch(output: Option<&LiveOutput>, settings: &Value, pending: bool) -> bool {
    let Some(output) = output else {
        return false;
    };
    let Some(told) = output.subpixel.as_deref() else {
        return false;
    };
    if pending || !advertised(output, settings) {
        return false;
    }
    match display_setting(settings, &output.name, "subpixel") {
        None | Some(Value::Null) => output.detected_subpixel.as_deref() != Some(told),
        Some(Value::String(saved)) => saved != told,
        Some(_) => true,
    }
}

/// The small print under the subpixel dropdown (DisplaysPage.qml:767-787),
/// amber while [`subpixel_mismatch`]; None with no output.
///
/// A saved value that is not text (only a hand edit makes one) is shown as
/// the dropdown shows it (`kit::unlisted`), "(custom)" for an object or a
/// list, where the QML printed JavaScript's `String()` of it. The kernel's
/// layout is printed as "undefined" when the session reports what apps are
/// told and not what the kernel reported, as the QML printed it; ShojiWM
/// added both in one commit (8a641694), so no session does that.
pub fn subpixel_status(
    output: Option<&LiveOutput>,
    settings: &Value,
    pending: bool,
) -> Option<String> {
    let output = output?;
    let Some(told) = output.subpixel.as_deref() else {
        return Some(
            "this ShojiWM does not report subpixel layouts yet: the choice is saved and takes effect once it does"
                .into(),
        );
    };
    if !advertised(output, settings) {
        return Some("not advertised while this display is disabled".into());
    }
    if subpixel_mismatch(Some(output), settings, pending) {
        let saved = match display_setting(settings, &output.name, "subpixel") {
            None | Some(Value::Null) => "detected".to_owned(),
            Some(saved) => kit::unlisted(saved),
        };
        return Some(format!(
            "saved {saved}, but apps are told {told}: the running session config does not forward it"
        ));
    }
    Some(format!(
        "apps are told {told}  ·  kernel reported {}  ·  physical order, before any rotation  ·  read by fcft apps such as foot; fontconfig apps follow its rgba setting",
        output.detected_subpixel.as_deref().unwrap_or("undefined")
    ))
}

/// The subpixel dropdown's options (value, label): "detected (...)", which
/// is null and names what the kernel reported, then the layouts by the
/// names the compositor's config takes (DisplaysPage.qml:739-753).
pub fn subpixel_options(output: Option<&LiveOutput>) -> Vec<(Value, String)> {
    let detected = output
        .and_then(|output| output.detected_subpixel.as_deref())
        .filter(|detected| !detected.is_empty())
        .unwrap_or("not reported");
    let mut options = vec![(Value::Null, format!("detected ({detected})"))];
    options.extend(
        [
            ("horizontal RGB (most LCD panels)", "horizontal-rgb"),
            ("horizontal BGR", "horizontal-bgr"),
            ("vertical RGB", "vertical-rgb"),
            ("vertical BGR", "vertical-bgr"),
            ("none (greyscale in apps that honour it)", "none"),
            ("unknown (apps use their own setting)", "unknown"),
        ]
        .map(|(label, value)| (Value::from(value), label.to_owned())),
    );
    options
}

/// What the subpixel dropdown shows as chosen: the saved layout, null while
/// none is (DisplaysPage.qml:754-756).
pub fn subpixel_current(output: Option<&LiveOutput>, settings: &Value) -> Value {
    output
        .and_then(|output| display_setting(settings, &output.name, "subpixel"))
        .cloned()
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrange::tests::FIXTURE;
    use crate::arrange::tests::OUTPUTS;
    use crate::arrange::tests::{find, fixture, shown};
    use crate::arrange::{Fits, HdmiLink, parse_geometry};

    fn mode(width: i64, height: i64, refresh_rate: f64, clock_khz: Option<f64>) -> Mode {
        Mode {
            width,
            height,
            refresh_rate,
            clock_khz,
            fits: None,
        }
    }

    /// Settings with HDR saved as `hdr` for the TV.
    fn tv_hdr(hdr: Value) -> Value {
        json!({"displays": {"HDMI-A-3": {"hdr": hdr}}})
    }

    fn link(tmds: Option<f64>, gbps: Option<f64>) -> LiveOutput {
        let mut output = find(&fixture(), "HDMI-A-3").clone();
        output.hdmi = Some(HdmiLink {
            standard: Some("HDMI 2.1".into()),
            max_tmds_khz: tmds,
            max_bandwidth_gbps: gbps,
        });
        output
    }

    #[test]
    fn the_bandwidth_and_the_fit_are_the_qmls() {
        let outputs = fixture();
        let tv = find(&outputs, "HDMI-A-3");
        let four_k = mode(3840, 2160, 60.0, Some(594000.0));
        let full_hd = mode(1920, 1080, 60.0, Some(148500.0));
        let no_clock = mode(1920, 1080, 60.0, None);
        assert_eq!(mode_bandwidth_gbps(&four_k, 8), Some(17.82));
        assert_eq!(mode_bandwidth_gbps(&four_k, 10), Some(22.275));
        assert_eq!(mode_bandwidth_gbps(&full_hd, 8), Some(4.455));
        assert_eq!(mode_bandwidth_gbps(&full_hd, 10), Some(5.56875));
        assert_eq!(mode_bandwidth_gbps(&no_clock, 8), None);
        // By TMDS: 594000 at 8, 742500 at 10, 185625 at 10.
        assert_eq!(mode_fits(tv, &four_k, 8), Some(true));
        assert_eq!(mode_fits(tv, &four_k, 10), Some(false));
        assert_eq!(mode_fits(tv, &full_hd, 8), Some(true));
        assert_eq!(mode_fits(tv, &full_hd, 10), Some(true));
        assert_eq!(mode_fits(tv, &no_clock, 8), None);
        assert_eq!(mode_fits(tv, &no_clock, 10), None);
        // 480000.4 * 10 / 8 is 600000.5, which rounds up, over 600000.
        assert_eq!(
            mode_fits(tv, &mode(1, 1, 60.0, Some(480000.4)), 10),
            Some(false)
        );
        assert_eq!(
            mode_fits(tv, &mode(1, 1, 60.0, Some(480000.0)), 10),
            Some(true)
        );
        // By bandwidth only: 1188000 kHz at 10 is 44.55 Gbps, under 48;
        // 1485000 is 55.6875, over it; 594000 at 8 is 17.82, over 9.
        let frl = link(None, Some(48.0));
        assert_eq!(
            mode_bandwidth_gbps(&mode(1, 1, 60.0, Some(1188000.0)), 10),
            Some(44.55)
        );
        assert_eq!(
            mode_fits(&frl, &mode(3840, 2160, 120.0, Some(1188000.0)), 10),
            Some(true)
        );
        assert_eq!(
            mode_fits(&frl, &mode(7680, 4320, 30.0, Some(1485000.0)), 10),
            Some(false)
        );
        assert_eq!(mode_fits(&link(None, Some(9.0)), &four_k, 8), Some(false));
        // Neither number, or no link: unknown.
        assert_eq!(mode_fits(&link(None, None), &four_k, 8), None);
        assert_eq!(
            mode_fits(
                find(&outputs, "eDP-1"),
                &mode(1920, 1080, 60.0, Some(138500.0)),
                10
            ),
            None
        );
        // A TMDS ceiling decides even when the bandwidth would not (O6).
        assert_eq!(
            mode_fits(&link(Some(600000.0), Some(48.0)), &four_k, 10),
            Some(false)
        );
    }

    #[test]
    fn the_best_fitting_mode_is_the_largest_then_fastest_that_fits() {
        let outputs = fixture();
        let tv = find(&outputs, "HDMI-A-3");
        assert_eq!(
            best_fitting_mode(tv, 10),
            Some(&mode(3840, 2160, 30.0, Some(297000.0)))
        );
        assert_eq!(
            best_fitting_mode(tv, 8),
            Some(&mode(3840, 2160, 60.0, Some(594000.0)))
        );
        assert_eq!(best_fitting_mode(find(&outputs, "eDP-1"), 10), None);
    }

    #[test]
    fn same_mode_rounds_the_rate_only() {
        assert!(same_mode(
            &mode(1920, 1080, 59.94, None),
            &mode(1920, 1080, 60.0, None)
        ));
        assert!(!same_mode(
            &mode(1920, 1080, 59.4, None),
            &mode(1920, 1080, 60.0, None)
        ));
        assert!(same_mode(&mode(1, 1, 60.5, None), &mode(1, 1, 61.0, None)));
        assert!(!same_mode(
            &mode(1080, 1920, 60.0, None),
            &mode(1920, 1080, 60.0, None)
        ));
    }

    /// The plan's TV case: HDMI-A-3 running 1920x1080@60 with HDR, and the
    /// 4K modes at 60 and 50 hidden at 10 bits on a 600 MHz TMDS link.
    #[test]
    fn the_tv_hides_what_its_link_cannot_carry_at_ten_bits() {
        let outputs = fixture();
        let tv = Some(find(&outputs, "HDMI-A-3"));
        let options = mode_options(tv, &tv_hdr(json!(true)));
        let want: [(&str, Value); 15] = [
            ("best (auto)", json!("best")),
            ("3840x2160 @ 30Hz   11.1 Gbps", json!(30)),
            ("3840x2160 @ 25Hz   11.1 Gbps", json!(25)),
            ("3840x2160 @ 24Hz   11.1 Gbps", json!(24)),
            ("2560x1440 @ 60Hz   9.1 Gbps", json!(59.951)),
            ("1920x1080 @ 120Hz   11.1 Gbps", json!(120)),
            ("1920x1080 @ 60Hz   5.6 Gbps", json!(60)),
            ("1920x1080 @ 50Hz   5.6 Gbps", json!(50)),
            ("1920x1080 @ 30Hz   2.8 Gbps", json!(30)),
            ("1920x1080 @ 24Hz   2.8 Gbps", json!(24)),
            ("1280x720 @ 60Hz   2.8 Gbps", json!(60)),
            ("1280x720 @ 50Hz   2.8 Gbps", json!(50)),
            ("720x576 @ 50Hz   1.0 Gbps", json!(50)),
            ("720x480 @ 60Hz   1.0 Gbps", json!(59.94)),
            ("640x480 @ 60Hz   0.9 Gbps", json!(59.94)),
        ];
        assert_eq!(options.len(), want.len());
        for ((value, label), (want_label, want_rate)) in options.iter().zip(&want) {
            assert_eq!(label, want_label);
            if label != "best (auto)" {
                assert!(
                    kit::same(&value["refreshRate"], want_rate),
                    "{label}: {value}"
                );
            }
        }
        assert_eq!(options[0].0, json!("best"));
        assert!(kit::same(
            &options[4].0,
            &json!({"width": 2560, "height": 1440, "refreshRate": 59.951})
        ));
        // Saved 1920x1080@60: the store writes 60, as the QML did
        // (store.rs, tidy); 60.0 is the same setting (kit::same).
        let saved = json!({"displays": {"HDMI-A-3": {"hdr": true,
            "resolution": {"refreshRate": 60.0, "height": 1080, "width": 1920}}}});
        assert_eq!(
            shown(&options, &mode_current(tv, &saved)),
            "1920x1080 @ 60Hz   5.6 Gbps"
        );
        // HDR off: 17, the 4K modes at 60 and 50 first.
        let options = mode_options(tv, &tv_hdr(json!(false)));
        let labels: Vec<&str> = options.iter().map(|(_, label)| label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "best (auto)",
                "3840x2160 @ 60Hz   17.8 Gbps",
                "3840x2160 @ 50Hz   17.8 Gbps",
                "3840x2160 @ 30Hz   8.9 Gbps",
                "3840x2160 @ 25Hz   8.9 Gbps",
                "3840x2160 @ 24Hz   8.9 Gbps",
                "2560x1440 @ 60Hz   7.2 Gbps",
                "1920x1080 @ 120Hz   8.9 Gbps",
                "1920x1080 @ 60Hz   4.5 Gbps",
                "1920x1080 @ 50Hz   4.5 Gbps",
                "1920x1080 @ 30Hz   2.2 Gbps",
                "1920x1080 @ 24Hz   2.2 Gbps",
                "1280x720 @ 60Hz   2.2 Gbps",
                "1280x720 @ 50Hz   2.2 Gbps",
                "720x576 @ 50Hz   0.8 Gbps",
                "720x480 @ 60Hz   0.8 Gbps",
                "640x480 @ 60Hz   0.8 Gbps",
            ]
        );
        assert_eq!(
            shown(&options, &mode_current(tv, &tv_hdr(json!(false)))),
            "best (auto)"
        );
        // Matched exactly: a saved 59.94 is not the 60 Hz option.
        let saved = json!({"displays": {"HDMI-A-3": {
            "resolution": {"width": 1920, "height": 1080, "refreshRate": 59.94}}}});
        assert_eq!(shown(&options, &mode_current(tv, &saved)), "(custom)");
        // Nor is a mode hidden at 10 bits.
        let saved = json!({"displays": {"HDMI-A-3": {"hdr": true,
            "resolution": {"width": 3840, "height": 2160, "refreshRate": 60}}}});
        let options = mode_options(tv, &saved);
        assert_eq!(shown(&options, &mode_current(tv, &saved)), "(custom)");
        // A stored null is null; no output has no options.
        let saved = json!({"displays": {"HDMI-A-3": {"resolution": null}}});
        assert_eq!(mode_current(tv, &saved), Value::Null);
        assert_eq!(shown(&options, &Value::Null), "—");
        assert_eq!(mode_options(None, &saved), Vec::new());
        assert_eq!(mode_current(None, &saved), json!("best"));
    }

    #[test]
    fn a_mode_that_does_not_fit_is_dropped_before_it_is_counted() {
        let mut tv = find(&fixture(), "HDMI-A-3").clone();
        tv.available_modes = vec![
            mode(3840, 2160, 60.0, Some(594000.0)),
            mode(3840, 2160, 59.997, Some(470000.0)),
            mode(3840, 2160, 59.9, Some(400000.0)),
            mode(1920, 1080, 60.0, Some(148500.0)),
        ];
        let options = mode_options(Some(&tv), &tv_hdr(json!(true)));
        let labels: Vec<&str> = options.iter().map(|(_, label)| label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "best (auto)",
                "3840x2160 @ 60Hz   17.6 Gbps",
                "1920x1080 @ 60Hz   5.6 Gbps"
            ]
        );
        assert!(kit::same(
            &options[1].0,
            &json!({"width": 3840, "height": 2160, "refreshRate": 59.997})
        ));
    }

    #[test]
    fn an_older_session_offers_every_mode() {
        let mut reply: Value = serde_json::from_str(FIXTURE).unwrap();
        for output in reply["outputs"].as_object_mut().unwrap().values_mut() {
            let output = output.as_object_mut().unwrap();
            output.remove("hdmi");
            for mode in output["availableModes"].as_array_mut().unwrap() {
                mode.as_object_mut().unwrap().remove("clockKhz");
            }
        }
        let outputs = parse_geometry(&reply).unwrap();
        let tv = Some(find(&outputs, "HDMI-A-3"));
        let options = mode_options(tv, &tv_hdr(json!(true)));
        // 21 modes, of 16 sizes and whole rates, none hidden at 10 bits,
        // no Gbps (worked case "old session: TV modes").
        assert_eq!(options.len(), 1 + 16);
        assert_eq!(options[1].1, "3840x2160 @ 60Hz");
        assert_eq!(options[2].1, "3840x2160 @ 50Hz");
        assert!(options.iter().all(|(_, label)| !label.contains("Gbps")));
        assert_eq!(link_line(tv, &tv_hdr(json!(true))), None);
    }

    #[test]
    fn hdr_needs_ten_bits_only_when_saved_as_true() {
        let outputs = fixture();
        let tv = Some(find(&outputs, "HDMI-A-3"));
        assert_eq!(required_bpc(&tv_hdr(json!(true)), tv), 10);
        assert_eq!(required_bpc(&tv_hdr(json!(false)), tv), 8);
        assert_eq!(required_bpc(&tv_hdr(json!("true")), tv), 8);
        assert_eq!(required_bpc(&tv_hdr(json!(1)), tv), 8);
        assert_eq!(required_bpc(&json!({}), tv), 8);
        assert_eq!(
            required_bpc(&tv_hdr(json!(true)), Some(find(&outputs, "eDP-1"))),
            8
        );
        assert_eq!(required_bpc(&tv_hdr(json!(true)), None), 8);
        // The switch: shown for an HDR display, or while HDR is saved on.
        assert!(hdr_switch_shown(tv, &json!({})));
        assert!(!hdr_switch_shown(Some(find(&outputs, "eDP-1")), &json!({})));
        let mut old = find(&outputs, "HDMI-A-3").clone();
        old.hdr_supported = false;
        assert!(hdr_switch_shown(Some(&old), &tv_hdr(json!(true))));
        assert!(!hdr_switch_shown(Some(&old), &tv_hdr(json!(false))));
        assert!(!hdr_switch_shown(None, &tv_hdr(json!(true))));
    }

    #[test]
    fn turning_hdr_on_steps_a_mode_down_only_when_it_does_not_fit() {
        let outputs = fixture();
        let tv = find(&outputs, "HDMI-A-3");
        // Against the live compositor: its resolution has no clock, so
        // nothing is known not to fit and nothing steps down (CRITIQUE 1
        // #1), 4K@60 included.
        let live = mode(3840, 2160, 60.0, None);
        assert_eq!(
            hdr_toggle(Some(tv), Some(&live), true),
            HdrToggle {
                patch: vec![("hdr", json!(true))],
                note: Note::Keep,
            }
        );
        // The QML's maths, with a clock in the resolution, which the
        // compositor never sends there (running_mode finds one).
        let four_k = mode(3840, 2160, 60.0, Some(594000.0));
        let toggle = hdr_toggle(Some(tv), Some(&four_k), true);
        assert_eq!(toggle.patch[0], ("hdr", json!(true)));
        assert_eq!(toggle.patch[1].0, "resolution");
        assert!(kit::same(
            &toggle.patch[1].1,
            &json!({"width": 3840, "height": 2160, "refreshRate": 30})
        ));
        assert_eq!(toggle.patch.len(), 2);
        assert_eq!(
            toggle.note,
            Note::Set("3840x2160@60 needs 22.3 Gbps at 10-bit; dropped to 3840x2160@30".into())
        );
        // Fits already: the note stays.
        let fits = mode(1920, 1080, 60.0, Some(148500.0));
        assert_eq!(
            hdr_toggle(Some(tv), Some(&fits), true),
            HdrToggle {
                patch: vec![("hdr", json!(true))],
                note: Note::Keep,
            }
        );
        // Nothing fits: HDR goes on anyway.
        let mut only = tv.clone();
        only.available_modes = vec![four_k.clone()];
        assert_eq!(hdr_toggle(Some(&only), Some(&four_k), true).patch.len(), 1);
        // The best that fits is another timing of the same size and rounded
        // rate (59.997, 587500 kHz at 10 bits): sameMode keeps it from being
        // stepped to, and HDR goes on at 4K@60, which needs 742500 (QML
        // :709, parity; spec.md Q1).
        only.available_modes = vec![four_k.clone(), mode(3840, 2160, 59.997, Some(470000.0))];
        assert_eq!(
            hdr_toggle(Some(&only), Some(&four_k), true),
            HdrToggle {
                patch: vec![("hdr", json!(true))],
                note: Note::Keep,
            }
        );
        // Off clears the note; no output still patches.
        assert_eq!(
            hdr_toggle(Some(tv), Some(&four_k), false),
            HdrToggle {
                patch: vec![("hdr", json!(false))],
                note: Note::Clear,
            }
        );
        assert_eq!(hdr_toggle(None, None, true).note, Note::Keep);
        assert_eq!(HDR_NOTE_LEAD, "mode changed for HDR:  ");
    }

    #[test]
    fn the_running_mode_is_found_with_its_clock() {
        let outputs = fixture();
        let tv = find(&outputs, "HDMI-A-3");
        assert_eq!(
            running_mode(tv),
            Some(&mode(1920, 1080, 60.0, Some(148500.0)))
        );
        // Then the step-down works: 4K@60 running.
        let mut running = tv.clone();
        running.resolution = Some(mode(3840, 2160, 60.0, None));
        let current = running_mode(&running).cloned();
        assert_eq!(current, Some(mode(3840, 2160, 60.0, Some(594000.0))));
        assert_eq!(
            hdr_toggle(Some(&running), current.as_ref(), true)
                .patch
                .len(),
            2
        );
        // Turned by 90: the resolution is 1080x1920, the mode 1920x1080.
        let mut turned = tv.clone();
        turned.transform = Some("rotate-90".into());
        turned.resolution = Some(mode(1080, 1920, 60.0, None));
        assert_eq!(
            running_mode(&turned),
            Some(&mode(1920, 1080, 60.0, Some(148500.0)))
        );
        turned.transform = Some("flipped-270".into());
        assert_eq!(
            running_mode(&turned),
            Some(&mode(1920, 1080, 60.0, Some(148500.0)))
        );
        turned.transform = Some("rotate-180".into());
        assert_eq!(running_mode(&turned), None);
        // Two of that size and rate with other clocks: unknown.
        let mut twice = tv.clone();
        twice
            .available_modes
            .push(mode(1920, 1080, 60.0, Some(148352.0)));
        assert_eq!(running_mode(&twice), None);
        // The same clock twice is one mode.
        twice.available_modes.pop();
        twice
            .available_modes
            .push(mode(1920, 1080, 60.0, Some(148500.0)));
        assert_eq!(
            running_mode(&twice),
            Some(&mode(1920, 1080, 60.0, Some(148500.0)))
        );
        // Not to the bit, or no resolution: none.
        let mut other = tv.clone();
        other.resolution = Some(mode(1920, 1080, 59.95, None));
        assert_eq!(running_mode(&other), None);
        other.resolution = None;
        assert_eq!(running_mode(&other), None);
    }

    #[test]
    fn the_subpixel_status_says_what_apps_are_told() {
        let outputs = fixture();
        let none = json!({});
        let told = "apps are told unknown  ·  kernel reported unknown  ·  physical order, before any rotation  ·  read by fcft apps such as foot; fontconfig apps follow its rgba setting";
        let edp = Some(find(&outputs, "eDP-1"));
        assert!(!subpixel_mismatch(edp, &none, false));
        assert_eq!(subpixel_status(edp, &none, false).as_deref(), Some(told));
        let rgb = json!({"displays": {"eDP-1": {"subpixel": "horizontal-rgb"}}});
        assert!(subpixel_mismatch(edp, &rgb, false));
        assert_eq!(
            subpixel_status(edp, &rgb, false).as_deref(),
            Some(
                "saved horizontal-rgb, but apps are told unknown: the running session config does not forward it"
            )
        );
        // Pending a reply: no mismatch shown.
        assert!(!subpixel_mismatch(edp, &rgb, true));
        assert_eq!(subpixel_status(edp, &rgb, true).as_deref(), Some(told));
        // A saved null is the kernel's; a saved value that is not text
        // mismatches.
        let null = json!({"displays": {"eDP-1": {"subpixel": null}}});
        assert!(!subpixel_mismatch(edp, &null, false));
        let odd = json!({"displays": {"eDP-1": {"subpixel": {"a": 1}}}});
        assert!(subpixel_mismatch(edp, &odd, false));
        assert_eq!(
            subpixel_status(edp, &odd, false).as_deref(),
            Some(
                "saved (custom), but apps are told unknown: the running session config does not forward it"
            )
        );
        assert_eq!(subpixel_current(edp, &rgb), json!("horizontal-rgb"));
        assert_eq!(subpixel_current(edp, &none), Value::Null);
        assert_eq!(subpixel_current(None, &rgb), Value::Null);
        // Told what was saved.
        let mut told_rgb = find(&outputs, "eDP-1").clone();
        told_rgb.subpixel = Some("horizontal-rgb".into());
        assert!(!subpixel_mismatch(Some(&told_rgb), &rgb, false));
        assert!(
            subpixel_status(Some(&told_rgb), &rgb, false)
                .unwrap()
                .starts_with("apps are told horizontal-rgb  ·  kernel reported unknown  ·  ")
        );
        // Disabled and not mirrored: not advertised, so no mismatch.
        let mut dp_off = find(&outputs, "DP-1").clone();
        dp_off.enabled = false;
        let dp = Some(&dp_off);
        let dp_rgb = json!({"displays": {"DP-1": {"subpixel": "horizontal-rgb"}}});
        assert!(!subpixel_mismatch(dp, &dp_rgb, false));
        assert_eq!(
            subpixel_status(dp, &dp_rgb, false).as_deref(),
            Some("not advertised while this display is disabled")
        );
        // Mirrored: enabled false from the compositor, but still advertised.
        let mirrored =
            json!({"displays": {"DP-1": {"mirror": "eDP-1", "subpixel": "horizontal-rgb"}}});
        assert!(advertised(&dp_off, &mirrored));
        assert!(subpixel_mismatch(dp, &mirrored, false));
        assert!(!advertised(
            &dp_off,
            &json!({"displays": {"DP-1": {"mirror": ""}}})
        ));
        // No output: nothing.
        assert!(!subpixel_mismatch(None, &rgb, false));
        assert_eq!(subpixel_status(None, &rgb, false), None);
        // The options, with what the kernel reported.
        let labels = |options: Vec<(Value, String)>| -> Vec<String> {
            options.into_iter().map(|(_, label)| label).collect()
        };
        assert_eq!(
            labels(subpixel_options(edp)),
            [
                "detected (unknown)",
                "horizontal RGB (most LCD panels)",
                "horizontal BGR",
                "vertical RGB",
                "vertical BGR",
                "none (greyscale in apps that honour it)",
                "unknown (apps use their own setting)",
            ]
        );
        let values: Vec<Value> = subpixel_options(edp)
            .into_iter()
            .map(|(value, _)| value)
            .collect();
        assert_eq!(
            values,
            [
                Value::Null,
                json!("horizontal-rgb"),
                json!("horizontal-bgr"),
                json!("vertical-rgb"),
                json!("vertical-bgr"),
                json!("none"),
                json!("unknown"),
            ]
        );
        assert_eq!(subpixel_options(None)[0].1, "detected (not reported)");
    }

    #[test]
    fn an_older_session_does_not_report_subpixels() {
        let mut old = find(&fixture(), "eDP-1").clone();
        old.subpixel = None;
        old.detected_subpixel = None;
        let rgb = json!({"displays": {"eDP-1": {"subpixel": "horizontal-rgb"}}});
        assert!(!subpixel_mismatch(Some(&old), &rgb, false));
        assert_eq!(
            subpixel_status(Some(&old), &rgb, false).as_deref(),
            Some(
                "this ShojiWM does not report subpixel layouts yet: the choice is saved and takes effect once it does"
            )
        );
        assert_eq!(subpixel_options(Some(&old))[0].1, "detected (not reported)");
        old.detected_subpixel = Some(String::new());
        assert_eq!(subpixel_options(Some(&old))[0].1, "detected (not reported)");
    }

    #[test]
    fn the_link_line_says_what_the_link_carries() {
        let outputs = fixture();
        let tv = Some(find(&outputs, "HDMI-A-3"));
        assert_eq!(
            link_line(tv, &tv_hdr(json!(true))).as_deref(),
            Some("link:  HDMI 2.0  ·  18.0 Gbps  ·  600 MHz TMDS  ·  10-bit (HDR)")
        );
        assert_eq!(
            link_line(tv, &tv_hdr(json!(false))).as_deref(),
            Some("link:  HDMI 2.0  ·  18.0 Gbps  ·  600 MHz TMDS  ·  8-bit")
        );
        assert_eq!(link_line(Some(find(&outputs, "eDP-1")), &json!({})), None);
        assert_eq!(link_line(None, &json!({})), None);
        let mut odd = find(&outputs, "HDMI-A-3").clone();
        odd.hdmi = Some(HdmiLink {
            standard: None,
            max_tmds_khz: Some(340000.0),
            max_bandwidth_gbps: Some(10.200000762939453),
        });
        assert_eq!(
            link_line(Some(&odd), &tv_hdr(json!(true))).as_deref(),
            Some("link:    ·  10.2 Gbps  ·  340 MHz TMDS  ·  10-bit (HDR)")
        );
        odd.hdmi = Some(HdmiLink {
            standard: Some("HDMI 2.1".into()),
            max_tmds_khz: None,
            max_bandwidth_gbps: None,
        });
        assert_eq!(
            link_line(Some(&odd), &json!({})).as_deref(),
            Some("link:  HDMI 2.1  ·  8-bit")
        );
    }

    /// The compositor's answer, when the reply has it, is taken both ways
    /// (M2): a mode the page's sums say does not fit is offered when it says
    /// it fits, and one they say fits is hidden when it says not.
    #[test]
    fn the_compositors_fit_wins_over_the_pages_sums() {
        let outputs = parse_geometry(&serde_json::from_str(OUTPUTS).unwrap()).unwrap();
        let tv = find(&outputs, "HDMI-A-3").clone();
        let four_k = tv.available_modes[0].clone();
        assert_eq!(mode_fits(&tv, &four_k, 10), Some(false));
        assert_eq!(mode_fits(&tv, &four_k, 8), Some(true));
        let mut said = tv.clone();
        said.available_modes[0].fits = Some(Fits {
            bpc8: Some(Some(true)),
            bpc10: Some(Some(true)),
        });
        let full_hd = said
            .available_modes
            .iter()
            .position(|mode| (mode.width, mode.refresh_rate) == (1920, 60.0))
            .unwrap();
        said.available_modes[full_hd].fits = Some(Fits {
            bpc8: Some(Some(false)),
            bpc10: Some(Some(false)),
        });
        assert_eq!(mode_fits(&said, &said.available_modes[0], 10), Some(true));
        assert_eq!(
            mode_fits(&said, &said.available_modes[full_hd], 8),
            Some(false)
        );
        let hdr = tv_hdr(json!(true));
        let labels: Vec<String> = mode_options(Some(&said), &hdr)
            .into_iter()
            .map(|(_, label)| label)
            .collect();
        assert!(
            labels.contains(&"3840x2160 @ 60Hz   22.3 Gbps".to_owned()),
            "{labels:?}"
        );
        // 1080p at 60 is hidden; 59.94 takes its place (filtered before
        // the rates are counted, CRITIQUE 1 #11).
        let values: Vec<Value> = mode_options(Some(&said), &hdr)
            .into_iter()
            .map(|(value, _)| value)
            .collect();
        let sixty = json!({"width": 1920, "height": 1080, "refreshRate": 60});
        assert!(
            !values.iter().any(|value| kit::same(value, &sixty)),
            "{values:?}"
        );
        let tv_values: Vec<Value> = mode_options(Some(&tv), &hdr)
            .into_iter()
            .map(|(value, _)| value)
            .collect();
        assert!(tv_values.iter().any(|value| kit::same(value, &sixty)));
        // A null is unknown, and an unknown mode is offered.
        said.available_modes[0].fits = Some(Fits {
            bpc8: Some(None),
            bpc10: Some(None),
        });
        assert_eq!(mode_fits(&said, &said.available_modes[0], 10), None);
        // With the reply's fits as they are, the list is the page's own.
        let page: Vec<(Value, String)> = mode_options(Some(&tv), &hdr);
        let mut plain = tv.clone();
        plain
            .available_modes
            .iter_mut()
            .for_each(|mode| mode.fits = None);
        assert_eq!(page, mode_options(Some(&plain), &hdr));
        assert_eq!(page.len(), 15);
        assert_eq!(mode_options(Some(&tv), &json!({})).len(), 17);
    }

    /// Q1: the step-down works from the mode the output runs, the reply's
    /// `runningMode`, else found among its modes.
    #[test]
    fn hdr_steps_the_running_mode_down_when_it_does_not_fit() {
        let reply: Value =
            serde_json::from_str(include_str!("fixtures/outputs-tv4k.json")).unwrap();
        let outputs = parse_geometry(&reply).unwrap();
        let tv = find(&outputs, "HDMI-A-3");
        let current = tv.current_mode.as_ref().unwrap();
        assert_eq!(current.clock_khz, Some(594000.0));
        let toggle = hdr_toggle(Some(tv), Some(current), true);
        assert_eq!(
            toggle.patch,
            vec![
                ("hdr", json!(true)),
                (
                    "resolution",
                    json!({"width": 3840, "height": 2160, "refreshRate": 30.0})
                )
            ]
        );
        assert_eq!(
            toggle.note,
            Note::Set("3840x2160@60 needs 22.3 Gbps at 10-bit; dropped to 3840x2160@30".into())
        );
        // An older session's: the same, by running_mode.
        let mut older = tv.clone();
        older.current_mode = None;
        older
            .available_modes
            .iter_mut()
            .for_each(|mode| mode.fits = None);
        let found = running_mode(&older).unwrap();
        assert_eq!(hdr_toggle(Some(&older), Some(found), true), toggle);
    }

    /// A session of revision 6 gives the mode an output runs no clock when
    /// two listed modes of its size and rate have different ones, and says
    /// whether it fits when both agree (`runningMode`, ipc-contract.md
    /// 2.1). One that does not fit is stepped down, and the note has no
    /// rate to say: it once said "needs 0.0 Gbps".
    #[test]
    fn the_hdr_note_of_a_mode_with_no_clock_names_no_rate() {
        let reply: Value =
            serde_json::from_str(include_str!("fixtures/outputs-tv4k.json")).unwrap();
        let outputs = parse_geometry(&reply).unwrap();
        let tv = find(&outputs, "HDMI-A-3");
        let twins = Mode {
            clock_khz: None,
            fits: Some(Fits {
                bpc8: Some(Some(true)),
                bpc10: Some(Some(false)),
            }),
            ..tv.current_mode.clone().unwrap()
        };
        let toggle = hdr_toggle(Some(tv), Some(&twins), true);
        assert_eq!(
            toggle.note,
            Note::Set(
                "3840x2160@60 does not fit the link at 10-bit; dropped to 3840x2160@30".into()
            )
        );
        assert_eq!(toggle.patch.len(), 2, "stepped down as with a clock");
    }

    #[test]
    fn the_saved_mode_is_an_entry_of_its_own_when_no_option_is_it() {
        let outputs = fixture();
        let tv = find(&outputs, "HDMI-A-3");
        let saved = |resolution: Value, hdr: bool| json!({"displays": {"HDMI-A-3": {"resolution": resolution, "hdr": hdr}}});
        let odd = saved(
            json!({"width": 1920, "height": 1080, "refreshRate": 59.94}),
            false,
        );
        let options = mode_options(Some(tv), &odd);
        assert_eq!(
            saved_mode_entry(Some(tv), &odd, &options),
            Some((
                json!({"width": 1920, "height": 1080, "refreshRate": 59.94}),
                "1920x1080 @ 59.94Hz   saved".to_owned()
            ))
        );
        let hidden = saved(
            json!({"width": 3840, "height": 2160, "refreshRate": 60}),
            true,
        );
        let options = mode_options(Some(tv), &hidden);
        assert_eq!(
            saved_mode_entry(Some(tv), &hidden, &options).map(|(_, label)| label),
            Some("3840x2160 @ 60Hz   saved, over the link at 10-bit".to_owned())
        );
        // Listed: no entry; "best", nothing saved or no output: none.
        let listed = saved(
            json!({"width": 1920, "height": 1080, "refreshRate": 60}),
            false,
        );
        let options = mode_options(Some(tv), &listed);
        assert_eq!(saved_mode_entry(Some(tv), &listed, &options), None);
        let best = saved(json!("best"), false);
        assert_eq!(saved_mode_entry(Some(tv), &best, &options), None);
        assert_eq!(saved_mode_entry(Some(tv), &json!({}), &options), None);
        assert_eq!(saved_mode_entry(None, &odd, &options), None);
    }
}
