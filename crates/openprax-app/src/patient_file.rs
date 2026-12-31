//! Records of single patients that `SoliPrax` gives out, taken over into the
//! record they belong to (P3-21).
//!
//! There are two files, and a record is complete with both: the timeline as a
//! print file (`soliprax_report`) and the report according to Art. 15 DSGVO as
//! PDF (`soliprax_disclosure`) with history, findings and medication. What is
//! in the record already stays as it is and is not added again, so newer files
//! of the same patient can follow.

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use openprax_docs::pdf_text::pdf_lines;
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::{MasterData, born, search_key};
use openprax_domain::{PatientId, Permission};
use openprax_store::StoreError;
use openprax_store::import::{ImportEntry, ImportPatient, ImportSource, ImportTarget};
use openprax_store::patients::PatientRecord;
use sha2::{Digest, Sha256};

use crate::soliprax_disclosure::{Disclosure, read_disclosure};
use crate::soliprax_report::{Report, is_report, read_report};
use crate::{AppError, Session};

const SOURCE: &str = "SoliPrax";
/// The date that stands for none in the other program.
const NO_DATE: Date = Date::constant(1899, 12, 30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatientFile {
    /// „Müller-Lüdenscheidt, Erika“, or the other way round as in the file.
    pub name: String,
    /// Only in the PDF file.
    pub birth_date: Option<Date>,
    /// When the other program wrote it.
    pub written: Option<Date>,
    /// Oldest first.
    pub entries: Vec<FileEntry>,
    /// What the user should know before taking it over.
    pub remarks: Vec<String>,
    kind: FileKind,
    sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FileKind {
    Timeline,
    Disclosure(Box<Disclosure>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// `None` if the file does not say.
    pub day: Option<Date>,
    /// Category or heading in the other program.
    pub heading: String,
    pub kind: EntryKind,
    pub text: String,
}

/// What happens to an entry of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryState {
    New,
    /// An earlier import took it over.
    Known,
    /// Somebody wrote the same into the record.
    Present,
}

/// The file compared with the record of a patient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCheck {
    /// One for each entry of the file.
    pub states: Vec<EntryState>,
    /// Empty fields of the master data that the file can fill, by their names.
    pub fills: Vec<&'static str>,
    /// Entries of an earlier file of this kind that this one has not or not
    /// like that. They stay.
    pub gone: usize,
    /// Why this cannot be the patient of the file.
    pub conflict: Option<String>,
}

impl FileCheck {
    #[must_use]
    pub fn new_entries(&self) -> usize {
        self.states
            .iter()
            .filter(|s| **s == EntryState::New)
            .count()
    }

    /// Whether there is anything to take over.
    #[must_use]
    pub fn is_useful(&self) -> bool {
        self.conflict.is_none() && (self.new_entries() > 0 || !self.fills.is_empty())
    }
}

/// Whose record a file may belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owners {
    /// Patients of that name; with a birth date in the file only those it
    /// does not contradict.
    pub patients: Vec<PatientRecord>,
    /// Somebody of that name is left out: blocked, or born on another day.
    pub left_out: Option<&'static str>,
}

/// Reads a file of `SoliPrax` on one patient. `None` if it is something else.
#[must_use]
pub fn read_patient_file(bytes: &[u8]) -> Option<Result<PatientFile, String>> {
    let sha256 = hex::encode(Sha256::digest(bytes));
    if is_report(bytes) {
        return Some(read_report(bytes).map(|r| from_report(r, sha256)));
    }
    if !bytes.starts_with(b"%PDF") {
        return None;
    }
    let lines = match pdf_lines(bytes) {
        Ok(lines) => lines,
        Err(e) => return Some(Err(e.to_string())),
    };
    read_disclosure(&lines).map(|d| Ok(from_disclosure(d, sha256)))
}

fn from_report(r: Report, sha256: String) -> PatientFile {
    let pictures: usize = r.rows.iter().map(|r| r.pictures).sum();
    let mut remarks = Vec::new();
    if pictures > 0 {
        let what = match pictures {
            1 => "steckt ein Bild. Es kann".to_owned(),
            n => format!("stecken {n} Bilder. Sie können"),
        };
        remarks.push(format!(
            "In den Texten {what} nicht übernommen werden; an der Stelle steht „[Bild]“."
        ));
    }
    let mut entries: Vec<FileEntry> = r
        .rows
        .into_iter()
        .map(|row| FileEntry {
            day: row.day.filter(|d| *d != NO_DATE),
            kind: kind_of(&row.category),
            heading: row.category,
            text: row.text,
        })
        .collect();
    // Printed with the newest on top.
    let days = || entries.iter().filter_map(|e| e.day);
    if days().next() > days().next_back() {
        entries.reverse();
    }
    PatientFile {
        name: format!("{}, {}", r.surname, r.given_names),
        birth_date: None,
        written: r.saved,
        entries,
        remarks,
        kind: FileKind::Timeline,
        sha256,
    }
}

fn from_disclosure(d: Disclosure, sha256: String) -> PatientFile {
    let mut remarks = Vec::new();
    if d.journal {
        remarks.push(
            "Das Journal steht in dieser Datei ohne Datum und wird deshalb nicht übernommen. Dafür \
             gibt es die Datei „Patientenakte … .rps“."
                .to_owned(),
        );
    }
    PatientFile {
        name: d.name.clone(),
        birth_date: d.birth_date,
        written: d.printed,
        entries: d
            .sections
            .iter()
            .map(|(heading, text)| FileEntry {
                day: None,
                heading: heading.clone(),
                kind: kind_of(heading),
                text: text.clone(),
            })
            .collect(),
        remarks,
        kind: FileKind::Disclosure(Box::new(d)),
        sha256,
    }
}

/// Practices name the categories themselves. The name stays in the text, so
/// nothing depends on the choice made here.
fn kind_of(heading: &str) -> EntryKind {
    let key = search_key(heading);
    let is = |parts: &[&str]| parts.iter().any(|p| key.contains(p));
    if is(&["spontanbericht"]) {
        EntryKind::Spontanbericht
    } else if is(&["anamnese", "bericht"]) {
        EntryKind::Anamnese
    } else if is(&["uberlegung"]) {
        EntryKind::Ueberlegungen
    } else if is(&["befund", "untersuchung", "labor"]) {
        EntryKind::Befund
    } else if is(&["diagnose"]) {
        EntryKind::Diagnose
    } else if is(&["medikation", "medikament", "rezept", "verordnung"]) {
        EntryKind::Medikation
    } else if is(&["therapie", "behandlung"]) {
        EntryKind::Therapie
    } else if is(&["aufklarung"]) {
        EntryKind::Aufklaerung
    } else if is(&["notiz", "info", "telefon"]) {
        EntryKind::Notiz
    } else {
        EntryKind::Verlauf
    }
}

impl PatientFile {
    fn is_timeline(&self) -> bool {
        self.kind == FileKind::Timeline
    }

    /// „Journal“ or „Auskunft (PDF)“.
    #[must_use]
    pub fn label(&self) -> &'static str {
        if self.is_timeline() {
            "Journal"
        } else {
            "Auskunft (PDF)"
        }
    }

    /// Tells the entries of this file apart from those of the other kind.
    fn key_prefix(&self) -> &'static str {
        if self.is_timeline() {
            "journal:"
        } else {
            "auskunft:"
        }
    }

    /// One key for each entry, the same in every file that has the entry. It
    /// says nothing about the content.
    fn keys(&self, patient: PatientId) -> Vec<String> {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let key = |e: &FileEntry| {
            let mut hash = Sha256::new();
            for part in [
                patient.to_string(),
                e.day.map(|d| d.to_string()).unwrap_or_default(),
                e.heading.clone(),
                e.text.clone(),
            ] {
                hash.update(part.len().to_le_bytes());
                hash.update(part);
            }
            let key = format!("{}{}", self.key_prefix(), hex::encode(hash.finalize()));
            let count = seen.entry(key.clone()).or_default();
            *count += 1;
            match *count {
                1 => key,
                // The same twice on one day.
                n => format!("{key}:{n}"),
            }
        };
        self.entries.iter().map(key).collect()
    }

    fn body(&self, e: &FileEntry, today: Date) -> String {
        let text = if e.text.trim().is_empty() {
            "(ohne Text)"
        } else {
            e.text.as_str()
        };
        let undated = || {
            let written = self.written.map(german);
            let written = written.map_or(String::new(), |d| format!(", Stand {d}"));
            format!("{} (in SoliPrax ohne Datum{written})\n{text}", e.heading)
        };
        match e.day {
            None => undated(),
            Some(day) if day > today => {
                format!("{} (in SoliPrax am {})\n{text}", e.heading, german(day))
            }
            Some(_) if e.heading.is_empty() || e.heading == e.kind.label() => text.to_owned(),
            Some(_) => format!("{}\n{text}", e.heading),
        }
    }

    /// When an entry counts as documented. The file knows only days; noon
    /// stands for a day without a time ([`crate::entry_time`]).
    fn documented(&self, e: &FileEntry, now: Timestamp) -> Timestamp {
        let day = e.day.or(self.written);
        day.and_then(noon).filter(|t| *t <= now).unwrap_or(now)
    }
}

fn german(day: Date) -> String {
    day.strftime("%d.%m.%Y").to_string()
}

fn noon(day: Date) -> Option<Timestamp> {
    let at = day.at(12, 0, 0, 0).to_zoned(TimeZone::system()).ok()?;
    Some(at.timestamp())
}

/// Letters and digits only: spaces and line breaks make no other text.
fn letters(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Empty fields that the file can fill, and the master data with them.
fn filled(d: &Disclosure, data: &MasterData) -> (Vec<&'static str>, MasterData) {
    let mut new = data.clone();
    let mut fills = Vec::new();
    if new.birth_date.is_none() && d.birth_date.is_some() {
        new.birth_date = d.birth_date;
        fills.push("Geburtsdatum");
    }
    let no_address = [&new.street, &new.postcode, &new.city]
        .iter()
        .all(|f| f.trim().is_empty());
    if no_address && !d.city.is_empty() {
        new.street.clone_from(&d.street);
        new.postcode.clone_from(&d.postcode);
        new.city.clone_from(&d.city);
        new.country.clone_from(&d.country);
        fills.push("Anschrift");
    }
    if new.insurer.trim().is_empty() && !d.insurer.is_empty() {
        new.insurer.clone_from(&d.insurer);
        fills.push("Versicherung");
    }
    // A value that openPrax does not accept must not stop the entries.
    if new.validate(crate::today()).is_err() {
        return (Vec::new(), data.clone());
    }
    (fills, new)
}

impl Session {
    fn require_file_import(&self) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        self.require(Permission::WriteMasterData)?;
        self.require(Permission::ReadClinical)?;
        self.require(Permission::WriteClinical)
    }

    /// Whose record a file may belong to. Inhaber only.
    pub fn owners_of_file(&self, file: &PatientFile) -> Result<Owners, AppError> {
        self.require_file_import()?;
        let wanted = search_key(&file.name);
        let mut owners = Owners {
            patients: Vec::new(),
            left_out: None,
        };
        // The name can stand either way round.
        for hit in self.store.patients_named(&wanted)? {
            let Some(record) = self.store.patient(hit)? else {
                continue;
            };
            let other_day = matches!(
                (file.birth_date, record.data.birth_date),
                (Some(a), Some(b)) if a != b
            );
            if self.store.is_blocked(hit)? {
                owners.left_out = Some("Die Akte ist gesperrt.");
            } else if other_day {
                owners.left_out = Some("Jemand mit diesem Namen hat ein anderes Geburtsdatum.");
            } else {
                owners.patients.push(record);
            }
        }
        Ok(owners)
    }

    /// Compares a file with the record of a patient. Inhaber only.
    pub fn check_patient_file(
        &self,
        file: &PatientFile,
        patient: PatientId,
    ) -> Result<FileCheck, AppError> {
        self.require_file_import()?;
        self.check_not_blocked(patient)?;
        let record = self.store.patient(patient)?.ok_or(AppError::NotFound)?;
        let known = self.store.imported_entry_keys(SOURCE, patient)?;
        let zone = TimeZone::system();
        // What somebody typed in from the old program, by day.
        let mut present: HashSet<(Option<Date>, String)> = HashSet::new();
        for e in self.store.timeline(patient, usize::MAX, None)? {
            let day = e.created_at.parse::<Timestamp>().ok();
            let day = day.map(|t| t.to_zoned(zone.clone()).date());
            let text = letters(&e.body);
            present.insert((None, text.clone()));
            present.insert((day, text));
        }
        let keys = file.keys(patient);
        let state = |(e, key): (&FileEntry, &String)| {
            let text = letters(&e.text);
            let with_heading = format!("{}{text}", letters(&e.heading));
            if known.contains(key) {
                EntryState::Known
            } else if !text.is_empty()
                && [text, with_heading]
                    .into_iter()
                    .any(|t| present.contains(&(e.day, t)))
            {
                EntryState::Present
            } else {
                EntryState::New
            }
        };
        let states = file.entries.iter().zip(&keys).map(state).collect();
        let gone = known
            .iter()
            .filter(|k| k.starts_with(file.key_prefix()) && !keys.contains(k))
            .count();
        let conflict = match (file.birth_date, record.data.birth_date) {
            (Some(a), Some(b)) if a != b => Some(format!(
                "In der Datei steht: {}. In openPrax steht: {}. Bitte prüfen, ob es dieselbe Person \
                 ist, und das falsche Datum zuerst berichtigen.",
                born(Some(a)),
                born(Some(b))
            )),
            _ => None,
        };
        Ok(FileCheck {
            states,
            fills: match &file.kind {
                FileKind::Disclosure(d) => filled(d, &record.data).0,
                FileKind::Timeline => Vec::new(),
            },
            gone,
            conflict,
        })
    }

    /// Adds what the record of the patient lacks, and returns the comparison
    /// from before. Inhaber only.
    pub fn import_patient_file(
        &mut self,
        file: &PatientFile,
        patient: PatientId,
    ) -> Result<FileCheck, AppError> {
        let check = self.check_patient_file(file, patient)?;
        if let Some(conflict) = &check.conflict {
            return Err(StoreError::Invalid(conflict.clone()).into());
        }
        let me = self.me();
        let now = Timestamp::now();
        let today = crate::today();
        let owner = patient.to_string();
        let entries: Vec<ImportEntry> = file
            .entries
            .iter()
            .zip(file.keys(patient))
            .zip(&check.states)
            .filter(|(_, state)| **state == EntryState::New)
            .map(|((e, key), _)| ImportEntry {
                key,
                patient_key: owner.clone(),
                kind: e.kind,
                documented_at: file.documented(e, now),
                body: file.body(e, today),
                diagnoses: Vec::new(),
            })
            .collect();
        if !entries.is_empty() {
            let source = ImportSource {
                name: SOURCE.to_owned(),
                file_sha256: file.sha256.clone(),
            };
            let target = ImportPatient {
                key: owner.clone(),
                target: ImportTarget::Existing(patient),
            };
            self.store
                .import_records(me, &source, &[target], &entries)?;
        }
        if let FileKind::Disclosure(d) = &file.kind
            && !check.fills.is_empty()
        {
            let record = self.store.patient(patient)?.ok_or(AppError::NotFound)?;
            let (_, data) = filled(d, &record.data);
            self.store.update_patient(
                me,
                patient,
                &data,
                "Ergänzt aus der Auskunft von SoliPrax",
            )?;
        }
        self.store.log_access(
            me,
            Some(&owner),
            &format!("record_import: {}", entries.len()),
        )?;
        Ok(check)
    }
}
