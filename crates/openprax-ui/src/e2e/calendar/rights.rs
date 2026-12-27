//! A Therapeut who is limited to their own appointments (E-18): the pages
//! offer nothing of the others and claim nothing about them. It brings its own
//! users, calendars and appointments, in June 2027.

use openprax_app::{ResourceData, ResourceKind};

use super::*;
use crate::Commands;

/// A Monday.
const DAY: Date = date(2027, 6, 7);

struct Patients3 {
    /// With the other one only.
    theirs: PatientId,
    /// One with each.
    both: PatientId,
}

pub async fn all(ui: &AppWindow) {
    calendar_ui::set_clock(Some("2027-06-07T06:00:00Z".parse().unwrap()));
    calendar_ui::forget_last();
    sign_in(ui, "erika").await;
    keep_off();
    let people = prepare();
    let size = ui.window().size();
    the_setting(ui).await;

    for login in ["tina", "theo", "rosa", "erika"] {
        sign_in(ui, login).await;
        for scale in [1.0, 2.0] {
            ui.window().set_size(slint::LogicalSize::new(1100.0, 720.0));
            ui.set_font_scale(scale);
            sleep(Duration::from_millis(30)).await;
            match login {
                "tina" => with_a_calendar(ui, &people).await,
                "theo" => without_a_calendar(ui, &people).await,
                _ => sees_everybody(ui, &people).await,
            }
        }
        ui.set_font_scale(1.0);
    }
    ui.window().set_size(size);

    session(|s| {
        let mut settings = s.calendar_settings().unwrap();
        settings.therapists_see_all = true;
        s.set_calendar_settings(&settings).unwrap();
    });
    press(ui, "Start");
    calendar_ui::forget_last();
}

fn prepare() -> Patients3 {
    let [erika, tina] = session(|s| {
        for (login, name, role) in [
            ("tina", "Tina Berg", Role::Therapeut),
            ("theo", "Theo Tal", Role::Therapeut),
            ("rosa", "Rosa Rand", Role::Empfang),
        ] {
            s.create_user(login, name, role, PASSWORD).unwrap();
        }
        let me = s.user().id;
        let tina = s.users().unwrap();
        let tina = tina.iter().find(|u| u.login == "tina").unwrap().id;
        let all = s.calendar_resources().unwrap();
        let person = |user| {
            let of = all.iter().find(|r| r.data.user == Some(user));
            of.map(|r| r.id.clone())
        };
        [(me, "Erika Musterfrau"), (tina, "Tina Berg")].map(|(user, name)| {
            person(user).unwrap_or_else(|| {
                let data = ResourceData {
                    kind: ResourceKind::Person,
                    user: Some(user),
                    name: name.into(),
                    colour: 1,
                    active: true,
                };
                s.save_calendar_resource(None, &data).unwrap()
            })
        })
    });
    // A room, which a limited user gets to book but not to look at.
    session(|s| {
        let all = s.calendar_resources().unwrap();
        if !all.iter().any(|r| r.data.kind == ResourceKind::Room) {
            let data = ResourceData {
                kind: ResourceKind::Room,
                user: None,
                name: "Raum Süd".into(),
                colour: 2,
                active: true,
            };
            s.save_calendar_resource(None, &data).unwrap();
        }
    });
    let theirs = new_patient("Fremd", "Frieda");
    let both = new_patient("Beide", "Berta");
    let mine = new_patient("Eigen", "Egon");
    let yesterday = date(2027, 6, 4);
    for (who, day, start, person) in [
        (theirs, DAY, 600, &erika),
        (both, DAY, 720, &erika),
        (theirs, yesterday, 600, &erika),
        (mine, DAY, 660, &tina),
        (both, date(2027, 6, 14), 720, &tina),
        (mine, yesterday, 660, &tina),
    ] {
        let data = AppointmentData {
            day,
            time: TimeRange::lasting(start, 30).unwrap(),
            person: person.clone(),
            room: None,
            type_id: None,
            title: String::new(),
            note: String::new(),
        };
        let who = NewAttendee::Patient(who);
        session(|s| {
            s.book_appointments(&who, std::slice::from_ref(&data), calendar_ui::now())
                .unwrap()
        });
    }
    Patients3 { theirs, both }
}

/// Some label on the screen has this in it.
fn shows(ui: &AppWindow, part: &str) -> bool {
    let part = part.to_owned();
    ElementQuery::from_root(ui)
        .match_descendants()
        .match_predicate(move |e| e.accessible_label().is_some_and(|l| l.contains(&part)))
        .find_first()
        .is_some()
}

fn strings(model: &slint::ModelRc<slint::SharedString>) -> Vec<String> {
    model.iter().map(|s| s.to_string()).collect()
}

/// The Inhaber finds it on, is told who would see nothing, and switches it off.
async fn the_setting(ui: &AppWindow) {
    const LABEL: &str = "Therapeuten sehen und ändern die Termine aller";
    let c = ui.global::<CalendarSetup>();
    for scale in [2.0, 1.0] {
        ui.set_font_scale(scale);
        c.invoke_load();
        sleep(Duration::from_millis(30)).await;
        assert!(c.get_therapists_see_all(), "on unless switched off");
        assert!(!shows(ui, "Noch ohne eigenen Kalender"));
        tab_to(ui, LABEL);
        shortcut(ui, &[], Key::Return);
        sleep(Duration::from_millis(30)).await;
        assert!(!c.get_therapists_see_all());
        // Below the checkbox; reaching the button brings both into view.
        tab_to(ui, "Regeln speichern");
        sleep(Duration::from_millis(30)).await;
        assert_eq!(c.get_without_own(), "Noch ohne eigenen Kalender: Theo Tal.");
        assert!(shows(ui, "Noch ohne eigenen Kalender: Theo Tal."));
        assert!(shows(ui, "wer keinen hat, sieht keinen Termin"));
        activate(ui, "Regeln speichern");
        assert_eq!(c.get_rules_status(), "Gespeichert.");
        let stored = session(|s| s.calendar_settings().unwrap());
        assert!(!stored.therapists_see_all, "the checkbox is what counts");
        c.invoke_load();
        assert!(!c.get_therapists_see_all());
        if scale > 1.0 {
            // Once more from the start.
            session(|s| {
                let mut settings = stored.clone();
                settings.therapists_see_all = true;
                s.set_calendar_settings(&settings).unwrap();
            });
        }
        press(ui, "Start");
        sleep(Duration::from_millis(30)).await;
    }
}

async fn show_day(ui: &AppWindow) {
    calendar_ui::forget_last();
    open_calendar(ui).await;
    sleep(Duration::from_millis(30)).await;
}

async fn with_a_calendar(ui: &AppWindow, people: &Patients3) {
    let c = ui.global::<Calendar>();
    show_day(ui).await;
    assert_eq!(strings(&c.get_who_names()), ["Tina Berg"]);
    assert!(!shows(ui, "Fremd") && !shows(ui, "Erika Musterfrau"));
    let columns: Vec<_> = c
        .get_columns()
        .iter()
        .map(|g| g.title.to_string())
        .collect();
    assert!(columns.iter().all(|t| t == "Tina Berg"), "{columns:?}");
    if columns.is_empty() {
        assert!(shows(ui, "Eigen, Egon"), "large text: a list");
    }

    // The form, and with it the search for free times and series.
    let b = ui.global::<Booking>();
    new_line(ui, "mi 9.6. 9:00 beide 30").await;
    assert_eq!(strings(&b.get_persons()), ["Tina Berg"]);
    shortcut(ui, &[], Key::Escape);

    // A time that is taken by somebody else is only taken.
    new_line(ui, "mo 7.6. 12:00 beide 30").await;
    let against = texts(&b.get_conflicts());
    assert!(
        against.contains("Für diese Person ist von 12:00 bis 12:30 schon ein Termin eingetragen."),
        "{against}"
    );
    assert!(!against.contains("Erika"), "{against}");
    shortcut(ui, &[], Key::Escape);

    on_paper_and_later(ui, people);
    on_the_card(ui, people).await;

    press(ui, "Start");
    sleep(Duration::from_millis(30)).await;
    let t = ui.global::<Today>();
    let titles: Vec<_> = t
        .get_rows()
        .iter()
        .map(|r| r.row.title.to_string())
        .collect();
    assert_eq!(titles, ["Eigen, Egon"]);
    assert_eq!(t.get_other_people(), "");

    // A day with nothing in the own calendar says no more than that.
    calendar_ui::set_clock(Some("2027-06-08T06:00:00Z".parse().unwrap()));
    ui.set_page("fulltext".into());
    sleep(Duration::from_millis(30)).await;
    ui.set_page("start".into());
    sleep(Duration::from_millis(30)).await;
    assert_eq!(
        t.get_note(),
        "In Ihrem Kalender ist heute kein Termin eingetragen."
    );
    calendar_ui::set_clock(Some("2027-06-07T06:00:00Z".parse().unwrap()));
}

/// The day list, the slip and what is left of earlier days.
fn on_paper_and_later(ui: &AppWindow, people: &Patients3) {
    let c = ui.global::<CalendarPaper>();
    c.invoke_open();
    assert_eq!(strings(&c.get_people()), ["Meine Termine", "Tina Berg"]);
    assert_eq!(strings(&c.get_file_people()), ["Tina Berg"]);
    let none = calendar_paper_ui::print_slip_of(people.theirs).unwrap_err();
    assert_eq!(
        none,
        "In Ihrem Kalender gibt es keine kommenden Termine dieser Person."
    );
    let f = ui.global::<FollowUp>();
    f.invoke_load();
    let groups: Vec<_> = f.get_groups().iter().collect();
    let titles: Vec<String> = groups
        .iter()
        .flat_map(|g| g.rows.iter().map(|r| r.row.title.to_string()))
        .collect();
    assert_eq!(titles, ["Eigen, Egon"]);
    let missed = groups.last().unwrap().empty.to_string();
    assert!(missed.starts_with("In Ihrem Kalender"), "{missed}");
}

async fn on_the_card(ui: &AppWindow, people: &Patients3) {
    let card = ui.global::<CardAppointments>();
    patients_ui::open_patient(ui, people.theirs);
    sleep(Duration::from_millis(30)).await;
    assert_eq!(card.get_rows().row_count(), 0);
    assert_eq!(
        card.get_info(),
        "Kein kommender Termin in Ihrem Kalender. Termine bei anderen sehen Sie nicht."
    );
    let r = ui.global::<Records>();
    patients_ui::open_patient(ui, people.both);
    sleep(Duration::from_millis(30)).await;
    assert_eq!(card.get_rows().row_count(), 1);
    assert_eq!(card.get_info(), "Nur die Termine in Ihrem Kalender.");
    let coming = r.get_coming();
    assert!(
        coming.starts_with("In Ihrem Kalender ist noch ein Termin"),
        "{coming}"
    );
    r.set_closing(true);
    sleep(Duration::from_millis(30)).await;
    // Reaching the checkbox below brings the sentence into view.
    tab_to(ui, "Kommende Termine absagen");
    sleep(Duration::from_millis(30)).await;
    assert!(shows(
        ui,
        "Termine bei anderen sehen Sie nicht. Sie werden hier auch nicht abgesagt."
    ));
    r.set_closing(false);
}

async fn without_a_calendar(ui: &AppWindow, people: &Patients3) {
    let c = ui.global::<Calendar>();
    show_day(ui).await;
    assert!(shows(ui, "Sie haben noch keinen eigenen Kalender"));
    assert!(!shows(ui, "Fremd") && !shows(ui, "Eigen, Egon"));
    assert!(find(ui, "Neuer Termin").is_none() && find(ui, "Drucken …").is_none());
    assert!(c.get_columns().row_count() == 0 || c.get_empty());
    shortcut(ui, &[Key::Control, Key::Shift], "T");
    sleep(Duration::from_millis(30)).await;
    assert!(!ui.global::<Booking>().get_open());
    assert!(!ui.global::<Commands>().get_open());

    let card = ui.global::<CardAppointments>();
    patients_ui::open_patient(ui, people.both);
    sleep(Duration::from_millis(30)).await;
    assert_eq!(card.get_info(), calendar_ui::NO_OWN);
    assert!(!card.get_can_book() && !card.get_can_print());

    // A kept file that cannot be written: not sent to a page with nothing.
    let file = session(|s| s.calendar_resources().unwrap().remove(0).id);
    with_app(|app| {
        app.config.calendar_file = Some(crate::config::CalendarFile {
            person: file,
            path: "/nirgends/praxis.ics".into(),
            holds_names: false,
        });
    });
    calendar_paper_ui::keep_up_to_date(ui);
    let line = ui.global::<CalendarPaper>().get_kept_failure_short();
    assert!(line.ends_with("Bitte der Praxisleitung sagen."), "{line}");
    with_app(|app| app.config.calendar_file = None);

    press(ui, "Start");
    sleep(Duration::from_millis(30)).await;
    let t = ui.global::<Today>();
    assert_eq!(t.get_rows().row_count(), 0);
    assert!(
        t.get_note().contains(calendar_ui::NO_OWN),
        "{}",
        t.get_note()
    );
}

/// The reception and the Inhaber are not limited.
async fn sees_everybody(ui: &AppWindow, people: &Patients3) {
    let c = ui.global::<Calendar>();
    show_day(ui).await;
    let who = strings(&c.get_who_names());
    for name in ["Alle Behandler", "Erika Musterfrau", "Tina Berg"] {
        assert!(who.iter().any(|w| w == name), "{name}: {who:?}");
    }
    let paper = ui.global::<CalendarPaper>();
    paper.invoke_open();
    assert_eq!(strings(&paper.get_people())[0], "Alle Behandler");
    patients_ui::open_patient(ui, people.both);
    sleep(Duration::from_millis(30)).await;
    let card = ui.global::<CardAppointments>();
    assert_eq!(card.get_rows().row_count(), 2);
    assert_eq!(card.get_info(), "");
    assert_eq!(ui.global::<Records>().get_coming_limit(), "");
}
