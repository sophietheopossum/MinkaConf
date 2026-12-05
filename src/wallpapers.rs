//! Where the wallpaper page looks for pictures, and what it makes of what it
//! finds: the scan of modules/WallpaperPage.qml (`find -L`, :73-76) and its
//! model (`_buildModel`, :27-62), rule by rule. It lists folders and reads
//! the status of files, as `find` does, and opens no file: a picture is
//! decoded by the tile that shows it (md3e's `image`), on the toolkit's
//! workers. [`scan`] runs on a thread of its own (`pages/wallpaper.rs`).
//!
//! What it does as the QML does:
//! - The three places are `~/Pictures/wallpapers`, `/usr/share/backgrounds`
//!   and `/usr/share/wallpapers` ([`Roots::system`]). One that is not there
//!   is passed over in silence.
//! - The walk is `find -L <places> -maxdepth 5 -type f`: links are followed,
//!   to files and to folders, and a path is the one reached through them; a
//!   link that leads nowhere is not a file; a folder that is one of its own
//!   ancestors is not walked again; a place is depth 0, so `a/b/c/d/e.png`
//!   is the deepest that counts.
//! - A file counts when its name ends in `.jpg`, `.jpeg`, `.png` or `.webp`
//!   in any case (`-iname`); a file called `.png` counts, and hidden files
//!   and folders are walked as any other.
//! - A path with `/images_dark/` anywhere in it is left out: KDE packages
//!   have a dark set of each picture.
//! - Under the third place, a file in `<package>/contents/images/` (or
//!   deeper) belongs to that KDE package: the package is one tile, named
//!   after its folder, showing its file of the largest width times height,
//!   as the name says it (`1920x1080.png`, [`area`]). Next's is
//!   `7680x2160.png`, a 32:9 picture (the plan's CRITIQUE 1, #17: kept, as
//!   the QML has it).
//! - Any other picture is a tile named after its file, less the extension.
//! - The first place's are "~/Pictures/wallpapers", the others' "system &
//!   packages", each sorted by name in the QML's order (`xkb::collation`, the
//!   order of `localeCompare`).
//!
//! What it does that the QML does not:
//! - A path that is not UTF-8 is left out and counted: `shell.wallpaper` is
//!   JSON text, and the QML would have saved a path with U+FFFD in it, where
//!   no picture is.
//! - Folders that cannot be listed are counted, and the page says how many
//!   in the log; the QML sent find's complaints to /dev/null.
//! - Of two files of a package with the same area, the first path in byte
//!   order is shown, and two tiles of one name are in the order of their
//!   paths: the QML took the first that find reached and the JavaScript
//!   engine's order, which can differ from one scan to the next.
//! - The places can be others ([`Roots::fixture`]), for tests and pictures,
//!   and are none until the window sets them ([`Roots::none`]): no test and
//!   no picture reads Sophie's.

use crate::xkb::collation;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The second and third places (WallpaperPage.qml:74).
pub const BACKGROUNDS: &str = "/usr/share/backgrounds";
pub const PACKAGES: &str = "/usr/share/wallpapers";

/// How deep the walk goes: `-maxdepth 5`, a place being depth 0.
pub const DEPTH: usize = 5;

/// The extensions a picture has, in any case (`-iname`, :75-76).
pub const EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// The places a scan looks in, in the QML's order. A place that is `None` is
/// not looked in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roots {
    /// `~/Pictures/wallpapers`: what is found here is the user's.
    pub user: Option<PathBuf>,
    /// `/usr/share/backgrounds`.
    pub backgrounds: Option<PathBuf>,
    /// `/usr/share/wallpapers`, where KDE packages are.
    pub packages: Option<PathBuf>,
}

impl Roots {
    /// No place at all: what the window's state starts with, so a test or a
    /// picture never reads the places of the machine it runs on.
    pub fn none() -> Roots {
        Roots::default()
    }

    /// The QML's three. `home` is `$HOME`; without one, or with an empty
    /// one, there is no first place (the QML would have looked in
    /// "/Pictures/wallpapers").
    pub fn system(home: Option<OsString>) -> Roots {
        Roots {
            user: home
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join("Pictures/wallpapers")),
            backgrounds: Some(PathBuf::from(BACKGROUNDS)),
            packages: Some(PathBuf::from(PACKAGES)),
        }
    }

    /// Three folders of `dir` in place of the three places: `user`,
    /// `backgrounds` and `wallpapers`. For `--wallpapers` and tests.
    pub fn fixture(dir: &Path) -> Roots {
        Roots {
            user: Some(dir.join("user")),
            backgrounds: Some(dir.join("backgrounds")),
            packages: Some(dir.join("wallpapers")),
        }
    }

    /// Whether there is no place to look in.
    pub fn is_none(&self) -> bool {
        self.user.is_none() && self.backgrounds.is_none() && self.packages.is_none()
    }
}

/// A tile: the picture's path, which is what `shell.wallpaper` is set to,
/// and the name the tile shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wallpaper {
    pub path: String,
    pub name: String,
}

/// What a scan found: the two lists of tiles, each in its order, and what
/// it had to leave out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Under the first place.
    pub user: Vec<Wallpaper>,
    /// Under the other two: plain pictures and KDE packages.
    pub system: Vec<Wallpaper>,
    /// Folders under the places that could not be listed.
    pub unreadable: usize,
    /// Pictures whose path is not UTF-8.
    pub not_utf8: usize,
}

/// Which of the three a file was found under.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    User,
    Backgrounds,
    Packages,
}

/// Walks the places and applies the QML's rules. It takes as long as
/// listing the folders does (12.35 ms for the real places the first time
/// on 29/11/2026, slice7/spec/count_roots.py, and about 0.2 ms once they
/// are in the page cache), so it runs off the UI thread.
pub fn scan(roots: &Roots) -> Found {
    let mut found = Found::default();
    // A package's tile so far: its area and the tile, by the package's
    // name, which is one folder of the third place.
    let mut packages: BTreeMap<String, (u64, Wallpaper)> = BTreeMap::new();
    for (root, place) in [
        (&roots.user, Place::User),
        (&roots.backgrounds, Place::Backgrounds),
        (&roots.packages, Place::Packages),
    ] {
        let Some(root) = root else {
            continue;
        };
        let mut walk = Walk::default();
        walk.place(root);
        found.unreadable += walk.unreadable;
        // In the order of their paths (folder by folder, each name by its
        // bytes), so what comes first does not depend on the order the file
        // system lists a folder in.
        walk.files.sort();
        for path in walk.files {
            let Some(text) = path.to_str() else {
                found.not_utf8 += 1;
                continue;
            };
            if text.contains("/images_dark/") {
                continue;
            }
            if place == Place::Packages
                && let Some(package) = package_of(root, &path)
            {
                let area = area(text);
                let tile = Wallpaper {
                    path: text.to_owned(),
                    name: package.clone(),
                };
                match packages.get(&package) {
                    Some((best, _)) if area <= *best => {}
                    _ => {
                        packages.insert(package, (area, tile));
                    }
                }
                continue;
            }
            let tile = Wallpaper {
                path: text.to_owned(),
                name: plain_name(text).to_owned(),
            };
            match place {
                Place::User => found.user.push(tile),
                Place::Backgrounds | Place::Packages => found.system.push(tile),
            }
        }
    }
    found
        .system
        .extend(packages.into_values().map(|(_, tile)| tile));
    for list in [&mut found.user, &mut found.system] {
        list.sort_by_cached_key(|tile| (collation(&tile.name), tile.path.clone()));
    }
    found
}

/// What one place's walk found.
#[derive(Default)]
struct Walk {
    files: Vec<PathBuf>,
    unreadable: usize,
}

impl Walk {
    /// Walks a place. One that is not there, or is not a folder, has
    /// nothing in it; its own name is never a picture's (`user`,
    /// `wallpapers`, `backgrounds`).
    fn place(&mut self, root: &Path) {
        let Ok(meta) = fs::metadata(root) else {
            return;
        };
        if meta.is_dir() {
            self.folder(root, 0, &mut vec![(meta.dev(), meta.ino())]);
        }
    }

    /// Walks the folder at `path`, `depth` below its place, whose ancestors
    /// on the way down, itself included, are `on_the_way` (device and inode,
    /// as find tells a loop).
    fn folder(&mut self, path: &Path, depth: usize, on_the_way: &mut Vec<(u64, u64)>) {
        #[cfg(test)]
        tests::LISTED.with(|n| n.set(n.get() + 1));
        let Ok(entries) = fs::read_dir(path) else {
            self.unreadable += 1;
            return;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                self.unreadable += 1;
                break;
            };
            let path = entry.path();
            // Through a link, as `-L` has it. A link that leads nowhere is
            // neither a file nor a folder.
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                // What is in a folder at depth 5 would be at depth 6.
                let id = (meta.dev(), meta.ino());
                if depth + 1 < DEPTH && !on_the_way.contains(&id) {
                    on_the_way.push(id);
                    self.folder(&path, depth + 1, on_the_way);
                    on_the_way.pop();
                }
            } else if meta.is_file() && is_picture(&entry.file_name()) {
                self.files.push(path);
            }
        }
    }
}

/// Whether a file's name ends in `.` and one of [`EXTENSIONS`], in any case.
pub fn is_picture(name: &OsStr) -> bool {
    let name = name.as_bytes();
    let Some(dot) = name.iter().rposition(|b| *b == b'.') else {
        return false;
    };
    let extension = &name[dot + 1..];
    EXTENSIONS
        .iter()
        .any(|wanted| extension.eq_ignore_ascii_case(wanted.as_bytes()))
}

/// The package a file of the third place belongs to: `<package>` when it is
/// `<package>/contents/images/...` under `root` (the QML's
/// `^/usr/share/wallpapers/([^/]+)/contents/images/`, :39).
fn package_of(root: &Path, path: &Path) -> Option<String> {
    let mut parts = path.strip_prefix(root).ok()?.components();
    let package = parts.next()?.as_os_str().to_str()?.to_owned();
    let contents = parts.next()?.as_os_str() == "contents";
    let images = parts.next()?.as_os_str() == "images";
    (contents && images && parts.next().is_some()).then_some(package)
}

/// JavaScript's `\w`, which without the `u` flag is ASCII.
fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// How many pixels a file of a package says it has: width times height from
/// `(\d{3,5})x(\d{3,5})\.\w+$` on its whole path (:41-42), and 0 when that
/// does not match. As the regex matches: the extension is all word
/// characters, the height is the 3 to 5 digits between a lower-case `x` and
/// it, and the width the last 5 (or 3 or 4, if there are no more) of the
/// digits before the `x`, at least 3 of them. So `wall-1920x1080.jpg` is
/// 1920 by 1080, `123456x100.png` 23456 by 100, and `1920x108000.png`,
/// `12x34.png` and `1920X1080.png` are 0.
pub fn area(path: &str) -> u64 {
    let Some((stem, extension)) = path.rsplit_once('.') else {
        return 0;
    };
    if extension.is_empty() || !extension.bytes().all(word) {
        return 0;
    }
    let b = stem.as_bytes();
    let digits_before = |end: usize| {
        b[..end]
            .iter()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let height = digits_before(b.len());
    let x = b.len() - height;
    if !(3..=5).contains(&height) || x == 0 || b[x - 1] != b'x' {
        return 0;
    }
    let width = digits_before(x - 1).min(5);
    if width < 3 {
        return 0;
    }
    let number = |digits: &str| digits.parse::<u64>().unwrap_or(0);
    number(&stem[x - 1 - width..x - 1]) * number(&stem[x..])
}

/// A plain picture's name: its file's name less a last `.` and the word
/// characters after it (`.replace(/\.\w+$/, "")`, :48). `a.b.png` is `a.b`
/// and `.png` is "".
pub fn plain_name(path: &str) -> &str {
    let file = path.rsplit_once('/').map_or(path, |(_, file)| file);
    match file.rsplit_once('.') {
        Some((name, extension)) if !extension.is_empty() && extension.bytes().all(word) => name,
        _ => file,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::tests::Scratch;
    use std::cell::Cell;
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt, symlink};

    thread_local! {
        /// How many folders this thread has listed.
        pub(crate) static LISTED: Cell<usize> = const { Cell::new(0) };
    }

    /// Makes an empty file at `rel` under `dir`, and the folders on the way:
    /// the walk opens no file, so nothing need be in one.
    pub(crate) fn touch(dir: &Path, rel: &str) {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }

    fn names(list: &[Wallpaper]) -> Vec<&str> {
        list.iter().map(|w| w.name.as_str()).collect()
    }

    /// The paths of a list, less `dir`.
    fn under(dir: &Path, list: &[Wallpaper]) -> Vec<String> {
        let prefix = format!("{}/", dir.display());
        list.iter()
            .map(|w| w.path.strip_prefix(&prefix).unwrap_or(&w.path).to_owned())
            .collect()
    }

    /// Only the first place.
    fn user_only(dir: &Path) -> Roots {
        Roots {
            user: Some(dir.to_owned()),
            ..Roots::none()
        }
    }

    #[test]
    fn the_four_extensions_count_in_any_case_and_nothing_else_does() {
        let s = Scratch::new("walls-extensions");
        for name in [
            "a.jpg",
            "b.JPEG",
            "c.Png",
            "d.webp",
            "e.WebP",
            ".png",
            "f.gif",
            "g.txt",
            "h.jpg.bak",
            "jpg",
            "i.jpgx",
            "j.pn",
        ] {
            touch(&s.0, name);
        }
        let found = scan(&user_only(&s.0));
        let mut paths = under(&s.0, &found.user);
        paths.sort();
        assert_eq!(
            paths,
            [".png", "a.jpg", "b.JPEG", "c.Png", "d.webp", "e.WebP"]
        );
        assert!(found.system.is_empty());
        assert_eq!((found.unreadable, found.not_utf8), (0, 0));
    }

    #[test]
    fn the_walk_goes_five_deep_in_every_place() {
        let s = Scratch::new("walls-depth");
        for place in ["user", "backgrounds", "wallpapers"] {
            touch(&s.0, &format!("{place}/1/2/3/4/five.png"));
            touch(&s.0, &format!("{place}/1/2/3/4/5/six.png"));
            touch(&s.0, &format!("{place}/top.png"));
        }
        let found = scan(&Roots::fixture(&s.0));
        assert_eq!(names(&found.user), ["five", "top"]);
        assert_eq!(names(&found.system), ["five", "five", "top", "top"]);
        assert!(found.system.iter().all(|w| !w.path.contains("six")));
    }

    #[test]
    fn links_are_followed_and_a_loop_is_walked_once() {
        let s = Scratch::new("walls-links");
        let user = s.0.join("user");
        touch(&s.0, "elsewhere/Target.png");
        touch(&s.0, "elsewhere/dir/Inside.png");
        touch(&user, "Plain.png");
        touch(&user, "a/Deep.png");
        symlink("../elsewhere/Target.png", user.join("linked.png")).unwrap();
        symlink("../elsewhere/dir", user.join("linkdir")).unwrap();
        symlink("../nowhere.png", user.join("dangling.png")).unwrap();
        symlink(".", user.join("loop")).unwrap();
        symlink("..", user.join("a/up")).unwrap();
        let found = scan(&user_only(&user));
        let mut paths = under(&user, &found.user);
        paths.sort();
        // Each once, under the path that reaches it.
        assert_eq!(
            paths,
            [
                "Plain.png",
                "a/Deep.png",
                "linkdir/Inside.png",
                "linked.png"
            ]
        );
        // A link to a file is named after the link.
        assert_eq!(names(&found.user), ["Deep", "Inside", "linked", "Plain"]);
    }

    #[test]
    fn dark_sets_are_left_out_in_every_place() {
        let s = Scratch::new("walls-dark");
        touch(&s.0, "user/images_dark/Dark.png");
        touch(&s.0, "user/Light.png");
        touch(&s.0, "backgrounds/x/images_dark/Dark.png");
        touch(&s.0, "wallpapers/Pkg/contents/images_dark/9999x9999.png");
        touch(&s.0, "wallpapers/Pkg/contents/images/100x100.png");
        touch(&s.0, "wallpapers/loose/images_dark/Dark.png");
        let found = scan(&Roots::fixture(&s.0));
        assert_eq!(names(&found.user), ["Light"]);
        assert_eq!(names(&found.system), ["Pkg"]);
        assert!(
            found.system[0]
                .path
                .ends_with("contents/images/100x100.png")
        );
    }

    #[test]
    fn a_kde_package_is_one_tile_of_its_largest_picture() {
        let s = Scratch::new("walls-packages");
        let at = |rel: &str| format!("{}/wallpapers/{rel}", s.0.display());
        for rel in [
            "Next/metadata.json",
            "Next/contents/images/1440x2960.png",
            "Next/contents/images/5120x2880.png",
            "Next/contents/images/7680x2160.png",
            "Flat/contents/images/screenshot.png",
            "Two/contents/images/b.png",
            "Two/contents/images/a.png",
            "Deep/contents/images/1920x1080.png",
            "Deep/contents/images/sub/9999x9999.png",
            "Pkg/x.png",
            "Pkg/contents/y.png",
        ] {
            touch(&s.0, &format!("wallpapers/{rel}"));
        }
        // A picture named by its size is a plain tile in the other places.
        touch(&s.0, "backgrounds/1920x1080.png");
        touch(&s.0, "user/Pkg/contents/images/2000x2000.png");
        let found = scan(&Roots::fixture(&s.0));
        let system: Vec<(&str, &str)> = found
            .system
            .iter()
            .map(|w| (w.name.as_str(), w.path.as_str()))
            .collect();
        let (backgrounds, deep, flat, next, two, x, y) = (
            format!("{}/backgrounds/1920x1080.png", s.0.display()),
            at("Deep/contents/images/sub/9999x9999.png"),
            at("Flat/contents/images/screenshot.png"),
            at("Next/contents/images/7680x2160.png"),
            at("Two/contents/images/a.png"),
            at("Pkg/x.png"),
            at("Pkg/contents/y.png"),
        );
        assert_eq!(
            system,
            [
                ("1920x1080", backgrounds.as_str()),
                ("Deep", deep.as_str()),
                ("Flat", flat.as_str()),
                ("Next", next.as_str()),
                ("Two", two.as_str()),
                ("x", x.as_str()),
                ("y", y.as_str()),
            ]
        );
        assert_eq!(names(&found.user), ["2000x2000"]);
    }

    #[test]
    fn the_area_is_read_as_the_qmls_regex_reads_it() {
        for (path, area_of) in [
            ("/w/Next/contents/images/1920x1080.png", 2_073_600),
            ("wall-1920x1080.jpg", 2_073_600),
            ("12x34.png", 0),
            ("123456x100.png", 2_345_600),
            ("1920x108000.png", 0),
            ("1920X1080.png", 0),
            ("100x200x300.png", 60_000),
            ("99999x99999.webp", 9_999_800_001),
            ("1920x1080", 0),
            ("1920x1080.", 0),
            ("x1080.png", 0),
            ("a1920x1080b.png", 0),
            ("screenshot.png", 0),
        ] {
            assert_eq!(area(path), area_of, "{path}");
        }
    }

    #[test]
    fn a_plain_picture_is_named_after_its_file_less_the_extension() {
        for (path, name) in [
            ("/u/Cachy depths 5K.png", "Cachy depths 5K"),
            ("/u/a.b.png", "a.b"),
            ("/u/.png", ""),
            ("/u/beach.JPG", "beach"),
            ("plain.webp", "plain"),
        ] {
            assert_eq!(plain_name(path), name, "{path}");
        }
    }

    #[test]
    fn the_first_place_is_the_users_and_the_others_are_the_systems() {
        let s = Scratch::new("walls-split");
        touch(&s.0, "user/Mine.png");
        touch(&s.0, "user/sub/Also.png");
        touch(&s.0, "backgrounds/Plain.png");
        touch(&s.0, "wallpapers/loose/Loose.png");
        touch(&s.0, "wallpapers/Pkg/contents/images/1x1.png");
        let found = scan(&Roots::fixture(&s.0));
        assert_eq!(names(&found.user), ["Also", "Mine"]);
        assert_eq!(names(&found.system), ["Loose", "Pkg", "Plain"]);
        let only_system = Roots {
            user: None,
            ..Roots::fixture(&s.0)
        };
        let found = scan(&only_system);
        assert!(found.user.is_empty());
        assert_eq!(found.system.len(), 3);
    }

    #[test]
    fn tiles_are_sorted_as_localecompare_sorts_and_ties_by_path() {
        let s = Scratch::new("walls-sort");
        for rel in [
            "user/Zebra.png",
            "user/sky.png",
            "user/Next.png",
            "user/Mountains.png",
            "user/Flat.png",
            "user/apple.png",
            "user/1920x1080.png",
            "user/b/same.png",
            "user/a/same.jpg",
            "user/c/same.webp",
        ] {
            touch(&s.0, rel);
        }
        let found = scan(&user_only(&s.0.join("user")));
        assert_eq!(
            names(&found.user),
            [
                "1920x1080",
                "apple",
                "Flat",
                "Mountains",
                "Next",
                "same",
                "same",
                "same",
                "sky",
                "Zebra"
            ]
        );
        let same: Vec<&str> = found
            .user
            .iter()
            .filter(|w| w.name == "same")
            .map(|w| w.path.rsplit_once("user/").unwrap().1)
            .collect();
        assert_eq!(same, ["a/same.jpg", "b/same.png", "c/same.webp"]);
        // The key is the one the layouts are sorted by.
        let mut by_key = names(&found.user);
        by_key.sort_by_cached_key(|name| collation(name));
        assert_eq!(by_key, names(&found.user));
    }

    #[test]
    fn a_place_that_is_missing_is_passed_over_and_one_that_cannot_be_read_is_counted() {
        let s = Scratch::new("walls-missing");
        touch(&s.0, "backgrounds/Plain.png");
        touch(&s.0, "backgrounds/shut/Hidden.png");
        touch(&s.0, "backgrounds/open/Seen.png");
        let shut = s.0.join("backgrounds/shut");
        fs::set_permissions(&shut, Permissions::from_mode(0o000)).unwrap();
        // No user folder, no packages folder.
        let found = scan(&Roots::fixture(&s.0));
        fs::set_permissions(&shut, Permissions::from_mode(0o700)).unwrap();
        assert_eq!(names(&found.system), ["Plain", "Seen"]);
        assert!(found.user.is_empty());
        assert_eq!(found.unreadable, 1);
        // Places that do not exist at all.
        let found = scan(&Roots::fixture(&s.0.join("nothing")));
        assert_eq!(found, Found::default());
    }

    #[test]
    fn no_place_lists_no_folder() {
        LISTED.with(|n| n.set(0));
        assert_eq!(scan(&Roots::none()), Found::default());
        assert_eq!(LISTED.with(Cell::get), 0);
        assert!(Roots::none().is_none());
        let s = Scratch::new("walls-listed");
        touch(&s.0, "user/a/b.png");
        scan(&Roots::fixture(&s.0));
        // The first place and its folder: the other two are not there.
        assert_eq!(LISTED.with(Cell::get), 2);
    }

    #[test]
    fn a_path_that_is_not_utf8_is_left_out_and_counted() {
        let s = Scratch::new("walls-not-utf8");
        let odd = OsStr::from_bytes(b"\xff.png");
        fs::write(s.0.join(odd), b"").unwrap();
        fs::create_dir(s.0.join(OsStr::from_bytes(b"dir\xfe"))).unwrap();
        fs::write(s.0.join(OsStr::from_bytes(b"dir\xfe/in.png")), b"").unwrap();
        touch(&s.0, "fine.png");
        let found = scan(&user_only(&s.0));
        assert_eq!(names(&found.user), ["fine"]);
        assert_eq!(found.not_utf8, 2);
    }

    #[test]
    fn the_places_are_the_qmls_or_a_fixtures() {
        assert_eq!(
            Roots::system(Some("/h".into())),
            Roots {
                user: Some("/h/Pictures/wallpapers".into()),
                backgrounds: Some("/usr/share/backgrounds".into()),
                packages: Some("/usr/share/wallpapers".into()),
            }
        );
        for home in [None, Some(OsString::new())] {
            let roots = Roots::system(home);
            assert_eq!(roots.user, None);
            assert!(roots.backgrounds.is_some() && roots.packages.is_some());
            assert!(!roots.is_none());
        }
        assert_eq!(
            Roots::fixture(Path::new("/d")),
            Roots {
                user: Some("/d/user".into()),
                backgrounds: Some("/d/backgrounds".into()),
                packages: Some("/d/wallpapers".into()),
            }
        );
    }

    /// The real places, for a count and a time only: it lists folders and
    /// reads the status of files, opens none and decodes nothing, and says
    /// no name. Run it alone:
    ///
    ///   cargo test -p minkaconf -- --ignored the_real_places_count_and_time
    #[test]
    #[ignore = "reads the machine's wallpaper places: run alone, as the comment says"]
    fn the_real_places_count_and_time() {
        let roots = Roots::system(std::env::var_os("HOME"));
        let mut times = Vec::new();
        let mut found = Found::default();
        for _ in 0..5 {
            let start = std::time::Instant::now();
            found = scan(&roots);
            times.push(start.elapsed());
        }
        println!(
            "the real places: {} user tiles, {} system tiles, {} folders unreadable, {} not UTF-8; \
             scans took {:?} (the first, then with the folders cached)",
            found.user.len(),
            found.system.len(),
            found.unreadable,
            found.not_utf8,
            times
        );
    }
}
