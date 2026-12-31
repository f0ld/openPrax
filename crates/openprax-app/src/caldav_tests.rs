//! Against a provider in memory that behaves like the real ones do. No real
//! provider was tried (A-92).

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::*;

const HOME: &str = "https://caldav.example.de/";
const CALENDAR: &str = "https://p7-caldav.example.de/4711/praxis/";
const PREFIX: &str = "openprax-0a1b2c-";

/// How a provider differs from the others.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Way {
    /// The address leads to the user, who leads to the calendars.
    #[default]
    Plain,
    /// Only the well-known address does (Nextcloud).
    WellKnown,
    ReadOnly,
    Renames,
    KeepsEverything,
    WrongPassword,
    /// Sends the caller to another company.
    Foreign,
    /// Names a calendar that is at another company.
    ForeignCalendar,
}

#[derive(Default)]
struct Provider {
    way: Way,
    files: RefCell<BTreeMap<String, String>>,
    calls: RefCell<Vec<String>>,
    /// Requests that still work before the connection breaks.
    works: RefCell<Option<usize>>,
    /// Refuses this many new entries.
    refuses: RefCell<usize>,
}

fn answer(status: u16) -> Answer {
    Answer {
        status,
        ..Answer::default()
    }
}

fn to(location: &str) -> Answer {
    Answer {
        status: 301,
        location: Some(location.into()),
        body: Vec::new(),
    }
}

fn xml(inner: &str) -> Answer {
    Answer {
        status: 207,
        location: None,
        body: format!(
            "<?xml version=\"1.0\"?>\n<D:multistatus xmlns:D=\"DAV:\" \
             xmlns:C=\"urn:ietf:params:xml:ns:caldav\">{inner}</D:multistatus>"
        )
        .into_bytes(),
    }
}

fn place(href: &str, props: &str) -> String {
    format!(
        "<D:response><D:href>{href}</D:href><D:propstat><D:prop>{props}</D:prop>\
         <D:status>HTTP/1.1 200 OK</D:status></D:propstat><D:propstat><D:prop>\
         <D:quota/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat></D:response>"
    )
}

/// Like those of iCloud: several calendars, one for tasks, one to look at.
fn calendars() -> String {
    let calendar = |href: &str, title: &str, kind: &str, right: &str| {
        place(
            href,
            &format!(
                "<D:displayname>{title}</D:displayname>\
                 <D:resourcetype><D:collection/><C:calendar/></D:resourcetype>\
                 <C:supported-calendar-component-set><C:comp name=\"{kind}\"/>\
                 </C:supported-calendar-component-set><D:current-user-privilege-set>\
                 <D:privilege><D:{right}/></D:privilege></D:current-user-privilege-set>"
            ),
        )
    };
    [
        place("/4711/", "<D:resourcetype><D:collection/></D:resourcetype>"),
        calendar("/4711/praxis/", "Praxis &amp; mehr", "VEVENT", "write"),
        calendar("/4711/tasks/", "Aufgaben", "VTODO", "all"),
        calendar("/4711/holidays/", "Ferien", "VEVENT", "read"),
        calendar("/4711/home/", "", "VEVENT", "all"),
    ]
    .concat()
}

impl Provider {
    fn new(way: Way) -> Self {
        Self {
            way,
            ..Self::default()
        }
    }

    fn list(&self) -> Answer {
        let mut all = place("/4711/praxis/", "<D:getetag>\"0\"</D:getetag>");
        for name in self.files.borrow().keys() {
            all += &place(
                &format!("/4711/praxis/{name}"),
                "<D:getetag>\"1\"</D:getetag>",
            );
        }
        xml(&all)
    }

    fn names(&self) -> Vec<String> {
        self.files.borrow().keys().cloned().collect()
    }
}

impl Http for Provider {
    fn send(&self, call: &Call) -> Result<Answer, String> {
        let host = call.url.host_str().unwrap();
        let path = call.url.path().to_owned();
        self.calls
            .borrow_mut()
            .push(format!("{} {host}{path}", call.method));
        if let Some(left) = self.works.borrow_mut().as_mut() {
            if *left == 0 {
                return Err("Zeitüberschreitung".into());
            }
            *left -= 1;
        }
        let user = "<D:current-user-principal><D:href>/u/4711/</D:href>\
                    </D:current-user-principal><D:resourcetype/>";
        let home = "<C:calendar-home-set><D:href>https://p7-caldav.example.de:443/4711/\
                    </D:href></C:calendar-home-set>";
        let depth = call.depth.unwrap_or_default();
        Ok(match (call.method, host, path.as_str(), self.way) {
            (.., Way::WrongPassword) => answer(401),
            ("PROPFIND", "caldav.example.de", "/", Way::Foreign) => {
                to("https://login.other.example/")
            }
            ("PROPFIND", "caldav.example.de", "/", Way::WellKnown) => answer(405),
            ("PROPFIND", "caldav.example.de", "/", _) => xml(&place("/", user)),
            ("PROPFIND", _, "/.well-known/caldav", Way::WellKnown) => to("/dav"),
            ("PROPFIND", _, "/dav", Way::WellKnown) => to("/dav/"),
            ("PROPFIND", _, "/dav/", Way::WellKnown) => xml(&place("/dav/", user)),
            ("PROPFIND", _, "/u/4711/", _) => xml(&place("/u/4711/", home)),
            ("PROPFIND", "p7-caldav.example.de", "/4711/", Way::ForeignCalendar) => {
                xml(&calendars().replace("/4711/", "https://other.example/"))
            }
            ("PROPFIND", "p7-caldav.example.de", "/4711/", _) if depth == "1" => xml(&calendars()),
            ("PROPFIND", "p7-caldav.example.de", "/4711/praxis/", _) if depth == "1" => self.list(),
            ("PUT", ..) => {
                assert_eq!(call.content_type, Some("text/calendar; charset=utf-8"));
                assert!(call.only_new && call.body.starts_with("BEGIN:VCALENDAR"));
                let name = path.strip_prefix("/4711/praxis/").unwrap().to_owned();
                if self.way == Way::ReadOnly {
                    return Ok(answer(403));
                }
                if *self.refuses.borrow() > 0 {
                    *self.refuses.borrow_mut() -= 1;
                    return Ok(answer(507));
                }
                let name = if self.way == Way::Renames {
                    format!("{}.ics", self.files.borrow().len())
                } else {
                    name
                };
                if self.files.borrow().contains_key(&name) {
                    return Ok(answer(412));
                }
                self.files.borrow_mut().insert(name, call.body.clone());
                answer(201)
            }
            ("DELETE", ..) if self.way == Way::KeepsEverything => answer(403),
            ("DELETE", ..) => {
                let name = path.strip_prefix("/4711/praxis/").unwrap();
                match self.files.borrow_mut().remove(name) {
                    Some(_) => answer(204),
                    None => answer(404),
                }
            }
            _ => answer(404),
        })
    }
}

static RUN: AtomicBool = AtomicBool::new(false);

fn client<'a>(provider: &'a Provider, home: &str) -> Client<'a> {
    Client::new(provider, home, &RUN).unwrap()
}

fn entry(name: &str) -> Entry {
    Entry {
        name: format!("{PREFIX}{name}.ics"),
        text: format!("BEGIN:VCALENDAR {name}"),
    }
}

#[test]
fn an_address_is_completed_and_always_encrypted() {
    let ok = |typed: &str| address(typed).unwrap().to_string();
    assert_eq!(ok(" cloud.example.de "), "https://cloud.example.de/");
    assert_eq!(
        ok("https://me:secret@cloud.example.de:8443/dav?x=1#y"),
        "https://cloud.example.de:8443/dav"
    );
    for wrong in ["", "praxis", "ftp://example.de", "https://"] {
        assert_eq!(address(wrong), Err(CaldavError::Address), "{wrong}");
    }
    let plain = address("http://cloud.example.de");
    assert_eq!(plain, Err(CaldavError::NotEncrypted));
}

/// The password goes with every request, so this decides who gets it.
#[test]
fn the_password_stays_with_the_provider() {
    let belongs =
        |to: &str, home: &str| belongs_to(&Url::parse(to).unwrap(), &Url::parse(home).unwrap());
    let home = "https://caldav.example.de/";
    for ok in [
        "https://caldav.example.de/x",
        "https://caldav.example.de:8443/",
        "https://p7-caldav.example.de/",
        "https://a.b.example.de/",
        "https://example.de/",
    ] {
        assert!(belongs(ok, home), "{ok}");
    }
    for no in [
        "http://caldav.example.de/",
        "https://example.com/",
        "https://badexample.de/",
        "https://caldav.example.de.evil.com/",
        "https://de/",
    ] {
        assert!(!belongs(no, home), "{no}");
    }
    // Everybody can have a neighbour under „de“ and „co.uk“.
    assert!(!belongs("https://evil.de/", "https://example.de/"));
    assert!(belongs("https://www.example.de/", "https://example.de/"));
    assert!(!belongs("https://evil.co.uk/", "https://example.co.uk/"));
    assert!(belongs(
        "https://a.example.co.uk/",
        "https://b.example.co.uk/"
    ));
    assert!(!belongs("https://2.0.0.1/", "https://1.0.0.1/"));
}

#[test]
fn the_calendars_are_found_the_way_each_provider_leads() {
    for way in [Way::Plain, Way::WellKnown] {
        let provider = Provider::new(way);
        let found = client(&provider, HOME).calendars().unwrap();
        // Not the tasks and not the one to look at only.
        let expected = [
            Found {
                url: CALENDAR.into(),
                title: "Praxis & mehr".into(),
            },
            Found {
                url: "https://p7-caldav.example.de/4711/home/".into(),
                title: "Kalender".into(),
            },
        ];
        assert_eq!(found, expected, "{way:?}");
    }
    let wrong = Provider::new(Way::WrongPassword);
    assert_eq!(client(&wrong, HOME).calendars(), Err(CaldavError::Denied));
    assert_eq!(wrong.calls.borrow().len(), 1, "no account gets locked");
    let other = Provider::new(Way::Plain);
    let nothing = client(&other, "https://www.example.de/shop").calendars();
    assert_eq!(nothing, Err(CaldavError::NoCalendar));
}

#[test]
fn a_foreign_address_never_gets_the_password() {
    let provider = Provider::new(Way::Foreign);
    let found = client(&provider, HOME).calendars();
    assert_eq!(
        found,
        Err(CaldavError::Foreign("login.other.example".into()))
    );
    let calls = provider.calls.borrow();
    assert!(calls.iter().all(|c| !c.contains("other")), "{calls:?}");

    // Not offered either: a calendar that is connected gets the password.
    let provider = Provider::new(Way::ForeignCalendar);
    assert_eq!(
        client(&provider, HOME).calendars(),
        Err(CaldavError::Foreign("other.example".into()))
    );
}

#[test]
fn only_a_calendar_that_can_be_kept_clean_is_connected() {
    let tried = |way| {
        let provider = Provider::new(way);
        let result = client(&provider, CALENDAR).trial(PREFIX, &entry("test"));
        (result, provider.names().len())
    };
    assert_eq!(tried(Way::Plain), (Ok(()), 0));
    assert_eq!(tried(Way::ReadOnly), (Err(CaldavError::ReadOnly), 0));
    assert_eq!(tried(Way::KeepsEverything).0, Err(CaldavError::ReadOnly));
    assert_eq!(tried(Way::Renames).0, Err(CaldavError::Renames));
}

#[test]
fn a_run_changes_only_what_is_different_and_only_its_own() {
    let provider = Provider::default();
    let private = [
        "Geburtstag.ics",
        "openprax-ffffff-aa.ics",
        "openprax-0a1b2c-x y.ics",
    ];
    for name in private {
        provider.files.borrow_mut().insert(name.into(), "x".into());
    }
    let client = client(&provider, CALENDAR);
    let run = |wanted: &[Entry]| client.sync(PREFIX, wanted);
    let done = |added, removed| Ok(Report { added, removed });
    assert_eq!(run(&[entry("aa"), entry("bb")]), done(2, 0));
    assert_eq!(run(&[entry("aa"), entry("bb")]), done(0, 0));
    assert_eq!(run(&[entry("bb"), entry("cc")]), done(1, 1));
    let names = provider.names();
    assert!(names.contains(&entry("cc").name) && !names.contains(&entry("aa").name));
    // Somebody deleted one on the phone: it comes back.
    provider.files.borrow_mut().remove(&entry("bb").name);
    assert_eq!(run(&[entry("bb"), entry("cc")]), done(1, 0));
    assert_eq!(run(&[]), done(0, 2));
    let mut left = private.map(String::from).to_vec();
    left.sort();
    assert_eq!(provider.names(), left);
}

#[test]
fn a_failure_half_way_is_made_up_for_by_the_next_run() {
    let provider = Provider::default();
    let client = client(&provider, CALENDAR);
    client.sync(PREFIX, &[entry("old")]).unwrap();
    let wanted = [entry("a"), entry("b"), entry("c")];
    // Listing, deleting and one entry still work.
    *provider.works.borrow_mut() = Some(3);
    let broken = client.sync(PREFIX, &wanted);
    assert_eq!(
        broken,
        Err(CaldavError::Unreachable("Zeitüberschreitung".into()))
    );
    assert_eq!(
        provider.names(),
        [entry("a").name],
        "the old one went first"
    );
    *provider.works.borrow_mut() = None;
    // One that is refused does not keep the others back.
    *provider.refuses.borrow_mut() = 1;
    assert_eq!(client.sync(PREFIX, &wanted), Err(CaldavError::Full));
    assert_eq!(provider.names().len(), 2);
    let report = client.sync(PREFIX, &wanted).unwrap();
    assert_eq!((report.added, report.removed), (1, 0));
}

#[test]
fn locking_stops_a_run() {
    let provider = Provider::default();
    let stop = AtomicBool::new(true);
    let client = Client::new(&provider, CALENDAR, &stop).unwrap();
    let run = client.sync(PREFIX, &[entry("a")]);
    assert_eq!(run, Err(CaldavError::Stopped));
    assert!(provider.calls.borrow().is_empty());
}

#[test]
fn an_answer_that_makes_no_sense_is_an_error() {
    for bad in [
        "",
        "<html><body>Anmelden</body></html>",
        "<a><b></a>",
        "<multistatus>",
        "nicht XML",
    ] {
        assert!(items(bad.as_bytes()).is_err(), "{bad}");
    }
    assert!(items(&[0xff, 0xfe]).is_err());
    let deep = "<a>".repeat(100_000);
    assert!(items(deep.as_bytes()).is_err());
    // Nothing is fetched or grows.
    let bomb = "<!DOCTYPE m [<!ENTITY a \"aaaa\"><!ENTITY f SYSTEM \"file:///etc/passwd\">]>\
                <multistatus><response><href>/x&a;&f;</href></response></multistatus>";
    assert_eq!(items(bomb.as_bytes()).unwrap()[0].href, "/x");
}
