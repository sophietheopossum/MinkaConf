//! The settings store: what `services/Settings.qml` is in the QML. It holds
//! the settings file as the JSON value it is, reads values out of it by a
//! dotted path, and writes the whole file again for every change.
//!
//! The value is kept untyped, so a key this window does not know (another
//! app's, an output that is not plugged in, a setting with no control) is
//! still there when the file is written.
//!
//! What it does as the QML does (Settings.qml, by line):
//! - `get` gives nothing for a key that is missing or behind a null, and a
//!   stored null as itself (:39-47).
//! - `set` makes the objects on the way to its key, in place of a missing
//!   key, a null or a scalar (:50-63).
//! - `display_edits` merges a patch one level into `displays.<name>`
//!   (:66-74) and sets the `position` of several outputs (:78-90), in one
//!   write for all the edits of a change.
//! - Every change writes the file, also one that changes no value.
//! - The file is read once, when the store is made, and never again.
//! - The revert guard (:102-142) is [`RevertGuard`]: what `displays` was
//!   before a risky change, until the change is kept or put back. Its 12
//!   seconds are counted by the displays page (`displays.rs`, `TICKS`),
//!   which is what shows them; the store has no clock.
//!
//! What it does that the QML does not:
//! - A file that is there and is not a settings object is never written:
//!   the store is then read-only and every change is refused. The QML went
//!   on from `{}` and its next change wrote a file holding only that change.
//! - A change is written before it counts. The bytes go to a temporary file
//!   beside the settings file, are synced, and that file is renamed over the
//!   old one. If any step fails the change is refused: the old file is as it
//!   was and so are the settings held here. The QML never looked at the
//!   result of its write.
//! - Keys are written sorted, and a whole number without a fraction (`1`,
//!   never `1.0`) wherever it came from. The QML wrote keys in the order
//!   they were made, and whole numbers the same way.
//! - A list on the way to a key refuses the change. The QML kept the list
//!   and lost the change without saying so.
//! - A revert is a change as any other: one that cannot be saved is not
//!   made, and so is not handed on to the compositor either. The QML's
//!   revert set its data and applied it whatever became of its write
//!   (:124-130).
//! - A link at the settings path that leads to no file is not written
//!   through: the change is refused and the message says so.
//! - A file that is not there, or holds nothing, is seeded
//!   ([`Store::seed`]): the keys of the pages that are ported start from
//!   the session's settings, or from MinkaConf's defaults (the wallpaper
//!   only from the session's), so the first change writes those with
//!   itself. The QML started from `{}` and its
//!   first change wrote a file holding that change alone.
//!
//! The store sends nothing to the compositor. [`Store::changes`] counts the
//! changes that were made, and `AppState::edit` hands the settings on after
//! one.

use crate::defaults;
use minka_save::{Save, Step};
use minka_settings::shared::whole_number;
use serde_json::value::RawValue;
use serde_json::{Map, Number, Value, json};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt;
use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The settings `--shot` draws when it is given no file: the keys and the
/// kinds of value of a settings file in use, with made-up values.
const SAMPLE: &str = include_str!("fixtures/sample.json");

/// A settings file that is cut off after its third line, for the picture
/// of the window when its file cannot be read as settings.
const SAMPLE_CUT_OFF: &str = "{\n  \"cursor\": {\n    \"size\": 24,\n";

/// What was at the settings file's path when the store read it.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// A settings object.
    Settings,
    /// No file. The store starts with no settings until it is seeded
    /// ([`Store::seed`]), and the first change makes the file, holding the
    /// seeded keys and that change. The QML's held that change alone.
    Missing,
    /// A file with nothing in it but blank space. As a missing one, seeded
    /// too: there is nothing in it to keep.
    Empty,
    /// Something that is not a settings object. The store is read-only and
    /// the file is never written.
    Unusable(Unusable),
}

/// Why a settings file cannot be used.
#[derive(Clone, Debug, PartialEq)]
pub enum Unusable {
    /// It is not JSON. `why` is the parser's own sentence, which names the
    /// line and the column again.
    NotJson {
        line: usize,
        column: usize,
        why: String,
    },
    /// It is JSON, and holds this instead of an object.
    NotAnObject(&'static str),
    /// It could not be read.
    Unreadable(String),
    /// There is no path for it: `HOME` is not set and no file was named.
    NoHome,
}

impl fmt::Display for Unusable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unusable::NotJson { why, .. } => write!(f, "is not valid JSON: {why}"),
            Unusable::NotAnObject(kind) => {
                write!(f, "holds {kind} where a settings object should be")
            }
            Unusable::Unreadable(why) => write!(f, "cannot be read: {why}"),
            Unusable::NoHome => f.write_str("has no place: HOME is not set"),
        }
    }
}

/// Why a change was not made. The settings are then as they were, in the
/// store and in the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// The file cannot be used as settings, so the store is read-only.
    ReadOnly,
    /// The file could not be written.
    NotSaved(String),
    /// The key named holds a list where the path needs an object.
    ListInTheWay(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::ReadOnly => {
                f.write_str("the settings file cannot be used, so nothing was changed")
            }
            Refused::NotSaved(why) => {
                write!(
                    f,
                    "the settings could not be saved, so nothing was changed: {why}"
                )
            }
            Refused::ListInTheWay(key) => write!(
                f,
                "{key:?} holds a list where settings are kept by name, so nothing was changed"
            ),
        }
    }
}

/// The settings, and the file they are kept in.
#[derive(Debug)]
pub struct Store {
    /// The settings: always an object, with its numbers and keys as they
    /// are written (see [`tidy`]).
    data: Value,
    /// The settings file, if there is one.
    path: Option<PathBuf>,
    found: Found,
    /// Changes stay in memory and the file is not written: there is no
    /// file, the file cannot be used as settings, or the store was made not
    /// to write ([`Store::unwritten`]).
    unwritten: bool,
    /// Why the last change could not be saved, until one is.
    unsaved: Option<String>,
    changes: u64,
    guard: RevertGuard,
}

impl Store {
    /// Reads the settings file at `path`, once. Changes are written to that
    /// file, and to no other: a file that is not there is made by the first
    /// change, and nothing falls back to another path. A link that leads to
    /// no file reads as a file that is not there, and is the exception: no
    /// file is made through it, so every change is refused until the file
    /// it leads to is there.
    pub fn load(path: impl Into<PathBuf>) -> Store {
        let path = path.into();
        let read = match std::fs::metadata(&path) {
            // A pipe or a device is not read: that could go on for ever.
            Ok(meta) if !meta.is_file() => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            )),
            _ => std::fs::read(&path),
        };
        Store::read(Some(path), read)
    }

    /// Makes of this a store that writes no file: its changes stay in
    /// memory. For `--no-apply` with no `--settings`, and for a picture.
    pub fn unwritten(mut self) -> Store {
        self.unwritten = true;
        self
    }

    /// The built-in settings a picture draws when it is given no file. In
    /// no file, so nothing is written.
    pub fn sample() -> Store {
        Store::read(None, Ok(SAMPLE.as_bytes().to_vec()))
    }

    /// A store as it is when its file is cut off in the middle, for a
    /// picture of that state with no file. Read-only and never written, as
    /// any such store: `minka-settings.json` is only the name the bar says.
    pub fn sample_unparseable() -> Store {
        Store::read(
            Some(PathBuf::from("minka-settings.json")),
            Ok(SAMPLE_CUT_OFF.as_bytes().to_vec()),
        )
    }

    /// The store there is when no file was named and `HOME` is not set: no
    /// settings and nowhere to keep any, so it is read-only.
    pub fn homeless() -> Store {
        Store::new(None, empty(), Found::Unusable(Unusable::NoHome))
    }

    /// A store from what reading the file gave.
    fn read(path: Option<PathBuf>, read: io::Result<Vec<u8>>) -> Store {
        let (data, found) = match read {
            Ok(bytes) => parse(&bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (empty(), Found::Missing),
            Err(e) => (
                empty(),
                Found::Unusable(Unusable::Unreadable(e.to_string())),
            ),
        };
        Store::new(path, data, found)
    }

    fn new(path: Option<PathBuf>, data: Value, found: Found) -> Store {
        Store {
            data,
            // With no file there is nothing to write, and a file that
            // cannot be used as settings is never written: this holds
            // whatever else lets a change through.
            unwritten: path.is_none() || matches!(found, Found::Unusable(_)),
            path,
            found,
            unsaved: None,
            changes: 0,
            guard: RevertGuard::default(),
        }
    }

    /// The whole settings object, as it is sent to the compositor.
    pub fn value(&self) -> &Value {
        &self.data
    }

    /// The settings file, if there is one. For the tests: the window reads
    /// what it says of the file from [`Store::trouble`].
    #[cfg(test)]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// What was at the path when the store read it.
    pub fn what_was_found(&self) -> &Found {
        &self.found
    }

    /// Whether every change is refused, because the file cannot be used as
    /// settings. A control asks this before it offers a change.
    pub fn read_only(&self) -> bool {
        matches!(self.found, Found::Unusable(_))
    }

    /// How many changes have been made since the store was read. A change
    /// that was refused is not one.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// What is wrong with the settings file, in one line for the window:
    /// that it cannot be used, or that the last change could not be saved.
    /// The file is called by its name alone, and a fault in it is placed as
    /// `name:line:column`. The file is read once, so a file that has been
    /// fixed is read when the window is next opened, and the line says so.
    pub fn trouble(&self) -> Option<String> {
        let name = self
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map_or("the settings file".into(), OsStr::to_string_lossy);
        if let Found::Unusable(unusable) = &self.found {
            return Some(match unusable {
                Unusable::NotJson { line, column, .. } => format!(
                    "{name}:{line}:{column} is not valid JSON \
                     — nothing can be changed: fix it and reopen MinkaConf"
                ),
                Unusable::NotAnObject(kind) => format!(
                    "{name} holds {kind}, not settings \
                     — nothing can be changed: fix it and reopen MinkaConf"
                ),
                Unusable::Unreadable(why) => format!(
                    "{name} cannot be read: {why} \
                     — nothing can be changed: fix that and reopen MinkaConf"
                ),
                Unusable::NoHome => "HOME is not set, so there is no settings file \
                                     — nothing can be changed"
                    .into(),
            });
        }
        self.unsaved
            .as_ref()
            .map(|why| format!("{name} could not be saved: {why} — the last change was not made"))
    }

    /// Why the file cannot be used, as the log has it: with the file's
    /// whole path and the parser's own words.
    pub fn complaint(&self) -> Option<String> {
        let Found::Unusable(why) = &self.found else {
            return None;
        };
        Some(match &self.path {
            Some(path) => format!(
                "{} {why}. It is left as it is, and no setting can be changed until it is \
                 fixed and MinkaConf is opened again.",
                path.display()
            ),
            None => format!("the settings file {why}. No setting can be changed."),
        })
    }

    /// The value at a dotted path (`input.touchpad.tapToClick`). `None` for
    /// a key that is missing, and for one behind a null or anything else
    /// that is not an object. A null that is stored at the path itself is
    /// `Some(Value::Null)`: the displays page saves "no mirror" and "the
    /// detected subpixel layout" that way.
    pub fn get(&self, path: &str) -> Option<&Value> {
        at(&self.data, path)
    }

    /// Whether the store may still be seeded ([`Store::seed`]): its file
    /// was not there or held nothing, no change has been made since it was
    /// read, and changes are not refused. A change that was refused is not
    /// one, so a store whose first change could not be saved may still be.
    pub fn seedable(&self) -> bool {
        matches!(self.found, Found::Missing | Found::Empty)
            && self.changes == 0
            && !self.read_only()
    }

    /// Puts the keys of the pages that are ported (`defaults::DEFAULTS`)
    /// into the settings of a store whose file is not there or holds
    /// nothing, without writing anything and without counting a change.
    /// Each key gets the value it has in `session`, the settings the
    /// compositor runs with, if it is of the kind the table has (a number,
    /// true or false, text), and the table's default otherwise, or when
    /// there is no `session`. A key the table seeds only from the session
    /// (`defaults::Seed::FromSession`, the wallpaper) is left out instead of
    /// taking the default. Nothing else of `session` is taken. Seeding
    /// again replaces what was seeded: a wallpaper an earlier session gave
    /// goes when the next gives none, and the objects it was in stay.
    ///
    /// It does nothing unless [`Store::seedable`], so a file that is there
    /// is never seeded and an answer that comes after the first change
    /// changes nothing. Says whether the settings changed. The first change
    /// then writes the seeded keys with itself, in its one write.
    pub fn seed(&mut self, session: Option<&Value>) -> bool {
        if !self.seedable() {
            return false;
        }
        let mut next = self.data.clone();
        let Value::Object(root) = &mut next else {
            return false;
        };
        for entry in &defaults::DEFAULTS {
            let given = session
                .and_then(|session| at(session, entry.key))
                .filter(|value| entry.fallback.same_kind(value))
                .cloned();
            let value = match (given, entry.seed) {
                (Some(value), _) => value,
                (None, defaults::Seed::Always) => entry.fallback.value(),
                (None, defaults::Seed::FromSession) => {
                    remove(root, entry.key);
                    continue;
                }
            };
            // Only seeding has made objects in these settings, so no list
            // can be in the way; if one were, nothing is seeded.
            if put(root, entry.key, value).is_err() {
                return false;
            }
        }
        tidy(&mut next);
        let changed = next != self.data;
        self.data = next;
        changed
    }

    /// Whether the settings are in as the QML's `Settings.ready` has it
    /// (Settings.qml:24): they have an `input` key, a stored null counting
    /// as one as `!== undefined` counts it. A read-only store never is. A
    /// seeded store is, for seeding puts `input` in.
    pub fn ready(&self) -> bool {
        !self.read_only() && self.data.get("input").is_some()
    }

    /// Sets the value at a dotted path and writes the file. The objects on
    /// the way are made where a key is missing or holds a null or a scalar.
    pub fn set(&mut self, path: &str, value: Value) -> Result<(), Refused> {
        self.change(|root| put(root, path, value))
    }

    /// Sets several values, each at its dotted path, in one write: either
    /// all of them are made or none.
    pub fn patch_many<P: AsRef<str>>(
        &mut self,
        edits: impl IntoIterator<Item = (P, Value)>,
    ) -> Result<(), Refused> {
        self.change(|root| {
            edits
                .into_iter()
                .try_for_each(|(path, value)| put(root, path.as_ref(), value))
        })
    }

    /// Merges `patch` into the entry of the output `name` under `displays`,
    /// one level deep: a key of the patch replaces the entry's whole value
    /// for it (a `position` or a `resolution` is replaced, not merged), and
    /// the entry's other keys stay. A null in the patch is stored as a
    /// null. One write. The displays page makes its changes through
    /// [`Store::display_edits`]; this is what the tests hold that to.
    #[cfg(test)]
    pub fn patch_display<K: Into<String>>(
        &mut self,
        name: &str,
        patch: impl IntoIterator<Item = (K, Value)>,
    ) -> Result<(), Refused> {
        self.change(|root| {
            let entry = object_at(object_at(root, "displays")?, name)?;
            entry.extend(patch.into_iter().map(|(key, value)| (key.into(), value)));
            Ok(())
        })
    }

    /// Sets the `position` of every output named, in one write. The outputs
    /// that are not named are left as they are. For the tests, as
    /// [`Store::patch_display`].
    #[cfg(test)]
    pub fn set_positions<N: AsRef<str>>(
        &mut self,
        positions: impl IntoIterator<Item = (N, i64, i64)>,
    ) -> Result<(), Refused> {
        self.change(|root| {
            let displays = object_at(root, "displays")?;
            for (name, x, y) in positions {
                object_at(displays, name.as_ref())?
                    .insert("position".into(), json!({ "x": x, "y": y }));
            }
            Ok(())
        })
    }

    /// Makes the displays page's `edits` in one write (`Settings.patchDisplay`
    /// and `setDisplayPositions`, Settings.qml:66-90, in one): each patch
    /// merged one level into its output's entry (a key of the patch
    /// replaces the entry's whole value for it, and a null is stored as a
    /// null), and each position set, the outputs not named left as they
    /// are, in order. Either all are made or none.
    pub fn display_edits(&mut self, edits: &[Edit]) -> Result<(), Refused> {
        self.change(|root| apply_edits(root, edits))
    }

    /// Makes a change that could leave a screen dark (a mode, mirroring,
    /// turning an output off, HDR), under the revert guard: unless
    /// [`Store::confirm_risky`] is called, [`Store::revert_now`] puts
    /// `displays` back as it was. The displays page calls the one or the
    /// other: it counts the 12 seconds (`displays.rs`).
    ///
    /// As it was before the first such change, that is: while a revert is
    /// pending a further risky change keeps the guard's snapshot, so a
    /// revert never lands on a state that was not confirmed either
    /// (Settings.qml:107-112).
    ///
    /// A change that is refused arms nothing and leaves a pending revert as
    /// it is. If `change` makes one change and is refused another, the one
    /// that was made is guarded.
    pub fn risky(
        &mut self,
        change: impl FnOnce(&mut Store) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        let before = self.data.get("displays").cloned();
        let changes = self.changes;
        let done = change(self);
        if self.changes != changes {
            self.guard.begin(before);
        }
        done
    }

    /// Keeps the risky changes: the pending revert is dropped. Nothing is
    /// written.
    pub fn confirm_risky(&mut self) {
        self.guard.confirm();
    }

    /// Whether a revert is waiting to be confirmed or to run. For the
    /// tests: the window asks the displays page, whose countdown it is.
    #[cfg(test)]
    pub fn revert_pending(&self) -> bool {
        self.guard.pending()
    }

    /// Runs the pending revert, and says whether there was one to run: at
    /// the end of the countdown the displays page times (`displays.rs`),
    /// and when the window closes while one is pending.
    ///
    /// The revert puts back `displays` as the guard's snapshot has it and
    /// leaves every other setting as it is now (Settings.qml:119-131). If
    /// the snapshot had no `displays`, the key is removed. It is a change
    /// as any other, so it is written first; if that fails the revert stays
    /// pending, and the page tries again a second later. Until one is saved
    /// nothing is handed on, so the compositor is not sent the reverted
    /// settings either; the QML applied its revert whatever its write did
    /// (Settings.qml:129-130).
    pub fn revert_now(&mut self) -> Result<bool, Refused> {
        if !self.guard.pending() {
            return Ok(false);
        }
        let displays = self.guard.snapshot().cloned();
        self.change(|root| {
            match displays {
                Some(displays) => root.insert("displays".into(), displays),
                None => root.remove("displays"),
            };
            Ok(())
        })?;
        self.guard.confirm();
        Ok(true)
    }

    /// Makes a change: on a copy of the settings, which is written to the
    /// file and only then takes the place of the settings held.
    fn change(
        &mut self,
        edit: impl FnOnce(&mut Map<String, Value>) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        if self.read_only() {
            return Err(Refused::ReadOnly);
        }
        let mut next = self.data.clone();
        let Value::Object(root) = &mut next else {
            return Err(Refused::ReadOnly);
        };
        edit(root)?;
        tidy(&mut next);
        if let Some(path) = self.path.as_deref().filter(|_| !self.unwritten) {
            let saved = text(&next).and_then(|bytes| write_whole(path, &bytes));
            if let Err(e) = saved {
                let why = e.to_string();
                self.unsaved = Some(why.clone());
                return Err(Refused::NotSaved(why));
            }
        }
        self.unsaved = None;
        self.data = next;
        self.changes += 1;
        Ok(())
    }
}

/// One change the displays page makes to `displays`.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Keys merged one level into the entry of the output `name`.
    Patch {
        name: String,
        patch: Vec<(String, Value)>,
    },
    /// The `position` of each output named.
    Positions(Vec<(String, i64, i64)>),
}

impl Edit {
    /// A patch of one key.
    pub fn key(name: &str, key: &str, value: Value) -> Edit {
        Edit::Patch {
            name: name.to_owned(),
            patch: vec![(key.to_owned(), value)],
        }
    }
}

/// Makes `edits` under `root`, as [`Store::display_edits`] does: the one
/// body of that and of [`edited_displays`].
fn apply_edits(root: &mut Map<String, Value>, edits: &[Edit]) -> Result<(), Refused> {
    for edit in edits {
        let displays = object_at(root, "displays")?;
        match edit {
            Edit::Patch { name, patch } => {
                object_at(displays, name)?.extend(patch.iter().cloned());
            }
            Edit::Positions(positions) => {
                for (name, x, y) in positions {
                    object_at(displays, name)?.insert("position".into(), json!({ "x": x, "y": y }));
                }
            }
        }
    }
    Ok(())
}

/// The `displays` that `edits` make of `displays` (the settings' key, None
/// when they have none), as [`Store::display_edits`] would write them,
/// tidied: what a change on trial sends the compositor (`displays.try`),
/// byte for byte what the store would write.
pub(crate) fn edited_displays(displays: Option<&Value>, edits: &[Edit]) -> Result<Value, Refused> {
    let mut root = Map::new();
    if let Some(displays) = displays {
        root.insert("displays".into(), displays.clone());
    }
    apply_edits(&mut root, edits)?;
    let mut next = Value::Object(root);
    tidy(&mut next);
    Ok(next
        .get_mut("displays")
        .map(Value::take)
        .unwrap_or_else(empty))
}

/// The revert guard: what `displays` was before a risky change, until the
/// change is kept or put back. It has no clock: the QML counted 12 ticks of
/// a second in its settings (Settings.qml:110, :133-142), and here the
/// displays page counts them (`displays.rs`, `TICKS`), for it is what shows
/// them and what a change on trial is timed by as well.
#[derive(Debug, Default)]
pub struct RevertGuard {
    pending: Option<Pending>,
}

#[derive(Debug)]
struct Pending {
    /// `displays` as it was, or `None` if the settings had no such key.
    /// The QML keeps the whole settings and reads only this of them.
    displays: Option<Value>,
}

impl RevertGuard {
    /// A risky change was made, and `displays` was this before it. The
    /// snapshot is kept only if none is pending.
    pub fn begin(&mut self, displays: Option<Value>) {
        if self.pending.is_none() {
            self.pending = Some(Pending { displays });
        }
    }

    /// Drops the snapshot: there is nothing to revert any more.
    pub fn confirm(&mut self) {
        self.pending = None;
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    /// `displays` as a revert puts it back. `None` when nothing is
    /// pending, and when the settings had no `displays`: a revert then
    /// removes the key.
    pub fn snapshot(&self) -> Option<&Value> {
        self.pending.as_ref()?.displays.as_ref()
    }
}

/// Settings with nothing in them.
fn empty() -> Value {
    Value::Object(Map::new())
}

/// The value at a dotted path under `value`, as [`Store::get`] reads it.
/// The displays maths reads the settings with it (`arrange.rs`).
pub(crate) fn at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .try_fold(value, |node, part| node.as_object()?.get(part))
}

/// What a settings file's bytes hold.
fn parse(bytes: &[u8]) -> (Value, Found) {
    if bytes
        .iter()
        .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
    {
        return (empty(), Found::Empty);
    }
    let unusable = match serde_json::from_slice::<Value>(bytes) {
        Ok(mut settings @ Value::Object(_)) => {
            if let Some(read_again) = std::str::from_utf8(bytes)
                .ok()
                .and_then(|text| serde_json::from_str::<&RawValue>(text).ok())
                .and_then(exact)
            {
                settings = read_again;
            }
            tidy(&mut settings);
            return (settings, Found::Settings);
        }
        Ok(Value::Null) => Unusable::NotAnObject("null"),
        Ok(Value::Bool(_)) => Unusable::NotAnObject("a boolean"),
        Ok(Value::Number(_)) => Unusable::NotAnObject("a number"),
        Ok(Value::String(_)) => Unusable::NotAnObject("a string"),
        Ok(_) => Unusable::NotAnObject("a list"),
        Err(e) => Unusable::NotJson {
            line: e.line(),
            column: e.column(),
            why: e.to_string(),
        },
    };
    (empty(), Found::Unusable(unusable))
}

/// The JSON in `raw` with every number read again from its own digits by
/// `str::parse`, which gives the float nearest to them. serde_json's own
/// reading of a fraction of 16 or 17 digits can be one step off
/// (`0.09090909090909091` comes out as `0.09090909090909093`), and the file
/// would then be written back with other digits. Its `float_roundtrip`
/// feature reads them exactly, but it changes how every crate in the
/// `minka` binary reads a float, at about twice the cost by serde_json's own
/// note, for the sake of this one file. Integers are kept as serde_json
/// keeps them: a `u64` or an `i64` when they fit, else a float. `None` if a
/// part does not read, which cannot happen once serde_json has read the
/// whole text as a `Value`.
fn exact(raw: &RawValue) -> Option<Value> {
    let text = raw.get();
    match text.as_bytes().first()? {
        b'{' => serde_json::from_str::<BTreeMap<String, &RawValue>>(text)
            .ok()?
            .into_iter()
            .map(|(key, raw)| Some((key, exact(raw)?)))
            .collect::<Option<Map<_, _>>>()
            .map(Value::Object),
        b'[' => serde_json::from_str::<Vec<&RawValue>>(text)
            .ok()?
            .into_iter()
            .map(exact)
            .collect::<Option<Vec<_>>>()
            .map(Value::Array),
        b'-' | b'0'..=b'9' => {
            if !text.contains(['.', 'e', 'E']) {
                if let Ok(whole) = text.parse::<u64>() {
                    return Some(whole.into());
                }
                // `-0` is a float in serde_json, as in JavaScript.
                if let Ok(whole) = text.parse::<i64>()
                    && whole != 0
                {
                    return Some(whole.into());
                }
            }
            Number::from_f64(text.parse().ok()?).map(Value::Number)
        }
        _ => serde_json::from_str(text).ok(),
    }
}

/// Makes a value what the store keeps and writes. A number that is whole
/// and below 2^53 in size loses its fraction (`1.0` is `1`, `-0.0` is `0`),
/// which is how the QML's `JSON.stringify` wrote such a number and what the
/// compositor's `js_numbers` does to its replies; it also makes such a
/// number equal to itself whichever way it was written. A whole number of
/// 2^53 or more that the file wrote as a float stays that float, and one it
/// wrote as an integer stays that integer. The rule is not written here: it
/// is [`whole_number`], a function of the compositor's config
/// (`minka/shared.rs`), which `js_numbers` walks a reply with. Keys are put
/// in order, which is this store's own: serde_json keeps them so by itself
/// unless a crate of the build turns on its `preserve_order`, and then this
/// does.
pub(crate) fn tidy(value: &mut Value) {
    match value {
        Value::Number(number) => {
            if let Some(whole) = whole_number(number) {
                *value = Value::from(whole);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(tidy),
        Value::Object(fields) => {
            fields.sort_keys();
            fields.values_mut().for_each(tidy);
        }
        _ => {}
    }
}

/// The settings file's bytes: two spaces to a level, one member to a line,
/// `"key": value`, text as it is (nothing but what JSON must escape is
/// escaped), and one newline at the end. This is what the QML's
/// `JSON.stringify(data, null, 2) + "\n"` wrote (Settings.qml:93).
fn text(settings: &Value) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(settings)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Sets the value at a dotted path under `root`.
fn put(root: &mut Map<String, Value>, path: &str, value: Value) -> Result<(), Refused> {
    let (parents, last) = match path.rsplit_once('.') {
        Some((parents, last)) => (Some(parents), last),
        None => (None, path),
    };
    let mut node = root;
    for part in parents.into_iter().flat_map(|parents| parents.split('.')) {
        node = object_at(node, part)?;
    }
    node.insert(last.to_owned(), value);
    Ok(())
}

/// Takes the key at a dotted path out of `root`, if it is there, and leaves
/// the objects on the way as they are.
fn remove(root: &mut Map<String, Value>, path: &str) {
    let (parents, last) = match path.rsplit_once('.') {
        Some((parents, last)) => (Some(parents), last),
        None => (None, path),
    };
    let mut node = root;
    for part in parents.into_iter().flat_map(|parents| parents.split('.')) {
        match node.get_mut(part) {
            Some(Value::Object(child)) => node = child,
            _ => return,
        }
    }
    node.remove(last);
}

/// The object under `key`, made there if the key is missing or holds a null
/// or a scalar. A list is left alone, and is an error.
fn object_at<'a>(
    parent: &'a mut Map<String, Value>,
    key: &str,
) -> Result<&'a mut Map<String, Value>, Refused> {
    let child = parent.entry(key).or_insert(Value::Null);
    if !child.is_object() && !child.is_array() {
        *child = empty();
    }
    match child {
        Value::Object(fields) => Ok(fields),
        _ => Err(Refused::ListInTheWay(key.to_owned())),
    }
}

/// Puts `bytes` in the file at `path`, whole or not at all, as [`replace`]
/// does it.
///
/// The new file has the old one's permission bits. A link at `path` stays a
/// link: the file it leads to is replaced. A link that leads to no file is
/// an error, and nothing is made through it. An old file that may not be
/// written is not replaced, though renaming over it would work.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let real = if path.is_symlink() {
        std::fs::canonicalize(path).map_err(|e| {
            let why = match std::fs::read_link(path) {
                Ok(target) if e.kind() == io::ErrorKind::NotFound => {
                    format!("it is a link to {}, and no file is there", target.display())
                }
                _ => format!("it is a link that cannot be followed: {e}"),
            };
            io::Error::new(e.kind(), why)
        })?
    } else {
        path.to_owned()
    };
    let old = match std::fs::metadata(&real) {
        Ok(meta) if meta.is_file() => {
            // Opened for writing and closed again, which changes nothing in
            // it: whether it may be written.
            OpenOptions::new().write(true).open(&real)?;
            Some(meta.permissions())
        }
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    // All of them, or an error: a short write is never renamed.
    replace(&real, old, |file| file.write_all(bytes))
}

/// Puts what `fill` writes in the file at `real`, whole or not at all: it
/// goes to a temporary file beside it, is synced to the disk, and that file
/// is renamed to the name. A reader (MinkaShell and MinkaMon watch this
/// file) sees the old file or the new one, never part of one. If a step
/// fails, an error from `fill` among them, the temporary file is removed
/// and the old file is as it was.
///
/// `old` is the permissions of the file that is replaced, which the new
/// file takes, and `None` when there is no file at `real` yet.
///
/// The save itself is MinkaDE's one, the `minka-save` crate, which
/// MinkaShot saves a shot with as well: the temporary file's name and mode,
/// the syncs, the rename and the removal after a step that failed are
/// written there, and tested there step by step.
fn replace(
    real: &Path,
    old: Option<Permissions>,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    Save::to(real).keeping(old).watched(&mut saw).replace(fill)
}

/// What a save by [`replace`] tells each step that went through (a
/// [`Step`]: filled, synced, renamed, the directory synced). In the tests
/// the step is kept, so a test sees which steps a save took and in what
/// order, and how many saves there were. Outside them nothing is done with
/// it.
fn saw(step: Step) {
    #[cfg(test)]
    tests::STEPS.with(|steps| steps.borrow_mut().push(step));
    #[cfg(not(test))]
    let _ = step;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::drive::stamp;
    // Whether two values are the same settings: numbers by their worth,
    // whichever way they are written, and objects whatever their order.
    use crate::kit::same;
    use std::cell::RefCell;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    thread_local! {
        /// The steps of [`replace`] that went through on this thread, in
        /// order, for every save since the test began.
        pub(super) static STEPS: RefCell<Vec<Step>> = const { RefCell::new(Vec::new()) };
    }

    fn steps() -> Vec<Step> {
        STEPS.with(|steps| steps.borrow().clone())
    }

    /// How many times this thread has written a settings file: a file is
    /// written once it has been renamed to the name.
    pub(crate) fn writes() -> usize {
        steps().iter().filter(|s| **s == Step::Renamed).count()
    }

    /// A settings file in use, in shape: its keys and the kinds of its
    /// values, with made-up values. It is in the store's own format.
    const SAMPLE: &str = super::SAMPLE;
    /// What such a file does not hold: keys no control knows at every
    /// level, an output that is not plugged in, a null, lists, whole
    /// numbers written with a fraction or an exponent, fractions, text
    /// outside ASCII, and keys out of order.
    const ODD: &str = include_str!("fixtures/odd.json");

    /// A directory of its own for one test, removed when the test is done.
    /// It is under the system's temporary directory and named after the
    /// process and the test, so no test ever names a file of anyone's.
    pub(crate) struct Scratch(pub PathBuf);

    impl Scratch {
        pub(crate) fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("minkaconf-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        /// The settings file of this test, holding `text`.
        pub(crate) fn file(&self, text: &str) -> PathBuf {
            let path = self.0.join("minka-settings.json");
            std::fs::write(&path, text).unwrap();
            path
        }

        /// What is in the directory, hidden files too.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // A test may have taken the directory's write permission away.
            let _ = std::fs::set_permissions(&self.0, Permissions::from_mode(0o700));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn read(path: &Path) -> String {
        String::from_utf8(std::fs::read(path).unwrap()).unwrap()
    }

    /// Every kind of change a store has, tried on `store`: what each gave.
    /// The last is a risky one.
    fn every_change(store: &mut Store) -> Vec<Result<(), Refused>> {
        vec![
            store.set("input.naturalScroll", json!(true)),
            store.set("new", json!(1)),
            store.patch_many([("a.b", json!(1)), ("c", json!(2))]),
            store.patch_display("eDP-1", [("scale", json!(2))]),
            store.set_positions([("eDP-1", 0, 0)]),
            store.risky(|s| s.patch_display("eDP-1", [("enabled", json!(false))])),
        ]
    }

    #[test]
    fn the_sample_is_a_settings_file_in_shape() {
        let store = Store::sample();
        assert_eq!(store.what_was_found(), &Found::Settings);
        assert!(!store.read_only());
        assert_eq!(store.trouble(), None);
        assert_eq!(store.path(), None);
        let keys: Vec<&String> = store.value().as_object().unwrap().keys().collect();
        assert_eq!(keys, ["cursor", "displays", "input", "minkaconf", "shell"]);
        let outputs: Vec<&String> = store
            .get("displays")
            .and_then(Value::as_object)
            .unwrap()
            .keys()
            .collect();
        assert_eq!(
            outputs,
            [
                "DP-1", "DP-2", "DP-4", "HDMI-A-1", "HDMI-A-3", "eDP-1", "eDP-2"
            ]
        );
        // Whole numbers but for one scale, as in a file in use.
        assert_eq!(store.get("displays.DP-1.scale"), Some(&json!(1)));
        assert_eq!(store.get("displays.eDP-1.scale"), Some(&json!(1.5)));
        assert_eq!(store.get("input.keyboard.variant"), Some(&json!("")));
        assert_eq!(
            store.get("input.touchpad.scrollMethod"),
            Some(&json!("twoFinger"))
        );
    }

    /// The file is written back as it was, to the byte, by a change that
    /// changes no value: a settings file in the store's format stays as it
    /// is but for what was changed.
    #[test]
    fn a_change_of_no_value_writes_the_sample_back_byte_for_byte() {
        let s = Scratch::new("sample-bytes");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        assert_eq!(store.what_was_found(), &Found::Settings);
        let old = std::fs::metadata(&path).unwrap().ino();
        assert_eq!(store.set("cursor.size", json!(24)), Ok(()));
        // Written, though no value changed, as the QML writes.
        assert_eq!(writes(), 1);
        assert_ne!(std::fs::metadata(&path).unwrap().ino(), old);
        assert_eq!(read(&path), SAMPLE);
        // And every other kind of change that changes no value.
        assert_eq!(store.set_positions([("eDP-1", 0, 0)]), Ok(()));
        assert_eq!(
            store.patch_display("HDMI-A-3", [("hdr", json!(false))]),
            Ok(())
        );
        assert_eq!(
            store.patch_many([
                ("input.keyboard.layout", json!("us")),
                ("input.keyboard.variant", json!(""))
            ]),
            Ok(())
        );
        assert_eq!(read(&path), SAMPLE);
        assert_eq!(s.names(), ["minka-settings.json"]);
    }

    #[test]
    fn keys_a_control_does_not_know_survive_a_change() {
        let s = Scratch::new("unknown-keys");
        let path = s.file(ODD);
        let mut store = Store::load(&path);
        assert_eq!(store.set("input.naturalScroll", json!(false)), Ok(()));
        assert_eq!(store.set("cursor.size", json!(32)), Ok(()));

        let mut wanted: Value = serde_json::from_str(ODD).unwrap();
        wanted["input"]["naturalScroll"] = json!(false);
        wanted["cursor"] = json!({ "size": 32 });
        let written: Value = serde_json::from_str(&read(&path)).unwrap();
        assert!(same(&written, &wanted), "{written:#}");
        // The same file read again holds the same.
        assert!(same(Store::load(&path).value(), &wanted));
        // Among them: a key of another app with a list in it, a setting no
        // control has, a knob under a known object, an output that is not
        // plugged in, a stored null and the luminances.
        for path in [
            "thermal.chassis",
            "thermal.curve",
            "input.touchpad.scrollMethod",
            "input.touchpad.futureKnob.depth",
            "input.keyboard.options",
            "displays.DP-9.note",
            "displays.eDP-1.mirror",
            "displays.eDP-1.hdrMaxLuminance",
            "displays.eDP-1.hdrMinLuminance",
            "zebra",
        ] {
            assert!(store.get(path).is_some(), "{path}");
        }
        assert_eq!(store.get("displays.eDP-1.mirror"), Some(&Value::Null));
        assert_eq!(
            store.get("thermal.curve"),
            Some(&json!([40, 55.5, 70, null, "max"]))
        );
        // Text outside ASCII is written as itself.
        assert!(read(&path).contains("\"/srv/pictures/Žluťoučký kůň.png\""));
    }

    #[test]
    fn whole_numbers_are_written_without_a_fraction_and_fractions_stay() {
        let s = Scratch::new("numbers");
        let path = s.file(
            r#"{"whole": 1, "written whole": 1.0, "fraction": 1.25, "exponent": 1e3,
                "negative": -0.35, "minus zero": -0.0, "large": 1e300, "list": [2.0, 2.5]}"#,
        );
        let mut store = Store::load(&path);
        // A whole number is one number however the file wrote it.
        assert_eq!(store.get("whole"), Some(&json!(1)));
        assert_eq!(store.get("written whole"), Some(&json!(1)));
        assert_eq!(store.get("fraction"), Some(&json!(1.25)));
        // A whole number of 2^53 or more stays the float it is; this one is
        // written `1e+300`, the form JavaScript also gives it.
        assert_eq!(store.get("large"), Some(&json!(1e300)));
        // And however a control gives it: a slider's 2.0 is 2.
        assert_eq!(store.set("slider", json!(2.0)), Ok(()));
        assert_eq!(store.set("scale", json!(1.25)), Ok(()));
        assert_eq!(
            store.patch_display("eDP-1", [("scale", json!(1.0))]),
            Ok(())
        );
        assert_eq!(store.get("slider"), Some(&json!(2)));
        assert_eq!(store.get("displays.eDP-1.scale"), Some(&json!(1)));
        assert_eq!(
            read(&path),
            r#"{
  "displays": {
    "eDP-1": {
      "scale": 1
    }
  },
  "exponent": 1000,
  "fraction": 1.25,
  "large": 1e+300,
  "list": [
    2,
    2.5
  ],
  "minus zero": 0,
  "negative": -0.35,
  "scale": 1.25,
  "slider": 2,
  "whole": 1,
  "written whole": 1
}
"#
        );
    }

    /// Where the whole-number rule ends: 2^53, the size from which a float
    /// no longer holds every whole number.
    #[test]
    fn whole_numbers_of_2_53_or_more_stay_as_the_file_has_them() {
        let s = Scratch::new("large-numbers");
        let path = s.file(
            r#"{"below": 9007199254740991.0, "at": 9007199254740992.0,
                "integer": 9007199254740993, "largest": 18446744073709551615}"#,
        );
        let mut store = Store::load(&path);
        // The last float under 2^53 is the integer.
        assert_eq!(store.get("below"), Some(&json!(9_007_199_254_740_991_i64)));
        // At 2^53 a float stays a float.
        let at = store.get("at").unwrap();
        assert!(at.is_f64(), "{at}");
        assert_eq!(at.as_f64(), Some(9_007_199_254_740_992.0));
        // An integer the file wrote as one is kept digit for digit, where
        // the QML's numbers, all floats, would have rounded these two.
        assert_eq!(
            store.get("integer"),
            Some(&json!(9_007_199_254_740_993_u64))
        );
        assert_eq!(store.get("largest"), Some(&json!(u64::MAX)));
        assert_eq!(store.set("other", json!(1)), Ok(()));
        let written = read(&path);
        for line in [
            "\"below\": 9007199254740991,",
            "\"integer\": 9007199254740993,",
            "\"largest\": 18446744073709551615,",
        ] {
            assert!(written.contains(line), "{line} in {written}");
        }
        // Whatever form the float at 2^53 was written in, it reads back as
        // the same number, and still a float.
        let again = Store::load(&path);
        assert_eq!(again.get("at"), store.get("at"));
        assert!(again.get("at").unwrap().is_f64());
        assert_eq!(again.value(), store.value());
    }

    /// A fraction is read as the number its digits are nearest to, so it is
    /// written back with the digits it had. Both of these are read one step
    /// off by serde_json's own reading, which `exact` reads again.
    /// The file's text is compared, not the values read back from it: read
    /// the same way twice, a wrong number equals itself.
    #[test]
    fn a_fraction_with_many_digits_is_written_back_with_its_digits() {
        let s = Scratch::new("long-fractions");
        let path = s.file(
            r#"{"thermal": {"ratio": 0.09090909090909091}, "displays": {"DP-9": {"scale": 0.9416666666666667}}}"#,
        );
        let mut store = Store::load(&path);
        assert_eq!(
            store.get("thermal.ratio").and_then(Value::as_f64),
            Some(0.09090909090909091_f64)
        );
        assert_eq!(
            store.get("displays.DP-9.scale").and_then(Value::as_f64),
            Some(0.9416666666666667_f64)
        );
        // A change to another key writes the whole file again.
        assert_eq!(store.set("cursor.size", json!(32)), Ok(()));
        assert_eq!(
            read(&path),
            r#"{
  "cursor": {
    "size": 32
  },
  "displays": {
    "DP-9": {
      "scale": 0.9416666666666667
    }
  },
  "thermal": {
    "ratio": 0.09090909090909091
  }
}
"#
        );
    }

    /// Reading the numbers again changes nothing serde_json reads exactly:
    /// the two fixtures, integers past i64 and u64, a negative zero, nested
    /// lists, and a key given twice (the last one counts, as in serde_json).
    #[test]
    fn reading_the_numbers_again_gives_what_serde_json_gives_where_it_is_exact() {
        let odd = r#"{"a": 1, "a": [2, [-3, 4.5e-7], {"b": -0}], "c": -9223372036854775809,
            "d": 18446744073709551616, "e": 1e300, "f": null, "g": true, "h": "1.5"}"#;
        for text in [SAMPLE, ODD, odd] {
            let raw: &RawValue = serde_json::from_str(text).unwrap();
            assert_eq!(
                exact(raw),
                Some(serde_json::from_str::<Value>(text).unwrap()),
                "{text}"
            );
        }
        let raw: &RawValue = serde_json::from_str(odd).unwrap();
        let read = exact(raw).unwrap();
        assert!(read["a"].is_array());
        assert!(read["c"].is_f64() && read["d"].is_f64());
        assert_eq!(read["h"], json!("1.5"));
    }

    #[test]
    fn keys_are_sorted_and_the_text_ends_in_one_newline() {
        let s = Scratch::new("sorted");
        let path = s.file(r#"{"b": {"z": 1, "a": 2}, "a": []}"#);
        let mut store = Store::load(&path);
        assert_eq!(store.set("c", json!({ "y": {}, "x": "é/" })), Ok(()));
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(
            bytes,
            b"{\n  \"a\": [],\n  \"b\": {\n    \"a\": 2,\n    \"z\": 1\n  },\n  \
              \"c\": {\n    \"x\": \"\xc3\xa9/\",\n    \"y\": {}\n  }\n}\n"
        );
        assert!(bytes.ends_with(b"}\n") && !bytes.ends_with(b"\n\n"));
    }

    #[test]
    fn get_gives_nothing_for_what_is_missing_and_a_stored_null_as_itself() {
        let s = Scratch::new("get");
        let store = Store::load(s.file(
            r#"{"a": {"b": {"c": 3}, "null": null, "n": 5, "s": "text", "list": [{"x": 1}]},
                "": {"": true}}"#,
        ));
        assert_eq!(store.get("a.b.c"), Some(&json!(3)));
        assert_eq!(store.get("a.b"), Some(&json!({ "c": 3 })));
        // Missing at the end, and on the way.
        assert_eq!(store.get("a.b.d"), None);
        assert_eq!(store.get("a.x.c"), None);
        assert_eq!(store.get("x"), None);
        // A null at the end is the null; behind a null there is nothing.
        assert_eq!(store.get("a.null"), Some(&Value::Null));
        assert_eq!(store.get("a.null.c"), None);
        // Nor behind a number, a text or a list.
        assert_eq!(store.get("a.n.c"), None);
        assert_eq!(store.get("a.s.length"), None);
        assert_eq!(store.get("a.list.0"), None);
        // A key may be empty.
        assert_eq!(store.get("."), Some(&json!(true)));
    }

    #[test]
    fn set_makes_the_parents_it_needs() {
        let s = Scratch::new("set-parents");
        let path = s.file(r#"{"scalar": 5, "null": null, "list": [1], "kept": {"a": 1}}"#);
        let mut store = Store::load(&path);
        // A parent that is missing is made, any number of levels down.
        assert_eq!(store.set("workspaces.enabled", json!(false)), Ok(()));
        assert_eq!(store.set("a.b.c.d", json!("deep")), Ok(()));
        // A scalar and a null on the way give way to an object.
        assert_eq!(store.set("scalar.x", json!(1)), Ok(()));
        assert_eq!(store.set("null.x", json!(2)), Ok(()));
        // An object on the way keeps what it has.
        assert_eq!(store.set("kept.b", json!(2)), Ok(()));
        assert_eq!(
            store.value(),
            &json!({
                "a": { "b": { "c": { "d": "deep" } } },
                "kept": { "a": 1, "b": 2 },
                "list": [1],
                "null": { "x": 2 },
                "scalar": { "x": 1 },
                "workspaces": { "enabled": false },
            })
        );
        assert_eq!(
            serde_json::from_str::<Value>(&read(&path)).unwrap(),
            *store.value()
        );
        // A list on the way is left alone and the change is refused.
        let before = stamp(&path);
        assert_eq!(
            store.set("list.x", json!(3)),
            Err(Refused::ListInTheWay("list".into()))
        );
        assert_eq!(store.get("list"), Some(&json!([1])));
        assert_eq!(stamp(&path), before);
        // A list at the end is a value as any other.
        assert_eq!(store.set("list", json!([1, 2])), Ok(()));
        assert_eq!(store.get("list"), Some(&json!([1, 2])));
    }

    /// The displays page's one write: patches and positions together, as
    /// `patch_display` and `set_positions` make them one after the other,
    /// in one write; and what a change on trial sends is byte for byte what
    /// it writes (spec-page.md 6.1).
    #[test]
    fn display_edits_are_the_patch_and_the_positions_in_one_write() {
        let s = Scratch::new("display-edits");
        let edits = [
            Edit::Patch {
                name: "eDP-1".into(),
                patch: vec![("scale".into(), json!(1.0)), ("mirror".into(), Value::Null)],
            },
            Edit::Positions(vec![("eDP-1".into(), 1920, 0), ("DP-9".into(), 0, 7)]),
            Edit::key("HDMI-A-3", "hdr", json!(true)),
        ];
        let one = s.0.join("one.json");
        std::fs::write(&one, SAMPLE).unwrap();
        let mut store = Store::load(&one);
        let before = writes();
        assert_eq!(store.display_edits(&edits), Ok(()));
        assert_eq!(writes() - before, 1);
        let mut other = Store::load(s.file(SAMPLE));
        other
            .patch_display("eDP-1", [("scale", json!(1.0)), ("mirror", Value::Null)])
            .unwrap();
        other
            .set_positions([("eDP-1", 1920, 0), ("DP-9", 0, 7)])
            .unwrap();
        other
            .patch_display("HDMI-A-3", [("hdr", json!(true))])
            .unwrap();
        assert_eq!(read(&one), read(other.path().unwrap()));
        // A trial's displays, from the sample's, are the store's.
        let sample = Store::sample();
        let tried = edited_displays(sample.get("displays"), &edits).unwrap();
        assert_eq!(Some(&tried), store.get("displays"));
        assert_eq!(
            serde_json::to_string(&tried).unwrap(),
            serde_json::to_string(store.get("displays").unwrap()).unwrap()
        );
        // With no displays, they are made; with no edits, none are.
        assert_eq!(
            edited_displays(None, &[Edit::key("A", "enabled", json!(false))]),
            Ok(json!({ "A": { "enabled": false } }))
        );
        assert_eq!(edited_displays(None, &[]), Ok(json!({})));
        // A list in the way refuses, and writes nothing.
        let mut listed = Store::load(s.file(r#"{"displays": []}"#));
        let before = writes();
        assert!(listed.display_edits(&edits).is_err());
        assert_eq!(writes(), before);
        assert!(edited_displays(Some(&json!([])), &edits).is_err());
    }

    #[test]
    fn revert_now_runs_the_pending_revert_once() {
        let s = Scratch::new("revert-now");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        // Nothing pending: nothing done.
        assert_eq!(store.revert_now(), Ok(false));
        store
            .risky(|s| s.patch_display("DP-1", [("enabled", json!(false))]))
            .unwrap();
        store.set("cursor.size", json!(48)).unwrap();
        assert!(store.revert_pending());
        let before = writes();
        assert_eq!(store.revert_now(), Ok(true));
        assert_eq!(writes() - before, 1);
        assert!(!store.revert_pending());
        assert_eq!(store.get("displays"), Store::sample().get("displays"));
        assert_eq!(store.get("cursor.size"), Some(&json!(48)));
        assert_eq!(store.revert_now(), Ok(false));
    }

    #[test]
    fn patch_display_merges_one_level_and_keeps_a_null() {
        let s = Scratch::new("patch-display");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        assert_eq!(
            store.patch_display(
                "HDMI-A-3",
                [
                    ("resolution", json!({ "width": 3840, "height": 2160 })),
                    ("mirror", Value::Null),
                    ("hdr", json!(true)),
                ]
            ),
            Ok(())
        );
        assert_eq!(writes(), 1);
        assert_eq!(
            store.get("displays.HDMI-A-3"),
            Some(&json!({
                "hdr": true,
                // Stored, not removed.
                "mirror": null,
                // Kept: the patch did not name it.
                "position": { "x": 2000, "y": 25 },
                // Replaced whole: the old refreshRate is gone.
                "resolution": { "height": 2160, "width": 3840 },
                "scale": 1,
            }))
        );
        // An output with no entry gets one, and the others are as before.
        assert_eq!(
            store.patch_display("DP-7", [("scale", json!(1.25))]),
            Ok(())
        );
        assert_eq!(store.get("displays.DP-7"), Some(&json!({ "scale": 1.25 })));
        assert_eq!(store.get("displays.eDP-1.scale"), Some(&json!(1.5)));
        assert_eq!(store.get("displays.DP-2"), Some(&json!({ "scale": 1 })));
        assert!(read(&path).contains("\"mirror\": null"));

        // With no `displays`, or one that is no object, it is made.
        for text in [
            r#"{"input": {}}"#,
            r#"{"displays": null}"#,
            r#"{"displays": 4}"#,
        ] {
            let mut store = Store::load(s.file(text));
            assert_eq!(store.patch_display("eDP-1", [("scale", json!(2))]), Ok(()));
            assert_eq!(
                store.get("displays"),
                Some(&json!({ "eDP-1": { "scale": 2 } })),
                "{text}"
            );
        }
    }

    #[test]
    fn set_positions_moves_every_output_named_in_one_write() {
        let s = Scratch::new("positions");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        assert_eq!(
            store.set_positions([("eDP-1", 0, 0), ("DP-1", 0, -1080), ("DP-7", 2400, 0)]),
            Ok(())
        );
        assert_eq!(writes(), 1);
        assert_eq!(store.changes(), 1);
        assert_eq!(
            store.get("displays.DP-1"),
            Some(&json!({
                "position": { "x": 0, "y": -1080 },
                "scale": 1,
                "subpixel": "horizontal-bgr",
            }))
        );
        assert_eq!(
            store.get("displays.DP-7"),
            Some(&json!({ "position": { "x": 2400, "y": 0 } }))
        );
        // An output that was not named is where it was.
        assert_eq!(
            store.get("displays.HDMI-A-3.position"),
            Some(&json!({ "x": 2000, "y": 25 }))
        );
        assert_eq!(
            serde_json::from_str::<Value>(&read(&path)).unwrap(),
            *store.value()
        );
    }

    #[test]
    fn patch_many_is_one_write_and_all_or_nothing() {
        let s = Scratch::new("patch-many");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        let old = std::fs::metadata(&path).unwrap().ino();
        assert_eq!(
            store.patch_many([
                ("input.keyboard.layout", json!("de")),
                ("input.keyboard.variant", json!("neo")),
                ("workspaces.enabled", json!(false)),
            ]),
            Ok(())
        );
        assert_eq!(writes(), 1);
        assert_eq!(store.changes(), 1);
        assert_ne!(std::fs::metadata(&path).unwrap().ino(), old);
        assert_eq!(store.get("input.keyboard.layout"), Some(&json!("de")));
        assert_eq!(store.get("input.keyboard.variant"), Some(&json!("neo")));
        assert_eq!(store.get("workspaces.enabled"), Some(&json!(false)));
        let written: Value = serde_json::from_str(&read(&path)).unwrap();
        assert_eq!(written, *store.value());

        // One of several that cannot be made: none is, and nothing is written.
        assert_eq!(store.set("list", json!([])), Ok(()));
        let before = (stamp(&path), store.value().clone(), writes());
        assert_eq!(
            store.patch_many([("cursor.size", json!(48)), ("list.x", json!(1))]),
            Err(Refused::ListInTheWay("list".into()))
        );
        assert_eq!((stamp(&path), store.value().clone(), writes()), before);
        assert_eq!(store.get("cursor.size"), Some(&json!(24)));
    }

    #[test]
    fn a_missing_file_is_no_settings_and_the_first_change_makes_it() {
        let s = Scratch::new("missing");
        let path = s.0.join("minka-settings.json");
        let mut store = Store::load(&path);
        assert_eq!(store.what_was_found(), &Found::Missing);
        assert!(!store.read_only());
        assert_eq!(store.trouble(), None);
        assert_eq!(store.value(), &json!({}));
        assert_eq!(store.get("input.naturalScroll"), None);
        // Reading made nothing.
        assert!(s.names().is_empty());
        assert_eq!(store.set("input.naturalScroll", json!(true)), Ok(()));
        // As in the QML, the file holds that change alone.
        assert_eq!(
            read(&path),
            "{\n  \"input\": {\n    \"naturalScroll\": true\n  }\n}\n"
        );
        assert_eq!(s.names(), ["minka-settings.json"]);
        // Readable by whom the umask lets, and not executable.
        let mode = std::fs::metadata(&path).unwrap().mode();
        assert_eq!(mode & 0o111, 0, "{mode:o}");
        assert_eq!(mode & 0o600, 0o600, "{mode:o}");
    }

    #[test]
    fn a_file_of_nothing_is_as_a_missing_one() {
        let s = Scratch::new("empty");
        for nothing in ["", "\n", "  \r\n\t "] {
            let path = s.file(nothing);
            let mut store = Store::load(&path);
            assert_eq!(store.what_was_found(), &Found::Empty, "{nothing:?}");
            assert!(!store.read_only());
            assert_eq!(store.value(), &json!({}));
            assert_eq!(store.set("cursor.size", json!(24)), Ok(()));
            assert_eq!(
                read(&path),
                "{\n  \"cursor\": {\n    \"size\": 24\n  }\n}\n"
            );
        }
    }

    #[test]
    fn a_file_that_is_not_json_is_never_written() {
        let s = Scratch::new("unparseable");
        let cases: [(&[u8], usize, usize); 6] = [
            // Cut off, as a write that was interrupted leaves it.
            (b"{\n  \"cursor\": {\n    \"size\": 24,\n", 4, 0),
            (b"{\"input\": {\"naturalScroll\": tru}}", 1, 32),
            // A comma too many, and a comment: neither is JSON.
            (b"{\n  \"a\": 1,\n}\n", 3, 1),
            (b"// settings\n{}\n", 1, 1),
            // Two values.
            (b"{} {}", 1, 4),
            // Not UTF-8.
            (b"{\"a\": \"\xff\"}", 1, 8),
        ];
        for (bytes, line, column) in cases {
            let path = s.0.join("minka-settings.json");
            std::fs::write(&path, bytes).unwrap();
            let before = stamp(&path);
            let mut store = Store::load(&path);
            let shown = String::from_utf8_lossy(bytes).into_owned();
            let Found::Unusable(Unusable::NotJson {
                line: at_line,
                column: at_column,
                why,
            }) = store.what_was_found().clone()
            else {
                panic!("{shown:?}: {:?}", store.what_was_found());
            };
            assert_eq!((at_line, at_column), (line, column), "{shown:?}: {why}");
            assert!(store.read_only());
            // Twice over: no change gets through, and none would be written.
            assert!(store.unwritten, "{shown:?}");
            assert_eq!(store.value(), &json!({}));
            assert_eq!(store.get("cursor.size"), None);
            assert_eq!(
                store.trouble(),
                Some(format!(
                    "minka-settings.json:{line}:{column} is not valid JSON \
                     — nothing can be changed: fix it and reopen MinkaConf"
                ))
            );
            // Every change there is, each refused, and no revert armed.
            for done in every_change(&mut store) {
                assert_eq!(done, Err(Refused::ReadOnly), "{shown:?}");
            }
            assert_eq!(store.revert_now(), Ok(false));
            assert_eq!(store.value(), &json!({}));
            assert_eq!(store.changes(), 0);
            assert!(!store.revert_pending());
            // The same bytes in the same file, not written since, and
            // nothing made beside it.
            assert_eq!(stamp(&path), before, "{shown:?}");
            assert_eq!(s.names(), ["minka-settings.json"]);
        }
        assert_eq!(writes(), 0);
    }

    #[test]
    fn a_file_that_holds_no_object_is_never_written() {
        let s = Scratch::new("no-object");
        for (text, kind) in [
            ("null\n", "null"),
            ("[]", "a list"),
            ("[{\"input\": {}}]", "a list"),
            ("3", "a number"),
            ("\"settings\"", "a string"),
            ("true", "a boolean"),
        ] {
            let path = s.file(text);
            let before = stamp(&path);
            let mut store = Store::load(&path);
            assert_eq!(
                store.what_was_found(),
                &Found::Unusable(Unusable::NotAnObject(kind)),
                "{text}"
            );
            assert!(store.unwritten, "{text}");
            assert_eq!(
                store.trouble(),
                Some(format!(
                    "minka-settings.json holds {kind}, not settings \
                     — nothing can be changed: fix it and reopen MinkaConf"
                ))
            );
            for done in every_change(&mut store) {
                assert_eq!(done, Err(Refused::ReadOnly), "{text}");
            }
            assert_eq!(store.revert_now(), Ok(false));
            assert_eq!(stamp(&path), before, "{text}");
        }
        assert_eq!(writes(), 0);
        assert_eq!(s.names(), ["minka-settings.json"]);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_written() {
        let s = Scratch::new("unreadable");
        // A directory where the file should be.
        let path = s.0.join("minka-settings.json");
        std::fs::create_dir(&path).unwrap();
        let mut store = Store::load(&path);
        assert!(
            matches!(
                store.what_was_found(),
                Found::Unusable(Unusable::Unreadable(_))
            ),
            "{:?}",
            store.what_was_found()
        );
        assert!(store.unwritten);
        let trouble = store.trouble().unwrap();
        assert!(
            trouble.starts_with("minka-settings.json cannot be read: ")
                && trouble.ends_with(" — nothing can be changed: fix that and reopen MinkaConf"),
            "{trouble}"
        );
        for done in every_change(&mut store) {
            assert_eq!(done, Err(Refused::ReadOnly));
        }
        assert_eq!(store.revert_now(), Ok(false));
        assert!(path.is_dir());
        assert!(std::fs::read_dir(&path).unwrap().next().is_none());
        assert_eq!(s.names(), ["minka-settings.json"]);
        // A device is not read at all.
        let mut store = Store::load("/dev/null");
        assert_eq!(
            store.what_was_found(),
            &Found::Unusable(Unusable::Unreadable("not a regular file".into()))
        );
        assert!(store.unwritten);
        assert_eq!(store.set("cursor.size", json!(24)), Err(Refused::ReadOnly));

        // And with no home directory there is no file at all.
        let mut store = Store::homeless();
        assert_eq!(store.what_was_found(), &Found::Unusable(Unusable::NoHome));
        assert!(store.unwritten);
        assert_eq!(
            store.trouble().as_deref(),
            Some("HOME is not set, so there is no settings file — nothing can be changed")
        );
        for done in every_change(&mut store) {
            assert_eq!(done, Err(Refused::ReadOnly));
        }
        assert_eq!(store.revert_now(), Ok(false));
        assert_eq!(writes(), 0);
    }

    #[test]
    fn a_save_that_fails_changes_nothing() {
        let s = Scratch::new("failed-save");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        // Nothing can be made in the directory, so the temporary file is
        // not; the settings file itself could still be written.
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o500)).unwrap();
        let before = stamp(&path);
        let held = store.value().clone();
        let refused = store.set("cursor.size", json!(48)).unwrap_err();
        let Refused::NotSaved(why) = &refused else {
            panic!("{refused:?}");
        };
        assert!(
            why.starts_with(&format!(
                "cannot make a temporary file in {}: ",
                s.0.display()
            )),
            "{why}"
        );
        // The file, the settings held and the count are as they were.
        assert_eq!(stamp(&path), before);
        assert_eq!(store.value(), &held);
        assert_eq!(store.get("cursor.size"), Some(&json!(24)));
        assert_eq!(store.changes(), 0);
        assert_eq!(writes(), 0);
        assert_eq!(s.names(), ["minka-settings.json"]);
        // The window is told, until a change is saved.
        assert_eq!(
            store.trouble(),
            Some(format!(
                "minka-settings.json could not be saved: {why} — the last change was not made"
            ))
        );
        assert!(!store.read_only());
        // Every other change fails the same way, and arms no revert.
        for done in every_change(&mut store) {
            assert!(matches!(done, Err(Refused::NotSaved(_))), "{done:?}");
        }
        assert!(!store.revert_pending());
        assert_eq!(store.revert_now(), Ok(false));
        assert_eq!(stamp(&path), before);
        assert_eq!(store.value(), &held);

        // Once the directory can be written again a change is saved, and
        // the trouble is over.
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o700)).unwrap();
        assert_eq!(store.set("cursor.size", json!(48)), Ok(()));
        assert_eq!(store.trouble(), None);
        assert_eq!(store.changes(), 1);
        assert!(read(&path).contains("\"size\": 48"));
        assert_eq!(s.names(), ["minka-settings.json"]);
    }

    #[test]
    fn a_path_that_cannot_be_made_is_a_failed_save_and_makes_no_directory() {
        let s = Scratch::new("no-directory");
        let path = s.0.join("no/such/directory/minka-settings.json");
        let mut store = Store::load(&path);
        assert_eq!(store.what_was_found(), &Found::Missing);
        let refused = store.set("cursor.size", json!(48)).unwrap_err();
        assert!(matches!(refused, Refused::NotSaved(_)), "{refused:?}");
        assert_eq!(store.value(), &json!({}));
        assert_eq!(store.changes(), 0);
        assert!(store.trouble().is_some());
        assert!(s.names().is_empty());

        // A file that may not be written is not replaced either, though the
        // directory would let it be.
        let path = s.file(SAMPLE);
        std::fs::set_permissions(&path, Permissions::from_mode(0o444)).unwrap();
        let before = stamp(&path);
        let mut store = Store::load(&path);
        assert!(matches!(
            store.set("cursor.size", json!(48)),
            Err(Refused::NotSaved(_))
        ));
        assert_eq!(stamp(&path), before);
        assert_eq!(store.get("cursor.size"), Some(&json!(24)));
        assert_eq!(s.names(), ["minka-settings.json"]);
        assert_eq!(writes(), 0);
    }

    #[test]
    fn a_saved_file_keeps_its_mode_and_a_link_stays_a_link() {
        let s = Scratch::new("mode-and-link");
        // The last two are made narrower by a umask of 022 (0o666 by 002 as
        // well), so only the old file's permissions give them back.
        for mode in [0o600, 0o640, 0o644, 0o664, 0o666] {
            let path = s.file(SAMPLE);
            std::fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
            assert_eq!(Store::load(&path).set("cursor.size", json!(32)), Ok(()));
            assert_eq!(
                std::fs::metadata(&path).unwrap().mode() & 0o7777,
                mode,
                "{mode:o}"
            );
        }
        std::fs::remove_file(s.0.join("minka-settings.json")).unwrap();

        // The settings file as a link into a directory of dotfiles.
        std::fs::create_dir(s.0.join("dotfiles")).unwrap();
        let real = s.0.join("dotfiles/settings.json");
        std::fs::write(&real, SAMPLE).unwrap();
        let link = s.0.join("minka-settings.json");
        std::os::unix::fs::symlink("dotfiles/settings.json", &link).unwrap();
        let mut store = Store::load(&link);
        assert_eq!(store.what_was_found(), &Found::Settings);
        assert_eq!(store.set("cursor.size", json!(32)), Ok(()));
        assert!(link.is_symlink());
        assert!(read(&real).contains("\"size\": 32"));
        assert_eq!(s.names(), ["dotfiles", "minka-settings.json"]);
        assert_eq!(std::fs::read_dir(s.0.join("dotfiles")).unwrap().count(), 1);
    }

    #[test]
    fn a_link_that_leads_to_no_file_is_not_written_through() {
        let s = Scratch::new("dangling-link");
        std::fs::create_dir(s.0.join("dotfiles")).unwrap();
        let absent = s.0.join("dotfiles/absent.json");
        let link = s.0.join("minka-settings.json");
        std::os::unix::fs::symlink("dotfiles/absent.json", &link).unwrap();
        // It reads as a file that is not there.
        let mut store = Store::load(&link);
        assert_eq!(store.what_was_found(), &Found::Missing);
        assert!(!store.read_only());
        // A change is refused, and the reason names the link.
        assert_eq!(
            store.set("cursor.size", json!(32)),
            Err(Refused::NotSaved(
                "it is a link to dotfiles/absent.json, and no file is there".into()
            ))
        );
        assert_eq!(
            store.trouble().as_deref(),
            Some(
                "minka-settings.json could not be saved: it is a link to dotfiles/absent.json, \
                 and no file is there — the last change was not made"
            )
        );
        assert_eq!(store.value(), &json!({}));
        assert_eq!(store.changes(), 0);
        // The link is as it was, no file was made where it leads, and
        // nothing is left beside either.
        assert!(link.is_symlink());
        assert!(!absent.exists());
        assert_eq!(s.names(), ["dotfiles", "minka-settings.json"]);
        assert!(
            std::fs::read_dir(s.0.join("dotfiles"))
                .unwrap()
                .next()
                .is_none()
        );
        assert!(steps().is_empty(), "{:?}", steps());

        // Once the file is there, a change is saved through the link.
        std::fs::write(&absent, "{}").unwrap();
        assert_eq!(store.set("cursor.size", json!(32)), Ok(()));
        assert_eq!(store.trouble(), None);
        assert!(link.is_symlink());
        assert!(read(&absent).contains("\"size\": 32"));

        // Links in a ring cannot be read, so the store over them is
        // read-only and asks for no save; a save that is asked says why.
        let ring = s.0.join("ring-a");
        std::os::unix::fs::symlink("ring-b", &ring).unwrap();
        std::os::unix::fs::symlink("ring-a", s.0.join("ring-b")).unwrap();
        assert!(Store::load(&ring).read_only());
        let why = write_whole(&ring, b"{}").unwrap_err().to_string();
        assert!(
            why.starts_with("it is a link that cannot be followed: "),
            "{why}"
        );
        assert!(ring.is_symlink());
        assert_eq!(writes(), 1);
    }

    /// The bytes never sit in a file that more people may open than the one
    /// it replaces: [`replace`] hands the save the old file's permissions,
    /// and the temporary file has no more than them while it is filled.
    /// (That the save makes it so from the start, for every mode, is
    /// minka-save's own test.)
    #[test]
    fn the_temporary_file_is_no_wider_than_the_file_it_replaces() {
        let s = Scratch::new("temp-mode");
        let path = s.file(SAMPLE);
        std::fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        let old = std::fs::metadata(&path).unwrap().permissions();
        let mut mode = None;
        replace(&path, Some(old), |file| {
            mode = Some(file.metadata()?.mode());
            file.write_all(b"{}")
        })
        .unwrap();
        let mode = mode.expect("the save was filled");
        assert_eq!(mode & 0o077, 0, "{mode:o}");
    }

    #[test]
    fn a_save_syncs_the_file_before_it_is_renamed() {
        let s = Scratch::new("steps");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        assert!(steps().is_empty(), "{:?}", steps());
        assert_eq!(store.set("cursor.size", json!(32)), Ok(()));
        // The bytes, their sync, the rename, the directory's sync: each
        // step went through, in this order. What a test cannot see is the
        // disk itself: that a sync which reported no error did sync.
        let save = [
            Step::Filled,
            Step::Synced,
            Step::Renamed,
            Step::DirectorySynced,
        ];
        assert_eq!(steps(), save);
        // Every save takes them all.
        assert_eq!(store.patch_display("eDP-1", [("scale", json!(2))]), Ok(()));
        assert_eq!(steps(), [save, save].concat());
        assert_eq!(writes(), 2);
    }

    #[test]
    fn a_save_that_fails_after_its_temporary_file_was_made_leaves_nothing_behind() {
        let s = Scratch::new("failed-steps");
        let path = s.file(SAMPLE);
        let before = stamp(&path);
        let old = std::fs::metadata(&path).unwrap().permissions();
        // The bytes stop part of the way, as on a disk that is full.
        let failed = replace(&path, Some(old), |file| {
            file.write_all(b"{\n  \"cursor\": {")?;
            Err(io::Error::other("no room for the rest"))
        });
        assert_eq!(failed.unwrap_err().to_string(), "no room for the rest");
        // The short file was not renamed: the settings file is the one it
        // was, with its bytes, and the temporary file is gone.
        assert_eq!(stamp(&path), before);
        assert_eq!(s.names(), ["minka-settings.json"]);
        assert!(steps().is_empty(), "{:?}", steps());

        // The rename fails, after the bytes were written and synced: a
        // file cannot take the name of a directory.
        let taken = s.0.join("taken");
        std::fs::create_dir(&taken).unwrap();
        let failed = replace(&taken, None, |file| file.write_all(b"bytes"));
        assert!(failed.is_err());
        assert_eq!(steps(), [Step::Filled, Step::Synced]);
        assert_eq!(s.names(), ["minka-settings.json", "taken"]);
        assert!(std::fs::read_dir(&taken).unwrap().next().is_none());
        assert_eq!(stamp(&path), before);
        assert_eq!(writes(), 0);
    }

    #[test]
    fn a_temporary_name_that_is_taken_is_left_alone() {
        let s = Scratch::new("temp-taken");
        let path = s.file(SAMPLE);
        // The name a save takes first, held by a file of something else.
        let name = format!(".minka-settings.json.{}-0.part", std::process::id());
        let taken = s.0.join(&name);
        std::fs::write(&taken, b"not this save's").unwrap();
        let mut store = Store::load(&path);
        assert_eq!(store.set("cursor.size", json!(32)), Ok(()));
        // The save went by another name, and that file is the settings now.
        assert!(read(&path).contains("\"size\": 32"));
        assert_eq!(std::fs::read(&taken).unwrap(), b"not this save's");
        assert_eq!(s.names(), [name.as_str(), "minka-settings.json"]);
        // The name a save goes by then is the next one, seen while it is
        // filled: hidden, and named after the settings file and the process.
        let mut during = Vec::new();
        replace(&path, None, |file| {
            during = s.names();
            file.write_all(b"{}")
        })
        .unwrap();
        let next = format!(".minka-settings.json.{}-1.part", std::process::id());
        assert_eq!(
            during,
            [name.as_str(), next.as_str(), "minka-settings.json"]
        );
        assert_eq!(s.names(), [name.as_str(), "minka-settings.json"]);
    }

    #[test]
    fn a_store_that_is_not_to_be_written_keeps_its_changes_in_memory() {
        let s = Scratch::new("unwritten");
        let path = s.file(SAMPLE);
        let before = stamp(&path);
        let mut store = Store::load(&path).unwritten();
        assert_eq!(store.what_was_found(), &Found::Settings);
        assert_eq!(store.path(), Some(path.as_path()));
        for done in every_change(&mut store) {
            assert_eq!(done, Ok(()));
        }
        assert_eq!(store.get("input.naturalScroll"), Some(&json!(true)));
        assert_eq!(store.get("new"), Some(&json!(1)));
        assert_eq!(store.get("displays.eDP-1.enabled"), Some(&json!(false)));
        // The revert is a change as any other, and is not written either.
        assert_eq!(store.revert_now(), Ok(true));
        assert_eq!(store.get("displays.eDP-1.enabled"), None);
        assert_eq!(store.get("displays.eDP-1.scale"), Some(&json!(2)));
        assert_eq!(store.changes(), 7);
        assert_eq!(store.trouble(), None);
        assert_eq!(stamp(&path), before);
        assert_eq!(s.names(), ["minka-settings.json"]);

        // The built-in settings are in no file at all.
        let mut store = Store::sample();
        assert_eq!(store.set("cursor.size", json!(48)), Ok(()));
        assert_eq!(store.get("cursor.size"), Some(&json!(48)));
        assert_eq!(writes(), 0);

        // A missing file stays missing.
        let missing = s.0.join("none.json");
        let mut store = Store::load(&missing).unwritten();
        assert_eq!(store.set("cursor.size", json!(48)), Ok(()));
        assert!(!missing.exists());
    }

    #[test]
    fn the_built_in_cut_off_file_is_read_only() {
        let mut store = Store::sample_unparseable();
        // It has a name, for the bar to say, and no file is written under
        // it wherever the process runs.
        assert_eq!(store.path(), Some(Path::new("minka-settings.json")));
        assert!(store.unwritten);
        assert_eq!(
            store.trouble().as_deref(),
            Some(
                "minka-settings.json:4:0 is not valid JSON \
                 — nothing can be changed: fix it and reopen MinkaConf"
            )
        );
        for done in every_change(&mut store) {
            assert_eq!(done, Err(Refused::ReadOnly));
        }
        assert_eq!(store.revert_now(), Ok(false));
        // No file of that name is made where the test runs.
        assert_eq!(writes(), 0);
        assert!(!Path::new("minka-settings.json").exists());
    }

    // ---- the revert guard ----

    #[test]
    fn the_guard_keeps_its_first_snapshot_until_it_is_confirmed() {
        let mut guard = RevertGuard::default();
        assert!(!guard.pending());
        assert_eq!(guard.snapshot(), None);

        guard.begin(Some(json!("first")));
        assert!(guard.pending());
        // A second risky change, and a third from settings with no
        // displays: what is to be put back is still what was there before
        // the first.
        guard.begin(Some(json!("second")));
        assert_eq!(guard.snapshot(), Some(&json!("first")));
        guard.begin(None);
        assert_eq!(guard.snapshot(), Some(&json!("first")));
        assert!(guard.pending());

        // Confirmed: nothing is pending, and the next risky change takes a
        // snapshot of its own.
        guard.confirm();
        assert!(!guard.pending());
        assert_eq!(guard.snapshot(), None);
        guard.begin(Some(json!("third")));
        assert_eq!(guard.snapshot(), Some(&json!("third")));
        // One of settings with no displays is pending too, with nothing to
        // put back but the key's absence.
        guard.confirm();
        guard.begin(None);
        assert!(guard.pending());
        assert_eq!(guard.snapshot(), None);
    }

    #[test]
    fn a_revert_puts_back_displays_alone() {
        let s = Scratch::new("revert");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        let displays = store.get("displays").cloned().unwrap();

        // A mode is picked on one output, and then another is turned off.
        let mode = json!({ "width": 3840, "height": 2160, "refreshRate": 120 });
        assert_eq!(
            store.risky(|s| s.patch_display("HDMI-A-3", [("resolution", mode)])),
            Ok(())
        );
        assert!(store.revert_pending());
        assert_eq!(
            store.risky(|s| s.patch_display("eDP-2", [("enabled", json!(false))])),
            Ok(())
        );
        // While it is pending: a setting outside displays, and two inside
        // it that are not risky themselves (a scale and a drag).
        assert_eq!(store.set("input.naturalScroll", json!(true)), Ok(()));
        assert_eq!(store.set("cursor.size", json!(48)), Ok(()));
        assert_eq!(store.patch_display("eDP-1", [("scale", json!(2))]), Ok(()));
        assert_eq!(store.set_positions([("DP-1", 500, 500)]), Ok(()));
        assert!(store.revert_pending());
        assert_eq!(store.get("displays.eDP-2.enabled"), Some(&json!(false)));

        // The revert: displays is as it was before the first risky change,
        // and what was set elsewhere stays.
        let (changes, written) = (store.changes(), writes());
        assert_eq!(store.revert_now(), Ok(true));
        assert_eq!((store.changes(), writes()), (changes + 1, written + 1));
        assert_eq!(store.get("displays"), Some(&displays));
        assert_eq!(store.get("input.naturalScroll"), Some(&json!(true)));
        assert_eq!(store.get("cursor.size"), Some(&json!(48)));
        assert!(!store.revert_pending());
        // And that is what the file holds.
        let mut wanted: Value = serde_json::from_str(SAMPLE).unwrap();
        wanted["input"]["naturalScroll"] = json!(true);
        wanted["cursor"]["size"] = json!(48);
        assert_eq!(serde_json::from_str::<Value>(&read(&path)).unwrap(), wanted);
        // It runs once.
        assert_eq!(store.revert_now(), Ok(false));
        assert_eq!(writes(), written + 1);
    }

    #[test]
    fn confirming_keeps_the_risky_changes() {
        let s = Scratch::new("confirm");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        assert_eq!(
            store.risky(|s| s.patch_display("HDMI-A-3", [("hdr", json!(true))])),
            Ok(())
        );
        let written = (stamp(&path), writes());
        store.confirm_risky();
        // Confirming writes nothing, and leaves nothing to revert.
        assert_eq!((stamp(&path), writes()), written);
        assert!(!store.revert_pending());
        assert_eq!(store.revert_now(), Ok(false));
        assert_eq!(store.get("displays.HDMI-A-3.hdr"), Some(&json!(true)));
        assert_eq!((stamp(&path), writes()), written);
        // With nothing pending it is no error.
        store.confirm_risky();

        // The next risky change is guarded from the state that was kept.
        assert_eq!(
            store.risky(|s| s.patch_display("HDMI-A-3", [("enabled", json!(false))])),
            Ok(())
        );
        assert_eq!(store.revert_now(), Ok(true));
        assert_eq!(
            store.get("displays.HDMI-A-3"),
            Some(&json!({
                "hdr": true,
                "position": { "x": 2000, "y": 25 },
                "resolution": { "height": 1125, "refreshRate": 50, "width": 2000 },
                "scale": 1,
            }))
        );
    }

    #[test]
    fn a_revert_to_settings_without_displays_removes_the_key() {
        let s = Scratch::new("revert-no-displays");
        let path = s.file(r#"{"input": {"naturalScroll": false}}"#);
        let mut store = Store::load(&path);
        assert_eq!(
            store.risky(|s| s.patch_display("DP-1", [("enabled", json!(false))])),
            Ok(())
        );
        assert!(store.get("displays").is_some());
        assert_eq!(store.revert_now(), Ok(true));
        assert_eq!(store.get("displays"), None);
        assert_eq!(
            read(&path),
            "{\n  \"input\": {\n    \"naturalScroll\": false\n  }\n}\n"
        );
    }

    #[test]
    fn a_risky_change_that_is_refused_arms_nothing() {
        let s = Scratch::new("risky-refused");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o500)).unwrap();
        let refused = store.risky(|s| s.patch_display("eDP-2", [("enabled", json!(false))]));
        assert!(matches!(refused, Err(Refused::NotSaved(_))), "{refused:?}");
        assert!(!store.revert_pending());
        assert_eq!(store.revert_now(), Ok(false));
        // Nor does one that makes no change at all.
        assert_eq!(store.risky(|_| Ok(())), Ok(()));
        assert!(!store.revert_pending());

        // While a revert is pending, a refused one leaves it as it is: what
        // it puts back is what was there before the first.
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o700)).unwrap();
        let before = store.get("displays").cloned();
        assert_eq!(
            store.risky(|s| s.patch_display("eDP-2", [("enabled", json!(false))])),
            Ok(())
        );
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o500)).unwrap();
        assert!(
            store
                .risky(|s| s.patch_display("eDP-2", [("mirror", json!("eDP-1"))]))
                .is_err()
        );
        assert!(store.revert_pending());
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o700)).unwrap();
        assert_eq!(store.revert_now(), Ok(true));
        assert_eq!(store.get("displays").cloned(), before);
    }

    #[test]
    fn a_risky_change_made_in_part_is_guarded() {
        let s = Scratch::new("risky-in-part");
        let path = s.file(r#"{"displays": {"DP-1": {"scale": 1}}, "list": []}"#);
        let mut store = Store::load(&path);
        // Two changes of which the second is refused: the first was made.
        let refused = store.risky(|s| {
            s.patch_display("DP-1", [("enabled", json!(false))])?;
            s.set("list.x", json!(1))
        });
        assert_eq!(refused, Err(Refused::ListInTheWay("list".into())));
        assert_eq!(store.get("displays.DP-1.enabled"), Some(&json!(false)));
        assert!(store.revert_pending());
        assert_eq!(store.revert_now(), Ok(true));
        assert_eq!(store.get("displays.DP-1"), Some(&json!({ "scale": 1 })));
    }

    #[test]
    fn a_revert_that_cannot_be_saved_stays_pending_and_is_tried_again() {
        let s = Scratch::new("revert-unsaved");
        let path = s.file(SAMPLE);
        let mut store = Store::load(&path);
        assert_eq!(
            store.risky(|s| s.patch_display("eDP-2", [("enabled", json!(false))])),
            Ok(())
        );
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o500)).unwrap();
        let before = stamp(&path);
        let refused = store.revert_now();
        assert!(matches!(refused, Err(Refused::NotSaved(_))), "{refused:?}");
        // Nothing was put back, in the store or in the file.
        assert_eq!(store.get("displays.eDP-2.enabled"), Some(&json!(false)));
        assert_eq!(stamp(&path), before);
        assert!(store.revert_pending());
        assert!(store.trouble().is_some());
        // The next try that can save does the revert.
        std::fs::set_permissions(&s.0, Permissions::from_mode(0o700)).unwrap();
        assert_eq!(store.revert_now(), Ok(true));
        assert_eq!(store.get("displays.eDP-2"), Some(&json!({ "scale": 1 })));
        assert!(!store.revert_pending());
        assert_eq!(store.trouble(), None);
        assert_eq!(read(&path), SAMPLE);
    }

    /// What a settings file that was not there holds after its first
    /// change, `input.touchpad.tapToClick` turned off, with nothing from a
    /// session: the defaults of every key of the ported pages, and that
    /// change.
    pub(crate) const SEEDED_TAP_OFF: &str = r#"{
  "cursor": {
    "size": 24,
    "theme": "Adwaita"
  },
  "input": {
    "accelProfile": "adaptive",
    "keyboard": {
      "layout": "us",
      "variant": ""
    },
    "naturalScroll": false,
    "pointerAccel": 0.4,
    "touchpad": {
      "disableWhileTyping": false,
      "naturalScroll": false,
      "scrollFactor": 1,
      "scrollMethod": "twoFinger",
      "tapToClick": false
    }
  },
  "shell": {
    "layout": "auto"
  },
  "workspaces": {
    "enabled": true
  }
}
"#;

    /// The settings a store is seeded with when nothing comes from a
    /// session.
    fn seeded() -> Value {
        json!({
            "cursor": { "size": 24, "theme": "Adwaita" },
            "input": {
                "accelProfile": "adaptive",
                "keyboard": { "layout": "us", "variant": "" },
                "naturalScroll": false,
                "pointerAccel": 0.4,
                "touchpad": {
                    "disableWhileTyping": false,
                    "naturalScroll": false,
                    "scrollFactor": 1,
                    "scrollMethod": "twoFinger",
                    "tapToClick": true
                }
            },
            "shell": { "layout": "auto" },
            "workspaces": { "enabled": true }
        })
    }

    #[test]
    fn a_missing_file_is_seeded_in_memory_and_its_first_change_writes_the_seed_with_it() {
        let s = Scratch::new("seed-missing");
        let path = s.0.join("minka-settings.json");
        let mut store = Store::load(&path);
        assert!(store.seedable());
        assert!(!store.ready());
        assert!(store.seed(None));
        assert_eq!(store.value(), &seeded());
        // Seeding writes nothing and is no change.
        assert!(s.names().is_empty());
        assert_eq!(store.changes(), 0);
        assert_eq!(writes(), 0);
        assert!(store.seedable(), "until the first change");
        assert!(store.ready());
        // The same again changes nothing.
        assert!(!store.seed(None));
        assert_eq!(store.set("input.touchpad.tapToClick", json!(false)), Ok(()));
        assert_eq!(read(&path), SEEDED_TAP_OFF);
        assert_eq!(writes(), 1);
        // Once a change is made it is a settings file as any other.
        assert!(!store.seedable());
        let before = store.value().clone();
        assert!(!store.seed(Some(&json!({ "input": { "pointerAccel": -1 } }))));
        assert!(!store.seed(None));
        assert_eq!(store.value(), &before);
        assert_eq!(read(&path), SEEDED_TAP_OFF);
    }

    #[test]
    fn a_seed_takes_the_sessions_value_of_each_key_of_the_right_kind_and_nothing_else() {
        let s = Scratch::new("seed-session");
        let mut store = Store::load(s.0.join("minka-settings.json"));
        assert!(store.seed(None));
        // The compositor's `defaults()` (its minka/shared.rs) with values of
        // its own, one of them of the wrong kind, and keys no page has.
        let session = json!({
            "input": {
                "pointerAccel": -0.35,
                "accelProfile": 5,
                "naturalScroll": true,
                "touchpad": {
                    "naturalScroll": false,
                    "tapToClick": true,
                    "scrollMethod": "edge",
                    "scrollFactor": 1.0,
                    "disableWhileTyping": "yes"
                },
                "keyboard": { "layout": "gb", "variant": "intl" }
            },
            "displays": {},
            "cursor": { "theme": "Bibata", "size": 32 },
            "shell": { "layout": null }
        });
        assert!(store.seed(Some(&session)));
        assert_eq!(
            store.value(),
            &json!({
                "cursor": { "size": 32, "theme": "Bibata" },
                "input": {
                    "accelProfile": "adaptive",
                    "keyboard": { "layout": "gb", "variant": "intl" },
                    "naturalScroll": true,
                    "pointerAccel": -0.35,
                    "touchpad": {
                        "disableWhileTyping": false,
                        "naturalScroll": false,
                        "scrollFactor": 1,
                        "scrollMethod": "edge",
                        "tapToClick": true
                    }
                },
                "shell": { "layout": "auto" },
                "workspaces": { "enabled": true }
            })
        );
        // Whole numbers as the store keeps them.
        assert!(store.get("input.touchpad.scrollFactor").unwrap().is_u64());
        assert_eq!(store.get("displays"), None);
        // A cursor of the wrong kinds is the defaults'; a kind that is right
        // is taken as it is, whether the compositor takes it or not.
        store.seed(Some(&json!({ "cursor": { "theme": 5, "size": "24" } })));
        assert_eq!(
            store.get("cursor"),
            Some(&json!({ "size": 24, "theme": "Adwaita" }))
        );
        store.seed(Some(&json!({ "cursor": { "theme": " ", "size": 600 } })));
        assert_eq!(
            store.get("cursor"),
            Some(&json!({ "size": 600, "theme": " " }))
        );
        // An answer that is not settings at all leaves the defaults.
        for nothing in [json!([]), json!("settings"), Value::Null, json!({})] {
            store.seed(Some(&nothing));
            assert_eq!(store.value(), &seeded(), "{nothing}");
        }
        assert!(s.names().is_empty());
        assert_eq!(store.changes(), 0);
    }

    #[test]
    fn the_wallpaper_is_seeded_from_the_session_alone() {
        let s = Scratch::new("seed-wallpaper");
        let path = s.0.join("minka-settings.json");
        let mut store = Store::load(&path);
        // Never from the default.
        assert!(store.seed(None));
        assert_eq!(store.get("shell.wallpaper"), None);
        assert_eq!(store.get("shell.layout"), Some(&json!("auto")));
        // Text the session gives, as it gives it.
        let with = json!({ "shell": { "wallpaper": "/w.png", "layout": "duo" } });
        assert!(store.seed(Some(&with)));
        assert_eq!(store.get("shell.wallpaper"), Some(&json!("/w.png")));
        assert_eq!(store.get("shell.layout"), Some(&json!("duo")));
        // "" is text too: no wallpaper, as the session runs it.
        assert!(store.seed(Some(&json!({ "shell": { "wallpaper": "" } }))));
        assert_eq!(store.get("shell.wallpaper"), Some(&json!("")));
        // Not text, or not there: none, and one seeded before goes, while
        // the shell's other key stays.
        for none in [
            json!({ "shell": { "wallpaper": null } }),
            json!({ "shell": { "wallpaper": 5 } }),
            json!({ "shell": {} }),
            json!({}),
        ] {
            assert!(store.seed(Some(&with)));
            assert!(store.seed(Some(&none)), "{none}");
            assert_eq!(store.get("shell.wallpaper"), None, "{none}");
            assert_eq!(store.get("shell.layout"), Some(&json!("auto")), "{none}");
        }
        assert_eq!(store.value(), &seeded());
        // The first change writes a seeded wallpaper with it.
        assert!(store.seed(Some(&with)));
        assert_eq!(store.set("cursor.size", json!(24)), Ok(()));
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            written["shell"],
            json!({ "layout": "duo", "wallpaper": "/w.png" })
        );
        assert_eq!(
            written["input"]["touchpad"]["scrollMethod"],
            json!("twoFinger")
        );
    }

    #[test]
    fn only_a_file_that_is_not_there_or_holds_nothing_is_seeded() {
        let s = Scratch::new("seed-not");
        let session = json!({ "input": { "pointerAccel": 0.7 } });
        // A settings file, even one without the keys.
        let path = s.file(r#"{"cursor": {"size": 24}}"#);
        let mut store = Store::load(&path);
        assert!(!store.seedable());
        assert!(!store.seed(None));
        assert!(!store.seed(Some(&session)));
        assert_eq!(store.value(), &json!({ "cursor": { "size": 24 } }));
        // A file that cannot be used: never seeded, never written.
        let path = s.file("{ not settings");
        let mut store = Store::load(&path);
        assert!(!store.seedable());
        assert!(!store.seed(None));
        assert_eq!(store.value(), &json!({}));
        assert_eq!(read(&path), "{ not settings");
        let mut store = Store::homeless();
        assert!(!store.seed(None));
        assert_eq!(store.value(), &json!({}));
        // A file of nothing is seeded as a missing one.
        let path = s.file(" \n");
        let mut store = Store::load(&path);
        assert_eq!(store.what_was_found(), &Found::Empty);
        assert!(store.seedable());
        assert!(store.seed(Some(&session)));
        assert_eq!(store.get("input.pointerAccel"), Some(&json!(0.7)));
        assert_eq!(read(&path), " \n");
        // A first change that could not be saved is no change: still
        // seedable, so an answer that comes then still seeds.
        let path = s.0.join("no/such/directory/minka-settings.json");
        let mut store = Store::load(&path);
        assert!(store.seed(None));
        assert!(matches!(
            store.set("cursor.size", json!(48)),
            Err(Refused::NotSaved(_))
        ));
        assert_eq!(store.changes(), 0);
        assert!(store.seedable());
        assert!(store.seed(Some(&session)));
        assert_eq!(store.get("input.pointerAccel"), Some(&json!(0.7)));
        // The default seeded, not the 48 that was refused.
        assert_eq!(store.get("cursor.size"), Some(&json!(24)));
        // A store made not to write is seeded, and its changes stay in
        // memory.
        let path = s.0.join("unwritten.json");
        let mut store = Store::load(&path).unwritten();
        assert!(store.seed(None));
        assert_eq!(store.set("cursor.size", json!(48)), Ok(()));
        assert!(!path.exists());
        assert!(!store.seedable());
    }

    #[test]
    fn the_settings_are_ready_once_they_have_input() {
        let s = Scratch::new("ready");
        for (text, ready) in [
            (r#"{"input": {}}"#, true),
            (r#"{"input": null}"#, true),
            (r#"{"input": 0}"#, true),
            (r#"{"shell": {}}"#, false),
            ("{}", false),
            ("{ not settings", false),
            ("[{\"input\": {}}]", false),
        ] {
            assert_eq!(Store::load(s.file(text)).ready(), ready, "{text}");
        }
        assert!(!Store::homeless().ready());
        assert!(!Store::sample_unparseable().ready());
        assert!(Store::sample().ready());
        let mut missing = Store::load(s.0.join("missing.json"));
        assert!(!missing.ready());
        missing.seed(None);
        assert!(missing.ready());
    }
}
