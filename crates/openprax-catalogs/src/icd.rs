//! ICD-10-GM importer (P2-12, REQ-CAT-1).
//!
//! openPrax does not ship the catalogue: downloading it from BfArM creates a
//! usage contract, so each practice imports its own download. Supported:
//!
//! - **ClaML** (`icd10gm20xxsyst_claml_*.xml`), the official XML format
//!   (ISO 13120): every `<Class kind="category">` with its preferred German
//!   label becomes one code.
//! - **BfArM TXT** (`icd10gm20xxsyst_kodes.txt` from the „Systematik“
//!   download, P3-08): semicolon-separated, one code per line; field 1 is
//!   the level (3–5), field 2 `T`/`N` (terminal), field 6 the code and
//!   fields 9–11 the titles of the three-, four- and five-character code.
//!   UTF-8 or ISO 8859-1.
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

/// Whether a line looks like a record of the BfArM `kodes.txt` file.
fn is_bfarm_line(line: &str) -> bool {
    let mut f = line.split(';');
    matches!(f.next(), Some("3" | "4" | "5"))
        && matches!(f.next(), Some("T" | "N"))
        && line.split(';').count() >= 11
}

/// UTF-8 if valid, otherwise ISO 8859-1 (older BfArM files).
fn decode_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_owned(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

/// "icd10gm2026syst_kodes" → "ICD-10-GM 2026".
fn version_from_name(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let i = lower.find("icd10gm")? + "icd10gm".len();
    let year = lower.get(i..i + 4)?;
    year.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| format!("ICD-10-GM {year}"))
}

/// Parses the BfArM `kodes.txt` file (P3-08).
pub fn parse_bfarm_txt(text: &str, fallback_version: &str) -> Result<IcdCatalog, IcdError> {
    let mut codes = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        if !is_bfarm_line(line) {
            return Err(IcdError::Csv {
                line: i + 1,
                message: "Kein Datensatz der BfArM-Datei „kodes.txt“".into(),
            });
        }
        let f: Vec<&str> = line.split(';').collect();
        let code = f[5].trim().trim_end_matches(".-");
        if !is_valid_code(code) {
            return Err(IcdError::Csv {
                line: i + 1,
                message: format!("Ungültiger Kode „{code}“"),
            });
        }
        // The most specific title: five-, then four-, then three-character.
        let title = f[8..11]
            .iter()
            .rev()
            .map(|t| t.trim())
            .find(|t| !t.is_empty())
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        codes.push(IcdCode {
            code: code.to_owned(),
            title: title.to_owned(),
            terminal: f[1] == "T",
        });
    }
    let version =
        version_from_name(fallback_version).unwrap_or_else(|| fallback_version.to_owned());
    finish(version, codes)
}

/// Detects the format from the first bytes and parses.
pub fn parse_any(bytes: &[u8], fallback_version: &str) -> Result<IcdCatalog, IcdError> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    if head.starts_with('<') {
        parse_claml(bytes)
    } else if head.lines().next().is_some_and(is_bfarm_line) {
        parse_bfarm_txt(&decode_text(bytes), fallback_version)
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

    /// Lines in the layout of `icd10gm2026syst_kodes.txt` (synthetic titles
    /// where the real ones are not needed; trailing fields shortened).
    const KODES_TXT: &str = "3;N;X;01;A00;A00.-;A00;A00;Cholera;;;V;V;1-002;1-001;3-003;4-002;;;9;9;9999;9999;9;J;J;J;J\r
4;T;X;01;A00;A00.0;A00.0;A000;Cholera;Cholera durch Vibrio cholerae O:1, Biovar cholerae;;P;P;1-002;1-001\r
3;N;X;13;M50;M54.-;M54;M54;Rückenschmerzen;;;V;V\r
4;T;X;13;M50;M54.5;M54.5;M545;Rückenschmerzen;Kreuzschmerz;;P;P\r
4;N;X;05;F40;F43.2;F43.2;F432;Reaktionen auf schwere Belastungen;Anpassungsstörungen;;P;P\r
5;T;X;05;F40;F43.21;F43.21;F4321;Reaktionen auf schwere Belastungen;Anpassungsstörungen;Längere depressive Reaktion;P;P\r
";

    #[test]
    fn parses_bfarm_txt() {
        let c = parse_any(KODES_TXT.as_bytes(), "icd10gm2026syst_kodes").unwrap();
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
                ("F43.2", "Anpassungsstörungen", false),
                ("F43.21", "Längere depressive Reaktion", true),
                ("M54", "Rückenschmerzen", false),
                ("M54.5", "Kreuzschmerz", true),
            ]
        );
    }

    #[test]
    fn bfarm_txt_in_latin1_and_bad_lines() {
        let latin1: Vec<u8> = KODES_TXT
            .chars()
            .map(|c| u8::try_from(u32::from(c)).unwrap())
            .collect();
        let c = parse_any(&latin1, "x").unwrap();
        assert!(c.codes.iter().any(|c| c.title == "Rückenschmerzen"));
        assert_eq!(c.version, "x");
        let broken = format!("{KODES_TXT}Kapitel;Titel\n");
        assert!(matches!(
            parse_any(broken.as_bytes(), "x"),
            Err(IcdError::Csv { line: 7, .. })
        ));
    }

    #[test]
    fn version_from_file_name() {
        assert_eq!(
            version_from_name("icd10gm2026syst_kodes").as_deref(),
            Some("ICD-10-GM 2026")
        );
        assert_eq!(
            version_from_name("Icd10Gm2025Syst"),
            Some("ICD-10-GM 2025".into())
        );
        assert_eq!(version_from_name("icd10gm"), None);
        assert_eq!(version_from_name("liste"), None);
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
            let _ = parse_bfarm_txt(&decode_text(&bytes), "v");
        }

        #[test]
        fn bfarm_lines_with_random_fields_never_panic(fields in proptest::collection::vec("[^;\\n]{0,12}", 0..14)) {
            let line = format!("4;T;{}", fields.join(";"));
            let _ = parse_any(line.as_bytes(), "icd10gm");
        }

        #[test]
        fn claml_with_random_labels_never_panics(label in ".{0,200}") {
            let xml = format!(r#"<ClaML><Class code="A00" kind="category"><Rubric kind="preferred"><Label>{label}</Label></Rubric></Class></ClaML>"#);
            let _ = parse_claml(xml.as_bytes());
        }
    }
}
