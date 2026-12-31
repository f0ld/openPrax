//! The calendar of a practitioner at a provider, kept like the one here
//! (REQ-CAL-19). What goes there is what the calendar file has: times and
//! „Belegt“, or the name if the Inhaber chose so for this connection.

use std::fmt::Write as _;
use std::sync::atomic::AtomicBool;

use jiff::Timestamp;
use openprax_docs::compliance::CalendarAt;
use openprax_domain::Permission;
use openprax_domain::ics::{self, Busy};
use openprax_store::calendar::ResourceKind;
use openprax_store::calendar_link::CalendarLink;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::caldav::{CaldavError, Client, Entry, Http, Report};
use crate::{AppError, Session};

/// A connection as it is shown. The password never leaves the database again
/// but for signing in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkView {
    pub resource: String,
    pub person: String,
    pub title: String,
    /// The computer at the provider.
    pub host: String,
    pub username: String,
    pub with_names: bool,
}

/// Everything it takes to bring one calendar up to date, without the database:
/// it runs in the background.
#[derive(Debug)]
pub struct LinkSync {
    link: CalendarLink,
    entries: Vec<Entry>,
}

impl LinkSync {
    #[must_use]
    pub fn resource(&self) -> &str {
        &self.link.resource
    }

    #[must_use]
    pub fn username(&self) -> &str {
        &self.link.username
    }

    #[must_use]
    pub fn password(&self) -> &Zeroizing<String> {
        &self.link.password
    }

    pub fn run(&self, http: &dyn Http, stop: &AtomicBool) -> Result<Report, CaldavError> {
        let client = Client::new(http, &self.link.url, stop)?;
        client.sync(&prefix(&self.link.resource), &self.entries)
    }
}

/// Tries out a calendar that is about to be connected.
pub fn try_calendar(
    http: &dyn Http,
    calendar: &str,
    resource: &str,
    now: Timestamp,
    stop: &AtomicBool,
) -> Result<(), CaldavError> {
    let busy = Busy {
        uid: "verbindungstest".into(),
        start: now,
        end: now + jiff::SignedDuration::from_mins(15),
        name: Some("openPrax Verbindungstest".into()),
    };
    // A name of ours, so that the first run takes it away if it was left.
    let prefix = prefix(resource);
    let entry = Entry {
        name: format!("{prefix}verbindungstest.ics"),
        text: ics::write_one(&busy, now),
    };
    Client::new(http, calendar, stop)?.trial(&prefix, &entry)
}

impl Session {
    /// The practitioners whose calendar can be connected, and the connections.
    pub fn calendar_links(&self) -> Result<Vec<LinkView>, AppError> {
        self.require(Permission::ManagePractice)?;
        let people = self.store.calendar_resources()?;
        let links = self.store.calendar_links()?.into_iter().map(|l| LinkView {
            person: people
                .iter()
                .find(|r| r.id == l.resource)
                .map(|r| r.data.name.clone())
                .unwrap_or_default(),
            host: host(&l.url),
            resource: l.resource,
            title: l.title,
            username: l.username,
            with_names: l.with_names,
        });
        Ok(links.collect())
    }

    /// Connects the calendar of a practitioner, after [`try_calendar`]. The
    /// access log says so, and whether names go there.
    pub fn connect_calendar(&mut self, link: &CalendarLink) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let people = self.store.calendar_resources()?;
        let known = people
            .iter()
            .any(|r| r.id == link.resource && r.data.kind == ResourceKind::Person);
        if !known {
            return Err(AppError::Forbidden);
        }
        let me = self.me();
        let action = if link.with_names {
            "calendar_link_names"
        } else {
            "calendar_link"
        };
        self.store.log_access(me, None, action)?;
        Ok(self.store.save_calendar_link(me, link)?)
    }

    /// Forgets the connection and its password. Returns the run that takes the
    /// entries of openPrax out of the calendar there.
    pub fn disconnect_calendar(&mut self, resource: &str) -> Result<Option<LinkSync>, AppError> {
        self.require(Permission::ManagePractice)?;
        let links = self.store.calendar_links()?;
        let Some(link) = links.into_iter().find(|l| l.resource == resource) else {
            return Ok(None);
        };
        let me = self.me();
        self.store.delete_calendar_link(me, resource)?;
        self.store.log_access(me, None, "calendar_link_end")?;
        Ok(Some(LinkSync {
            link,
            entries: Vec::new(),
        }))
    }

    /// For the documents of the practice: where times or names go.
    pub(crate) fn calendars_at_providers(&self) -> Result<Vec<CalendarAt>, AppError> {
        let links = self.store.calendar_links()?;
        let all = links.into_iter().map(|l| CalendarAt {
            host: host(&l.url),
            names: l.with_names,
        });
        Ok(all.collect())
    }

    /// What has to be there now, for every connection. As with the file that is
    /// kept up to date, whoever is signed in does this: a cancelled appointment
    /// has to go from the phone, no matter who cancelled it. The front end
    /// gives it to the provider and shows it to nobody.
    pub fn calendar_syncs(&self, now: Timestamp) -> Result<Vec<LinkSync>, AppError> {
        let links = self.store.calendar_links()?;
        links
            .into_iter()
            .map(|link| {
                let busy = self.busy(&link.resource, link.with_names, now)?;
                let prefix = prefix(&link.resource);
                let entries = busy.into_iter().map(|b| entry(&prefix, b, now)).collect();
                Ok(LinkSync { link, entries })
            })
            .collect()
    }
}

/// The computer in an address.
fn host(url: &str) -> String {
    let url = url::Url::parse(url).ok();
    url.and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default()
}

/// How the entries of a practitioner begin. Several can share a calendar, and
/// two practices as well: the ID is random.
fn prefix(resource: &str) -> String {
    format!("openprax-{}-", digest(&["resource", resource], 6))
}

/// An entry whose name changes with everything that is in it. The appointment
/// is random too, so the name gives nobody away.
fn entry(prefix: &str, mut busy: Busy, now: Timestamp) -> Entry {
    let (start, end) = (busy.start.to_string(), busy.end.to_string());
    let name = busy.name.as_deref().unwrap_or_default();
    let digest = digest(&["entry", &busy.uid, &start, &end, name], 16);
    // Some providers refuse the same ID a second time while the old entry is
    // still there.
    busy.uid.clone_from(&digest);
    Entry {
        name: format!("{prefix}{digest}.ics"),
        text: ics::write_one(&busy, now),
    }
}

fn digest(parts: &[&str], bytes: usize) -> String {
    let mut hash = Sha256::new();
    hash.update("openPrax calendar link");
    for part in parts {
        hash.update(part.len().to_le_bytes());
        hash.update(part);
    }
    let mut out = String::new();
    for b in hash.finalize().iter().take(bytes) {
        let _ = write!(out, "{b:02x}");
    }
    out
}
