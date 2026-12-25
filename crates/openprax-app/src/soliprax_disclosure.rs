//! What `SoliPrax` prints about one patient according to Art. 15 DSGVO, as a
//! PDF file (P3-21, `docs/import/soliprax.md`).
//!
//! It holds what the print file of the timeline lacks: history, findings,
//! medication and long-term diagnosis, and the birth date. The timeline is in
//! it as well, but without dates; it is not read from here.

use jiff::civil::Date;
use openprax_docs::pdf_text::TextLine;
use openprax_domain::patient::search_key;

use crate::csv_import::parse_date;
use crate::soliprax::place;

/// How the report begins.
const TITLE: &str = "Auskunft über gespeicherte Daten";
/// The timeline, without dates.
const JOURNAL: &str = "Journal";
/// The other parts of a record, as the program names them.
const SECTIONS: [&str; 8] = [
    "Anamnese",
    "Spontanbericht",
    "Gelenkter Bericht",
    "Klinische Untersuchung",
    "Befunde",
    "Therapien",
    "Medikation",
    "Dauerdiagnose",
];
/// Labels above the sections, their values to the right of them. One of them
/// is misspelt in the program.
const LABELS: [&str; 7] = [
    "Patient:",
    "Geburtsdatum:",
    "Versicherung:",
    "Abrechnungsart:",
    "Rechnungsemfänger:",
    "Rechnungsempfänger:",
    "Zusatzinfo:",
];
const EXTRA: &str = "Zusatzinfo";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Disclosure {
    /// „Erika Müller-Lüdenscheidt“, without „Frau“.
    pub name: String,
    pub birth_date: Option<Date>,
    pub street: String,
    pub country: String,
    pub postcode: String,
    pub city: String,
    pub insurer: String,
    pub printed: Option<Date>,
    /// Parts with a text, each with its heading.
    pub sections: Vec<(String, String)>,
    /// Whether it has a timeline, too.
    pub journal: bool,
}

/// Reads the lines of the report. `None` if they are something else.
#[must_use]
pub fn read_disclosure(lines: &[TextLine]) -> Option<Disclosure> {
    lines
        .iter()
        .take(5)
        .any(|l| l.text.starts_with(TITLE))
        .then_some(())?;
    let mut d = Disclosure {
        printed: lines.iter().find_map(|l| printed(lines, l)),
        ..Disclosure::default()
    };
    let lines: Vec<TextLine> = lines
        .iter()
        .filter(|l| !in_footer(lines, l))
        .flat_map(label_and_value)
        .collect();
    // Before that comes a letter to the patient.
    let start = lines.iter().position(|l| l.text == LABELS[0])?;
    let lines = &lines[start..];
    let margin = lines[0].left;
    let known = |l: &TextLine| {
        heading(lines, l, margin).is_some_and(|h| h == JOURNAL || SECTIONS.contains(&h))
    };
    let first = lines.iter().position(known).unwrap_or(lines.len());
    master_data(&mut d, &lines[..first]);
    if d.name.is_empty() {
        return None;
    }

    let mut parts: Vec<(&str, Vec<&TextLine>)> = Vec::new();
    for line in &lines[first..] {
        // In the timeline, a line can be called like a heading.
        let in_journal = parts.last().is_some_and(|(h, _)| *h == JOURNAL);
        match heading(lines, line, margin).filter(|_| !in_journal) {
            Some(h) => parts.push((h, Vec::new())),
            None => parts.last_mut()?.1.push(line),
        }
    }
    for (heading, lines) in parts {
        if heading == JOURNAL {
            d.journal = !lines.is_empty();
        } else if !lines.is_empty() {
            d.sections.push((heading.to_owned(), paragraphs(&lines)));
        }
    }
    Some(d)
}

/// A label and its value apart, even if there is hardly space between them.
fn label_and_value(line: &TextLine) -> Vec<TextLine> {
    let found = LABELS
        .iter()
        .find_map(|l| Some((*l, line.text.strip_prefix(l)?.trim())))
        .filter(|(_, value)| !value.is_empty());
    let Some((label, value)) = found else {
        return vec![line.clone()];
    };
    let part = |text: &str, left: f64| TextLine {
        text: text.to_owned(),
        left,
        ..line.clone()
    };
    vec![part(label, line.left), part(value, line.left + 100.0)]
}

/// A known heading at the margin, or one in bold type that practices or other
/// versions may have. It stands alone.
fn heading<'a>(lines: &[TextLine], line: &'a TextLine, margin: f64) -> Option<&'a str> {
    let text = line.text.as_str();
    let known = SECTIONS.contains(&text) || text == JOURNAL;
    let alone = || {
        let beside = |l: &&TextLine| l.page == line.page && (l.top - line.top).abs() < 1.5;
        lines.iter().filter(beside).count() == 1
    };
    let at_margin = (line.left - margin).abs() < 6.0;
    (at_margin && line.bold.unwrap_or(known) && alone()).then_some(text)
}

/// „Seite 1 von 3“ and what is at the same height.
fn in_footer(lines: &[TextLine], line: &TextLine) -> bool {
    lines
        .iter()
        .any(|l| l.page == line.page && (l.top - line.top).abs() < 3.0 && is_page_number(&l.text))
}

fn is_page_number(text: &str) -> bool {
    let words: Vec<&str> = text.split(' ').collect();
    matches!(words[..], ["Seite", a, "von", b] if [a, b].iter().all(|n| n.parse::<u32>().is_ok()))
}

/// „Dienstag, 1. Dezember 2026“ beside the page number.
fn printed(lines: &[TextLine], line: &TextLine) -> Option<Date> {
    const MONTHS: [&str; 12] = [
        "Januar",
        "Februar",
        "März",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ];
    in_footer(lines, line).then_some(())?;
    let (_, rest) = line.text.split_once(", ")?;
    let mut words = rest.split(' ');
    let day = words.next()?.strip_suffix('.')?.parse().ok()?;
    let name = words.next()?;
    let month = MONTHS.iter().position(|m| *m == name)? + 1;
    let year = words.next()?.parse().ok()?;
    Date::new(year, i8::try_from(month).ok()?, day).ok()
}

/// What stands above the sections. Nothing gets lost: text without a label
/// goes to the additional information.
fn master_data(d: &mut Disclosure, lines: &[TextLine]) {
    let mut found: Vec<(&str, Vec<&str>)> = vec![(EXTRA, Vec::new())];
    let is_label = |l: &TextLine| LABELS.contains(&l.text.as_str());
    let margin = lines.first().map_or(0.0, |l| l.left);
    for line in lines.iter().filter(|l| !is_label(l)) {
        // The value may be printed a little higher than its label.
        let label = lines
            .iter()
            .filter(|l| is_label(l) && (l.page, l.top - 4.0) <= (line.page, line.top))
            .max_by(|a, b| {
                (a.page, a.top)
                    .partial_cmp(&(b.page, b.top))
                    .expect("finite")
            })
            .filter(|_| line.left > margin + 20.0)
            .map_or(EXTRA, |l| l.text.trim_end_matches(':'));
        match found.iter_mut().find(|f| f.0 == label) {
            Some(f) => f.1.push(&line.text),
            None => found.push((label, vec![&line.text])),
        }
    }
    let values = |label: &str| {
        let known = found.iter().find(|f| f.0 == label);
        known.map_or(&[][..], |f| f.1.as_slice())
    };
    let one = |label: &str| values(label).join(" ");

    let patient = values("Patient");
    if let Some((name, address)) = patient.split_first() {
        let (first, rest) = name.split_once(' ').unwrap_or(("", name));
        let form = matches!(search_key(first).as_str(), "frau" | "herr" | "herrn");
        (if form { rest } else { name })
            .trim()
            .clone_into(&mut d.name);
        for line in address {
            if let Some((country, postcode, city)) = place(line) {
                country.clone_into(&mut d.country);
                postcode.clone_into(&mut d.postcode);
                city.clone_into(&mut d.city);
            } else if d.street.is_empty() {
                (*line).clone_into(&mut d.street);
            }
        }
    }
    d.birth_date = parse_date(&one("Geburtsdatum"));
    let insurer = one("Versicherung");
    if search_key(&insurer) != "unbekannt" {
        d.insurer = insurer;
    }
    let extra = values(EXTRA).join("\n");
    if !extra.is_empty() {
        d.sections.push((EXTRA.to_owned(), extra));
    }
}

/// Lines as printed, an empty one where the report leaves space.
fn paragraphs(lines: &[&TextLine]) -> String {
    let mut out = String::new();
    let mut last: Option<&TextLine> = None;
    for line in lines {
        if let Some(l) = last {
            let step = line.top - l.top;
            if l.page == line.page && step.abs() < 3.0 {
                out.push(' ');
            } else {
                out.push('\n');
                if l.page == line.page && step > 19.0 {
                    out.push('\n');
                }
            }
        }
        out.push_str(&line.text);
        last = Some(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use openprax_docs::pdf_text::pdf_lines;

    use super::*;

    /// Written by `make.py`; everybody in it is invented.
    const FILE: &[u8] = include_bytes!("../tests/fixtures/soliprax/auskunft.pdf");

    #[test]
    fn the_parts_of_a_record_come_with_their_headings() {
        let d = read_disclosure(&pdf_lines(FILE).unwrap()).unwrap();
        assert_eq!(d.name, "Erika Müller-Lüdenscheidt");
        assert_eq!(d.birth_date, Some(date(1961, 3, 7)));
        assert_eq!(
            [&d.street, &d.country, &d.postcode, &d.city, &d.insurer],
            ["Musterweg 1a", "DE", "12345", "Musterstadt", "Musterkasse"]
        );
        assert_eq!(d.printed, Some(date(2026, 12, 1)));
        let sections: Vec<(&str, &str)> = d.sections.iter().map(|(h, t)| (&**h, &**t)).collect();
        assert_eq!(
            sections,
            [
                (
                    "Anamnese",
                    "Kopfschmerzen seit 2019, meist abends\nVater: Bluthochdruck"
                ),
                ("Spontanbericht", "Schläft schlecht ein."),
                (
                    "Befunde",
                    "5.3.2025:\nLabor: Eisen niedrig\n12.6.2025:\nLabor: Eisen im Normbereich"
                ),
                ("Medikation", "Eisen 1–0–0"),
                // „Hobbys“ is not known, and the file does not say it is bold.
                ("Dauerdiagnose", "Migräne\nHobbys\nSingt im Chor."),
            ]
        );
        assert!(d.journal);
    }

    #[test]
    fn bold_type_decides_where_it_is_known() {
        let mut lines = pdf_lines(FILE).unwrap();
        for l in &mut lines {
            let label = LABELS.iter().any(|label| l.text.starts_with(label));
            l.bold = Some(
                label || ["Hobbys", JOURNAL].contains(&&*l.text) || SECTIONS.contains(&&*l.text),
            );
        }
        // Somebody wrote the word into the text.
        let at = lines.iter().position(|l| l.text == "Migräne").unwrap();
        lines[at].text = "Befunde".into();
        let d = read_disclosure(&lines).unwrap();
        let seen = |h: &str| d.sections.iter().find(|s| s.0 == h).map(|s| &*s.1);
        assert_eq!(seen("Dauerdiagnose"), Some("Befunde"));
        assert_eq!(seen("Hobbys"), Some("Singt im Chor."));
        assert_eq!(d.sections.len(), 6, "no label became a heading");
        assert_eq!(d.name, "Erika Müller-Lüdenscheidt");
    }

    #[test]
    fn text_without_a_known_label_is_kept() {
        let mut lines = pdf_lines(FILE).unwrap();
        let at = lines.iter().position(|l| l.text == "Zusatzinfo:").unwrap();
        let like = |text: &str, left: f64, top: f64| TextLine {
            text: text.into(),
            left,
            top: lines[at].top + top,
            ..lines[at].clone()
        };
        let more = [
            like("Kommt lieber morgens", 179.0, 0.0),
            like("Hund heißt Bello", 71.0, 3.0),
        ];
        let rest = lines.split_off(at + 1);
        lines.extend(more.into_iter().chain(rest));
        let d = read_disclosure(&lines).unwrap();
        assert_eq!(
            d.sections[0],
            (
                "Zusatzinfo".into(),
                "Kommt lieber morgens\nHund heißt Bello".into()
            )
        );
        assert_eq!(d.birth_date, Some(date(1961, 3, 7)));
    }

    #[test]
    fn other_documents_are_not_taken_for_one() {
        assert_eq!(read_disclosure(&[]), None);
        let mut lines = pdf_lines(FILE).unwrap();
        lines[0].text = "Rechnung".into();
        assert_eq!(read_disclosure(&lines), None);
        // The report without a patient.
        let mut lines = pdf_lines(FILE).unwrap();
        lines.retain(|l| l.text != "Patient:");
        assert_eq!(read_disclosure(&lines), None);
    }
}
