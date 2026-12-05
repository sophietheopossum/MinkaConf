//! The cursor themes the cursor page shows, and the one picture of each
//! cursor it previews: what scripts/xcursor-previews.py did for the QML
//! (CursorPage.qml:33-61), here in Rust and in memory, with no python3, no
//! Pillow and no PNG cache. [`scan`] runs on a thread of its own
//! (`pages/cursor.rs`).
//!
//! What it does as the script does (xcursor-previews.py, by line):
//! - The places are `~/.icons`, `~/.local/share/icons`,
//!   `/usr/local/share/icons` and `/usr/share/icons`, in that order
//!   ([`Dirs::system`], :27-32). One that is not there is passed over.
//! - A folder in a place is a theme when it has a `cursors` folder, links
//!   followed (:80-90). The first place that has a theme of a name is the
//!   one shown: a folder of that name without `cursors` in an earlier place
//!   does not hide it.
//! - Themes and the cursors of each are sorted by name, code point by code
//!   point (`sorted`, :94, :97): "Adwaita", "Breeze_Light",
//!   "breeze_cursors".
//! - A cursor that is a symbolic link is an alias of another and is left
//!   out, and so is what is not a plain file (:98-102).
//! - A cursor is read as the script reads it (:41-77): "Xcur", then the
//!   table of contents at byte 16, whatever the header says its size is;
//!   of the entries that are pictures, the one whose nominal size is nearest
//!   32, the first of them on a tie, which for an animated cursor is its
//!   first frame; its width and height, each from 1 to 1024; its pixels.
//!   Nothing else of the file is looked at: a chunk this does not read can
//!   hold anything. A file that is not that is left out.
//! - A theme with no cursor left is not shown (:113: it printed no line).
//!
//! What it does that the script does not:
//! - It reads the table and the one picture it shows, seeking to it, where
//!   the script read the whole file: 16 + 12 a table entry + 36 + 4 a
//!   pixel bytes of each, where the "wait" cursors are 3.8 and 4.7 MB.
//! - The pixels are premultiplied, as the file stores them, for the toolkit
//!   draws premultiplied pixels ([`Frame`]): byte for byte the file's, its
//!   blue and red swapped, and a colour above its alpha brought down to it.
//!   The script had Pillow undo the premultiplying for its PNG, which Qt
//!   did again to draw it.
//! - A folder or a file that cannot be read, and a name that is not UTF-8,
//!   are counted and passed over; the script stopped at the first folder it
//!   could not list.
//! - With no `$HOME`, or an empty one, the first two places are not looked
//!   in; the script took the home of the user's passwd entry.
//!
//! The compositor reads the same files with the xcursor crate
//! (shojiwm_lib/src/cursor.rs), which reads every picture of a file and
//! refuses a whole file for a flaw in any of them: unfit for a page that
//! shows one picture of each of 129 files, as the QML did. Its tests check
//! that the two pick the same picture of every well-formed file.

use anti_webui::core::images::Bitmap;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What an Xcursor file starts with (xcursor-previews.py:21).
const MAGIC: &[u8; 4] = b"Xcur";
/// A table entry of this type is a picture (:22).
pub const IMAGE: u32 = 0xFFFD_0002;
/// The nominal size whose picture is shown (:25).
pub const WANTED: u32 = 32;
/// The largest width and height a picture may have (:69).
pub const LARGEST: u32 = 1024;
/// The file's header, where the table starts (:48, :52), a table entry, and
/// a picture's header, after which its pixels are (:66, :71).
const HEADER: u64 = 16;
const ENTRY: u64 = 12;
const PICTURE_HEADER: u64 = 36;

/// The four subfolders of a folder `--cursors` names, standing for the four
/// places in their order ([`Dirs::fixture`]).
pub const FIXTURE: [&str; 4] = ["icons", "local", "usr-local", "usr"];

/// The places the themes are looked for in, in order. None at all is what
/// the window's state starts with, so no test and no picture reads the
/// machine's unless it is told to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dirs(Vec<PathBuf>);

impl Dirs {
    pub fn none() -> Dirs {
        Dirs::default()
    }

    /// The script's four. `home` is `$HOME`.
    pub fn system(home: Option<OsString>) -> Dirs {
        let mut dirs = Vec::with_capacity(4);
        if let Some(home) = home.filter(|home| !home.is_empty()) {
            let home = PathBuf::from(home);
            dirs.push(home.join(".icons"));
            dirs.push(home.join(".local/share/icons"));
        }
        dirs.push(PathBuf::from("/usr/local/share/icons"));
        dirs.push(PathBuf::from("/usr/share/icons"));
        Dirs(dirs)
    }

    /// The four subfolders of `dir` ([`FIXTURE`]) in place of the four
    /// places. For `--cursors` and tests.
    pub fn fixture(dir: &Path) -> Dirs {
        Dirs(FIXTURE.iter().map(|name| dir.join(name)).collect())
    }

    pub fn is_none(&self) -> bool {
        self.0.is_empty()
    }

    pub fn list(&self) -> &[PathBuf] {
        &self.0
    }
}

/// The picture of a cursor that is shown: its size, the nominal size the
/// table gives it, and its pixels, RGBA and premultiplied, four bytes each,
/// row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub nominal: u32,
    pub rgba: Vec<u8>,
    /// Whether every pixel's alpha is 255.
    pub opaque: bool,
}

/// The picture as the file holds it: each pixel a 32-bit ARGB number,
/// little-endian, so its bytes are blue, green, red and alpha, with the
/// colours premultiplied by the alpha. The compositor hands these bytes to
/// the GPU as DRM's ARGB8888 (shojiwm_lib backend/tty.rs, `pixels_rgba`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Raw {
    pub width: u32,
    pub height: u32,
    pub nominal: u32,
    pub bgra: Vec<u8>,
}

impl Frame {
    /// The bytes of `raw` in the toolkit's order, red first, each colour no
    /// more than its alpha: one above it is no premultiplied colour, and Qt,
    /// drawing the PNG Pillow made of it (255 once undone), had it at about
    /// the alpha.
    fn of(raw: Raw) -> Frame {
        let Raw {
            width,
            height,
            nominal,
            mut bgra,
        } = raw;
        let mut opaque = true;
        let (pixels, _) = bgra.as_chunks_mut::<4>();
        for pixel in pixels {
            let [b, g, r, a] = *pixel;
            *pixel = [r.min(a), g.min(a), b.min(a), a];
            opaque &= a == 255;
        }
        Frame {
            width,
            height,
            nominal,
            rgba: bgra,
            opaque,
        }
    }
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The picture of the cursor in `file`, which is `len` bytes long, as the
/// script reads it: `None` for what it printed nothing for. An error is a
/// read that failed.
pub(crate) fn read_raw<R: Read + Seek>(file: &mut R, len: u64) -> io::Result<Option<Raw>> {
    if len < HEADER {
        return Ok(None);
    }
    let mut header = [0; HEADER as usize];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut header)?;
    if &header[..4] != MAGIC {
        return Ok(None);
    }
    // The script read every entry and gave up on one past the end, even
    // after a good one (:50-54); none of that is read for a table that does
    // not fit.
    let entries = u64::from(u32_at(&header, 12));
    if HEADER + ENTRY * entries > len {
        return Ok(None);
    }
    let mut table = vec![0; (ENTRY * entries) as usize];
    file.read_exact(&mut table)?;
    // (distance from WANTED, nominal size, position)
    let mut best: Option<(u32, u32, u64)> = None;
    let (entries, _) = table.as_chunks::<{ ENTRY as usize }>();
    for entry in entries {
        if u32_at(entry, 0) != IMAGE {
            continue;
        }
        let nominal = u32_at(entry, 4);
        let distance = nominal.abs_diff(WANTED);
        // Strictly nearer: the first of a size is kept (:60).
        if best.is_none_or(|(nearest, _, _)| distance < nearest) {
            best = Some((distance, nominal, u64::from(u32_at(entry, 8))));
        }
    }
    let Some((_, nominal, at)) = best else {
        return Ok(None);
    };
    // A picture whose header is cut off has no pixels either: the script
    // found too few (:65-73).
    if at + PICTURE_HEADER > len {
        return Ok(None);
    }
    let mut picture = [0; PICTURE_HEADER as usize];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut picture)?;
    let (width, height) = (u32_at(&picture, 16), u32_at(&picture, 20));
    if width == 0 || height == 0 || width > LARGEST || height > LARGEST {
        return Ok(None);
    }
    let size = u64::from(width) * u64::from(height) * 4;
    if at + PICTURE_HEADER + size > len {
        return Ok(None);
    }
    let mut bgra = vec![0; size as usize];
    file.read_exact(&mut bgra)?;
    Ok(Some(Raw {
        width,
        height,
        nominal,
        bgra,
    }))
}

/// The picture [`read_raw`] finds, as the toolkit draws it.
pub fn decode<R: Read + Seek>(file: &mut R, len: u64) -> io::Result<Option<Frame>> {
    Ok(read_raw(file, len)?.map(Frame::of))
}

/// A reader that counts what is read through it.
struct Counted<R> {
    inner: R,
    read: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for Counted<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

/// [`decode`] of the file at `path`, and how many of its bytes were read.
pub fn decode_file(path: &Path) -> (io::Result<Option<Frame>>, u64) {
    let opened = File::open(path).and_then(|file| Ok((file.metadata()?.len(), file)));
    let (len, file) = match opened {
        Ok(opened) => opened,
        Err(e) => return (Err(e), 0),
    };
    let mut counted = Counted {
        inner: file,
        read: 0,
    };
    let frame = decode(&mut counted, len);
    (frame, counted.read)
}

/// A cursor of a theme, with its picture ready to draw.
#[derive(Clone, Debug)]
pub struct Preview {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub bitmap: Arc<Bitmap>,
}

impl Preview {
    fn of(name: String, frame: Frame) -> Preview {
        let Frame {
            width,
            height,
            rgba,
            opaque,
            ..
        } = frame;
        Preview {
            name,
            width,
            height,
            bitmap: Arc::new(Bitmap::from_premultiplied(width, height, rgba, opaque)),
        }
    }
}

/// A theme and its cursors, in order.
#[derive(Clone, Debug)]
pub struct Theme {
    pub name: String,
    pub cursors: Vec<Preview>,
}

/// What a scan found: the themes, in order, and what it left out.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub themes: Vec<Theme>,
    /// Cursors that are symbolic links to others.
    pub aliases: usize,
    /// Files that are no cursor the script would have shown.
    pub not_xcursor: usize,
    /// Places, theme and `cursors` folders and files that could not be
    /// read.
    pub unreadable: usize,
    /// Themes and cursors whose name is not UTF-8.
    pub not_utf8: usize,
    /// The bytes read from cursor files.
    pub bytes_read: u64,
}

/// Looks in `dirs` for the themes and reads a picture of each cursor.
pub fn scan(dirs: &Dirs) -> Found {
    let mut found = Found::default();
    // By name, in byte order, which for UTF-8 is code point order.
    let mut themes: BTreeMap<String, PathBuf> = BTreeMap::new();
    for dir in dirs.list() {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                continue;
            }
            Err(_) => {
                found.unreadable += 1;
                continue;
            }
        };
        for entry in entries {
            let Ok(entry) = entry else {
                found.unreadable += 1;
                continue;
            };
            // Links followed, as `os.path.isdir` follows them. Not
            // `Path::is_dir`, which takes every error for "no": a theme
            // folder that cannot be entered, or a `cursors` that is a loop of
            // links, is counted (slice 9 review, 29/11/2026).
            let cursors = entry.path().join("cursors");
            match fs::metadata(&cursors) {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => continue,
                Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                    continue;
                }
                Err(_) => {
                    found.unreadable += 1;
                    continue;
                }
            }
            match entry.file_name().into_string() {
                Ok(name) => {
                    themes.entry(name).or_insert(cursors);
                }
                Err(_) => found.not_utf8 += 1,
            }
        }
    }
    for (name, dir) in themes {
        let cursors = previews(&dir, &mut found);
        if !cursors.is_empty() {
            found.themes.push(Theme { name, cursors });
        }
    }
    found
}

/// The cursors of the `cursors` folder `dir`, in order.
fn previews(dir: &Path, found: &mut Found) -> Vec<Preview> {
    let Ok(entries) = fs::read_dir(dir) else {
        found.unreadable += 1;
        return Vec::new();
    };
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries {
        // The entry's own type, so a link is seen as one (lstat).
        let typed = entry.and_then(|entry| {
            let kind = entry.file_type()?;
            Ok((entry, kind))
        });
        let Ok((entry, kind)) = typed else {
            found.unreadable += 1;
            continue;
        };
        if kind.is_symlink() {
            found.aliases += 1;
            continue;
        }
        if !kind.is_file() {
            continue;
        }
        match entry.file_name().into_string() {
            Ok(name) => files.push((name, entry.path())),
            Err(_) => found.not_utf8 += 1,
        }
    }
    files.sort();
    let mut cursors = Vec::with_capacity(files.len());
    for (name, path) in files {
        let (frame, read) = decode_file(&path);
        found.bytes_read += read;
        match frame {
            Ok(Some(frame)) => cursors.push(Preview::of(name, frame)),
            Ok(None) => found.not_xcursor += 1,
            Err(_) => found.unreadable += 1,
        }
    }
    cursors
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::tests::Scratch;
    use std::io::Cursor;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::time::{Duration, Instant};

    /// A chunk of a test's Xcursor file.
    #[derive(Clone)]
    pub(crate) struct Chunk {
        /// The table's type and subtype for it.
        pub kind: u32,
        pub nominal: u32,
        /// The chunk's own header: its size, type, nominal size and version.
        pub header: [u32; 4],
        pub width: u32,
        pub height: u32,
        pub hot: (u32, u32),
        /// B, G, R, A of each pixel; fewer than the size says cuts the file
        /// short when the chunk is the last.
        pub bgra: Vec<u8>,
    }

    /// A well-formed picture of `nominal`, `width` by `height`, every pixel
    /// `bgra`.
    pub(crate) fn picture(nominal: u32, width: u32, height: u32, bgra: [u8; 4]) -> Chunk {
        Chunk {
            kind: IMAGE,
            nominal,
            header: [36, IMAGE, nominal, 1],
            width,
            height,
            hot: (0, 0),
            bgra: (0..width * height).flat_map(|_| bgra).collect(),
        }
    }

    /// A comment chunk (type 0xFFFE0001), which is no picture.
    fn comment(text: &str) -> Chunk {
        Chunk {
            kind: 0xFFFE_0001,
            nominal: 1,
            header: [20, 0xFFFE_0001, 1, 1],
            width: text.len() as u32,
            height: 0,
            hot: (0, 0),
            bgra: text.as_bytes().to_vec(),
        }
    }

    /// An Xcursor file of `chunks`, in order, its header 16 long.
    pub(crate) fn xcur(chunks: &[Chunk]) -> Vec<u8> {
        xcur_with(16, chunks)
    }

    /// The same, with `header` for its header's size field (the table still
    /// at 16).
    fn xcur_with(header: u32, chunks: &[Chunk]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        for n in [header, 0x1_0000, chunks.len() as u32] {
            out.extend_from_slice(&n.to_le_bytes());
        }
        let mut at = 16 + 12 * chunks.len() as u32;
        let mut bodies = Vec::new();
        for chunk in chunks {
            for n in [chunk.kind, chunk.nominal, at] {
                out.extend_from_slice(&n.to_le_bytes());
            }
            let mut body = Vec::new();
            if chunk.kind == IMAGE {
                for n in chunk.header {
                    body.extend_from_slice(&n.to_le_bytes());
                }
                for n in [chunk.width, chunk.height, chunk.hot.0, chunk.hot.1, 50] {
                    body.extend_from_slice(&n.to_le_bytes());
                }
            } else {
                for n in chunk.header {
                    body.extend_from_slice(&n.to_le_bytes());
                }
                body.extend_from_slice(&chunk.width.to_le_bytes());
            }
            body.extend_from_slice(&chunk.bgra);
            at += body.len() as u32;
            bodies.push(body);
        }
        for body in bodies {
            out.extend_from_slice(&body);
        }
        out
    }

    fn decoded(bytes: &[u8]) -> Option<Frame> {
        decode(&mut Cursor::new(bytes), bytes.len() as u64).unwrap()
    }

    /// The nominal size and first pixel of the picture picked.
    fn picked(chunks: &[Chunk]) -> Option<(u32, [u8; 4])> {
        decoded(&xcur(chunks)).map(|f| (f.nominal, f.rgba[..4].try_into().unwrap()))
    }

    #[test]
    fn the_picture_nearest_32_is_picked_and_the_first_of_a_size() {
        let px = |n: u8| [n, 0, 0, 255];
        // Frame 0 of the two at 32 (an animated cursor's frames follow
        // each other in the table).
        let all = [
            picture(24, 24, 24, px(1)),
            picture(48, 48, 48, px(2)),
            picture(32, 32, 32, px(3)),
            picture(32, 32, 32, px(4)),
            picture(64, 64, 64, px(5)),
        ];
        assert_eq!(picked(&all), Some((32, [0, 0, 3, 255])));
        // As near on either side: the first in the table.
        let tie = [picture(24, 24, 24, px(1)), picture(40, 40, 40, px(2))];
        assert_eq!(picked(&tie), Some((24, [0, 0, 1, 255])));
        let tie = [picture(40, 40, 40, px(2)), picture(24, 24, 24, px(1))];
        assert_eq!(picked(&tie), Some((40, [0, 0, 2, 255])));
        assert_eq!(picked(&[picture(16, 16, 16, px(6))]).unwrap().0, 16);
        let large = [picture(96, 96, 96, px(1)), picture(64, 64, 64, px(2))];
        assert_eq!(picked(&large).unwrap().0, 64);
        // A comment is no picture, wherever it is.
        let commented = [
            comment("made by hand"),
            picture(32, 8, 8, px(9)),
            comment("x"),
        ];
        assert_eq!(picked(&commented), Some((32, [0, 0, 9, 255])));
        // The largest subtype there is does not overflow.
        let far = [picture(u32::MAX, 4, 4, px(1)), picture(0, 4, 4, px(2))];
        assert_eq!(picked(&far).unwrap().0, 0);
        let far = [picture(u32::MAX, 4, 4, px(1))];
        assert_eq!(picked(&far).unwrap().0, u32::MAX);
    }

    #[test]
    fn the_pixels_are_rgba_and_premultiplied_and_their_size_kept() {
        let mut chunk = picture(32, 3, 2, [10, 20, 30, 255]);
        chunk.bgra[4..8].copy_from_slice(&[1, 2, 3, 4]);
        let frame = decoded(&xcur(&[chunk])).unwrap();
        assert_eq!((frame.width, frame.height, frame.nominal), (3, 2, 32));
        assert_eq!(frame.rgba.len(), 3 * 2 * 4);
        assert_eq!(frame.rgba[..8], [30, 20, 10, 255, 3, 2, 1, 4]);
        assert_eq!(frame.rgba[8..12], [30, 20, 10, 255]);
        assert!(!frame.opaque, "one pixel is not");
        let opaque = decoded(&xcur(&[picture(32, 2, 2, [1, 2, 3, 255])])).unwrap();
        assert!(opaque.opaque);
        let clear = decoded(&xcur(&[picture(32, 2, 2, [0, 0, 0, 0])])).unwrap();
        assert!(!clear.opaque);
    }

    #[test]
    fn a_colour_above_its_alpha_is_brought_down_to_it() {
        let frame = decoded(&xcur(&[picture(32, 1, 1, [200, 10, 250, 128])])).unwrap();
        assert_eq!(frame.rgba, [128, 10, 128, 128]);
        let frame = decoded(&xcur(&[picture(32, 1, 1, [9, 9, 9, 0])])).unwrap();
        assert_eq!(frame.rgba, [0, 0, 0, 0]);
    }

    #[test]
    fn what_the_script_refused_is_refused_and_nothing_panics() {
        let good = xcur(&[picture(32, 2, 2, [1, 2, 3, 255])]);
        assert!(decoded(&good).is_some());
        let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();
        let mut not_xcur = good.clone();
        not_xcur[0] = b'x';
        cases.push(("not Xcur", not_xcur));
        cases.push(("under 16 bytes", good[..15].to_vec()));
        cases.push(("nothing", Vec::new()));
        cases.push(("magic alone", b"Xcur".to_vec()));
        // Two entries said, one there: past the end even after a good one.
        let mut short_table = xcur(&[picture(32, 2, 2, [1, 2, 3, 255])]);
        short_table[12] = 200;
        cases.push(("a table past the end", short_table));
        let mut huge = good.clone();
        huge[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        cases.push(("u32::MAX entries", huge));
        cases.push(("no picture", xcur(&[comment("only this")])));
        cases.push(("no entry", xcur(&[])));
        cases.push(("width 0", xcur(&[picture(32, 0, 2, [0; 4])])));
        cases.push(("height 0", xcur(&[picture(32, 2, 0, [0; 4])])));
        let mut wide = picture(32, 1025, 1, [0; 4]);
        wide.bgra.truncate(16);
        cases.push(("width 1025", xcur(&[wide])));
        let mut tall = picture(32, 1, 1025, [0; 4]);
        tall.bgra.truncate(16);
        cases.push(("height 1025", xcur(&[tall])));
        let mut far = good.clone();
        far[24..28].copy_from_slice(&10_000u32.to_le_bytes());
        cases.push(("a picture past the end", far));
        let mut cut_header = good.clone();
        cut_header.truncate(16 + 12 + 30);
        cases.push(("a picture header cut short", cut_header));
        let mut cut = good.clone();
        cut.pop();
        cases.push(("pixels cut short", cut));
        for (what, bytes) in cases {
            assert_eq!(decoded(&bytes), None, "{what}");
        }
        // 1024 is still a size.
        let side = picture(32, 1024, 1, [0, 0, 0, 255]);
        assert_eq!(decoded(&xcur(&[side])).unwrap().width, 1024);
    }

    #[test]
    fn what_the_xcursor_crate_refuses_is_read_as_the_script_read_it() {
        use xcursor::parser::parse_xcursor;
        let px = [5, 6, 7, 200];
        let mut wrong_size = picture(32, 2, 2, px);
        wrong_size.header[0] = 40;
        let mut wrong_type = picture(32, 2, 2, px);
        wrong_type.header[1] = 7;
        let mut wrong_version = picture(32, 2, 2, px);
        wrong_version.header[3] = 2;
        let mut hot = picture(32, 2, 2, px);
        hot.hot = (9, 9);
        let wanted = [7, 6, 5, 200];
        for (what, bytes) in [
            ("a picture header of 40", xcur(&[wrong_size])),
            ("a picture of another type", xcur(&[wrong_type])),
            ("a picture of version 2", xcur(&[wrong_version])),
            ("a hot spot outside", xcur(&[hot])),
            (
                "a header size of 20",
                xcur_with(20, &[picture(32, 2, 2, px)]),
            ),
        ] {
            // None, or for the header of 20 a table read 4 bytes off, which
            // has no picture in it.
            let theirs = parse_xcursor(&bytes).unwrap_or_default();
            assert!(theirs.is_empty(), "the crate has a picture of {what}");
            let frame = decoded(&bytes).unwrap_or_else(|| panic!("{what}"));
            assert_eq!(frame.rgba[..4], wanted, "{what}");
        }
        // A picture of another size cut short, which is not the one shown.
        let mut cut = picture(48, 4, 4, px);
        cut.bgra.truncate(20);
        let bytes = xcur(&[picture(32, 2, 2, px), cut]);
        assert!(parse_xcursor(&bytes).is_none());
        assert_eq!(decoded(&bytes).unwrap().nominal, 32);
    }

    #[test]
    fn of_a_file_only_its_table_and_the_picture_shown_are_read() {
        let s = Scratch::new("xcur-read");
        // A large picture first, which is not the one shown.
        let bytes = xcur(&[
            picture(64, 256, 256, [1, 1, 1, 255]),
            comment("a"),
            picture(32, 32, 32, [2, 2, 2, 255]),
        ]);
        let path = s.0.join("wait");
        fs::write(&path, &bytes).unwrap();
        let (frame, read) = decode_file(&path);
        assert_eq!(frame.unwrap().unwrap().width, 32);
        assert_eq!(read, 16 + 12 * 3 + 36 + 4 * 32 * 32);
        assert!((bytes.len() as u64) > 256 * 256 * 4);
        // A file that is not there is an error, and nothing was read.
        let (missing, read) = decode_file(&s.0.join("missing"));
        assert_eq!(missing.unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(read, 0);
    }

    /// The xcursor crate, which the compositor reads cursors with, as the
    /// judge of well-formed files: the picture picked here is the first of
    /// the nearest nominal size there, its blue and red swapped and each
    /// colour no more than its alpha.
    #[test]
    fn the_xcursor_crate_picks_the_same_picture_of_a_well_formed_file() {
        use xcursor::parser::parse_xcursor;
        let shade = |n: u8| [n, n.wrapping_mul(3), 255 - n, 200];
        let files: Vec<Vec<Chunk>> = vec![
            vec![picture(32, 32, 32, shade(1))],
            vec![
                picture(24, 24, 24, shade(1)),
                picture(48, 48, 48, shade(2)),
                picture(32, 32, 32, shade(3)),
                picture(32, 32, 32, shade(4)),
            ],
            vec![picture(40, 40, 40, shade(5)), picture(24, 24, 24, shade(6))],
            vec![picture(24, 24, 24, shade(6)), picture(40, 40, 40, shade(5))],
            vec![picture(30, 30, 30, shade(7)), picture(36, 36, 36, shade(8))],
            vec![picture(32, 32, 16, shade(9))],
            vec![comment("c"), picture(64, 64, 64, shade(10))],
            vec![picture(32, 4, 4, [250, 251, 252, 128])],
        ];
        for chunks in files {
            let bytes = xcur(&chunks);
            let ours = decoded(&bytes).unwrap();
            let theirs = parse_xcursor(&bytes).expect("well-formed");
            let nearest = theirs
                .iter()
                .map(|image| image.size.abs_diff(WANTED))
                .min()
                .unwrap();
            let image = theirs
                .iter()
                .find(|image| image.size.abs_diff(WANTED) == nearest)
                .unwrap();
            assert_eq!(
                (ours.width, ours.height, ours.nominal),
                (image.width, image.height, image.size)
            );
            let swapped: Vec<u8> = image
                .pixels_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[2].min(p[3]), p[1].min(p[3]), p[0].min(p[3]), p[3]])
                .collect();
            assert_eq!(ours.rgba, swapped);
        }
    }

    /// What Pillow's "BGRa" raw mode makes of a premultiplied pixel
    /// (xcursor-previews.py:74-77; Pillow 13.0's `unpackBGRa`): nothing for
    /// alpha 0, the colours as they are for 255, and each colour times 255
    /// over the alpha, the fraction dropped, no more than 255, between.
    pub(crate) fn pillow_unpremultiply([r, g, b, a]: [u8; 4]) -> [u8; 4] {
        match a {
            0 => [0, 0, 0, 0],
            255 => [r, g, b, a],
            _ => {
                let undo = |c: u8| (u32::from(c) * 255 / u32::from(a)).min(255) as u8;
                [undo(r), undo(g), undo(b), a]
            }
        }
    }

    #[test]
    fn pillows_unpremultiply_is_modelled() {
        let colour = |c: u8, a: u8| pillow_unpremultiply([c, c, c, a])[0];
        assert_eq!(colour(1, 2), 127);
        assert_eq!(colour(200, 254), 200);
        assert_eq!(colour(255, 128), 255);
        assert_eq!(colour(10, 0), 0);
        assert_eq!(colour(77, 255), 77);
        assert_eq!(pillow_unpremultiply([10, 20, 30, 0]), [0, 0, 0, 0]);
    }

    #[test]
    fn the_places_are_the_scripts_four_in_its_order() {
        let home = |h: &str| Some(OsString::from(h));
        assert_eq!(
            Dirs::system(home("/home/u")).list(),
            [
                PathBuf::from("/home/u/.icons"),
                PathBuf::from("/home/u/.local/share/icons"),
                PathBuf::from("/usr/local/share/icons"),
                PathBuf::from("/usr/share/icons"),
            ]
        );
        for none in [None, home("")] {
            assert_eq!(
                Dirs::system(none).list(),
                [
                    PathBuf::from("/usr/local/share/icons"),
                    PathBuf::from("/usr/share/icons")
                ]
            );
        }
        assert!(Dirs::none().is_none());
        assert!(Dirs::none().list().is_empty());
        let dir = Path::new("/f");
        assert_eq!(
            Dirs::fixture(dir).list(),
            ["icons", "local", "usr-local", "usr"].map(|name| dir.join(name))
        );
        assert!(!Dirs::fixture(dir).is_none());
    }

    /// Writes a cursor of one colour at 32 to `dir/name`.
    pub(crate) fn cursor(dir: &Path, name: &str, bgra: [u8; 4]) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), xcur(&[picture(32, 32, 32, bgra)])).unwrap();
    }

    fn names(found: &Found) -> Vec<(String, Vec<String>)> {
        found
            .themes
            .iter()
            .map(|t| {
                (
                    t.name.clone(),
                    t.cursors.iter().map(|c| c.name.clone()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn themes_are_found_as_the_script_found_them() {
        let s = Scratch::new("xcur-find");
        let root = s.0.join("fx");
        let [icons, local, _, usr] = FIXTURE.map(|name| root.join(name));
        let px = [1, 2, 3, 255];
        // In two places: the first's.
        cursor(&icons.join("T/cursors"), "first", px);
        cursor(&usr.join("T/cursors"), "second", px);
        // An earlier U without cursors/ does not hide a later one with it.
        fs::create_dir_all(icons.join("U")).unwrap();
        cursor(&usr.join("U/cursors"), "u", px);
        // A theme folder that is a link, and a cursors/ that is one.
        cursor(&s.0.join("elsewhere/cursors"), "linked", px);
        fs::create_dir_all(&local).unwrap();
        symlink(s.0.join("elsewhere"), local.join("Linked")).unwrap();
        fs::create_dir_all(local.join("LinkedCursors")).unwrap();
        symlink(
            s.0.join("elsewhere/cursors"),
            local.join("LinkedCursors/cursors"),
        )
        .unwrap();
        // A file named like a theme, and one with a file for cursors.
        fs::write(usr.join("File"), "x").unwrap();
        fs::create_dir_all(usr.join("Flat")).unwrap();
        fs::write(usr.join("Flat/cursors"), "x").unwrap();
        // Code point order, and the cursors in order with what is left out.
        let order = usr.join("breeze_cursors/cursors");
        for name in ["wait", "Arrow", "arrow", "Ärger", "_x", "1"] {
            cursor(&order, name, px);
        }
        cursor(&usr.join("Breeze_Light/cursors"), "a", px);
        cursor(&usr.join("Adwaita/cursors"), "a", px);
        symlink("arrow", order.join("left_ptr")).unwrap();
        symlink(order.join("wait"), order.join("watch")).unwrap();
        symlink("nowhere", order.join("dangling")).unwrap();
        fs::create_dir(order.join("subdir")).unwrap();
        // Where the path is short enough for a socket's address.
        let _socket = std::os::unix::net::UnixListener::bind(icons.join("T/cursors/s")).unwrap();
        fs::write(order.join("notes.txt"), "not a cursor").unwrap();
        // A theme of nothing but what is not a cursor.
        fs::create_dir_all(usr.join("Empty/cursors")).unwrap();
        fs::write(usr.join("Empty/cursors/broken"), b"Xcur and garbage").unwrap();
        let found = scan(&Dirs::fixture(&root));
        let one = |n: &str| vec![n.to_owned()];
        assert_eq!(
            names(&found),
            [
                ("Adwaita".to_owned(), one("a")),
                ("Breeze_Light".to_owned(), one("a")),
                ("Linked".to_owned(), one("linked")),
                ("LinkedCursors".to_owned(), one("linked")),
                ("T".to_owned(), one("first")),
                ("U".to_owned(), one("u")),
                (
                    "breeze_cursors".to_owned(),
                    ["1", "Arrow", "_x", "arrow", "wait", "Ärger"]
                        .map(str::to_owned)
                        .to_vec()
                ),
            ]
        );
        assert_eq!(found.aliases, 3);
        assert_eq!(found.not_xcursor, 2, "notes.txt and broken");
        assert_eq!((found.unreadable, found.not_utf8), (0, 0));
        // Each read is the table and one picture of 32 by 32.
        let cursors: u64 = found.themes.iter().map(|t| t.cursors.len() as u64).sum();
        assert_eq!(cursors, 12);
        // notes.txt is shorter than a header, so none of it is read, and of
        // "broken" only its header, whose table would not fit.
        assert_eq!(found.bytes_read, cursors * (16 + 12 + 36 + 4096) + 16);
        let preview = &found.themes[0].cursors[0];
        assert_eq!((preview.width, preview.height), (32, 32));
        assert_eq!((preview.bitmap.width(), preview.bitmap.height()), (32, 32));
        assert!(preview.bitmap.is_opaque());
    }

    #[test]
    fn what_cannot_be_read_is_counted_and_the_rest_found() {
        let s = Scratch::new("xcur-unreadable");
        let root = s.0.join("fx");
        let [icons, local, _, usr] = FIXTURE.map(|name| root.join(name));
        let px = [1, 2, 3, 255];
        cursor(&usr.join("Good/cursors"), "a", px);
        // A place that cannot be listed.
        fs::create_dir_all(&icons).unwrap();
        cursor(&icons.join("Hidden/cursors"), "a", px);
        fs::set_permissions(&icons, fs::Permissions::from_mode(0o000)).unwrap();
        // A cursors/ folder that cannot be listed, and a file that cannot be
        // read beside one that can.
        cursor(&local.join("Shut/cursors"), "a", px);
        fs::set_permissions(
            local.join("Shut/cursors"),
            fs::Permissions::from_mode(0o100),
        )
        .unwrap();
        cursor(&local.join("Half/cursors"), "open", px);
        cursor(&local.join("Half/cursors"), "shut", px);
        fs::set_permissions(
            local.join("Half/cursors/shut"),
            fs::Permissions::from_mode(0o000),
        )
        .unwrap();
        // A theme folder that cannot be entered, so whether it has a
        // cursors/ cannot be told (EACCES), and a cursors/ that is a link to
        // itself (ELOOP). A theme of the first's name in a later place is
        // still found.
        cursor(&local.join("Locked/cursors"), "a", px);
        fs::set_permissions(local.join("Locked"), fs::Permissions::from_mode(0o600)).unwrap();
        cursor(&usr.join("Locked/cursors"), "later", px);
        fs::create_dir_all(local.join("Loop")).unwrap();
        symlink("cursors", local.join("Loop/cursors")).unwrap();
        // Names that are not UTF-8: a theme and a cursor.
        let bad = OsString::from_vec(vec![b'b', 0xff]);
        cursor(&usr.join(&bad).join("cursors"), "a", px);
        // A name that is UTF-8, and looks like one that was not.
        cursor(&usr.join("Good/cursors"), "b\u{fffd}", px);
        fs::write(
            usr.join("Good/cursors").join(&bad),
            xcur(&[picture(32, 1, 1, px)]),
        )
        .unwrap();
        let found = scan(&Dirs::fixture(&root));
        for dir in [&icons, &local.join("Shut/cursors"), &local.join("Locked")] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!(
            names(&found),
            [
                (
                    "Good".to_owned(),
                    vec!["a".to_owned(), "b\u{fffd}".to_owned()]
                ),
                ("Half".to_owned(), vec!["open".to_owned()]),
                ("Locked".to_owned(), vec!["later".to_owned()]),
            ]
        );
        assert_eq!(
            found.unreadable, 5,
            "icons, Shut's cursors, Half's shut, Locked and Loop's cursors"
        );
        assert_eq!(found.not_utf8, 2);
    }

    #[test]
    fn no_place_finds_nothing() {
        let found = scan(&Dirs::none());
        assert!(found.themes.is_empty());
        let s = Scratch::new("xcur-nothing");
        let found = scan(&Dirs::fixture(&s.0.join("missing")));
        assert!(found.themes.is_empty());
        assert_eq!(found.unreadable, 0, "a place that is not there is no error");
        // A place that is a file is not one either.
        fs::write(s.0.join("file"), "x").unwrap();
        let found = scan(&Dirs(vec![s.0.join("file")]));
        assert_eq!((found.themes.len(), found.unreadable), (0, 0));
    }

    /// The real places, read only: how many themes, cursors and aliases,
    /// what was left out, the pictures' sizes, how many colours were above
    /// their alpha, how much was read against the files' size, and the
    /// median of five scans. Run it alone, in the release-fast profile:
    ///
    ///   cargo test -p minkaconf --profile release-fast -- --ignored \
    ///       --nocapture xcursor::tests::the_real_places
    #[test]
    #[ignore = "reads the machine's cursor themes: run alone, as the comment says"]
    fn the_real_places() {
        let dirs = Dirs::system(std::env::var_os("HOME"));
        let mut times = Vec::new();
        let mut found = Found::default();
        for _ in 0..5 {
            let start = Instant::now();
            found = scan(&dirs);
            times.push(start.elapsed());
        }
        let mut sorted = times.clone();
        sorted.sort();
        let cursors: usize = found.themes.iter().map(|t| t.cursors.len()).sum();
        println!(
            "places {:?}\nthemes {} ({:?}), cursors {cursors}, aliases {}, not xcursor {}, \
             unreadable {}, not utf-8 {}",
            dirs.list(),
            found.themes.len(),
            found
                .themes
                .iter()
                .map(|t| (&t.name, t.cursors.len()))
                .collect::<Vec<_>>(),
            found.aliases,
            found.not_xcursor,
            found.unreadable,
            found.not_utf8
        );
        println!("scan: median {:?} of {times:?}", sorted[sorted.len() / 2]);
        // What was read against the files' size, and the pictures picked.
        let mut size = 0u64;
        let mut sizes: BTreeMap<(u32, u32, u32), usize> = BTreeMap::new();
        let mut above = 0usize;
        let mut decode_time = Duration::ZERO;
        for theme in &found.themes {
            let dir = dirs
                .list()
                .iter()
                .map(|d| d.join(&theme.name).join("cursors"))
                .find(|d| d.is_dir())
                .unwrap();
            for preview in &theme.cursors {
                let path = dir.join(&preview.name);
                size += fs::metadata(&path).unwrap().len();
                let mut file = File::open(&path).unwrap();
                let len = file.metadata().unwrap().len();
                let start = Instant::now();
                let raw = read_raw(&mut file, len).unwrap().unwrap();
                decode_time += start.elapsed();
                *sizes
                    .entry((raw.nominal, raw.width, raw.height))
                    .or_default() += 1;
                above += raw
                    .bgra
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| p[..3].iter().filter(|c| **c > p[3]).count())
                    .sum::<usize>();
            }
        }
        println!(
            "read {} bytes of {size} ({:.2}%)",
            found.bytes_read,
            found.bytes_read as f64 * 100.0 / size as f64
        );
        println!("(nominal, width, height): cursors {sizes:?}");
        println!("colours above their alpha: {above}");
        println!("reading the {cursors} pictures again, alone: {decode_time:?}");
        // The same files both ways, each from opening the file: this reader,
        // and the xcursor crate as the compositor uses it, which is given a
        // whole file and parses every picture in it.
        let (mut ours, mut theirs) = (Duration::ZERO, Duration::ZERO);
        let (mut whole, mut refused) = (0u64, 0usize);
        for theme in &found.themes {
            let dir = dirs
                .list()
                .iter()
                .map(|d| d.join(&theme.name).join("cursors"))
                .find(|d| d.is_dir())
                .unwrap();
            for preview in &theme.cursors {
                let path = dir.join(&preview.name);
                let start = Instant::now();
                let (frame, _) = decode_file(&path);
                ours += start.elapsed();
                assert!(frame.unwrap().is_some());
                let start = Instant::now();
                let bytes = fs::read(&path).unwrap();
                let parsed = xcursor::parser::parse_xcursor(&bytes);
                theirs += start.elapsed();
                whole += bytes.len() as u64;
                refused += usize::from(parsed.is_none_or(|images| images.is_empty()));
            }
        }
        println!(
            "each of the {cursors} files from its opening: this reader {ours:?}; the xcursor \
             crate {theirs:?}, {whole} bytes read, {refused} refused"
        );
        assert!(!found.themes.is_empty());
    }

    /// Against the script's PNGs: the list of (theme, cursor) of its one run
    /// is ours, in order, and each PNG is our picture with Pillow's
    /// unpremultiply, pixel for pixel. `MINKACONF_HELPER_LINES` names the
    /// lines it printed (theme, cursor and PNG, tab-separated). Run it alone:
    ///
    ///   MINKACONF_HELPER_LINES=<lines.tsv> cargo test -p minkaconf \
    ///       --profile release-fast -- --ignored --nocapture \
    ///       xcursor::tests::the_scripts_pictures
    #[test]
    #[ignore = "needs the script's lines in MINKACONF_HELPER_LINES: run alone"]
    fn the_scripts_pictures() {
        let lines = std::env::var_os("MINKACONF_HELPER_LINES").expect("MINKACONF_HELPER_LINES");
        let text = fs::read_to_string(lines).unwrap();
        let dirs = Dirs::system(std::env::var_os("HOME"));
        let found = scan(&dirs);
        let ours: Vec<(String, String)> = found
            .themes
            .iter()
            .flat_map(|t| t.cursors.iter().map(|c| (t.name.clone(), c.name.clone())))
            .collect();
        let theirs: Vec<(String, String, PathBuf)> = text
            .lines()
            .map(|line| {
                let parts: Vec<&str> = line.split('\t').collect();
                assert_eq!(parts.len(), 3, "{line}");
                (parts[0].into(), parts[1].into(), parts[2].into())
            })
            .collect();
        let listed: Vec<(String, String)> = theirs
            .iter()
            .map(|(t, c, _)| (t.clone(), c.clone()))
            .collect();
        assert_eq!(ours, listed);
        let (mut pixels, mut wrong) = (0usize, 0usize);
        for (theme, name, file) in &theirs {
            let dir = dirs
                .list()
                .iter()
                .map(|d| d.join(theme).join("cursors"))
                .find(|d| d.is_dir())
                .unwrap();
            let frame = decode_file(&dir.join(name)).0.unwrap().unwrap();
            let decoder = png::Decoder::new(io::BufReader::new(File::open(file).unwrap()));
            let mut reader = decoder.read_info().unwrap();
            let mut buf = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut buf).unwrap();
            assert_eq!(info.color_type, png::ColorType::Rgba, "{file:?}");
            assert_eq!(info.bit_depth, png::BitDepth::Eight, "{file:?}");
            assert_eq!(
                (info.width, info.height),
                (frame.width, frame.height),
                "{file:?}"
            );
            let straight: Vec<u8> = frame
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| pillow_unpremultiply(*p))
                .collect();
            let drawn = &buf[..straight.len()];
            pixels += straight.len() / 4;
            wrong += straight
                .as_chunks::<4>()
                .0
                .iter()
                .zip(drawn.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count();
        }
        println!(
            "{} lines, {pixels} pixels compared, {wrong} differ",
            theirs.len()
        );
        assert_eq!(wrong, 0);
    }
}
