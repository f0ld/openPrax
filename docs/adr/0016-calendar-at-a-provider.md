# ADR-016: The calendar on the phone, one way, over CalDAV

- Status: Accepted; built without a real account at any provider (A-92)
- Date: 2026-12-31
- Requirement: REQ-CAL-19, feedback of early users

## Context

Practitioners want to see their appointments on the phone or in the calendar
of another provider. Until now there was only a file (P5-19) that somebody had
to carry there. The specification of phase 5 excluded every network access and
every synchronisation (REQ-CAL-17), because an appointment at a Heilpraktiker
is a health datum and because openPrax promises that data stays in the
practice.

## Decision

- **CalDAV (RFC 4791).** iCloud, Nextcloud, GMX, WEB.DE, mailbox.org, Posteo
  and most others have it, and phones show those calendars by themselves or
  with an app. **Not Google and Microsoft:** Google accepts only OAuth with a
  client that it has registered and checked, Microsoft has no CalDAV. Both
  would need a registration of openPrax, a secret in a public program, or a
  server in between. The page says so and names the way around.
- **One way.** openPrax writes, deletes and lists names; it never reads what is
  in the calendar. Two-way would mean conflicts, foreign data in the practice
  and changes without an author.
- **Off until the Inhaber connects a calendar.** Without a connection nothing
  goes online. What goes there is what the calendar file has: today and later,
  times and „Belegt“; the name only if switched on for this connection, with
  a warning, never for blocked records and blocked times.
- **No list of what was sent.** Every entry is a file named after a hash of
  what is in it. A run lists the names, deletes its own that are not wanted any
  more and adds the missing ones. After a failure, a restore of a backup or a
  deletion on the phone the next run is right again.
- **A calendar is tried out first:** put an entry there, find it under its name,
  delete it. A provider that renames entries is refused, because openPrax could
  not take them away again.
- **The password goes to the provider only.** HTTPS always; redirects are
  followed by openPrax itself, only to the same host, one below it or a
  neighbour under the same domain. It is stored in the encrypted database: not
  in the settings, the logs, the audit log or an export. The page recommends an
  app password.
- **Runs in the background** after a change, after unlocking, once a day and
  1, 5, then every 15 minutes after a failure; never while openPrax is locked.
  A refused password is not tried again until somebody asks for it or unlocks
  again, so that the account at the provider is not locked.
- No new network library: `ureq`, as for the search for versions (ADR-010).
  `openprax-app` holds the protocol behind a trait and opens no connection.

## Consequences

- REQ-CAL-17 now says: nothing is sent **to patients**, and nothing at all
  without a connected calendar.
- The phone is only as current as the last time openPrax was open.
- An entry that is changed on the phone stays changed until the appointment
  changes; one that is deleted there comes back.
- With names the provider is a processor of health data (Art. 28 DSGVO). The
  documents of the practice name the provider and what it gets (TOM, records
  of processing, impact assessment).
- Not in the Flatpak, which has no network access.
