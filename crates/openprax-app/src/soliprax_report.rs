//! The timeline of one patient, which `SoliPrax` saves as a print file `.rps`
//! (P3-21, `docs/import/soliprax.md`).
//!
//! It is a stored report of the printing library the program uses: a header
//! with offsets, a picture of the pages, a title and then the cells of the
//! printed table. Each row has a date, a category and a text, the text also as
//! RTF. Every field before a text is checked. A layout that is not known is
//! refused as a whole: half a record would be worse than none.

use jiff::civil::{Date, date};

use crate::csv_import::{cp1252_char, parse_date};

/// What the file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub surname: String,
    pub given_names: String,
    /// When it was saved.
    pub saved: Option<Date>,
    /// As in the file.
    pub rows: Vec<ReportRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportRow {
    /// `None` if the row has none.
    pub day: Option<Date>,
    /// Practices can name these themselves.
    pub category: String,
    pub text: String,
    /// Pictures inside the text; they cannot be taken over.
    pub pictures: usize,
}

const LINK: &[u8] = b"TdxGridReportLink";
const FRAME: &[u8] = b"TdxPSCellUltraFlatBorder";
const CELL: &str = "TdxReportCell";
const TITLE: &str = "Patientenakte";
const UNKNOWN: &str = "Diese Datei ist anders aufgebaut als die bekannten Karteikarten aus SoliPrax. Es wurde \
                       nichts übernommen.";

/// Whether this is a stored report at all.
#[must_use]
pub fn is_report(bytes: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(256)];
    start.starts_with(&[0x20, 0, 0, 0]) && start.windows(LINK.len()).any(|w| w == LINK)
}

/// Values as Delphi programs store them: a byte for the type, then the value.
#[derive(Debug, PartialEq)]
enum Value {
    Int(i32),
    Bool,
    Text(String),
    Time(f64),
    Mark,
}

#[derive(Clone, Copy)]
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        let part = self.bytes.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(part)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.raw(N)?.try_into().ok()
    }

    fn length(&mut self) -> Option<usize> {
        usize::try_from(u32::from_le_bytes(self.array()?)).ok()
    }

    fn value(&mut self) -> Option<Value> {
        let ansi = |b: &[u8]| b.iter().map(|b| cp1252_char(*b)).collect::<String>();
        Some(match self.array::<1>()?[0] {
            0 | 1 => Value::Mark,
            2 => Value::Int(i8::from_le_bytes(self.array()?).into()),
            3 => Value::Int(i16::from_le_bytes(self.array()?).into()),
            4 => Value::Int(i32::from_le_bytes(self.array()?)),
            6 => {
                let n = self.array::<1>()?[0];
                Value::Text(ansi(self.raw(n.into())?))
            }
            8 | 9 => Value::Bool,
            0x0c => {
                let n = self.length()?;
                Value::Text(ansi(self.raw(n)?))
            }
            0x11 => Value::Time(f64::from_le_bytes(self.array()?)),
            0x12 => {
                let n = self.length()?.checked_mul(2)?;
                let (units, _) = self.raw(n)?.as_chunks::<2>();
                let units: Vec<u16> = units.iter().map(|u| u16::from_le_bytes(*u)).collect();
                Value::Text(String::from_utf16(&units).ok()?)
            }
            0x14 => {
                let n = self.length()?;
                Value::Text(String::from_utf8(self.raw(n)?.to_vec()).ok()?)
            }
            _ => return None,
        })
    }

    fn int(&mut self) -> Option<i32> {
        match self.value()? {
            Value::Int(i) => Some(i),
            _ => None,
        }
    }

    fn text(&mut self) -> Option<String> {
        match self.value()? {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    fn class(&mut self) -> Option<()> {
        self.text()?.starts_with("Tdx").then_some(())
    }

    /// Goes to the next cell and returns its class.
    fn next_cell(&mut self) -> Option<String> {
        while self.at < self.bytes.len() {
            let mut here = *self;
            if self.bytes[self.at] == 6
                && let Some(name) = here.text()
                && name.starts_with(CELL)
            {
                *self = here;
                return Some(name);
            }
            self.at += 1;
        }
        None
    }

    /// The text of a cell, after its class.
    fn cell_text(&mut self) -> Option<String> {
        self.int()?;
        self.int()?;
        self.raw(16)?; // where it is on the page
        self.class()?; // its frame
        for _ in 0..3 {
            self.int()?;
        }
        self.class()?; // its background
        self.int()?;
        self.raw(4)?;
        (self.value()? == Value::Bool).then_some(())?;
        self.int()?;
        let text = self.text()?;
        self.raw(16)?;
        Some(text)
    }
}

#[derive(Default)]
struct Cells {
    /// The text of the date cell; it may be empty.
    date: Option<String>,
    category: Option<String>,
    text: Option<(String, usize)>,
}

impl Cells {
    fn is_empty(&self) -> bool {
        self.date.is_none() && self.category.is_none() && self.text.is_none()
    }

    fn row(self) -> Option<ReportRow> {
        let (text, pictures) = self.text?;
        Some(ReportRow {
            day: match self.date?.as_str() {
                "" => None,
                day => Some(parse_date(day)?),
            },
            category: self.category?.trim().to_owned(),
            text,
            pictures,
        })
    }
}

/// Reads the file; the message is for the user.
pub fn read_report(bytes: &[u8]) -> Result<Report, String> {
    if !is_report(bytes) {
        return Err(UNKNOWN.to_owned());
    }
    let (surname, given_names) = title(bytes).ok_or(
        "In dieser Datei steht nicht, wessen Karteikarte sie enthält. Es wurde nichts übernommen.",
    )?;
    let rows = rows(bytes).ok_or(UNKNOWN)?;
    if rows.is_empty() {
        return Err("Diese Karteikarte enthält keine Einträge.".to_owned());
    }
    Ok(Report {
        surname,
        given_names,
        saved: saved(bytes),
        rows,
    })
}

fn offset(bytes: &[u8], index: usize) -> Option<usize> {
    Reader {
        bytes,
        at: index * 4,
    }
    .length()
}

/// „Patientenakte Muster, Erika“ above the pages.
fn title(bytes: &[u8]) -> Option<(String, String)> {
    let mut r = Reader {
        bytes,
        at: offset(bytes, 3)?,
    };
    // The title is the second text there, after the name of its font.
    for _ in 0..30 {
        if let Value::Text(t) = r.value()?
            && let Some(name) = t.strip_prefix(TITLE)
        {
            let (surname, given) = name.split_once(',')?;
            let (surname, given) = (surname.trim(), given.trim());
            return (!surname.is_empty() && !given.is_empty())
                .then(|| (surname.to_owned(), given.to_owned()));
        }
    }
    None
}

/// The day the report was saved: a name, then the time in days since 1899.
fn saved(bytes: &[u8]) -> Option<Date> {
    let mut r = Reader {
        bytes,
        at: offset(bytes, 2)?,
    };
    r.text()?;
    let Value::Time(days) = r.value()? else {
        return None;
    };
    if !(36_525.0..73_050.0).contains(&days) {
        return None; // not between 2000 and 2100
    }
    #[allow(clippy::cast_possible_truncation)] // checked above
    let days = days.trunc() as i64;
    date(1899, 12, 30)
        .checked_add(jiff::Span::new().days(days))
        .ok()
}

/// `None` if a row does not consist of exactly a date, a category and a text,
/// or if the file ends too early.
fn rows(bytes: &[u8]) -> Option<Vec<ReportRow>> {
    let mut r = Reader {
        bytes,
        at: offset(bytes, 4)?,
    };
    let mut rows = Vec::new();
    let mut now = Cells::default();
    let mut end = r;
    let mut cells_follow = false;
    while let Some(class) = r.next_cell() {
        match &class[CELL.len()..] {
            // Around the cells of a row.
            "" => {
                if !now.is_empty() {
                    rows.push(std::mem::take(&mut now).row()?);
                }
            }
            "String" if now.is_empty() => {
                let text = r.cell_text()?;
                now.date = Some(text.trim().to_owned());
            }
            "Image" if now.date.is_some() && now.category.is_none() => {
                now.category = Some(r.cell_text()?);
            }
            "RichEditGraphicEx" if now.category.is_some() && now.text.is_none() => {
                let plain = r.cell_text()?;
                now.text = Some(whole_text(&plain, &r.text()?));
            }
            _ => return None,
        }
        end = r;
        cells_follow = class == CELL;
    }
    if !now.is_empty() {
        rows.push(now.row()?);
    }
    // Header and footer of the table follow the rows. Without them, a file
    // that was copied only in part would lack its last rows unnoticed.
    let rest = &end.bytes[end.at.min(end.bytes.len())..];
    let whole = !cells_follow && rest.windows(FRAME.len()).any(|w| w == FRAME);
    whole.then_some(rows)
}

/// The text of a cell and how many pictures it had. The RTF counts if it has
/// more to say, for example where a picture was.
fn whole_text(plain: &str, rtf: &str) -> (String, usize) {
    let pictures = rtf.matches("\\pict").count();
    let letters = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).count();
    let text = match crate::rtf::to_text(rtf) {
        Some(full) if letters(&full) > letters(plain) => full,
        _ => plain.to_owned(),
    };
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    (lines.join("\n").trim_matches('\n').to_owned(), pictures)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by `make.py`; everybody in it is invented.
    const FILE: &[u8] = include_bytes!("../tests/fixtures/soliprax/akte.rps");

    #[test]
    fn rows_come_with_date_category_and_text() {
        let r = read_report(FILE).unwrap();
        assert_eq!(
            (&*r.surname, &*r.given_names),
            ("Müller-Lüdenscheidt", "Erika")
        );
        assert_eq!(r.saved, Some(date(2026, 12, 1)));
        let seen: Vec<_> = r
            .rows
            .iter()
            .map(|r| {
                (
                    r.day.unwrap(),
                    &*r.category,
                    r.text.lines().count(),
                    r.pictures,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (date(2026, 11, 20), "Therapieplan", 3, 0),
                (date(2026, 11, 20), "Spontanbericht", 1, 0),
                (date(2025, 3, 7), "Rückfrage", 12, 0),
                (date(2025, 3, 7), "Befund", 2, 1),
            ]
        );
        assert_eq!(
            r.rows[0].text,
            "Akupunktur, 6 Sitzungen\nTee: Kamille\t– morgens\nWiedervorstellung im März"
        );
        // More than 255 characters are stored in another way.
        assert!(r.rows[2].text.chars().count() > 300);
        // Where the picture was stays visible.
        assert!(r.rows[3].text.contains("Bild"), "{}", r.rows[3].text);
    }

    #[test]
    fn unknown_layouts_are_refused_as_a_whole() {
        assert!(!is_report(b"PK\x03\x04"));
        assert_eq!(read_report(b""), Err(UNKNOWN.to_owned()));

        let change = |from: &[u8], to: &[u8]| {
            assert_eq!(from.len(), to.len());
            let at = FILE.windows(from.len()).position(|w| w == from).unwrap();
            let mut file = FILE.to_vec();
            file[at..at + to.len()].copy_from_slice(to);
            read_report(&file)
        };
        // Another kind of cell, a date that is none, no name in the title.
        assert_eq!(
            change(b"TdxReportCellString", b"TdxReportCellNumber"),
            Err(UNKNOWN.to_owned())
        );
        assert_eq!(
            change(b"20.11.2026", b"20.13.2026"),
            Err(UNKNOWN.to_owned())
        );
        assert!(change(b"Patientenakte ", b"Terminkalender").is_err());
    }

    #[test]
    fn a_file_cut_off_never_passes_for_a_whole_one() {
        let whole = read_report(FILE).unwrap();
        let mut refused = 0;
        for end in 0..FILE.len() {
            match read_report(&FILE[..end]) {
                Ok(r) => assert_eq!(r, whole, "{end}"),
                Err(_) => refused += 1,
            }
        }
        assert!(refused > FILE.len() * 8 / 10);
    }

    #[test]
    fn damaged_files_do_no_harm() {
        for at in 0..FILE.len() {
            let mut file = FILE.to_vec();
            file[at] = 0xff;
            let _ = read_report(&file);
        }
    }
}
