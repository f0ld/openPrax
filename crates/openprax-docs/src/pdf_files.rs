//! XML files inside a PDF (P7-13), as hybrid e-invoices (ZUGFeRD, Factur-X)
//! carry them.
//!
//! The file comes from a stranger (T63). It is unpacked here with a limit and
//! not by the library, which has none.

use std::collections::HashSet;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Name, Object, Stream, String as PdfString};

use crate::preview::PreviewError;

/// More than any invoice brings along.
const MAX_FILES: usize = 100;
/// Nodes of the tree that lists the files.
const MAX_NODES: usize = 1_000;
const MAX_DEPTH: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFile {
    pub name: String,
    /// `None` if it cannot be unpacked, or is larger than allowed.
    pub data: Option<Vec<u8>>,
}

/// All embedded files whose name ends in `.xml`, together at most `max_bytes`
/// long when unpacked.
pub fn embedded_xml(data: &[u8], max_bytes: usize) -> Result<Vec<EmbeddedFile>, PreviewError> {
    // As in `pdf_text`: a panic of the library must not end the program.
    std::panic::catch_unwind(|| read(data, max_bytes)).unwrap_or(Err(PreviewError::Unreadable))
}

fn read(data: &[u8], max_bytes: usize) -> Result<Vec<EmbeddedFile>, PreviewError> {
    let pdf = Pdf::new(data.to_vec()).map_err(|_| PreviewError::Unreadable)?;
    let xref = pdf.xref();
    let catalog: Dict<'_> = xref.get(xref.root_id()).ok_or(PreviewError::Unreadable)?;
    let mut specs: Vec<Dict<'_>> = Vec::new();
    // Files that belong to the whole document, and all of them.
    if let Some(files) = catalog.get::<Array<'_>>("AF") {
        specs.extend(dicts(&files).take(MAX_FILES));
    }
    if let Some(tree) = catalog
        .get::<Dict<'_>>("Names")
        .and_then(|names| names.get::<Dict<'_>>("EmbeddedFiles"))
    {
        let mut left = MAX_NODES;
        collect(&tree, 0, &mut left, &mut specs);
    }
    let mut seen = HashSet::new();
    let mut left = max_bytes;
    let mut found = Vec::new();
    for spec in &specs {
        let name = ["UF", "F"]
            .iter()
            .find_map(|key| spec.get::<PdfString<'_>>(key))
            .map(|s| text(s.as_bytes()))
            .unwrap_or_default();
        if !name.to_lowercase().ends_with(".xml") {
            continue;
        }
        let Some(stream) = spec.get::<Dict<'_>>("EF").and_then(|files| {
            let mut keys = ["F", "UF"].iter();
            keys.find_map(|key| files.get::<Stream<'_>>(key))
        }) else {
            continue;
        };
        if !seen.insert(stream.obj_id()) {
            continue;
        }
        let data = unpack(&stream, left);
        left -= data.as_ref().map_or(0, Vec::len);
        found.push(EmbeddedFile { name, data });
    }
    Ok(found)
}

/// The library's own iterator over one type ends at the first entry of another.
fn dicts<'a>(array: &Array<'a>) -> impl Iterator<Item = Dict<'a>> + use<'a> {
    array.iter::<Object<'a>>().filter_map(|o| match o {
        Object::Dict(d) => Some(d),
        _ => None,
    })
}

/// Walks the name tree: `Names` holds pairs of a key and a file.
fn collect<'a>(node: &Dict<'a>, depth: usize, left: &mut usize, specs: &mut Vec<Dict<'a>>) {
    if *left == 0 || depth > MAX_DEPTH {
        return;
    }
    *left -= 1;
    if let Some(names) = node.get::<Array<'a>>("Names") {
        let room = (2 * MAX_FILES).saturating_sub(specs.len());
        specs.extend(dicts(&names).take(room));
    }
    if let Some(kids) = node.get::<Array<'a>>("Kids") {
        for kid in dicts(&kids) {
            collect(&kid, depth + 1, left, specs);
        }
    }
}

/// Without a filter or with the usual one. Others do not occur for files.
fn unpack(stream: &Stream<'_>, max_bytes: usize) -> Option<Vec<u8>> {
    let dict = stream.dict();
    let filters: Vec<Vec<u8>> = ["Filter", "F"]
        .iter()
        .find_map(|key| {
            let one = dict.get::<Name<'_>>(key).map(|n| vec![n.to_vec()]);
            one.or_else(|| {
                let all = dict.get::<Array<'_>>(key)?;
                Some(all.iter::<Name<'_>>().map(|n| n.to_vec()).collect())
            })
        })
        .unwrap_or_default();
    let raw = stream.raw_data();
    match filters.as_slice() {
        [] => (raw.len() <= max_bytes).then(|| raw.into_owned()),
        [one] if one == b"FlateDecode" || one == b"Fl" => {
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&raw, max_bytes).ok()
        }
        _ => None,
    }
}

/// UTF-16 with a mark, or a code that has the same letters as ASCII.
fn text(bytes: &[u8]) -> String {
    match bytes {
        [0xfe, 0xff, rest @ ..] => {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world;

    const LIMIT: usize = 1_000_000;

    fn with(attachments: &str) -> Vec<u8> {
        let template = format!("{attachments}\nRechnung über 119,00 €");
        world::render(&template, b"{}").unwrap()
    }

    #[test]
    fn xml_files_are_found_and_others_are_not() {
        let pdf = with(
            "#pdf.attach(\"factur-x.xml\", bytes(\"<a>ä</a>\"))\n\
             #pdf.attach(\"Bild.png\", bytes(\"x\"))\n\
             #pdf.attach(\"Zweite.XML\", bytes(\"<b/>\"))",
        );
        let mut found = embedded_xml(&pdf, LIMIT).unwrap();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        let file = |name: &str, data: &str| EmbeddedFile {
            name: name.into(),
            data: Some(data.as_bytes().to_vec()),
        };
        assert_eq!(
            found,
            [file("Zweite.XML", "<b/>"), file("factur-x.xml", "<a>ä</a>")]
        );
        assert_eq!(embedded_xml(&with(""), LIMIT), Ok(vec![]));
    }

    /// T63: a small file that unpacks to a huge one.
    #[test]
    fn unpacking_has_a_limit() {
        let pdf = with("#pdf.attach(\"a.xml\", bytes(\"0\" * 2000000))");
        assert!(pdf.len() < 100_000, "{}", pdf.len());
        assert_eq!(embedded_xml(&pdf, LIMIT).unwrap()[0].data, None);
        let found = embedded_xml(&pdf, 2 * LIMIT).unwrap();
        assert_eq!(found[0].data.as_ref().map(Vec::len), Some(2 * LIMIT));

        // For all files together.
        let pdf = with(
            "#pdf.attach(\"a.xml\", bytes(\"0\" * 600000))\n\
             #pdf.attach(\"b.xml\", bytes(\"1\" * 600000))",
        );
        let found = embedded_xml(&pdf, LIMIT).unwrap();
        let unpacked = found.iter().filter(|f| f.data.is_some()).count();
        assert_eq!((found.len(), unpacked), (2, 1));

        // Also for what is not packed.
        let pdf = include_bytes!("../../../fuzz/seeds/pdf_embedded/hybrid.pdf");
        let found = embedded_xml(pdf, LIMIT).unwrap();
        assert_eq!(found.len(), 1, "listed twice, but one file");
        assert!(found[0].data.is_some());
        assert_eq!(embedded_xml(pdf, 100).unwrap()[0].data, None);
    }

    #[test]
    fn damaged_files_are_an_error_or_empty() {
        let pdf = with("#pdf.attach(\"a.xml\", bytes(\"<a/>\"))");
        assert!(embedded_xml(b"", LIMIT).is_err());
        assert!(embedded_xml(b"%PDF-1.7", LIMIT).is_err());
        for length in (0..pdf.len()).step_by(97) {
            let _ = embedded_xml(&pdf[..length], LIMIT);
        }
    }
}
