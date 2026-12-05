//! The keyboard layouts and their variants that the input page offers, read
//! from the X keyboard configuration's list as the QML read them
//! (InputPage.qml:25-72): `/usr/share/X11/xkb/rules/evdev.lst`, which
//! xkeyboard-config installs.
//!
//! The list is in sections, each opened by a line `! <name>`. An entry is an
//! indented line: a code, spaces, and what it is. Of the sections only
//! `! layout` and `! variant` are read. A variant's description starts with
//! the code of its layout and ": " (`  digits  ara: Arabic (Eastern Arabic
//! numerals)`). Every option is labelled as the QML labels it,
//! `<description>  —  <code>`, and each list is in the order of the QML's
//! `localeCompare` ([`collation`]).
//!
//! What it does that the QML does not: the list is read when the page is
//! built, so the dropdowns have their labels from the first frame. The QML
//! read it through `sed` in a process of its own, and until that ended its
//! layout dropdown said the bare code and had nothing to open.

use serde_json::Value;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

/// Where the list is.
pub const EVDEV_LST: &str = "/usr/share/X11/xkb/rules/evdev.lst";

/// The variant a layout has when none is named: the first option of every
/// variant dropdown, and what picking a layout sets the variant to
/// (InputPage.qml:19-23, :171-176).
pub const DEFAULT_VARIANT: &str = "";

/// What the variant dropdown calls [`DEFAULT_VARIANT`] (InputPage.qml:20).
const DEFAULT_LABEL: &str = "default";

/// An option's label, as the QML writes it (InputPage.qml:38, :45): the
/// description, two spaces, an em dash, two spaces and the code.
pub fn label(code: &str, description: &str) -> String {
    format!("{description}  —  {code}")
}

/// The layouts and the variants of each, labelled and in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Xkb {
    /// Each layout's code and label.
    layouts: Vec<(String, String)>,
    /// Each variant's code and label, under its layout's code.
    variants: BTreeMap<String, Vec<(String, String)>>,
}

impl Xkb {
    /// The layouts and variants given, each a code and a description, and
    /// each variant under the code of its layout: labelled, and sorted as
    /// the QML sorts them.
    pub fn new<'a>(
        layouts: impl IntoIterator<Item = (&'a str, &'a str)>,
        variants: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Xkb {
        let mut xkb = Xkb {
            layouts: layouts
                .into_iter()
                .map(|(code, description)| (code.to_owned(), label(code, description)))
                .collect(),
            variants: BTreeMap::new(),
        };
        for (layout, code, description) in variants {
            xkb.variants
                .entry(layout.to_owned())
                .or_default()
                .push((code.to_owned(), label(code, description)));
        }
        sort(&mut xkb.layouts);
        xkb.variants.values_mut().for_each(|list| sort(list));
        xkb
    }

    /// The layouts and variants of a list in evdev.lst's form, by the QML's
    /// rules (InputPage.qml:25-50). A line that starts with `!` opens the
    /// section it names, trimmed. In `! layout` and `! variant` an entry is
    /// a line that starts with blank space and has a code and a description
    /// after it, the description trimmed; any other line there is not one.
    /// A variant whose description does not start with a code of letters,
    /// digits, `_` and `-` and then ": " is left out.
    pub fn parse(text: &str) -> Xkb {
        let mut layouts = Vec::new();
        let mut variants = Vec::new();
        let mut section = "";
        for line in text.split('\n') {
            if line.starts_with('!') {
                section = line.trim();
                continue;
            }
            let Some((code, description)) = entry(line) else {
                continue;
            };
            match section {
                "! layout" => layouts.push((code, description)),
                "! variant" => {
                    if let Some((layout, description)) = description.split_once(": ")
                        && !layout.is_empty()
                        && layout
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    {
                        variants.push((layout, code, description));
                    }
                }
                _ => {}
            }
        }
        Xkb::new(layouts, variants)
    }

    /// The list in the file at `path`. A file that cannot be read gives no
    /// layouts and no variants, and says so in the log once: the layout
    /// dropdown then says the layout's code and has nothing to open, as the
    /// QML's did.
    pub fn read(path: &Path) -> Xkb {
        match std::fs::read(path) {
            Ok(bytes) => Xkb::parse(&String::from_utf8_lossy(&bytes)),
            Err(e) => {
                minka_note::note!(
                    "minkaconf: no keyboard layouts to offer: {} cannot be read: {e}",
                    path.display()
                );
                Xkb::default()
            }
        }
    }

    /// The options of the layout dropdown: each layout's code and label.
    pub fn layouts(&self) -> Vec<(Value, String)> {
        self.layouts
            .iter()
            .map(|(code, label)| (Value::from(code.as_str()), label.clone()))
            .collect()
    }

    /// The options of the variant dropdown while the layout is `layout`:
    /// "default" first, then that layout's variants (InputPage.qml:19-23).
    /// A layout with no variants, one that is not in the list and a value
    /// that is not text give "default" alone.
    pub fn variant_options(&self, layout: &Value) -> Vec<(Value, String)> {
        let theirs = layout
            .as_str()
            .and_then(|code| self.variants.get(code))
            .into_iter()
            .flatten()
            .map(|(code, label)| (Value::from(code.as_str()), label.clone()));
        std::iter::once((Value::from(DEFAULT_VARIANT), DEFAULT_LABEL.to_owned()))
            .chain(theirs)
            .collect()
    }
}

/// An entry of the list: a line that starts with blank space, its first
/// word, and the rest of it trimmed, which is not empty. As the QML's
/// `/^\s+(\S+)\s+(.*\S)\s*$/` (InputPage.qml:34).
fn entry(line: &str) -> Option<(&str, &str)> {
    if !line.starts_with(char::is_whitespace) {
        return None;
    }
    let (code, rest) = line.trim_start().split_once(char::is_whitespace)?;
    let description = rest.trim();
    (!description.is_empty()).then_some((code, description))
}

/// The system's list, read once on this thread, when it is first asked for.
pub fn system() -> Rc<Xkb> {
    thread_local! {
        static SYSTEM: OnceCell<Rc<Xkb>> = const { OnceCell::new() };
    }
    SYSTEM.with(|system| {
        system
            .get_or_init(|| Rc::new(Xkb::read(Path::new(EVDEV_LST))))
            .clone()
    })
}

/// Puts options in the order of their labels.
fn sort(options: &mut [(String, String)]) {
    options.sort_by_cached_key(|(_, label)| collation(label));
}

/// What a label is sorted by: the order of the QML's `a.label.localeCompare
/// (b.label)` (InputPage.qml:48-50).
///
/// Qt's `localeCompare` is `QString::localeAwareCompare`, which goes through
/// ICU when Qt is built with it, as it is here (qt6-base depends on icu),
/// and in the en_GB locale that is the Unicode Collation Algorithm's order:
/// punctuation and spaces count, before digits and letters, and letters
/// compare with no regard to their case first. It is not the order of the
/// bytes: "Arabic (AZERTY, Eastern Arabic numerals)" comes before "Arabic
/// (AZERTY)", for `,` sorts before `)`.
///
/// This is that order for the characters evdev.lst has (xkeyboard-config
/// 2.49, 28/11/2026): letters, digits, the space, `_ - ‑ — , . ' ( ) /` and
/// `Ū`. It agreed with Perl's Unicode::Collate (UCA 13.0, punctuation not
/// ignorable, three levels) on every list of that file, the 99 layouts and
/// the variants of each of 83; Qt itself was not run to compare. A
/// character outside the table goes after the letters, by its code point,
/// so the order stays whole however the list changes. Three levels: the
/// characters themselves first, then the accent of `Ū`, then the case of
/// letters, lower before upper.
///
/// The wallpaper page sorts its tiles by their names with it too
/// (`wallpapers::scan`), as the QML sorts them with `localeCompare`
/// (WallpaperPage.qml:57-59).
pub(crate) fn collation(label: &str) -> (Vec<u32>, Vec<u8>, Vec<u8>) {
    let mut primary = Vec::with_capacity(label.len());
    let mut secondary = Vec::with_capacity(label.len());
    let mut tertiary = Vec::with_capacity(label.len());
    for c in label.chars() {
        let (p, s, t) = weights(c);
        primary.push(p);
        secondary.push(s);
        tertiary.push(t);
    }
    (primary, secondary, tertiary)
}

/// The punctuation of the labels, in the order the collation gives it.
const PUNCTUATION: [char; 11] = [
    ' ', '_', '-', '\u{2011}', '\u{2014}', ',', '.', '\'', '(', ')', '/',
];
/// Where the digits and the letters start among the first weights.
const DIGITS: u32 = 20;
const LETTERS: u32 = 40;
/// Where every other character starts: after the letters.
const OTHERS: u32 = 1000;

/// A character's three weights.
fn weights(c: char) -> (u32, u8, u8) {
    if let Some(at) = PUNCTUATION.iter().position(|p| *p == c) {
        return (1 + at as u32, 0, 0);
    }
    if c.is_ascii_digit() {
        return (DIGITS + (c as u32 - '0' as u32), 0, 0);
    }
    // `Ū` and `ū` are `u` with a macron.
    let (letter, accent) = match c {
        '\u{16a}' => ('U', 1),
        '\u{16b}' => ('u', 1),
        other => (other, 0),
    };
    if letter.is_ascii_alphabetic() {
        let lower = letter.to_ascii_lowercase();
        return (
            LETTERS + (lower as u32 - 'a' as u32),
            accent,
            u8::from(letter.is_ascii_uppercase()),
        );
    }
    (OTHERS + c as u32, 0, 0)
}

/// Whether the collation's table has `c`, so it is sorted as the QML sorts
/// it and not only after the letters.
#[cfg(test)]
fn known(c: char) -> bool {
    weights(c).0 < OTHERS
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Lines of evdev.lst as they are (xkeyboard-config 2.49-1, 28/11/2026),
    /// by their line numbers there: 192, 209, 221-222 and 287 of `! layout`;
    /// 297-303, 375-383, 389-393, 414-423, 485-486 and 633 of `! variant`.
    const EXCERPT: &str = "\
! model
  pc86            Generic 86-key PC
  yahoo           Yahoo! Internet

! layout
  ara             Arabic
  cz              Czech
  gb              English (UK)
  us              English (US)
  af              Dari
  custom          A user-defined custom Layout

! variant
  digits          ara: Arabic (Eastern Arabic numerals)
  azerty          ara: Arabic (AZERTY)
  azerty_digits   ara: Arabic (AZERTY, Eastern Arabic numerals)
  buckwalter      ara: Arabic (Buckwalter)
  olpc            ara: Arabic (OLPC)
  mac             ara: Arabic (Macintosh)
  mac-phonetic    ara: Arabic (Macintosh, phonetic)
  bksl            cz: Czech (extra backslash)
  qwerty          cz: Czech (QWERTY)
  qwerty_bksl     cz: Czech (QWERTY, extra backslash)
  winkeys         cz: Czech (QWERTZ, Windows)
  winkeys-qwerty  cz: Czech (QWERTY, Windows)
  qwerty-mac      cz: Czech (QWERTY, Macintosh)
  ucw             cz: Czech (UCW, only accented letters)
  dvorak-ucw      cz: Czech (US, Dvorak, UCW support)
  rus             cz: Russian (Czechia, phonetic)
  ps              af: Pashto
  uz              af: Uzbek (Afghanistan)
  fa-olpc         af: Dari (Afghanistan, OLPC)
  ps-olpc         af: Pashto (Afghanistan, OLPC)
  uz-olpc         af: Uzbek (Afghanistan, OLPC)
  extd            gb: English (UK, extended, Windows)
  intl            gb: English (UK, intl., with dead keys)
  dvorak          gb: English (UK, Dvorak)
  dvorakukp       gb: English (UK, Dvorak, with UK punctuation)
  mac             gb: English (UK, Macintosh)
  mac_intl        gb: English (UK, Macintosh, intl.)
  colemak         gb: English (UK, Colemak)
  colemak_dh      gb: English (UK, Colemak-DH)
  gla             gb: Scottish Gaelic
  pl              gb: Polish (British keyboard)
  ergol           fr: French (Ergo\u{2011}L)
  ergol_iso       fr: French (Ergo\u{2011}L, ISO variant)
  apostrophe      lv: Latvian (apostrophe)
  fkey            lv: Latvian (F)
  ergonomic       lv: Latvian (ergonomic, \u{16a}GJRMV)

! option
  grp             Switching to another layout
  grp:switch      Right Alt (while pressed)
";

    /// The labels of a list of options, with the code each ends in taken
    /// off.
    fn descriptions(options: &[(Value, String)]) -> Vec<String> {
        options
            .iter()
            .map(|(code, label)| {
                let tail = format!("  —  {}", code.as_str().unwrap());
                label.strip_suffix(&tail).unwrap_or(label).to_owned()
            })
            .collect()
    }

    #[test]
    fn a_label_is_the_description_an_em_dash_and_the_code() {
        assert_eq!(label("al", "Albanian"), "Albanian  —  al");
        let digits = label("digits", "Arabic (Eastern Arabic numerals)");
        assert_eq!(digits, "Arabic (Eastern Arabic numerals)  —  digits");
        // Two spaces, U+2014 and two spaces, as InputPage.qml:38 has them.
        assert!(digits.contains("  \u{2014}  "));
        assert_eq!(
            label("x", "y").as_bytes(),
            [b'y', b' ', b' ', 0xe2, 0x80, 0x94, b' ', b' ', b'x']
        );
    }

    #[test]
    fn only_layouts_and_variants_are_read_by_the_qmls_rules() {
        let xkb = Xkb::parse(
            "! model\n  pc86   Generic 86-key PC\n\
             ! layout  \n  us     English (US)  \n\tgb\tEnglish (UK)\nde     German\n  empty\n  blank   \n\
             ! variant\n  intl   us: English (US, intl.)\n  odd    no colon here\n  spaced us : x\n  \
             two    a:b: c\n  ok_-   gb-x_1: Something\n\
             ! option\n  grp    us: not a variant\n",
        );
        // A header with trailing spaces opens its section, as the QML's
        // `trim` has it; a line with no blank space before its code is no
        // entry, nor is one with a code and no description.
        assert_eq!(
            xkb.layouts(),
            [
                (json!("gb"), "English (UK)  —  gb".to_owned()),
                (json!("us"), "English (US)  —  us".to_owned()),
            ]
        );
        assert_eq!(
            xkb.variant_options(&json!("us")),
            [
                (json!(""), "default".to_owned()),
                (json!("intl"), "English (US, intl.)  —  intl".to_owned()),
            ]
        );
        // A variant whose layout is not written as the QML's
        // `^([a-zA-Z0-9_-]+): ` wants is left out; one that is goes under
        // that layout even if there is no such layout.
        assert_eq!(
            xkb.variant_options(&json!("gb-x_1")),
            [
                (json!(""), "default".to_owned()),
                (json!("ok_-"), "Something  —  ok_-".to_owned()),
            ]
        );
        let all: usize = xkb.variants.values().map(Vec::len).sum();
        assert_eq!(all, 2, "{:?}", xkb.variants);
        // Nothing of the model and option sections.
        assert!(!xkb.variants.contains_key("grp"));
        // Text with no list in it has nothing.
        assert_eq!(Xkb::parse(""), Xkb::default());
        assert_eq!(Xkb::parse("  us  English (US)\n"), Xkb::default());
    }

    #[test]
    fn the_lists_are_in_the_qmls_order() {
        let xkb = Xkb::parse(EXCERPT);
        assert_eq!(
            descriptions(&xkb.layouts()),
            [
                "A user-defined custom Layout",
                "Arabic",
                "Czech",
                "Dari",
                "English (UK)",
                "English (US)",
            ]
        );
        let variants = |layout: &str| {
            let mut all = descriptions(&xkb.variant_options(&json!(layout)));
            assert_eq!(all.remove(0), "default");
            all
        };
        assert_eq!(
            variants("gb"),
            [
                "English (UK, Colemak-DH)",
                "English (UK, Colemak)",
                "English (UK, Dvorak, with UK punctuation)",
                "English (UK, Dvorak)",
                "English (UK, extended, Windows)",
                "English (UK, intl., with dead keys)",
                "English (UK, Macintosh, intl.)",
                "English (UK, Macintosh)",
                "Polish (British keyboard)",
                "Scottish Gaelic",
            ]
        );
        assert_eq!(
            variants("ara"),
            [
                "Arabic (AZERTY, Eastern Arabic numerals)",
                "Arabic (AZERTY)",
                "Arabic (Buckwalter)",
                "Arabic (Eastern Arabic numerals)",
                "Arabic (Macintosh, phonetic)",
                "Arabic (Macintosh)",
                "Arabic (OLPC)",
            ]
        );
        assert_eq!(
            variants("af"),
            [
                "Dari (Afghanistan, OLPC)",
                "Pashto",
                "Pashto (Afghanistan, OLPC)",
                "Uzbek (Afghanistan, OLPC)",
                "Uzbek (Afghanistan)",
            ]
        );
        assert_eq!(
            variants("cz"),
            [
                "Czech (extra backslash)",
                "Czech (QWERTY, extra backslash)",
                "Czech (QWERTY, Macintosh)",
                "Czech (QWERTY, Windows)",
                "Czech (QWERTY)",
                "Czech (QWERTZ, Windows)",
                "Czech (UCW, only accented letters)",
                "Czech (US, Dvorak, UCW support)",
                "Russian (Czechia, phonetic)",
            ]
        );
        // The characters outside ASCII: the non-breaking hyphen of Ergo‑L,
        // and Ū, a U with an accent.
        assert_eq!(
            variants("fr"),
            [
                "French (Ergo\u{2011}L, ISO variant)",
                "French (Ergo\u{2011}L)"
            ]
        );
        assert_eq!(
            variants("lv"),
            [
                "Latvian (apostrophe)",
                "Latvian (ergonomic, \u{16a}GJRMV)",
                "Latvian (F)",
            ]
        );
    }

    #[test]
    fn the_variant_options_start_with_the_default() {
        let xkb = Xkb::parse(EXCERPT);
        let alone = [(json!(""), "default".to_owned())];
        let gb = xkb.variant_options(&json!("gb"));
        assert_eq!(gb[0], alone[0]);
        assert_eq!(gb.len(), 11);
        assert_eq!(
            gb[6],
            (
                json!("intl"),
                "English (UK, intl., with dead keys)  —  intl".into()
            )
        );
        // A layout with no variants, one that is not in the list, and a
        // value that is not a layout's code at all.
        for layout in [
            json!("us"),
            json!("zz"),
            json!(""),
            json!(1),
            Value::Null,
            json!(["gb"]),
        ] {
            assert_eq!(xkb.variant_options(&layout), alone, "{layout}");
        }
        assert_eq!(Xkb::default().variant_options(&json!("gb")), alone);
    }

    #[test]
    fn a_list_that_cannot_be_read_has_nothing() {
        let s = crate::store::tests::Scratch::new("xkb-unread");
        assert_eq!(Xkb::read(&s.0.join("evdev.lst")), Xkb::default());
        // Bytes that are not UTF-8 are read as far as they go.
        let path = s.0.join("odd.lst");
        std::fs::write(&path, b"! layout\n  us  English \xff(US)\n").unwrap();
        assert_eq!(
            descriptions(&Xkb::read(&path).layouts()),
            ["English \u{fffd}(US)"]
        );
    }

    /// The machine's own list, when it has one: every entry is taken, as
    /// many as there are, every character of every label is in the
    /// collation's table, and the layouts every Minka machine has are
    /// there. The counts change with xkeyboard-config, so they are printed
    /// and not held to: 99 layouts and 502 variants of 83 on 28/11/2026.
    #[test]
    fn the_systems_list_is_read_whole() {
        let Ok(text) = std::fs::read_to_string(EVDEV_LST) else {
            println!("{EVDEV_LST} is not there: nothing to read");
            return;
        };
        // Counted by words: an indented line in `! layout` is a layout, and
        // one in `! variant` a variant if its second word is a layout's
        // code and a colon.
        let (mut layouts, mut variants, mut section) = (0, 0, "");
        for line in text.lines() {
            if line.starts_with('!') {
                section = line.trim();
            } else if line.starts_with(char::is_whitespace) && !line.trim().is_empty() {
                match section {
                    "! layout" => layouts += 1,
                    "! variant" => {
                        let second = line.split_whitespace().nth(1).unwrap_or("");
                        if second.strip_suffix(':').is_some_and(|layout| {
                            !layout.is_empty()
                                && layout
                                    .chars()
                                    .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
                        }) {
                            variants += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        let xkb = Xkb::read(Path::new(EVDEV_LST));
        let read_variants: usize = xkb.variants.values().map(Vec::len).sum();
        println!(
            "{EVDEV_LST}: {} layouts, {read_variants} variants of {} layouts",
            xkb.layouts.len(),
            xkb.variants.len()
        );
        assert_eq!(xkb.layouts.len(), layouts);
        assert_eq!(read_variants, variants);
        let codes: Vec<&str> = xkb.layouts.iter().map(|(code, _)| code.as_str()).collect();
        for code in ["us", "gb"] {
            assert!(codes.contains(&code), "{code}");
        }
        let labels = xkb
            .layouts
            .iter()
            .chain(xkb.variants.values().flatten())
            .map(|(_, label)| label);
        for label in labels {
            assert!(label.chars().all(known), "{label:?}");
        }
    }

    #[test]
    fn the_system_list_is_read_once_for_a_thread() {
        let first = system();
        assert!(Rc::ptr_eq(&first, &system()));
    }
}
