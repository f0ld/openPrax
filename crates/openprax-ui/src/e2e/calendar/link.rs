//! A calendar at a provider (REQ-CAL-19), with the code that talks to real
//! ones, against a small server on this computer that answers like Nextcloud.

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use openprax_app::AppointmentRef;

use super::*;
use crate::CalendarLinks;
use crate::calendar_link_ui::{self, testing};

const SECRET: &str = "abcd-efgh:äöü";
/// `anna@praxis.example` and the password above, in base64.
const SIGNED_IN: &str = "Basic YW5uYUBwcmF4aXMuZXhhbXBsZTphYmNkLWVmZ2g6w6TDtsO8";
const PASSWORD_FIELD: &str = "Passwort beim Anbieter, am besten ein App-Passwort";
const CALENDAR: &str = "/remote.php/dav/calendars/anna/praxis/";

#[derive(Default)]
struct Cloud {
    files: BTreeMap<String, String>,
    down: bool,
    requests: usize,
}

type Shared = Arc<Mutex<Cloud>>;

fn serve() -> (u16, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let cloud = Shared::default();
    let shared = cloud.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = handle(stream, &shared);
        }
    });
    (port, cloud)
}

fn handle(stream: TcpStream, cloud: &Shared) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let Some((name, value)) = line.trim_end().split_once(": ") else {
            break;
        };
        headers.insert(name.to_lowercase(), value.to_owned());
    }
    let length = headers
        .get("content-length")
        .map_or(0, |l| l.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let mut words = first.split(' ');
    let (method, path) = (words.next().unwrap(), words.next().unwrap());
    let body = String::from_utf8(body).unwrap();
    let (status, more, text) = reply(&mut cloud.lock().unwrap(), method, path, &headers, &body);
    let mut out = stream;
    write!(
        out,
        "HTTP/1.1 {status}\r\nConnection: close\r\n{more}Content-Length: {}\r\n\r\n{text}",
        text.len()
    )
}

fn reply(
    cloud: &mut Cloud,
    method: &str,
    path: &str,
    headers: &BTreeMap<String, String>,
    body: &str,
) -> (&'static str, String, String) {
    let empty = |status| (status, String::new(), String::new());
    let xml = |inner: String| {
        let text = format!("<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"x\">{inner}</d:multistatus>");
        ("207 Multi-Status", String::new(), text)
    };
    let place = |href: &str, props: &str| {
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop>{props}</d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        )
    };
    cloud.requests += 1;
    if cloud.down {
        return empty("503 Service Unavailable");
    }
    if headers.get("authorization").map(String::as_str) != Some(SIGNED_IN) {
        return empty("401 Unauthorized");
    }
    let depth = headers.get("depth").map_or("", String::as_str);
    let user = "/remote.php/dav/principals/users/anna/";
    match (method, path, depth) {
        ("PROPFIND", "/", _) => ("302 Found", "Location: /login\r\n".into(), String::new()),
        ("PROPFIND", "/remote.php/dav/", "0") => xml(place(
            path,
            &format!(
                "<d:current-user-principal><d:href>{user}</d:href></d:current-user-principal>"
            ),
        )),
        ("PROPFIND", p, "0") if p == user => xml(place(
            path,
            "<c:calendar-home-set><d:href>/remote.php/dav/calendars/anna/</d:href>\
             </c:calendar-home-set>",
        )),
        ("PROPFIND", "/remote.php/dav/calendars/anna/", "1") => xml(place(
            CALENDAR,
            "<d:displayname>Praxis</d:displayname><d:resourcetype><c:calendar/></d:resourcetype>",
        )),
        ("PROPFIND", CALENDAR, "1") => xml(cloud
            .files
            .keys()
            .map(|name| place(&format!("{CALENDAR}{name}"), "<d:getetag>1</d:getetag>"))
            .collect()),
        ("PUT", ..) => {
            assert_eq!(headers["if-none-match"], "*");
            assert_eq!(headers["content-type"], "text/calendar; charset=utf-8");
            let name = path.strip_prefix(CALENDAR).unwrap();
            cloud.files.insert(name.into(), body.replace("\r\n ", ""));
            empty("201 Created")
        }
        ("DELETE", ..) => {
            let name = path.strip_prefix(CALENDAR).unwrap();
            let gone = cloud.files.remove(name).is_some();
            empty(if gone {
                "204 No Content"
            } else {
                "404 Not Found"
            })
        }
        _ => empty("405 Method Not Allowed"),
    }
}

/// What the entries say, in no particular order.
fn summaries(cloud: &Shared) -> Vec<String> {
    let cloud = cloud.lock().unwrap();
    let line = |text: &String| {
        let line = text.lines().find(|l| l.starts_with("SUMMARY:")).unwrap();
        line.trim_start_matches("SUMMARY:").to_owned()
    };
    cloud.files.values().map(line).collect()
}

/// The section is far down a long page: the keyboard reaches it.
fn go(ui: &AppWindow, label: &str) {
    if find(ui, label).is_none() {
        tab_to(ui, label);
    }
    press(ui, label);
}

fn write(ui: &AppWindow, label: &str, text: &str) {
    if find(ui, label).is_none() {
        tab_to(ui, label);
    }
    fill(ui, label, text);
}

async fn brought_up_to_date(ui: &AppWindow) {
    calendar_link_ui::tick(ui);
    until("the provider", || !testing::is_running()).await;
}

/// Signs in to the provider; the wrong password first.
async fn find_calendars(ui: &AppWindow, wrong_first: bool) {
    let c = ui.global::<CalendarLinks>();
    go(ui, "Kalender verbinden");
    let nextcloud = c.get_providers().iter().position(|p| p == "Nextcloud");
    c.set_provider(i32::try_from(nextcloud.unwrap()).unwrap());
    c.invoke_provider_chosen();
    assert!(c.get_asks_address());
    write(ui, "Adresse des Anbieters", "cloud.praxis.example");
    write(ui, "Benutzername beim Anbieter", "anna@praxis.example");
    if wrong_first {
        go(ui, "Kalender suchen");
        assert!(c.get_error() && !c.get_busy(), "a password is needed");
        write(ui, PASSWORD_FIELD, "falsch");
        go(ui, "Kalender suchen");
        until("the refusal", || !c.get_busy()).await;
        assert!(
            c.get_status().contains("App-Passwort"),
            "{}",
            c.get_status()
        );
    }
    write(ui, PASSWORD_FIELD, SECRET);
    go(ui, "Kalender suchen");
    until("the calendars", || !c.get_busy()).await;
    assert_eq!((c.get_status(), c.get_password()), ("".into(), "".into()));
    assert_eq!(c.get_calendars().iter().collect::<Vec<_>>(), ["Praxis"]);
}

async fn connect(ui: &AppWindow) {
    let c = ui.global::<CalendarLinks>();
    go(ui, "Verbinden");
    until("the trial", || !c.get_busy()).await;
    assert!(!c.get_error(), "{}", c.get_status());
    assert!(!c.get_form() && c.get_rows().row_count() == 1);
    until("the first run", || !testing::is_running()).await;
}

pub async fn all(ui: &AppWindow) {
    let c = ui.global::<CalendarLinks>();
    let (port, cloud) = serve();
    testing::use_local(port);
    open_calendar(ui).await;
    more(ui);
    go(ui, "Kalender einrichten");

    // Google and Microsoft: said before anything is typed.
    go(ui, "Kalender verbinden");
    c.set_provider(i32::try_from(c.get_providers().row_count() - 1).unwrap());
    c.invoke_provider_chosen();
    assert!(!c.get_asks_address() && c.get_provider_hint().contains("DAVx"));
    go(ui, "Kalender suchen");
    assert!(c.get_error());
    go(ui, "Verbinden abbrechen");
    assert_eq!(cloud.lock().unwrap().requests, 0);

    find_calendars(ui, true).await;
    connect(ui).await;
    let all = session(|s| s.calendar_syncs(calendar_ui::now()).unwrap());
    let person = all[0].resource().to_owned();
    let before = summaries(&cloud);
    assert!(before.len() > 1, "today and later");
    assert!(before.iter().all(|s| s == "Belegt"), "{before:?}");
    let row = c.get_rows().row_data(0).unwrap();
    assert!(
        row.info.contains("keine Namen") && !row.failed,
        "{}",
        row.info
    );
    let title = row.title;

    changes_follow(ui, &cloud, &person).await;
    a_failure_is_said(ui, &cloud).await;
    locking_forgets(ui, &cloud).await;

    // Leaving takes everything away there, and nothing of others.
    let private = ("privat.ics".to_owned(), "SUMMARY:Zahnarzt".to_owned());
    cloud.lock().unwrap().files.extend([private.clone()]);
    go(ui, &format!("Trennen: {title}"));
    until("the end", || !testing::is_running()).await;
    assert!(c.get_status().contains("gelöscht"), "{}", c.get_status());
    assert_eq!(summaries(&cloud), ["Zahnarzt"]);
    assert_eq!(c.get_rows().row_count(), 0);
    assert!(session(|s| s.calendar_links().unwrap()).is_empty());

    with_names(ui, &cloud).await;
    c.invoke_disconnect(0);
    until("the end", || !testing::is_running()).await;
    assert_eq!(summaries(&cloud), ["Zahnarzt"]);
    c.invoke_start();
    go(ui, "Verbinden abbrechen");
}

/// Booked and cancelled here, there and gone at the provider.
async fn changes_follow(ui: &AppWindow, cloud: &Shared, person: &str) {
    let before = summaries(cloud).len();
    let requests = cloud.lock().unwrap().requests;
    calendar_link_ui::tick(ui);
    assert!(!testing::is_running(), "nothing changed");
    assert_eq!(cloud.lock().unwrap().requests, requests);
    let blocked = AppointmentData {
        person: person.to_owned(),
        room: None,
        day: date(2027, 5, 29),
        time: TimeRange::new(9 * 60, 10 * 60).unwrap(),
        type_id: None,
        title: "Inventur".into(),
        note: "Keller".into(),
    };
    let ids = session(|s| {
        s.book_appointments(&NewAttendee::Nobody, &[blocked], calendar_ui::now())
            .unwrap()
    });
    crate::calendar_paper_ui::keep_up_to_date(ui);
    brought_up_to_date(ui).await;
    assert_eq!(summaries(cloud).len(), before + 1);
    let cancelled = AppointmentRef {
        id: ids[0].clone(),
        version: 1,
    };
    session(|s| {
        s.set_appointment_state(&[cancelled], State::Withdrawn, None, calendar_ui::now())
            .unwrap();
    });
    crate::calendar_paper_ui::keep_up_to_date(ui);
    brought_up_to_date(ui).await;
    assert_eq!(summaries(cloud).len(), before);
}

/// Once it is only on the page, twice it is on every page; then it recovers by
/// itself.
async fn a_failure_is_said(ui: &AppWindow, cloud: &Shared) {
    let c = ui.global::<CalendarLinks>();
    cloud.lock().unwrap().down = true;
    calendar_link_ui::changed();
    brought_up_to_date(ui).await;
    let row = c.get_rows().row_data(0).unwrap();
    assert!(
        row.failed && row.info.contains("nicht erreichbar"),
        "{}",
        row.info
    );
    assert_eq!(c.get_failure_short(), "");
    calendar_link_ui::tick(ui);
    assert!(!testing::is_running(), "not again at once");
    assert!(testing::wait_is_over());
    brought_up_to_date(ui).await;
    assert!(c.get_failure_short().contains("Einrichten"));
    cloud.lock().unwrap().down = false;
    assert!(testing::wait_is_over());
    brought_up_to_date(ui).await;
    assert_eq!(c.get_failure_short(), "");
    assert!(!c.get_rows().row_data(0).unwrap().failed);
}

/// Nothing is sent while openPrax is locked; afterwards it goes on.
async fn locking_forgets(ui: &AppWindow, cloud: &Shared) {
    let c = ui.global::<CalendarLinks>();
    shortcut(ui, &[Key::Control], "l");
    assert_eq!(c.get_rows().row_count(), 0);
    let requests = cloud.lock().unwrap().requests;
    calendar_link_ui::changed();
    calendar_link_ui::tick(ui);
    assert!(!testing::is_running());
    assert_eq!(cloud.lock().unwrap().requests, requests);
    // Somebody deleted an entry on the phone in the meantime.
    let there = summaries(cloud).len();
    cloud.lock().unwrap().files.pop_first();
    sign_in(ui, "erika").await;
    brought_up_to_date(ui).await;
    assert_eq!(summaries(cloud).len(), there);
    open_calendar(ui).await;
    more(ui);
    go(ui, "Kalender einrichten");
    assert_eq!(c.get_rows().row_count(), 1);
}

/// Only after the warning was read.
async fn with_names(ui: &AppWindow, cloud: &Shared) {
    let c = ui.global::<CalendarLinks>();
    find_calendars(ui, false).await;
    c.set_names(true);
    go(ui, "Verbinden");
    assert!(c.get_error() && !c.get_busy());
    c.set_names_read(true);
    connect(ui).await;
    let named = summaries(cloud);
    let known = |s: &String| s != "Belegt" && s != "Zahnarzt";
    assert!(named.iter().any(known), "{named:?}");
    let row = c.get_rows().row_data(0).unwrap();
    assert!(row.info.contains("Zeiten und Namen"), "{}", row.info);
}
