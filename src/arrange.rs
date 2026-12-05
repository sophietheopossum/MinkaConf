//! The displays page's arrangement, as numbers: the outputs a reply to
//! `outputs.get` or `debug.geometry` gives, their order, the logical size of
//! each, and what a drag of a tile on the canvas commits
//! (DisplaysPage.qml:116-281), with the canvas's fit (:343-365). No view, no
//! IPC and nothing written: `displays.rs` asks for the reply and writes what
//! [`commit_drag`] returns (`store::Edit::Positions`).
//!
//! Every expression is the QML's, its operations in the QML's order, so a
//! result is the double the QML's is. Where the QML read a field of the
//! reply, the field may be missing here (an older session's reply,
//! [`parse_geometry`]) and a missing one never loses the other outputs.
//!
//! What a commit does that the QML's did not (slice10/spec.md section 5.4):
//! the QML's commit could leave the dragged output overlapping another,
//! after its 16 passes of pushing out, or after rounding a position of a
//! fractional logical size into its neighbour. Here no commit does:
//! - overlaps are tested in the sizes the compositor lays outputs out
//!   with, the logical sizes rounded up ([`LiveOutput::layout_size`];
//!   smithay/src/desktop/space/mod.rs:384-400, `to_i32_ceil`);
//! - the QML's push-out runs first, in its fractional sizes, and is kept
//!   when the commit it rounds to leaves the dragged output clear in those
//!   sizes. Otherwise it runs again from the drop, in layout sizes.
//!   Snapping and centring keep the fractions. The two sizes are the same
//!   for whole sizes, which hers are (1536x864, 1920x515, 1920x1080);
//! - a drop still overlapping after that goes back where the drag started,
//!   or, if that overlaps too, to the right of the others ([`Outcome`]);
//! - after rounding, the integers are checked again.
//!
//! So wherever the QML's commit left the dragged output clear, a commit
//! here is the QML's, to the bit. Of 9,000 random drops run through the
//! QML's own code as well (slice10/oracle, slice10/builder and
//! slice10/checker, under node, 29/11/2026), the QML's commit left the
//! dragged output overlapping in 197 and these in none, and every other
//! was the QML's to the bit, the 3,351 with fractional sizes included. In
//! node, the reference model (slice10/oracle/proposed.js) was the QML's
//! for all 642,458 clean commits of 800,000 drops aimed at edges
//! (slice10/fixer/exact.js).
//!
//! No commit leaves the dragged output overlapping another, and none makes
//! two other outputs overlap that did not overlap in the working copy. They
//! can overlap there: after a scale change (O3), a release that did not
//! commit (O11), or an output coming back into the layout (O17). A commit
//! then writes that overlap, rounded.
//!
//! "CRITIQUE 1" is the port plan's first critique; the oddities O1-O18 are
//! the QML's behaviours kept as they were, and Q1-Q4 the questions for her,
//! listed in slice10/spec.md section 10 and the slice 10 reports.

use crate::kit::{self, Reading};
use crate::store;
use crate::xkb;
use serde_json::Value;
use std::collections::BTreeMap;

/// A position in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A size in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// A mode as debug.geometry reports it (ShojiWM window_model.rs:707-721).
#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    pub width: i64,
    pub height: i64,
    /// Hz, as the compositor has it: millihertz / 1000 (state.rs:3899).
    pub refresh_rate: f64,
    /// The pixel clock in kHz. None for null, missing or 0: every use of it
    /// in the QML is a truthiness test (DisplaysPage.qml:79, :87).
    pub clock_khz: Option<f64>,
    /// What the compositor says of the mode on its link (`outputs.get`,
    /// revision 6): None from a session that does not say (debug.geometry).
    pub fits: Option<Fits>,
}

/// Whether a mode fits the output's link at 8 and at 10 bits per component,
/// as the compositor works it out (`fits8`, `fits10`: its config's copy of
/// `HdmiLinkCapability::mode_fits`, ShojiWM drm_metadata.rs:370-387, pinned
/// to it by a test there). The outer `None` is a key the reply does not
/// have, the inner one a null: the compositor does not know.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fits {
    pub bpc8: Option<Option<bool>>,
    pub bpc10: Option<Option<bool>>,
}

impl Fits {
    /// The compositor's answer at `bpc`, if it gave one for it: `Some(None)`
    /// for "unknown". Only 8 and 10 are asked.
    pub fn at(self, bpc: u32) -> Option<Option<bool>> {
        match bpc {
            8 => self.bpc8,
            10 => self.bpc10,
            _ => None,
        }
    }
}

/// What the session's config asked of an output (`outputs.get`'s
/// `configured`, `mirrorOf` and `forcedOff`, revision 6), or what the page
/// works out for an older session ([`placement`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Placement {
    /// Part of the desktop.
    Extend,
    /// Showing another output's picture, `source` (CRITIQUE 1 #8).
    Mirror { source: Option<String> },
    /// Off: by its settings, or, `docked`, because HDMI-A-1 is connected,
    /// whatever its settings say (ShojiWM's minka/displays.rs, `DOCK`;
    /// CRITIQUE 1 #5).
    Disabled { docked: bool },
}

/// What an HDMI sink says its link carries (window_model.rs:627-636).
#[derive(Clone, Debug, PartialEq)]
pub struct HdmiLink {
    /// "HDMI 2.1", "HDMI 2.0", "HDMI 1.4" or "HDMI (unknown)".
    pub standard: Option<String>,
    /// kHz; None for null, missing or 0, as [`Mode::clock_khz`]
    /// (DisplaysPage.qml:89, :568).
    pub max_tmds_khz: Option<f64>,
    /// Gbit/s; None for null, missing or 0 (DisplaysPage.qml:91, :566).
    pub max_bandwidth_gbps: Option<f64>,
}

/// One output of a debug.geometry reply (window_model.rs:597-624, made in
/// state.rs:3883-3963).
#[derive(Clone, Debug, PartialEq)]
pub struct LiveOutput {
    /// The connector: the reply's key for it.
    pub name: String,
    pub model: Option<String>,
    /// The compositor's `enabled`, which is whether the output extends the
    /// desktop (state.rs:3999-4001): false for a mirror too, which keeps its
    /// wl_output (CRITIQUE 1 #8).
    pub enabled: bool,
    /// The current mode, in the output's transformed orientation; it never
    /// has a clock (state.rs:3915-3926).
    pub resolution: Option<Mode>,
    pub position: Point,
    pub scale: f64,
    pub transform: Option<String>,
    /// Physical sizes, with clocks on DRM (state.rs:3892-3912).
    pub available_modes: Vec<Mode>,
    /// What wl_output advertises; None when the session does not say
    /// (before ShojiWM 8a641694).
    pub subpixel: Option<String>,
    /// What the kernel reported.
    pub detected_subpixel: Option<String>,
    pub hdr_supported: bool,
    pub hdmi: Option<HdmiLink>,
    /// What the config asked for it; None from a session that does not say.
    pub placement: Option<Placement>,
    /// The listed mode it runs, with its clock and fits (`runningMode`,
    /// revision 6, physical orientation); None when the session does not
    /// say or does not know.
    pub current_mode: Option<Mode>,
    /// The output the compositor keeps on although it is off, because every
    /// output was (`keptOn`, ShojiWM state.rs:4141-4149).
    pub kept_on: bool,
}

impl LiveOutput {
    /// Whether the output takes part in the layout: enabled, with a mode
    /// (`enabledOutputs`, DisplaysPage.qml:42-43).
    pub fn in_layout(&self) -> bool {
        self.enabled && self.resolution.is_some()
    }

    /// The live mode over the live scale, in fractions (`logicalSize`,
    /// DisplaysPage.qml:116-121).
    pub fn logical_size(&self) -> Option<Size> {
        let mode = self.resolution.as_ref()?;
        Some(Size {
            width: mode.width as f64 / self.scale,
            height: mode.height as f64 / self.scale,
        })
    }

    /// The logical size rounded up, as the compositor lays the output out
    /// (smithay/src/desktop/space/mod.rs:384-400). The QML had no such size.
    pub fn layout_size(&self) -> Option<Size> {
        self.logical_size().map(|size| Size {
            width: size.width.ceil(),
            height: size.height.ceil(),
        })
    }
}

/// Every output's working position by its name (`layoutPositions`,
/// DisplaysPage.qml:17-18): where a tile is drawn, a dragged one included.
pub type Layout = BTreeMap<String, Point>;

/// The outputs of a debug.geometry reply, in the QML's order (by name, with
/// `localeCompare`, DisplaysPage.qml:134). `reply` is the result
/// (`{"outputs": {...}, ...}`) or a whole reply line (`{"id": 1, "result":
/// {...}}`, as a `--geometry` file holds it). None when it has no object of
/// outputs (an error, or a reply that is not one), when the QML kept what it
/// had (:125-126); an empty list for `{"outputs": {}}`.
///
/// No field fails the set (CRITIQUE 1 #12): a reply of an older session
/// lacks `subpixel`, `detectedSubpixel`, `hdrSupported`, `hdmi` or the
/// clocks, and [`parse_output`] gives each output what it has. The QML
/// lost the whole reply when an output had no `position` or `name` (:132,
/// :134).
pub fn parse_geometry(reply: &Value) -> Option<Vec<LiveOutput>> {
    let result = match reply.get("outputs") {
        Some(_) => reply,
        None => reply.get("result")?,
    };
    let outputs = result.get("outputs")?.as_object()?;
    let mut list: Vec<LiveOutput> = outputs
        .iter()
        .map(|(name, output)| parse_output(name, output))
        .collect();
    list.sort_by_cached_key(|output| xkb::collation(&output.name));
    Some(list)
}

/// One output of a reply, under the name `name`. A field that is missing
/// or is not what the compositor sends is: no model, transform or
/// subpixel; not enabled; no mode; at (0, 0); a scale of 1 (the QML divided
/// by whatever it was); no HDR; no link. A mode without a whole width and
/// height and a refresh rate is left out of the list.
pub fn parse_output(name: &str, output: &Value) -> LiveOutput {
    let field = |key: &str| output.get(key);
    let text = |key: &str| field(key).and_then(Value::as_str).map(str::to_owned);
    LiveOutput {
        name: name.to_owned(),
        model: text("model"),
        enabled: field("enabled") == Some(&Value::Bool(true)),
        resolution: field("resolution").and_then(parse_mode),
        position: field("position")
            .and_then(|at| {
                Some(Point {
                    x: at.get("x")?.as_f64()?,
                    y: at.get("y")?.as_f64()?,
                })
            })
            .unwrap_or_default(),
        scale: field("scale")
            .and_then(Value::as_f64)
            .filter(|scale| scale.is_finite() && *scale > 0.0)
            .unwrap_or(1.0),
        transform: text("transform"),
        available_modes: field("availableModes")
            .and_then(Value::as_array)
            .map(|modes| modes.iter().filter_map(parse_mode).collect())
            .unwrap_or_default(),
        subpixel: text("subpixel"),
        detected_subpixel: text("detectedSubpixel"),
        hdr_supported: field("hdrSupported") == Some(&Value::Bool(true)),
        hdmi: field("hdmi")
            .filter(|link| link.is_object())
            .map(|link| HdmiLink {
                standard: link
                    .get("standard")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                max_tmds_khz: nonzero(link.get("maxTmdsKhz")),
                max_bandwidth_gbps: nonzero(link.get("maxBandwidthGbps")),
            }),
        placement: match field("configured").and_then(Value::as_str) {
            Some("extend") => Some(Placement::Extend),
            Some("mirror") => Some(Placement::Mirror {
                source: text("mirrorOf"),
            }),
            Some("disabled") => Some(Placement::Disabled {
                docked: field("forcedOff").and_then(Value::as_str) == Some("docked"),
            }),
            _ => None,
        },
        current_mode: field("runningMode").and_then(parse_mode),
        kept_on: field("keptOn") == Some(&Value::Bool(true)),
    }
}

/// A mode of a reply: a whole `width` and `height` and a `refreshRate`,
/// with what the compositor says of its fit when the reply has `fits8` or
/// `fits10` (ipc-contract.md 2.1).
pub fn parse_mode(mode: &Value) -> Option<Mode> {
    let fit = |key: &str| mode.get(key).map(Value::as_bool);
    let fits = Fits {
        bpc8: fit("fits8"),
        bpc10: fit("fits10"),
    };
    Some(Mode {
        width: mode.get("width")?.as_i64()?,
        height: mode.get("height")?.as_i64()?,
        refresh_rate: mode.get("refreshRate")?.as_f64()?,
        clock_khz: nonzero(mode.get("clockKhz")),
        fits: (fits != Fits::default()).then_some(fits),
    })
}

/// What a reply says of the docked mode: the output that docks and the
/// panels it turns off (`outputs.get`'s `docked`, revision 6). `None` when
/// it says nothing, which an older session never does ([`docked_by`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Docked {
    pub by: String,
    pub off: Vec<String>,
}

/// The output whose connection docks, and the panels that are then off:
/// the compositor's config's own names (its minka/shared.rs, which
/// `minka-settings` builds too, and its minka/displays.rs applies), so they
/// are what the page says of an older session, which does not tell.
pub use minka_settings::shared::{DOCK, DOCKED_PANELS};

/// The `docked` of a reply (the result, or a whole reply line): `Some(None)`
/// for a reply that says it is not docked, `None` for one that does not
/// say (debug.geometry).
pub fn parse_docked(reply: &Value) -> Option<Option<Docked>> {
    let result = match reply.get("outputs") {
        Some(_) => reply,
        None => reply.get("result")?,
    };
    let docked = result.get("docked")?;
    if docked.is_null() {
        return Some(None);
    }
    Some(Some(Docked {
        by: docked.get("by")?.as_str()?.to_owned(),
        off: docked
            .get("off")
            .and_then(Value::as_array)
            .map(|off| {
                off.iter()
                    .filter_map(|name| name.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
    }))
}

/// Whether the page is docked, and by what: the reply's word when it has
/// one (`said`), else [`DOCK`] among the outputs, the config's rule
/// (minka/displays.rs, `display_drafts`), which an older session applies
/// without saying.
pub fn docked_by(outputs: &[LiveOutput], said: Option<&Option<Docked>>) -> Option<Docked> {
    match said {
        Some(said) => said.clone(),
        None => outputs
            .iter()
            .any(|output| output.name == DOCK)
            .then(|| Docked {
                by: DOCK.to_owned(),
                off: DOCKED_PANELS.map(str::to_owned).to_vec(),
            }),
    }
}

/// Where an output stands: the reply's word when it has one; else, for an
/// older session, worked out as the compositor's config decides it
/// (minka/displays.rs, `display_entry` and the dock rule): in the layout,
/// extended; off and docked when [`DOCK`] is among the outputs and it is
/// one of [`DOCKED_PANELS`]; off and mirroring while its settings name a
/// mirror; otherwise off.
pub fn placement(output: &LiveOutput, outputs: &[LiveOutput], settings: &Value) -> Placement {
    if let Some(said) = &output.placement {
        return said.clone();
    }
    if output.in_layout() {
        return Placement::Extend;
    }
    if !output.enabled
        && DOCKED_PANELS.contains(&output.name.as_str())
        && outputs.iter().any(|other| other.name == DOCK)
    {
        return Placement::Disabled { docked: true };
    }
    match display_setting(settings, &output.name, "mirror") {
        Some(mirror) if !output.enabled && Reading::Raw.on(mirror) => Placement::Mirror {
            source: mirror.as_str().map(str::to_owned),
        },
        _ => Placement::Disabled { docked: false },
    }
}

/// A number other than 0: what the QML's truthiness test lets through for a
/// field the compositor sends as a number or null.
fn nonzero(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| *n != 0.0)
}

/// The working positions a reply gives: every output's live one, a disabled
/// output's and one with no mode included (DisplaysPage.qml:128-133).
pub fn live_positions(outputs: &[LiveOutput]) -> Layout {
    outputs
        .iter()
        .map(|output| (output.name.clone(), output.position))
        .collect()
}

/// The output selected after a reply: `selected` while it is not empty,
/// even when it is no longer among the outputs, else the first enabled
/// output, else the first, else none (DisplaysPage.qml:138-139).
pub fn first_selection(outputs: &[LiveOutput], selected: &str) -> String {
    if !selected.is_empty() {
        return selected.to_owned();
    }
    outputs
        .iter()
        .find(|output| output.enabled)
        .or(outputs.first())
        .map(|output| output.name.clone())
        .unwrap_or_default()
}

/// What the settings hold for the output `name` under `key`
/// (`Settings.get(`displays.${name}.${key}`)`): None while it is missing, a
/// null stored there as `Some(Null)`.
pub fn display_setting<'a>(settings: &'a Value, name: &str, key: &str) -> Option<&'a Value> {
    store::at(settings, &format!("displays.{name}.{key}"))
}

/// Whether a drag snaps (`snapEnabled`, DisplaysPage.qml:148): on while
/// `minkaconf.snapDisplays` is missing, else the value as a QML `bool`
/// property takes it, so a stored null is off.
pub fn snap_enabled(settings: &Value) -> bool {
    store::at(settings, "minkaconf.snapDisplays").is_none_or(|value| Reading::Raw.on(value))
}

/// Whether two rectangles overlap; touching edges do not
/// (DisplaysPage.qml:150-153).
pub fn rects_overlap(a: Point, a_size: Size, b: Point, b_size: Size) -> bool {
    a.x < b.x + b_size.width
        && b.x < a.x + a_size.width
        && a.y < b.y + b_size.height
        && b.y < a.y + a_size.height
}

/// The pairs of outputs in the layout that overlap where the compositor
/// lays them out: at `positions` (an output missing there at its live
/// position), in their layout sizes. In list order.
pub fn overlapping(outputs: &[LiveOutput], positions: &Layout) -> Vec<(String, String)> {
    let laid: Vec<(&LiveOutput, Point, Size)> = outputs
        .iter()
        .filter_map(|output| {
            let size = output.layout_size().filter(|_| output.in_layout())?;
            let at = positions
                .get(&output.name)
                .copied()
                .unwrap_or(output.position);
            Some((output, at, size))
        })
        .collect();
    let mut pairs = Vec::new();
    for (i, (a, a_at, a_size)) in laid.iter().enumerate() {
        for (b, b_at, b_size) in &laid[i + 1..] {
            if rects_overlap(*a_at, *a_size, *b_at, *b_size) {
                pairs.push((a.name.clone(), b.name.clone()));
            }
        }
    }
    pairs
}

/// How far a drop may be from an edge and still snap to it: 150, or a
/// quarter of the shorter side when that is more (DisplaysPage.qml:203).
/// 216 for eDP-1 at 125 %, 150 for DP-1, 270 for the TV.
fn snap_threshold(size: Size) -> f64 {
    f64::max(150.0, f64::min(size.width, size.height) * 0.25)
}

/// The number of passes of pushing out (DisplaysPage.qml:164).
const PASSES: usize = 16;

/// Which size an overlap is tested with: the QML's fractions, which the
/// first push-out of a commit uses, or the compositor's whole sizes, which
/// the second push-out and every other overlap test of a commit use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Measure {
    Logical,
    Layout,
}

fn measured(output: &LiveOutput, measure: Measure) -> Size {
    match measure {
        Measure::Logical => output.logical_size(),
        Measure::Layout => output.layout_size(),
    }
    .unwrap_or(Size {
        width: 0.0,
        height: 0.0,
    })
}

/// The working position of `name`; every output has one once a commit has
/// started (see [`commit_drag`]).
fn at(positions: &Layout, name: &str) -> Point {
    positions.get(name).copied().unwrap_or_default()
}

/// Pushes the output `name` out of each output of `laid` it overlaps, by
/// the least of the four ways out, the first of right, left, down and up on
/// a tie, for up to 16 passes or until a pass moves nothing; only `name`
/// moves (`resolveOverlaps`, DisplaysPage.qml:155-189). It can stop with
/// an overlap left, when a gap is narrower than the output.
fn resolve_overlaps(laid: &[&LiveOutput], positions: &mut Layout, name: &str, measure: Measure) {
    let Some(dragged) = laid.iter().find(|output| output.name == name) else {
        return;
    };
    let size = measured(dragged, measure);
    for _ in 0..PASSES {
        let mut moved = false;
        for other in laid {
            if other.name == name {
                continue;
            }
            let op = at(positions, &other.name);
            let os = measured(other, measure);
            let mut p = at(positions, name);
            if !rects_overlap(p, size, op, os) {
                continue;
            }
            // Penetration depth on each side; move by the smallest.
            let push_right = (op.x + os.width) - p.x;
            let push_left = (p.x + size.width) - op.x;
            let push_down = (op.y + os.height) - p.y;
            let push_up = (p.y + size.height) - op.y;
            let best = push_right.min(push_left).min(push_down).min(push_up);
            if best == push_right {
                p.x += push_right;
            } else if best == push_left {
                p.x -= push_left;
            } else if best == push_down {
                p.y += push_down;
            } else {
                p.y -= push_up;
            }
            positions.insert(name.to_owned(), p);
            moved = true;
        }
        if !moved {
            break;
        }
    }
}

/// Snaps the dragged output's drop to the edges of the others and centres
/// it on the other axis (DisplaysPage.qml:196-255). On each axis the
/// nearest edge within [`snap_threshold`] wins, an earlier one on a tie:
/// for each other output in list order, the two flush positions (side by
/// side, or stacked) before the two aligned ones (`dist < threshold && dist
/// < bestDist`, :219-220). A flush snap then centres the drop against that
/// neighbour on the other axis; with a flush snap on both axes, the one of
/// the smaller distance does, x on a tie (:247-255). The other axis's own
/// snap is then undone, however far the centring moves it.
fn snap(laid: &[&LiveOutput], positions: &mut Layout, dragged: &LiveOutput) {
    let size = measured(dragged, Measure::Logical);
    let mut p = at(positions, &dragged.name);
    let threshold = snap_threshold(size);
    let (mut best_x, mut best_y) = (None, None);
    let (mut best_x_dist, mut best_y_dist) = (f64::INFINITY, f64::INFINITY);
    let (mut flush_x_neighbour, mut flush_y_neighbour): (Option<&LiveOutput>, Option<&LiveOutput>) =
        (None, None);
    for other in laid {
        if other.name == dragged.name {
            continue;
        }
        let op = at(positions, &other.name);
        let os = measured(other, Measure::Logical);
        let x_flush = [op.x + os.width, op.x - size.width];
        let x_align = [op.x, op.x + os.width - size.width];
        for candidate in x_flush.into_iter().chain(x_align) {
            let dist = (p.x - candidate).abs();
            if dist < threshold && dist < best_x_dist {
                best_x = Some(candidate);
                best_x_dist = dist;
                // `xFlush.indexOf(candidate) >= 0` (:223).
                flush_x_neighbour = x_flush.contains(&candidate).then_some(*other);
            }
        }
        let y_flush = [op.y + os.height, op.y - size.height];
        let y_align = [op.y, op.y + os.height - size.height];
        for candidate in y_flush.into_iter().chain(y_align) {
            let dist = (p.y - candidate).abs();
            if dist < threshold && dist < best_y_dist {
                best_y = Some(candidate);
                best_y_dist = dist;
                flush_y_neighbour = y_flush.contains(&candidate).then_some(*other);
            }
        }
    }
    if let Some(x) = best_x {
        p.x = x;
    }
    if let Some(y) = best_y {
        p.y = y;
    }
    let prefer_x =
        flush_x_neighbour.is_some() && (flush_y_neighbour.is_none() || best_x_dist <= best_y_dist);
    let prefer_y = flush_y_neighbour.is_some() && !prefer_x;
    if let Some(neighbour) = flush_x_neighbour.filter(|_| prefer_x) {
        let os = measured(neighbour, Measure::Logical);
        p.y = at(positions, &neighbour.name).y + (os.height - size.height) / 2.0;
    } else if let Some(neighbour) = flush_y_neighbour.filter(|_| prefer_y) {
        let os = measured(neighbour, Measure::Logical);
        p.x = at(positions, &neighbour.name).x + (os.width - size.width) / 2.0;
    }
    positions.insert(dragged.name.clone(), p);
}

/// Whether the output `name` overlaps another of `laid` at `positions`, in
/// layout sizes.
fn overlaps_any(laid: &[&LiveOutput], positions: &Layout, name: &str) -> bool {
    let Some(dragged) = laid.iter().find(|output| output.name == name) else {
        return false;
    };
    let (p, size) = (at(positions, name), measured(dragged, Measure::Layout));
    laid.iter().any(|other| {
        other.name != name
            && rects_overlap(
                p,
                size,
                at(positions, &other.name),
                measured(other, Measure::Layout),
            )
    })
}

/// Right of every other output of `laid`, level with the top of the
/// highest: a place that overlaps nothing.
fn aside(laid: &[&LiveOutput], positions: &Layout, name: &str) -> Point {
    let mut spot = Point {
        x: f64::NEG_INFINITY,
        y: f64::INFINITY,
    };
    for other in laid {
        if other.name != name {
            let p = at(positions, &other.name);
            spot.x = spot.x.max(p.x + measured(other, Measure::Layout).width);
            spot.y = spot.y.min(p.y);
        }
    }
    spot
}

/// Every output of `laid` moved so that the least x and the least y are 0,
/// and rounded, a half up, in list order (DisplaysPage.qml:264-277). Every
/// value is 0 or more, so `Math.round` is [`kit::whole`].
fn normalise(laid: &[&LiveOutput], positions: &Layout) -> Vec<(String, i64, i64)> {
    let corner = least(laid, positions);
    laid.iter()
        .map(|output| {
            let p = at(positions, &output.name);
            (
                output.name.clone(),
                kit::whole(p.x - corner.x),
                kit::whole(p.y - corner.y),
            )
        })
        .collect()
}

/// The least x and the least y of `laid` at `positions`: what [`normalise`]
/// takes off every position. Infinite for no output.
fn least(laid: &[&LiveOutput], positions: &Layout) -> Point {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    for output in laid {
        let p = at(positions, &output.name);
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
    }
    Point { x: min_x, y: min_y }
}

/// The outputs of `laid` that `name` overlaps at `positions`, in layout
/// sizes, in list order.
fn in_the_way(laid: &[&LiveOutput], positions: &Layout, name: &str) -> Vec<String> {
    let Some(dragged) = laid.iter().find(|output| output.name == name) else {
        return Vec::new();
    };
    let (p, size) = (at(positions, name), measured(dragged, Measure::Layout));
    laid.iter()
        .filter(|other| {
            other.name != name
                && rects_overlap(
                    p,
                    size,
                    at(positions, &other.name),
                    measured(other, Measure::Layout),
                )
        })
        .map(|other| other.name.clone())
        .collect()
}

fn layout_of(committed: &[(String, i64, i64)]) -> Layout {
    committed
        .iter()
        .map(|(name, x, y)| {
            (
                name.clone(),
                Point {
                    x: *x as f64,
                    y: *y as f64,
                },
            )
        })
        .collect()
}

/// How a drop was placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Where the drop and the snapping and the pushing out put it: what the
    /// QML did with every drop.
    Kept,
    /// It still overlapped another output after both push-outs, so it went
    /// back where the drag started.
    BackWhereItWas,
    /// Where the drag started overlapped too (a layout that overlapped
    /// before the drag), so it went to the right of the others.
    Aside,
    /// Rounding made an overlap, so it went to the right of the others.
    /// Not met in 234,228 commits of a session fuzz of the reference model
    /// (slice10/skeptic-geometry/fuzz-working-before.js, seeds 7, 11 and
    /// 13, on slice10/oracle/proposed.js as fixed on 29/11/2026), nor in
    /// the property tests here: a guard.
    AsideAfterRounding,
    /// The dragged output is not in the layout (disabled, mirrored, with no
    /// mode, or gone): nothing moved, the others were still normalised and
    /// written, and its tile keeps the drop, as in the QML (oddity O1). The
    /// page lets no such tile be dragged (`pages/displays.rs`, `grab`).
    NotInLayout,
}

/// What a drag commits.
#[derive(Clone, Debug, PartialEq)]
pub struct Commit {
    /// What is written (`store::Edit::Positions`): every output in the
    /// layout, in list order, the least x and the least y 0. The QML wrote
    /// these, in one write, for every drag that moved more than a pixel,
    /// whether or not anything changed (DisplaysPage.qml:279); the page
    /// writes them when one differs from what is stored (oddity O14).
    pub committed: Vec<(String, i64, i64)>,
    /// The new working positions: the committed ones, and every other
    /// output's as it was (DisplaysPage.qml:278).
    pub working: Layout,
    pub outcome: Outcome,
    /// The outputs the dragged one still overlapped, in layout sizes, when
    /// it was sent back where it was or aside: what the page's note on it
    /// names (M4). Empty for `Kept` and `NotInLayout`.
    pub in_the_way: Vec<String>,
    /// How far the normalising moved every output in the layout (the sum,
    /// when it ran twice): the page tells by it whether a push-out moved
    /// the output itself or only the whole layout (`displays.rs`,
    /// `pushed`). The tiles out of the layout are not moved by it: the
    /// compositor leaves such an output where it is, and so does the page
    /// (`displays::drawn`; oddity O2 is met by the canvas clipping and
    /// fitting them). Not rounded; (0, 0) with nothing in the layout.
    pub shift: Point,
}

/// What dropping the output `dragged` commits (`commitDrag`,
/// DisplaysPage.qml:191-281). `working` holds the drop; `from` is where the
/// tile was when the drag started (the QML's `startPos`, :438-441).
///
/// In the QML's order: with `snap_on` ([`snap_enabled`]) the drop snaps and
/// centres ([`snap`]); with or without it, it is pushed out of the outputs
/// it overlaps, in the QML's fractional sizes. Where the QML went on with
/// an overlap (the dragged output overlapping another once rounded, in
/// layout sizes): the push-out runs again from the drop in layout sizes,
/// and a drop still overlapping goes back to `from`, or aside
/// ([`Outcome`]). Every output in the layout is then moved so the least x
/// and y are 0 and rounded, and if that overlaps the dragged output goes
/// aside and the rounding is done again. Only the outputs in the layout
/// are committed; an output missing from `working` is taken at its live
/// position (the QML threw).
pub fn commit_drag(
    outputs: &[LiveOutput],
    working: &Layout,
    dragged: &str,
    from: Point,
    snap_on: bool,
) -> Commit {
    let laid: Vec<&LiveOutput> = outputs.iter().filter(|output| output.in_layout()).collect();
    let mut positions = working.clone();
    for output in outputs {
        positions
            .entry(output.name.clone())
            .or_insert(output.position);
    }
    let found = laid.iter().find(|output| output.name == dragged).copied();
    let mut outcome = Outcome::NotInLayout;
    let mut blocking = Vec::new();
    if let Some(output) = found {
        outcome = Outcome::Kept;
        if snap_on {
            snap(&laid, &mut positions, output);
        }
        // Snapping off still refuses overlaps (:258-262). The QML's push-out
        // is kept when what it rounds to leaves the dragged output clear
        // where the compositor lays it out.
        let dropped = at(&positions, dragged);
        resolve_overlaps(&laid, &mut positions, dragged, Measure::Logical);
        if overlaps_any(&laid, &layout_of(&normalise(&laid, &positions)), dragged) {
            positions.insert(dragged.to_owned(), dropped);
            resolve_overlaps(&laid, &mut positions, dragged, Measure::Layout);
            if overlaps_any(&laid, &positions, dragged) {
                blocking = in_the_way(&laid, &positions, dragged);
                positions.insert(dragged.to_owned(), from);
                outcome = Outcome::BackWhereItWas;
                if overlaps_any(&laid, &positions, dragged) {
                    let spot = aside(&laid, &positions, dragged);
                    positions.insert(dragged.to_owned(), spot);
                    outcome = Outcome::Aside;
                }
            }
        }
    }
    let mut shift = moved_by(least(&laid, &positions));
    let mut committed = normalise(&laid, &positions);
    if found.is_some() && overlaps_any(&laid, &layout_of(&committed), dragged) {
        blocking = in_the_way(&laid, &layout_of(&committed), dragged);
        positions.extend(layout_of(&committed));
        let spot = aside(&laid, &positions, dragged);
        positions.insert(dragged.to_owned(), spot);
        let again = moved_by(least(&laid, &positions));
        shift.x += again.x;
        shift.y += again.y;
        committed = normalise(&laid, &positions);
        outcome = Outcome::AsideAfterRounding;
    }
    positions.extend(layout_of(&committed));
    Commit {
        committed,
        working: positions,
        outcome,
        in_the_way: blocking,
        shift,
    }
}

/// The move that brings `corner` to (0, 0); none for no corner.
fn moved_by(corner: Point) -> Point {
    if corner.x.is_finite() && corner.y.is_finite() {
        Point {
            x: -corner.x,
            y: -corner.y,
        }
    } else {
        Point::default()
    }
}

/// The part of the plane the canvas shows: around every output in the
/// layout that has a working position, in its fractional size; `{0, 0, 1,
/// 1}` with none (DisplaysPage.qml:342-358).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct World {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The [`World`] of the outputs in the layout at their working positions.
pub fn world(outputs: &[LiveOutput], working: &Layout) -> World {
    let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
    let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for output in outputs.iter().filter(|output| output.in_layout()) {
        let (Some(p), Some(s)) = (working.get(&output.name), output.logical_size()) else {
            continue;
        };
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x + s.width);
        max_y = max_y.max(p.y + s.height);
    }
    if min_x == f64::INFINITY {
        return World {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
    }
    World {
        x: min_x,
        y: min_y,
        width: max_x - min_x,
        height: max_y - min_y,
    }
}

/// Canvas pixels to a logical pixel, for a canvas `width` x `height`: the
/// world fitted, at 92 % (DisplaysPage.qml:360-362).
pub fn fit(world: &World, width: f64, height: f64) -> f64 {
    f64::min(
        width / f64::max(1.0, world.width),
        height / f64::max(1.0, world.height),
    ) * 0.92
}

/// Where the world's corner is on the canvas, so it sits in the middle
/// (DisplaysPage.qml:364-365).
pub fn offset(world: &World, fit: f64, width: f64, height: f64) -> Point {
    Point {
        x: (width - world.width * fit) / 2.0,
        y: (height - world.height * fit) / 2.0,
    }
}

/// Whether a release at `pos` commits: more than one logical pixel from
/// `start` on either axis (DisplaysPage.qml:458-459).
///
/// A release that does not commit, and a cancelled grab, put the tile back
/// at `start` (`pages/displays.rs`, `grab`). The QML left it where it was
/// dropped (oddity O11, and it has no `onCanceled`), so the next commit of
/// another tile wrote it rounded, which can overlap a neighbour by a pixel,
/// or by any amount after a cancelled grab.
pub fn moved_enough(pos: Point, start: Point) -> bool {
    (pos.x - start.x).abs() > 1.0 || (pos.y - start.y).abs() > 1.0
}

/// The mirror dropdown's options (value, label): "off (extend)" for none,
/// then every output in the layout other than `selected`, by name
/// (DisplaysPage.qml:651-657). A mirrored output is not in the layout, so
/// nothing can mirror it.
pub fn mirror_options(outputs: &[LiveOutput], selected: &str) -> Vec<(Value, String)> {
    std::iter::once((Value::Null, "off (extend)".to_owned()))
        .chain(
            outputs
                .iter()
                .filter(|output| output.in_layout() && output.name != selected)
                .map(|output| (Value::from(output.name.clone()), output.name.clone())),
        )
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// The hand-built reply of slice10/spec.md section 2.4: her three
    /// outputs by size and scale, with made-up positions, models and
    /// laptop clocks.
    pub(crate) const FIXTURE: &str = include_str!("fixtures/geometry.json");

    pub(crate) fn fixture() -> Vec<LiveOutput> {
        parse_geometry(&serde_json::from_str(FIXTURE).unwrap()).unwrap()
    }

    pub(crate) fn find<'a>(outputs: &'a [LiveOutput], name: &str) -> &'a LiveOutput {
        outputs.iter().find(|output| output.name == name).unwrap()
    }

    /// An enabled output with a 60 Hz mode and nothing else.
    pub(crate) fn output(
        name: &str,
        width: i64,
        height: i64,
        scale: f64,
        x: f64,
        y: f64,
    ) -> LiveOutput {
        LiveOutput {
            name: name.to_owned(),
            model: None,
            enabled: true,
            resolution: Some(Mode {
                width,
                height,
                refresh_rate: 60.0,
                clock_khz: None,
                fits: None,
            }),
            position: Point { x, y },
            scale,
            transform: Some("normal".into()),
            available_modes: Vec::new(),
            subpixel: Some("unknown".into()),
            detected_subpixel: Some("unknown".into()),
            hdr_supported: false,
            hdmi: None,
            placement: None,
            current_mode: None,
            kept_on: false,
        }
    }

    fn sorted(mut outputs: Vec<LiveOutput>) -> Vec<LiveOutput> {
        outputs.sort_by_cached_key(|output| xkb::collation(&output.name));
        outputs
    }

    fn names(outputs: &[LiveOutput]) -> Vec<&str> {
        outputs.iter().map(|output| output.name.as_str()).collect()
    }

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn committed(list: &[(&str, i64, i64)]) -> Vec<(String, i64, i64)> {
        list.iter()
            .map(|(name, x, y)| ((*name).to_owned(), *x, *y))
            .collect()
    }

    /// Drops `name` with the working positions the outputs' live ones but
    /// for `drops`, from its live position.
    fn drag(
        outputs: &[LiveOutput],
        drops: &[(&str, f64, f64)],
        name: &str,
        snap_on: bool,
    ) -> Commit {
        let mut working = live_positions(outputs);
        for (dropped, x, y) in drops {
            working.insert((*dropped).to_owned(), point(*x, *y));
        }
        let from = outputs
            .iter()
            .find(|output| output.name == name)
            .map_or(Point::default(), |output| output.position);
        commit_drag(outputs, &working, name, from, snap_on)
    }

    #[test]
    fn the_fixture_parses_in_the_qmls_order() {
        let outputs = fixture();
        // localeCompare's order, not the map's byte order (DP-1, HDMI-A-3,
        // eDP-1).
        assert_eq!(names(&outputs), ["DP-1", "eDP-1", "HDMI-A-3"]);
        assert_eq!(first_selection(&outputs, ""), "DP-1");
        assert_eq!(first_selection(&outputs, "HDMI-A-3"), "HDMI-A-3");
        // A selection that is gone stays (selectedOutput is then null).
        assert_eq!(first_selection(&outputs, "DP-9"), "DP-9");
        assert_eq!(first_selection(&[], ""), "");
        let mut off = outputs.clone();
        off[0].enabled = false;
        assert_eq!(first_selection(&off, ""), "eDP-1");
        off.iter_mut().for_each(|output| output.enabled = false);
        assert_eq!(first_selection(&off, ""), "DP-1");
        let positions = live_positions(&outputs);
        assert_eq!(positions["DP-1"], point(0.0, 1944.0));
        assert_eq!(positions["eDP-1"], point(192.0, 1080.0));
        assert_eq!(positions["HDMI-A-3"], point(0.0, 0.0));
        let tv = find(&outputs, "HDMI-A-3");
        assert_eq!(tv.model.as_deref(), Some("Example TV 43"));
        assert!(tv.enabled && tv.hdr_supported && tv.in_layout());
        assert_eq!(
            tv.hdmi,
            Some(HdmiLink {
                standard: Some("HDMI 2.0".into()),
                max_tmds_khz: Some(600000.0),
                max_bandwidth_gbps: Some(18.0),
            })
        );
        assert_eq!(tv.available_modes.len(), 21);
        assert_eq!(
            tv.available_modes[0],
            Mode {
                width: 3840,
                height: 2160,
                refresh_rate: 60.0,
                clock_khz: Some(594000.0),
                fits: None,
            }
        );
        // The live mode never has a clock (state.rs:3924).
        assert_eq!(tv.resolution.as_ref().unwrap().clock_khz, None);
        assert_eq!(find(&outputs, "eDP-1").scale, 1.25);
        assert_eq!(find(&outputs, "eDP-1").hdmi, None);
        assert_eq!(tv.subpixel.as_deref(), Some("unknown"));
        assert_eq!(tv.transform.as_deref(), Some("normal"));
    }

    #[test]
    fn a_reply_line_parses_as_its_result_and_anything_else_as_nothing() {
        let result: Value = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(
            parse_geometry(&json!({"id": 1, "result": result})),
            Some(fixture())
        );
        for nothing in [
            json!({"id": 1, "error": {"message": "no"}}),
            json!({}),
            json!({"outputs": null}),
            json!({"outputs": 5}),
            json!({"outputs": [1, 2]}),
            json!({"result": null}),
            json!({"id": 1, "result": {"usable": {}}}),
            json!("outputs"),
            Value::Null,
        ] {
            assert_eq!(parse_geometry(&nothing), None, "{nothing}");
        }
        assert_eq!(parse_geometry(&json!({"outputs": {}})), Some(Vec::new()));
        assert_eq!(
            parse_geometry(&json!({"id": 1, "result": {"outputs": {}}})),
            Some(Vec::new())
        );
    }

    #[test]
    fn an_older_session_or_a_broken_entry_never_loses_the_set() {
        let mut reply: Value = serde_json::from_str(FIXTURE).unwrap();
        for output in reply["outputs"].as_object_mut().unwrap().values_mut() {
            let output = output.as_object_mut().unwrap();
            for key in [
                "subpixel",
                "detectedSubpixel",
                "hdrSupported",
                "hdmi",
                "transform",
            ] {
                output.remove(key);
            }
            output["resolution"]
                .as_object_mut()
                .unwrap()
                .remove("clockKhz");
            for mode in output["availableModes"].as_array_mut().unwrap() {
                mode.as_object_mut().unwrap().remove("clockKhz");
            }
        }
        let old = parse_geometry(&reply).unwrap();
        assert_eq!(names(&old), ["DP-1", "eDP-1", "HDMI-A-3"]);
        for output in &old {
            assert_eq!(output.subpixel, None);
            assert_eq!(output.detected_subpixel, None);
            assert_eq!(output.transform, None);
            assert_eq!(output.hdmi, None);
            assert!(!output.hdr_supported);
            assert!(output.in_layout());
            assert!(
                output
                    .available_modes
                    .iter()
                    .all(|mode| mode.clock_khz.is_none())
            );
        }
        assert_eq!(find(&old, "HDMI-A-3").available_modes.len(), 21);
        // Broken entries: each output keeps what it has.
        let outputs = &mut reply["outputs"];
        outputs["DP-1"].as_object_mut().unwrap().remove("position");
        outputs["DP-1"]["name"] = json!("not its name");
        outputs["eDP-1"]["scale"] = json!(0);
        outputs["HDMI-A-3"]["availableModes"][0]
            .as_object_mut()
            .unwrap()
            .remove("height");
        outputs["HDMI-A-3"]["availableModes"][1]["width"] = json!(3840.5);
        outputs["HDMI-A-3"]["hdmi"] = json!({"maxTmdsKhz": 0, "maxBandwidthGbps": 18});
        outputs["Virtual-1"] = Value::Null;
        outputs["DP-2"] = json!({"enabled": 1, "resolution": {"width": 800}, "position": {"x": 5}});
        let broken = parse_geometry(&reply).unwrap();
        assert_eq!(
            names(&broken),
            ["DP-1", "DP-2", "eDP-1", "HDMI-A-3", "Virtual-1"]
        );
        assert_eq!(find(&broken, "DP-1").position, Point::default());
        assert_eq!(find(&broken, "eDP-1").scale, 1.0);
        assert_eq!(find(&broken, "HDMI-A-3").available_modes.len(), 19);
        assert_eq!(
            find(&broken, "HDMI-A-3").hdmi,
            Some(HdmiLink {
                standard: None,
                max_tmds_khz: None,
                max_bandwidth_gbps: Some(18.0),
            })
        );
        let virtual_1 = find(&broken, "Virtual-1");
        assert!(!virtual_1.enabled && virtual_1.resolution.is_none());
        let dp_2 = find(&broken, "DP-2");
        // `enabled` is the compositor's bool: a 1 is not true.
        assert!(!dp_2.enabled && dp_2.resolution.is_none());
        assert_eq!(dp_2.position, Point::default());
    }

    #[test]
    fn logical_sizes_are_fractions_and_layout_sizes_whole() {
        let outputs = fixture();
        let size = |name: &str| find(&outputs, name).logical_size().unwrap();
        assert_eq!(
            size("eDP-1"),
            Size {
                width: 1536.0,
                height: 864.0
            }
        );
        assert_eq!(
            size("DP-1"),
            Size {
                width: 1920.0,
                height: 515.0
            }
        );
        assert_eq!(
            size("HDMI-A-3"),
            Size {
                width: 1920.0,
                height: 1080.0
            }
        );
        for output in &outputs {
            assert_eq!(output.layout_size(), output.logical_size());
        }
        let wide = output("A", 1920, 1080, 1.75, 0.0, 0.0);
        assert_eq!(
            wide.logical_size(),
            Some(Size {
                width: 1097.142857142857,
                height: 617.1428571428571,
            })
        );
        assert_eq!(
            wide.layout_size(),
            Some(Size {
                width: 1098.0,
                height: 618.0,
            })
        );
        let mut none = wide.clone();
        none.resolution = None;
        assert_eq!(none.logical_size(), None);
        assert!(!none.in_layout());
        // The thresholds of her outputs (DisplaysPage.qml:203).
        assert_eq!(snap_threshold(size("eDP-1")), 216.0);
        assert_eq!(snap_threshold(size("DP-1")), 150.0);
        assert_eq!(snap_threshold(size("HDMI-A-3")), 270.0);
    }

    #[test]
    fn touching_edges_do_not_overlap() {
        let size = Size {
            width: 100.0,
            height: 50.0,
        };
        let a = point(0.0, 0.0);
        assert!(!rects_overlap(a, size, point(100.0, 0.0), size));
        assert!(!rects_overlap(a, size, point(0.0, 50.0), size));
        assert!(!rects_overlap(a, size, point(-100.0, -50.0), size));
        assert!(rects_overlap(a, size, point(99.0, 0.0), size));
        assert!(rects_overlap(a, size, point(-99.0, 49.0), size));
        assert!(rects_overlap(a, size, a, size));
    }

    #[test]
    fn the_snap_setting_is_on_unless_it_says_off() {
        assert!(snap_enabled(&json!({})));
        assert!(snap_enabled(&json!({"minkaconf": {}})));
        assert!(snap_enabled(&json!({"minkaconf": 3})));
        assert!(snap_enabled(&json!({"minkaconf": {"snapDisplays": true}})));
        assert!(snap_enabled(&json!({"minkaconf": {"snapDisplays": "no"}})));
        assert!(!snap_enabled(
            &json!({"minkaconf": {"snapDisplays": false}})
        ));
        assert!(!snap_enabled(&json!({"minkaconf": {"snapDisplays": null}})));
        assert!(!snap_enabled(&json!({"minkaconf": {"snapDisplays": 0}})));
        assert!(!snap_enabled(&json!({"minkaconf": {"snapDisplays": ""}})));
    }

    /// Each worked drag of slice10/oracle/worked-expected.json and
    /// slice10/builder/extra-expected.json: what the QML committed, which
    /// the port commits too.
    #[test]
    fn the_worked_drags_commit_as_the_qml_does() {
        /// What it shows, the drops, the output dragged, snapping, and what
        /// is committed.
        type Worked = (
            &'static str,
            &'static [(&'static str, f64, f64)],
            &'static str,
            bool,
            &'static [(&'static str, i64, i64)],
        );
        let outputs = fixture();
        let cases: [Worked; 10] = [
            (
                "near the bottom of eDP-1: flush, centred",
                &[("DP-1", 250.5, 1990.25)],
                "DP-1",
                true,
                &[("DP-1", 0, 1944), ("eDP-1", 192, 1080), ("HDMI-A-3", 0, 0)],
            ),
            (
                // DP-1 is first in the list and its flush edge is as near as
                // the TV's, so eDP-1 is centred on DP-1: 1944 + (515 - 864)
                // / 2 = 1769.5, a half up.
                "right of the TV: flush, centred",
                &[("eDP-1", 1990.0, 400.0)],
                "eDP-1",
                true,
                &[("DP-1", 0, 1944), ("eDP-1", 1920, 1770), ("HDMI-A-3", 0, 0)],
            ),
            (
                "the TV's top right corner: the tighter axis wins",
                &[("DP-1", 1925.0, -500.0)],
                "DP-1",
                true,
                &[
                    ("DP-1", 1920, 283),
                    ("eDP-1", 192, 1080),
                    ("HDMI-A-3", 0, 0),
                ],
            ),
            (
                "the same distance on both axes: x wins",
                &[("DP-1", 1930.0, -525.0)],
                "DP-1",
                true,
                &[
                    ("DP-1", 1920, 283),
                    ("eDP-1", 192, 1080),
                    ("HDMI-A-3", 0, 0),
                ],
            ),
            (
                "onto the TV, snapping off: pushed out",
                &[("eDP-1", 1000.0, 300.0)],
                "eDP-1",
                false,
                &[("DP-1", 0, 1944), ("eDP-1", 1000, 1080), ("HDMI-A-3", 0, 0)],
            ),
            (
                "into free space, snapping off: the others shift by 3000.4",
                &[("eDP-1", -3000.4, 99.6)],
                "eDP-1",
                false,
                &[
                    ("DP-1", 3000, 1944),
                    ("eDP-1", 0, 100),
                    ("HDMI-A-3", 3000, 0),
                ],
            ),
            (
                "far right of the TV's bottom: an aligned edge of eDP-1, no centring",
                &[("DP-1", 6000.0, 1150.0)],
                "DP-1",
                true,
                &[
                    ("DP-1", 6000, 1080),
                    ("eDP-1", 192, 1080),
                    ("HDMI-A-3", 0, 0),
                ],
            ),
            (
                "far right, above the TV: flush, and centring takes it to x 0 (O5)",
                &[("DP-1", 6000.0, -500.0)],
                "DP-1",
                true,
                &[("DP-1", 0, 0), ("eDP-1", 192, 1595), ("HDMI-A-3", 0, 515)],
            ),
            (
                "exactly 150 below eDP-1's bottom: no snap",
                &[("DP-1", 4000.0, 2094.0)],
                "DP-1",
                true,
                &[
                    ("DP-1", 4000, 2094),
                    ("eDP-1", 192, 1080),
                    ("HDMI-A-3", 0, 0),
                ],
            ),
            (
                "149.875 below eDP-1's bottom: snaps",
                &[("DP-1", 4000.0, 2093.875)],
                "DP-1",
                true,
                &[("DP-1", 0, 1944), ("eDP-1", 192, 1080), ("HDMI-A-3", 0, 0)],
            ),
        ];
        for (what, drops, name, snap_on, want) in cases {
            let commit = drag(&outputs, drops, name, snap_on);
            assert_eq!(commit.committed, committed(want), "{what}");
            assert_eq!(commit.working, layout_of(&commit.committed), "{what}");
            assert_eq!(commit.outcome, Outcome::Kept, "{what}");
        }
        // x -100.5 of everything: the others shift by 100.5 and 1636.5
        // rounds up.
        let commit = drag(&outputs, &[("eDP-1", -1636.5, 3000.0)], "eDP-1", false);
        assert_eq!(
            commit.committed,
            committed(&[
                ("DP-1", 1637, 1944),
                ("eDP-1", 0, 3000),
                ("HDMI-A-3", 1637, 0)
            ])
        );
        // A flush edge and an aligned one at the same distance: the flush
        // one, which is first, wins, and centres. A: 800x1280 at 2.
        let tie = vec![
            output("A", 800, 1280, 2.0, 0.0, 0.0),
            output("B", 1920, 1080, 1.0, 400.0, 0.0),
        ];
        let commit = drag(&tie, &[("B", 200.0, 2000.0)], "B", true);
        assert_eq!(commit.committed, committed(&[("A", 0, 220), ("B", 400, 0)]));
    }

    #[test]
    fn only_the_outputs_in_the_layout_are_committed() {
        let mut outputs = fixture();
        // The only output in the layout: no neighbours, origin (0, 0).
        let mut alone = outputs.clone();
        alone[0].enabled = false;
        alone[2].enabled = false;
        let commit = drag(&alone, &[("eDP-1", -77.25, 512.5)], "eDP-1", true);
        assert_eq!(commit.committed, committed(&[("eDP-1", 0, 0)]));
        assert_eq!(commit.working["DP-1"], point(0.0, 1944.0));
        assert_eq!(commit.working["HDMI-A-3"], point(0.0, 0.0));
        assert_eq!(commit.working["eDP-1"], point(0.0, 0.0));
        // A disabled tile's drag writes the others and keeps its drop (O1).
        outputs[0].enabled = false;
        let commit = drag(&outputs, &[("DP-1", 3000.0, 3000.0)], "DP-1", true);
        assert_eq!(
            commit.committed,
            committed(&[("eDP-1", 192, 1080), ("HDMI-A-3", 0, 0)])
        );
        assert_eq!(commit.working["DP-1"], point(3000.0, 3000.0));
        assert_eq!(commit.outcome, Outcome::NotInLayout);
        // A mirror (enabled false, so out of the layout): eDP-1 right of the
        // TV is centred on the TV alone now.
        let commit = drag(&outputs, &[("eDP-1", 1990.0, 400.0)], "eDP-1", true);
        assert_eq!(
            commit.committed,
            committed(&[("eDP-1", 1920, 108), ("HDMI-A-3", 0, 0)])
        );
        assert_eq!(commit.working["DP-1"], point(0.0, 1944.0));
        // An output with no mode is out of it too, and one that is gone.
        outputs[0].enabled = true;
        outputs[0].resolution = None;
        let commit = drag(&outputs, &[("DP-1", 10.0, 10.0)], "DP-1", true);
        assert_eq!(commit.outcome, Outcome::NotInLayout);
        assert_eq!(commit.working["DP-1"], point(10.0, 10.0));
        let commit = drag(&outputs, &[], "DP-9", true);
        assert_eq!(commit.outcome, Outcome::NotInLayout);
        assert_eq!(
            commit.committed,
            committed(&[("eDP-1", 192, 1080), ("HDMI-A-3", 0, 0)])
        );
        // An output missing from the working copy is at its live position.
        let mut working = live_positions(&outputs);
        working.remove("HDMI-A-3");
        working.insert("eDP-1".into(), point(1990.0, 400.0));
        let commit = commit_drag(&outputs, &working, "eDP-1", point(192.0, 1080.0), true);
        assert_eq!(
            commit.committed,
            committed(&[("eDP-1", 1920, 108), ("HDMI-A-3", 0, 0)])
        );
        // No outputs at all.
        let commit = commit_drag(&[], &Layout::new(), "eDP-1", Point::default(), true);
        assert_eq!(commit.committed, Vec::new());
        assert_eq!(commit.outcome, Outcome::NotInLayout);
    }

    /// The case spec.md section 5.4 traced (spec/trace1.js): HDMI-A-1
    /// snaps flush on top of eDP-1, centring moves it 6900 px into a gap of
    /// 1049 px between the TV and eDP-1, and the passes push it back and
    /// forth between the two.
    fn oscillation() -> (Vec<LiveOutput>, Layout) {
        let outputs = sorted(vec![
            output("eDP-1", 1920, 1080, 1.25, 384.0, 2129.0),
            output("DP-1", 1920, 515, 1.0, 1458.0, 7719.0),
            output("HDMI-A-3", 3840, 2160, 2.0, 0.0, 0.0),
            output("HDMI-A-1", 2560, 1440, 1.0, 6262.0, 2593.0),
        ]);
        let mut working = live_positions(&outputs);
        working.insert("HDMI-A-1".into(), point(6782.75, 681.625));
        (outputs, working)
    }

    #[test]
    fn a_drop_the_qml_left_overlapping_goes_back_where_it_was() {
        let (outputs, working) = oscillation();
        // The QML's own result overlaps: HDMI-A-1 over eDP-1.
        let qml = layout_of(&committed(&[
            ("DP-1", 1586, 7719),
            ("eDP-1", 512, 2129),
            ("HDMI-A-1", 0, 1080),
            ("HDMI-A-3", 128, 0),
        ]));
        assert_eq!(
            overlapping(&outputs, &qml),
            [("eDP-1".to_owned(), "HDMI-A-1".to_owned())]
        );
        // The QML's passes alone end there (worked case "resolveOverlaps
        // alone on the oscillation").
        let laid: Vec<&LiveOutput> = outputs.iter().collect();
        let mut positions = working.clone();
        positions.insert("HDMI-A-1".into(), point(-128.0, 689.0));
        resolve_overlaps(&laid, &mut positions, "HDMI-A-1", Measure::Logical);
        assert_eq!(positions["HDMI-A-1"], point(-128.0, 1080.0));
        let commit = commit_drag(&outputs, &working, "HDMI-A-1", point(6262.0, 2593.0), true);
        assert_eq!(commit.outcome, Outcome::BackWhereItWas);
        assert_eq!(
            commit.committed,
            committed(&[
                ("DP-1", 1458, 7719),
                ("eDP-1", 384, 2129),
                ("HDMI-A-1", 6262, 2593),
                ("HDMI-A-3", 0, 0),
            ])
        );
        assert_eq!(overlapping(&outputs, &commit.working), []);
    }

    #[test]
    fn a_fractional_size_is_laid_out_whole() {
        // A at 175 % is 1097.14x617.14 logical and 1098x618 laid out. B
        // dropped under it snaps flush to 617.14: the QML rounded that to
        // 617, a pixel inside A.
        let outputs = vec![
            output("A", 1920, 1080, 1.75, 0.0, 0.0),
            output("B", 2560, 1440, 1.0, 2000.0, 0.0),
        ];
        let qml = layout_of(&committed(&[("A", 731, 0), ("B", 0, 617)]));
        assert_eq!(
            overlapping(&outputs, &qml),
            [("A".to_owned(), "B".to_owned())]
        );
        let commit = drag(&outputs, &[("B", 100.0, 650.0)], "B", true);
        assert_eq!(commit.outcome, Outcome::Kept);
        assert_eq!(commit.committed, committed(&[("A", 731, 0), ("B", 0, 618)]));
        assert_eq!(overlapping(&outputs, &commit.working), []);
        // Snapping and centring take the fractions in each of the four
        // places `snap` reads a size: the dragged output's, the other's
        // edges, and the other's for centring on either axis. Each drop
        // gives another answer with A's whole size in one of them. Worked
        // in node on the QML (oracle/displays.js) and the reference model
        // (oracle/proposed.js) by the slice 10 code skeptic; in the 2nd and
        // 3rd the QML's 617 and 1097 are a pixel inside A, where this
        // pushes out to 618 and 1098.
        let a = || output("A", 1920, 1080, 1.75, 0.0, 0.0);
        let cases = [
            // 150.36 right of A's 1097.14: no snap (threshold 150); from
            // 1098 it is 149.5, and B would snap.
            (
                vec![a(), output("B", 1920, 515, 1.0, 3000.0, 0.0)],
                ("B", 1247.5, 2000.0),
                [("A", 0, 0), ("B", 1248, 2000)],
            ),
            // Flush below A, centred on its 1097.14 width: x 348.07, where
            // 1098 gives 348.5.
            (
                vec![a(), output("B", 401, 300, 1.0, 3000.0, 0.0)],
                ("B", 300.0, 650.0),
                [("A", 0, 0), ("B", 348, 618)],
            ),
            // Flush right of A, centred on its 617.14 height: y 108.07,
            // where 618 gives 108.5.
            (
                vec![a(), output("B", 300, 401, 1.0, 3000.0, 0.0)],
                ("B", 1100.0, 50.0),
                [("A", 0, 0), ("B", 1098, 108)],
            ),
            // A dragged, aligned with B's right edge by its own 1097.14
            // width: x 822.86, where 1098 gives 822.
            (
                vec![
                    output("A", 1920, 1080, 1.75, 3000.0, 3000.0),
                    output("B", 1920, 1080, 1.0, 0.0, 0.0),
                ],
                ("A", 830.0, 2000.0),
                [("A", 823, 2000), ("B", 0, 0)],
            ),
        ];
        for (outputs, drop, want) in cases {
            let commit = drag(&outputs, &[drop], drop.0, true);
            assert_eq!(commit.committed, committed(&want), "{drop:?}");
            assert_eq!(commit.outcome, Outcome::Kept, "{drop:?}");
            assert_eq!(overlapping(&outputs, &commit.working), [], "{drop:?}");
        }
    }

    /// Where the QML's own commit leaves the dragged output clear, the
    /// port's is the same, fractional sizes included: the push-out in
    /// whole sizes alone could take another way out at a near-tie (the
    /// slice 10 parity and geometry reviews, 29/11/2026; each case's
    /// answer is the QML's, from oracle/displays.js under node).
    #[test]
    fn the_qmls_push_out_is_kept_where_its_commit_is_clear() {
        type Case = (
            &'static str,
            Vec<LiveOutput>,
            (&'static str, f64, f64),
            bool,
            &'static [(&'static str, i64, i64)],
        );
        let cases: [Case; 4] = [
            (
                // HDMI-A-1 is 1706.67 wide, 1707 laid out: pushing it left
                // out of eDP-1 takes 100.17 by the fractions and 100.5 by
                // whole sizes, down 100.25, so by whole sizes it went down.
                "a near-tie with snapping off",
                sorted(vec![
                    output("eDP-1", 1920, 1080, 1.25, 0.0, 0.0),
                    output("HDMI-A-1", 2560, 1440, 1.5, 1536.0, 0.0),
                ]),
                ("HDMI-A-1", -1606.5, 763.75),
                false,
                &[("eDP-1", 1707, 0), ("HDMI-A-1", 0, 764)],
            ),
            (
                // Down and up are both 848.75 by the fractions (down wins);
                // by whole sizes down is 849.25, and the TV would go above
                // the small screens it was dropped below.
                "a tie with snapping on",
                sorted(vec![
                    output("eDP-1", 1920, 515, 2.0, 0.0, 0.0),
                    output("DP-1", 1920, 515, 2.0, 2600.0, 0.0),
                    output("HDMI-A-1", 3840, 2160, 1.5, 0.0, 1700.0),
                ]),
                ("HDMI-A-1", 205.375, 1218.0),
                true,
                &[("DP-1", 2600, 0), ("eDP-1", 0, 0), ("HDMI-A-1", 40, 258)],
            ),
            (
                // By whole sizes it went to (776, 439).
                "out of a 175 % output, snapping off",
                sorted(vec![
                    output("eDP-1", 1366, 768, 1.75, 0.0, 0.0),
                    output("HDMI-A-3", 1920, 1080, 1.0, 0.0, 2000.0),
                ]),
                ("HDMI-A-3", 775.571, 433.657),
                false,
                &[("eDP-1", 0, 0), ("HDMI-A-3", 781, 434)],
            ),
            (
                // By whole sizes it was sent back where it started.
                "into a row of four, snapping on",
                vec![
                    output("A", 1280, 1024, 1.5, 0.0, 0.0),
                    output("B", 1366, 768, 1.75, 854.0, 0.0),
                    output("C", 2560, 1440, 1.0, 1635.0, 0.0),
                    output("D", 1280, 1024, 1.2, 4723.0, 0.0),
                ],
                ("A", 3331.0818403945523, 299.09302756803334),
                true,
                &[
                    ("A", 2488, 0),
                    ("B", 0, 683),
                    ("C", 781, 683),
                    ("D", 3869, 683),
                ],
            ),
        ];
        let fractional = |output: &LiveOutput| {
            output
                .logical_size()
                .is_some_and(|size| size.width.fract() != 0.0 || size.height.fract() != 0.0)
        };
        for (what, outputs, drop, snap_on, want) in cases {
            assert!(outputs.iter().any(fractional), "{what}: a fractional size");
            let commit = drag(&outputs, &[drop], drop.0, snap_on);
            assert_eq!(commit.committed, committed(want), "{what}");
            assert_eq!(commit.outcome, Outcome::Kept, "{what}");
            assert_eq!(overlapping(&outputs, &commit.working), [], "{what}");
        }
    }

    #[test]
    fn a_drop_with_nowhere_to_go_back_to_goes_aside() {
        // As if HDMI-A-1 had been placed over the TV before the drag (an
        // output with no saved position).
        let (outputs, working) = oscillation();
        let commit = commit_drag(&outputs, &working, "HDMI-A-1", point(0.0, 0.0), true);
        assert_eq!(commit.outcome, Outcome::Aside);
        // Right of DP-1's 1458 + 1920, level with the TV's top.
        assert_eq!(
            commit.committed,
            committed(&[
                ("DP-1", 1458, 7719),
                ("eDP-1", 384, 2129),
                ("HDMI-A-1", 3378, 0),
                ("HDMI-A-3", 0, 0),
            ])
        );
        assert_eq!(overlapping(&outputs, &commit.working), []);
    }

    #[test]
    fn the_canvas_fits_the_layout() {
        let outputs = fixture();
        let working = live_positions(&outputs);
        let w = world(&outputs, &working);
        assert_eq!(
            w,
            World {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 2459.0,
            }
        );
        let f = fit(&w, 564.0, 174.0);
        assert_eq!(f, 0.06509963399755998);
        assert_eq!(
            offset(&w, f, 564.0, 174.0),
            point(219.50435136234242, 6.960000000000008)
        );
        let mut off = outputs.clone();
        off.iter_mut().for_each(|output| output.enabled = false);
        let w = world(&off, &working);
        assert_eq!(
            w,
            World {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            }
        );
        let f = fit(&w, 564.0, 174.0);
        assert_eq!(f, 160.08);
        assert_eq!(
            offset(&w, f, 564.0, 174.0),
            point(201.95999999999998, 6.959999999999994)
        );
        // An output with no working position is left out.
        let mut partial = working.clone();
        partial.remove("DP-1");
        assert_eq!(world(&outputs, &partial).height, 1944.0);
        // A release within a pixel commits nothing.
        assert!(!moved_enough(point(192.9, 1080.5), point(192.0, 1080.0)));
        assert!(moved_enough(point(193.5, 1080.0), point(192.0, 1080.0)));
        assert!(moved_enough(point(192.0, 1078.5), point(192.0, 1080.0)));
    }

    #[test]
    fn a_mirror_is_neither_offered_nor_mirrored_onto() {
        let mut outputs = fixture();
        let all = |options: Vec<(Value, String)>| -> Vec<String> {
            options.into_iter().map(|(_, label)| label).collect()
        };
        assert_eq!(
            all(mirror_options(&outputs, "DP-1")),
            ["off (extend)", "eDP-1", "HDMI-A-3"]
        );
        outputs[0].enabled = false;
        assert_eq!(
            all(mirror_options(&outputs, "eDP-1")),
            ["off (extend)", "HDMI-A-3"]
        );
        assert_eq!(mirror_options(&outputs, "eDP-1")[0].0, Value::Null);
        assert_eq!(
            mirror_options(&outputs, "eDP-1")[1].0,
            Value::from("HDMI-A-3")
        );
    }

    /// xorshift64* (spec/experiment.js), for the random drags.
    struct Rng(u64);

    impl Rng {
        /// In [0, 1), from the top 53 bits.
        fn next(&mut self) -> f64 {
            let mut s = self.0;
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            self.0 = s;
            (s.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
        }

        fn below(&mut self, n: usize) -> usize {
            ((self.next() * n as f64) as usize).min(n - 1)
        }

        /// A multiple of 1/8 in [lo, hi].
        fn eighth(&mut self, lo: i64, hi: i64) -> f64 {
            (lo * 8 + self.below(((hi - lo) * 8 + 1) as usize) as i64) as f64 / 8.0
        }
    }

    /// No commit leaves two outputs of the layout overlapping where the
    /// compositor lays them out, whatever the drops: 250 chains of 10
    /// drags, each starting from the last one's working positions. Each
    /// chain starts as a flush row, its outputs do not change, and every
    /// drag starts at a whole position, so nothing overlaps before a drag;
    /// [`session_steps_never_make_an_overlap`] has the rest.
    #[test]
    fn commits_never_overlap() {
        const HERS: [(&str, i64, i64, f64); 4] = [
            ("DP-1", 1920, 515, 1.0),
            ("eDP-1", 1920, 1080, 1.25),
            ("HDMI-A-3", 1920, 1080, 1.0),
            ("HDMI-A-1", 2560, 1440, 1.0),
        ];
        const NAMES: [&str; 5] = ["eDP-1", "DP-1", "HDMI-A-1", "HDMI-A-3", "DP-2"];
        const SIZES: [(i64, i64); 7] = [
            (1920, 1080),
            (1920, 515),
            (3840, 2160),
            (2560, 1440),
            (1366, 768),
            (1280, 1024),
            (2880, 1800),
        ];
        const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
        let mut rng = Rng(20261129);
        let mut outcomes: BTreeMap<String, usize> = BTreeMap::new();
        let mut commits = 0;
        for chain in 0..250 {
            let n = 2 + rng.below(3);
            let mut outputs = Vec::new();
            let mut pool: Vec<usize> = (0..if chain % 2 == 0 {
                HERS.len()
            } else {
                NAMES.len()
            })
                .collect();
            for _ in 0..n {
                let pick = pool.remove(rng.below(pool.len()));
                outputs.push(if chain % 2 == 0 {
                    let (name, width, height, scale) = HERS[pick];
                    output(name, width, height, scale, 0.0, 0.0)
                } else {
                    let (width, height) = SIZES[rng.below(SIZES.len())];
                    output(
                        NAMES[pick],
                        width,
                        height,
                        SCALES[rng.below(SCALES.len())],
                        0.0,
                        0.0,
                    )
                });
            }
            if chain % 5 == 4 {
                let mut disabled = output("DP-3", 1920, 1080, 1.0, 0.0, 0.0);
                disabled.enabled = false;
                let mut mirror = output("HDMI-A-2", 1280, 1024, 1.0, 0.0, 0.0);
                mirror.enabled = false;
                let mut no_mode = output("Virtual-1", 1, 1, 1.0, 0.0, 0.0);
                no_mode.resolution = None;
                outputs.extend([disabled, mirror, no_mode]);
            }
            let mut outputs = sorted(outputs);
            // A row, flush, at whole positions.
            let mut x = 0.0;
            for output in &mut outputs {
                output.position = point(x, 0.0);
                if let Some(size) = output.layout_size().filter(|_| output.in_layout()) {
                    x += size.width;
                }
            }
            let laid: Vec<String> = outputs
                .iter()
                .filter(|output| output.in_layout())
                .map(|output| output.name.clone())
                .collect();
            let mut working = live_positions(&outputs);
            for _ in 0..10 {
                let name = &laid[rng.below(laid.len())];
                let from = working[name];
                let drop = point(
                    from.x + rng.eighth(-3000, 3000),
                    from.y + rng.eighth(-3000, 3000),
                );
                working.insert(name.clone(), drop);
                let snap_on = rng.next() < 0.7;
                let commit = commit_drag(&outputs, &working, name, from, snap_on);
                commits += 1;
                *outcomes.entry(format!("{:?}", commit.outcome)).or_default() += 1;
                let what =
                    format!("chain {chain}: {name} from {from:?} to {drop:?}, snapping {snap_on}");
                // Every output in the layout, in list order, and no other.
                let written: Vec<&String> =
                    commit.committed.iter().map(|(name, _, _)| name).collect();
                assert_eq!(written, laid.iter().collect::<Vec<_>>(), "{what}");
                // The origin is (0, 0).
                assert_eq!(
                    commit.committed.iter().map(|c| c.1).min(),
                    Some(0),
                    "{what}"
                );
                assert_eq!(
                    commit.committed.iter().map(|c| c.2).min(),
                    Some(0),
                    "{what}"
                );
                // Nothing overlaps.
                assert_eq!(
                    overlapping(&outputs, &layout_of(&commit.committed)),
                    [],
                    "{what}"
                );
                // The working copy holds the committed positions, and every
                // other output's as it was.
                for (name, p) in &commit.working {
                    match commit.committed.iter().find(|c| &c.0 == name) {
                        Some((_, x, y)) => assert_eq!(*p, point(*x as f64, *y as f64), "{what}"),
                        None => assert_eq!(*p, working[name], "{what}: {name}"),
                    }
                }
                assert_eq!(commit.working.len(), outputs.len(), "{what}");
                working = commit.working;
            }
        }
        assert_eq!(commits, 2500);
        // Most drops are kept; some go back (about 1 in 200 in spec.md's
        // measure).
        assert!(outcomes["Kept"] > 2000, "{outcomes:?}");
        // The guard after rounding is never needed ([`Outcome`]).
        assert!(!outcomes.contains_key("AsideAfterRounding"), "{outcomes:?}");
        eprintln!("commits_never_overlap: {commits} commits: {outcomes:?}");
    }

    /// Chains as a session makes them (the slice 10 geometry review's
    /// steps): between drags, a scale change, an output turned off or on,
    /// a release that did not commit (the tile left up to 0.875 px off),
    /// drags of tiles out of the layout, and chains that start overlapping.
    /// Two outputs can then overlap before a commit (oddities O3, O11 and
    /// O17 of spec.md), and a commit writes that, rounded. After every
    /// commit: the layout's outputs written, in list order; the origin
    /// (0, 0); the dragged output overlapping nothing; and no two outputs
    /// overlapping that did not overlap in the working copy.
    #[test]
    fn session_steps_never_make_an_overlap() {
        const NAMES: [&str; 6] = ["eDP-1", "DP-1", "HDMI-A-1", "HDMI-A-3", "DP-2", "Virtual-1"];
        const SIZES: [(i64, i64); 8] = [
            (1920, 1080),
            (1920, 515),
            (3840, 2160),
            (2560, 1440),
            (1366, 768),
            (1280, 1024),
            (2880, 1800),
            (1080, 1920),
        ];
        const SCALES: [f64; 7] = [1.0, 1.2, 1.25, 1.5, 1.75, 2.0, 3.0];
        let mut rng = Rng(20261130);
        let mut outcomes: BTreeMap<String, usize> = BTreeMap::new();
        // Commits where two outputs other than the dragged one overlapped
        // before, and commits that wrote such an overlap.
        let (mut commits, mut overlapping_before, mut written_overlapping) = (0, 0, 0);
        for chain in 0..3000 {
            let n = 2 + rng.below(4);
            let mut pool: Vec<usize> = (0..NAMES.len()).collect();
            let mut outputs = Vec::new();
            for _ in 0..n {
                let name = NAMES[pool.remove(rng.below(pool.len()))];
                let (width, height) = SIZES[rng.below(SIZES.len())];
                let mut new = output(
                    name,
                    width,
                    height,
                    SCALES[rng.below(SCALES.len())],
                    0.0,
                    0.0,
                );
                if name == "Virtual-1" {
                    new.resolution = None;
                }
                new.enabled = rng.next() < 0.85;
                outputs.push(new);
            }
            let mut outputs = sorted(outputs);
            // A flush row, or every third chain heaped within 1200x800 px in
            // eighths, which overlaps.
            let mut x = 0.0;
            for output in &mut outputs {
                if chain % 3 == 0 {
                    output.position = point(rng.eighth(-600, 600), rng.eighth(-400, 400));
                } else {
                    output.position = point(x, 0.0);
                    x += output.layout_size().map_or(0.0, |size| size.width);
                }
            }
            let mut working = live_positions(&outputs);
            for _ in 0..12 {
                // Mostly an output in the layout; a tile out of it too.
                let laid: Vec<usize> = (0..outputs.len())
                    .filter(|i| outputs[*i].in_layout())
                    .collect();
                let i = if !laid.is_empty() && rng.next() < 0.8 {
                    laid[rng.below(laid.len())]
                } else {
                    rng.below(outputs.len())
                };
                let name = outputs[i].name.clone();
                match rng.below(10) {
                    0 => outputs[i].scale = SCALES[rng.below(SCALES.len())],
                    1 => outputs[i].enabled = !outputs[i].enabled,
                    2 => {
                        let from = working[&name];
                        let nudge = point(
                            from.x + rng.below(8) as f64 / 8.0,
                            from.y + rng.below(8) as f64 / 8.0,
                        );
                        assert!(!moved_enough(nudge, from));
                        working.insert(name, nudge);
                    }
                    _ => {
                        let from = working[&name];
                        let drop = point(
                            from.x + rng.eighth(-3000, 3000),
                            from.y + rng.eighth(-3000, 3000),
                        );
                        working.insert(name.clone(), drop);
                        let snap_on = rng.next() < 0.7;
                        let commit = commit_drag(&outputs, &working, &name, from, snap_on);
                        commits += 1;
                        *outcomes.entry(format!("{:?}", commit.outcome)).or_default() += 1;
                        let what = format!(
                            "chain {chain}: {name} from {from:?} to {drop:?}, snapping {snap_on}"
                        );
                        let laid: Vec<&str> = outputs
                            .iter()
                            .filter(|output| output.in_layout())
                            .map(|output| output.name.as_str())
                            .collect();
                        let written: Vec<&str> =
                            commit.committed.iter().map(|c| c.0.as_str()).collect();
                        assert_eq!(written, laid, "{what}");
                        if !laid.is_empty() {
                            assert_eq!(
                                commit.committed.iter().map(|c| c.1).min(),
                                Some(0),
                                "{what}"
                            );
                            assert_eq!(
                                commit.committed.iter().map(|c| c.2).min(),
                                Some(0),
                                "{what}"
                            );
                        }
                        let before = overlapping(&outputs, &working);
                        overlapping_before +=
                            usize::from(before.iter().any(|(a, b)| *a != name && *b != name));
                        let after = overlapping(&outputs, &layout_of(&commit.committed));
                        written_overlapping += usize::from(!after.is_empty());
                        for pair in after {
                            assert!(
                                pair.0 != name && pair.1 != name,
                                "{what}: the dragged output overlaps {pair:?}"
                            );
                            assert!(before.contains(&pair), "{what}: {pair:?} is new");
                        }
                        for (other, p) in &commit.working {
                            match commit.committed.iter().find(|c| &c.0 == other) {
                                Some((_, x, y)) => {
                                    assert_eq!(*p, point(*x as f64, *y as f64), "{what}")
                                }
                                None => assert_eq!(*p, working[other], "{what}: {other}"),
                            }
                        }
                        assert_eq!(commit.working.len(), outputs.len(), "{what}");
                        working = commit.working;
                    }
                }
            }
        }
        eprintln!(
            "session_steps_never_make_an_overlap: {commits} commits, {overlapping_before} with others overlapping before, {written_overlapping} writing that: {outcomes:?}"
        );
        // Every way a drop can go but the guard is met, the guard never is
        // ([`Outcome`]), and the steps do make overlaps for commits to meet.
        for outcome in ["Kept", "BackWhereItWas", "Aside", "NotInLayout"] {
            assert!(
                outcomes.get(outcome).is_some_and(|n| *n > 0),
                "{outcomes:?}"
            );
        }
        assert!(!outcomes.contains_key("AsideAfterRounding"), "{outcomes:?}");
        assert!(commits > 20000 && overlapping_before > 0 && written_overlapping > 0);
    }

    // ---- The QML oracle (slice10/spec.md section 9) ----------------------

    /// Two numbers equal to within a few steps of the last bit: the
    /// oracle's answers are node's shortest digits, which serde_json can
    /// read a step off (store.rs, `exact`).
    fn near(a: f64, b: f64) -> bool {
        a == b || (a - b).abs() <= 4.0 * f64::EPSILON * a.abs().max(b.abs())
    }

    /// `kit::same`, with numbers [`near`].
    fn agree(a: &Value, b: &Value) -> bool {
        kit::same_with(a, b, &|a, b| match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => near(a, b),
            _ => false,
        })
    }

    fn point_json(p: Point) -> Value {
        json!({"x": p.x, "y": p.y})
    }

    fn layout_json(layout: &Layout) -> Value {
        Value::Object(
            layout
                .iter()
                .map(|(name, p)| (name.clone(), point_json(*p)))
                .collect(),
        )
    }

    fn layout_from(value: &Value) -> Layout {
        value
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, p)| (name.clone(), point_from(p)))
            .collect()
    }

    fn point_from(value: &Value) -> Point {
        point(
            value["x"].as_f64().unwrap_or_default(),
            value["y"].as_f64().unwrap_or_default(),
        )
    }

    fn mode_json(mode: Option<&Mode>) -> Value {
        mode.map_or(Value::Null, |mode| {
            json!({
                "width": mode.width,
                "height": mode.height,
                "refreshRate": mode.refresh_rate,
                "clockKhz": mode.clock_khz,
            })
        })
    }

    fn options_json(options: &[(Value, String)]) -> Value {
        options
            .iter()
            .map(|(value, label)| json!({"label": label, "value": value}))
            .collect()
    }

    /// What a dropdown shows for `current` among `options`: the label of the
    /// option that is it, else `kit::unlisted` (DropdownPicker.qml:35-43).
    pub(crate) fn shown(options: &[(Value, String)], current: &Value) -> String {
        options
            .iter()
            .find(|(value, _)| kit::same(value, current))
            .map_or_else(|| kit::unlisted(current), |(_, label)| label.clone())
    }

    fn outcome_name(outcome: Outcome) -> &'static str {
        match outcome {
            Outcome::Kept => "kept",
            Outcome::BackWhereItWas => "back where it was",
            Outcome::Aside => "aside",
            Outcome::AsideAfterRounding => "aside after rounding",
            Outcome::NotInLayout => "not in the layout",
        }
    }

    fn expect(what: &str, port: &Value, qml: &Value) -> Result<(), String> {
        if agree(port, qml) {
            Ok(())
        } else {
            Err(format!("{what}: the port has {port}, the QML {qml}"))
        }
    }

    /// One case of slice10/oracle/run.js, as the page it builds: the
    /// geometry through the refresh (order, positions, selection), then the
    /// case's selection, working positions and pending flag. Ok names what
    /// kind of agreement it was, for the tally.
    fn oracle_case(case: &Value, qml: &Value) -> Result<String, String> {
        use crate::modes;
        if let Some(error) = qml.get("error") {
            return Err(format!("the QML threw: {error}"));
        }
        let settings = case.get("settings").cloned().unwrap_or_else(|| json!({}));
        let outputs = case
            .get("geometry")
            .and_then(parse_geometry)
            .unwrap_or_default();
        let mut selected = first_selection(&outputs, "");
        if let Some(name) = case.get("selected").and_then(Value::as_str) {
            selected = name.to_owned();
        }
        let working = case
            .get("positions")
            .map_or_else(|| live_positions(&outputs), layout_from);
        let pending = case.get("pending") == Some(&Value::Bool(true));
        let sel = outputs.iter().find(|output| output.name == selected);
        let args = case.get("args").cloned().unwrap_or_else(|| json!({}));
        let named = || args["name"].as_str().unwrap_or_default().to_owned();
        let arg_output = || -> Option<LiveOutput> {
            match args.get("output") {
                Some(output) => Some(parse_output(
                    output["name"].as_str().unwrap_or_default(),
                    output,
                )),
                None => outputs
                    .iter()
                    .find(|output| output.name == named())
                    .cloned(),
            }
        };
        let bpc = args["bpc"].as_u64().unwrap_or(8) as u32;
        let laid: Vec<&LiveOutput> = outputs.iter().filter(|output| output.in_layout()).collect();
        let op = case["op"].as_str().unwrap_or_default();
        match op {
            "refresh" => {
                let names = |keep: &dyn Fn(&LiveOutput) -> bool| -> Value {
                    outputs
                        .iter()
                        .filter(|output| keep(output))
                        .map(|output| output.name.clone())
                        .collect()
                };
                expect("order", &names(&|_| true), &qml["order"])?;
                expect("selected", &json!(selected), &qml["selected"])?;
                expect("positions", &layout_json(&working), &qml["layoutPositions"])?;
                expect("enabled", &names(&LiveOutput::in_layout), &qml["enabled"])?;
                expect(
                    "canvas",
                    &names(&|output| output.resolution.is_some()),
                    &qml["canvas"],
                )?;
            }
            "commitDrag" | "proposedCommit" => {
                let name = named();
                let from = args.get("from").map_or_else(
                    || {
                        outputs
                            .iter()
                            .find(|output| output.name == name)
                            .map_or(Point::default(), |output| output.position)
                    },
                    point_from,
                );
                let commit = commit_drag(&outputs, &working, &name, from, snap_enabled(&settings));
                // The port's own promises, whatever the QML did.
                let written: Vec<&str> = commit.committed.iter().map(|c| c.0.as_str()).collect();
                let in_layout: Vec<&str> = laid.iter().map(|output| output.name.as_str()).collect();
                if written != in_layout {
                    return Err(format!(
                        "committed {written:?}, not the layout's {in_layout:?}"
                    ));
                }
                if !commit.committed.is_empty()
                    && (commit.committed.iter().map(|c| c.1).min() != Some(0)
                        || commit.committed.iter().map(|c| c.2).min() != Some(0))
                {
                    return Err(format!("the origin is not (0, 0): {:?}", commit.committed));
                }
                let crossing = overlapping(&outputs, &layout_of(&commit.committed));
                let before: Vec<(String, String)> = overlapping(&outputs, &working)
                    .into_iter()
                    .filter(|(a, b)| *a != name && *b != name)
                    .collect();
                if crossing.iter().any(|(a, b)| *a == name || *b == name)
                    || (before.is_empty() && !crossing.is_empty())
                {
                    return Err(format!("the port's commit overlaps: {crossing:?}"));
                }
                let port = Value::Object(
                    commit
                        .committed
                        .iter()
                        .map(|(name, x, y)| (name.clone(), json!({"x": x, "y": y})))
                        .collect(),
                );
                if op == "proposedCommit" {
                    expect("committed", &port, &qml["committed"])?;
                    expect(
                        "working",
                        &layout_json(&commit.working),
                        &qml["layoutPositions"],
                    )?;
                    expect(
                        "outcome",
                        &json!(outcome_name(commit.outcome)),
                        &qml["outcome"],
                    )?;
                    return Ok(format!(
                        "proposedCommit: identical, {}",
                        outcome_name(commit.outcome)
                    ));
                }
                // The QML's own commit: the same, to the bit, wherever it
                // left the dragged output clear, whole sizes or not (the
                // slice 10 fixer, 29/11/2026; it was within a pixel for
                // fractional sizes before).
                let theirs = layout_from(&qml["committed"]);
                if overlapping(&outputs, &theirs)
                    .iter()
                    .any(|(a, b)| *a == name || *b == name)
                {
                    return Ok(
                        "commitDrag: the QML's leaves the dragged output overlapping, the port's does not"
                            .into(),
                    );
                }
                let whole = laid.iter().all(|output| {
                    output
                        .logical_size()
                        .is_some_and(|size| size.width.fract() == 0.0 && size.height.fract() == 0.0)
                });
                expect("committed", &port, &qml["committed"])?;
                expect(
                    "working",
                    &layout_json(&commit.working),
                    &qml["layoutPositions"],
                )?;
                return Ok(format!(
                    "commitDrag: identical ({} sizes{})",
                    if whole { "whole" } else { "fractional" },
                    if overlapping(&outputs, &theirs).is_empty() {
                        ""
                    } else {
                        ", others overlapping"
                    }
                ));
            }
            "resolveOverlaps" => {
                let mut positions = working.clone();
                resolve_overlaps(&laid, &mut positions, &named(), Measure::Logical);
                expect("positions", &layout_json(&positions), qml)?;
            }
            "modeOptions" => {
                let options = modes::mode_options(sel, &settings);
                let current = modes::mode_current(sel, &settings);
                expect("options", &options_json(&options), &qml["options"])?;
                expect("current", &current, &qml["current"])?;
                expect(
                    "label",
                    &json!(shown(&options, &current)),
                    &qml["currentLabel"],
                )?;
            }
            "mirror" => {
                let options = mirror_options(&outputs, &selected);
                let current = sel
                    .and_then(|output| display_setting(&settings, &output.name, "mirror"))
                    .cloned()
                    .unwrap_or(Value::Null);
                expect("options", &options_json(&options), &qml["options"])?;
                expect("current", &current, &qml["current"])?;
                expect(
                    "label",
                    &json!(shown(&options, &current)),
                    &qml["currentLabel"],
                )?;
            }
            "controls" => {
                let enabled = sel.is_none_or(|output| {
                    Reading::UnlessFalse.on(display_setting(&settings, &output.name, "enabled")
                        .unwrap_or(&Value::Bool(true)))
                });
                expect("enabled", &json!(enabled), &qml["enabledChecked"])?;
                expect(
                    "hdr shown",
                    &json!(modes::hdr_switch_shown(sel, &settings)),
                    &qml["hdrVisible"],
                )?;
                let checked = sel.is_some_and(|output| modes::hdr_on(&settings, output));
                expect("hdr checked", &json!(checked), &qml["hdrChecked"])?;
                expect("snap", &json!(snap_enabled(&settings)), &qml["snapEnabled"])?;
            }
            "hdrToggle" => {
                let toggle = modes::hdr_toggle(
                    sel,
                    sel.and_then(|output| output.resolution.as_ref()),
                    args["value"] == Value::Bool(true),
                );
                let patch: serde_json::Map<String, Value> = toggle
                    .patch
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.clone()))
                    .collect();
                expect("patches", &json!([[selected, patch]]), &qml["patches"])?;
                expect("risky", &json!(1), &qml["risky"])?;
                let note = match toggle.note {
                    modes::Note::Keep => args["note"].as_str().unwrap_or_default().to_owned(),
                    modes::Note::Clear => String::new(),
                    modes::Note::Set(note) => note,
                };
                expect("note", &json!(note), &qml["note"])?;
            }
            "requiredBpc" => {
                expect(
                    "bpc",
                    &json!(modes::required_bpc(&settings, arg_output().as_ref())),
                    qml,
                )?;
            }
            "modeBandwidthGbps" => {
                let mode = parse_mode(&args["mode"]).ok_or("no mode")?;
                expect("Gbps", &json!(modes::mode_bandwidth_gbps(&mode, bpc)), qml)?;
            }
            "modeFits" => {
                let mode = parse_mode(&args["mode"]).ok_or("no mode")?;
                let fits = arg_output().and_then(|output| modes::mode_fits(&output, &mode, bpc));
                expect("fits", &json!(fits), qml)?;
            }
            "bestFittingMode" => {
                let output = arg_output();
                let best = output
                    .as_ref()
                    .and_then(|output| modes::best_fitting_mode(output, bpc));
                expect("best", &mode_json(best), qml)?;
            }
            "sameMode" => {
                let (a, b) = (
                    parse_mode(&args["a"]).ok_or("no a")?,
                    parse_mode(&args["b"]).ok_or("no b")?,
                );
                expect("same", &json!(modes::same_mode(&a, &b)), qml)?;
            }
            "logicalSize" => {
                let size = arg_output()
                    .and_then(|output| output.logical_size())
                    .ok_or("no size")?;
                expect(
                    "size",
                    &json!({"width": size.width, "height": size.height}),
                    qml,
                )?;
            }
            "rectsOverlap" => {
                let r: Vec<f64> = args["r"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_f64)
                    .collect();
                let [ax, ay, aw, ah, bx, by, bw, bh] = r[..] else {
                    return Err("r is not 8 numbers".into());
                };
                let a = (
                    point(ax, ay),
                    Size {
                        width: aw,
                        height: ah,
                    },
                );
                let b = (
                    point(bx, by),
                    Size {
                        width: bw,
                        height: bh,
                    },
                );
                expect("overlap", &json!(rects_overlap(a.0, a.1, b.0, b.1)), qml)?;
            }
            "subpixel" => {
                let options = modes::subpixel_options(sel);
                let current = modes::subpixel_current(sel, &settings);
                expect(
                    "mismatch",
                    &json!(modes::subpixel_mismatch(sel, &settings, pending)),
                    &qml["mismatch"],
                )?;
                let status = modes::subpixel_status(sel, &settings, pending).unwrap_or_default();
                expect("status", &json!(status), &qml["status"])?;
                expect("options", &options_json(&options), &qml["options"])?;
                expect("current", &current, &qml["current"])?;
                expect(
                    "label",
                    &json!(shown(&options, &current)),
                    &qml["currentLabel"],
                )?;
            }
            "linkLine" => {
                let line = modes::link_line(sel, &settings).unwrap_or_default();
                expect("line", &json!(line), qml)?;
            }
            "world" => {
                let (width, height) = (
                    args["width"].as_f64().unwrap_or_default(),
                    args["height"].as_f64().unwrap_or_default(),
                );
                let w = world(&outputs, &working);
                let f = fit(&w, width, height);
                let port = json!({
                    "world": {"x": w.x, "y": w.y, "width": w.width, "height": w.height},
                    "fit": f,
                    "offset": point_json(offset(&w, f, width, height)),
                });
                expect("world", &port, qml)?;
            }
            "moved" => {
                let moved = moved_enough(point_from(&args["pos"]), point_from(&args["start"]));
                expect("moved", &json!(moved), qml)?;
            }
            other => return Err(format!("no such op here: {other}")),
        }
        Ok(op.to_owned())
    }

    /// The worked cases of the displays page and what the QML answered to
    /// each. On 29/11/2026 the QML's own code (DisplaysPage.qml, run under
    /// node by slice10/oracle/run.js) was given the cases of
    /// fixtures/qml-worked-cases.json, and fixtures/qml-worked-expected.json
    /// is what it answered. The QML was deleted on 5/12/2026, so the two
    /// files cannot be made again: a new case is a test of its own.
    const QML_CASES: &str = include_str!("fixtures/qml-worked-cases.json");
    const QML_ANSWERS: &str = include_str!("fixtures/qml-worked-expected.json");

    /// The port answers each worked case as the QML did.
    /// `MINKACONF_ORACLE_CASES` and `MINKACONF_ORACLE_EXPECTED` name another
    /// pair of files to compare instead, which is how the 5,000 random
    /// cases of slice10/oracle were run.
    #[test]
    fn the_qml_oracle_agrees() {
        let read = |name: &str, kept: &str| -> Vec<Value> {
            match std::env::var_os(name) {
                Some(path) => serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap(),
                None => serde_json::from_str(kept).unwrap(),
            }
        };
        let (cases, answers) = (
            read("MINKACONF_ORACLE_CASES", QML_CASES),
            read("MINKACONF_ORACLE_EXPECTED", QML_ANSWERS),
        );
        assert!(!cases.is_empty());
        assert_eq!(cases.len(), answers.len());
        let mut tally: BTreeMap<String, usize> = BTreeMap::new();
        let mut failures = Vec::new();
        for (case, answer) in cases.iter().zip(&answers) {
            assert_eq!(case["id"], answer["id"]);
            match oracle_case(case, &answer["result"]) {
                Ok(kind) => *tally.entry(kind).or_default() += 1,
                Err(why) => failures.push(format!("{}: {why}", case["id"])),
            }
        }
        eprintln!(
            "the_qml_oracle_agrees: {} cases, {} disagree",
            cases.len(),
            failures.len()
        );
        for (kind, n) in &tally {
            eprintln!("  {n:5}  {kind}");
        }
        assert!(
            failures.is_empty(),
            "{} of {} cases disagree; the first:\n{}",
            failures.len(),
            cases.len(),
            failures[..failures.len().min(20)].join("\n")
        );
    }

    /// The `outputs.get` fixture (revision 6) of geometry.json's outputs.
    pub(crate) const OUTPUTS: &str = include_str!("fixtures/outputs.json");

    #[test]
    fn an_outputs_reply_parses_as_debug_geometry_does_with_what_it_adds() {
        let six = parse_geometry(&serde_json::from_str(OUTPUTS).unwrap()).unwrap();
        let five = fixture();
        assert_eq!(names(&six), names(&five));
        for (new, old) in six.iter().zip(&five) {
            // Every debug.geometry field the same.
            let mut plain = new.clone();
            plain.placement = None;
            plain.current_mode = None;
            plain.kept_on = false;
            for mode in &mut plain.available_modes {
                mode.fits = None;
            }
            assert_eq!(&plain, old, "{}", old.name);
            // What revision 6 adds; debug.geometry has none of it.
            assert_eq!(new.placement, Some(Placement::Extend), "{}", new.name);
            assert_eq!(old.placement, None);
            assert_eq!(old.current_mode, None);
            assert!(old.available_modes.iter().all(|mode| mode.fits.is_none()));
        }
        let tv = find(&six, "HDMI-A-3");
        assert_eq!(
            tv.current_mode,
            Some(Mode {
                width: 1920,
                height: 1080,
                refresh_rate: 60.0,
                clock_khz: Some(148500.0),
                fits: Some(Fits {
                    bpc8: Some(Some(true)),
                    bpc10: Some(Some(true)),
                }),
            })
        );
        // 4K@60 on HDMI 2.0: 594000 fits at 8 and not at 10 (742500).
        assert_eq!(
            tv.available_modes[0].fits,
            Some(Fits {
                bpc8: Some(Some(true)),
                bpc10: Some(Some(false)),
            })
        );
        // No link: null, which is "unknown".
        let dp = find(&six, "DP-1");
        assert_eq!(
            dp.available_modes[0].fits,
            Some(Fits {
                bpc8: Some(None),
                bpc10: Some(None),
            })
        );
        assert_eq!(dp.available_modes[0].fits.unwrap().at(10), Some(None));
        assert_eq!(dp.available_modes[0].fits.unwrap().at(12), None);
        let reply: Value = serde_json::from_str(OUTPUTS).unwrap();
        assert_eq!(parse_docked(&reply), Some(None));
        // The trial is read and left alone; a mode with no fits key is as
        // debug.geometry's.
        assert!(reply["tentative"].is_null());
        assert_eq!(
            parse_mode(&json!({"width": 1, "height": 1, "refreshRate": 60}))
                .unwrap()
                .fits,
            None
        );
        assert_eq!(
            parse_mode(&json!({"width": 1, "height": 1, "refreshRate": 60, "fits10": true}))
                .unwrap()
                .fits,
            Some(Fits {
                bpc8: None,
                bpc10: Some(Some(true)),
            })
        );
        // A whole reply line, as a --geometry file holds it.
        let line = json!({ "id": 3, "result": reply });
        assert_eq!(parse_geometry(&line).unwrap(), six);
        assert_eq!(parse_docked(&line), Some(None));
        assert_eq!(parse_docked(&serde_json::from_str(FIXTURE).unwrap()), None);
    }

    #[test]
    fn where_an_output_stands_is_the_replys_word_or_the_configs_rule() {
        let docked: Value =
            serde_json::from_str(include_str!("fixtures/outputs-docked.json")).unwrap();
        let six = parse_geometry(&docked).unwrap();
        let edp = find(&six, "eDP-1");
        assert_eq!(edp.placement, Some(Placement::Disabled { docked: true }));
        assert_eq!(
            parse_docked(&docked),
            Some(Some(Docked {
                by: "HDMI-A-1".into(),
                off: vec!["eDP-1".into(), "eDP-2".into()],
            }))
        );
        assert_eq!(
            placement(edp, &six, &json!({})),
            Placement::Disabled { docked: true }
        );
        let mirror: Value =
            serde_json::from_str(include_str!("fixtures/outputs-mirror.json")).unwrap();
        let six = parse_geometry(&mirror).unwrap();
        assert_eq!(
            find(&six, "DP-1").placement,
            Some(Placement::Mirror {
                source: Some("eDP-1".into())
            })
        );
        // An older session's: worked out as the config works it out.
        let mut five = fixture();
        assert_eq!(docked_by(&five, None), None);
        let none = json!({});
        assert_eq!(placement(&five[0], &five, &none), Placement::Extend);
        five[0].enabled = false;
        assert_eq!(
            placement(&five[0], &five, &none),
            Placement::Disabled { docked: false }
        );
        let mirroring = json!({"displays": {"DP-1": {"mirror": "eDP-1"}}});
        assert_eq!(
            placement(&five[0], &five, &mirroring),
            Placement::Mirror {
                source: Some("eDP-1".into())
            }
        );
        // HDMI-A-1 among them docks eDP-1 and eDP-2, and nothing else.
        five[2].name = "HDMI-A-1".into();
        five[1].enabled = false;
        assert_eq!(
            placement(&five[1], &five, &mirroring),
            Placement::Disabled { docked: true }
        );
        assert_eq!(
            placement(&five[0], &five, &mirroring),
            Placement::Mirror {
                source: Some("eDP-1".into())
            }
        );
        assert_eq!(
            docked_by(&five, None),
            Some(Docked {
                by: DOCK.into(),
                off: vec!["eDP-1".into(), "eDP-2".into()],
            })
        );
        // The reply's word wins: not docked, though HDMI-A-1 is there.
        assert_eq!(docked_by(&five, Some(&None)), None);
    }

    #[test]
    fn a_commit_names_what_was_in_the_way_and_how_far_it_moved_the_rest() {
        let (outputs, working) = oscillation();
        let commit = commit_drag(&outputs, &working, "HDMI-A-1", point(6262.0, 2593.0), true);
        assert_eq!(commit.outcome, Outcome::BackWhereItWas);
        assert!(!commit.in_the_way.is_empty(), "{commit:?}");
        assert!(
            commit
                .in_the_way
                .iter()
                .all(|name| ["eDP-1", "HDMI-A-3", "DP-1"].contains(&name.as_str())),
            "{:?}",
            commit.in_the_way
        );
        let aside = commit_drag(&outputs, &working, "HDMI-A-1", point(0.0, 0.0), true);
        assert_eq!(aside.outcome, Outcome::Aside);
        assert!(!aside.in_the_way.is_empty());
        // Kept: nothing in the way; the least corner already (0, 0).
        let outputs = fixture();
        let mut working = live_positions(&outputs);
        working.insert("DP-1".into(), point(99.8, 1950.1));
        let kept = commit_drag(&outputs, &working, "DP-1", point(0.0, 1944.0), true);
        assert_eq!(kept.outcome, Outcome::Kept);
        assert!(kept.in_the_way.is_empty());
        assert_eq!(kept.shift, point(0.0, 0.0));
        // Free positioning far up and left: everything else moves by what
        // the normalising took off, unrounded.
        let mut working = live_positions(&outputs);
        working.insert("DP-1".into(), point(-3000.4, -2000.25));
        let free = commit_drag(&outputs, &working, "DP-1", point(0.0, 1944.0), false);
        assert_eq!(free.outcome, Outcome::Kept);
        assert_eq!(free.shift, point(3000.4, 2000.25));
        // Nothing in the layout: no shift.
        let mut off = outputs.clone();
        off.iter_mut().for_each(|output| output.enabled = false);
        let none = commit_drag(&off, &live_positions(&off), "DP-1", point(0.0, 0.0), true);
        assert_eq!(none.outcome, Outcome::NotInLayout);
        assert_eq!(none.shift, point(0.0, 0.0));
        assert!(none.in_the_way.is_empty());
    }
}
