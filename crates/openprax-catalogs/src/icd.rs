//! ICD-10-GM importer (P2-12, REQ-CAT-1).
//!
//! openPrax does not ship the catalogue: downloading it from BfArM creates a
//! usage contract, so each practice imports its own download. Supported:
//!
//! - **ClaML** (`icd10gm20xxsyst_claml_*.xml`), the official XML format
//!   (ISO 13120): every `<Class kind="category">` with its preferred German
//!   label becomes one code.
//! - **Simple CSV**: one `code;title` per line (`#` comments allowed), for
//!   tests and hand-made lists.

use std::io::BufRead;

use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};

/// One ICD-10-GM code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcdCode {
    /// E.g. `M54.5` or `A00.-` (non-terminal three-character codes end in `.-` in print; stored without).
    pub code: String,
    pub title: String,
    /// Terminal codes are the ones that may be used for coding.
    pub terminal: bool,
}

/// A parsed catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcdCatalog {
    /// E.g. "ICD-10-GM 2026".
    pub version: String,
    pub codes: Vec<IcdCode>,
}

#[derive(Debug, thiserror::Error)]
pub enum IcdError {
    #[error("Die Datei ist keine gültige ClaML-Datei: {0}")]
    Xml(String),
    #[error("Zeile {line}: {message}")]
    Csv { line: usize, message: String },
    #[error("Die Datei enthält keine ICD-Kodes.")]
    Empty,
    #[error("Datei nicht lesbar: {0}")]
    Io(#[from] std::io::Error),
}

/// A valid ICD-10 code: letter, two digits, optionally `.` and 1–2 digits
/// (or `-`), optionally followed by a dagger/asterisk/exclamation marker.
#[must_use]
pub fn is_valid_code(code: &str) -> bool {
    let bare = code.trim_end_matches(['†', '*', '!', '+']);
    let b = bare.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_uppercase() || !b[1].is_ascii_digit() || !b[2].is_ascii_digit()
    {
        return false;
    }
    match &bare[3..] {
        "" => true,
        rest => {
            let Some(sub) = rest.strip_prefix('.') else {
                return false;
            };
            sub == "-" || ((1..=2).contains(&sub.len()) && sub.bytes().all(|c| c.is_ascii_digit()))
        }
    }
}

fn finish(version: String, mut codes: Vec<IcdCode>) -> Result<IcdCatalog, IcdError> {
    if codes.is_empty() {
        return Err(IcdError::Empty);
    }
    // A code is terminal unless another code extends it (A00 -> A00.0).
    codes.sort_by(|a, b| a.code.cmp(&b.code));
    codes.dedup_by(|a, b| a.code == b.code);
    let parent_of_next: Vec<bool> = codes
        .windows(2)
        .map(|w| w[1].code.starts_with(&w[0].code) && w[1].code.len() > w[0].code.len())
        .chain(std::iter::once(false))
        .collect();
    for (c, has_child) in codes.iter_mut().zip(parent_of_next) {
        c.terminal = !has_child;
    }
    Ok(IcdCatalog { version, codes })
}

/// Parses a ClaML file.
pub fn parse_claml(input: impl BufRead) -> Result<IcdCatalog, IcdError> {
    let mut reader = Reader::from_reader(input);
    let mut buf = Vec::new();
    let mut version = String::from("ICD-10-GM");
    let mut codes = Vec::new();
    // State while inside a category class.
    let mut class_code: Option<String> = None;
    let mut in_preferred = false;
    let mut in_label = false;
    let mut label = String::new();
    let mut title_for_class: Option<String> = None;
    let attr = |e: &quick_xml::events::BytesStart<'_>, name: &str| -> Option<String> {
        e.attributes()
            .flatten()
            .find(|a| a.key.as_ref() == name)
            .and_then(|a| {
                a.normalized_value(XmlVersion::Implicit1_0)
                    .ok()
                    .map(std::borrow::Cow::into_owned)
            })
    };
    loop {
        match reader
            .read_event_into(&mut buf)
            .map_err(|e| IcdError::Xml(e.to_string()))?
        {
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == "Title" => {
                if let Some(v) = attr(&e, "version") {
                    version = format!("ICD-10-GM {v}");
                }
            }
            Event::Start(e) if e.name().as_ref() == "Class" => {
                if attr(&e, "kind").as_deref() == Some("category") {
                    class_code = attr(&e, "code");
                    title_for_class = None;
                }
            }
            Event::Start(e) if e.name().as_ref() == "Rubric" && class_code.is_some() => {
                in_preferred = attr(&e, "kind").as_deref() == Some("preferred");
            }
            Event::Start(e) if e.name().as_ref() == "Label" && in_preferred => {
                in_label = true;
                label.clear();
            }
            Event::Text(t) if in_label => {
                let text = t.xml_content(XmlVersion::Implicit1_0);
                label.push_str(&text);
            }
            Event::GeneralRef(r) if in_label => {
                // Entity references such as &amp; inside labels.
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    label.push(c);
                }
                label.push_str(match r.as_ref() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => "",
                });
            }
            Event::End(e) if e.name().as_ref() == "Label" && in_label => {
                in_label = false;
                if title_for_class.is_none() {
                    title_for_class = Some(label.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
            Event::End(e) if e.name().as_ref() == "Rubric" => in_preferred = false,
            Event::End(e) if e.name().as_ref() == "Class" => {
                if let (Some(code), Some(title)) = (class_code.take(), title_for_class.take()) {
                    let code = code.trim().trim_end_matches(".-").to_owned();
                    if is_valid_code(&code) && !title.is_empty() {
                        codes.push(IcdCode {
                            code,
                            title,
                            terminal: true,
                        });
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    finish(version, codes)
}

/// Parses `code;title` lines.
pub fn parse_csv(input: impl BufRead, version: &str) -> Result<IcdCatalog, IcdError> {
    let mut codes = Vec::new();
    for (i, line) in input.lines().enumerate() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (code, title) = line.split_once(';').ok_or_else(|| IcdError::Csv {
            line: i + 1,
            message: "Erwartet: Kode;Titel".into(),
        })?;
        let code = code.trim().trim_end_matches(".-");
        if !is_valid_code(code) {
            return Err(IcdError::Csv {
                line: i + 1,
                message: format!("Ungültiger Kode „{code}“"),
            });
        }
        codes.push(IcdCode {
            code: code.to_owned(),
            title: title.trim().to_owned(),
            terminal: true,
        });
    }
    finish(version.to_owned(), codes)
}

/// Detects the format from the first bytes and parses.
pub fn parse_any(bytes: &[u8], fallback_version: &str) -> Result<IcdCatalog, IcdError> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    if head
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('<')
    {
        parse_claml(bytes)
    } else {
        parse_csv(bytes, fallback_version)
    }
}

/// Parses a downloaded file and imports it into the practice database.
/// Returns the catalogue version and the number of codes.
pub fn import(
    store: &mut openprax_store::Store,
    actor: openprax_domain::UserId,
    bytes: &[u8],
    fallback_version: &str,
) -> Result<(String, usize), ImportError> {
    let catalog = parse_any(bytes, fallback_version)?;
    let entries: Vec<openprax_store::icd::IcdEntry> = catalog
        .codes
        .into_iter()
        .map(|c| openprax_store::icd::IcdEntry {
            code: c.code,
            title: c.title,
            terminal: c.terminal,
        })
        .collect();
    let n = store.import_icd(actor, &catalog.version, &entries)?;
    Ok((catalog.version, n))
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error(transparent)]
    Parse(#[from] IcdError),
    #[error(transparent)]
    Store(#[from] openprax_store::StoreError),
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ClaML version="2.0.0">
  <Title name="ICD-10-GM" version="2026">Internationale statistische Klassifikation</Title>
  <Class code="I" kind="chapter"><Rubric kind="preferred"><Label xml:lang="de">Bestimmte infektiöse Krankheiten</Label></Rubric></Class>
  <Class code="A00" kind="category">
    <SuperClass code="A00-A09"/>
    <Rubric kind="preferred"><Label xml:lang="de">Cholera</Label></Rubric>
    <Rubric kind="inclusion"><Label xml:lang="de">nicht der Titel</Label></Rubric>
  </Class>
  <Class code="A00.0" kind="category">
    <Rubric kind="preferred"><Label xml:lang="de">Cholera durch Vibrio cholerae O:1, Biovar cholerae</Label></Rubric>
  </Class>
  <Class code="M54.5" kind="category">
    <Rubric kind="preferred"><Label xml:lang="de">Kreuzschmerz &amp; Lumbago</Label></Rubric>
  </Class>
  <Class code="G47.0" kind="category"><Rubric kind="preferred"><Label xml:lang="de">Ein- und
      Durchschlafstörungen</Label></Rubric></Class>
</ClaML>"#;

    #[test]
    fn parses_claml() {
        let c = parse_claml(SAMPLE.as_bytes()).unwrap();
        assert_eq!(c.version, "ICD-10-GM 2026");
        let codes: Vec<(&str, &str, bool)> = c
            .codes
            .iter()
            .map(|c| (c.code.as_str(), c.title.as_str(), c.terminal))
            .collect();
        assert_eq!(
            codes,
            vec![
                ("A00", "Cholera", false),
                (
                    "A00.0",
                    "Cholera durch Vibrio cholerae O:1, Biovar cholerae",
                    true
                ),
                ("G47.0", "Ein- und Durchschlafstörungen", true),
                ("M54.5", "Kreuzschmerz & Lumbago", true),
            ]
        );
    }

    #[test]
    fn parses_csv_and_detects_format() {
        let c = parse_any(
            "# Testliste\nM54.5;Kreuzschmerz\nR51;Kopfschmerz\n".as_bytes(),
            "Testliste",
        )
        .unwrap();
        assert_eq!(c.codes.len(), 2);
        assert_eq!(c.version, "Testliste");
        assert!(matches!(
            parse_csv("X;y".as_bytes(), "v"),
            Err(IcdError::Csv { line: 1, .. })
        ));
        assert!(matches!(parse_any(b"", "v"), Err(IcdError::Empty)));
        assert!(parse_any(SAMPLE.as_bytes(), "v").is_ok());
    }

    #[test]
    fn code_syntax() {
        for ok in [
            "A00", "A00.0", "M54.5", "F43.21", "A00.-", "G01*", "A17.0†", "U07.1!",
        ] {
            assert!(is_valid_code(ok), "{ok}");
        }
        for bad in ["", "A0", "a00", "A00.", "A00.123", "AA0", "A00-A09", "I"] {
            assert!(!is_valid_code(bad), "{bad}");
        }
    }

    proptest! {
        // Stable-toolchain stand-in for the cargo-fuzz target (fuzz/).
        #[test]
        fn parsers_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
            let _ = parse_any(&bytes, "v");
            let _ = parse_claml(bytes.as_slice());
        }

        #[test]
        fn claml_with_random_labels_never_panics(label in ".{0,200}") {
            let xml = format!(r#"<ClaML><Class code="A00" kind="category"><Rubric kind="preferred"><Label>{label}</Label></Rubric></Class></ClaML>"#);
            let _ = parse_claml(xml.as_bytes());
        }
    }
}
