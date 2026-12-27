//! Appointments on paper (P5-18, REQ-CAL-13): the list of a day for the
//! practice, and a slip for the patient.

use jiff::Timestamp;
use jiff::civil::Date;
use openprax_docs::PracticeHeader;
use openprax_docs::appointments::{
    DayListDoc, DayListPerson, DayListRow, SLIP_ROWS, SlipDoc, SlipRow, day_list_pdf, slip_pdf,
};
use openprax_domain::calendar::clock;
use openprax_domain::typed::long_day;
use openprax_domain::{PatientId, Permission};
use openprax_store::calendar::ResourceKind;

use crate::appointments::{AppointmentView, CalendarView, Who};
use crate::billing::german;
use crate::calendar_sight::Sight;
use crate::{AppError, Session};

/// What the list of a day shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DayListOptions {
    /// Only this practitioner; `None` is everyone.
    pub person: Option<String>,
    /// Birth date and phone too, for a day without the computer.
    pub contact_data: bool,
}

impl Session {
    /// The list of a day as a PDF. Only what takes time is on it, and a blocked
    /// record without its name (REQ-CAL-10). Logged with the day (T42). Who sees
    /// only their own appointments gets only their own list; the others are not
    /// on it as if nobody came to them.
    pub fn day_list(
        &mut self,
        day: Date,
        options: &DayListOptions,
        now: Timestamp,
    ) -> Result<Vec<u8>, AppError> {
        let pdf = day_list_pdf(&self.day_list_doc(day, options, now)?)?;
        let me = self.me();
        let action = format!("day_list: {}", german(day));
        self.store.log_access(me, None, &action)?;
        Ok(pdf)
    }

    fn day_list_doc(
        &self,
        day: Date,
        options: &DayListOptions,
        now: Timestamp,
    ) -> Result<DayListDoc, AppError> {
        self.require(Permission::ReadCalendar)?;
        let mut view = self.calendar(day, day, now)?;
        view.appointments.retain(|a| a.state.takes_time());
        view.appointments.sort_by_key(|a| a.data.time.start());
        let sight = self.calendar_sight()?;
        if options.person.as_ref().is_some_and(|p| !sight.has(p)) {
            return Err(AppError::Forbidden);
        }
        let resources = self.store.calendar_resources()?;
        let room = |id: &str| {
            let room = resources.iter().find(|r| r.id == id);
            room.map(|r| r.data.name.clone()).unwrap_or_default()
        };
        let mut people = Vec::new();
        for r in &resources {
            let wanted = options.person.as_ref().is_none_or(|p| *p == r.id);
            if r.data.kind != ResourceKind::Person || !wanted || !sight.has(&r.id) {
                continue;
            }
            let own = view.appointments.iter().filter(|a| a.data.person == r.id);
            let rows = own
                .map(|a| {
                    Ok(DayListRow {
                        time: a.data.time.to_string(),
                        name: a.who.label().to_owned(),
                        kind: a.data.title.clone(),
                        room: a.data.room.as_deref().map(room).unwrap_or_default(),
                        details: if options.contact_data {
                            self.contact_data(&a.who)?
                        } else {
                            String::new()
                        },
                    })
                })
                .collect::<Result<Vec<_>, AppError>>()?;
            // Somebody who left the practice is listed only if someone comes.
            if r.data.active || !rows.is_empty() {
                people.push(DayListPerson {
                    name: r.data.name.clone(),
                    note: away(&view, &r.id, day).to_owned(),
                    rows,
                });
            }
        }
        if options.person.is_some() && people.is_empty() {
            return Err(AppError::NotFound);
        }
        let holidays = self.public_holidays(day, day)?;
        Ok(DayListDoc {
            practice: self.practice()?.name,
            day: long_day(day),
            note: holidays
                .into_iter()
                .next()
                .map_or_else(String::new, |h| h.name),
            people,
            printed: self.moment(now)?,
        })
    }

    /// „geb. 01.02.1970 · 030 1234“, whatever is known of it.
    fn contact_data(&self, who: &Who) -> Result<String, AppError> {
        let (birth_date, phone) = match who {
            Who::Nobody | Who::Hidden => return Ok(String::new()),
            Who::Contact(c) => (None, c.data.phone.clone()),
            Who::Patient(p) => {
                self.require(Permission::ReadMasterData)?;
                let record = self.store.patient(p.id)?.ok_or(AppError::NotFound)?;
                (record.data.birth_date, record.data.phone)
            }
        };
        let mut parts = Vec::new();
        parts.extend(birth_date.map(|d| format!("geb. {}", german(d))));
        parts.extend((!phone.trim().is_empty()).then_some(phone));
        Ok(parts.join(" · "))
    }

    /// The slip with the next appointments of one patient. `None` if there are
    /// none. If this user sees only their own, the slip says that there may be
    /// others.
    pub fn appointment_slip(
        &self,
        patient: PatientId,
        now: Timestamp,
    ) -> Result<Option<Vec<u8>>, AppError> {
        let doc = self.slip_doc(patient, now)?;
        Ok(match doc {
            Some(doc) => Some(slip_pdf(&doc)?),
            None => None,
        })
    }

    fn slip_doc(&self, patient: PatientId, now: Timestamp) -> Result<Option<SlipDoc>, AppError> {
        let all = self.patient_appointments(patient)?;
        let zone = self.calendar_settings()?.zone;
        let ahead = |a: &AppointmentView| {
            a.state.is_open() && zone.instant(a.data.day, a.data.time.start()) > now
        };
        let mut next: Vec<_> = all.into_iter().filter(ahead).collect();
        if next.is_empty() {
            return Ok(None);
        }
        next.sort_by_key(|a| (a.data.day, a.data.time.start()));
        let names = self.resource_names()?;
        let record = self.store.patient(patient)?.ok_or(AppError::NotFound)?;
        let practice = self.practice()?;
        Ok(Some(SlipDoc {
            practice: PracticeHeader {
                name: practice.name,
                owner: practice.owner,
                address: practice.address.replace('\n', ", "),
            },
            phone: self.store.practice_details()?.phone,
            name: format!("{} {}", record.data.given_names, record.data.surname),
            more: next.len().saturating_sub(SLIP_ROWS),
            rows: next
                .iter()
                .take(SLIP_ROWS)
                .map(|a| SlipRow {
                    day: long_day(a.data.day),
                    time: format!("{} Uhr", clock(a.data.time.start())),
                    person: names.get(&a.data.person).cloned().unwrap_or_default(),
                })
                .collect(),
            printed: german(zone.today(now)),
            partial: self.calendar_sight()? != Sight::Everybody,
        }))
    }

    /// „15.06.2027, 07:40 Uhr“ on the clock of the practice.
    fn moment(&self, t: Timestamp) -> Result<String, AppError> {
        let (day, minute) = self.calendar_settings()?.zone.wall_clock(t);
        Ok(format!("{}, {} Uhr", german(day), clock(minute)))
    }
}

/// Whether the practice is closed or the practitioner away all day.
fn away(view: &CalendarView, person: &str, day: Date) -> &'static str {
    let mut note = "";
    for a in view.absences.iter().map(|a| &a.absence) {
        if a.time.is_some() || day < a.from || a.to < day {
            continue;
        }
        match &a.resource {
            None => return "Praxis geschlossen",
            Some(r) if r == person => note = "abwesend",
            Some(_) => {}
        }
    }
    note
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use openprax_crypto::KdfParams;
    use openprax_domain::Role;
    use openprax_domain::calendar::{AppointmentState, TimeRange};
    use openprax_domain::holiday::State;
    use openprax_domain::patient::MasterData;
    use openprax_domain::planning::Absence;
    use openprax_store::appointments::{AppointmentData, ContactData, NewAttendee};
    use openprax_store::calendar::ResourceData;

    use super::*;
    use crate::appointments::AppointmentRef;
    use crate::{DataDir, PracticeInfo, SetupRequest, setup_practice};

    /// A holiday in Berlin, so that the note is tested too.
    const DAY: Date = date(2027, 3, 8);

    struct Fx {
        tmp: tempfile::TempDir,
        s: Session,
        now: Timestamp,
    }

    fn setup() -> Fx {
        let tmp = tempfile::TempDir::new().unwrap();
        let request = SetupRequest {
            practice: PracticeInfo {
                name: "Praxis Test".into(),
                address: "Weg 1\n12345 Ort".into(),
                ..Default::default()
            },
            owner_login: "inhaber".into(),
            owner_name: "Erika".into(),
            owner_password: "ein-langes-passwort".into(),
        };
        let dir = DataDir::new(tmp.path().join("p"));
        let (mut s, _) = setup_practice(&dir, &request, KdfParams::insecure_for_tests()).unwrap();
        let mut settings = s.calendar_settings().unwrap();
        settings.state = Some(State::Berlin);
        s.set_calendar_settings(&settings).unwrap();
        Fx {
            tmp,
            s,
            now: "2027-03-08T06:40:00Z".parse().unwrap(),
        }
    }

    impl Fx {
        fn resource(&mut self, kind: ResourceKind, name: &str) -> String {
            let data = ResourceData {
                kind,
                user: None,
                name: name.into(),
                colour: 0,
                active: true,
            };
            self.s.save_calendar_resource(None, &data).unwrap()
        }

        fn patient(&mut self, surname: &str) -> PatientId {
            let mut data = MasterData::new(surname, "Max", date(1970, 2, 1));
            data.phone = "030 1234".into();
            self.s.create_patient(&data).unwrap().id
        }

        fn book(&mut self, who: &NewAttendee, person: &str, day: Date, start: u16) -> String {
            let data = AppointmentData {
                person: person.into(),
                room: None,
                day,
                time: TimeRange::lasting(start, 60).unwrap(),
                type_id: None,
                title: if *who == NewAttendee::Nobody {
                    "Mittag".into()
                } else {
                    String::new()
                },
                note: "Notiz".into(),
            };
            let ids = self.s.book_appointments(who, &[data], self.now);
            ids.unwrap().remove(0)
        }

        fn set(&mut self, id: &str, state: AppointmentState) {
            let r = AppointmentRef {
                id: id.into(),
                version: 1,
            };
            self.s
                .set_appointment_state(&[r], state, None, self.now)
                .unwrap();
        }
    }

    /// Who sees only their own appointments (E-18) gets a list without the
    /// others, not one that says that nobody comes to them, and a slip that
    /// says that there may be more.
    #[test]
    fn e18_paper_of_somebody_who_sees_only_their_own() {
        let mut fx = setup();
        let password = "ein-langes-passwort";
        let tom = fx.s.create_user("tom", "Tom", Role::Therapeut, password);
        let erika = fx.resource(ResourceKind::Person, "Erika");
        let data = ResourceData {
            kind: ResourceKind::Person,
            user: Some(tom.unwrap().id),
            name: "Tom".into(),
            colour: 0,
            active: true,
        };
        let own = fx.s.save_calendar_resource(None, &data).unwrap();
        let patient = fx.patient("Muster");
        fx.book(&NewAttendee::Patient(patient), &erika, DAY, 600);
        fx.book(&NewAttendee::Patient(patient), &own, DAY, 720);
        let mut settings = fx.s.calendar_settings().unwrap();
        settings.therapists_see_all = false;
        fx.s.set_calendar_settings(&settings).unwrap();
        let printed = |s: &Session| {
            let list = s.day_list_doc(DAY, &DayListOptions::default(), fx.now);
            let people: Vec<String> = list.unwrap().people.into_iter().map(|p| p.name).collect();
            let slip = s.slip_doc(patient, fx.now).unwrap().unwrap();
            (people, slip.rows.len(), slip.partial)
        };
        let all = vec!["Erika".to_owned(), "Tom".to_owned()];
        assert_eq!(printed(&fx.s), (all, 2, false));

        drop(fx.s.lock());
        let dir = DataDir::new(fx.tmp.path().join("p"));
        let kdf = KdfParams::insecure_for_tests();
        let s = Session::unlock_with_kdf(&dir, "tom", password, kdf).unwrap();
        assert_eq!(printed(&s), (vec!["Tom".to_owned()], 1, true));
    }

    #[test]
    fn req_cal_10_the_day_list_has_what_is_needed_and_no_blocked_name() {
        let mut fx = setup();
        let erika = fx.resource(ResourceKind::Person, "Erika");
        let tom = fx.resource(ResourceKind::Person, "Tom");
        fx.resource(ResourceKind::Room, "Raum 1");
        let (max, blocked) = (fx.patient("Muster"), fx.patient("Geheim"));
        let caller = NewAttendee::NewContact(ContactData {
            name: "Neumann".into(),
            phone: String::new(),
        });
        // Booked in another order than that of the day.
        fx.book(&NewAttendee::Patient(blocked), &erika, DAY, 720);
        fx.book(&caller, &erika, DAY, 660);
        fx.book(&NewAttendee::Patient(max), &erika, DAY, 600);
        fx.book(&NewAttendee::Nobody, &erika, DAY, 780);
        let gone = fx.book(&caller, &erika, DAY, 900);
        fx.set(&gone, AppointmentState::CancelledByPractice);
        fx.book(&caller, &erika, date(2027, 3, 9), 600);
        fx.s.set_blocked(blocked, true, "Widerspruch").unwrap();
        let away = Absence {
            resource: Some(tom.clone()),
            from: DAY,
            to: DAY,
            time: None,
        };
        fx.s.save_absence(None, &away).unwrap();

        let mut options = DayListOptions::default();
        let doc = fx.s.day_list_doc(DAY, &options, fx.now).unwrap();
        assert_eq!(doc.day, "Montag, 8. März 2027");
        assert_eq!(doc.note, "Internationaler Frauentag");
        assert_eq!(doc.printed, "08.03.2027, 07:40 Uhr");
        let rows = |doc: &DayListDoc| -> Vec<[String; 4]> {
            let rows = doc.people[0].rows.iter();
            rows.map(|r| [&r.time, &r.name, &r.kind, &r.details].map(Clone::clone))
                .collect()
        };
        assert_eq!(
            rows(&doc),
            [
                ["10:00 bis 11:00", "Muster, Max", "", ""],
                ["11:00 bis 12:00", "Neumann", "", ""],
                ["12:00 bis 13:00", "Gesperrte Akte", "", ""],
                ["13:00 bis 14:00", "Sperrzeit", "Mittag", ""],
            ]
        );
        let tom_row = &doc.people[1];
        assert_eq!((tom_row.note.as_str(), tom_row.rows.len()), ("abwesend", 0));
        assert_eq!(doc.people.len(), 2, "no rooms");

        options.contact_data = true;
        let doc = fx.s.day_list_doc(DAY, &options, fx.now).unwrap();
        let details: Vec<String> = rows(&doc).into_iter().map(|[.., d]| d).collect();
        assert_eq!(details, ["geb. 01.02.1970 · 030 1234", "", "", ""]);
        let everything = serde_json::to_string(&doc).unwrap();
        assert!(!everything.contains("Geheim") && !everything.contains("Notiz"));

        options.person = Some(tom);
        let doc = fx.s.day_list_doc(DAY, &options, fx.now).unwrap();
        assert_eq!(doc.people.len(), 1);
    }

    #[test]
    fn the_slip_has_the_next_ones_without_what_they_are_for() {
        let mut fx = setup();
        let erika = fx.resource(ResourceKind::Person, "Erika");
        let max = fx.patient("Muster");
        let who = NewAttendee::Patient(max);
        assert_eq!(fx.s.appointment_slip(max, fx.now).unwrap(), None);
        // Begun already, cancelled, and eight ahead.
        fx.book(&who, &erika, DAY, 420);
        let gone = fx.book(&who, &erika, date(2027, 3, 9), 600);
        fx.set(&gone, AppointmentState::CancelledByPractice);
        for day in (10..18).rev() {
            fx.book(&who, &erika, date(2027, 3, day), 600);
        }
        let doc = fx.s.slip_doc(max, fx.now).unwrap().unwrap();
        assert_eq!((doc.rows.len(), doc.more), (SLIP_ROWS, 2));
        assert_eq!(doc.name, "Max Muster");
        assert_eq!(doc.practice.address, "Weg 1, 12345 Ort");
        let first = &doc.rows[0];
        assert_eq!(
            (
                first.day.as_str(),
                first.time.as_str(),
                first.person.as_str()
            ),
            ("Mittwoch, 10. März 2027", "10:00 Uhr", "Erika")
        );
        assert!(!serde_json::to_string(&doc).unwrap().contains("Notiz"));
    }
}
