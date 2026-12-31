//! „Kalender auf dem Handy“ (REQ-CAL-19, ADR-0016): connects the calendar of a
//! practitioner with one at a provider and keeps that one up to date. Nothing
//! goes online unless the Inhaber connected a calendar.
//!
//! What has to be sent is collected on the UI thread, the rest happens in one
//! thread in the background. A run starts after a change, after unlocking, on
//! a new day and some time after a failure, never while openPrax is locked.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use openprax_app::caldav::{Answer, CaldavError, Call, Client, Found, Http, MAX_ANSWER, Report};
use openprax_app::{CalendarLink, LinkSync, LinkView, ResourceKind, try_calendar};
use slint::{ComponentHandle, ModelRc, SharedString};
use zeroize::Zeroizing;

use crate::billing_ui::model;
use crate::calendar_ui::{attempt, index, now};
use crate::{AppWindow, CalendarLinks, LinkRow, Phase, updates_ui, with_app};

const TIMEOUT: Duration = Duration::from_secs(30);
/// How long to wait after the first, the second and every other failure.
const RETRY: [Duration; 3] = [
    Duration::from_mins(1),
    Duration::from_mins(5),
    Duration::from_mins(15),
];

/// Providers whose address is known: name, address and what to know. An empty
/// address has to be typed.
const PROVIDERS: [(&str, &str, &str); 8] = [
    (
        "iCloud (Apple)",
        "https://caldav.icloud.com/",
        "Benutzername ist Ihr Apple Account. Apple verlangt ein „app-spezifisches Passwort“; Sie \
         erstellen es auf account.apple.com unter „Anmeldung und Sicherheit“.",
    ),
    (
        "Nextcloud",
        "",
        "Ein App-Passwort erstellen Sie in Nextcloud unter Einstellungen → Sicherheit.",
    ),
    (
        "GMX",
        "https://caldav.gmx.net/",
        "Benutzername ist Ihre E-Mail-Adresse. Mit Zwei-Faktor-Anmeldung brauchen Sie ein \
         eigenes Passwort für Programme.",
    ),
    (
        "WEB.DE",
        "https://caldav.web.de/",
        "Benutzername ist Ihre E-Mail-Adresse. Mit Zwei-Faktor-Anmeldung brauchen Sie ein \
         eigenes Passwort für Programme.",
    ),
    (
        "mailbox.org",
        "https://dav.mailbox.org/",
        "Benutzername ist Ihre E-Mail-Adresse bei mailbox.org.",
    ),
    (
        "Posteo",
        "https://posteo.de:8443/",
        "Benutzername ist Ihre E-Mail-Adresse bei Posteo.",
    ),
    (
        "Anderer Anbieter (CalDAV)",
        "",
        "Die Adresse steht in der Hilfe Ihres Anbieters unter „CalDAV“.",
    ),
    ("Google, Outlook.com, Microsoft 365", "", IMPOSSIBLE),
];
const IMPOSSIBLE: &str = "Diese Anbieter lassen Programme nicht auf diese Weise in den Kalender \
    schreiben. Nutzen Sie einen Kalender bei einem der anderen Anbieter: Ein iPhone zeigt ihn von \
    Haus aus an, ein Android-Handy mit einer App dafür (zum Beispiel DAVx⁵). Oder speichern Sie \
    die Kalenderdatei und lesen Sie sie dort ein.";

type Connector = Arc<dyn Fn(&str, &str) -> Box<dyn Http> + Send + Sync>;

/// Who signs in, and what was found there.
struct SignedIn {
    resource: String,
    username: String,
    password: Zeroizing<String>,
    found: Vec<Found>,
}

/// How the last run of a connection ended.
struct Outcome {
    at: Timestamp,
    result: Result<Report, CaldavError>,
}

pub struct LinkState {
    connector: Connector,
    /// A thread is at work, and the flag that stops it.
    running: Option<Arc<AtomicBool>>,
    /// Something changed since the last run began.
    changed: bool,
    day: Option<Date>,
    failures: usize,
    retry_at: Option<Instant>,
    outcomes: HashMap<String, Outcome>,
    /// Calendars that are to be emptied; they are not connected any more.
    leaving: Vec<LinkSync>,
    signed_in: Option<SignedIn>,
    /// Counts the questions asked in the form: an answer to an earlier one is
    /// for nobody.
    asked: u64,
    /// The practitioners in the form, and the connections in the list.
    people: Vec<String>,
    rows: Vec<String>,
}

impl Default for LinkState {
    fn default() -> Self {
        Self {
            connector: Arc::new(|user, password| Box::new(Web::new(user, password))),
            running: None,
            changed: false,
            day: None,
            failures: 0,
            retry_at: None,
            outcomes: HashMap::new(),
            leaving: Vec::new(),
            signed_in: None,
            asked: 0,
            people: Vec::new(),
            rows: Vec::new(),
        }
    }
}

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<CalendarLinks>();
    c.set_available(online());
    c.set_providers(model(PROVIDERS.iter().map(|p| p.0.into()).collect()));
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            c.$set(move || $f(&w.unwrap()));
        }};
    }
    on!(on_start, start);
    on!(on_provider_chosen, provider_chosen);
    on!(on_search, search);
    on!(on_connect, connect);
    on!(on_cancel, |ui: &AppWindow| {
        ui.global::<CalendarLinks>().set_was_open(true);
        close_form(ui);
    });
    on!(on_sync_now, sync_now);
    let w = ui.as_weak();
    c.on_disconnect(move |i| disconnect(&w.unwrap(), i));
}

fn online() -> bool {
    !std::path::Path::new("/.flatpak-info").exists()
}

fn say(ui: &AppWindow, text: &str, error: bool) {
    let c = ui.global::<CalendarLinks>();
    c.set_status(text.into());
    c.set_error(error);
}

/// The page opens.
pub fn open(ui: &AppWindow) {
    ui.global::<CalendarLinks>().set_was_open(false);
    close_form(ui);
    show(ui);
}

/// The page is left, or openPrax is locked: nothing typed stays.
pub fn clear(ui: &AppWindow) {
    close_form(ui);
    let c = ui.global::<CalendarLinks>();
    c.set_rows(ModelRc::default());
    with_app(|app| app.calendar_links.rows.clear());
}

fn close_form(ui: &AppWindow) {
    let c = ui.global::<CalendarLinks>();
    c.set_form(false);
    for set in [
        CalendarLinks::set_address,
        CalendarLinks::set_username,
        CalendarLinks::set_password,
        CalendarLinks::set_status,
    ] {
        set(&c, "".into());
    }
    c.set_error(false);
    c.set_calendars(ModelRc::default());
    c.set_calendar(0);
    c.set_names(false);
    c.set_names_read(false);
    c.set_people(ModelRc::default());
    c.set_busy(false);
    with_app(|app| {
        app.calendar_links.signed_in = None;
        app.calendar_links.asked += 1;
        app.calendar_links.people.clear();
    });
}

/// Practitioners who have no connection yet: ID and name.
fn unconnected() -> Result<Vec<(String, String)>, String> {
    attempt(|s, _| {
        let links = s.calendar_links()?;
        let mut people = s.calendar_resources()?;
        people.retain(|r| {
            r.data.kind == ResourceKind::Person
                && r.data.active
                && links.iter().all(|l| l.resource != r.id)
        });
        Ok(people.into_iter().map(|r| (r.id, r.data.name)).collect())
    })
}

/// The list of connections, with what became of the last run.
fn show(ui: &AppWindow) {
    let c = ui.global::<CalendarLinks>();
    // Only the Inhaber gets an answer; nobody else sees the page.
    let links = attempt(|s, _| s.calendar_links()).unwrap_or_default();
    let rows = with_app(|app| {
        let state = &mut app.calendar_links;
        state.rows = links.iter().map(|l| l.resource.clone()).collect();
        links
            .iter()
            .map(|l| row(l, state.outcomes.get(&l.resource)))
            .collect::<Vec<_>>()
    });
    c.set_rows(model(rows));
    c.set_can_add(unconnected().is_ok_and(|p| !p.is_empty()));
}

fn row(link: &LinkView, outcome: Option<&Outcome>) -> LinkRow {
    let what = if link.with_names {
        "Zeiten und Namen"
    } else {
        "Nur Zeiten, keine Namen"
    };
    let (state, failed) = match outcome {
        None => ("wird übertragen, sobald es geht.".to_owned(), false),
        Some(Outcome { at, result: Ok(_) }) => {
            let at = at.to_zoned(TimeZone::system());
            (
                format!(
                    "zuletzt übertragen am {}.",
                    at.strftime("%d.%m.%Y um %H:%M")
                ),
                false,
            )
        }
        Some(Outcome { result: Err(e), .. }) => (format!("nicht aktuell. {e}"), true),
    };
    LinkRow {
        title: format!("{} → „{}“ bei {}", link.person, link.title, link.host).into(),
        info: format!("{what}; {state}").into(),
        failed,
    }
}

// --- Connecting ----------------------------------------------------------------

fn start(ui: &AppWindow) {
    close_form(ui);
    let people = match unconnected() {
        Ok(people) => people,
        Err(e) => return say(ui, &e, true),
    };
    let c = ui.global::<CalendarLinks>();
    let names = people.iter().map(|(_, name)| name.into()).collect();
    c.set_people(model(names));
    c.set_person(0);
    with_app(|app| app.calendar_links.people = people.into_iter().map(|p| p.0).collect());
    c.set_provider(0);
    provider_chosen(ui);
    c.set_form(true);
}

fn provider_chosen(ui: &AppWindow) {
    let c = ui.global::<CalendarLinks>();
    let (_, address, hint) = PROVIDERS[index(c.get_provider()).min(PROVIDERS.len() - 1)];
    c.set_provider_hint(hint.into());
    c.set_asks_address(address.is_empty() && hint != IMPOSSIBLE);
    say(ui, "", false);
}

/// Work in the background, whose answer counts only while the form that asked
/// for it is still the same.
fn ask<T: Send + 'static>(
    ui: &AppWindow,
    text: &str,
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(&AppWindow, T) + Send + 'static,
) {
    say(ui, text, false);
    ui.global::<CalendarLinks>().set_busy(true);
    let question = with_app(|app| {
        app.calendar_links.asked += 1;
        app.calendar_links.asked
    });
    let w = ui.as_weak();
    std::thread::spawn(move || {
        let answer = work();
        // Fails only while the app is closing.
        let _ = w.upgrade_in_event_loop(move |ui| {
            if with_app(|app| app.calendar_links.asked == question) {
                ui.global::<CalendarLinks>().set_busy(false);
                then(&ui, answer);
            }
        });
    });
}

fn search(ui: &AppWindow) {
    let c = ui.global::<CalendarLinks>();
    if c.get_busy() {
        return;
    }
    let (_, address, hint) = PROVIDERS[index(c.get_provider()).min(PROVIDERS.len() - 1)];
    if hint == IMPOSSIBLE {
        return say(ui, "Mit diesem Anbieter geht das nicht.", true);
    }
    let address = if address.is_empty() {
        c.get_address().to_string()
    } else {
        address.to_owned()
    };
    let username = c.get_username().trim().to_owned();
    // As copied from a page; none begins or ends with a space.
    let password = Zeroizing::new(c.get_password().trim().to_owned());
    if username.is_empty() || password.is_empty() {
        return say(ui, "Bitte Benutzername und Passwort angeben.", true);
    }
    let (resource, connector) = with_app(|app| {
        let state = &app.calendar_links;
        let resource = state.people.get(index(c.get_person())).cloned();
        (resource, state.connector.clone())
    });
    let Some(resource) = resource else {
        return say(ui, "Bitte wählen, um wessen Termine es geht.", true);
    };
    let http = connector(&username, &password);
    ask(
        ui,
        "Suche Kalender …",
        move || Client::new(&*http, &address, &AtomicBool::new(false))?.calendars(),
        move |ui, found: Result<Vec<Found>, CaldavError>| match found {
            Err(e) => say(ui, &e.to_string(), true),
            Ok(found) => {
                let c = ui.global::<CalendarLinks>();
                let titles = found.iter().map(|f| f.title.as_str().into()).collect();
                c.set_calendars(model(titles));
                c.set_calendar(0);
                c.set_password("".into());
                say(ui, "", false);
                with_app(|app| {
                    app.calendar_links.signed_in = Some(SignedIn {
                        resource,
                        username,
                        password,
                        found,
                    });
                });
            }
        },
    );
}

fn connect(ui: &AppWindow) {
    let c = ui.global::<CalendarLinks>();
    let with_names = c.get_names();
    if c.get_busy() {
        return;
    }
    if with_names && !c.get_names_read() {
        return say(
            ui,
            "Für Namen bitte zuerst bestätigen, dass Sie die Hinweise gelesen haben.",
            true,
        );
    }
    let chosen = with_app(|app| {
        let state = &app.calendar_links;
        let who = state.signed_in.as_ref()?;
        let calendar = who.found.get(index(c.get_calendar()))?;
        let link = CalendarLink {
            resource: who.resource.clone(),
            url: calendar.url.clone(),
            title: calendar.title.clone(),
            username: who.username.clone(),
            password: who.password.clone(),
            with_names,
        };
        Some((link, state.connector.clone()))
    });
    let Some((link, connector)) = chosen else {
        return say(ui, "Bitte einen Kalender wählen.", true);
    };
    let http = connector(&link.username, &link.password);
    let at = now();
    ask(
        ui,
        "Probiere den Kalender aus …",
        move || {
            let stop = AtomicBool::new(false);
            try_calendar(&*http, &link.url, &link.resource, at, &stop).map(|()| link)
        },
        |ui, tried| {
            let done = tried
                .map_err(|e| e.to_string())
                .and_then(|link| attempt(|s, _| s.connect_calendar(&link)));
            if let Err(e) = done {
                return say(ui, &e, true);
            }
            // Before the buttons are there again.
            show(ui);
            ui.global::<CalendarLinks>().set_was_open(true);
            close_form(ui);
            say(
                ui,
                "Verbunden. Die Termine werden im Hintergrund übertragen.",
                false,
            );
            changed();
            tick(ui);
        },
    );
}

fn disconnect(ui: &AppWindow, i: i32) {
    let resource = with_app(|app| app.calendar_links.rows.get(index(i)).cloned());
    let Some(resource) = resource else { return };
    // The run at work may be putting entries there right now.
    with_app(|app| {
        if let Some(stop) = &app.calendar_links.running {
            stop.store(true, Ordering::Relaxed);
        }
    });
    match attempt(|s, _| s.disconnect_calendar(&resource)) {
        Err(e) => return say(ui, &e, true),
        Ok(run) => with_app(|app| {
            app.calendar_links.outcomes.remove(&resource);
            app.calendar_links.leaving.extend(run);
            app.calendar_links.changed = true;
        }),
    }
    show(ui);
    say(
        ui,
        "Getrennt, das Passwort ist gelöscht. Die Einträge beim Anbieter werden entfernt …",
        false,
    );
    tick(ui);
}

// --- Keeping it up to date -----------------------------------------------------

/// An appointment, a name or a record has changed. The next [`tick`] sees to
/// it, so that several changes in a row need one run.
pub fn changed() {
    with_app(|app| app.calendar_links.changed = true);
}

pub fn on_unlocked(ui: &AppWindow) {
    with_app(|app| {
        let state = &mut app.calendar_links;
        state.changed = true;
        state.failures = 0;
        state.retry_at = None;
        // A password that was wrong may be tried again: once.
        state.outcomes.clear();
    });
    ui.global::<CalendarLinks>().set_failure_short("".into());
}

pub fn on_locked(ui: &AppWindow) {
    with_app(|app| {
        if let Some(stop) = &app.calendar_links.running {
            stop.store(true, Ordering::Relaxed);
        }
    });
    clear(ui);
    ui.global::<CalendarLinks>().set_failure_short("".into());
}

/// The button; it also tries a password again that was refused.
fn sync_now(ui: &AppWindow) {
    with_app(|app| {
        let state = &mut app.calendar_links;
        state.outcomes.retain(|_, o| o.result.is_ok());
        state.changed = true;
        state.retry_at = None;
    });
    show(ui);
    say(ui, "Übertrage …", false);
    tick(ui);
}

/// Called every few seconds while the practice is open.
pub fn tick(ui: &AppWindow) {
    let today = now().to_zoned(TimeZone::system()).date();
    let due = with_app(|app| {
        let state = &mut app.calendar_links;
        let open = matches!(app.phase, Phase::Unlocked(_));
        let again = state.retry_at.is_some_and(|at| Instant::now() >= at);
        state.running.is_none()
            && (!state.leaving.is_empty()
                || (open && (state.changed || again || state.day != Some(today))))
    });
    if !due || !online() {
        return;
    }
    // While the database is at something else, the change waits.
    let runs = attempt(|s, _| s.calendar_syncs(now())).ok();
    if runs.is_none() && with_app(|app| app.calendar_links.leaving.is_empty()) {
        return;
    }
    let (leaving, runs, connector, stop) = with_app(|app| {
        let state = &mut app.calendar_links;
        if runs.is_some() {
            state.changed = false;
            state.retry_at = None;
            state.day = Some(today);
        }
        // A refused password again and again would lock the account there.
        let denied = |r: &LinkSync| {
            let last = state.outcomes.get(r.resource());
            matches!(
                last,
                Some(Outcome {
                    result: Err(CaldavError::Denied),
                    ..
                })
            )
        };
        let runs = runs.unwrap_or_default().into_iter();
        let runs: Vec<_> = runs.filter(|r| !denied(r)).collect();
        let leaving = std::mem::take(&mut state.leaving);
        let stop = Arc::new(AtomicBool::new(false));
        if !(leaving.is_empty() && runs.is_empty()) {
            state.running = Some(stop.clone());
        }
        (leaving, runs, state.connector.clone(), stop)
    });
    if leaving.is_empty() && runs.is_empty() {
        return;
    }
    let w = ui.as_weak();
    std::thread::spawn(move || {
        let run = |r: &LinkSync, stop: &AtomicBool| {
            let result = r.run(&*connector(r.username(), r.password()), stop);
            (r.resource().to_owned(), result)
        };
        // Goes on while openPrax is locked: it knows no appointment.
        let left: Vec<_> = leaving
            .iter()
            .map(|r| run(r, &AtomicBool::new(false)).1)
            .collect();
        let done: Vec<_> = runs.iter().map(|r| run(r, &stop)).collect();
        // Fails only while the app is closing.
        let _ = w.upgrade_in_event_loop(move |ui| finished(&ui, left, done));
    });
}

fn finished(
    ui: &AppWindow,
    left: Vec<Result<Report, CaldavError>>,
    done: Vec<(String, Result<Report, CaldavError>)>,
) {
    let at = now();
    let ran = !done.is_empty();
    let open = with_app(|app| {
        let state = &mut app.calendar_links;
        state.running = None;
        if !matches!(app.phase, Phase::Unlocked(_)) {
            return false;
        }
        let mut failed = false;
        for (resource, result) in done {
            match &result {
                // It starts again with what changed or was unlocked.
                Err(CaldavError::Stopped) => continue,
                Err(CaldavError::Denied) | Ok(_) => {}
                Err(_) => failed = true,
            }
            state.outcomes.insert(resource, Outcome { at, result });
        }
        if failed {
            let wait = RETRY[state.failures.min(RETRY.len() - 1)];
            state.retry_at = Some(Instant::now() + wait);
            state.failures += 1;
        } else if ran {
            state.failures = 0;
        }
        true
    });
    if !open {
        return;
    }
    show_failure(ui);
    // Only on the page; another one has not asked.
    if ui.get_page() == "calendar-setup" {
        show(ui);
        for result in left {
            match result {
                Ok(_) => say(
                    ui,
                    "Getrennt. Die Einträge von openPrax sind beim Anbieter gelöscht.",
                    false,
                ),
                Err(e) => say(
                    ui,
                    &format!(
                        "Getrennt, aber die Einträge beim Anbieter ließen sich nicht löschen: {e} \
                         Bitte löschen Sie sie dort selbst."
                    ),
                    true,
                ),
            }
        }
        let c = ui.global::<CalendarLinks>();
        if c.get_status() == "Übertrage …" {
            say(ui, "", false);
        }
    }
}

/// The bar at the bottom, which every page has. A single failure is not worth
/// it: a laptop is often faster than its network.
fn show_failure(ui: &AppWindow) {
    let (denied, failing) = with_app(|app| {
        let state = &app.calendar_links;
        let denied = state
            .outcomes
            .values()
            .any(|o| o.result == Err(CaldavError::Denied));
        (denied, state.failures > 1)
    });
    let manages = attempt(|s, _| s.calendar_links()).is_ok();
    let text = match (denied || failing, manages) {
        (false, _) => "",
        (true, true) => "Kalender auf dem Handy nicht aktuell. Siehe Kalender → Einrichten.",
        (true, false) => "Kalender auf dem Handy nicht aktuell. Bitte der Praxisleitung sagen.",
    };
    ui.global::<CalendarLinks>()
        .set_failure_short(SharedString::from(text));
}

// --- The network -----------------------------------------------------------------

/// Sends the requests over HTTPS, with user name and password. Whom to ask is
/// decided in `openprax_app::caldav`; redirects are not followed here.
struct Web {
    agent: ureq::Agent,
    authorization: Zeroizing<String>,
}

impl Web {
    fn new(username: &str, password: &str) -> Self {
        let pair = Zeroizing::new(format!("{username}:{password}"));
        let encoded = Zeroizing::new(BASE64_STANDARD.encode(pair.as_bytes()));
        Self {
            agent: updates_ui::agent_of(
                ureq::Agent::config_builder()
                    .http_status_as_error(false)
                    .allow_non_standard_methods(true)
                    .max_redirects(0)
                    .timeout_global(Some(TIMEOUT)),
            ),
            authorization: Zeroizing::new(format!("Basic {}", encoded.as_str())),
        }
    }
}

impl Http for Web {
    fn send(&self, call: &Call) -> Result<Answer, String> {
        let mut request = ureq::http::Request::builder()
            .method(call.method)
            .uri(call.url.as_str())
            .header("Authorization", self.authorization.as_str());
        if let Some(depth) = call.depth {
            request = request.header("Depth", depth);
        }
        if let Some(kind) = call.content_type {
            request = request.header("Content-Type", kind);
        }
        if call.only_new {
            request = request.header("If-None-Match", "*");
        }
        let failed = |e: ureq::Error| words(&e).to_owned();
        let mut response = if call.body.is_empty() {
            let request = request.body(()).map_err(|e| failed(e.into()))?;
            self.agent.run(request).map_err(failed)?
        } else {
            let request = request
                .body(call.body.as_str())
                .map_err(|e| failed(e.into()))?;
            self.agent.run(request).map_err(failed)?
        };
        let location = response.headers().get("Location");
        let location = location.and_then(|l| l.to_str().ok()).map(str::to_owned);
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(MAX_ANSWER);
        Ok(Answer {
            status,
            location,
            body: body.read_to_vec().map_err(failed)?,
        })
    }
}

/// Without the words of the system, which can hold the address.
fn words(e: &ureq::Error) -> &'static str {
    match e {
        ureq::Error::HostNotFound => {
            "Die Adresse gibt es nicht, oder der Computer ist nicht mit dem Internet verbunden."
        }
        ureq::Error::Timeout(_) => "Es kam keine Antwort.",
        ureq::Error::Tls(_) | ureq::Error::NativeTls(_) => {
            "Die verschlüsselte Verbindung kam nicht zustande."
        }
        ureq::Error::BodyExceedsLimit(_) => "Die Antwort ist zu groß.",
        _ => "Die Verbindung kam nicht zustande.",
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// Sends what is meant for any provider to a server on this computer, with
    /// the code that is used for real ones.
    struct Local {
        web: Web,
        port: u16,
    }

    impl Http for Local {
        fn send(&self, call: &Call) -> Result<Answer, String> {
            let mut call = call.clone();
            let local = format!("http://127.0.0.1:{}{}", self.port, call.url.path());
            call.url = local.parse().map_err(|_| "Adresse")?;
            self.web.send(&call)
        }
    }

    pub fn use_local(port: u16) {
        let connector: Connector = Arc::new(move |user, password| {
            Box::new(Local {
                web: Web::new(user, password),
                port,
            })
        });
        with_app(|app| app.calendar_links.connector = connector);
    }

    pub fn is_running() -> bool {
        with_app(|app| app.calendar_links.running.is_some())
    }

    /// As if the time to wait after a failure were over.
    pub fn wait_is_over() -> bool {
        with_app(|app| {
            let state = &mut app.calendar_links;
            state
                .retry_at
                .as_mut()
                .map(|at| *at = Instant::now())
                .is_some()
        })
    }
}
