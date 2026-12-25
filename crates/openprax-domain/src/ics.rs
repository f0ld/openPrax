//! The calendar file for other programs, e.g. the phone (P5-19, REQ-CAL-14,
//! RFC 5545).
//!
//! It tells when a practitioner is busy and nothing else. The types below have
//! no place for a name, a type or a note, so none can get into the file by
//! mistake. All text is fixed, therefore nothing has to be escaped and no line
//! gets near the 75 octets after which it would have to be folded.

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
}

/// How every file of ours begins.
pub const HEAD: &str = "BEGIN:VCALENDAR\r\n\
     VERSION:2.0\r\n\
     PRODID:-//openPrax//Kalender//DE\r\n";

/// Writes the file. `now` is when it was made.
#[must_use]
pub fn write(busy: &[Busy], now: Timestamp) -> String {
    // In UTC, so that the file needs no rules for summer time.
    let utc = |t: Timestamp| t.to_zoned(TimeZone::UTC).strftime("%Y%m%dT%H%M%SZ");
    let mut out = format!("{HEAD}CALSCALE:GREGORIAN\r\nX-WR-CALNAME:Praxis\r\n");
    for b in busy {
        let uid: String = b.uid.chars().filter(char::is_ascii_alphanumeric).collect();
        let _ = write!(
            out,
            "BEGIN:VEVENT\r\n\
             UID:{uid}@openprax\r\n\
             DTSTAMP:{}\r\n\
             DTSTART:{}\r\n\
             DTEND:{}\r\n\
             SUMMARY:Belegt\r\n\
             CLASS:PRIVATE\r\n\
             TRANSP:OPAQUE\r\n\
             END:VEVENT\r\n",
            utc(now),
            utc(b.start),
            utc(b.end),
        );
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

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
}
