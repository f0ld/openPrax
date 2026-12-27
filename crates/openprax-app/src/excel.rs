//! Reading Excel files for the patient import (P3-20): `.xls` and `.xlsx`.
//!
//! Only the values of the first sheet that has any; formulas, macros and
//! formats are not evaluated. Files are data from elsewhere: a damaged one
//! gives an error, never a crash. Two cells far apart in a tiny file span a
//! table of gigabytes, so its size is limited before anything is laid out.

use std::io::{Cursor, Read, Seek};
use std::panic::{AssertUnwindSafe, catch_unwind};

use calamine::{Cell, Data, ExcelDateTime, Range, Reader, Xls, XlsOptions, Xlsx, XlsxError};

use zip::ZipArchive;

use crate::csv_import::CsvTable;

const OLE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const ZIP: &[u8] = b"PK\x03\x04";

/// Cells between the first and the last one with a value, empty ones too:
/// 50,000 patients in 100 columns.
const MAX_CELLS: u64 = 5_000_000;
/// All parts of an `.xlsx` file together, unpacked.
const MAX_UNPACKED: u64 = 500_000_000;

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
            let mut options = XlsOptions::default();
            options.max_cells = usize::try_from(MAX_CELLS).ok()?;
            let mut book = Xls::new_with_options(Cursor::new(&bytes), options).ok()?;
            first_sheet(&book.sheet_names(), |name| book.worksheet_range(name).ok())
        } else {
            if !unpacks_within(&bytes, MAX_UNPACKED)? {
                return None;
            }
            let mut book = Xlsx::new(Cursor::new(&bytes)).ok()?;
            first_sheet(&book.sheet_names(), |name| xlsx_sheet(&mut book, name))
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

/// Whether all parts together have at most this many bytes. Counted, because the
/// sizes in the file are often missing and can be wrong.
fn unpacks_within(file: &[u8], limit: u64) -> Option<bool> {
    let mut archive = ZipArchive::new(Cursor::new(file)).ok()?;
    let mut left = limit;
    for i in 0..archive.len() {
        let part = archive.by_index(i).ok()?;
        let size = std::io::copy(&mut part.take(left + 1), &mut std::io::sink()).ok()?;
        if size > left {
            return Some(false);
        }
        left -= size;
    }
    Some(true)
}

/// Cell by cell, because the library has a fixed limit of 100 million here.
fn xlsx_sheet<R: Read + Seek>(book: &mut Xlsx<R>, name: &str) -> Option<Range<Data>> {
    let mut reader = match book.worksheet_cells_reader(name) {
        Ok(reader) => reader,
        // A sheet that is only a chart.
        Err(XlsxError::NotAWorksheet(_)) => return Some(Range::default()),
        Err(_) => return None,
    };
    let mut cells: Vec<Cell<Data>> = Vec::new();
    // First and last row, first and last column.
    let mut area = (u32::MAX, 0, u32::MAX, 0);
    while let Some(cell) = reader.next_cell().ok()? {
        let value = Data::from(cell.get_value().clone());
        if value == Data::Empty {
            continue;
        }
        let (row, column) = cell.get_position();
        area = (
            area.0.min(row),
            area.1.max(row),
            area.2.min(column),
            area.3.max(column),
        );
        let size = u64::from(area.1 - area.0 + 1) * u64::from(area.3 - area.2 + 1);
        if size > MAX_CELLS || cells.len() as u64 >= MAX_CELLS {
            return None;
        }
        cells.push(Cell::new((row, column), value));
    }
    Range::from_sparse(cells).ok()
}

/// `None` if a sheet cannot be read; no rows if all are empty.
fn first_sheet(
    names: &[String],
    mut read: impl FnMut(&str) -> Option<Range<Data>>,
) -> Option<Vec<Vec<String>>> {
    for name in names {
        let sheet = read(name)?;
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

    /// Two cells in the farthest corners of a table: the file stays small, the
    /// table would take gigabytes. Found by fuzzing.
    #[test]
    fn a_small_file_cannot_ask_for_a_huge_table() {
        // A cell with text: type, length, then row and column.
        let mut xls = XLS.to_vec();
        let label = [0xFD, 0, 10, 0];
        let at = xls.windows(4).rposition(|w| w == label).unwrap();
        xls[at + 4..at + 8].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0]);
        assert!(read_rows(xls).is_err());

        let far = br#"<c r="XFD1048576"><v>1</v></c>"#;
        assert!(read_rows(with_cell(far)).is_err());
        let near = br#"<c r="Z9"><v>1</v></c>"#;
        let file = with_cell(near);
        assert_eq!(unpacks_within(&file, 1000), Some(false));
        let rows = read_rows(file).unwrap();
        assert_eq!((rows.len(), rows[8][25].as_str()), (9, "1"));
    }

    /// The list with one more cell in a row of its own.
    fn with_cell(cell: &[u8]) -> Vec<u8> {
        let mut old = ZipArchive::new(Cursor::new(XLSX)).unwrap();
        let mut new = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..old.len() {
            let mut part = old.by_index(i).unwrap();
            let name = part.name().unwrap().into_owned();
            let mut content = Vec::new();
            part.read_to_end(&mut content).unwrap();
            if name.contains("sheet1.xml") {
                let end = b"</sheetData>";
                let at = content.windows(end.len()).position(|w| w == end).unwrap();
                let row = [b"<row>", cell, b"</row>"].concat();
                content.splice(at..at, row);
            }
            let options = zip::write::SimpleFileOptions::default();
            new.start_file(name, options).unwrap();
            std::io::Write::write_all(&mut new, &content).unwrap();
        }
        new.finish().unwrap().into_inner()
    }
}
