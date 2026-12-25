//! Reading Excel files for the patient import (P3-20): `.xls` and `.xlsx`.
//!
//! Only the values of the first sheet that has any; formulas, macros and
//! formats are not evaluated. Files are data from elsewhere: a damaged one
//! gives an error, never a crash.

use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

use calamine::{Data, ExcelDateTime, Reader, Xls, open_workbook_auto_from_rs};

use crate::csv_import::CsvTable;

const OLE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const ZIP: &[u8] = b"PK\x03\x04";

/// Whether this looks like an Excel file, whatever it is called.
#[must_use]
pub fn is_excel(bytes: &[u8]) -> bool {
    bytes.starts_with(OLE) || bytes.starts_with(ZIP)
}

/// The cells as text, dates as `TT.MM.JJJJ`.
pub fn read_rows(mut bytes: Vec<u8>) -> Result<Vec<Vec<String>>, String> {
    let rows = catch_unwind(AssertUnwindSafe(|| {
        if bytes.starts_with(OLE) {
            clear_unused_entries(&mut bytes);
            first_sheet(&mut Xls::new(Cursor::new(&bytes)).ok()?)
        } else {
            first_sheet(&mut open_workbook_auto_from_rs(Cursor::new(&bytes)).ok()?)
        }
    }));
    match rows {
        Ok(Some(rows)) if rows.is_empty() => Err("Die Excel-Datei enthält keine Daten.".into()),
        Ok(Some(rows)) => Ok(rows),
        Ok(None) | Err(_) => Err("Die Excel-Datei ist nicht lesbar. Vielleicht ist sie \
             beschädigt oder mit einem Kennwort geschützt."
            .into()),
    }
}

/// `None` if a sheet cannot be read; no rows if all are empty.
fn first_sheet<R, S>(book: &mut R) -> Option<Vec<Vec<String>>>
where
    R: Reader<S>,
    S: std::io::Read + std::io::Seek,
{
    for name in book.sheet_names() {
        let sheet = book.worksheet_range(&name).ok()?;
        let rows: Vec<Vec<String>> = sheet
            .rows()
            .map(|row| row.iter().map(text).collect())
            .collect();
        if rows.iter().flatten().any(|v| !v.is_empty()) {
            return Some(rows);
        }
    }
    Some(Vec::new())
}

fn text(cell: &Data) -> String {
    match cell {
        Data::Empty | Data::Error(_) => String::new(),
        Data::Bool(b) => if *b { "ja" } else { "nein" }.into(),
        Data::DateTime(t) => date_text(t),
        // „2024-05-01T00:00:00“
        Data::DateTimeIso(s) => s.split('T').next().unwrap_or_default().to_owned(),
        Data::Float(n) => n.to_string().replace('.', ","),
        other => other.to_string().trim().to_owned(),
    }
}

fn date_text(t: &ExcelDateTime) -> String {
    let (y, m, d, hour, minute, ..) = t.to_ymd_hms_milli();
    if t.is_duration() || t.as_f64() < 1.0 {
        format!("{hour:02}:{minute:02}")
    } else {
        format!("{d:02}.{m:02}.{y:04}")
    }
}

/// `SoliPrax` fills unused entries in the directory of an `.xls` file with
/// `FF`, for which the reader refuses the whole file. They are emptied the way
/// Excel does it. Anything unexpected is left to the reader.
fn clear_unused_entries(file: &mut [u8]) -> Option<()> {
    const ENTRY: usize = 128;
    const END: u32 = 0xFFFF_FFF0;
    let word = |file: &[u8], at: usize| {
        let bytes = file.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let shift = *file.get(30)?;
    if !matches!(shift, 9 | 12) {
        return None;
    }
    let size = 1_usize << shift;
    let start = |sector: u32| {
        usize::try_from(sector)
            .ok()?
            .checked_add(1)?
            .checked_mul(size)
    };
    let mut sector = word(file, 48)?;
    // A directory longer than the file goes round in circles.
    for _ in 0..file.len() / size {
        if sector >= END {
            break;
        }
        let at = start(sector)?;
        for entry in file
            .get_mut(at..at.checked_add(size)?)?
            .as_chunks_mut::<ENTRY>()
            .0
        {
            // Stream, storage and root are in use, 0 is properly unused.
            if !matches!(entry[66], 0 | 1 | 2 | 5) {
                entry.fill(0);
                entry[68..80].fill(0xFF);
            }
        }
        // The next sector is in the allocation table, whose first 109 parts
        // are listed in the header. No list of patients needs more.
        let index = usize::try_from(sector).ok()?;
        let part = index / (size / 4);
        if part >= 109 {
            return None;
        }
        let table = start(word(file, 76 + 4 * part)?)?;
        sector = word(file, table.checked_add(index % (size / 4) * 4)?)?;
    }
    Some(())
}

/// Any other list: the first row with values holds the column names.
pub fn as_csv_table(rows: Vec<Vec<String>>) -> Result<CsvTable, String> {
    let mut filled = (1..)
        .zip(rows)
        .filter(|(_, r)| r.iter().any(|v| !v.is_empty()));
    let (_, headers) = filled
        .next()
        .ok_or("Die Excel-Datei enthält keine Daten.")?;
    let (lines, rows) = filled.unzip();
    Ok(CsvTable {
        headers,
        rows,
        lines,
        encoding: "Excel",
        delimiter: ';',
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const XLS: &[u8] = include_bytes!("../tests/fixtures/excel/patientendaten.xls");
    const XLSX: &[u8] = include_bytes!("../tests/fixtures/excel/liste.xlsx");

    #[test]
    fn both_formats_are_read_as_text() {
        assert!(is_excel(XLS) && is_excel(XLSX));
        assert!(!is_excel(b"Name;Vorname\r\n") && !is_excel(b""));
        let xls = read_rows(XLS.to_vec()).unwrap();
        assert_eq!(xls[1][0], "Zustand");
        assert_eq!(
            (xls[2][5].as_str(), xls[2][29].as_str()),
            ("12.03.1935", "2")
        );

        let list = as_csv_table(read_rows(XLSX.to_vec()).unwrap()).unwrap();
        assert_eq!(list.headers[2], "Geburtsdatum");
        assert_eq!(
            list.rows,
            [["Muster", "Erika", "12.03.1980", "01234", "Musterstadt"]]
        );
    }

    #[test]
    fn damaged_files_give_an_error_and_never_a_crash() {
        assert!(read_rows(OLE.to_vec()).is_err());
        assert!(read_rows(ZIP.to_vec()).is_err());
        for file in [XLS, XLSX] {
            for cut in (0..file.len()).step_by(499) {
                let _ = read_rows(file[..cut].to_vec());
            }
            for at in (0..file.len()).step_by(61) {
                let mut broken = file.to_vec();
                broken[at] ^= 0xFF;
                let _ = read_rows(broken);
            }
        }
    }
}
