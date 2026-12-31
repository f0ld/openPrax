//! The calendar file for other programs, e.g. the phone (P5-19, REQ-CAL-14,
//! RFC 5545).
//!
//! It tells when a practitioner is busy and, only if the practice chose so
//! (owner's decision of 2026-12-27, A-31), the name of the person. The types
//! below have no place for a type, a note, a number or a room, so none can get
//! into the file by mistake. The one text that is not fixed is the name; it is
//! escaped (RFC 5545, 3.3.11) and folded (3.1) here, and nowhere else.

use std::fmt::Write as _;

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Time that is taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Busy {
    /// The same for the same appointment in every file, and no hint at which
    /// one it is: letters and digits only.
    pub uid: String,
    pub start: Timestamp,
    pub end: Timestamp,
    /// Whose appointment it is, only if the file is meant to name people. The
    /// caller leaves it out for a blocked record and a blocked time; without
    /// one the entry reads „Belegt“.
    pub name: Option<String>,
}

/// How every file of ours begins.
pub const HEAD: &str = "BEGIN:VCALENDAR\r\n\
     VERSION:2.0\r\n\
     PRODID:-//openPrax//Kalender//DE\r\n";

/// Writes the file. `now` is when it was made.
#[must_use]
pub fn write(busy: &[Busy], now: Timestamp) -> String {
    let mut out = format!("{HEAD}CALSCALE:GREGORIAN\r\nX-WR-CALNAME:Praxis\r\n");
    for b in busy {
        event(&mut out, b, now);
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

/// One entry for a calendar at a provider (REQ-CAL-19): there every entry is a
/// file of its own (RFC 4791, 4.1). It says the same as in the file.
#[must_use]
pub fn write_one(busy: &Busy, now: Timestamp) -> String {
    let mut out = format!("{HEAD}CALSCALE:GREGORIAN\r\n");
    event(&mut out, busy, now);
    out.push_str("END:VCALENDAR\r\n");
    out
}

fn event(out: &mut String, b: &Busy, now: Timestamp) {
    // In UTC, so that the file needs no rules for summer time.
    let utc = |t: Timestamp| t.to_zoned(TimeZone::UTC).strftime("%Y%m%dT%H%M%SZ");
    let uid: String = b.uid.chars().filter(char::is_ascii_alphanumeric).collect();
    let _ = write!(
        out,
        "BEGIN:VEVENT\r\n\
         UID:{uid}@openprax\r\n\
         DTSTAMP:{}\r\n\
         DTSTART:{}\r\n\
         DTEND:{}\r\n\
         {}\
         CLASS:PRIVATE\r\n\
         TRANSP:OPAQUE\r\n\
         END:VEVENT\r\n",
        utc(now),
        utc(b.start),
        utc(b.end),
        summary(b.name.as_deref()),
    );
}

/// The line „SUMMARY“ with its line break.
fn summary(name: Option<&str>) -> String {
    // Any control character would end the line or start another one.
    let clean: String = name
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_control() || c == '\u{2028}' || c == '\u{2029}' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        return "SUMMARY:Belegt\r\n".to_owned();
    }
    let escaped = clean.chars().map(|c| match c {
        '\\' | ';' | ',' => format!("\\{c}"),
        c => c.to_string(),
    });
    let units = "SUMMARY:".chars().map(String::from).chain(escaped);
    let mut out = String::new();
    let mut octets = 0;
    for unit in units {
        // Never inside a character or an escape. The space of a continuation
        // line counts.
        if octets + unit.len() > MAX_LINE {
            out.push_str("\r\n ");
            octets = 1;
        }
        octets += unit.len();
        out.push_str(&unit);
    }
    out.push_str("\r\n");
    out
}

/// Longest line of a content line in octets, without the line break.
const MAX_LINE: usize = 75;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_cal_14_the_file_has_times_and_nothing_else() {
        let at = |s: &str| s.parse::<Timestamp>().unwrap();
        let busy = Busy {
            uid: "0a1b\r\nSUMMARY:x".into(),
            start: at("2027-05-07T07:30:00Z"),
            end: at("2027-05-07T08:15:00Z"),
            name: None,
        };
        let file = write(&[busy], at("2027-05-01T10:00:00Z"));
        let lines: Vec<&str> = file.split("\r\n").collect();
        assert_eq!(
            lines[5..14],
            [
                "BEGIN:VEVENT",
                "UID:0a1bSUMMARYx@openprax",
                "DTSTAMP:20270501T100000Z",
                "DTSTART:20270507T073000Z",
                "DTEND:20270507T081500Z",
                "SUMMARY:Belegt",
                "CLASS:PRIVATE",
                "TRANSP:OPAQUE",
                "END:VEVENT",
            ]
        );
        assert_eq!(lines[14..], ["END:VCALENDAR", ""]);
        assert!(!file.replace("\r\n", "").contains(['\r', '\n']));
    }

    fn busy(name: Option<&str>) -> Busy {
        let at = |s: &str| s.parse::<Timestamp>().unwrap();
        Busy {
            uid: "0a1b".into(),
            start: at("2027-05-07T07:30:00Z"),
            end: at("2027-05-07T08:15:00Z"),
            name: name.map(str::to_owned),
        }
    }

    fn file(name: Option<&str>) -> String {
        write(&[busy(name)], "2027-05-01T10:00:00Z".parse().unwrap())
    }

    /// The content lines of a file, as a program that reads it sees them.
    fn unfolded(file: &str) -> Vec<String> {
        file.replace("\r\n ", "")
            .split("\r\n")
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn req_cal_19_an_entry_at_a_provider_says_the_same_as_the_file() {
        let made = "2027-05-01T10:00:00Z".parse().unwrap();
        for name in [None, Some("Muster, Anna")] {
            let one = write_one(&busy(name), made);
            let same = file(name).replace("X-WR-CALNAME:Praxis\r\n", "");
            assert_eq!(one, same);
            assert!(!one.contains("METHOD"), "forbidden by RFC 4791, 4.1");
        }
    }

    /// What nobody switched on stays as it was, byte for byte.
    #[test]
    fn req_cal_14_without_a_name_the_file_is_the_old_one() {
        let old = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//openPrax//Kalender//DE\r\n\
            CALSCALE:GREGORIAN\r\nX-WR-CALNAME:Praxis\r\nBEGIN:VEVENT\r\n\
            UID:0a1b@openprax\r\nDTSTAMP:20270501T100000Z\r\nDTSTART:20270507T073000Z\r\n\
            DTEND:20270507T081500Z\r\nSUMMARY:Belegt\r\nCLASS:PRIVATE\r\nTRANSP:OPAQUE\r\n\
            END:VEVENT\r\nEND:VCALENDAR\r\n";
        assert_eq!(file(None), old);
        // Nothing to show counts as no name.
        for empty in ["", "  ", "\r\n\t"] {
            assert_eq!(file(Some(empty)), old, "{empty:?}");
        }
    }

    #[test]
    fn req_cal_14_a_name_is_the_summary_and_is_escaped() {
        let with = file(Some("Müller, Anna; geb. C\\D"));
        let lines = unfolded(&with);
        assert!(lines.contains(&"SUMMARY:Müller\\, Anna\\; geb. C\\\\D".to_owned()));
        assert!(!with.contains("Belegt"));
        // Nothing else of the file changed.
        let names: Vec<&str> = lines
            .iter()
            .map(|l| l.split([':', ';']).next().unwrap())
            .collect();
        let plain = file(None);
        let plain: Vec<&str> = plain
            .split("\r\n")
            .map(|l| l.split([':', ';']).next().unwrap())
            .collect();
        assert_eq!(names, plain);
    }

    /// Threat T49: a name can hold anything.
    #[test]
    fn t49_a_hostile_name_adds_no_line_and_no_property() {
        let hostile = [
            "Anna\r\nATTENDEE:mailto:x@example.org",
            "Anna\nSUMMARY:Mehr",
            "Anna\rEND:VEVENT\r\nBEGIN:VEVENT",
            "Anna\u{2028}ORGANIZER:x\u{85}URL:http://x",
            "Anna\\nURL:x",
            "Anna;X-EVIL=1:y",
            "Anna\u{0}\u{1b}[31m",
        ];
        let expected = unfolded(&file(None));
        for name in hostile {
            let lines = unfolded(&file(Some(name)));
            assert_eq!(lines.len(), expected.len(), "{name:?}");
            for (line, plain) in lines.iter().zip(&expected) {
                if !plain.starts_with("SUMMARY") {
                    assert_eq!(line, plain, "{name:?}");
                }
            }
            let summary = lines.iter().find(|l| l.starts_with("SUMMARY")).unwrap();
            assert!(
                !summary.contains(['\r', '\n', '\0', '\u{1b}', '\u{85}', '\u{2028}']),
                "{name:?}"
            );
            // Every unescaped separator would be a new parameter or value.
            let value = summary.strip_prefix("SUMMARY:").unwrap();
            let mut escaped = false;
            for c in value.chars() {
                assert!(escaped || !matches!(c, ';' | ','), "{name:?}: {value}");
                escaped = !escaped && c == '\\';
            }
            assert!(!escaped, "{name:?}: ends in a backslash");
        }
    }

    #[test]
    fn a_long_name_is_folded_at_75_octets_inside_no_character() {
        // Two-octet letters, so that a limit of 75 falls inside one of them,
        // and an escape that would be cut.
        let name = format!("{}, {}", "ä".repeat(60), "ß;".repeat(40));
        let with = file(Some(&name));
        for line in with.split("\r\n") {
            assert!(line.len() <= MAX_LINE, "{} octets: {line}", line.len());
        }
        let folded: Vec<&str> = with.split("\r\n").filter(|l| l.starts_with(' ')).collect();
        assert!(folded.len() >= 2, "{folded:?}");
        for line in folded {
            assert!(
                !line.ends_with('\\') || line.ends_with("\\\\"),
                "an escape was cut: {line}"
            );
        }
        let unfolded = unfolded(&with);
        let value = unfolded.iter().find(|l| l.starts_with("SUMMARY:")).unwrap();
        // Undoing the escapes gives the name back.
        let back = value["SUMMARY:".len()..]
            .replace("\\,", ",")
            .replace("\\;", ";");
        assert_eq!(back, name);
        // The name that fits in one line is not folded.
        assert!(!file(Some("Anna Muster")).contains("\r\n "));
    }
}
