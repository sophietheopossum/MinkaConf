//! The scan a page starts the first time it is shown: the wallpaper page's
//! walk of its places and the cursor page's look for themes. Both run off
//! the UI thread, show a progress bar once they have run for [`SLOW`], and
//! show only the latest result.
//!
//! The two pages had this twice until 4/12/2026. What differs between them
//! is in [`Kind`]: the page, the places and what the log says. The cursor
//! page starts its scan once; the wallpaper page starts another on
//! "rescan", and a result of an older scan is dropped.

use crate::state::Page;
use anti_webui::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// How long a scan goes before the progress bar shows: a walk of the real
/// wallpaper places takes 0.2 to 12.35 ms (slice7/spec/count_roots.py,
/// 29/11/2026), so a bar shown at once would flash for a frame.
pub const SLOW: Duration = Duration::from_millis(200);

/// The work of one scan over the places `P`, which finds `F`: made on the
/// UI thread when the scan starts and run on a thread of its own.
pub type Job<P, F> = Box<dyn FnOnce(&P) -> F + Send>;
/// What makes the work of each scan. A page's reads its places; a test's
/// can hold one back, or note where it ran.
pub type Jobs<P, F> = Rc<dyn Fn() -> Job<P, F>>;

/// What one page's scan is and says, where it differs from the other's.
pub struct Kind<P, F> {
    /// The page whose first showing starts the first scan.
    pub page: Page,
    /// The name of the thread a scan runs on.
    pub thread: &'static str,
    /// Whether the state names no places. Nothing is read then, and the
    /// result is `F`'s default: nothing found.
    pub none: fn(&P) -> bool,
    /// Says in the log what a result left out, if anything.
    pub left_out: fn(&F),
    /// What the log says, before the error, when the thread of a scan
    /// could not be started.
    pub failed: &'static str,
}

impl<P, F> Clone for Kind<P, F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P, F> Copy for Kind<P, F> {}

/// What a page's scans share. Made once, as the page is built, so a scan's
/// result has somewhere to go even if the page was left before it came.
pub struct Scan<P, F> {
    places: Signal<P>,
    /// The last result; none before the first.
    pub found: Signal<Option<F>>,
    /// Whether the scan that is running has run longer than [`SLOW`].
    pub slow: Signal<bool>,
    /// Which scan is the latest: a result of an older one is dropped.
    latest: Rc<Cell<u64>>,
    timer: Rc<Cell<Option<Timeout>>>,
    results: UiSender<(u64, F)>,
    /// The page's, which the timer is set under: a scan started from the
    /// effect of the first visit would otherwise lose it when that runs
    /// again.
    owner: Option<Owner>,
    jobs: Jobs<P, F>,
    kind: Kind<P, F>,
}

impl<P, F> Clone for Scan<P, F> {
    fn clone(&self) -> Self {
        Scan {
            places: self.places,
            found: self.found,
            slow: self.slow,
            latest: self.latest.clone(),
            timer: self.timer.clone(),
            results: self.results.clone(),
            owner: self.owner,
            jobs: self.jobs.clone(),
            kind: self.kind,
        }
    }
}

impl<P, F> Scan<P, F>
where
    P: Clone + Send + 'static,
    F: Default + Send + 'static,
{
    /// The scans of `kind` over the places `places` names, their work made
    /// by `jobs`.
    pub fn new(places: Signal<P>, jobs: Jobs<P, F>, kind: Kind<P, F>) -> Self {
        let found = signal(None);
        let slow = signal(false);
        let latest = Rc::new(Cell::new(0));
        let timer: Rc<Cell<Option<Timeout>>> = Rc::default();
        let (newest, stop) = (latest.clone(), timer.clone());
        let results = ui_channel(move |(scan, result): (u64, F)| {
            if scan != newest.get() {
                return;
            }
            if let Some(timer) = stop.take() {
                timer.cancel();
            }
            (kind.left_out)(&result);
            found.set(Some(result));
            slow.set(false);
        });
        Scan {
            places,
            found,
            slow,
            latest,
            timer,
            results,
            owner: Owner::current(),
            jobs,
            kind,
        }
    }

    /// Starts a scan of the places the state names. One that is running
    /// goes on, and its result is dropped.
    pub fn start(&self) {
        let scan = self.latest.get() + 1;
        self.latest.set(scan);
        // Written only when it changes: the first scan starts with the bar
        // not shown, and the cursor page, which has no other, never wrote
        // it here.
        self.slow.set_if_changed(false);
        if let Some(timer) = self.timer.take() {
            timer.cancel();
        }
        let (latest, slow) = (self.latest.clone(), self.slow);
        let arm = move || {
            set_timeout(SLOW, move || {
                if latest.get() == scan {
                    slow.set(true);
                }
            })
        };
        self.timer.set(Some(match self.owner {
            Some(owner) => owner.with(arm),
            None => arm(),
        }));
        let places = self.places.get_untracked();
        if (self.kind.none)(&places) {
            self.results.send((scan, F::default()));
            return;
        }
        let job = (self.jobs)();
        let results = self.results.clone();
        // Held until the result is sent, so a picture and a test wait for it.
        let work = results.work();
        let spawned = std::thread::Builder::new()
            .name(self.kind.thread.into())
            .spawn(move || {
                let found = job(&places);
                results.send((scan, found));
                drop(work);
            });
        if let Err(e) = spawned {
            minka_note::note!("minkaconf: {}: {e}", self.kind.failed);
            self.results.send((scan, F::default()));
        }
    }

    /// Starts the first scan the first time the scan's page shows; `page`
    /// is the page that shows.
    pub fn on_first_visit(&self, page: Signal<Page>) {
        let this = self.clone();
        let started = Cell::new(false);
        effect(move || {
            if page.get() == this.kind.page && !started.get() {
                started.set(true);
                untrack(|| this.start());
            }
        });
    }

    /// A scan that never ends, as it is once it has been slow.
    pub fn hold(&self) {
        self.slow.set(true);
    }
}
