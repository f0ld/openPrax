//! Privatrezept and Empfehlung as PDF (P6-07, spec phase 6, 3.3 and 5.4).
//!
//! The same data gives the same bytes, so the preview is the later sheet
//! (REQ-RX-8).

use serde::{Deserialize, Serialize};

use crate::{DocError, world};

/// One item as printed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SheetRow {
    pub name: String,
    /// "Tropfen, 50 ml"
    pub detail: String,
    pub maker: String,
    pub pzn: String,
    /// Number of packs, or empty.
    pub quantity: String,
    /// Of a Rezeptur, else empty.
    pub composition: String,
    pub instructions: String,
    /// The fixed sentence for prescription-only items, or empty.
    pub notice: String,
}

/// A sheet. Every text is printed as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SheetDoc {
    /// "Privatrezept" or "Empfehlung"
    pub heading: String,
    /// "a6", "a5" or "a4"
    pub paper: String,
    /// In the corner of an A4 page, with lines to cut along.
    pub on_a4: bool,
    pub date: String,
    pub practice: String,
    /// The person who signs.
    pub signer: String,
    pub profession: String,
    pub address: String,
    pub phone: String,
    /// First and last name.
    pub patient: String,
    pub birth_date: String,
    /// Empty unless it is wanted.
    pub patient_address: String,
    pub items: Vec<SheetRow>,
    pub note: String,
}

pub fn sheet_pdf(doc: &SheetDoc) -> Result<Vec<u8>, DocError> {
    world::render(
        include_str!("../templates/rezept.typ"),
        &serde_json::to_vec(doc)?,
    )
    .map_err(|e| match e {
        DocError::Template(m) if m.contains("no room on the paper") => DocError::NoRoom,
        e => e,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_text::{Letter, PageText, pages};

    fn sheet(paper: &str) -> SheetDoc {
        SheetDoc {
            heading: "Privatrezept".into(),
            paper: paper.into(),
            date: "24.12.2026".into(),
            practice: "Naturheilpraxis Sonnenblume".into(),
            signer: "Erika Musterfrau".into(),
            profession: "Heilpraktikerin".into(),
            address: "Lindenstraße 1, 12345 Musterstadt".into(),
            phone: "0123 45678".into(),
            patient: "Anna Müller".into(),
            birth_date: "12.03.1980".into(),
            items: vec![
                SheetRow {
                    name: "Mittel A".into(),
                    detail: "Tropfen, 50 ml".into(),
                    maker: "Beispiel GmbH".into(),
                    pzn: "01234562".into(),
                    quantity: "2".into(),
                    instructions: "3 x täglich 20 Tropfen vor dem Essen".into(),
                    ..SheetRow::default()
                },
                SheetRow {
                    name: "Salbe zum Einreiben".into(),
                    quantity: "1".into(),
                    composition: "Stoff X 5,0\nStoff Y 2,5\nGrundlage ad 100,0".into(),
                    instructions: "abends dünn auftragen".into(),
                    ..SheetRow::default()
                },
            ],
            note: "Bitte kühl lagern.".into(),
            ..SheetDoc::default()
        }
    }
    /// Names, addresses and texts as long as the program lets them be, and more
    /// items than fit on one page.
    fn long(paper: &str) -> SheetDoc {
        let words = "Für äußerst lange Bezeichnungen gemäß § 1 Abs. 2 ½ Größe ";
        let mut doc = sheet(paper);
        doc.practice = "Gemeinschaftspraxis für Naturheilkunde und Osteopathie am \
                        Sonnenblumenplatz in Musterstadt an der Beispielach"
            .into();
        doc.signer = "Erika-Friederike Musterfrau-Beispielhausen".into();
        doc.profession = "Heilpraktikerin, beschränkt auf das Gebiet der Physiotherapie".into();
        doc.address =
            "Lindenstraße 1a, Hinterhaus, 2. Stock, 12345 Musterstadt-Beispielhausen".into();
        doc.patient = "Maximiliane Leopoldine Freifrau von Musterhausen-Beispielstein".into();
        doc.patient_address = "Rosenweg 12b, 98765 Beispielstadt an der Musterach".into();
        doc.note = format!("{words}\nZweite Zeile\n\nNach einer leeren Zeile");
        let full = SheetRow {
            name: words.repeat(4),
            detail: "Lösung zum Einnehmen, 10 x 100 ml".into(),
            maker: "Beispiel Arzneimittel Vertriebsgesellschaft mbH & Co. KG".into(),
            pzn: "01234562".into(),
            quantity: "99".into(),
            composition: String::new(),
            instructions: format!("{}\n- morgens\n- abends", words.repeat(5)),
            notice: "Verschreibungspflichtig – bitte ärztlich verordnen lassen.".into(),
        };
        doc.items = (0..12).map(|_| doc.items[0].clone()).collect();
        doc.items[1] = full;
        doc.items[2] = SheetRow {
            name: "X".repeat(200),
            instructions: "Y".repeat(300),
            composition: "Stoff 1,0\n".repeat(60),
            ..SheetRow::default()
        };
        doc
    }

    fn save(name: &str, pdf: &[u8]) {
        if let Ok(dir) = std::env::var("OPENPRAX_DOCS_OUT") {
            std::fs::write(format!("{dir}/{name}.pdf"), pdf).unwrap();
        }
    }

    /// Lengths in mm, the smallest letters in pt.
    struct Size {
        paper: &'static str,
        width: f64,
        height: f64,
        margin: f64,
        /// Free for the stamp and the signature.
        sign: f64,
        smallest: f64,
    }

    const SIZES: [Size; 3] = [
        Size {
            paper: "a6",
            width: 105.0,
            height: 148.0,
            margin: 8.0,
            sign: 14.0,
            smallest: 9.0,
        },
        Size {
            paper: "a5",
            width: 148.0,
            height: 210.0,
            margin: 13.0,
            sign: 20.0,
            smallest: 10.0,
        },
        Size {
            paper: "a4",
            width: 210.0,
            height: 297.0,
            margin: 20.0,
            sign: 26.0,
            smallest: 10.0,
        },
    ];
    const MM: f64 = 72.0 / 25.4;

    fn is_near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.5
    }

    /// Where the line for the signature is, from the top.
    fn signature_line(page: &PageText) -> f64 {
        let label = page
            .letters
            .iter()
            .filter(|l| l.text == "S")
            .map(|l| l.at.y)
            .fold(0.0, f64::max);
        page.shapes
            .iter()
            .map(|r| r.y0)
            .filter(|y| *y < label)
            .fold(0.0, f64::max)
    }

    /// Two letters of different lines that touch each other.
    fn collision(page: &PageText) -> Option<(&Letter, &Letter)> {
        let seen: Vec<&Letter> = page
            .letters
            .iter()
            .filter(|l| !l.text.trim().is_empty())
            .collect();
        seen.iter().enumerate().find_map(|(i, a)| {
            seen[i + 1..].iter().find_map(|b| {
                let (dx, dy) = ((a.at.x - b.at.x).abs(), (a.at.y - b.at.y).abs());
                let same_line = dy < 0.5;
                let touch = if same_line {
                    dx < 0.1 * a.size.min(b.size)
                } else {
                    dx < 0.3 * a.size && dy < 0.75 * a.size.min(b.size)
                };
                touch.then_some((*a, *b))
            })
        })
    }

    #[test]
    fn req_rx_6_the_sheet_says_this_and_nothing_else() {
        for Size { paper, .. } in SIZES {
            let pdf = sheet_pdf(&sheet(paper)).unwrap();
            save(&format!("rezept-{paper}"), &pdf);
            let pages = pages(&pdf);
            assert_eq!(pages.len(), 1, "{paper}");
            assert_eq!(
                pages[0].text(),
                "Privatrezept 24.12.2026\n\
                 Naturheilpraxis Sonnenblume\n\
                 Erika Musterfrau, Heilpraktikerin\n\
                 Lindenstraße 1, 12345 Musterstadt\n\
                 Telefon 0123 45678\n\
                 für Anna Müller, geboren am 12.03.1980\n\
                 1.Mittel A Anzahl 2\n\
                 Tropfen, 50 ml · Beispiel GmbH · PZN 01234562\n\
                 Anwendung: 3 x täglich 20 Tropfen vor dem Essen\n\
                 2.Salbe zum Einreiben Anzahl 1\n\
                 Rezeptur:\n\
                 Stoff X 5,0\n\
                 Stoff Y 2,5\n\
                 Grundlage ad 100,0\n\
                 Anwendung: abends dünn auftragen\n\
                 Hinweis: Bitte kühl lagern.\n\
                 Stempel Unterschrift\n\
                 Erika Musterfrau",
                "{paper}"
            );
        }
    }

    #[test]
    fn a_recommendation_prints_the_sentence_and_the_address() {
        let mut doc = sheet("a6");
        doc.heading = "Empfehlung".into();
        doc.patient_address = "Rosenweg 12, 12345 Musterstadt".into();
        doc.items[0].quantity.clear();
        doc.items[0].notice = "Verschreibungspflichtig – bitte ärztlich verordnen lassen.".into();
        let pdf = sheet_pdf(&doc).unwrap();
        save("empfehlung-a6", &pdf);
        let text = pages(&pdf)[0].flat();
        assert!(text.starts_with("Empfehlung 24.12.2026"), "{text}");
        assert!(text.contains("geboren am 12.03.1980 Rosenweg 12, 12345 Musterstadt 1.M"));
        assert!(text.contains("1.Mittel A Tropfen"), "{text}");
        assert!(text.contains("bitte ärztlich verordnen lassen. 2."));
    }

    /// The preview is the later sheet only if the bytes are the same.
    #[test]
    fn req_rx_8_the_same_data_gives_the_same_bytes() {
        let first = sheet_pdf(&long("a5")).unwrap();
        // The time in a PDF would have one second as its smallest step.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert!(first == sheet_pdf(&long("a5")).unwrap());
    }

    #[test]
    fn req_rx_10_typed_text_is_text_and_no_markup() {
        let mut doc = sheet("a5");
        doc.note = "A    1\nB".into();
        doc.items[0].name = "#strong[x] $y$ *z* <mark> \\ // @a".into();
        doc.items[0].instructions = "½ Tablette – „morgens“ … ≥ 5 °C → μg α ✓".into();
        let text = pages(&sheet_pdf(&doc).unwrap())[0].flat();
        assert!(
            text.contains("#strong[x] $y$ *z* <mark> \\ // @a"),
            "{text}"
        );
        assert!(
            text.contains("½ Tablette – „morgens“ … ≥ 5 °C → μg α ✓"),
            "{text}"
        );
    }

    #[test]
    fn req_rx_12_long_texts_are_complete_and_nothing_overlaps() {
        for size in SIZES {
            let Size {
                paper,
                width,
                height,
                margin,
                smallest,
                sign,
            } = size;
            let doc = long(paper);
            let pdf = sheet_pdf(&doc).unwrap();
            save(&format!("lang-{paper}"), &pdf);
            let pages = pages(&pdf);
            let count = pages.len();
            assert!(count > 1);
            for (i, page) in pages.iter().enumerate() {
                let what = format!("{paper}, page {}", i + 1);
                let number = format!("Seite {} von {count}", i + 1);
                assert!(is_near(page.width, width * MM) && is_near(page.height, height * MM));
                assert!(collision(page).is_none(), "{what}: {:?}", collision(page));
                for l in &page.letters {
                    assert!(l.size > smallest - 0.01, "{what}: {l:?}");
                    let (x, y) = (l.at.x / MM, l.at.y / MM);
                    assert!(x > margin - 0.1 && y > margin, "{what}: {l:?}");
                    if !l.text.trim().is_empty() {
                        assert!(
                            x < width - margin && y < height - margin + 0.1,
                            "{what}: {l:?}"
                        );
                    }
                }
                // Threat T56: a page alone still says who, for whom and when.
                let text = page.flat();
                for part in [
                    &doc.heading,
                    &doc.date,
                    &doc.practice,
                    &doc.signer,
                    &doc.profession,
                    &doc.address,
                    "Telefon 0123 45678",
                    "geboren am 12.03.1980",
                    &number,
                    "Unterschrift",
                ] {
                    assert!(contains_words(&text, part), "{what}: {part} in {text}");
                }
                // The space for the stamp and the signature is empty.
                let line = signature_line(page);
                let above = page
                    .letters
                    .iter()
                    .filter(|l| l.at.y < line)
                    .map(|l| l.at.y)
                    .fold(0.0, f64::max);
                assert!(line - above > sign * MM, "{what}: {above} {line}");
            }
            let all = pages.iter().map(PageText::flat).collect::<String>();
            assert_eq!(all.matches("Stoff 1,0").count(), 60, "{paper}");
            assert_eq!(all.matches('X').count(), 200, "{paper}");
            assert_eq!(all.matches('Y').count(), 300, "{paper}");
            assert_eq!(all.matches("PZN 01234562").count(), 11, "{paper}");
            assert_eq!(all.matches("Größe").count(), 10, "{paper}");
            for n in 1..=12 {
                assert!(all.contains(&format!("{n}.")), "{paper}: {n}");
            }
        }
    }

    #[test]
    fn req_rx_12_every_word_of_twelve_long_items_is_printed() {
        let mut doc = sheet("a6");
        let words = |item: usize| (0..38).map(move |w| format!("{item:02}wort{w:02}"));
        doc.items = (0..12)
            .map(|i| SheetRow {
                name: format!("Mittel {i}"),
                instructions: words(i).collect::<Vec<_>>().join(" "),
                ..SheetRow::default()
            })
            .collect();
        assert!(doc.items[0].instructions.len() >= 300);
        let pages = pages(&sheet_pdf(&doc).unwrap());
        assert!(pages.len() > 1);
        let all: Vec<String> = pages.iter().map(PageText::flat).collect();
        for word in (0..12).flat_map(words) {
            assert_eq!(all.iter().filter(|p| p.contains(&word)).count(), 1);
        }
        for (i, page) in all.iter().enumerate() {
            let number = format!("Seite {} von {}", i + 1, all.len());
            for part in ["Anna Müller", "12.03.1980", "24.12.2026", &number] {
                assert!(page.contains(part), "{part}: {page}");
            }
        }
        // An item that fits on a page is not torn.
        for i in 0..12 {
            let (first, last) = (format!("{i:02}wort00"), format!("{i:02}wort37"));
            assert!(all.iter().any(|p| p.contains(&first) && p.contains(&last)));
        }
    }

    /// Whether all words of `part` stand on the page. Columns next to each
    /// other mix the order.
    fn contains_words(text: &str, part: &str) -> bool {
        part.split_whitespace().all(|w| text.contains(w))
    }

    #[test]
    fn free_space_is_struck_through() {
        for size in SIZES {
            for page in pages(&sheet_pdf(&long(size.paper)).unwrap()) {
                let end = signature_line(&page) - size.sign * MM;
                let last = page
                    .letters
                    .iter()
                    .filter(|l| l.at.y < end)
                    .map(|l| l.at.y)
                    .fold(0.0, f64::max);
                let struck = page.shapes.iter().any(|r| {
                    r.y0 - last < 20.0
                        && end - r.y1 < 15.0
                        && r.y1 < end
                        && r.x1 - r.x0 > (size.width - 2.0 * size.margin - 1.0) * MM
                });
                // Three lines at most, where an item goes on on the next page.
                assert!(struck || end - last < 45.0, "{}: {last} {end}", size.paper);
            }
        }
    }

    #[test]
    fn a_small_sheet_stands_in_the_corner_of_an_a4_page() {
        for paper in ["a6", "a5"] {
            let mut doc = sheet(paper);
            let small = pages(&sheet_pdf(&doc).unwrap()).remove(0);
            doc.on_a4 = true;
            let pdf = sheet_pdf(&doc).unwrap();
            save(&format!("auf-a4-{paper}"), &pdf);
            let big = pages(&pdf).remove(0);
            assert!(is_near(big.width, 210.0 * MM) && is_near(big.height, 297.0 * MM));
            let on_sheet: Vec<&Letter> = big
                .letters
                .iter()
                .filter(|l| l.at.x < small.width && l.at.y < small.height)
                .collect();
            assert_eq!(on_sheet.len(), small.letters.len(), "{paper}");
            // Same size and place, so it can be cut out.
            for l in &small.letters {
                assert!(
                    on_sheet.iter().any(|b| b.text == l.text
                        && is_near(b.at.x, l.at.x)
                        && is_near(b.at.y, l.at.y)
                        && is_near(b.size, l.size)),
                    "{paper}: {l:?}"
                );
            }
            for (at, len) in [(small.width, small.height), (small.height, small.width)] {
                assert!(
                    big.shapes
                        .iter()
                        .any(|r| (is_near(r.x0, at) && is_near(r.y1 - r.y0, len))
                            || (is_near(r.y0, at) && is_near(r.x1 - r.x0, len))),
                    "{paper}: {:?}",
                    big.shapes
                );
            }
        }
    }

    #[test]
    fn a_head_that_needs_the_whole_page_is_refused() {
        let mut doc = sheet("a6");
        doc.address = "Lindenstraße 1\n".repeat(20);
        assert!(matches!(sheet_pdf(&doc), Err(DocError::NoRoom)));
        doc.paper = "a4".into();
        sheet_pdf(&doc).unwrap();
    }
}
