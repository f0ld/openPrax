//! Plain text from RTF (P3-21). Older Windows programs keep long texts as
//! RTF; openPrax entries are plain text. Formatting is dropped, text is not,
//! and a picture leaves a visible placeholder. [`to_text`] returns `None` for
//! anything it cannot follow, so the caller can keep the original instead of
//! losing part of a record.

use std::iter::Peekable;
use std::str::Chars;

use crate::csv_import::cp1252_char;

/// Groups whose content is not text of the document.
const SKIPPED: [&str; 8] = [
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "listtable",
    "listoverridetable",
    "generator",
    "themedata",
];
const MAX_DEPTH: usize = 200;

#[must_use]
pub fn is_rtf(s: &str) -> bool {
    s.trim_start().starts_with("{\\rtf")
}

#[derive(Clone, Copy)]
struct Group {
    skip: bool,
    /// Characters after `\uN` that stand in for it in old readers.
    fallback: usize,
}

struct Reader {
    out: String,
    stack: Vec<Group>,
    now: Group,
    /// Characters still to be left out after a `\uN`.
    omit: usize,
    /// First half of a character beyond U+FFFF.
    high: Option<u16>,
    windows_1252: bool,
}

/// The text of an RTF document, paragraphs as lines.
#[must_use]
pub fn to_text(rtf: &str) -> Option<String> {
    if !is_rtf(rtf) {
        return None;
    }
    let mut chars = rtf.trim_start().chars().peekable();
    let mut r = Reader {
        out: String::new(),
        stack: Vec::new(),
        now: Group {
            skip: false,
            fallback: 1,
        },
        omit: 0,
        high: None,
        windows_1252: true,
    };
    while let Some(c) = chars.next() {
        match c {
            '{' if r.stack.len() >= MAX_DEPTH => return None,
            '{' => {
                r.stack.push(r.now);
                r.omit = 0;
            }
            '}' => {
                r.now = r.stack.pop()?;
                r.omit = 0;
                if r.stack.is_empty() {
                    break;
                }
            }
            '\\' if chars.peek()?.is_ascii_alphabetic() => {
                let (word, number) = control_word(&mut chars);
                r.word(&word, number)?;
            }
            '\\' => r.symbol(&mut chars)?,
            '\n' | '\r' | '\0' => {}
            _ => r.push(c),
        }
    }
    // Some programs append a zero byte or a line break, but nothing else.
    let complete = r.stack.is_empty() && chars.all(|c| c == '\0' || c.is_whitespace());
    if !complete || r.high.is_some() {
        return None;
    }
    let lines: Vec<&str> = r.out.lines().map(str::trim_end).collect();
    Some(lines.join("\n").trim().to_owned())
}

impl Reader {
    fn push(&mut self, c: char) {
        if self.omit > 0 {
            self.omit -= 1;
        } else if !self.now.skip {
            self.out.push(c);
        }
    }

    /// Text a control word stands for; never a stand-in for `\uN`.
    fn insert(&mut self, s: &str) {
        if !self.now.skip {
            self.out.push_str(s);
        }
    }

    fn word(&mut self, word: &str, number: Option<i32>) -> Option<()> {
        match word {
            // Raw bytes follow, which are not in this text.
            "bin" => return None,
            "pict" => {
                self.insert("[Bild]");
                self.now.skip = true;
            }
            "object" => {
                self.insert("[eingebettetes Objekt]");
                self.now.skip = true;
            }
            w if SKIPPED.contains(&w) => self.now.skip = true,
            "ansicpg" => self.windows_1252 = number == Some(1252),
            "uc" => self.now.fallback = usize::try_from(number.unwrap_or(1)).ok()?.min(8),
            "u" => {
                let unit = u16::try_from(number?.rem_euclid(65_536)).ok()?;
                if !self.now.skip {
                    self.push_unit(unit);
                }
                self.omit = self.now.fallback;
            }
            "par" | "line" | "sect" | "page" | "row" => self.insert("\n"),
            "tab" | "cell" => self.insert("\t"),
            "emdash" => self.insert("—"),
            "endash" => self.insert("–"),
            "bullet" => self.insert("•"),
            "lquote" => self.insert("‘"),
            "rquote" => self.insert("’"),
            "ldblquote" => self.insert("“"),
            "rdblquote" => self.insert("”"),
            _ => {}
        }
        Some(())
    }

    /// A backslash followed by anything but a letter.
    fn symbol(&mut self, chars: &mut Peekable<Chars<'_>>) -> Option<()> {
        match chars.next()? {
            '\'' => {
                let hex: String = chars.by_ref().take(2).collect();
                let byte = u8::from_str_radix(&hex, 16).ok()?;
                let shown = self.omit == 0 && !self.now.skip;
                if byte >= 0x80 && shown && !self.windows_1252 {
                    return None;
                }
                self.push(cp1252_char(byte));
            }
            c @ ('\\' | '{' | '}') => self.push(c),
            '~' => self.push('\u{A0}'),
            '_' => self.push('-'),
            '\n' | '\r' => self.push('\n'),
            // `\*` marks a group that readers may ignore.
            '*' => self.now.skip = true,
            _ => {}
        }
        Some(())
    }

    fn push_unit(&mut self, unit: u16) {
        match (self.high.take(), unit) {
            (None, 0xD800..=0xDBFF) => self.high = Some(unit),
            (Some(h), _) => self
                .out
                .extend(char::decode_utf16([h, unit]).map(|c| c.unwrap_or('\u{FFFD}'))),
            (None, _) => self
                .out
                .push(char::from_u32(unit.into()).unwrap_or('\u{FFFD}')),
        }
    }
}

/// `\word`, `\word12`, `\word-3`, with the one space that ends it.
fn control_word(chars: &mut Peekable<Chars<'_>>) -> (String, Option<i32>) {
    let mut word = String::new();
    while let Some(c) = chars.next_if(char::is_ascii_alphabetic) {
        word.push(c);
    }
    let mut number = String::new();
    if let Some(minus) = chars.next_if_eq(&'-') {
        number.push(minus);
    }
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        number.push(c);
    }
    chars.next_if_eq(&' ');
    (word, number.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_and_wordpad_texts() {
        assert_eq!(
            to_text(
                "{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl{\\f0\\fnil Arial;}}\r\n\
                 {\\colortbl ;\\red255\\green0\\blue0;}{\\*\\generator Msftedit 5.41;}\\viewkind4\\uc1\
                 \\pard\\f0\\fs20 Druckschmerz \\'fcber \\b L4/L5\\b0\\par\r\n\
                 R\\'fcckfall\\tab 50 \\{%\\}, \\'80 20\\par\r\n}\r\n\0"
            )
            .unwrap(),
            "Druckschmerz über L4/L5\nRückfall\t50 {%}, € 20"
        );
    }

    #[test]
    fn unicode_with_and_without_fallback() {
        assert_eq!(to_text("{\\rtf1 \\u381\\'8eofie}").unwrap(), "Žofie");
        assert_eq!(to_text("{\\rtf1 \\uc0\\u381 ofie}").unwrap(), "Žofie");
        assert_eq!(to_text("{\\rtf1\\u-3913?}").unwrap(), "\u{F0B7}");
        assert_eq!(to_text("{\\rtf1\\u-10179?\\u-8704?}").unwrap(), "😀");
    }

    #[test]
    fn formatting_in_the_middle_of_a_word_does_not_split_it() {
        assert_eq!(
            to_text("{\\rtf1 Blut{\\b druck}\\i0 : 120}").unwrap(),
            "Blutdruck: 120"
        );
        assert_eq!(to_text("{\\rtf1 a\\par\\par b}").unwrap(), "a\n\nb");
    }

    #[test]
    fn pictures_leave_a_trace() {
        assert_eq!(
            to_text("{\\rtf1 Skizze: {\\pict\\wmetafile8 0100ff} siehe oben}").unwrap(),
            "Skizze: [Bild] siehe oben"
        );
    }

    /// Better the RTF source than half a text.
    #[test]
    fn what_cannot_be_followed_is_not_guessed() {
        for s in [
            "kein RTF",
            "{\\rtf1 abgeschnitten",
            "{\\rtf1 a}{\\rtf1 b}",
            "{\\rtf1 a\\'zz}",
            "{\\rtf1\\pict\\bin5 abcde}",
            "{\\rtf1\\ansicpg1250 \\'9aimek}",
            "{\\rtf1 \\",
        ] {
            assert_eq!(to_text(s), None, "{s}");
        }
        assert_eq!(to_text(&"{\\rtf1".repeat(1000)), None);
    }
}
