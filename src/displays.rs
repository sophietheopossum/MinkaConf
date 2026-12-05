//! What the displays page holds and does, apart from its view
//! (`pages/displays.rs`): the outputs the session reports and where they
//! came from, the working copy of their positions, the selection, the HDR
//! note, a grab of a tile, the guard of a risky change and its countdown,
//! and the refreshes (DisplaysPage.qml:14-281, :812-818, and the display
//! part of Settings.qml:66-142). It is made once, in the window's state
//! (`AppState::new`), so a page switch ends none of it and the countdown's
//! dialog, which the frame shows, is over every page.
//!
//! Every display change of the page goes through [`change`], which takes
//! one of two ways (spec-page.md 6.1, the main session's decision M1):
//! - **On trial** (a session of revision 6 or newer, connected, a link to it,
//!   and no `--no-apply`): a risky change (a mode, mirroring, turning an
//!   output on or off, HDR), and any display change while one is on trial,
//!   is sent as `displays.try` with the whole tentative `displays`, and the
//!   file does not change. The compositor undoes it to the file's settings
//!   when the connection that asked goes away (the window closed, MinkaConf
//!   crashing or killed), at its deadline, or when asked to
//!   (`displays.undo`), which the page does when its countdown runs out.
//!   Keep writes the file, hands the settings on as every change is
//!   (`settings.apply`), and then sends `displays.keep` (D4: the file is the
//!   commit point). A change that is not risky with nothing on trial is
//!   written at once, as the QML wrote it (the drag commit, scale,
//!   subpixel).
//! - **The store's countdown** (offline, an older session, `--no-apply`,
//!   or no link, as in a picture): the QML's guard as slice 2 ported it
//!   (`Store::risky`): the file is written at the change; keep confirms; the
//!   countdown's end puts `displays` back, written and handed on, as does
//!   closing the window. A crash leaves the change, which the older
//!   session's note on the page says (M3).
//!
//! Both count down 12 one-second ticks from when the last risky change was
//! made, each armed for `anchor + k s` so lateness does not add up, in the
//! md3e dialog the frame shows (H2). There is no "revert now" button (H1).
//!
//! The outputs come from `outputs.get` on a session of revision 6, which
//! says what the config asked of each output, the mode it runs with its
//! clock, whether each mode fits its link by the compositor's own rule, and
//! whether HDMI-A-1 docks (ipc-contract.md 2); from `debug.geometry` on an
//! older one, whose gaps the page fills by the config's own rules
//! (`arrange::placement`, `arrange::docked_by`); or from the file
//! `--geometry` names, read again at every refresh. They are asked at the
//! page's first visit (D2), on every connection after that once the
//! session's revision is known, 900 ms after every change, and 3000 ms
//! after one that can set a mode and after every undo (CRITIQUE 1 #4; the
//! 3000 is not measured: nothing has timed her TV's modeset).
//!
//! An output that comes back into the layout, or is rescaled, is pushed out
//! of what it would overlap as a drag commit pushes, snapping off, before
//! the write (H4); an undock, which the page does not write, is pushed out
//! when a refresh shows it, while the window is open.
//!
//! The working copy holds where each tile is drawn ([`drawn`]): an output in
//! the layout where the session, a drag or a commit has it, and one out of
//! the layout where the session has it (a mirror where its source is), or
//! parked beside the layout when its tile would lie under another's there.

use crate::arrange::{self, Docked, Layout, LiveOutput, Outcome, Placement, Point, Size, World};
use crate::ipc::{Applied, Failed, REVISION, Reply};
use crate::kit::{self, Reading};
use crate::state::{AppState, Options, Page};
use crate::store::{self, Edit, Store};
use anti_webui::prelude::{
    CloseRequest, Owner, Signal, batch, close_window, effect, set_timeout, signal, untrack,
};
use anti_webui_md3e::components::Snackbar;
use serde_json::{Value, json};
use std::cell::Cell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How many ticks of a second a risky change waits to be kept (Settings.qml:
/// 110, :133-142). The one 12 there is: the store's guard has no clock.
pub const TICKS: u32 = 12;
/// One tick.
pub const TICK: Duration = Duration::from_secs(1);
/// The refresh after every change (`refreshTimer`, DisplaysPage.qml:814-818).
pub const REFRESH_AFTER: Duration = Duration::from_millis(900);
/// The second refresh after a change that can set a mode, and after an
/// undo: a guess, for nothing has measured how long her TV takes.
pub const MODESET_REFRESH_AFTER: Duration = Duration::from_millis(3000);
/// What the compositor's deadline for a change on trial is past the page's
/// own countdown (ipc-contract.md 3, "Recommended"): the page undoes at its
/// countdown's end, and the deadline only covers a page that froze.
pub const BACKSTOP_MS: u64 = 2000;
/// How long the window waits, on the store's way, for the session to answer
/// the revert it sends as the window closes.
pub const CLOSE_WAIT: Duration = Duration::from_secs(1);

const OUTPUTS_GET: &str = "outputs.get";
const DEBUG_GEOMETRY: &str = "debug.geometry";
const TRY: &str = "displays.try";
const KEEP: &str = "displays.keep";
const UNDO: &str = "displays.undo";

/// The outputs of a reply, and what it says of the docked mode (`None` for
/// a reply that says nothing of it, an older session's).
#[derive(Clone, Debug, PartialEq)]
pub struct Outputs {
    pub list: Vec<LiveOutput>,
    pub docked: Option<Option<Docked>>,
}

impl Outputs {
    pub fn find(&self, name: &str) -> Option<&LiveOutput> {
        self.list.iter().find(|output| output.name == name)
    }

    /// Who docks, if anyone: the reply's word, or the config's rule.
    pub fn docked_by(&self) -> Option<Docked> {
        arrange::docked_by(&self.list, self.docked.as_ref())
    }
}

/// A tile held with the pointer: its output, where it was when the grab
/// started, and the canvas as it was then, which stays so until the release
/// (D3).
#[derive(Clone, Debug, PartialEq)]
pub struct Grab {
    pub name: String,
    pub from: Point,
    pub canvas: Canvas,
}

/// Where the canvas puts the layout: the world it shows, canvas pixels to a
/// logical one, and where the world's corner is (DisplaysPage.qml:343-365).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    pub world: World,
    pub fit: f64,
    pub offset: Point,
}

/// The world the canvas shows: the QML's, around the outputs in the layout
/// (`arrange::world`), widened to take in the tile of every output out of
/// the layout that lies outside it. The QML fitted the outputs in the layout
/// only and drew a disabled output's tile wherever it fell, over the frame's
/// edge and the rows under it (oddity O2); the frame clips here, so a tile
/// left outside the world would be cut off and could not be pressed. With
/// every output in the layout, or every other tile inside the world, this is
/// the QML's world to the bit.
pub fn tiles_world(outputs: &[LiveOutput], working: &Layout) -> World {
    let laid = arrange::world(outputs, working);
    if !outputs.iter().any(LiveOutput::in_layout) {
        return laid;
    }
    let (mut left, mut top) = (laid.x, laid.y);
    let (mut right, mut bottom) = (laid.x + laid.width, laid.y + laid.height);
    let mut wider = false;
    for output in outputs.iter().filter(|output| !output.in_layout()) {
        let (Some(at), Some(size)) = (working.get(&output.name), output.logical_size()) else {
            continue;
        };
        let (to_x, to_y) = (at.x + size.width, at.y + size.height);
        if at.x < left || at.y < top || to_x > right || to_y > bottom {
            wider = true;
            left = left.min(at.x);
            top = top.min(at.y);
            right = right.max(to_x);
            bottom = bottom.max(to_y);
        }
    }
    if !wider {
        return laid;
    }
    World {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

/// Where the tiles are drawn (the working copy), for the outputs at
/// `positions`: an output in the layout where `positions` has it, and one
/// out of the layout where the session has it, unless its tile would lie
/// over another's there. Such a tile is parked: right of every tile placed
/// before it (those in the layout, then those out of it in list order),
/// level with the top of the layout.
///
/// The compositor keeps a mirror at its source's position and scale (ShojiWM
/// state.rs:4308-4349) and a disabled output where it was (:4246-4268),
/// which another output may since have been moved onto. The tiles in the
/// layout are in front of those out of it, and opaque (DisplaysPage.qml:
/// 394-395), so a tile left there is neither seen nor pressed, and a press
/// on its tile is the only way to select an output (:45-49, :391-393): the
/// QML had the same trap. A mirror is taken where `positions` has its
/// source, which is where the next reply has it, so a mirror whose source
/// is in the layout is always parked.
///
/// A parked position is only drawn. Nothing that is written reads the
/// working position of an output out of the layout: `arrange::commit_drag`
/// passes it through, and [`push_out`] starts an output that comes back
/// from its saved position.
///
/// Taken from the live positions at every reply and after every commit, so
/// a tile out of the layout is where the next reply will have it. The QML
/// left such a tile where it was drawn until the reply (oddity O2), and the
/// page first moved it with the tiles in the layout, by the commit's shift:
/// the reply 900 ms later then put it back, for the compositor does not
/// move an output that is off, nor do the settings (30/11/2026).
pub fn drawn(outputs: &[LiveOutput], positions: &Layout, settings: &Value) -> Layout {
    let mut working = positions.clone();
    let at = |output: &LiveOutput| {
        positions
            .get(&output.name)
            .copied()
            .unwrap_or(output.position)
    };
    let mut placed: Vec<(Point, Size)> = outputs
        .iter()
        .filter(|output| output.in_layout())
        .filter_map(|output| Some((at(output), output.logical_size()?)))
        .collect();
    let top = placed
        .iter()
        .map(|(at, _)| at.y)
        .fold(f64::INFINITY, f64::min);
    for output in outputs.iter().filter(|output| !output.in_layout()) {
        let source = match arrange::placement(output, outputs, settings) {
            Placement::Mirror {
                source: Some(source),
            } => outputs
                .iter()
                .find(|other| other.name == source && other.in_layout()),
            _ => None,
        };
        let mut here = source.map_or(output.position, at);
        // With nothing in the layout no canvas is drawn; an output with no
        // mode has no tile.
        if let Some(size) = output.logical_size().filter(|_| top.is_finite()) {
            let covered = placed
                .iter()
                .any(|(other, other_size)| arrange::rects_overlap(here, size, *other, *other_size));
            if covered {
                let right = placed
                    .iter()
                    .map(|(other, other_size)| other.x + other_size.width)
                    .fold(f64::NEG_INFINITY, f64::max);
                here = Point { x: right, y: top };
            }
            placed.push((here, size));
        }
        working.insert(output.name.clone(), here);
    }
    working
}

impl Canvas {
    /// The canvas of `outputs` at `working`, `width` by `height`.
    pub fn of(outputs: &[LiveOutput], working: &Layout, width: f64, height: f64) -> Canvas {
        let world = tiles_world(outputs, working);
        let fit = arrange::fit(&world, width, height);
        let offset = arrange::offset(&world, fit, width, height);
        Canvas { world, fit, offset }
    }

    /// Where a position of the layout is on the canvas.
    pub fn place(&self, at: Point) -> Point {
        Point {
            x: self.offset.x + (at.x - self.world.x) * self.fit,
            y: self.offset.y + (at.y - self.world.y) * self.fit,
        }
    }
}

/// A change of the displays on trial (path A): the whole tentative
/// `displays`, the displays of the last try the session took, and which try
/// is the last sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Trial {
    pub displays: Value,
    pub accepted: Option<(u64, Value)>,
    pub asked: u64,
}

/// Which way a countdown undoes.
#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    /// The compositor holds the change on trial; the file is unchanged.
    Trial(Trial),
    /// The file holds the change; the store's guard has what to put back.
    Store,
}

/// A countdown that runs: which way it undoes, when its first second
/// started, which chain of ticks is its, and the HDR note as it was before
/// the first change the countdown guards, which is the note again when the
/// change is not kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Guard {
    pub route: Route,
    pub anchor: Instant,
    pub chain: u64,
    pub hdr_note: String,
}

/// What the page holds. Signals, so it is `Copy`; made once in
/// `AppState::new`.
#[derive(Clone, Copy)]
pub struct DisplaysState {
    /// The outputs, None until the first reply (`outputs`, DisplaysPage.qml:
    /// 14).
    pub live: Signal<Option<Outputs>>,
    /// Every output's working position (`layoutPositions`, :17-18).
    pub working: Signal<Layout>,
    /// The selected output's name (`selectedName`, :15).
    pub selected: Signal<String>,
    /// Why HDR stepped the mode down (`hdrDowngradeNote`, :20-22).
    pub hdr_note: Signal<String>,
    /// From a subpixel pick to the next reply (`subpixelRefreshPending`,
    /// :24-26).
    pub subpixel_pending: Signal<bool>,
    /// The tile held with the pointer.
    pub grab: Signal<Option<Grab>>,
    /// The countdown that runs, if one does (`Settings.revertPending`).
    pub guard: Signal<Option<Guard>>,
    /// Its ticks so far: it shows `TICKS - ticks` seconds
    /// (`revertSecondsLeft`).
    pub ticks: Signal<u32>,
    visited: Signal<bool>,
    /// The number of the last refresh asked: a reply to an older one is
    /// dropped.
    asked: Signal<u64>,
    /// The number of the last try sent.
    tries: Signal<u64>,
    /// The latest of each refresh timer (900 ms, 3000 ms): a timer fires
    /// only while it is the latest, which is the QML's `restart()`.
    timers: Signal<(u64, u64)>,
    /// The number of the last chain of ticks.
    chains: Signal<u64>,
    /// The window waits to close for the session's answer to the revert.
    closing: Signal<bool>,
    geometry: Signal<Option<PathBuf>>,
    /// The window's root, which every timer is set under.
    owner: Option<Owner>,
}

impl DisplaysState {
    pub fn new(options: &Options) -> DisplaysState {
        DisplaysState {
            live: signal(None),
            working: signal(Layout::new()),
            selected: signal(String::new()),
            hdr_note: signal(String::new()),
            subpixel_pending: signal(false),
            grab: signal(None),
            guard: signal(None),
            ticks: signal(0),
            visited: signal(false),
            asked: signal(0),
            tries: signal(0),
            timers: signal((0, 0)),
            chains: signal(0),
            closing: signal(false),
            geometry: signal(options.geometry.clone()),
            owner: Owner::current(),
        }
    }

    /// The `displays` on trial, while a change is: what `AppState::effective`
    /// puts in place of the file's. Tracked.
    pub fn tentative(self) -> Option<Value> {
        self.guard.with(|guard| match guard {
            Some(Guard {
                route: Route::Trial(trial),
                ..
            }) => Some(trial.displays.clone()),
            _ => None,
        })
    }

    /// Whether a countdown runs. Tracked.
    pub fn counting(self) -> bool {
        self.guard.with(Option::is_some)
    }

    /// The seconds the dialog shows: 12 at first, then 11 down to 1.
    pub fn seconds_left(self) -> u32 {
        TICKS.saturating_sub(self.ticks.get())
    }

    /// The selected output, if it is among the outputs (`selectedOutput`,
    /// :53-54). Tracked.
    pub fn selected_output(self) -> Option<LiveOutput> {
        let name = self.selected.get();
        self.live.with(|live| live.as_ref()?.find(&name).cloned())
    }

    /// Runs `f` after `delay`, under the window's root.
    fn arm(self, delay: Duration, f: impl FnOnce() + 'static) {
        #[cfg(test)]
        tests::ARMED.with(|armed| armed.borrow_mut().push(delay));
        match self.owner {
            Some(owner) => owner.with(|| set_timeout(delay, f)),
            None => set_timeout(delay, f),
        };
    }
}

/// Sets up what the page does by itself, once, for the state `state`:
/// the first refresh at the first visit, a refresh on every connection
/// after that, the end of a change on trial when the connection is lost,
/// the close the store's way waits for, and the HDR note that goes with a
/// change of selection (O9).
pub fn follow(state: AppState) {
    let d = state.displays;
    effect(move || {
        if state.page.get() == Page::Displays && !d.visited.get_untracked() {
            d.visited.set(true);
        }
    });
    effect(move || {
        let visited = d.visited.get();
        let ready = state.connected.get() && state.revision.get().is_some();
        if visited && (ready || d.geometry.with_untracked(Option::is_some)) {
            untrack(|| refresh(state));
        }
    });
    effect(move || {
        if !state.connected.get() {
            untrack(|| lost(state));
        }
    });
    effect(move || {
        let applied = state.applied.get();
        if d.closing.get() && applied != Applied::Sent {
            close_window();
        }
    });
    let last = Cell::new(String::new());
    effect(move || {
        let now = d.selected.get();
        if last.replace(now.clone()) != now {
            d.hdr_note.set_if_changed(String::new());
            // And the one a countdown would put back when it is not kept.
            let kept = d.guard.with_untracked(|guard| {
                guard
                    .as_ref()
                    .is_some_and(|guard| !guard.hdr_note.is_empty())
            });
            if kept {
                d.guard.update(|guard| {
                    if let Some(guard) = guard {
                        guard.hdr_note.clear();
                    }
                });
            }
        }
    });
}

/// Asks for the outputs: from the file `--geometry` names, else from a
/// connected session whose revision is known, by `outputs.get` from one of
/// revision 6 and `debug.geometry` from an older one. Nothing otherwise.
pub fn refresh(state: AppState) {
    let d = state.displays;
    if let Some(path) = d.geometry.get_untracked() {
        let read = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string()));
        match read {
            Ok(reply) => take(state, &reply),
            Err(why) => minka_note::note!(
                "minkaconf: the outputs could not be read from {}: {why}",
                path.display()
            ),
        }
        return;
    }
    if !state.connected.get_untracked() {
        return;
    }
    let Some(revision) = state.revision.get_untracked() else {
        return;
    };
    let (method, params) = if revision >= REVISION {
        (OUTPUTS_GET, json!({}))
    } else {
        (DEBUG_GEOMETRY, Value::Null)
    };
    let nth = d.asked.get_untracked() + 1;
    d.asked.update_untracked(|asked| *asked = nth);
    state.request(method, params, move |reply| {
        if d.asked.get_untracked() != nth {
            return;
        }
        match reply {
            Ok(reply) => take(state, &reply),
            Err(Failed::NotConnected) => {}
            Err(why) => minka_note::note!("minkaconf: the session did not give its outputs: {why}"),
        }
    });
}

/// Takes the outputs of a reply (the result, or a whole reply line). One
/// with no object of outputs changes nothing (DisplaysPage.qml:125-126).
/// The working copy becomes the live positions as the tiles are drawn
/// ([`drawn`]), but for a tile held with the pointer; the subpixel pick is
/// no longer pending; the selection is kept, or the first enabled output is
/// selected (:128-139).
pub fn take(state: AppState, reply: &Value) {
    let Some(list) = arrange::parse_geometry(reply) else {
        return;
    };
    let d = state.displays;
    let docked = arrange::parse_docked(reply);
    let next = Outputs { list, docked };
    let effective = untrack(|| state.effective());
    // Docked in the reply before this one; in the layout now, and no longer
    // docked. A reply that has an output in the layout and docked at once
    // (the compositor's test snapshots, `enabled` true whatever the config
    // asked: ipc-contract.md 10) is no undock, at any refresh.
    let docked_off = Placement::Disabled { docked: true };
    let back: Vec<String> = d.live.with_untracked(|before| match before {
        Some(before) => next
            .list
            .iter()
            .filter(|output| {
                output.in_layout()
                    && arrange::placement(output, &next.list, &effective) != docked_off
                    && before.find(&output.name).is_some_and(|was| {
                        arrange::placement(was, &before.list, &effective) == docked_off
                    })
            })
            .map(|output| output.name.clone())
            .collect(),
        None => Vec::new(),
    });
    let mut working = drawn(&next.list, &arrange::live_positions(&next.list), &effective);
    if let Some(grab) = d.grab.get_untracked()
        && let Some(held) = d.working.with_untracked(|w| w.get(&grab.name).copied())
    {
        working.insert(grab.name, held);
    }
    let selected = arrange::first_selection(&next.list, &d.selected.get_untracked());
    batch(|| {
        d.working.set(working);
        d.subpixel_pending.set(false);
        d.selected.set_if_changed(selected);
        d.live.set(Some(next));
    });
    for name in back {
        undocked(state, &name);
    }
}

/// A change of the page's to the displays: its edits, in one write, and
/// whether it is risky (the countdown guards it) and can set a mode (a
/// second refresh follows).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub edits: Vec<Edit>,
    pub risky: bool,
    pub modeset: bool,
}

/// Whether a change goes on trial: to a session that can hold one.
fn on_trial(state: AppState) -> bool {
    state.linked()
        && !state.no_apply
        && state.connected.get_untracked()
        && state
            .revision
            .get_untracked()
            .is_some_and(|revision| revision >= REVISION)
        && !state.displays.guard.with_untracked(|guard| {
            matches!(
                guard,
                Some(Guard {
                    route: Route::Store,
                    ..
                })
            )
        })
}

/// Makes a change of the page's to the displays, the one way every display
/// change goes (spec-page.md 6.1); says whether it went out: sent on trial,
/// or taken by the store. A store that cannot be written refuses it either
/// way, so a trial never runs on settings that could not be kept.
pub fn change(state: AppState, change: Change) -> bool {
    let Change {
        edits,
        risky,
        modeset,
    } = change;
    if edits.is_empty() {
        return false;
    }
    if untrack(|| state.read(Store::read_only)) {
        minka_note::note!("minkaconf: {}", store::Refused::ReadOnly);
        return false;
    }
    let d = state.displays;
    let made = if on_trial(state) {
        let trying = d.tentative_untracked().is_some();
        if risky || trying {
            tentative(state, &edits, risky)
        } else {
            state.edit(|store| store.display_edits(&edits)).is_ok()
        }
    } else if risky {
        let now = Instant::now();
        let made = state
            .edit(|store| store.risky(|store| store.display_edits(&edits)))
            .is_ok();
        if made {
            count_down(state, Route::Store, now);
        }
        made
    } else {
        state.edit(|store| store.display_edits(&edits)).is_ok()
    };
    if made {
        schedule_refresh(state, modeset);
    }
    made
}

impl DisplaysState {
    fn tentative_untracked(self) -> Option<Value> {
        untrack(|| self.tentative())
    }
}

/// Starts the countdown again, or anew, from `now`. It is called before the
/// change's own HDR note is set (`pages/displays.rs`, `hdr_toggled`), so the
/// note it keeps is the one from before the change; started again, it keeps
/// the one it had.
fn count_down(state: AppState, route: Route, now: Instant) {
    let d = state.displays;
    let chain = d.chains.get_untracked() + 1;
    d.chains.update_untracked(|chains| *chains = chain);
    let hdr_note = d
        .guard
        .with_untracked(|guard| guard.as_ref().map(|guard| guard.hdr_note.clone()))
        .unwrap_or_else(|| d.hdr_note.get_untracked());
    batch(|| {
        d.guard.set(Some(Guard {
            route,
            anchor: now,
            chain,
            hdr_note,
        }));
        d.ticks.set(0);
    });
    arm_tick(state, chain, 1);
}

/// Ends the countdown with its change not kept: the HDR note is again what
/// it was before the countdown's first change. The QML's note stood until
/// HDR was turned off, but the QML never set one (its step-down was dead,
/// slice 10's O13); since Q1 a note of a change that was undone would say
/// "mode changed for HDR" of a mode that is back.
fn not_kept(state: AppState) {
    let d = state.displays;
    if let Some(guard) = d.guard.get_untracked() {
        batch(|| {
            d.hdr_note.set_if_changed(guard.hdr_note);
            d.guard.set(None);
        });
    }
}

/// Arms the `k`th tick of the countdown `chain`, at its anchor and `k`
/// seconds.
fn arm_tick(state: AppState, chain: u64, k: u32) {
    let d = state.displays;
    let Some(anchor) = d.guard.with_untracked(|guard| {
        guard
            .as_ref()
            .filter(|guard| guard.chain == chain)
            .map(|guard| guard.anchor)
    }) else {
        return;
    };
    let due = anchor + TICK * k;
    d.arm(due.saturating_duration_since(Instant::now()), move || {
        tick(state, chain, k)
    });
}

fn tick(state: AppState, chain: u64, k: u32) {
    let d = state.displays;
    let ours = d
        .guard
        .with_untracked(|guard| guard.as_ref().is_some_and(|guard| guard.chain == chain));
    if !ours {
        return;
    }
    d.ticks.set(k.min(TICKS));
    if k >= TICKS {
        run_out(state, chain, k);
    } else {
        arm_tick(state, chain, k + 1);
    }
}

/// The countdown ran out: the change is undone (H1), and the outputs asked
/// for twice (CRITIQUE 1 #4).
fn run_out(state: AppState, chain: u64, k: u32) {
    let d = state.displays;
    let Some(guard) = d.guard.get_untracked() else {
        return;
    };
    match guard.route {
        Route::Trial(_) => {
            not_kept(state);
            undo(state);
        }
        Route::Store => {
            if state.edit(Store::revert_now).is_err() {
                // Not saved: the store keeps it pending, and the next second
                // tries again.
                arm_tick(state, chain, k + 1);
                return;
            }
            not_kept(state);
        }
    }
    schedule_refresh(state, true);
}

/// Asks the compositor to undo the change on trial. What it says back is
/// only noted when it is an error: nothing pending is not one.
fn undo(state: AppState) {
    state.request(UNDO, json!({}), |reply| {
        if let Some(why) = refusal(&reply) {
            minka_note::note!("minkaconf: the session did not undo the display change: {why}");
        }
    });
}

/// Why a reply to one of the trial's methods says no, if it does: an error,
/// or `{"ok": false, "error": ...}`. Not being connected says nothing here.
fn refusal(reply: &Reply) -> Option<String> {
    match reply {
        Ok(result) if result.get("ok") == Some(&Value::Bool(true)) => None,
        Ok(result) => Some(match result.get("error").and_then(Value::as_str) {
            Some(why) => why.to_owned(),
            None => format!("the compositor answered {result}"),
        }),
        Err(Failed::NotConnected) => None,
        Err(why) => Some(why.to_string()),
    }
}

/// A change on trial: the tentative `displays` are the effective ones with
/// `edits` made, as the store would write them, sent as `displays.try`. A
/// risky change starts the countdown again (Settings.qml:110); one that is
/// not goes on with it, its deadline what is left of it.
fn tentative(state: AppState, edits: &[Edit], risky: bool) -> bool {
    let d = state.displays;
    let base = untrack(|| state.effective()).get("displays").cloned();
    let next = match store::edited_displays(base.as_ref(), edits) {
        Ok(next) => next,
        Err(why) => {
            minka_note::note!("minkaconf: {why}");
            return false;
        }
    };
    let nth = d.tries.get_untracked() + 1;
    d.tries.update_untracked(|tries| *tries = nth);
    let now = Instant::now();
    let going_on = d.guard.with_untracked(|guard| {
        matches!(
            guard,
            Some(Guard {
                route: Route::Trial(_),
                ..
            })
        )
    }) && !risky;
    let left = if going_on {
        TICKS.saturating_sub(d.ticks.get_untracked())
    } else {
        TICKS
    };
    let timeout = u64::from(left) * 1000 + BACKSTOP_MS;
    let accepted = d.guard.with_untracked(|guard| match guard {
        Some(Guard {
            route: Route::Trial(trial),
            ..
        }) => trial.accepted.clone(),
        _ => None,
    });
    let trial = Trial {
        displays: next.clone(),
        accepted,
        asked: nth,
    };
    if going_on {
        d.guard.update(|guard| {
            if let Some(guard) = guard {
                guard.route = Route::Trial(trial);
            }
        });
    } else {
        count_down(state, Route::Trial(trial), now);
    }
    let sent = next.clone();
    // The HDR note as it is before this change sets its own.
    let note = d.hdr_note.get_untracked();
    state.request(
        TRY,
        json!({ "displays": next, "timeoutMs": timeout }),
        move |reply| tried(state, nth, sent, note, reply),
    );
    true
}

/// What the session said to the `nth` try, of `displays`; `note` is the HDR
/// note from before that try, which a refusal of it puts back.
fn tried(state: AppState, nth: u64, displays: Value, note: String, reply: Reply) {
    let d = state.displays;
    if let Err(Failed::NotConnected) = reply {
        lost(state);
        return;
    }
    if let Some(why) = refusal(&reply) {
        say(state, format!("not applied: {why}"));
        let latest = d.guard.with_untracked(|guard| match guard {
            Some(Guard {
                route: Route::Trial(trial),
                ..
            }) => Some((trial.asked == nth, trial.accepted.clone())),
            _ => None,
        });
        match latest {
            // Back to what the session last took; the countdown goes on.
            Some((true, Some((_, accepted)))) => batch(|| {
                d.hdr_note.set_if_changed(note);
                d.guard.update(|guard| {
                    if let Some(Guard {
                        route: Route::Trial(trial),
                        ..
                    }) = guard
                    {
                        trial.displays = accepted;
                    }
                });
            }),
            // It took none: nothing is on trial.
            Some((true, None)) => not_kept(state),
            _ => {}
        }
        return;
    }
    if let Ok(result) = &reply
        && let Some(ignored) = result
            .get("ignored")
            .and_then(Value::as_array)
            .filter(|ignored| !ignored.is_empty())
    {
        let names: Vec<String> = ignored
            .iter()
            .map(|entry| entry.as_str().map_or(entry.to_string(), str::to_owned))
            .collect();
        minka_note::note!(
            "minkaconf: the session left out of the display change what it could not read: {}",
            names.join("; ")
        );
    }
    d.guard.update(|guard| {
        if let Some(Guard {
            route: Route::Trial(trial),
            ..
        }) = guard
            && trial
                .accepted
                .as_ref()
                .is_none_or(|(asked, _)| *asked < nth)
        {
            trial.accepted = Some((nth, displays));
        }
    });
}

/// The connection to the session went away while a change was on trial:
/// the compositor undid it (or a new session reads the file, which never
/// had it), so it is over here too.
fn lost(state: AppState) {
    let d = state.displays;
    let trying = d.guard.with_untracked(|guard| {
        matches!(
            guard,
            Some(Guard {
                route: Route::Trial(_),
                ..
            })
        )
    });
    if trying {
        not_kept(state);
        say(
            state,
            "display change undone: the connection to the session was lost".into(),
        );
    }
}

/// Keep (Settings.qml:114-117). On the store's way the file has the change:
/// the countdown is dropped and nothing is written. On trial the file is
/// written with the tentative displays and the settings handed on, then
/// `displays.keep` is sent (D4); a write that is refused undoes the change.
/// All of it is done in this one call, with no frame or reply in between,
/// so the countdown is over when it returns and nothing has to hold a
/// second keep or the countdown's end off meanwhile.
pub fn keep(state: AppState) {
    let d = state.displays;
    let Some(guard) = d.guard.get_untracked() else {
        return;
    };
    match guard.route {
        Route::Store => {
            let _ = state.edit(|store| {
                store.confirm_risky();
                Ok(())
            });
            d.guard.set(None);
        }
        Route::Trial(trial) => match state.edit(|store| store.set("displays", trial.displays)) {
            Ok(()) => {
                d.guard.set(None);
                state.request(KEEP, json!({}), |reply| {
                    if let Some(why) = refusal(&reply) {
                        minka_note::note!(
                            "minkaconf: the session did not keep the display change: {why}"
                        );
                    }
                });
            }
            Err(_) => {
                not_kept(state);
                undo(state);
                say(state, "not kept: the settings could not be saved".into());
                schedule_refresh(state, true);
            }
        },
    }
}

/// The window is asked to close. On trial the change is undone and the
/// window closes (the connection closing undoes it too). On the store's way
/// the revert is written and handed on first, and the window closes once
/// the session has answered, or after a second, or at once when nothing
/// was sent; a second request meanwhile closes it at once.
pub fn on_close(state: AppState, request: &CloseRequest) {
    let d = state.displays;
    if d.closing.get_untracked() {
        return;
    }
    let Some(guard) = d.guard.get_untracked() else {
        return;
    };
    d.guard.set(None);
    match guard.route {
        Route::Trial(_) => undo(state),
        Route::Store => {
            let reverted = state.edit(Store::revert_now);
            if reverted == Ok(true) && state.applied.get_untracked() == Applied::Sent {
                request.prevent();
                d.closing.set(true);
                d.arm(CLOSE_WAIT, close_window);
            }
        }
    }
}

/// Asks for the outputs 900 ms from now, and 3000 ms from now as well for a
/// change that can set a mode, each in place of the one of its kind that
/// was waiting.
pub fn schedule_refresh(state: AppState, modeset: bool) {
    let d = state.displays;
    let (plain, modes) = d.timers.get_untracked();
    let plain = plain + 1;
    let modes = if modeset { modes + 1 } else { modes };
    d.timers.update_untracked(|timers| *timers = (plain, modes));
    d.arm(REFRESH_AFTER, move || {
        if d.timers.get_untracked().0 == plain {
            refresh(state);
        }
    });
    if modeset {
        d.arm(MODESET_REFRESH_AFTER, move || {
            if d.timers.get_untracked().1 == modes {
                refresh(state);
            }
        });
    }
}

/// Shows `text` in a snackbar.
pub fn say(state: AppState, text: String) {
    #[cfg(test)]
    tests::SAID.with(|said| said.borrow_mut().push(text.clone()));
    state.snackbars.show(Snackbar::new(text));
}

/// "A", "A and B", "A, B and C".
pub fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What moved an output the page did not put where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    /// A drag's drop.
    Drag,
    /// The push-out before a scale change or a return into the layout, or
    /// after an undock (H4).
    PushedOut,
}

/// The snackbar's text for where `name` went, if it went somewhere it was
/// not put (M4), in the QML's lower case: `in_the_way` are what it would
/// overlap, and `moved` whether the push-out moved it.
pub fn moved_note(
    name: &str,
    outcome: Outcome,
    in_the_way: &[String],
    moved: bool,
    why: Moved,
) -> Option<String> {
    let list = listed(in_the_way);
    match (why, outcome) {
        (Moved::Drag, Outcome::BackWhereItWas) => {
            Some(format!("moved back: {name} would overlap {list}"))
        }
        (Moved::Drag, Outcome::Aside | Outcome::AsideAfterRounding) => {
            Some(format!("moved aside: {name} would overlap {list}"))
        }
        (Moved::PushedOut, Outcome::Aside | Outcome::AsideAfterRounding) => {
            Some(format!("moved {name} aside: it would overlap {list}"))
        }
        (Moved::PushedOut, Outcome::Kept | Outcome::BackWhereItWas) if moved => {
            Some(format!("moved {name}: it would overlap {list}"))
        }
        _ => None,
    }
}

/// Whether every committed position is the one the settings hold for it.
fn stored_everywhere(settings: &Value, committed: &[(String, i64, i64)]) -> bool {
    committed.iter().all(|(name, x, y)| {
        arrange::display_setting(settings, name, "position")
            .is_some_and(|stored| kit::same(stored, &json!({ "x": x, "y": y })))
    })
}

/// The release of the tile of `name`, dragged from `from` (`commitDrag`,
/// DisplaysPage.qml:191-281): the commit of slice 10's maths, written in
/// one change unless it changes no stored position (O14), with a note when
/// the drop went back or aside (M4).
pub fn commit(state: AppState, name: &str, from: Point) {
    let d = state.displays;
    let Some(live) = d.live.get_untracked() else {
        return;
    };
    let effective = untrack(|| state.effective());
    let working = d.working.get_untracked();
    let commit = arrange::commit_drag(
        &live.list,
        &working,
        name,
        from,
        arrange::snap_enabled(&effective),
    );
    let made = stored_everywhere(&effective, &commit.committed)
        || change(
            state,
            Change {
                edits: vec![Edit::Positions(commit.committed.clone())],
                risky: false,
                modeset: false,
            },
        );
    if made {
        d.working
            .set(drawn(&live.list, &commit.working, &effective));
        if let Some(note) = moved_note(name, commit.outcome, &commit.in_the_way, false, Moved::Drag)
        {
            say(state, note);
        }
    } else {
        d.working.update(|working| {
            working.insert(name.to_owned(), from);
        });
    }
}

/// What a change does to an output, for the push-out before it (H4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Becomes {
    /// It is rescaled.
    Scale(f64),
    /// It comes back into the layout: turned on, or no longer mirroring.
    Back,
}

/// What the push-out before a change adds to it: the positions to write
/// with it, if any differ from the stored ones, the note, and the working
/// copy once it is made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PushOut {
    pub positions: Option<Edit>,
    pub note: Option<String>,
    pub working: Option<Layout>,
}

/// The mode an output coming back into the layout takes, in its turned
/// orientation: its saved mode when that is a mode object, else the mode it
/// has, else its largest (the compositor's "best", ShojiWM's
/// minka/displays.rs, `display_entry`; modes.rs's order).
pub fn coming_mode(output: &LiveOutput, settings: &Value) -> Option<arrange::Mode> {
    let turned = matches!(
        output.transform.as_deref(),
        Some("rotate-90" | "rotate-270" | "flipped-90" | "flipped-270")
    );
    let turn = |mode: arrange::Mode| {
        if turned {
            arrange::Mode {
                width: mode.height,
                height: mode.width,
                ..mode
            }
        } else {
            mode
        }
    };
    let saved = arrange::display_setting(settings, &output.name, "resolution").and_then(|saved| {
        Some(arrange::Mode {
            width: saved.get("width")?.as_i64()?,
            height: saved.get("height")?.as_i64()?,
            refresh_rate: saved
                .get("refreshRate")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            clock_khz: None,
            fits: None,
        })
    });
    if let Some(saved) = saved {
        return Some(turn(saved));
    }
    if let Some(now) = &output.resolution {
        return Some(now.clone());
    }
    let area = |mode: &arrange::Mode| mode.width as f64 * mode.height as f64;
    output
        .available_modes
        .iter()
        .fold(None::<&arrange::Mode>, |best, mode| match best {
            Some(best)
                if area(best) > area(mode)
                    || (area(best) == area(mode) && best.refresh_rate >= mode.refresh_rate) =>
            {
                Some(best)
            }
            _ => Some(mode),
        })
        .cloned()
        .map(turn)
}

/// The saved position of `name`, if its settings hold one.
fn saved_position(settings: &Value, name: &str) -> Option<Point> {
    let at = arrange::display_setting(settings, name, "position")?;
    Some(Point {
        x: at.get("x")?.as_f64()?,
        y: at.get("y")?.as_f64()?,
    })
}

/// How far the layout the session runs lies from the one the settings hold.
/// The compositor's config moves the outputs that are connected and extend
/// so that their least x and y are 0 (ShojiWM's minka/displays.rs,
/// `display_drafts`: "Keep the live layout's bounding box anchored at
/// (0,0)"), without touching the settings; so while the output that owns the
/// saved layout's corner is unplugged or off, every other output is that far
/// from its saved position, and an output that comes back joins them as far
/// from its own. Taken from the first output in the layout whose settings
/// hold a position, against where the page has it; (0, 0) with none.
fn anchored_by(outputs: &[LiveOutput], working: &Layout, settings: &Value) -> Point {
    outputs
        .iter()
        .filter(|output| output.in_layout())
        .find_map(|output| {
            let saved = saved_position(settings, &output.name)?;
            let at = working
                .get(&output.name)
                .copied()
                .unwrap_or(output.position);
            Some(Point {
                x: saved.x - at.x,
                y: saved.y - at.y,
            })
        })
        .unwrap_or_default()
}

/// The push-out of the output `name` before a change that makes it
/// `becomes` (H4): the commit a drag makes, snapping off, of the outputs as
/// they will be. A rescale of an output out of the layout takes no room. An
/// output coming back needs a saved position (the compositor places one
/// with none itself, minka/displays.rs, `display_entry`, and the page
/// cannot know where), which is taken as far from itself as the layout that
/// runs is from the saved one ([`anchored_by`]); a docked panel does not
/// come back. With nothing in the output's way there is nothing to push it
/// out of, and no position is written with the change.
pub fn push_out(state: AppState, name: &str, becomes: Becomes) -> PushOut {
    let d = state.displays;
    let Some(live) = d.live.get_untracked() else {
        return PushOut::default();
    };
    let effective = untrack(|| state.effective());
    let Some(index) = live.list.iter().position(|output| output.name == name) else {
        return PushOut::default();
    };
    let mut predicted = live.list.clone();
    let mut working = d.working.get_untracked();
    let output = &mut predicted[index];
    match becomes {
        Becomes::Scale(scale) => {
            if !output.in_layout() {
                return PushOut::default();
            }
            output.scale = scale;
        }
        Becomes::Back => {
            if output.in_layout()
                || arrange::placement(output, &live.list, &effective)
                    == (Placement::Disabled { docked: true })
            {
                return PushOut::default();
            }
            let Some(saved) = saved_position(&effective, name) else {
                return PushOut::default();
            };
            let moved = anchored_by(&live.list, &working, &effective);
            let at = Point {
                x: saved.x - moved.x,
                y: saved.y - moved.y,
            };
            let Some(mode) = coming_mode(output, &effective) else {
                return PushOut::default();
            };
            output.enabled = true;
            output.placement = Some(Placement::Extend);
            output.resolution = Some(mode);
            output.scale = arrange::display_setting(&effective, name, "scale")
                .and_then(Value::as_f64)
                .filter(|scale| scale.is_finite() && *scale > 0.0)
                .unwrap_or(1.0);
            working.insert(name.to_owned(), at);
        }
    }
    let from = working.get(name).copied().unwrap_or_default();
    let in_the_way = in_the_way_of(&predicted, &working, name);
    // Nothing in the way: nothing to push out of, and the change is written
    // alone. A commit would still move every output so the least x and y
    // are 0, which a change of scale is not to do to a layout saved
    // otherwise.
    if in_the_way.is_empty() {
        return PushOut::default();
    }
    let commit = arrange::commit_drag(&predicted, &working, name, from, false);
    PushOut {
        positions: (!stored_everywhere(&effective, &commit.committed))
            .then(|| Edit::Positions(commit.committed.clone())),
        note: moved_note(
            name,
            commit.outcome,
            &in_the_way,
            pushed(&commit, name, from),
            Moved::PushedOut,
        ),
        working: Some(drawn(&predicted, &commit.working, &effective)),
    }
}

/// The outputs that the output `name` overlaps where the compositor lays
/// `outputs` out at `working` (`arrange::overlapping`), in list order: what
/// is in its way.
fn in_the_way_of(outputs: &[LiveOutput], working: &Layout, name: &str) -> Vec<String> {
    arrange::overlapping(outputs, working)
        .into_iter()
        .filter_map(|(a, b)| {
            if a == name {
                Some(b)
            } else if b == name {
                Some(a)
            } else {
                None
            }
        })
        .collect()
}

/// Whether `commit` put the output `name` somewhere other than `from`,
/// apart from the move it made of every output alike (`Commit::shift`).
fn pushed(commit: &arrange::Commit, name: &str, from: Point) -> bool {
    commit
        .committed
        .iter()
        .find(|(committed, _, _)| committed == name)
        .is_some_and(|(_, x, y)| {
            *x as f64 != kit::rounded(from.x + commit.shift.x, 0)
                || *y as f64 != kit::rounded(from.y + commit.shift.y, 0)
        })
}

/// Whether the output `name` extends the desktop by `displays` (the
/// settings' whole `displays`), as the compositor's config reads its entry
/// (ShojiWM's minka/displays.rs, `display_entry`): off while `enabled` is
/// false, else a mirror while `mirror` is set, else extending.
pub fn extends(displays: &Value, name: &str) -> bool {
    let entry = &displays[name];
    Reading::UnlessFalse.on(&entry["enabled"]) && !Reading::Raw.on(&entry["mirror"])
}

/// A change to the output `name` that the push-out goes before: `edits`,
/// with the positions it moves, in one change. The working copy and the
/// note follow once it is made.
///
/// An output comes back ([`Becomes::Back`]) only if it extends once `edits`
/// are made: turned on while its settings still name a mirror it becomes a
/// mirror, and no longer mirroring while they turn it off it stays off, so
/// neither is pushed out of anything, nor written a position, nor said to
/// have moved.
pub fn change_pushed(
    state: AppState,
    name: &str,
    becomes: Option<Becomes>,
    mut edits: Vec<Edit>,
    risky: bool,
    modeset: bool,
) -> bool {
    let becomes = becomes.filter(|becomes| {
        *becomes != Becomes::Back || {
            let now = untrack(|| state.effective());
            store::edited_displays(now.get("displays"), &edits)
                .is_ok_and(|displays| extends(&displays, name))
        }
    });
    let pushed = becomes
        .map(|becomes| push_out(state, name, becomes))
        .unwrap_or_default();
    edits.extend(pushed.positions);
    let made = change(
        state,
        Change {
            edits,
            risky,
            modeset,
        },
    );
    if made {
        if let Some(working) = pushed.working {
            state.displays.working.set(working);
        }
        if let Some(note) = pushed.note {
            say(state, note);
        }
    }
    made
}

/// An output a refresh shows back in the layout from docked: pushed out of
/// what it overlaps, its positions written once (H4, undock). The page does
/// not write an undock, so this is all it can do, and only while open (F5).
fn undocked(state: AppState, name: &str) {
    let d = state.displays;
    let Some(live) = d.live.get_untracked() else {
        return;
    };
    let effective = untrack(|| state.effective());
    let working = d.working.get_untracked();
    let in_the_way = in_the_way_of(&live.list, &working, name);
    if in_the_way.is_empty() {
        return;
    }
    let from = working.get(name).copied().unwrap_or_default();
    let commit = arrange::commit_drag(&live.list, &working, name, from, false);
    let made = change(
        state,
        Change {
            edits: vec![Edit::Positions(commit.committed.clone())],
            risky: false,
            modeset: false,
        },
    );
    if made {
        d.working
            .set(drawn(&live.list, &commit.working, &effective));
        let moved = pushed(&commit, name, from);
        if let Some(note) = moved_note(name, commit.outcome, &in_the_way, moved, Moved::PushedOut) {
            say(state, note);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::arrange::tests::{find, fixture, output};
    use crate::store::Store;
    use std::cell::RefCell;

    thread_local! {
        /// What the snackbars of this thread were given, in order.
        pub(crate) static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        /// The delay of every timer the page armed, in order.
        pub(crate) static ARMED: RefCell<Vec<Duration>> = const { RefCell::new(Vec::new()) };
    }

    /// The delays of the timers armed since the last look, and forgets them.
    pub(crate) fn armed() -> Vec<Duration> {
        ARMED.with(|armed| armed.take())
    }

    /// What the snackbars said since the last look, and forgets it.
    pub(crate) fn said() -> Vec<String> {
        SAID.with(|said| said.take())
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_notes_on_where_an_output_went_are_the_qmls_tone() {
        assert_eq!(listed(&[]), "");
        assert_eq!(listed(&names(&["A"])), "A");
        assert_eq!(listed(&names(&["A", "B"])), "A and B");
        assert_eq!(listed(&names(&["A", "B", "C"])), "A, B and C");
        let dp = names(&["DP-1"]);
        let two = names(&["DP-1", "HDMI-A-3"]);
        for (why, outcome, moved, want) in [
            (
                Moved::Drag,
                Outcome::BackWhereItWas,
                false,
                Some("moved back: eDP-1 would overlap DP-1 and HDMI-A-3"),
            ),
            (
                Moved::Drag,
                Outcome::Aside,
                false,
                Some("moved aside: eDP-1 would overlap DP-1 and HDMI-A-3"),
            ),
            (
                Moved::Drag,
                Outcome::AsideAfterRounding,
                false,
                Some("moved aside: eDP-1 would overlap DP-1 and HDMI-A-3"),
            ),
            (Moved::Drag, Outcome::Kept, true, None),
            (Moved::Drag, Outcome::NotInLayout, false, None),
            (
                Moved::PushedOut,
                Outcome::Aside,
                true,
                Some("moved eDP-1 aside: it would overlap DP-1 and HDMI-A-3"),
            ),
            (
                Moved::PushedOut,
                Outcome::Kept,
                true,
                Some("moved eDP-1: it would overlap DP-1 and HDMI-A-3"),
            ),
            (Moved::PushedOut, Outcome::Kept, false, None),
            (Moved::PushedOut, Outcome::NotInLayout, true, None),
        ] {
            assert_eq!(
                moved_note("eDP-1", outcome, &two, moved, why).as_deref(),
                want,
                "{why:?} {outcome:?} {moved}"
            );
        }
        assert_eq!(
            moved_note("eDP-1", Outcome::Aside, &dp, true, Moved::PushedOut).as_deref(),
            Some("moved eDP-1 aside: it would overlap DP-1")
        );
    }

    /// The mode an output coming back takes: its saved mode (turned for a
    /// rotated output), else the one it has, else its largest.
    #[test]
    fn an_output_coming_back_takes_its_saved_mode_else_its_own_else_its_largest() {
        let outputs = fixture();
        let mut tv = find(&outputs, "HDMI-A-3").clone();
        let saved = json!({"displays": {"HDMI-A-3": {"resolution":
            {"width": 2560, "height": 1440, "refreshRate": 59.951}}}});
        let mode = |m: &Option<arrange::Mode>| m.as_ref().map(|m| (m.width, m.height));
        assert_eq!(mode(&coming_mode(&tv, &saved)), Some((2560, 1440)));
        tv.transform = Some("rotate-90".into());
        assert_eq!(mode(&coming_mode(&tv, &saved)), Some((1440, 2560)));
        // "best" saved: the mode it has (already turned).
        let best = json!({"displays": {"HDMI-A-3": {"resolution": "best"}}});
        assert_eq!(mode(&coming_mode(&tv, &best)), Some((1920, 1080)));
        tv.resolution = None;
        assert_eq!(mode(&coming_mode(&tv, &best)), Some((2160, 3840)));
        tv.transform = Some("normal".into());
        assert_eq!(mode(&coming_mode(&tv, &best)), Some((3840, 2160)));
        let bare = output("X", 0, 0, 1.0, 0.0, 0.0);
        let bare = arrange::LiveOutput {
            resolution: None,
            ..bare
        };
        assert_eq!(coming_mode(&bare, &best), None);
    }

    /// Where the tiles are drawn: an output in the layout where it is put;
    /// one out of it where the session has it, a mirror where its source
    /// is; and one whose tile would lie under another's beside the layout,
    /// right of what is placed before it and level with the layout's top.
    #[test]
    fn a_tile_that_would_lie_under_another_is_drawn_beside_the_layout() {
        let none = json!({});
        let point = |x: f64, y: f64| Point { x, y };
        // The fixture: DP-1 1920x515 at (0, 1944), eDP-1 1536x864 at (192,
        // 1080), the TV 1920x1080 at (0, 0).
        let all = fixture();
        let live = arrange::live_positions(&all);
        assert_eq!(drawn(&all, &live, &none), live, "all in the layout");

        // DP-1 off, where `at` says the session has it.
        let off = |at: Point| {
            let mut outputs = fixture();
            let dp = outputs
                .iter_mut()
                .find(|output| output.name == "DP-1")
                .unwrap();
            dp.enabled = false;
            dp.position = at;
            outputs
        };
        // Clear of the others: where the session has it.
        let clear = off(point(0.0, 1944.0));
        let at = arrange::live_positions(&clear);
        assert_eq!(drawn(&clear, &at, &none), at);
        // Where the TV now is: right of the TV, at the layout's top; the
        // others as they are.
        let under = off(point(0.0, 0.0));
        let at = arrange::live_positions(&under);
        let shown = drawn(&under, &at, &none);
        assert_eq!(shown["DP-1"], point(1920.0, 0.0));
        assert_eq!(shown["HDMI-A-3"], at["HDMI-A-3"]);
        assert_eq!(shown["eDP-1"], at["eDP-1"]);
        // By where the others are put (a commit's positions), not where
        // the session still has them: eDP-1 moved onto it, and off it.
        let mut put = at.clone();
        put.insert("HDMI-A-3".into(), point(3000.0, 500.0));
        put.insert("eDP-1".into(), point(0.0, 300.0));
        assert_eq!(drawn(&under, &put, &none)["DP-1"], point(4920.0, 300.0));
        put.insert("eDP-1".into(), point(0.0, 600.0));
        assert_eq!(drawn(&under, &put, &none)["DP-1"], point(0.0, 0.0));

        // A mirror is where its source is, whatever the session still says
        // of it, so it is under its source: beside the layout.
        let mut mirror = off(point(5000.0, 5000.0));
        mirror
            .iter_mut()
            .find(|output| output.name == "DP-1")
            .unwrap()
            .placement = Some(Placement::Mirror {
            source: Some("eDP-1".into()),
        });
        let at = arrange::live_positions(&mirror);
        assert_eq!(drawn(&mirror, &at, &none)["DP-1"], point(1920.0, 0.0));
        // An older session does not say what an output is: by the settings.
        let older = off(point(5000.0, 5000.0));
        let at = arrange::live_positions(&older);
        assert_eq!(drawn(&older, &at, &none)["DP-1"], point(5000.0, 5000.0));
        let mirrors = json!({"displays": {"DP-1": {"mirror": "eDP-1"}}});
        assert_eq!(drawn(&older, &at, &mirrors)["DP-1"], point(1920.0, 0.0));

        // Two under the TV: the second right of the first.
        let mut two = off(point(0.0, 0.0));
        let mut extra = output("X", 1000, 500, 1.0, 100.0, 100.0);
        extra.enabled = false;
        two.push(extra);
        let at = arrange::live_positions(&two);
        let shown = drawn(&two, &at, &none);
        assert_eq!(shown["DP-1"], point(1920.0, 0.0));
        assert_eq!(shown["X"], point(3840.0, 0.0));

        // Nothing in the layout, so no canvas: as the session has them. An
        // output with no mode has no tile to put anywhere.
        let mut dark = fixture();
        dark.iter_mut().for_each(|output| output.enabled = false);
        let at = arrange::live_positions(&dark);
        assert_eq!(drawn(&dark, &at, &none), at);
        let mut bare = off(point(0.0, 0.0));
        bare.iter_mut()
            .find(|output| output.name == "DP-1")
            .unwrap()
            .resolution = None;
        let at = arrange::live_positions(&bare);
        assert_eq!(drawn(&bare, &at, &none)["DP-1"], point(0.0, 0.0));
    }

    /// As the compositor's config reads an entry (ShojiWM's
    /// minka/displays.rs, `display_entry`): off only for a false, a mirror
    /// for anything JavaScript takes for true.
    #[test]
    fn an_output_extends_unless_its_settings_turn_it_off_or_name_a_mirror() {
        for (entry, wanted) in [
            (json!({}), true),
            (json!({"enabled": true, "mirror": null}), true),
            (json!({"mirror": ""}), true),
            (json!({"enabled": "false"}), true),
            (json!({"enabled": false}), false),
            (json!({"mirror": "eDP-1"}), false),
            (json!({"enabled": false, "mirror": "eDP-1"}), false),
        ] {
            let displays = json!({ "A": entry });
            assert_eq!(extends(&displays, "A"), wanted, "{displays}");
        }
        assert!(extends(&json!({}), "A"), "no entry");
    }

    #[test]
    fn a_state_with_nothing_on_trial_shows_the_files_displays() {
        let state = AppState::new(Page::Input, Store::sample(), &Options::default());
        assert_eq!(state.displays.tentative(), None);
        assert!(!state.displays.counting());
        assert_eq!(state.effective(), state.read(|store| store.value().clone()));
        state.displays.guard.set(Some(Guard {
            route: Route::Trial(Trial {
                displays: json!({"A": {"enabled": false}}),
                accepted: None,
                asked: 1,
            }),
            anchor: Instant::now(),
            chain: 1,
            hdr_note: String::new(),
        }));
        let effective = state.effective();
        assert_eq!(effective["displays"], json!({"A": {"enabled": false}}));
        assert_eq!(
            effective["cursor"],
            state.read(|store| store.value()["cursor"].clone())
        );
        assert_eq!(state.displays.seconds_left(), TICKS);
    }
}
