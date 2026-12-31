//! Talks to the calendar of a practitioner at a provider (CalDAV, RFC 4791),
//! so that it shows on the phone (REQ-CAL-19, ADR-0016).
//!
//! It goes one way: openPrax puts its entries there and takes them away again.
//! Of what else is in the calendar it asks for the names of the files only,
//! never for their content, and it touches nothing whose name is not its own.
//! There is no list of what was sent: the name of an entry says what is in it,
//! so comparing names is enough, also after a failure half-way.
//!
//! The requests themselves are sent by the front end ([`Http`]); this module
//! decides what is asked, and whom: the password goes to no other address than
//! the one the user typed and those that belong to it.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use quick_xml::XmlVersion;
use quick_xml::events::Event as Xml;
use quick_xml::reader::Reader;
use url::Url;

/// What the front end has to read of an answer at most.
pub const MAX_ANSWER: u64 = 20 * 1024 * 1024;
const MAX_DEPTH: usize = 40;
const MAX_REDIRECTS: usize = 5;
/// Some providers list a new entry only after a moment.
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 1500 });

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CaldavError {
    #[error("Bitte die Adresse des Anbieters angeben, zum Beispiel „cloud.meine-praxis.de“.")]
    Address,
    #[error(
        "Diese Adresse ist unverschlüsselt („http“). openPrax verbindet sich nur \
         verschlüsselt („https“)."
    )]
    NotEncrypted,
    #[error(
        "Benutzername oder Passwort stimmen nicht. Viele Anbieter verlangen ein eigenes \
         App-Passwort."
    )]
    Denied,
    #[error("Der Anbieter ist nicht erreichbar: {0}")]
    Unreachable(String),
    #[error(
        "Unter dieser Adresse gibt es keinen Kalender, mit dem sich openPrax verbinden kann \
         (CalDAV)."
    )]
    NoCalendar,
    #[error(
        "Der Anbieter verweist auf eine fremde Adresse ({0}). Dorthin schickt openPrax das \
         Passwort nicht."
    )]
    Foreign(String),
    #[error("In diesen Kalender darf openPrax nichts eintragen.")]
    ReadOnly,
    #[error(
        "Dieser Anbieter benennt Einträge um. openPrax könnte sie nicht wieder löschen und \
         verbindet sich deshalb nicht."
    )]
    Renames,
    #[error("Der Kalender ist voll oder nimmt keine weiteren Einträge an.")]
    Full,
    #[error("Der Anbieter antwortet unerwartet ({0}).")]
    Unexpected(String),
    #[error("Die Übertragung wurde abgebrochen.")]
    Stopped,
}

impl CaldavError {
    /// The next request would end the same way.
    fn is_final(&self) -> bool {
        matches!(
            self,
            Self::Denied | Self::Unreachable(_) | Self::Foreign(_) | Self::Stopped
        )
    }
}

/// A request to the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub method: &'static str,
    pub url: Url,
    /// The header `Depth`.
    pub depth: Option<&'static str>,
    pub content_type: Option<&'static str>,
    /// Never replace what is there (`If-None-Match: *`).
    pub only_new: bool,
    pub body: String,
}

/// What came back, whatever the status. Redirects are not followed.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    pub status: u16,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

/// Sends requests, with user name and password. An error is one of the
/// connection, in words for the user.
pub trait Http: Send {
    fn send(&self, call: &Call) -> Result<Answer, String>;
}

/// A calendar the user can choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub url: String,
    pub title: String,
}

/// An entry for the provider. The name changes with the content.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub text: String,
}

/// Not the text: it may name somebody.
impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Entry").field(&self.name).finish()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Report {
    pub added: usize,
    pub removed: usize,
}

/// The address as typed. Without „https://“ it is added.
pub fn address(typed: &str) -> Result<Url, CaldavError> {
    let typed = typed.trim();
    let whole = if typed.contains("://") {
        typed.to_owned()
    } else {
        format!("https://{typed}")
    };
    let mut url = Url::parse(&whole).map_err(|_| CaldavError::Address)?;
    if url.scheme() == "http" {
        return Err(CaldavError::NotEncrypted);
    }
    // „praxis“ alone would be a computer in the own network without a name
    // that a certificate can be made for.
    let named = url
        .domain()
        .is_none_or(|d| d.contains('.') || d == "localhost");
    if url.scheme() != "https" || typed.is_empty() || url.host().is_none() || !named {
        return Err(CaldavError::Address);
    }
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// Whether `to` belongs to the address the user typed: the same host, one below
/// it, or a neighbour (caldav.example.de and p12-caldav.example.de).
fn belongs_to(to: &Url, home: &Url) -> bool {
    if to.scheme() != "https" {
        return false;
    }
    let (Some(to_host), Some(host)) = (to.host_str(), home.host_str()) else {
        return false;
    };
    let below = |name: &str| to_host == name || to_host.ends_with(&format!(".{name}"));
    if to_host == host {
        return true;
    }
    if home.domain().is_none() {
        return false; // a number
    }
    below(host)
        || host
            .split_once('.')
            .is_some_and(|(_, parent)| !is_registry(parent) && below(parent))
}

/// Everybody can have a name directly under these („de“, „co.uk“).
fn is_registry(domain: &str) -> bool {
    const SECOND: [&str; 9] = ["ac", "co", "com", "edu", "gov", "gv", "net", "or", "org"];
    match domain.split_once('.') {
        None => true,
        Some((second, tld)) => tld.len() == 2 && SECOND.contains(&second),
    }
}

/// A provider that the user signed in to.
pub struct Client<'a> {
    http: &'a dyn Http,
    home: Url,
    stop: &'a AtomicBool,
}

impl std::fmt::Debug for Client<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

const FIND: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:current-user-principal/><c:calendar-home-set/><d:resourcetype/><d:displayname/><c:supported-calendar-component-set/><d:current-user-privilege-set/></d:prop></d:propfind>"#;
const NAMES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:"><d:prop><d:getetag/></d:prop></d:propfind>"#;

impl<'a> Client<'a> {
    /// `home` is the address that was typed, or that of the calendar.
    pub fn new(http: &'a dyn Http, home: &str, stop: &'a AtomicBool) -> Result<Self, CaldavError> {
        Ok(Self {
            http,
            home: address(home)?,
            stop,
        })
    }

    fn send(&self, call: &Call) -> Result<Answer, CaldavError> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(CaldavError::Stopped);
        }
        if !belongs_to(&call.url, &self.home) {
            let host = call.url.host_str().unwrap_or("?").to_owned();
            return Err(CaldavError::Foreign(host));
        }
        let answer = self.http.send(call).map_err(CaldavError::Unreachable)?;
        match answer.status {
            401 => Err(CaldavError::Denied),
            429 | 502..=504 => Err(CaldavError::Unreachable(format!(
                "Störung oder Überlastung, Meldung {}",
                answer.status
            ))),
            _ => Ok(answer),
        }
    }

    /// Asks for properties, and where the answer came from in the end. Nothing
    /// if there is no such place or no CalDAV.
    fn ask(
        &self,
        url: &Url,
        depth: &'static str,
        body: &str,
    ) -> Result<Option<(Url, Vec<Item>)>, CaldavError> {
        let mut url = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            let answer = self.send(&Call {
                method: "PROPFIND",
                url: url.clone(),
                depth: Some(depth),
                content_type: Some("application/xml; charset=utf-8"),
                only_new: false,
                body: body.to_owned(),
            })?;
            match answer.status {
                207 => return Ok(Some((url, items(&answer.body)?))),
                301 | 302 | 303 | 307 | 308 => {
                    let to = answer.location.and_then(|l| url.join(&l).ok());
                    let Some(to) = to else { return Ok(None) };
                    url = to;
                }
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// The calendars that openPrax could write to (RFC 6764, 6: the address,
    /// then the well-known one, then the usual one of Nextcloud).
    pub fn calendars(&self) -> Result<Vec<Found>, CaldavError> {
        let mut folder = self.home.clone();
        if !folder.path().ends_with('/') {
            folder.set_path(&format!("{}/", folder.path()));
        }
        let places = [
            Ok(self.home.clone()),
            folder.join("remote.php/dav/"),
            self.home.join("/.well-known/caldav"),
            self.home.join("/remote.php/dav/"),
        ];
        let mut foreign = None;
        for place in places.into_iter().flatten() {
            let found = match self.calendars_at(&place) {
                // Another place may do; if none does, this is the reason.
                Err(e @ CaldavError::Foreign(_)) => {
                    foreign.get_or_insert(e);
                    continue;
                }
                other => other?,
            };
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Err(foreign.unwrap_or(CaldavError::NoCalendar))
    }

    /// Once connected, the address of a calendar is the one the password goes
    /// to, so it has to belong to the address that was typed as well.
    fn calendars_at(&self, place: &Url) -> Result<Vec<Found>, CaldavError> {
        let (own, foreign): (Vec<_>, Vec<_>) = self
            .any_calendars_at(place)?
            .into_iter()
            .partition(|f| Url::parse(&f.url).is_ok_and(|u| belongs_to(&u, &self.home)));
        match foreign.first() {
            Some(f) if own.is_empty() => {
                let url = Url::parse(&f.url).ok();
                let host = url.as_ref().and_then(Url::host_str).unwrap_or("?");
                Err(CaldavError::Foreign(host.to_owned()))
            }
            _ => Ok(own),
        }
    }

    fn any_calendars_at(&self, place: &Url) -> Result<Vec<Found>, CaldavError> {
        let Some((at, start)) = self.ask(place, "0", FIND)? else {
            return Ok(Vec::new());
        };
        // The address of a calendar itself.
        let own = found(&at, &start);
        if !own.is_empty() {
            return Ok(own);
        }
        let mut home = link(&at, &start, "calendar-home-set");
        if home.is_none()
            && let Some(user) = link(&at, &start, "current-user-principal")
            && let Some((at, user)) = self.ask(&user, "0", FIND)?
        {
            home = link(&at, &user, "calendar-home-set");
        }
        let Some(home) = home else {
            return Ok(Vec::new());
        };
        let all = self.ask(&home, "1", FIND)?;
        Ok(all.map(|(at, all)| found(&at, &all)).unwrap_or_default())
    }

    /// The names of the entries that begin with `prefix`, and where they are.
    fn own_entries(&self, calendar: &Url, prefix: &str) -> Result<Vec<(String, Url)>, CaldavError> {
        let Some((at, all)) = self.ask(calendar, "1", NAMES)? else {
            return Err(CaldavError::NoCalendar);
        };
        let mut own = Vec::new();
        for item in all {
            let Ok(url) = at.join(&item.href) else {
                continue;
            };
            let name = url.path_segments().and_then(|mut s| s.next_back());
            if let Some(name) = name.filter(|n| is_own(n, prefix)) {
                own.push((name.to_owned(), url.clone()));
            }
        }
        Ok(own)
    }

    fn put(&self, calendar: &Url, entry: &Entry) -> Result<(), CaldavError> {
        let url = calendar
            .join(&entry.name)
            .map_err(|_| CaldavError::Address)?;
        let answer = self.send(&Call {
            method: "PUT",
            url,
            depth: None,
            content_type: Some("text/calendar; charset=utf-8"),
            only_new: true,
            body: entry.text.clone(),
        })?;
        match answer.status {
            // 412: it is there already, with the same content.
            200 | 201 | 204 | 412 => Ok(()),
            403 | 405 => Err(CaldavError::ReadOnly),
            413 | 507 => Err(CaldavError::Full),
            404 | 409 | 410 => Err(CaldavError::NoCalendar),
            other => Err(CaldavError::Unexpected(other.to_string())),
        }
    }

    fn delete(&self, url: &Url) -> Result<(), CaldavError> {
        let answer = self.send(&Call {
            method: "DELETE",
            url: url.clone(),
            depth: None,
            content_type: None,
            only_new: false,
            body: String::new(),
        })?;
        match answer.status {
            200 | 202 | 204 | 404 | 410 => Ok(()),
            403 | 405 => Err(CaldavError::ReadOnly),
            other => Err(CaldavError::Unexpected(other.to_string())),
        }
    }

    /// Whether openPrax can put an entry there, find it again under its name
    /// and take it away. Only then is a calendar connected.
    pub fn trial(&self, prefix: &str, entry: &Entry) -> Result<(), CaldavError> {
        let calendar = self.calendar();
        self.put(&calendar, entry)?;
        let mut there = false;
        for attempt in 0..TRIES {
            if attempt > 0 {
                std::thread::sleep(PAUSE);
            }
            let own = self.own_entries(&calendar, prefix)?;
            if let Some((_, url)) = own.iter().find(|(name, _)| *name == entry.name) {
                there = true;
                self.delete(url)?;
                break;
            }
        }
        if there {
            return Ok(());
        }
        // Not left behind, if its name still leads to it.
        if let Ok(url) = calendar.join(&entry.name) {
            let _ = self.delete(&url);
        }
        Err(CaldavError::Renames)
    }

    /// Makes the entries of openPrax in the calendar the ones in `wanted`. What
    /// can be done is done; the first failure is reported in the end.
    pub fn sync(&self, prefix: &str, wanted: &[Entry]) -> Result<Report, CaldavError> {
        let calendar = self.calendar();
        let there = self.own_entries(&calendar, prefix)?;
        let known: BTreeSet<&str> = there.iter().map(|(name, _)| name.as_str()).collect();
        let keep: BTreeSet<&str> = wanted.iter().map(|e| e.name.as_str()).collect();
        let mut report = Report::default();
        let mut failure = None;
        // What has to go goes first: it may name somebody who must not be named
        // any more, and a full calendar has room again.
        for (_, url) in there.iter().filter(|(n, _)| !keep.contains(n.as_str())) {
            match self.delete(url) {
                Ok(()) => report.removed += 1,
                Err(e) if e.is_final() => return Err(e),
                Err(e) => drop(failure.get_or_insert(e)),
            }
        }
        for entry in wanted.iter().filter(|e| !known.contains(e.name.as_str())) {
            match self.put(&calendar, entry) {
                Ok(()) => report.added += 1,
                Err(e) if e.is_final() => return Err(e),
                Err(e) => drop(failure.get_or_insert(e)),
            }
        }
        failure.map_or(Ok(report), Err)
    }

    /// The calendar as a folder, so that names are added to it.
    fn calendar(&self) -> Url {
        let mut url = self.home.clone();
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        url
    }
}

/// Names of ours have nothing in them that would have to be escaped.
fn is_own(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .and_then(|rest| rest.strip_suffix(".ics"))
        .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

// --- What the provider answers ----------------------------------------------------

/// A place at the provider with the properties that it has.
struct Item {
    href: String,
    props: Vec<Node>,
}

impl Item {
    fn prop(&self, name: &str) -> Option<&Node> {
        self.props.iter().find(|n| n.name == name)
    }
}

/// The calendars among `items` that take appointments and can be written to.
fn found(at: &Url, items: &[Item]) -> Vec<Found> {
    let mut all = Vec::new();
    for item in items {
        let is_calendar = item
            .prop("resourcetype")
            .is_some_and(|t| t.child("calendar").is_some());
        // Not a list of tasks.
        let events = item
            .prop("supported-calendar-component-set")
            .is_none_or(|set| {
                set.children.is_empty()
                    || set
                        .children
                        .iter()
                        .any(|c| c.value.eq_ignore_ascii_case("VEVENT"))
            });
        let writable = item.prop("current-user-privilege-set").is_none_or(|set| {
            let may = |right: &str| set.children.iter().any(|p| p.child(right).is_some());
            set.children.is_empty() || may("all") || may("write") || may("bind")
        });
        let Ok(url) = at.join(&item.href) else {
            continue;
        };
        if is_calendar && events && writable {
            let title = item.prop("displayname").map(|n| n.text.trim());
            let title = title.filter(|t| !t.is_empty()).unwrap_or("Kalender");
            all.push(Found {
                url: url.into(),
                title: title.chars().filter(|c| !c.is_control()).take(80).collect(),
            });
        }
    }
    all
}

/// The address in the property `name`.
fn link(at: &Url, items: &[Item], name: &str) -> Option<Url> {
    let node = items.iter().find_map(|i| i.prop(name))?;
    let href = node.child("href")?.text.trim();
    (!href.is_empty()).then(|| at.join(href).ok()).flatten()
}

fn items(body: &[u8]) -> Result<Vec<Item>, CaldavError> {
    let root = parse(body)?;
    if root.name != "multistatus" {
        return Err(CaldavError::Unexpected("kein CalDAV".into()));
    }
    let mut all = Vec::new();
    for response in root.children.iter().filter(|n| n.name == "response") {
        let Some(href) = response.child("href") else {
            continue;
        };
        let props = response
            .children
            .iter()
            .filter(|n| n.name == "propstat")
            // „HTTP/1.1 200 OK“; the others are properties that are not there.
            .filter(|n| {
                n.child("status")
                    .is_none_or(|s| s.text.split_whitespace().nth(1) == Some("200"))
            })
            .filter_map(|n| n.child("prop"))
            .flat_map(|n| n.children.iter().cloned())
            .collect();
        all.push(Item {
            href: href.text.trim().to_owned(),
            props,
        });
    }
    Ok(all)
}

/// An element without its namespace: none of the names used here has two
/// meanings.
#[derive(Debug, Clone, Default)]
struct Node {
    name: String,
    /// The attribute `name`, the only one that matters here.
    value: String,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|n| n.name == name)
    }
}

/// Reads an answer. Entities other than those of XML itself are left out, so
/// nothing is fetched and nothing grows.
fn parse(body: &[u8]) -> Result<Node, CaldavError> {
    let bad = || CaldavError::Unexpected("unlesbar".into());
    let text = std::str::from_utf8(body).map_err(|_| bad())?;
    let mut reader = Reader::from_str(text.trim_start_matches('\u{feff}').trim_start());
    // The open elements; the first stands for the document.
    let mut open = vec![Node::default()];
    loop {
        match reader.read_event().map_err(|_| bad())? {
            Xml::Start(e) => {
                if open.len() > MAX_DEPTH {
                    return Err(bad());
                }
                open.push(node(&e));
            }
            Xml::Empty(e) => {
                let node = node(&e);
                open.last_mut().ok_or_else(bad)?.children.push(node);
            }
            Xml::End(_) => {
                let node = open.pop().ok_or_else(bad)?;
                open.last_mut().ok_or_else(bad)?.children.push(node);
            }
            Xml::Text(t) => {
                let t = t.xml_content(XmlVersion::Implicit1_0);
                open.last_mut().ok_or_else(bad)?.text.push_str(&t);
            }
            Xml::CData(t) => open.last_mut().ok_or_else(bad)?.text.push_str(&t),
            Xml::GeneralRef(r) => {
                let text = &mut open.last_mut().ok_or_else(bad)?.text;
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    text.push(c);
                }
                text.push_str(match r.as_ref() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => "",
                });
            }
            Xml::Eof => break,
            _ => {}
        }
    }
    let mut document = open.pop().ok_or_else(bad)?;
    if !open.is_empty() || document.children.len() != 1 {
        return Err(bad());
    }
    document.children.pop().ok_or_else(bad)
}

fn node(e: &quick_xml::events::BytesStart<'_>) -> Node {
    let value = e
        .attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == "name")
        .map(|a| a.value.to_string());
    Node {
        name: e.local_name().as_ref().to_owned(),
        value: value.unwrap_or_default(),
        ..Node::default()
    }
}

#[cfg(test)]
#[path = "caldav_tests.rs"]
mod tests;
