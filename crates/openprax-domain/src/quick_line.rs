//! The line for an appointment, typed while on the phone (P5-12):
//! „mo 14:30 müller 60 erstgespräch“. The order does not matter.
//!
//! Every word ends up somewhere the user can see it: in a field, in a question,
//! or in the search for the person. What can mean two things is asked, never
//! guessed, and nothing is saved from here.

use jiff::civil::{Date, Weekday};
use jiff::{Span, ToSpan};

use crate::calendar::MIN_MINUTES;
use crate::patient::search_key;
use crate::typed::{
    Dotted, Towards, clear_time, day_and_month, dotted_day, fits_weekday, hour, joined_time,
    length_with_unit, next_weekday, parse_weekday, relative_day, time_or_day, weekday_name,
};

/// Longest length that a bare number can mean.
const MAX_BARE_MINUTES: u16 = 480;
/// A word that is only the beginning of the name of a type.
const SHORTEST_PREFIX: usize = 4;

/// What can be named in the line, by the names the practice uses.
#[derive(Debug, Clone, Default)]
pub struct Names {
    pub types: Vec<String>,
    pub persons: Vec<String>,
    pub rooms: Vec<String>,
}

/// The parts of an appointment the line can fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Day,
    Start,
    Length,
    Type,
    Person,
    Room,
}

/// What the line says. An index is one of [`Names`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuickLine {
    pub day: Option<Date>,
    pub start: Option<u16>,
    pub minutes: Option<u16>,
    pub type_index: Option<usize>,
    pub person: Option<usize>,
    pub room: Option<usize>,
    /// Everything else, as typed: whom the appointment is for.
    pub who: String,
    /// What has to be asked, by the part it is about.
    pub questions: Vec<(Part, String)>,
}

/// Where a word went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Part(Part),
    /// „Uhr“, „Herr“: says nothing on its own.
    Filler,
}

struct Word<'a> {
    text: &'a str,
    /// Without case, accents and punctuation.
    key: String,
    role: Option<Role>,
}

impl Word<'_> {
    /// As typed, without the comma between two parts.
    fn bare(&self) -> &str {
        self.text.trim_end_matches([',', ';'])
    }
}

struct Reader<'a> {
    words: Vec<Word<'a>>,
    today: Date,
    line: QuickLine,
    weekday: Option<Weekday>,
    /// „in 2 Wochen“, „nächste Woche“: weeks after this one, and whether a
    /// weekday has to say which day.
    weeks: Option<(i64, bool)>,
}

/// Reads the line. It never fails: what is not understood is in `who`.
#[must_use]
pub fn read(line: &str, names: &Names, today: Date) -> QuickLine {
    let words = line
        .split_whitespace()
        .map(|text| Word {
            text,
            key: search_key(text),
            role: None,
        })
        .collect();
    let mut r = Reader {
        words,
        today,
        line: QuickLine::default(),
        weekday: None,
        weeks: None,
    };
    r.rooms(&names.rooms);
    r.with(&names.persons);
    r.days();
    r.clear_times();
    r.numbers();
    r.types(&names.types);
    r.finish_day();
    r.who();
    r.only_what_is_clear();
    r.line
}

impl Reader<'_> {
    fn free(&self, i: usize) -> bool {
        self.words.get(i).is_some_and(|w| w.role.is_none())
    }

    /// The word at `i` if nothing has claimed it yet, without punctuation.
    fn key(&self, i: usize) -> &str {
        if self.free(i) { &self.words[i].key } else { "" }
    }

    fn take(&mut self, i: usize, count: usize, role: Role) {
        for w in self.words.iter_mut().skip(i).take(count) {
            w.role = Some(role);
        }
    }

    fn ask(&mut self, part: Part, question: impl Into<String>) {
        self.line.questions.push((part, question.into()));
    }

    fn free_words(&self) -> Vec<usize> {
        (0..self.words.len()).filter(|&i| self.free(i)).collect()
    }

    // --- Room and practitioner ----------------------------------------------

    /// A room only by its whole name: „Raum 1“ contains a number.
    fn rooms(&mut self, rooms: &[String]) {
        let mut names: Vec<(usize, String)> = rooms
            .iter()
            .enumerate()
            .map(|(i, name)| (i, search_key(name)))
            .filter(|(_, name)| !name.is_empty())
            .collect();
        names.sort_by_key(|(_, name)| std::cmp::Reverse(name.len()));
        for (room, name) in names {
            let parts: Vec<&str> = name.split(' ').collect();
            let count = parts.len();
            let at = (0..self.words.len())
                .find(|&i| (0..count).all(|n| !parts[n].is_empty() && self.key(i + n) == parts[n]));
            let Some(at) = at else { continue };
            self.take(at, count, Role::Part(Part::Room));
            if self.line.room.replace(room).is_some() {
                self.ask(Part::Room, "Welcher Raum? Es sind zwei genannt.");
                return;
            }
        }
    }

    /// „bei Erika“. Without „bei“ a first name could be the patient.
    fn with(&mut self, persons: &[String]) {
        let Some(i) = (0..self.words.len()).find(|&i| self.key(i) == "bei") else {
            return;
        };
        if self.key(i + 1).is_empty() {
            return;
        }
        let mut found: Vec<usize> = (0..persons.len()).collect();
        let mut count = 0;
        // As many words as still fit one of them: „bei erika musterfrau“.
        while !self.key(i + 1 + count).is_empty() {
            let word = self.key(i + 1 + count).to_owned();
            let fit: Vec<usize> = found
                .iter()
                .copied()
                .filter(|&p| {
                    let name = search_key(&persons[p]);
                    name.split(' ').any(|n| n.starts_with(&word))
                })
                .collect();
            if fit.is_empty() {
                break;
            }
            found = fit;
            count += 1;
        }
        self.take(i, 1 + count.max(1), Role::Part(Part::Person));
        let word = self.words[i + 1].bare().to_owned();
        match (count, found.as_slice()) {
            (0, _) => self.ask(
                Part::Person,
                format!("„bei {word}“: Diesen Namen gibt es im Kalender nicht."),
            ),
            (_, [one]) => self.line.person = Some(*one),
            _ => self.ask(
                Part::Person,
                format!("„bei {word}“ passt auf mehrere. Bitte unten auswählen."),
            ),
        }
    }

    // --- Day ------------------------------------------------------------------

    fn days(&mut self) {
        let mut i = 0;
        while i < self.words.len() {
            let count = if self.free(i) { self.day_at(i) } else { 0 };
            if count > 0 {
                self.take(i, count, Role::Part(Part::Day));
                if i > 0 && matches!(self.key(i - 1), "am" | "den") {
                    self.take(i - 1, 1, Role::Filler);
                }
            }
            i += count.max(1);
        }
    }

    fn found_day(&mut self, day: Result<Date, String>) {
        match day {
            Ok(day) if self.line.day.is_some_and(|d| d != day) => {
                self.ask(Part::Day, "Welcher Tag? Es sind zwei genannt.");
            }
            Ok(day) => self.line.day = Some(day),
            Err(question) => self.ask(Part::Day, question),
        }
    }

    /// Reads a day from this word on; returns how many words belong to it.
    fn day_at(&mut self, i: usize) -> usize {
        let today = self.today;
        let count = self.week_at(i);
        if count > 0 {
            return count;
        }
        if let Some(day) = relative_day(&self.words[i].key, today) {
            self.found_day(Ok(day));
            return 1;
        }
        let bare = self.words[i].bare().to_owned();
        if let Some(weekday) = parse_weekday(&bare) {
            if self.weekday.replace(weekday).is_some_and(|w| w != weekday) {
                self.ask(Part::Day, "Welcher Tag? Es sind zwei genannt.");
            }
            return 1;
        }
        let next = self.words.get(i + 1).filter(|w| w.role.is_none());
        let next = next.map_or("", Word::bare).to_owned();
        // „12. Januar“, with the year or without.
        if let Some(day) = day_and_month(&bare, &next, today, Towards::Future) {
            // „28. Dezember 1430“ goes on with a time.
            let years = today.year() - 1..=today.year() + 10;
            let year = self.key(i + 2).parse::<i16>().ok();
            if let (Ok(d), Some(year)) = (&day, year.filter(|y| years.contains(y))) {
                self.found_day(Date::new(year, d.month(), d.day()).map_err(|e| e.to_string()));
                return 3;
            }
            self.found_day(day);
            return 2;
        }
        // „12. 1.“
        if bare.ends_with('.') && next.ends_with('.') && !bare[..bare.len() - 1].contains('.') {
            let joined = format!("{bare}{next}");
            if let Some(day) = dotted_day(&joined, today, Towards::Future) {
                self.found_day(day);
                return 2;
            }
        }
        self.dotted_at(i, &bare, &next)
    }

    /// „12.1.“ is a day, „14.30“ a time and „10.10“ a question.
    fn dotted_at(&mut self, i: usize, bare: &str, next: &str) -> usize {
        let oclock = search_key(next) == "uhr" || bare.to_lowercase().ends_with("uhr");
        let digits = bare.trim_end_matches(|c: char| c.is_alphabetic());
        match time_or_day(digits) {
            Some(Dotted::Time(t) | Dotted::Either(t)) if oclock => {
                self.found_start(Ok(t));
                self.take(i, 1, Role::Part(Part::Start));
                return 0;
            }
            _ if digits != bare => return 0,
            Some(Dotted::Time(t)) => {
                self.found_start(Ok(t));
                self.take(i, 1, Role::Part(Part::Start));
                return 0;
            }
            Some(Dotted::Either(_)) => {
                let time = bare.replacen('.', ":", 1);
                self.ask(
                    Part::Start,
                    format!("„{bare}“: Bitte „{time}“ für die Uhrzeit oder „{bare}.“ für den Tag schreiben."),
                );
                self.take(i, 1, Role::Part(Part::Start));
                return 0;
            }
            Some(Dotted::Day) | None => {}
        }
        let Some(day) = dotted_day(bare, self.today, Towards::Future) else {
            return 0;
        };
        // A birth date: it belongs to the person.
        if day.as_ref().is_ok_and(|d| d.year() < self.today.year() - 1) {
            return 0;
        }
        self.found_day(day);
        1
    }

    /// „in 2 Wochen“, „in 14 Tagen“, „nächste Woche“.
    fn week_at(&mut self, i: usize) -> usize {
        let [first, second, third] = [0, 1, 2].map(|n| self.key(i + n).to_owned());
        if second == "woche" {
            let weeks = match first.as_str() {
                "diese" => 0,
                "nachste" | "naechste" | "kommende" => 1,
                "ubernachste" | "uebernaechste" => 2,
                _ => return 0,
            };
            self.weeks = Some((weeks, true));
            return 2;
        }
        if first != "in" {
            return 0;
        }
        let Some(n) = count(&second) else { return 0 };
        match third.as_str() {
            "woche" | "wochen" => self.weeks = Some((n, false)),
            // „In acht Tagen“ is a week for many, and „in 14 Tagen“ two.
            "tag" | "tagen" if n == 8 => self.ask(
                Part::Day,
                "„In 8 Tagen“ kann auch eine Woche heißen. Bitte den Tag schreiben.",
            ),
            "tag" | "tagen" => {
                let day = self.today.saturating_add(n.days());
                self.found_day(Ok(day));
            }
            "monat" | "monaten" => {
                let day = self.today.saturating_add(Span::new().months(n));
                self.found_day(Ok(day));
            }
            _ => return 0,
        }
        3
    }

    /// Puts weekday, week and date together.
    fn finish_day(&mut self) {
        if self.line.questions.iter().any(|(p, _)| *p == Part::Day) {
            return;
        }
        let today = self.today;
        let day = match (self.line.day, self.weekday, self.weeks) {
            (_, None, None) => return,
            (Some(_), _, Some(_)) => Err("Welcher Tag? Es sind zwei genannt.".into()),
            (Some(day), Some(weekday), None) => fits_weekday(day, weekday),
            (None, Some(weekday), None) => next_weekday(weekday, today, Towards::Future),
            (None, None, Some((_, true))) => Err("Welcher Tag in der Woche?".into()),
            (None, None, Some((weeks, false))) => Ok(today.saturating_add(weeks.weeks())),
            (None, Some(weekday), Some((weeks, _))) => {
                let monday =
                    today.saturating_sub(i64::from(today.weekday().to_monday_zero_offset()).days());
                let days = weeks * 7 + i64::from(weekday.to_monday_zero_offset());
                let day = monday.saturating_add(days.days());
                if day < today {
                    Err(format!("Der {} ist schon vorbei.", weekday_name(day)))
                } else {
                    Ok(day)
                }
            }
        };
        self.line.day = None;
        self.found_day(day);
    }

    // --- Time and length --------------------------------------------------------

    fn found_start(&mut self, start: Result<u16, String>) {
        match start {
            Ok(t) if self.line.start.is_some_and(|s| s != t) => {
                self.ask(Part::Start, "Welche Uhrzeit? Es sind zwei genannt.");
            }
            Ok(t) => self.line.start = Some(t),
            Err(question) => self.ask(Part::Start, question),
        }
    }

    fn found_length(&mut self, minutes: u16) {
        if self
            .line
            .minutes
            .replace(minutes)
            .is_some_and(|m| m != minutes)
        {
            self.ask(Part::Length, "Wie lange? Es ist zweimal genannt.");
        }
    }

    /// An end only makes sense after a begin.
    fn found_end(&mut self, end: Result<u16, String>) {
        match (end, self.line.start) {
            (Ok(end), Some(start)) if start < end => self.found_length(end - start),
            (Ok(_), _) => self.ask(Part::Length, "Das Ende liegt nicht nach dem Anfang."),
            (Err(question), _) => self.ask(Part::Length, question),
        }
    }

    /// What is certainly a time or a length: „14:30“, „14 Uhr“, „14:30-15:15“,
    /// „60 min“, „1,5 Std“.
    fn clear_times(&mut self) {
        for i in 0..self.words.len() {
            if !self.free(i) {
                continue;
            }
            let bare = self.words[i].bare().to_owned();
            let before = if i > 0 {
                self.key(i - 1).to_owned()
            } else {
                String::new()
            };
            let after = self.key(i + 1).to_owned();
            let next = if after.is_empty() {
                ""
            } else {
                self.words[i + 1].bare()
            };
            let next = next.to_owned();
            if let Some((a, b)) = bare.split_once(['-', '–'])
                && let (Some(from), Some(to)) = (time_in_range(a), time_in_range(b))
            {
                self.found_start(from);
                self.found_end(to);
                self.take(i, 1, Role::Part(Part::Start));
                continue;
            }
            let ends = matches!(self.words[i].text, "-" | "–") || self.words[i].key == "bis";
            if ends && let Some(end) = time_in_range(&next) {
                self.found_end(end);
                self.take(i, 2, Role::Part(Part::Length));
                continue;
            }
            // „1 h“ lasts an hour, „14 h“ is the afternoon.
            let hours = bare
                .to_lowercase()
                .strip_suffix('h')
                .and_then(|n| n.parse::<u16>().ok());
            let time = match hours {
                Some(n) if n < 7 => None,
                _ => clear_time(&bare),
            };
            if let Some(time) = time {
                self.found_start(time);
                self.take(i, 1, Role::Part(Part::Start));
                self.fillers_around(i);
                continue;
            }
            if let Some(minutes) = length_with_unit(&bare.to_lowercase()) {
                self.found_length(minutes);
                self.take(i, 1, Role::Part(Part::Length));
                continue;
            }
            self.number_with_word(i, &bare, &before, &after);
        }
    }

    /// „14 Uhr“, „14 Uhr 30“, „um 14“, „60 min“, „1,5 Std“.
    fn number_with_word(&mut self, i: usize, bare: &str, before: &str, after: &str) {
        if after == "uhr" {
            let Some(time) = hour(bare) else { return };
            let minutes = self.key(i + 2);
            let half = Some(minutes)
                .filter(|m| m.len() == 2)
                .and_then(joined_minutes);
            let time = match half {
                Some(m) => time.map(|t| t + m),
                None => time,
            };
            self.found_start(time);
            self.take(
                i,
                if half.is_some() { 3 } else { 2 },
                Role::Part(Part::Start),
            );
            self.fillers_around(i);
        } else if let Some(minutes) = length_with_unit(&format!("{}{after}", bare.to_lowercase()))
            && !after.is_empty()
        {
            self.found_length(minutes);
            self.take(i, 2, Role::Part(Part::Length));
        } else if before == "um"
            && let Some(time) = hour(bare)
        {
            self.found_start(time);
            self.take(i, 1, Role::Part(Part::Start));
            self.fillers_around(i);
        }
    }

    fn fillers_around(&mut self, i: usize) {
        if i > 0 && self.key(i - 1) == "um" {
            self.take(i - 1, 1, Role::Filler);
        }
        if self.key(i + 1) == "uhr" {
            self.take(i + 1, 1, Role::Filler);
        }
    }

    /// Numbers without anything that says what they are: „mo 10 müller 60“.
    fn numbers(&mut self) {
        let asked = self.line.questions.iter().any(|(p, _)| *p == Part::Start);
        let mut time_known = self.line.start.is_some() || asked;
        let numbers: Vec<(usize, u16, usize)> = self
            .free_words()
            .into_iter()
            .filter_map(|i| {
                let bare = self.words[i].bare();
                // Longer ones and those with a zero in front are phone numbers.
                let digits = bare.bytes().all(|b| b.is_ascii_digit()) && bare.len() <= 4;
                Some((i, bare.parse().ok().filter(|_| digits)?, bare.len()))
            })
            .collect();
        let minutes = |n: u16| (MIN_MINUTES..=MAX_BARE_MINUTES).contains(&n) && n.is_multiple_of(5);
        // Those that can only be a time or only a length.
        for &(i, n, len) in &numbers {
            let year = len == 4 && (1900..=self.today.year().unsigned_abs()).contains(&n);
            let bare = self.words[i].bare().to_owned();
            if len >= 3 && !(len == 3 && minutes(n)) {
                if time_known {
                    continue;
                }
                match joined_time(&bare) {
                    Some(_) if year => {
                        self.ask(Part::Start, format!("„{bare}“: Bitte „{}:{}“ für die Uhrzeit schreiben oder das Geburtsdatum ganz.", &bare[..2], &bare[2..]));
                        self.take(i, 1, Role::Part(Part::Start));
                        time_known = true;
                    }
                    Some(t) => {
                        self.found_start(Ok(t));
                        self.take(i, 1, Role::Part(Part::Start));
                        time_known = true;
                    }
                    None => {}
                }
            } else if minutes(n) && n > 23 && self.line.minutes.is_none() {
                self.found_length(n);
                self.take(i, 1, Role::Part(Part::Length));
            } else if n < 24 && !minutes(n) && !time_known {
                self.found_start(hour(&bare).unwrap_or(Ok(n * 60)));
                self.take(i, 1, Role::Part(Part::Start));
                time_known = true;
            }
        }
        // 5, 10, 15 and 20 can be both. What is missing decides.
        let mut open: Vec<(usize, u16)> = numbers
            .iter()
            .filter(|&&(i, n, len)| self.free(i) && len <= 2 && minutes(n) && n < 24)
            .map(|&(i, n, _)| (i, n))
            .collect();
        if open.len() == 2 && open[0].1 == open[1].1 && !time_known {
            let (i, n) = open.remove(0);
            self.found_start(Ok(n * 60));
            self.take(i, 1, Role::Part(Part::Start));
            time_known = true;
        }
        for (i, n) in open {
            let bare = self.words[i].bare().to_owned();
            match (time_known, self.line.minutes.is_some()) {
                (true, false) => {
                    self.found_length(n);
                    self.take(i, 1, Role::Part(Part::Length));
                }
                (false, true) => {
                    self.found_start(hour(&bare).unwrap_or(Ok(n * 60)));
                    self.take(i, 1, Role::Part(Part::Start));
                    time_known = true;
                }
                (false, false) => {
                    self.ask(
                        Part::Start,
                        format!("„{bare}“: Bitte „{bare} Uhr“ oder „{bare} min“ schreiben."),
                    );
                    self.take(i, 1, Role::Part(Part::Start));
                    return;
                }
                (true, true) => {}
            }
        }
    }

    // --- Type and person ----------------------------------------------------------

    /// A type by words of its name. The beginning of a word is enough, if there
    /// is another word left for the person: „Massa“ can be a name.
    fn types(&mut self, types: &[String]) {
        let titles: Vec<Vec<String>> = types
            .iter()
            .map(|t| search_key(t).split(' ').map(str::to_owned).collect())
            .collect();
        let whole = |t: usize, word: &str| titles[t].iter().any(|w| w == word);
        let begins = |t: usize, word: &str| {
            word.len() >= SHORTEST_PREFIX && titles[t].iter().any(|w| w.starts_with(word))
        };
        let fit = |word: &str| -> Vec<usize> {
            (0..types.len())
                .filter(|&t| whole(t, word) || begins(t, word))
                .collect()
        };
        let free = self.free_words();
        let mut used: Vec<usize> = free
            .iter()
            .copied()
            .filter(|&i| !self.words[i].key.is_empty() && !fit(&self.words[i].key).is_empty())
            .collect();
        if used.len() == free.len() {
            let is_whole = |i: usize| (0..types.len()).any(|t| whole(t, &self.words[i].key));
            used.retain(|&i| is_whole(i));
        }
        if used.is_empty() {
            return;
        }
        let mut found: Vec<usize> = (0..types.len())
            .filter(|t| used.iter().all(|&i| fit(&self.words[i].key).contains(t)))
            .collect();
        // „Akupunktur“ is the type of this name, not also „Akupunktur Folge“.
        let exact = |t: &usize| {
            titles[*t].len() == used.len() && used.iter().all(|&i| whole(*t, &self.words[i].key))
        };
        if let Some(t) = found.iter().copied().find(exact) {
            found = vec![t];
        }
        let words: Vec<&str> = used.iter().map(|&i| self.words[i].bare()).collect();
        let words = words.join(" ");
        for &i in &used {
            self.words[i].role = Some(Role::Part(Part::Type));
        }
        match found.as_slice() {
            [one] => self.line.type_index = Some(*one),
            [] => self.ask(
                Part::Type,
                format!("„{words}“ passt auf keine Terminart ganz."),
            ),
            _ => self.ask(
                Part::Type,
                format!("„{words}“ passt auf mehrere Terminarten. Bitte unten auswählen."),
            ),
        }
    }

    fn who(&mut self) {
        for i in self.free_words() {
            if matches!(self.key(i), "herr" | "frau" | "termin") {
                self.take(i, 1, Role::Filler);
            }
        }
        let rest: Vec<&str> = self
            .words
            .iter()
            .filter(|w| w.role.is_none())
            .map(|w| w.text)
            .collect();
        rest.join(" ")
            .trim_matches([',', ';', ' '])
            .clone_into(&mut self.line.who);
    }
}

impl Reader<'_> {
    /// One question per part, and no value next to it: it would look like the
    /// answer.
    fn only_what_is_clear(&mut self) {
        let line = &mut self.line;
        let mut asked: Vec<Part> = Vec::new();
        line.questions.retain(|(part, _)| {
            let first = !asked.contains(part);
            asked.push(*part);
            first
        });
        for part in asked {
            match part {
                Part::Day => line.day = None,
                Part::Start => line.start = None,
                Part::Length => line.minutes = None,
                Part::Type => line.type_index = None,
                Part::Person => line.person = None,
                Part::Room => line.room = None,
            }
        }
    }
}

fn joined_minutes(text: &str) -> Option<u16> {
    text.parse().ok().filter(|m| *m < 60)
}

/// „14:30“, „14“ or „14.30“ on either side of a dash.
fn time_in_range(text: &str) -> Option<Result<u16, String>> {
    clear_time(text)
        .or_else(|| hour(text))
        .or_else(|| match time_or_day(text)? {
            Dotted::Time(t) | Dotted::Either(t) => Some(Ok(t)),
            Dotted::Day => None,
        })
}

fn count(word: &str) -> Option<i64> {
    const WORDS: [(&str, i64); 14] = [
        ("ein", 1),
        ("eine", 1),
        ("einem", 1),
        ("einer", 1),
        ("zwei", 2),
        ("drei", 3),
        ("vier", 4),
        ("funf", 5),
        ("sechs", 6),
        ("sieben", 7),
        ("acht", 8),
        ("zehn", 10),
        ("zwolf", 12),
        ("vierzehn", 14),
    ];
    if let Some((_, n)) = WORDS.iter().find(|(w, _)| *w == word) {
        return Some(*n);
    }
    word.parse().ok().filter(|n| (1..=800).contains(n))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use proptest::prelude::*;

    use super::*;

    /// A Thursday.
    const TODAY: Date = date(2026, 12, 24);

    fn names() -> Names {
        let list = |l: &[&str]| l.iter().map(|&s| s.to_owned()).collect();
        Names {
            types: list(&["Erstgespräch", "Akupunktur", "Akupunktur Folge", "Massage"]),
            persons: list(&["Erika Musterfrau", "Tom Beispiel", "Tina Beispiel"]),
            rooms: list(&["Raum 1", "Raum 2"]),
        }
    }

    fn line(text: &str) -> QuickLine {
        read(text, &names(), TODAY)
    }

    /// Day, time and length, and that nothing had to be asked.
    fn when(text: &str) -> (Option<Date>, Option<u16>, Option<u16>) {
        let l = line(text);
        assert_eq!(l.questions, [], "{text}");
        assert_eq!(l.who, "müller", "{text}");
        (l.day, l.start, l.minutes)
    }

    fn question(text: &str) -> String {
        let l = line(text);
        assert_eq!(l.questions.len(), 1, "{text}: {l:?}");
        l.questions[0].1.clone()
    }

    #[test]
    fn the_example_of_the_specification() {
        assert_eq!(
            line("mo 14:30 müller 60 erstgespräch"),
            QuickLine {
                day: Some(date(2026, 12, 28)),
                start: Some(870),
                minutes: Some(60),
                type_index: Some(0),
                who: "müller".into(),
                ..Default::default()
            }
        );
    }

    #[test]
    fn day_time_and_length_in_any_order() {
        let monday = Some(date(2026, 12, 28));
        for text in [
            "mo 14:30 müller 60",
            "müller mo 14.30 60",
            "60 müller 14:30 Montag",
            "müller 28.12. 14 Uhr 30 60 min",
            "am Mo., 28.12. um 14:30 Uhr Herr müller, 1h",
            "mo 1430 müller 60",
            "mo 14:30-15:30 müller",
            "mo 14:30 bis 15:30 müller",
            "müller mo 14:30 1 std",
            "termin müller 28. Dezember 14:30 60",
            "28. Dezember 1430 müller 60",
            "28. Dezember 2026 1430 müller 60",
            "müller 28. 12. 14:30 60",
        ] {
            assert_eq!(when(text), (monday, Some(870), Some(60)), "{text}");
        }
        assert_eq!(when("mo 10 müller 60"), (monday, Some(600), Some(60)));
        assert_eq!(when("müller 60 mo 10"), (monday, Some(600), Some(60)));
        assert_eq!(when("mo 14 müller"), (monday, Some(840), None));
        assert_eq!(when("14:30 müller 15"), (None, Some(870), Some(15)));
        assert_eq!(when("um 10 müller"), (None, Some(600), None));
        assert_eq!(when("müller 90"), (None, None, Some(90)));
        assert_eq!(when("müller"), (None, None, None));
    }

    #[test]
    fn weeks_ahead() {
        for (text, day) in [
            ("in zwei wochen müller", date(2027, 1, 7)),
            ("müller in 14 tagen", date(2027, 1, 7)),
            ("mi in 2 wochen müller", date(2027, 1, 6)),
            ("nächste woche mi müller", date(2026, 12, 30)),
            ("übernächste woche mo müller", date(2027, 1, 4)),
            ("diese woche fr müller", date(2026, 12, 25)),
            ("müller in 3 Monaten", date(2027, 3, 24)),
            ("morgen müller", date(2026, 12, 25)),
            ("müller 12.1.27", date(2027, 1, 12)),
        ] {
            assert_eq!(when(text).0, Some(day), "{text}");
        }
    }

    #[test]
    fn what_can_mean_two_things_is_asked() {
        for (text, part) in [
            ("mo 10 müller", "„10 Uhr“ oder „10 min“"),
            ("mo 10.10 müller", "„10:10“"),
            ("mo 3 müller", "03:00 oder 15:00"),
            ("do 14:30 müller", "Heute ist Donnerstag"),
            ("mo di 14:30 müller", "zwei genannt"),
            ("mo 29.12. 14:30 müller", "ist ein Dienstag"),
            ("mo 14:30 15:00 müller", "zwei genannt"),
            ("müller 1955", "Geburtsdatum"),
            ("müller in 8 tagen", "eine Woche"),
            ("müller nächste woche", "Welcher Tag"),
            ("müller 23.12.", "Welches Jahr"),
            ("müller 31.2.", "gibt es nicht"),
            ("mo 15:30 bis 14:30 müller", "nicht nach dem Anfang"),
            ("mo 14:30 müller akup", "mehrere Terminarten"),
            ("mo 14:30 müller erstgespräch massage", "keine Terminart"),
            ("mo 14:30 müller bei karl", "gibt es im Kalender nicht"),
            ("mo 14:30 müller bei beispiel", "passt auf mehrere"),
            ("mo raum 1 raum 2 müller", "Welcher Raum"),
        ] {
            let q = question(text);
            assert!(q.contains(part), "{text}: {q}");
            assert_eq!(line(text).who, "müller", "{text}");
        }
        assert_eq!(line("mo di müller").day, None);
        assert_eq!(line("14:30 15:00 müller").start, None);
        assert_eq!(line("mo 10.10 müller").start, None);
    }

    #[test]
    fn who_type_room_and_practitioner() {
        let l = line("mo 14:30 Müller, Anna akupunktur raum 2 bei erika");
        assert_eq!(l.who, "Müller, Anna");
        assert_eq!(
            (l.type_index, l.room, l.person),
            (Some(1), Some(1), Some(0))
        );
        assert_eq!(l.questions, []);
        assert_eq!(line("müller folge akupunktur").type_index, Some(2));
        assert_eq!(line("müller erst").type_index, Some(0), "begins");
        assert_eq!(line("müller bei tina beispiel").person, Some(2));
        // Half a word may be a name, if there is no other.
        assert_eq!(line("mo 14:30 massa 60").who, "massa");
        assert_eq!(line("mo 14:30 massage 60").type_index, Some(3));
        // First names without „bei“ are for patients.
        let l = line("mo 14:30 tom");
        assert_eq!((l.who.as_str(), l.person), ("tom", None));
    }

    #[test]
    fn what_helps_to_find_the_person_stays_with_them() {
        for who in [
            "müller 12.03.1980",
            "#1430 müller",
            "müller 0761 123456",
            "von der heide",
            "müller 1980",
        ] {
            let l = line(&format!("mo 14:30 {who} 60"));
            assert_eq!((l.who.as_str(), l.questions.len()), (who, 0));
        }
    }

    /// The words of the line that are neither in a field nor in a question.
    fn left_over(text: &str, l: &QuickLine) -> bool {
        l.who.split(' ').all(|w| w.is_empty() || text.contains(w))
    }

    proptest! {
        #[test]
        fn never_panics(text in "\\PC{0,40}") {
            let l = line(&text);
            prop_assert!(left_over(&text, &l));
        }

        /// Any mixture of what is usual: never a panic, a day that is not in
        /// the past, and never a value together with a question about it.
        #[test]
        fn nothing_is_filled_in_that_was_asked(
            words in prop::collection::vec(prop::sample::select(vec![
                "mo", "do", "heute", "morgen", "12.1.", "10.10", "24.12", "29.2.", "31.4.",
                "in", "2", "8", "wochen", "tagen", "nächste", "woche", "14:30", "15", "10", "60",
                "1430", "1955", "930", "14", "3", "uhr", "um", "bis", "-", "min", "std", "1,5",
                "müller", "Anna", "bei", "erika", "raum", "1", "akupunktur", "folge", "massa",
                "12.03.1980", "0761", "herr", "h", "1h", "14h", "9-12", "28.", "Dezember",
            ]), 0..9)
        ) {
            let text = words.join(" ");
            let l = line(&text);
            prop_assert!(left_over(&text, &l));
            prop_assert!(l.day.is_none_or(|d| d >= TODAY));
            prop_assert!(l.minutes.is_none_or(|m| m > 0));
            for (part, _) in &l.questions {
                let empty = match part {
                    Part::Day => l.day.is_none(),
                    Part::Start => l.start.is_none(),
                    Part::Length => l.minutes.is_none(),
                    Part::Type => l.type_index.is_none(),
                    Part::Person => l.person.is_none(),
                    Part::Room => l.room.is_none(),
                };
                prop_assert!(empty, "{text}: {l:?}");
            }
        }

        /// Whatever is not a name is gone from the search for the person, and
        /// the name stays as it was typed.
        #[test]
        fn the_name_is_what_is_left(
            name in "[A-ZÄÖÜ][a-zäöüß]{4,9}x",
            hour in 7u16..20, quarter in 0u16..4, len in 5u16..20,
        ) {
            let start = hour * 60 + quarter * 15;
            let text = format!("mo {}:{:02} {name} {}", hour, quarter * 15, len * 5);
            let l = line(&text);
            prop_assert_eq!(l.who, name);
            prop_assert_eq!(l.start, Some(start));
            prop_assert_eq!(l.minutes, Some(len * 5));
        }
    }
}
