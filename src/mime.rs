//! The default applications (modules/DefaultAppsPage.qml): which application
//! opens each kind of file, as xdg-mime (xdg-utils) reads and writes them in
//! the XDG MIME database, and which applications a kind can be given to.
//!
//! The applications are the toolkit's index of them
//! (`anti_webui::shell::apps`), the one the start menu lists: the .desktop
//! files of `$XDG_DATA_HOME/applications` and of each `$XDG_DATA_DIRS`
//! entry's, read as the XDG specs say. A file of the data home hides the
//! system's of the same id whatever it says, so one that is `Hidden=true`
//! takes that application away; an id in a folder is the folder's name, "-"
//! and the file's; the first of each key counts, and only the first
//! `[Desktop Entry]`; `NoDisplay` and `Hidden` applications are left out.
//! Its `untranslated_name` is the name shown: the `Name=` value as the QML
//! read it, not a `Name[xx]=` (slice 8 decision A1), or, for a file with no
//! `Name=` of its own, its name in the user's language (the toolkit's
//! `Application::untranslated_name`), where the QML left such a file out.
//!
//! xdg-mime is run by its arguments, never through a shell: `xdg-mime query
//! default <type>` for each of the sixteen types of the eight categories, the
//! sixteen at once, and `xdg-mime default <id> <types...>` for a pick, alone
//! and before them, which is followed by a query of all sixteen in the same
//! job. A query only reads, so the sixteen can run together: over the
//! system's 265 .desktop files with an empty scratch config, one after the
//! other took 0.53 to 0.66 s and at once 0.21 to 0.22 s (idle machine, 3
//! rounds each, 29/11/2026). xdg-mime exits 0 when it could not write (xdg-utils 1.2.1,
//! /usr/bin/xdg-mime:1388-1395), so only that query says whether a pick
//! took. It runs in the environment [`MimeEnv`] names: the window's own, or
//! for a test one of its own.

use anti_webui::shell::Application;
use std::collections::BTreeMap;
use std::io;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

/// The program that reads and writes the defaults.
const XDG_MIME: &str = "xdg-mime";

/// A row of the page (`categories`, DefaultAppsPage.qml:14-32).
#[derive(Debug)]
pub struct Category {
    pub label: &'static str,
    /// The line under the row.
    pub hint: &'static str,
    /// What a pick makes the application the default for, in this order.
    pub types: &'static [&'static str],
    /// The type whose default the row shows (`match`).
    pub shown: &'static str,
}

/// The eight rows, in the QML's order, words and types.
pub const CATEGORIES: [Category; 8] = [
    Category {
        label: "web browser",
        hint: "http, https and html",
        types: &[
            "x-scheme-handler/http",
            "x-scheme-handler/https",
            "text/html",
        ],
        shown: "x-scheme-handler/https",
    },
    Category {
        label: "email",
        hint: "mailto links",
        types: &["x-scheme-handler/mailto"],
        shown: "x-scheme-handler/mailto",
    },
    Category {
        label: "file manager",
        hint: "folders",
        types: &["inode/directory"],
        shown: "inode/directory",
    },
    Category {
        label: "text editor",
        hint: "plain text",
        types: &["text/plain"],
        shown: "text/plain",
    },
    Category {
        label: "pdf viewer",
        hint: "pdf documents",
        types: &["application/pdf"],
        shown: "application/pdf",
    },
    Category {
        label: "image viewer",
        hint: "png, jpeg, webp",
        types: &["image/png", "image/jpeg", "image/webp"],
        shown: "image/png",
    },
    Category {
        label: "video player",
        hint: "mp4, mkv, webm",
        types: &["video/mp4", "video/x-matroska", "video/webm"],
        shown: "video/mp4",
    },
    Category {
        label: "music player",
        hint: "mp3, flac, ogg",
        types: &["audio/mpeg", "audio/flac", "audio/x-vorbis+ogg"],
        shown: "audio/mpeg",
    },
];

/// Every type of the rows, in their order: what a query asks about.
pub fn all_types() -> impl Iterator<Item = &'static str> {
    CATEGORIES.iter().flat_map(|c| c.types.iter().copied())
}

/// What xdg-mime said is the default of each type: none for a type that
/// has none, or whose question failed.
pub type Answers = BTreeMap<&'static str, Option<String>>;

/// An application a row can offer: what the toolkit's index says of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// Its desktop file id, which xdg-mime is given.
    pub id: String,
    /// The `Name=` of its file, which the row shows, or its name in the
    /// user's language when the file has no `Name=` of its own.
    pub name: Arc<str>,
    /// The kinds of file it opens (`MimeType=`).
    pub mime_types: Arc<[String]>,
}

impl Candidate {
    pub fn of(app: &Application) -> Candidate {
        Candidate {
            id: app.id.clone(),
            name: app.untranslated_name.clone(),
            mime_types: app.mime_types.clone(),
        }
    }

    /// Whether it opens any of `types`, each compared whole, as the QML's
    /// `indexOf` did (DefaultAppsPage.qml:42): no MIME aliases.
    pub fn opens_any(&self, types: &[&str]) -> bool {
        types.iter().any(|t| self.mime_types.iter().any(|m| m == t))
    }
}

/// Where the applications come from.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum AppSource {
    /// Nowhere: no application is offered. What the state holds until the
    /// window or a picture says otherwise, so a test never reads the
    /// machine's.
    #[default]
    None,
    /// The toolkit's index, which reads the directories of the process's
    /// environment and follows them.
    Index,
    /// These: a test's, which the window cannot have.
    #[cfg(test)]
    Fixed(std::rc::Rc<Vec<Candidate>>),
}

impl AppSource {
    /// The applications there are now. Reading the index tracks it, so what
    /// reads them runs again when one is installed or removed.
    pub fn candidates(&self) -> Vec<Candidate> {
        match self {
            AppSource::None => Vec::new(),
            AppSource::Index => {
                if cfg!(test) {
                    panic!("a test would read the machine's applications");
                }
                anti_webui::shell::apps()
                    .all()
                    .iter()
                    .map(Candidate::of)
                    .collect()
            }
            #[cfg(test)]
            AppSource::Fixed(list) => list.to_vec(),
        }
    }

    /// Whether the applications have been read: the index reads them on a
    /// thread of its own as it is first asked, and every other source has
    /// them at once.
    pub fn loaded(&self) -> bool {
        match self {
            AppSource::Index => {
                if cfg!(test) {
                    panic!("a test would read the machine's applications");
                }
                anti_webui::shell::apps().loaded()
            }
            _ => true,
        }
    }
}

/// The environment xdg-mime runs in.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum MimeEnv {
    /// None: xdg-mime is never run, and the page asks nothing. What the
    /// state holds until the window or a picture says otherwise.
    #[default]
    None,
    /// This process's: the window's, so a pick goes where every other
    /// program of the session looks; a picture's, which `--shot` makes the
    /// caller set to directories of its own.
    Process,
    /// Exactly these variables and no others: a test's, which the window
    /// cannot have.
    #[cfg(test)]
    Scratch(Arc<Vec<(std::ffi::OsString, std::ffi::OsString)>>),
}

impl MimeEnv {
    /// Whether xdg-mime is run at all.
    pub fn runs(&self) -> bool {
        !matches!(self, MimeEnv::None)
    }

    /// Refuses, in a test, to run xdg-mime in the user's environment, where
    /// a pick would write their mimeapps.list. Called before a job starts,
    /// on the UI thread, so the test fails there and does not hang.
    pub fn check(&self) {
        if cfg!(test) && *self == MimeEnv::Process {
            panic!("a test would run xdg-mime in the user's environment");
        }
    }

    /// Runs xdg-mime with `args` and waits for it, reading what it printed.
    /// Its standard input is empty.
    pub fn output(&self, args: &[&str]) -> io::Result<Output> {
        let mut command = Command::new(XDG_MIME);
        match self {
            MimeEnv::None => {
                return Err(io::Error::other("no environment to run xdg-mime in"));
            }
            MimeEnv::Process => self.check(),
            #[cfg(test)]
            MimeEnv::Scratch(vars) => {
                command
                    .env_clear()
                    .envs(vars.iter().map(|(key, value)| (key, value)));
            }
        }
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
    }
}

/// What the page asks xdg-mime to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// The default of each of the sixteen types.
    Query,
    /// `id` as the default of every type of the row, then a query.
    Set { row: usize, id: String },
}

/// What a job found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// For a [`Job::Set`]: whether `xdg-mime default` ran and exited 0,
    /// which does not say that it wrote.
    pub set: Option<Result<(), String>>,
    /// The answer for each of the sixteen types, after the set if there was
    /// one.
    pub answers: Answers,
    /// What went wrong, a line each, as the log is to say it.
    pub trouble: Vec<String>,
}

/// Runs `job` in `env`: the set if it is one, then the query.
pub fn run(job: &Job, env: &MimeEnv) -> Outcome {
    run_with(job, |args| env.output(args))
}

/// The same, each run of xdg-mime made by `xdg_mime`, which is given the
/// arguments: the set alone, then the sixteen questions at once, each on a
/// thread of its own, their answers and trouble kept in the table's order.
pub fn run_with(job: &Job, xdg_mime: impl Fn(&[&str]) -> io::Result<Output> + Sync) -> Outcome {
    let mut outcome = Outcome::default();
    if let Job::Set { row, id } = job {
        let types = CATEGORIES[*row].types;
        let mut args = vec!["default", id.as_str()];
        args.extend_from_slice(types);
        let done = match xdg_mime(&args) {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => Err(format!(
                "xdg-mime default {id} {} failed ({}){}",
                types.join(" "),
                out.status,
                said(&out.stderr)
            )),
            Err(e) => Err(not_run(&e)),
        };
        if let Err(why) = &done {
            outcome.trouble.push(why.clone());
        }
        outcome.set = Some(done);
    }
    let kinds: Vec<&'static str> = all_types().collect();
    let ask = |kind: &str| xdg_mime(&["query", "default", kind]);
    let asked: Vec<io::Result<Output>> = std::thread::scope(|scope| {
        let threads: Vec<_> = kinds
            .iter()
            .map(|&kind| {
                std::thread::Builder::new()
                    .name("xdg-mime-query".into())
                    .spawn_scoped(scope, move || ask(kind))
            })
            .collect();
        threads
            .into_iter()
            .zip(&kinds)
            .map(|(thread, &kind)| match thread {
                Ok(thread) => thread
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                // No thread for it: asked here, in its turn.
                Err(_) => ask(kind),
            })
            .collect()
    });
    for (kind, result) in kinds.into_iter().zip(asked) {
        let default = match result {
            Ok(out) if out.status.success() => answer(&out.stdout),
            Ok(out) => {
                outcome.trouble.push(format!(
                    "xdg-mime query default {kind} failed ({}){}",
                    out.status,
                    said(&out.stderr)
                ));
                None
            }
            Err(e) => {
                outcome.trouble.push(not_run(&e));
                None
            }
        };
        outcome.answers.insert(kind, default);
    }
    outcome
}

/// What xdg-mime's answer to a query says: its first line, without the
/// space around it, and none when that is empty (no default).
pub fn answer(stdout: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stdout);
    let first = text.lines().next().unwrap_or_default().trim();
    (!first.is_empty()).then(|| first.to_owned())
}

/// The first line of what xdg-mime said on its standard error, after a
/// colon, or nothing.
fn said(stderr: &[u8]) -> String {
    answer(stderr)
        .map(|line| format!(": {line}"))
        .unwrap_or_default()
}

fn not_run(e: &io::Error) -> String {
    format!("xdg-mime could not be run: {e}; it comes with xdg-utils")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::tests::Scratch;
    use std::os::unix::process::ExitStatusExt;
    use std::path::{Path, PathBuf};
    use std::process::ExitStatus;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// The variables a test runs xdg-mime with, all under `dir` (spec 4.2):
    /// a desktop it knows as a plain one, so it runs no dbus-send, xprop or
    /// Qt program, and writes only `<dir>/config/mimeapps.list`.
    pub(crate) fn scratch_env(dir: &Path) -> MimeEnv {
        let at = |rel: &str| dir.join(rel).into_os_string();
        MimeEnv::Scratch(Arc::new(vec![
            ("PATH".into(), std::env::var_os("PATH").unwrap_or_default()),
            ("HOME".into(), at("home")),
            ("XDG_CONFIG_HOME".into(), at("config")),
            ("XDG_CONFIG_DIRS".into(), at("etc-xdg")),
            ("XDG_DATA_HOME".into(), at("data")),
            ("XDG_DATA_DIRS".into(), at("system")),
            ("XDG_CURRENT_DESKTOP".into(), "X-Generic".into()),
        ]))
    }

    /// The fixture's applications: those its index would show, which are
    /// all but the one not to display.
    pub(crate) const SHOWN: [(&str, &str, &str); 7] = [
        (
            "ember-browser.desktop",
            "Ember Browser",
            "x-scheme-handler/http;x-scheme-handler/https;text/html;",
        ),
        (
            "quartz-browser.desktop",
            "Quartz Browser",
            "x-scheme-handler/https;",
        ),
        ("vellum.desktop", "Vellum", "application/pdf;"),
        ("sub-folio.desktop", "Folio", "inode/directory;"),
        ("slate.desktop", "Slate Editor", "text/plain;"),
        ("lumen.desktop", "Lumen", "image/png;image/jpeg;image/webp;"),
        (
            "aardvark.desktop",
            "Aardvark Document and Picture Viewer with a Name Much Too Long to Show",
            "application/pdf;image/png;",
        ),
    ];

    /// The XDG directories of one test, with the fixture's .desktop files in
    /// its system directory (spec 8), and no mimeapps.list until the test
    /// writes one.
    pub(crate) struct Fixture {
        pub(crate) scratch: Scratch,
    }

    impl Fixture {
        pub(crate) fn new(name: &str) -> Fixture {
            let scratch = Scratch::new(name);
            for d in [
                "home",
                "config",
                "etc-xdg",
                "data/applications",
                "system/applications",
            ] {
                std::fs::create_dir_all(scratch.0.join(d)).unwrap();
            }
            let fixture = Fixture { scratch };
            for (id, name, types) in SHOWN {
                let file = id.replace("sub-", "sub/");
                fixture.desktop(&file, name, types, "");
            }
            fixture.desktop(
                "ghost.desktop",
                "Ghost",
                "inode/directory;",
                "NoDisplay=true\n",
            );
            fixture
        }

        pub(crate) fn dir(&self) -> &Path {
            &self.scratch.0
        }

        /// Writes `system/applications/<file>`.
        fn desktop(&self, file: &str, name: &str, types: &str, extra: &str) {
            let path = self.dir().join("system/applications").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                path,
                format!(
                    "[Desktop Entry]\nType=Application\nName={name}\n\
                     Exec=/usr/bin/true %U\nMimeType={types}\n{extra}"
                ),
            )
            .unwrap();
        }

        pub(crate) fn env(&self) -> MimeEnv {
            scratch_env(self.dir())
        }

        pub(crate) fn mimeapps(&self) -> PathBuf {
            self.dir().join("config/mimeapps.list")
        }

        /// Writes the user's mimeapps.list with these defaults.
        pub(crate) fn defaults(&self, pairs: &[(&str, &str)]) {
            std::fs::write(self.mimeapps(), list(pairs)).unwrap();
        }

        /// Writes the system's (`$XDG_CONFIG_DIRS`) mimeapps.list with these
        /// defaults: xdg-mime reads it after the user's, and never writes
        /// it.
        pub(crate) fn system_defaults(&self, pairs: &[(&str, &str)]) {
            std::fs::write(self.dir().join("etc-xdg/mimeapps.list"), list(pairs)).unwrap();
        }

        /// What xdg-mime says now of `kind`, asked by the test.
        pub(crate) fn query(&self, kind: &str) -> Option<String> {
            let out = self.env().output(&["query", "default", kind]).unwrap();
            assert!(out.status.success(), "{out:?}");
            answer(&out.stdout)
        }
    }

    /// A mimeapps.list with these defaults.
    fn list(pairs: &[(&str, &str)]) -> String {
        let mut text = "[Default Applications]\n".to_owned();
        for (kind, id) in pairs {
            text.push_str(&format!("{kind}={id}\n"));
        }
        text
    }

    /// The fixture's applications, as the page is given them in a test.
    pub(crate) fn candidates() -> Vec<Candidate> {
        SHOWN
            .iter()
            .map(|(id, name, types)| Candidate {
                id: (*id).to_owned(),
                name: (*name).into(),
                mime_types: types
                    .split(';')
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
                    .collect(),
            })
            .collect()
    }

    fn output(code: i32, stdout: &str, stderr: &str) -> Output {
        Output {
            status: ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    #[test]
    fn the_rows_are_the_qmls_eight_with_their_sixteen_types() {
        let labels: Vec<&str> = CATEGORIES.iter().map(|c| c.label).collect();
        assert_eq!(
            labels,
            [
                "web browser",
                "email",
                "file manager",
                "text editor",
                "pdf viewer",
                "image viewer",
                "video player",
                "music player"
            ]
        );
        let hints: Vec<&str> = CATEGORIES.iter().map(|c| c.hint).collect();
        assert_eq!(
            hints,
            [
                "http, https and html",
                "mailto links",
                "folders",
                "plain text",
                "pdf documents",
                "png, jpeg, webp",
                "mp4, mkv, webm",
                "mp3, flac, ogg"
            ]
        );
        assert_eq!(all_types().count(), 16);
        for c in &CATEGORIES {
            assert!(c.types.contains(&c.shown), "{c:?}");
        }
        assert_eq!(
            all_types().collect::<Vec<_>>(),
            [
                "x-scheme-handler/http",
                "x-scheme-handler/https",
                "text/html",
                "x-scheme-handler/mailto",
                "inode/directory",
                "text/plain",
                "application/pdf",
                "image/png",
                "image/jpeg",
                "image/webp",
                "video/mp4",
                "video/x-matroska",
                "video/webm",
                "audio/mpeg",
                "audio/flac",
                "audio/x-vorbis+ogg"
            ]
        );
    }

    #[test]
    fn an_answer_is_the_first_line_and_none_when_it_is_empty() {
        assert_eq!(answer(b"a.desktop\n"), Some("a.desktop".to_owned()));
        assert_eq!(answer(b"  a.desktop \r\n"), Some("a.desktop".to_owned()));
        assert_eq!(
            answer(b"a.desktop\nb.desktop\n"),
            Some("a.desktop".to_owned())
        );
        assert_eq!(answer(b""), None);
        assert_eq!(answer(b" \n"), None);
        assert_eq!(answer(b"\nb.desktop\n"), None);
    }

    #[test]
    fn a_set_is_one_run_with_the_rows_types_then_a_query_of_all_sixteen() {
        let asked: Mutex<Vec<Vec<String>>> = Mutex::default();
        let outcome = run_with(
            &Job::Set {
                row: 5,
                id: "lumen.desktop".into(),
            },
            |args| {
                let args = args.iter().map(|a| (*a).to_owned()).collect();
                asked.lock().unwrap().push(args);
                Ok(output(0, "lumen.desktop\n", ""))
            },
        );
        let mut asked = asked.into_inner().unwrap();
        assert_eq!(asked.len(), 17);
        assert_eq!(
            asked[0],
            [
                "default",
                "lumen.desktop",
                "image/png",
                "image/jpeg",
                "image/webp"
            ]
        );
        // The questions, in whatever order they ran.
        asked[1..].sort();
        let mut wanted: Vec<[&str; 3]> = all_types().map(|k| ["query", "default", k]).collect();
        wanted.sort();
        assert_eq!(asked[1..], wanted);
        assert_eq!(outcome.set, Some(Ok(())));
        assert_eq!(outcome.answers.len(), 16);
        assert!(outcome.trouble.is_empty());
        // A query is the sixteen questions only.
        let n = AtomicUsize::new(0);
        let outcome = run_with(&Job::Query, |args| {
            n.fetch_add(1, Ordering::Relaxed);
            assert_eq!(&args[..2], ["query", "default"]);
            Ok(output(0, "", ""))
        });
        assert_eq!(n.into_inner(), 16);
        assert_eq!(outcome.set, None);
        assert!(outcome.answers.values().all(Option::is_none));
    }

    /// The sixteen questions are asked at once, after the set and never
    /// beside it, and each answer and line of trouble is its type's, in the
    /// table's order, whichever ends first.
    #[test]
    fn the_questions_run_at_once_after_the_set_and_keep_the_tables_order() {
        // How many questions are being asked, the most there were at once,
        // and whether the set has ended.
        let (inside, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let set_ended = AtomicBool::new(false);
        let outcome = run_with(
            &Job::Set {
                row: 0,
                id: "quartz-browser.desktop".into(),
            },
            |args| {
                if args[0] == "default" {
                    assert_eq!(
                        inside.load(Ordering::SeqCst),
                        0,
                        "no question beside the set"
                    );
                    std::thread::sleep(Duration::from_millis(50));
                    set_ended.store(true, Ordering::SeqCst);
                    return Ok(output(0, "", ""));
                }
                assert!(
                    set_ended.load(Ordering::SeqCst),
                    "a question before the set ended"
                );
                let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                // Each waits for all sixteen to be in, for two seconds at
                // most: one after the other, the first would wait it out.
                let end = Instant::now() + Duration::from_secs(2);
                while most.load(Ordering::SeqCst) < 16 && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let kind = args[2];
                // The later types end first.
                let at = all_types().position(|k| k == kind).unwrap();
                std::thread::sleep(Duration::from_millis(2 * (16 - at as u64)));
                inside.fetch_sub(1, Ordering::SeqCst);
                if kind == "text/plain" || kind == "image/webp" {
                    Ok(output(3, "", &format!("no {kind}\n")))
                } else {
                    Ok(output(0, &format!("{kind}.desktop\n"), ""))
                }
            },
        );
        assert_eq!(most.into_inner(), 16, "the sixteen at once");
        for kind in all_types() {
            let wanted =
                (kind != "text/plain" && kind != "image/webp").then(|| format!("{kind}.desktop"));
            assert_eq!(outcome.answers[kind], wanted, "{kind}");
        }
        assert_eq!(
            outcome.trouble,
            [
                "xdg-mime query default text/plain failed (exit status: 3): no text/plain",
                "xdg-mime query default image/webp failed (exit status: 3): no image/webp"
            ]
        );
    }

    #[test]
    fn what_fails_is_none_and_a_line_of_trouble() {
        let outcome = run_with(
            &Job::Set {
                row: 1,
                id: "m.desktop".into(),
            },
            |args| {
                if args[0] == "default" {
                    Ok(output(1, "", "xdg-mime: unexpected option\nmore\n"))
                } else if args[2] == "text/plain" {
                    Ok(output(4, "slate.desktop\n", "xdg-mime: no method\n"))
                } else {
                    Ok(output(0, "x.desktop\n", ""))
                }
            },
        );
        let Some(Err(why)) = &outcome.set else {
            panic!("{outcome:?}");
        };
        assert!(
            why.starts_with("xdg-mime default m.desktop x-scheme-handler/mailto failed (exit status: 1): xdg-mime: unexpected option"),
            "{why}"
        );
        assert_eq!(
            outcome.answers["text/plain"], None,
            "a failed query has no answer"
        );
        assert_eq!(outcome.answers["image/png"], Some("x.desktop".to_owned()));
        assert_eq!(outcome.trouble.len(), 2, "{:?}", outcome.trouble);
        assert_eq!(
            outcome.trouble[1],
            "xdg-mime query default text/plain failed (exit status: 4): xdg-mime: no method"
        );
        // No program at all.
        let outcome = run_with(&Job::Query, |_| {
            Err(io::Error::from(io::ErrorKind::NotFound))
        });
        assert_eq!(outcome.trouble.len(), 16);
        assert!(
            outcome.trouble[0].starts_with("xdg-mime could not be run: ")
                && outcome.trouble[0].ends_with("; it comes with xdg-utils"),
            "{}",
            outcome.trouble[0]
        );
        assert!(outcome.answers.values().all(Option::is_none));
    }

    #[test]
    fn a_tests_environment_is_its_own_and_a_plain_desktops() {
        let dir = PathBuf::from("/scratch/t");
        let MimeEnv::Scratch(vars) = scratch_env(&dir) else {
            panic!("a scratch environment");
        };
        let keys: Vec<&str> = vars.iter().map(|(k, _)| k.to_str().unwrap()).collect();
        assert_eq!(
            keys,
            [
                "PATH",
                "HOME",
                "XDG_CONFIG_HOME",
                "XDG_CONFIG_DIRS",
                "XDG_DATA_HOME",
                "XDG_DATA_DIRS",
                "XDG_CURRENT_DESKTOP"
            ]
        );
        for (key, value) in vars.iter() {
            let (key, value) = (key.to_str().unwrap(), value.to_str().unwrap());
            if key == "XDG_CURRENT_DESKTOP" {
                assert_eq!(value, "X-Generic");
            } else if key != "PATH" {
                assert!(value.starts_with("/scratch/t/"), "{key}={value}");
            }
        }
        assert!(!keys.iter().any(|k| k.starts_with("KDE")));
        // xdg-mime is found on the PATH it is given, and runs.
        let f = Fixture::new("mime-env-only");
        let out = f.env().output(&["--version"]).unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    #[test]
    #[should_panic(expected = "a test would run xdg-mime in the user's environment")]
    fn a_test_cannot_run_xdg_mime_in_the_users_environment() {
        let _ = MimeEnv::Process.output(&["query", "default", "text/plain"]);
    }

    #[test]
    #[should_panic(expected = "a test would read the machine's applications")]
    fn a_test_cannot_read_the_machines_applications() {
        let _ = AppSource::Index.candidates();
    }

    #[test]
    #[should_panic(expected = "a test would read the machine's applications")]
    fn a_test_cannot_wait_for_the_machines_applications() {
        let _ = AppSource::Index.loaded();
    }

    #[test]
    fn no_environment_runs_nothing() {
        assert!(!MimeEnv::None.runs());
        assert!(MimeEnv::None.output(&["--version"]).is_err());
        assert!(AppSource::None.candidates().is_empty());
        assert!(AppSource::None.loaded());
        assert!(AppSource::Fixed(std::rc::Rc::new(candidates())).loaded());
        assert_eq!(MimeEnv::default(), MimeEnv::None);
        assert_eq!(AppSource::default(), AppSource::None);
    }

    #[test]
    fn a_candidate_opens_a_type_only_as_it_is_written() {
        let c = Candidate {
            id: "a.desktop".into(),
            name: "A".into(),
            mime_types: vec!["image/png".to_owned(), "text/html".to_owned()].into(),
        };
        assert!(c.opens_any(&["image/jpeg", "image/png"]));
        assert!(!c.opens_any(&["image/PNG", "image/pn", "text/xml"]));
        assert!(!c.opens_any(&[]));
    }

    /// With the real xdg-mime and the fixture: a set writes only the
    /// scratch mimeapps.list, and the query reads it back.
    #[test]
    fn a_set_writes_the_scratch_mimeapps_list_and_the_query_reads_it() {
        let f = Fixture::new("mime-real-set");
        let before = f.query("application/pdf");
        // Nothing set: the query falls back to a file listing the type.
        assert!(
            matches!(
                before.as_deref(),
                Some("vellum.desktop" | "aardvark.desktop")
            ),
            "{before:?}"
        );
        let outcome = run(
            &Job::Set {
                row: 4,
                id: "aardvark.desktop".into(),
            },
            &f.env(),
        );
        assert_eq!(outcome.set, Some(Ok(())), "{outcome:?}");
        assert!(outcome.trouble.is_empty(), "{:?}", outcome.trouble);
        assert_eq!(
            outcome.answers["application/pdf"],
            Some("aardvark.desktop".to_owned())
        );
        assert_eq!(
            std::fs::read_to_string(f.mimeapps()).unwrap(),
            "\n[Default Applications]\napplication/pdf=aardvark.desktop\n"
        );
        let names: Vec<String> = std::fs::read_dir(f.dir().join("config"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["mimeapps.list"]);
        // Nothing has a default for mailto.
        assert_eq!(outcome.answers["x-scheme-handler/mailto"], None);
    }
}
