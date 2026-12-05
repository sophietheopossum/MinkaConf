//! The default apps page (modules/DefaultAppsPage.qml): the application
//! that opens each of eight kinds of file, which xdg-mime reads and writes
//! in the XDG MIME database (`mime.rs`), so open-with dialogs, links and
//! xdg-open in every program follow it. The QML's items in its order, words
//! and sizes, each category the kit's dropdown row (`kit.rs`) with the
//! QML's hint under it.
//!
//! What it does as the QML does:
//! - A row offers every application that opens any of its types, by name,
//!   and shows the default of one of them (`match`, :14-32). One with no
//!   default says "—", and one whose default no application offered says
//!   its desktop file id (DropdownPicker.qml:35-43).
//! - A pick makes the application the default for every type of the row,
//!   and the defaults are asked again after it (:48-54, :135-142).
//! - A pick of the application shown writes too, every time: xdg-mime's
//!   `query default` answers the same for a type a mimeapps.list line names
//!   and for one that only falls back to it (`mime.rs`), so which types
//!   have no line of their own, which a re-pick pins, cannot be told from
//!   its answers (M6, 30/11/2026).
//!
//! What it does that the QML does not:
//! - The applications are the start menu's (the toolkit's index, `mime.rs`):
//!   the XDG directories of the environment in place of five fixed ones, a
//!   file of the data home hiding the system's of the same id whatever it
//!   says, files in folders, the first of each key and of `[Desktop Entry]`,
//!   spaces around `=`, escapes and lines that end in CRLF as the spec has
//!   them, and the index's `OnlyShowIn`, `NotShowIn`, `TryExec` and `Exec`
//!   rules. A file with no `Name=` of its own is offered by its name in the
//!   user's language (the QML left it out). They follow what is installed
//!   while the window is open.
//! - They are read, and the defaults asked, the first time the page is
//!   shown, not when the window opens (the plan's RISKS 12). The sixteen
//!   types are asked at once (`mime::run_with`), not one after the other.
//! - xdg-mime is run by its arguments, one `xdg-mime default <id>
//!   <types...>` for a pick, so no id can break out of a shell's quotes.
//! - A pick shows in its field at once and stays while xdg-mime works. A
//!   second pick while it works waits its turn (the QML's was lost), and
//!   every pick is followed by a whole new query, so no row is left with
//!   half an answer (:135-142). When the window closes, the job that still
//!   runs is waited for before the app ends, the queries that follow its
//!   set included, and the picks still waiting their turn are dropped, each
//!   said in the log ([`finish`]): no `xdg-mime default` is started once
//!   the window has gone. Until 4/12/2026 they were made then, where they
//!   could land after a newer pick made in a window opened since (Sophie's
//!   decision that day).
//! - Under `--no-apply` a pick is shown and kept for as long as the window,
//!   its hint saying that it was not written, and xdg-mime is never asked to
//!   set a default; the defaults are still asked (slice 8 decision A3). A
//!   pick of the application shown is kept and said in the same way, every
//!   time, as that pick would have written.
//! - What fails, and a pick that did not take (xdg-mime exits 0 when it
//!   could not write), is said in the log.
//! - Names that sort the same are put in the order of their ids, and the
//!   order is `xkb::collation`, as the other pages sort.
//! - md3e's dropdown field and menu, as every dropdown row: the menu opens
//!   over the page, takes the keys, and does not open with nothing in it.

use crate::kit::{DropdownRow, Setting, dropdown_row, note};
use crate::mime::{self, Answers, AppSource, CATEGORIES, Job, MimeEnv, Outcome};
use crate::pages::{column, first_section};
use crate::state::{AppState, Page};
use crate::theme::*;
use crate::xkb::collation;
use anti_webui::prelude::*;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::thread::JoinHandle;

/// The room the page gives its rows' labels, so their fields start at one
/// x: its widest, "image viewer", is 76.12 at 13 px (Roboto Flex's hmtx,
/// slice 8 spec 1.13), and as on the input page a whole pixel more leaves
/// room for the toolkit's rounding.
pub const LABEL_W: f32 = 78.0;
/// The note under the section label (:160-167).
pub const INTRO: &str = "used by open-with dialogs, links and xdg-open across all apps; each \
                         choice applies to every file type in its category";
/// Between a row and its hint (`spacing: 4`, :178).
const ROW_SPACING: f32 = 4.0;
/// Around a hint (`leftPadding: 2`, `bottomPadding: 6`, :193-194).
const HINT_LEFT: f32 = 2.0;
const HINT_BOTTOM: f32 = 6.0;
/// What a hint says after it while `--no-apply` keeps its row's pick.
pub const NOT_WRITTEN: &str = " — not written (--no-apply)";
/// The row whose field `--shot defaults-open` opens: the pdf viewer.
pub const OPENED_ROW: usize = 4;

const ROWS: usize = CATEGORIES.len();

/// What runs one job, made on the UI thread as the job starts and run on a
/// thread of its own.
type Runner = Box<dyn FnOnce(Job, MimeEnv) -> Outcome + Send>;
/// What makes the runner of each job. The page's runs xdg-mime
/// (`mime::run`); a test's can hold a job back or answer for it.
type Runs = Rc<dyn Fn() -> Runner>;
/// A job that has ended, with what holds a picture or a test waiting: it is
/// let go once the next job has started.
type Done = (Job, Outcome, UiWork);

/// The page, its pdf viewer row's input given to `input`: the window's.
pub fn page_with(state: AppState, input: Option<NodeRef>) -> Div {
    build(state, input, xdg_mime()).0
}

/// What runs the window's jobs: xdg-mime.
fn xdg_mime() -> Runs {
    Rc::new(|| -> Runner { Box::new(|job: Job, env: MimeEnv| mime::run(&job, &env)) })
}

/// What the page knows and what it has asked, made once with the page, so
/// a job's result has somewhere to go even if the page was left before it
/// came.
struct Book {
    state: AppState,
    /// xdg-mime's last answers, by type: none before the first query ends.
    answers: Signal<Answers>,
    /// The pick of each row whose job has not ended.
    pending: Signal<[Option<String>; ROWS]>,
    /// The pick of each row that `--no-apply` kept from xdg-mime.
    held: Signal<[Option<String>; ROWS]>,
    /// Whether the page has been shown: the applications are read from then
    /// on.
    visited: Signal<bool>,
    /// The jobs waiting their turn, oldest first.
    queue: RefCell<VecDeque<Job>>,
    busy: Cell<bool>,
    /// The job that runs, and its thread, which gives back what it found.
    running: RefCell<Option<(Job, JoinHandle<Outcome>)>>,
    results: UiSender<Done>,
    runs: Runs,
}

impl Book {
    fn new(state: AppState, runs: Runs) -> Rc<Book> {
        let book = Rc::new_cyclic(|weak: &Weak<Book>| {
            let weak = weak.clone();
            Book {
                state,
                answers: signal(Answers::new()),
                pending: signal(Default::default()),
                held: signal(Default::default()),
                visited: signal(false),
                queue: RefCell::default(),
                busy: Cell::new(false),
                running: RefCell::default(),
                results: ui_channel(move |(job, outcome, work): Done| {
                    if let Some(book) = weak.upgrade() {
                        book.done(job, outcome);
                    }
                    // Only now, after the next job has taken work of its
                    // own, so what waits for the work does not stop between
                    // two jobs.
                    drop(work);
                }),
                runs,
            }
        });
        let left = book.clone();
        on_cleanup(move || left.leave());
        book
    }

    /// The pick or the default `row` shows: the pick `--no-apply` kept, else
    /// the pick waiting for xdg-mime, else xdg-mime's last answer for the
    /// row's type. Tracked.
    fn shown(&self, row: usize) -> Option<String> {
        self.held
            .with(|held| held[row].clone())
            .or_else(|| self.pending.with(|pending| pending[row].clone()))
            .or_else(|| {
                self.answers
                    .with(|answers| answers.get(CATEGORIES[row].shown).cloned().flatten())
            })
    }

    /// The applications `row` offers, as the dropdown takes them: none until
    /// the page has been shown, then every one that opens any of the row's
    /// types, by name, and those of one name by id.
    fn options(&self, row: usize) -> Vec<(Value, String)> {
        if !self.visited.get() {
            return Vec::new();
        }
        let types = CATEGORIES[row].types;
        let mut list: Vec<(String, Arc<str>)> = self
            .state
            .app_source
            .with(AppSource::candidates)
            .into_iter()
            .filter(|c| c.opens_any(types))
            .map(|c| (c.id, c.name))
            .collect();
        list.sort_by_cached_key(|(id, name)| (collation(name), id.clone()));
        list.into_iter()
            .map(|(id, name)| (Value::String(id), name.to_string()))
            .collect()
    }

    /// What a pick of `id` in `row` does.
    fn pick(&self, row: usize, id: String) {
        let category = &CATEGORIES[row];
        if self.state.no_apply {
            // Kept and said every time, as it would have been written.
            self.held.update(|held| held[row] = Some(id.clone()));
            noted(format!(
                "minkaconf: --no-apply: {id} was not set as the default for {}",
                category.types.join(" ")
            ));
            return;
        }
        self.pending
            .update(|pending| pending[row] = Some(id.clone()));
        self.ask(Job::Set { row, id });
    }

    /// Puts `job` in the queue, and starts it if nothing runs. Nothing is
    /// asked where xdg-mime is not to run.
    fn ask(&self, job: Job) {
        if !self.state.mime_env.with_untracked(MimeEnv::runs) {
            return;
        }
        self.queue.borrow_mut().push_back(job);
        self.next();
    }

    /// Starts the oldest job waiting, unless one runs.
    fn next(&self) {
        if self.busy.get() {
            return;
        }
        let Some(job) = self.queue.borrow_mut().pop_front() else {
            return;
        };
        let env = self.state.mime_env.get_untracked();
        env.check();
        self.busy.set(true);
        #[cfg(test)]
        tests::STARTED.with(|started| started.borrow_mut().push(job.clone()));
        let runner = (self.runs)();
        let sender = self.results.clone();
        // Held until the result has been taken in, so a picture and a test
        // wait for it.
        let work = self.results.work();
        let kept = job.clone();
        let spawned = std::thread::Builder::new()
            .name("minkaconf-xdg-mime".into())
            .spawn(move || {
                let outcome = runner(job.clone(), env);
                sender.send((job, outcome.clone(), work));
                outcome
            });
        match spawned {
            Ok(thread) => *self.running.borrow_mut() = Some((kept, thread)),
            Err(e) => {
                let why = format!("xdg-mime could not be run: {e}");
                let failed = Outcome {
                    set: matches!(kept, Job::Set { .. }).then(|| Err(why.clone())),
                    answers: self.answers.get_untracked(),
                    trouble: vec![why],
                };
                self.results.send((kept, failed, self.results.work()));
            }
        }
    }

    /// Takes in what a job found, and starts the next.
    fn done(&self, job: Job, outcome: Outcome) {
        self.busy.set(false);
        // Its thread has sent what it found, and ends by itself.
        self.running.take();
        report(&job, &outcome);
        if let Job::Set { row, .. } = &job {
            // A later pick of the row still shows until its own job ends.
            let later = self
                .queue
                .borrow()
                .iter()
                .any(|j| matches!(j, Job::Set { row: other, .. } if other == row));
            if !later {
                self.pending.update(|pending| pending[*row] = None);
            }
        }
        self.answers.set(outcome.answers);
        self.next();
    }

    /// Reads the applications and asks for the defaults the first time the
    /// page shows.
    fn on_first_visit(self: &Rc<Book>) {
        let page = self.state.page;
        let book = self.clone();
        let started = Cell::new(false);
        effect(move || {
            if page.get() == Page::Defaults && !started.get() {
                started.set(true);
                untrack(|| {
                    book.visited.set(true);
                    book.ask(Job::Query);
                });
            }
        });
    }

    /// Keeps for [`finish`] what the window's closing leaves undone: the
    /// sets that have not started, which it drops and says, and the job that
    /// runs, whose result has not come back, when it is a set or a set waits
    /// behind it. A query with no set after it is left to end by itself: it
    /// writes nothing, and nothing is left to show what it finds. Run as the
    /// page's scope goes, when its signals have gone already, so it reads
    /// none.
    fn leave(&self) {
        let sets: Vec<Job> = self
            .queue
            .take()
            .into_iter()
            .filter(|job| matches!(job, Job::Set { .. }))
            .collect();
        let running = if self.busy.get() {
            self.running.take()
        } else {
            None
        };
        let set_running = matches!(running, Some((Job::Set { .. }, _)));
        if sets.is_empty() && !set_running {
            return;
        }
        UNFINISHED.with(|left| left.borrow_mut().push(Unfinished { running, sets }));
    }
}

/// What a page left undone as its window closed ([`Book::leave`]).
struct Unfinished {
    /// The job that ran then.
    running: Option<(Job, JoinHandle<Outcome>)>,
    /// The sets that had not started, oldest first.
    sets: Vec<Job>,
}

thread_local! {
    /// What the pages of this thread left undone as their windows closed.
    static UNFINISHED: RefCell<Vec<Unfinished>> = const { RefCell::new(Vec::new()) };
}

/// Ends what the default apps page left undone when its window closed, with
/// no window. It waits for the job that ran then, which was started while
/// the window was open, and says in the log what went wrong in it and
/// whether a set did not take, as the page would have. A set's job goes on
/// to its sixteen `xdg-mime query`, as every job does (`mime::run_with`):
/// those are started with no window, and they only read. As the page's,
/// that job has no time limit (spec section 5).
///
/// The picks that were still waiting their turn are not made: each is said
/// in the log, in one line, with the application and the types it was not
/// set for (Sophie's decision, 4/12/2026). The one-instance lock is given
/// up before this is called (`cli::run_as`), so another window can be open
/// by now, and a set started from here could land after a newer pick made
/// there, or beside one: two `xdg-mime default` write one temporary file
/// (`mimeapps.list.new`, /usr/bin/xdg-mime:1071). So no `xdg-mime default`
/// is started once the window has gone. Until that day the sets that waited
/// were run here, in their order.
///
/// Called once the window has gone; it does nothing when nothing was left.
pub fn finish() {
    let left = UNFINISHED.with(|left| std::mem::take(&mut *left.borrow_mut()));
    for Unfinished { running, sets } in left {
        if let Some((job, thread)) = running {
            match thread.join() {
                Ok(outcome) => report(&job, &outcome),
                Err(_) => noted(format!(
                    "minkaconf: the thread that ran xdg-mime for {job:?} failed"
                )),
            }
        }
        for job in sets {
            if let Job::Set { row, id } = job {
                noted(format!(
                    "minkaconf: {id} was not set as the default for {}: the window closed first",
                    CATEGORIES[row].types.join(" ")
                ));
            }
        }
    }
}

/// Says in the log what went wrong in `job`, each line once, and when a set
/// that xdg-mime ran did not take: its query found another application, or
/// none, for a type of its row.
fn report(job: &Job, outcome: &Outcome) {
    let mut said: Vec<&String> = Vec::new();
    for line in &outcome.trouble {
        if !said.contains(&line) {
            said.push(line);
            noted(format!("minkaconf: {line}"));
        }
    }
    if let Job::Set { row, id } = job
        && outcome.set == Some(Ok(()))
    {
        let types = CATEGORIES[*row].types;
        let now = |t: &str| outcome.answers.get(t).cloned().flatten();
        let off: Vec<String> = types
            .iter()
            .filter(|t| now(t).as_ref() != Some(id))
            .map(|t| format!("{t} is now {}", now(t).as_deref().unwrap_or("none")))
            .collect();
        if !off.is_empty() {
            noted(format!(
                "minkaconf: xdg-mime default {id} did not take for {}: {}",
                types.join(" "),
                off.join(", ")
            ));
        }
    }
}

/// A line in the log, which a test can read back.
fn noted(line: String) {
    minka_note::note!("{line}");
    #[cfg(test)]
    tests::NOTED.with(|noted| noted.borrow_mut().push(line));
}

/// The page, its jobs run by what `runs` makes, and what it knows.
fn build(state: AppState, input: Option<NodeRef>, runs: Runs) -> (Div, Rc<Book>) {
    let book = Book::new(state, runs);
    book.on_first_visit();
    let rows = (0..ROWS).map(|row| {
        let input = if row == OPENED_ROW { input } else { None };
        category(&book, row, input)
    });
    let page = column(Page::Defaults)
        .child(section_label(first_section(Page::Defaults)))
        .child(note(INTRO))
        .children(rows);
    (page, book)
}

/// One category (:172-196): the kit's dropdown row, its labels in the page's
/// one width, and the hint under it, monospace at 10 in `textFaint`.
fn category(book: &Rc<Book>, row: usize, input: Option<NodeRef>) -> Div {
    let (seen, asked, offered) = (book.clone(), book.clone(), book.clone());
    let setting = Setting::new(
        move || seen.shown(row).map(Value::String).unwrap_or(Value::Null),
        move |value| {
            if let Value::String(id) = value {
                asked.pick(row, id);
            }
            true
        },
    );
    let mut style = DropdownRow::new().label_width(LABEL_W).every_pick();
    if let Some(input) = input {
        style = style.input_ref(input);
    }
    let held = book.held;
    let hint = CATEGORIES[row].hint;
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(ROW_SPACING)
        .child(dropdown_row(
            CATEGORIES[row].label,
            setting,
            move || offered.options(row),
            style,
        ))
        .child(div().pl(HINT_LEFT).pb(HINT_BOTTOM).child(caption(move || {
            if held.with(|held| held[row].is_some()) {
                format!("{hint}{NOT_WRITTEN}")
            } else {
                hint.to_owned()
            }
        })))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::drive::*;
    use crate::mime::tests::{Fixture, candidates};
    use crate::mime::{Candidate, all_types};
    use crate::store::Store;
    use anti_webui::core::Ui;
    use anti_webui::core::event::{NamedKey, WindowEvent};
    use anti_webui::core::geometry::{RectI, Scale, SizeI};
    use anti_webui::core::scene::{GlyphRun, Scene};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    use std::sync::{Mutex, mpsc};
    use std::time::{Duration, Instant};

    thread_local! {
        /// The jobs this thread's pages have started, in order.
        pub(crate) static STARTED: RefCell<Vec<Job>> = const { RefCell::new(Vec::new()) };
        /// What this thread's pages have said in the log.
        pub(crate) static NOTED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn started() -> Vec<Job> {
        STARTED.with(|s| s.borrow().clone())
    }

    fn noted_lines() -> Vec<String> {
        NOTED.with(|n| n.borrow().clone())
    }

    fn set(row: usize, id: &str) -> Job {
        Job::Set {
            row,
            id: id.to_owned(),
        }
    }

    /// Jobs run by xdg-mime, the first of them waiting until the sender is
    /// sent to or dropped: so a test can close the window while the first
    /// query still runs, however fast xdg-mime is.
    fn xdg_mime_first_held() -> (Runs, mpsc::Sender<()>) {
        let (go, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(Some(gate));
        let runs: Runs = Rc::new(move || -> Runner {
            let gate = gate.lock().unwrap().take();
            Box::new(move |job: Job, env: MimeEnv| {
                if let Some(gate) = gate {
                    let _ = gate.recv();
                }
                mime::run(&job, &env)
            })
        });
        (runs, go)
    }

    /// How the page of a test is made.
    struct Made {
        apps: AppSource,
        env: MimeEnv,
        no_apply: bool,
        shown: bool,
        runs: Runs,
    }

    impl Made {
        /// Shown, over the fixture's applications, its jobs run by xdg-mime
        /// in `env`.
        fn real(env: MimeEnv) -> Made {
            Made {
                apps: AppSource::Fixed(Rc::new(candidates())),
                env,
                no_apply: false,
                shown: true,
                runs: xdg_mime(),
            }
        }

        /// The same with the jobs run by `fake`.
        fn faked(fake: &Fake) -> Made {
            Made {
                runs: fake.runs(),
                env: MimeEnv::Scratch(Arc::new(Vec::new())),
                ..Made::real(MimeEnv::None)
            }
        }

        /// In a window as wide as the frame's pages and 1000 high, so no
        /// row is below the fold.
        fn open(self) -> (Open, Rc<Book>) {
            let kept: Rc<RefCell<Option<Rc<Book>>>> = Rc::default();
            let out = kept.clone();
            let o = Open::page(Store::sample(), 1000, move |state| {
                let mut state = state;
                state.no_apply = self.no_apply;
                state.app_source.set(self.apps);
                state.mime_env.set(self.env);
                if self.shown {
                    state.page.set(Page::Defaults);
                }
                let (view, book) = build(state, None, self.runs);
                *out.borrow_mut() = Some(book);
                view
            });
            let book = kept.borrow().clone().expect("built");
            (o, book)
        }
    }

    /// Waits for every job, the queued ones too, then plays the frames.
    fn wait(o: &mut Open) -> Scene {
        o.ui.wait_for_images(Duration::from_secs(30));
        o.settle()
    }

    /// Takes in what has come and updates until `done` says so, for five
    /// seconds at most.
    fn until(o: &mut Open, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            // Where what the jobs send is taken in.
            o.ui.poll_images();
            o.ui.update();
            if done() {
                return;
            }
            assert!(Instant::now() < end, "it never happened");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Jobs that answer from a table of their own, one at a time if they
    /// are held, each waiting until the test lets it go.
    #[derive(Clone)]
    struct Fake {
        table: Arc<Mutex<BTreeMap<&'static str, String>>>,
        held: bool,
        /// One for each job let go, which the job that runs takes: they run
        /// one at a time, so a job can be let go before it starts. A job
        /// that waits goes once every sender is gone.
        release: mpsc::Sender<()>,
        gate: Arc<Mutex<mpsc::Receiver<()>>>,
        /// What a set writes in place of the id it is given: one that does
        /// not take.
        instead: Arc<Mutex<Option<String>>>,
    }

    impl Default for Fake {
        fn default() -> Fake {
            let (release, gate) = mpsc::channel();
            Fake {
                table: Arc::default(),
                held: false,
                release,
                gate: Arc::new(Mutex::new(gate)),
                instead: Arc::default(),
            }
        }
    }

    impl Fake {
        fn held() -> Fake {
            Fake {
                held: true,
                ..Fake::default()
            }
        }

        fn runs(&self) -> Runs {
            let this = self.clone();
            Rc::new(move || -> Runner {
                let (table, instead, held, gate) = (
                    this.table.clone(),
                    this.instead.clone(),
                    this.held,
                    this.gate.clone(),
                );
                Box::new(move |job: Job, _: MimeEnv| {
                    if held {
                        let _ = gate.lock().unwrap().recv();
                    }
                    let mut table = table.lock().unwrap();
                    let mut outcome = Outcome::default();
                    if let Job::Set { row, id } = &job {
                        let written = instead.lock().unwrap().clone().unwrap_or(id.clone());
                        for t in CATEGORIES[*row].types {
                            table.insert(t, written.clone());
                        }
                        outcome.set = Some(Ok(()));
                    }
                    for t in all_types() {
                        outcome.answers.insert(t, table.get(t).cloned());
                    }
                    outcome
                })
            })
        }

        /// Lets `n` more jobs go: the one that waits, then those that start
        /// next.
        fn go(&self, n: usize) {
            for _ in 0..n {
                self.release.send(()).unwrap();
            }
        }
    }

    fn ids(run: &GlyphRun) -> Vec<u32> {
        run.glyphs.iter().map(|g| g.id).collect()
    }

    /// The rows' boxes (the kit's, 46 high and as wide as the column) in a
    /// scene painted at `scale`, top to bottom.
    fn row_boxes(scene: &Scene, scale: Scale) -> Vec<RectI> {
        let mut boxes: Vec<RectI> = quads(scene)
            .into_iter()
            .filter(|q| {
                q.border_color == color(LINE).snapped()
                    && q.rect.width == scale.px(W)
                    && q.rect.height == scale.px(46.0)
            })
            .map(|q| q.rect)
            .collect();
        boxes.sort_by_key(|r| r.y);
        assert_eq!(boxes.len(), ROWS, "{scale:?}: {boxes:?}");
        boxes
    }

    /// What the field of `row` says, glyph by glyph from the left with
    /// where each is drawn: monospace at 13 in `text` in the right part of
    /// the row's box.
    fn field_glyphs(scene: &Scene, scale: Scale, row: usize) -> Vec<(u32, f32)> {
        let b = row_boxes(scene, scale)[row];
        let mut glyphs: Vec<(u32, f32)> = placed_runs(scene)
            .into_iter()
            .filter(|r| {
                r.color == color(TEXT).snapped()
                    && r.size == scale.pxf(13.0)
                    && r.glyphs.first().is_some_and(|g| {
                        g.x > b.x as f32 + scale.pxf(100.0)
                            && g.y >= b.y as f32
                            && g.y <= b.bottom() as f32
                    })
            })
            .flat_map(|r| r.glyphs.into_iter().map(|g| (g.id, g.x)))
            .collect();
        glyphs.sort_by(|a, b| a.1.total_cmp(&b.1));
        glyphs
    }

    /// Whether the field of `row` says `text`, or for a long name begins
    /// with it and ends in "…", at scale 1.
    fn field_says(scene: &Scene, row: usize, text: &str) -> bool {
        let got: Vec<u32> = field_glyphs(scene, Scale::ONE, row)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let wanted = mono_glyphs(text, 13.0);
        got == wanted || (got.last() == mono_glyphs("…", 13.0).last() && got.starts_with(&wanted))
    }

    const LONG: &str = "Aardvark Document and Picture Viewer with a Name Much Too Long to Show";

    /// The names and sizes, inodes and times of change of what is under
    /// `dir`.
    fn listing(dir: &Path) -> Vec<(String, u64, u64, i64, i64)> {
        let mut all = Vec::new();
        let mut stack = vec![dir.to_owned()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let e = e.unwrap();
                let m = std::fs::symlink_metadata(e.path()).unwrap();
                all.push((
                    e.path().to_string_lossy().into_owned(),
                    m.len(),
                    m.ino(),
                    m.mtime(),
                    m.mtime_nsec(),
                ));
                if m.is_dir() {
                    stack.push(e.path());
                }
            }
        }
        all.sort();
        all
    }

    /// The `[Default Applications]` lines of a mimeapps.list, sorted.
    fn default_lines(path: &Path) -> Vec<String> {
        let text = std::fs::read_to_string(path).unwrap();
        let mut lines: Vec<String> = text
            .lines()
            .skip_while(|l| *l != "[Default Applications]")
            .skip(1)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        lines.sort();
        lines
    }

    /// Focuses the field of `row` from the keys, opens its menu and shows it.
    fn open_row(o: &mut Open, row: usize) {
        for _ in 0..=row {
            o.key(NamedKey::Tab);
        }
        open_by_keys(o);
        o.settle();
    }

    #[test]
    fn a_pick_makes_the_application_the_default_of_every_type_of_its_row() {
        let f = Fixture::new("defaults-pick");
        f.defaults(&[("x-scheme-handler/https", "ember-browser.desktop")]);
        let others = ["home", "data", "system", "etc-xdg"].map(|d| listing(&f.dir().join(d)));
        let (mut o, _) = Made::real(f.env()).open();
        let scene = wait(&mut o);
        assert!(field_says(&scene, 0, "Ember Browser"));
        // Down from Ember to Quartz, and Enter.
        open_row(&mut o, 0);
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::Enter);
        let scene = wait(&mut o);
        assert!(field_says(&scene, 0, "Quartz Browser"));
        for kind in CATEGORIES[0].types {
            assert_eq!(
                f.query(kind).as_deref(),
                Some("quartz-browser.desktop"),
                "{kind}"
            );
        }
        assert_eq!(
            default_lines(&f.mimeapps()),
            [
                "text/html=quartz-browser.desktop",
                "x-scheme-handler/http=quartz-browser.desktop",
                "x-scheme-handler/https=quartz-browser.desktop"
            ]
        );
        let names: Vec<String> = std::fs::read_dir(f.dir().join("config"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["mimeapps.list"]);
        assert_eq!(
            ["home", "data", "system", "etc-xdg"].map(|d| listing(&f.dir().join(d))),
            others
        );
        assert_eq!(started(), [Job::Query, set(0, "quartz-browser.desktop")]);
        assert_eq!(o.writes(), 0, "the settings are not written");
    }

    #[test]
    fn the_page_knows_after_a_pick_what_a_new_query_says() {
        let f = Fixture::new("defaults-requery");
        f.defaults(&[
            ("application/pdf", "vellum.desktop"),
            ("image/png", "aardvark.desktop"),
        ]);
        let (mut o, book) = Made::real(f.env()).open();
        wait(&mut o);
        book.pick(5, "lumen.desktop".into());
        let scene = wait(&mut o);
        assert_eq!(started(), [Job::Query, set(5, "lumen.desktop")]);
        let fresh = mime::run(&Job::Query, &f.env());
        assert!(fresh.trouble.is_empty(), "{:?}", fresh.trouble);
        assert_eq!(book.answers.get_untracked(), fresh.answers);
        assert_eq!(
            fresh.answers["image/webp"].as_deref(),
            Some("lumen.desktop")
        );
        assert!(field_says(&scene, 5, "Lumen"));
        assert!(field_says(&scene, 4, "Vellum"));
    }

    #[test]
    fn an_id_from_a_folder_and_one_no_application_offers() {
        let f = Fixture::new("defaults-folder");
        f.defaults(&[("inode/directory", "ghost.desktop")]);
        let (mut o, _) = Made::real(f.env()).open();
        let scene = wait(&mut o);
        // The ghost is not to be shown, so no row offers it: its id is said.
        assert!(field_says(&scene, 2, "ghost.desktop"));
        // Nothing opens mailto links.
        assert!(field_says(&scene, 1, "—"));
        open_row(&mut o, 2);
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::Enter);
        let scene = wait(&mut o);
        assert_eq!(
            f.query("inode/directory").as_deref(),
            Some("sub-folio.desktop")
        );
        assert!(field_says(&scene, 2, "Folio"));
        assert!(noted_lines().is_empty(), "{:?}", noted_lines());
    }

    /// Every time, as the QML did (M6): which types have a line of their own
    /// in mimeapps.list cannot be told from xdg-mime's answers.
    #[test]
    fn picking_the_application_shown_writes_every_time() {
        let f = Fixture::new("defaults-repick");
        f.defaults(&[
            ("x-scheme-handler/https", "quartz-browser.desktop"),
            ("x-scheme-handler/http", "ember-browser.desktop"),
            ("text/html", "ember-browser.desktop"),
        ]);
        let (mut o, _) = Made::real(f.env()).open();
        let scene = wait(&mut o);
        assert!(field_says(&scene, 0, "Quartz Browser"));
        // Enter on Quartz, which shows: http and html have Ember, so it is
        // written.
        open_row(&mut o, 0);
        o.key(NamedKey::Enter);
        let scene = wait(&mut o);
        assert!(field_says(&scene, 0, "Quartz Browser"));
        for kind in CATEGORIES[0].types {
            assert_eq!(
                f.query(kind).as_deref(),
                Some("quartz-browser.desktop"),
                "{kind}"
            );
        }
        assert_eq!(started(), [Job::Query, set(0, "quartz-browser.desktop")]);
        // Again: every type has it now, and it is written all the same
        // (xdg-mime replaces the file, a new inode).
        let before = stamp(&f.mimeapps());
        open_by_keys(&mut o);
        o.settle();
        o.key(NamedKey::Enter);
        let scene = wait(&mut o);
        assert_ne!(stamp(&f.mimeapps()), before);
        assert_eq!(
            started(),
            [
                Job::Query,
                set(0, "quartz-browser.desktop"),
                set(0, "quartz-browser.desktop")
            ]
        );
        assert!(field_says(&scene, 0, "Quartz Browser"));
    }

    #[test]
    fn under_no_apply_the_application_shown_is_kept_and_said_every_time() {
        let f = Fixture::new("defaults-no-apply-repick");
        f.system_defaults(&[
            ("x-scheme-handler/https", "quartz-browser.desktop"),
            ("x-scheme-handler/http", "ember-browser.desktop"),
            ("text/html", "ember-browser.desktop"),
        ]);
        let (mut o, _) = Made {
            no_apply: true,
            ..Made::real(f.env())
        }
        .open();
        let scene = wait(&mut o);
        assert!(field_says(&scene, 0, "Quartz Browser"));
        let marked = |scene: &Scene| {
            says(
                scene,
                TEXT_FAINT,
                10.0,
                &format!("http, https and html{NOT_WRITTEN}"),
            )
        };
        assert!(!marked(&scene));
        // Enter on Quartz, which shows: without --no-apply it would have
        // been written, as http and html have Ember.
        open_row(&mut o, 0);
        o.key(NamedKey::Enter);
        let scene = wait(&mut o);
        assert!(field_says(&scene, 0, "Quartz Browser"));
        assert!(marked(&scene));
        let said = [
            "minkaconf: --no-apply: quartz-browser.desktop was not set as the default for \
             x-scheme-handler/http x-scheme-handler/https text/html",
        ];
        assert_eq!(noted_lines(), said);
        // The pick kept, again: kept and said again, as it would have been
        // written again (M6).
        open_by_keys(&mut o);
        o.settle();
        o.key(NamedKey::Enter);
        let scene = wait(&mut o);
        assert!(marked(&scene));
        assert_eq!(noted_lines(), [said[0], said[0]]);
        assert_eq!(started(), [Job::Query], "no set");
        assert!(!f.mimeapps().exists());
    }

    #[test]
    fn under_no_apply_a_pick_is_shown_and_said_and_never_written() {
        let f = Fixture::new("defaults-no-apply");
        // The defaults in the system's config, so the user's mimeapps.list
        // is never there.
        f.system_defaults(&[
            ("x-scheme-handler/https", "quartz-browser.desktop"),
            ("x-scheme-handler/http", "quartz-browser.desktop"),
            ("text/html", "quartz-browser.desktop"),
            ("application/pdf", "vellum.desktop"),
        ]);
        let (mut o, _) = Made {
            no_apply: true,
            ..Made::real(f.env())
        }
        .open();
        let scene = wait(&mut o);
        // The first visit's query ran, and is shown.
        assert_eq!(started(), [Job::Query]);
        assert!(field_says(&scene, 0, "Quartz Browser"));
        assert!(field_says(&scene, 4, "Vellum"));
        let plain = |scene: &Scene| says(scene, TEXT_FAINT, 10.0, "http, https and html");
        let marked = |scene: &Scene| {
            says(
                scene,
                TEXT_FAINT,
                10.0,
                &format!("http, https and html{NOT_WRITTEN}"),
            )
        };
        assert!(plain(&scene) && !marked(&scene));
        // Down from Quartz goes round to Ember.
        open_row(&mut o, 0);
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::Enter);
        let scene = wait(&mut o);
        assert!(field_says(&scene, 0, "Ember Browser"));
        assert!(marked(&scene) && !plain(&scene));
        assert_eq!(started(), [Job::Query], "no set");
        assert!(!f.mimeapps().exists());
        assert_eq!(
            noted_lines(),
            [
                "minkaconf: --no-apply: ember-browser.desktop was not set as the default for \
              x-scheme-handler/http x-scheme-handler/https text/html"
            ]
        );
        // The pick shown again is kept and said again, as it would have
        // been written again (M6).
        open_by_keys(&mut o);
        o.settle();
        o.key(NamedKey::Enter);
        o.settle();
        assert_eq!(noted_lines().len(), 2);
        // What is set, picked: kept and said too, for it would be written.
        open_by_keys(&mut o);
        o.settle();
        o.key(NamedKey::ArrowDown);
        o.key(NamedKey::Enter);
        let scene = wait(&mut o);
        assert!(field_says(&scene, 0, "Quartz Browser"));
        assert!(marked(&scene) && !plain(&scene));
        assert_eq!(noted_lines().len(), 3);
        assert_eq!(started(), [Job::Query]);
        assert!(!f.mimeapps().exists());
    }

    #[test]
    fn nothing_is_asked_before_the_first_visit_and_once_at_it() {
        let fake = Fake::default();
        let (mut o, book) = Made {
            shown: false,
            ..Made::faked(&fake)
        }
        .open();
        o.settle();
        assert!(started().is_empty());
        assert!(book.options(0).is_empty(), "no application read yet");
        o.state.page.set(Page::Defaults);
        o.ui.update();
        assert_eq!(started(), [Job::Query]);
        wait(&mut o);
        for page in [Page::Input, Page::Defaults, Page::Wallpaper, Page::Defaults] {
            o.state.page.set(page);
            o.ui.update();
        }
        wait(&mut o);
        assert_eq!(started(), [Job::Query]);
        assert_eq!(book.options(0).len(), 2);
    }

    #[test]
    fn the_frame_asks_when_the_page_first_shows() {
        let f = Fixture::new("defaults-frame");
        let env = f.env();
        let mut o = Open::sized(
            Store::sample(),
            SizeI::new(crate::frame::WIDTH, crate::frame::HEIGHT),
            move |state| {
                state
                    .app_source
                    .set(AppSource::Fixed(Rc::new(candidates())));
                state.mime_env.set(env);
                crate::frame::root(state)
            },
        );
        wait(&mut o);
        assert!(started().is_empty(), "the window opens on the input page");
        o.state.page.set(Page::Defaults);
        o.ui.update();
        wait(&mut o);
        assert_eq!(started(), [Job::Query]);
    }

    #[test]
    fn with_no_sources_nothing_runs_and_every_row_says_none() {
        let mut o = Open::page(Store::sample(), 1000, |state| {
            state.page.set(Page::Defaults);
            assert_eq!(state.mime_env.get_untracked(), MimeEnv::None);
            assert_eq!(state.app_source.get_untracked(), AppSource::None);
            page_with(state, None)
        });
        let scene = wait(&mut o);
        assert!(started().is_empty());
        for row in 0..ROWS {
            assert!(field_says(&scene, row, "—"), "row {row}");
        }
        // No menu opens: there is nothing in it.
        o.key(NamedKey::Tab);
        o.key(NamedKey::ArrowDown);
        assert!(o.popups().is_empty());
    }

    #[test]
    fn picks_while_a_job_runs_wait_their_turn_and_the_newest_shows() {
        let fake = Fake::held();
        let (mut o, book) = Made::faked(&fake).open();
        assert_eq!(started(), [Job::Query]);
        // While the first query runs: the pdf viewer twice and the browser.
        book.pick(4, "vellum.desktop".into());
        book.pick(0, "quartz-browser.desktop".into());
        book.pick(4, "aardvark.desktop".into());
        let scene = o.settle();
        assert_eq!(started(), [Job::Query], "one at a time");
        assert!(field_says(&scene, 4, LONG.split(' ').next().unwrap()));
        assert!(field_says(&scene, 0, "Quartz Browser"));
        let len = |n: usize| move || STARTED.with(|s| s.borrow().len()) == n;
        fake.go(1);
        until(&mut o, len(2));
        assert_eq!(started()[1], set(4, "vellum.desktop"));
        fake.go(1);
        until(&mut o, len(3));
        // The later pick of the row still shows while its set waits.
        let scene = o.settle();
        assert!(field_says(&scene, 4, "Aardvark"));
        assert!(field_says(&scene, 0, "Quartz Browser"));
        fake.go(1);
        until(&mut o, len(4));
        fake.go(1);
        let scene = wait(&mut o);
        assert_eq!(
            started(),
            [
                Job::Query,
                set(4, "vellum.desktop"),
                set(0, "quartz-browser.desktop"),
                set(4, "aardvark.desktop")
            ]
        );
        // The truth after the last: what the table holds.
        assert!(field_says(&scene, 4, "Aardvark"));
        assert!(field_says(&scene, 0, "Quartz Browser"));
        assert_eq!(
            book.answers.get_untracked()["application/pdf"].as_deref(),
            Some("aardvark.desktop")
        );
        assert!(book.pending.get_untracked().iter().all(Option::is_none));
        assert!(noted_lines().is_empty(), "{:?}", noted_lines());
    }

    #[test]
    fn a_pick_that_did_not_take_shows_what_is_set_and_is_said() {
        let fake = Fake::default();
        *fake.instead.lock().unwrap() = Some("other.desktop".into());
        let (mut o, book) = Made::faked(&fake).open();
        wait(&mut o);
        book.pick(3, "slate.desktop".into());
        let scene = wait(&mut o);
        assert!(field_says(&scene, 3, "other.desktop"));
        assert_eq!(
            noted_lines(),
            [
                "minkaconf: xdg-mime default slate.desktop did not take for text/plain: \
              text/plain is now other.desktop"
            ]
        );
    }

    /// What the window's closing left, for `finish`.
    fn unfinished() -> usize {
        UNFINISHED.with(|left| left.borrow().len())
    }

    #[test]
    fn picks_waiting_when_the_window_closes_are_dropped_and_each_is_said() {
        let fake = Fake::held();
        let (o, book) = Made::faked(&fake).open();
        assert_eq!(started(), [Job::Query]);
        // While the first query runs: the pdf viewer, then the browser.
        book.pick(4, "vellum.desktop".into());
        book.pick(0, "quartz-browser.desktop".into());
        drop(book);
        // The window closes: nothing more starts, and nothing is said.
        drop(o);
        assert_eq!(started(), [Job::Query]);
        assert_eq!(unfinished(), 1);
        assert!(noted_lines().is_empty(), "{:?}", noted_lines());
        // The query that runs is let go, and four jobs more: a set started
        // after the window had closed would run at once, and write the
        // table.
        fake.go(5);
        finish();
        // The query was waited for, and no job has started since.
        assert_eq!(started(), [Job::Query]);
        let table = fake.table.lock().unwrap().clone();
        assert!(table.is_empty(), "{table:?}");
        // Each pick that was dropped, in the order they were made.
        let said = [
            "minkaconf: vellum.desktop was not set as the default for application/pdf: \
             the window closed first",
            "minkaconf: quartz-browser.desktop was not set as the default for \
             x-scheme-handler/http x-scheme-handler/https text/html: the window closed first",
        ];
        assert_eq!(noted_lines(), said);
        // Once.
        assert_eq!(unfinished(), 0);
        finish();
        assert_eq!(started(), [Job::Query]);
        assert_eq!(noted_lines(), said);
    }

    /// With the real xdg-mime and the fixture: picks made while the first
    /// query runs are each written in their turn.
    #[test]
    fn xdg_mime_writes_the_picks_that_waited_in_their_turn() {
        let f = Fixture::new("defaults-queued");
        // The first query is held until the picks are made, so they wait
        // behind it however fast xdg-mime is: left to run, its answer could
        // be in before them (29/11/2026, slice 9's second run), and the pick
        // of the pdf viewer was then the default already and wrote nothing.
        let (runs, go) = xdg_mime_first_held();
        let (mut o, book) = Made {
            runs,
            ..Made::real(f.env())
        }
        .open();
        book.pick(4, "aardvark.desktop".into());
        book.pick(5, "lumen.desktop".into());
        assert_eq!(started(), [Job::Query]);
        go.send(()).unwrap();
        let scene = wait(&mut o);
        assert_eq!(
            started(),
            [
                Job::Query,
                set(4, "aardvark.desktop"),
                set(5, "lumen.desktop")
            ]
        );
        assert!(field_says(&scene, 4, "Aardvark"));
        assert!(field_says(&scene, 5, "Lumen"));
        assert_eq!(
            default_lines(&f.mimeapps()),
            [
                "application/pdf=aardvark.desktop",
                "image/jpeg=lumen.desktop",
                "image/png=lumen.desktop",
                "image/webp=lumen.desktop"
            ]
        );
        assert!(noted_lines().is_empty(), "{:?}", noted_lines());
    }

    /// The same, the window closing while they wait: the query that runs is
    /// waited for, xdg-mime is run for neither pick, and nothing is written
    /// anywhere.
    #[test]
    fn xdg_mime_is_not_run_for_the_picks_left_at_the_close() {
        let f = Fixture::new("defaults-queued-close");
        let places = ["home", "config", "data", "system", "etc-xdg"];
        let before = places.map(|d| listing(&f.dir().join(d)));
        // The first query is held, so the window closes while it runs.
        let (runs, go) = xdg_mime_first_held();
        let (o, book) = Made {
            runs,
            ..Made::real(f.env())
        }
        .open();
        book.pick(3, "slate.desktop".into());
        book.pick(5, "lumen.desktop".into());
        drop(book);
        drop(o);
        assert_eq!(started(), [Job::Query]);
        assert_eq!(unfinished(), 1);
        go.send(()).unwrap();
        finish();
        assert_eq!(started(), [Job::Query]);
        // No mimeapps.list, and nothing else made, changed or replaced.
        assert!(!f.mimeapps().exists());
        assert_eq!(places.map(|d| listing(&f.dir().join(d))), before);
        // Each pick is said, and nothing more: the query went well.
        assert_eq!(
            noted_lines(),
            [
                "minkaconf: slate.desktop was not set as the default for text/plain: \
                 the window closed first",
                "minkaconf: lumen.desktop was not set as the default for \
                 image/png image/jpeg image/webp: the window closed first"
            ]
        );
    }

    #[test]
    fn the_set_that_runs_when_the_window_closes_is_waited_for_and_said() {
        let fake = Fake::held();
        *fake.instead.lock().unwrap() = Some("other.desktop".into());
        let (mut o, book) = Made::faked(&fake).open();
        fake.go(1);
        wait(&mut o);
        book.pick(3, "slate.desktop".into());
        assert_eq!(started(), [Job::Query, set(3, "slate.desktop")]);
        drop(book);
        drop(o);
        assert_eq!(unfinished(), 1);
        assert!(noted_lines().is_empty(), "{:?}", noted_lines());
        fake.go(3);
        finish();
        // Run once, its result checked.
        assert_eq!(started(), [Job::Query, set(3, "slate.desktop")]);
        assert_eq!(
            noted_lines(),
            [
                "minkaconf: xdg-mime default slate.desktop did not take for text/plain: \
                 text/plain is now other.desktop"
            ]
        );
    }

    #[test]
    fn a_pick_behind_the_set_that_runs_at_the_close_is_dropped_after_it() {
        let fake = Fake::held();
        let (mut o, book) = Made::faked(&fake).open();
        fake.go(1);
        wait(&mut o);
        // The text editor's set runs, and the image viewer's waits.
        book.pick(3, "slate.desktop".into());
        book.pick(5, "lumen.desktop".into());
        assert_eq!(started(), [Job::Query, set(3, "slate.desktop")]);
        drop(book);
        drop(o);
        assert_eq!(unfinished(), 1);
        // The set that runs is let go, and three jobs more.
        fake.go(4);
        finish();
        // The one that had started ends and is written. The other never
        // starts: its types are not in the table.
        assert_eq!(started(), [Job::Query, set(3, "slate.desktop")]);
        let table = fake.table.lock().unwrap().clone();
        assert_eq!(table.len(), 1, "{table:?}");
        assert_eq!(table["text/plain"], "slate.desktop");
        let dropped = "minkaconf: lumen.desktop was not set as the default for \
                       image/png image/jpeg image/webp: the window closed first";
        assert_eq!(noted_lines(), [dropped]);
    }

    /// Jobs run as `mime::run_with` runs them, by a stand-in for xdg-mime
    /// that keeps the arguments of every run in the order they started,
    /// answers every question with `id`, and holds an `xdg-mime default`
    /// until the sender is sent to or dropped.
    fn recorded(id: &'static str) -> (Runs, Arc<Mutex<Vec<String>>>, mpsc::Sender<()>) {
        use std::os::unix::process::ExitStatusExt;
        use std::process::{ExitStatus, Output};
        let calls: Arc<Mutex<Vec<String>>> = Arc::default();
        let (go, gate) = mpsc::channel::<()>();
        let gate = Arc::new(Mutex::new(gate));
        let kept = calls.clone();
        let runs: Runs = Rc::new(move || -> Runner {
            let (calls, gate) = (kept.clone(), gate.clone());
            Box::new(move |job: Job, _: MimeEnv| {
                mime::run_with(&job, |args| {
                    calls.lock().unwrap().push(args.join(" "));
                    if args[0] == "default" {
                        let _ = gate.lock().unwrap().recv();
                    }
                    Ok(Output {
                        status: ExitStatus::from_raw(0),
                        stdout: format!("{id}\n").into_bytes(),
                        stderr: Vec::new(),
                    })
                })
            })
        });
        (runs, calls, go)
    }

    #[test]
    fn what_starts_after_the_close_is_the_running_sets_questions_and_no_set() {
        let (runs, calls, go) = recorded("slate.desktop");
        let (mut o, book) = Made {
            runs,
            ..Made::faked(&Fake::default())
        }
        .open();
        wait(&mut o);
        let count = || calls.lock().unwrap().len();
        // The page's first query: the sixteen questions.
        assert_eq!(count(), 16);
        // A pick: its `xdg-mime default` starts while the window is open,
        // and is held there.
        book.pick(3, "slate.desktop".into());
        until(&mut o, || count() == 17);
        assert_eq!(
            calls.lock().unwrap()[16],
            "default slate.desktop text/plain"
        );
        // The window closes while it runs, and the pick is waited for.
        drop(book);
        drop(o);
        assert_eq!(unfinished(), 1);
        assert_eq!(count(), 17, "held: nothing has started since");
        go.send(()).unwrap();
        finish();
        // What was started once the window had gone: the questions that
        // follow the set, one `xdg-mime query` for each of the sixteen types
        // (at once, so in any order), which only read. No `xdg-mime
        // default` is among them.
        let mut after: Vec<String> = calls.lock().unwrap()[17..].to_vec();
        after.sort();
        let mut questions: Vec<String> = all_types()
            .map(|kind| format!("query default {kind}"))
            .collect();
        questions.sort();
        assert_eq!(after, questions);
        // The job was run once, and its set took: nothing to say.
        assert_eq!(started(), [Job::Query, set(3, "slate.desktop")]);
        assert!(noted_lines().is_empty(), "{:?}", noted_lines());
    }

    #[test]
    fn a_query_alone_is_left_to_end_by_itself_when_the_window_closes() {
        // Running, with nothing after it.
        let fake = Fake::held();
        let (o, _) = Made::faked(&fake).open();
        assert_eq!(started(), [Job::Query]);
        drop(o);
        assert_eq!(unfinished(), 0);
        // It ends by itself; held, it would keep the next part's waits to their cap.
        fake.go(1);
        // Nothing waiting at all.
        let (mut o, book) = Made::faked(&Fake::default()).open();
        wait(&mut o);
        book.pick(3, "slate.desktop".into());
        wait(&mut o);
        drop(book);
        drop(o);
        assert_eq!(unfinished(), 0);
        finish();
        assert_eq!(started(), [Job::Query, Job::Query, set(3, "slate.desktop")]);
        assert!(noted_lines().is_empty(), "{:?}", noted_lines());
    }

    #[test]
    fn what_fails_is_said_once_a_line() {
        let runs: Runs = Rc::new(|| -> Runner {
            Box::new(|job: Job, _: MimeEnv| {
                mime::run_with(&job, |_| {
                    Err(std::io::Error::from(std::io::ErrorKind::NotFound))
                })
            })
        });
        let (mut o, _) = Made {
            runs,
            ..Made::faked(&Fake::default())
        }
        .open();
        let scene = wait(&mut o);
        let lines = noted_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].starts_with("minkaconf: xdg-mime could not be run: "),
            "{lines:?}"
        );
        for row in 0..ROWS {
            assert!(field_says(&scene, row, "—"), "row {row}");
        }
    }

    #[test]
    fn a_row_offers_what_opens_any_of_its_types_by_name_then_id() {
        let app = |id: &str, name: &str, types: &[&str]| Candidate {
            id: id.into(),
            name: name.into(),
            mime_types: types.iter().map(|t| (*t).to_owned()).collect(),
        };
        let list = vec![
            app("z.desktop", "Same", &["image/webp"]),
            app("c.desktop", "Beta", &["image/png"]),
            app("a.desktop", "Same", &["image/jpeg"]),
            app("b.desktop", "alpha", &["image/png", "video/mp4"]),
            app("v.desktop", "Video only", &["video/webm"]),
            app("x.desktop", "Pictures", &["image/PNG", "image"]),
        ];
        let (_o, book) = Made {
            apps: AppSource::Fixed(Rc::new(list)),
            ..Made::faked(&Fake::default())
        }
        .open();
        let names = |row: usize| -> Vec<(String, String)> {
            book.options(row)
                .into_iter()
                .map(|(v, n)| (v.as_str().unwrap().to_owned(), n))
                .collect()
        };
        let pair = |id: &str, name: &str| (id.to_owned(), name.to_owned());
        assert_eq!(
            names(5),
            [
                pair("b.desktop", "alpha"),
                pair("c.desktop", "Beta"),
                pair("a.desktop", "Same"),
                pair("z.desktop", "Same")
            ]
        );
        assert_eq!(
            names(6),
            [pair("b.desktop", "alpha"), pair("v.desktop", "Video only")]
        );
        assert!(names(1).is_empty());
    }

    /// The glyphs `line` is drawn with in Roboto Flex at `size`.
    fn ui_glyphs(line: &str, size: f32) -> Vec<u32> {
        let line = line.to_owned();
        let mut ui = Ui::new(move || {
            install();
            div().child(ui_text(line, size, TEXT))
        });
        ui.handle_event(WindowEvent::Resized {
            size: SizeI::new(800, 100),
            scale: Scale::ONE,
        });
        ui.update();
        ui.animate(Instant::now());
        ui.update();
        let found = runs(&ui.paint(Instant::now()));
        assert_eq!(found.len(), 1);
        ids(&found[0])
    }

    /// Where the QML's row k starts at scale 1 (spec 1.13): the title, the
    /// intro of one line, then rows of 77.62 each.
    fn row_top(k: usize) -> f32 {
        59.87 + 77.62 * k as f32
    }

    #[test]
    fn the_page_has_the_qmls_items_in_its_order_at_its_places() {
        let f = Fixture::new("defaults-look");
        f.defaults(&[("application/pdf", "vellum.desktop")]);
        for scale in [Scale::ONE, Scale(150)] {
            let (mut o, _) = Made::real(f.env()).open();
            rescale(&mut o, scale, 1000);
            let scene = wait(&mut o);
            let s = scale.as_f64() as f32;
            let all = placed_runs(&scene);
            let at = |hex: u32, size: f32| -> Vec<&GlyphRun> {
                all.iter()
                    .filter(|r| r.color == color(hex).snapped() && r.size == scale.pxf(size))
                    .collect()
            };
            // The title, and the intro on one line under it.
            let title = at(RED, 11.0);
            assert_eq!(title.len(), 1, "{scale:?}");
            assert_eq!(ids(title[0]), mono_glyphs("default applications", 11.0));
            let intro = at(TEXT_MUTED, 11.0);
            assert!(!intro.is_empty(), "{scale:?}");
            let y = intro[0].glyphs[0].y;
            assert!(
                intro.iter().flat_map(|r| &r.glyphs).all(|g| g.y == y),
                "one line at {scale:?}: {intro:?}"
            );
            assert!(y > title[0].glyphs[0].y);
            // The eight labels, Roboto Flex at 13 in `text`, in order.
            let labels: Vec<Vec<u32>> = at(TEXT, 13.0)
                .into_iter()
                .filter(|r| r.glyphs[0].x < s * 120.0)
                .map(ids)
                .collect();
            let wanted: Vec<Vec<u32>> = CATEGORIES
                .iter()
                .map(|c| ui_glyphs(c.label, 13.0))
                .collect();
            assert_eq!(labels, wanted, "{scale:?}");
            // The hints, monospace at 10 in `textFaint`, 2 in from the rows.
            let hints = at(TEXT_FAINT, 10.0);
            let wanted: Vec<Vec<u32>> = CATEGORIES
                .iter()
                .map(|c| mono_glyphs(c.hint, 10.0))
                .collect();
            assert_eq!(hints.iter().map(|r| ids(r)).collect::<Vec<_>>(), wanted);
            // The rows' boxes (the kit's, 46 high) where the QML's start, and
            // the fields 78 + 16 past the labels' start.
            let boxes = row_boxes(&scene, scale);
            // md3e draws the outline with a shader.
            let fields: Vec<RectI> = shader_rects(&scene)
                .into_iter()
                .filter(|r| r.height == scale.px(36.0) && r.width > scale.px(400.0))
                .collect();
            // The toolkit gives each line of text whole pixels where Qt gives
            // it the font's own height: the title's 14.98 is 15, the intro's
            // 12.89 is 13 and a hint's 13.62 is 14 at scale 1 (18 for its
            // 17.03 at 1.25), so the first row is 60 down (59.87 in the QML)
            // and the rows are 78 apart (77.62); 98 at 1.25 (97.03).
            let (first, pitch) = if scale == Scale::ONE {
                (60, 78)
            } else {
                (75, 98)
            };
            for (k, b) in boxes.iter().enumerate() {
                assert_eq!(b.y, first + pitch * k as i32, "row {k} at {scale:?}");
                // Less than a pixel a row from the QML's.
                let off = b.y as f32 - s * row_top(k);
                assert!(
                    off >= 0.0 && off < (k + 1) as f32,
                    "row {k} at {scale:?}: {off}"
                );
                assert_eq!(b.x, scale.px(16.0));
                // Its hint 2 in, under it.
                let hint = hints[k].glyphs[0];
                assert!((hint.x - s * 18.0).abs() <= 1.0, "hint {k}: {}", hint.x);
                assert!(hint.y > b.bottom() as f32 && hint.y < b.bottom() as f32 + s * 20.0);
                // Its field, centred in it.
                let field = fields
                    .iter()
                    .find(|f| f.y > b.y && f.bottom() < b.bottom())
                    .unwrap_or_else(|| panic!("the field of row {k}: {fields:?}"));
                assert!(
                    (field.x as f32 - s * 122.0).abs() <= 1.0,
                    "field {k}: {field:?}"
                );
                assert!(
                    (field.right() as f32 - s * (16.0 + 576.0 - 12.0)).abs() <= 1.0,
                    "{field:?}"
                );
            }
        }
    }

    #[test]
    fn a_long_name_ends_in_an_ellipsis_in_its_closed_field() {
        let f = Fixture::new("defaults-long");
        f.defaults(&[
            ("application/pdf", "aardvark.desktop"),
            ("text/plain", "slate.desktop"),
        ]);
        for scale in [Scale::ONE, Scale(150)] {
            let (mut o, _) = Made::real(f.env()).open();
            rescale(&mut o, scale, 1000);
            let scene = wait(&mut o);
            let mark = mono_glyphs("…", 13.0)[0];
            let long = mono_glyphs(LONG, 13.0);
            let got = field_glyphs(&scene, scale, 4);
            let ids: Vec<u32> = got.iter().map(|(id, _)| *id).collect();
            assert_eq!(ids.last(), Some(&mark), "{scale:?}: {got:?}");
            assert!(
                ids.len() > 20 && ids.len() < long.len(),
                "{scale:?}: {}",
                ids.len()
            );
            assert_eq!(ids[..ids.len() - 1], long[..ids.len() - 1], "{scale:?}");
            // Inside the field, which ends 12 from the row's right end.
            let (_, last) = got[got.len() - 1];
            let end = scale.pxf(16.0 + 576.0 - 12.0);
            assert!(last < end, "{last} and {end}");
            // A short name is whole: the text editor's.
            let slate: Vec<u32> = field_glyphs(&scene, scale, 3)
                .into_iter()
                .map(|(id, _)| id)
                .collect();
            assert_eq!(slate, mono_glyphs("Slate Editor", 13.0), "{scale:?}");
        }
    }
}
