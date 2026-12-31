# Phase 5: Calendar and appointments

Details for section 8.2 of the specification. Law was read on 24 December 2026; what was not read in the original is marked as secondary. Nothing here is legal advice. Built so far: the foundation (P5-02 to P5-07, P5-22), automatic deletion (P5-09), the page, the form „Termin“ and the settings (P5-08, P5-10 to P5-13), series and the search for free times (P5-14, P5-15), names in the calendar file (P5-19), the templates (P5-23).

The phase is done when a practice can book by phone in under 10 seconds, sees at a glance who comes when and where, gets from a finished appointment to entry and services without typing the name again, and does not have to think about deleting old appointments.

**Terms.** An *appointment* („Termin“) is a time with a practitioner, for a patient, for a person without a record, or for nobody (*blocked time*, „Sperrzeit“). A *resource* is a practitioner or a room. A *series* („Serie“) is a group of single appointments booked together. *Practice time* is the wall-clock time at the practice.
| **REQ-CAL-19** | The Inhaber can connect the calendar of a practitioner with one at a provider (CalDAV, ADR-016), so that it shows on the phone. One way only. It gets what the calendar file has: today and later, times and „Belegt“; the name only if chosen for this connection after a warning, never for blocked records and blocked times. The password is stored in the encrypted database only and goes to no other host. openPrax touches no entry that is not its own; leaving takes its entries away. Nothing is sent while it is locked. | Tests against a simulated provider: discovery, foreign redirects, a wrong password, failures half-way, entries of others; what is sent equals the rules of the file; the password is in no file of the practice; e2e connects, changes, fails, locks and leaves over a real connection to a local server. |

## 1. Scope

| In (v0.6) | Out |
| --- | --- |
| Day, week and month view; list view for large fonts | Online booking (out of scope for v1), video consultation, any network access but a calendar that the Inhaber connects (REQ-CAL-19) |
| Practitioners and rooms, working hours, closing days, absences, public holidays per Bundesland | Shift planning, holiday entitlement, time recording of employees |
| Book, move, cancel, series, conflicts, „Nächster freier Termin“ | Reminders by email or SMS: phase 5b, only with consent (3.5) |
| Persons without a record (name and phone only) | Two-way sync; Google and Microsoft, which allow no simple sign-in (ADR-016); reading calendar files |
| Card, start page, services after a finished appointment | Waiting list, statistics about patients who miss appointments |
| Printed day list, slip with appointments for the patient, calendar file (.ics), by default without names | Import of old appointments from other programs (upcoming ones are entered by hand) |
| List of missed appointments; „Ausfallhonorar“ only after the tax adviser's answer (P5-21) | Proposing when a patient should come again (REQ-MDR-2) |

## 2. Requirements

| ID | Requirement | *Accept* |
| --- | --- | --- |
| **REQ-CAL-1** | Day, week and month view. The day view shows all practitioners side by side, the week view one practitioner or one room, the month view only numbers of appointments, holidays and closures. | A test feeds appointments and checks the computed blocks (day, lane, top, height). The month model contains no name. |
| **REQ-CAL-2** | Appointments are in practice time. A change to or from summer time never moves them. Times that do not exist are refused; no appointment crosses midnight. | An appointment at 10:00 is at 10:00 on 27 and on 28 March 2027, and one hour earlier in UTC on the second day. 02:30 on 28 March 2027 is refused; 02:30 on 31 October 2027 counts as the first one. Same results with the computer set to another time zone. |
| **REQ-CAL-3** | Overlaps (practitioner, room, patient), closures, holidays and times outside the working hours cause a warning that names the reason, never a block. | One test per reason; after confirming, the appointment is stored. |
| **REQ-CAL-4** | Every change creates a new version with author and time. Cancelled and missed appointments stay visible as such until they are deleted. A booking by mistake („Fehleingabe“) disappears from all views but stays in the history. | No API changes a version; the triggers refuse it; the audit chain verifies after book, move, cancel, delete. |
| **REQ-CAL-5** | A series creates single appointments (at most 52, at most 24 months ahead) after a preview that marks conflicts, closures and holidays per date. Changes apply to „Nur dieser Termin“ or „Dieser und alle folgenden“. The user always enters the interval. | A weekly series over a public holiday shows it in the preview; moving „alle folgenden“ leaves earlier and already changed states alone; all in one transaction. |
| **REQ-CAL-6** | Public holidays of the 16 states without network access, with the year from which a rule holds. Holidays that hold only in some municipalities can be switched on, each by itself. | Table test against the published holidays of all states for 2024 to 2030, incl. Berlin 8 May 2025 and 17 June 2028. |
| **REQ-CAL-7** | Appointments are deleted automatically once the deletion period after their day has passed (default 3 months, 1 to 12). Exception: one kept for a claim, at most until the claim is time-barred. | With a fake clock: gone from table, export, search and card the day after; each deletion is an event in the audit chain and `verify` succeeds; what stays in the audit chain confirms no guess (P4-26). |
| **REQ-CAL-8** | An appointment holds only what is needed for it: person, practitioner, room, time, type, a short organisational note. For persons without a record: name and phone number. | No field for a reason or an illness; the note says „Nur Organisatorisches, keine Gesundheitsangaben“; the dialog for a person without a record has exactly two fields about them. |
| **REQ-CAL-9** | Rights as in section 6, checked in `openprax-app`, not only in the UI. | One test per role and method. |
| **REQ-CAL-10** | A blocked or deleted record is not named in the calendar: „Gesperrte Akte“. No new appointment for it. | Test for calendar, day list, search for free times and .ics. |
| **REQ-CAL-11** | An appointment opens the card. „Erledigt“ offers the services of its type; nothing is recorded or billed without a click. | Test: setting „Erledigt“ alone creates no service and no entry. |
| **REQ-CAL-12** | A practice list shows appointments that are over but still open, and finished ones without an entry or service on that day. | Test of each case; both lists name the day on which the appointments will be deleted. |
| **REQ-CAL-13** | Day list as PDF: time, name, type, room; phone and birth date only on request. | The printout is logged; the temporary file is deleted on lock, as with all PDFs. |
| **REQ-CAL-14** | The calendar file (.ics) contains only times and „Belegt“. No name, type, note, number or room. **Owner's decision E-19 of 2026-12-27:** the Inhaber can switch on, for the whole practice, that the name of the person stands in place of „Belegt“ (off by default; then the file is byte for byte what it was). Nothing else is added, ever: no type, title, note, phone number, birth date, room or state. A blocked or deleted record and a blocked time stay „Belegt“. The name is escaped and folded (RFC 5545). | A test exports appointments full of marker texts and finds none of them in the file, with the option off and on (except the name); the file passes a parser that is not ours; names that try to add a line or a property do not. |
| **REQ-CAL-15** | The Art. 15 export contains all versions of the appointments that still exist. Persons without a record get the same on a sheet. | JSON validates against `schema/patient-export-v4.json`; the sheet contains every column stored about the person. |
| **REQ-CAL-16** | All of this works with the keyboard, with a screen reader and at 200 % font size. State is never shown by colour alone. | `a11y_check` passes; e2e books, moves, cancels without a mouse, at 100 % and 200 %. |
| **REQ-CAL-17** | openPrax sends nothing to patients, and without a connected calendar (REQ-CAL-19, since 2026-12-31) nothing at all. Phase 5b may only be built with recorded, revocable consent per channel. | Without a connection the run in the background asks for nothing (e2e counts the requests). |
| **REQ-CAL-18** | An „Ausfallhonorar“ is never created automatically, never printed with a diagnosis and never as a healing treatment. | Part of P5-21; until then no function writes such an invoice. |

## 3. Law

Confidence as in `docs/legal-review.md`. **DSB** = data-protection officer or authority, **RA** = lawyer, **StB** = tax adviser.

### 3.1 What appointment data is, and who may see it

| Question | Finding | Confidence | Consequence |
| --- | --- | --- | --- |
| Health data? | Yes, treat it as such. [Recital 35 GDPR](https://dsgvo-gesetz.de/erwaegungsgruende/nr-35/) counts information collected when registering for health services. The CJEU reads the term broadly: even an order of pharmacy-only medicine is health data ([C-21/23, press release 159/24](https://curia.europa.eu/jcms/upload/docs/application/pdf/2024-10/cp240159en.pdf)). | high | Same protection as the record; also for persons without a record. |
| Legal basis, extent | The data-protection conference (DSK, [position paper of 16 June 2025](https://datenschutzkonferenz-online.de/media/dskb/DSK-Beschluss_Positionspapier_Terminverwaltungsunternehmen.pdf)): Art. 6 Abs. 1 lit. b and Art. 9 Abs. 2 lit. h GDPR, no consent needed. Only what the appointment needs, „insbesondere“ name, birth date, practitioner, kind of appointment („Kontrolle, Röntgen“) and a way to reach the person. The paper is mainly about service providers but says the rules are the same for a calendar kept by the practice. It speaks of „Heilberufspraxen“ and does not name Heilpraktiker. | high | REQ-CAL-8. A short type is fine, a reason for the visit is not stored. |
| Who may see what | No source gives a list per role. Need-to-know follows from Art. 5 Abs. 1 lit. c and f, Art. 25 and 32 GDPR. | medium | Section 6. **DSB:** may Therapeuten see each other's appointments? |
| Purpose limitation | Collected to organise treatment. Evaluating how often a patient cancels, or measuring employees, is another purpose. | medium | No such statistics. **DSB/RA** before any is built. |
| Employees | Working hours and absences are employee data; an absence for illness is health data. Employment law was not researched. | medium | Absences have no reason field. **RA** if a practice wants more. |

### 3.2 Retention and deletion

**Part of the Behandlungsakte? No.** The DSK says so in clear words: entries in the calendar „sind als solche nicht Teil der Behandlungsdokumentation“; what has to be documented must be taken over into the record; the entries themselves are to be deleted „innerhalb einer kurzen Frist“ after the appointment. This fits [§ 630f Abs. 2 BGB](https://www.gesetze-im-internet.de/bgb/__630f.html), which lists findings and measures but no appointments. Confidence high for the principle. **The paper names no number of days.** **DSB:** is 3 months short enough?

Our reason for 3 months: many practices bill once a quarter, and disputes about missed appointments come up when the invoice arrives. This is a judgement, not a source.

**Tax law does not stand against it.** Appointment books are not among the documents to be kept under § 147 Abs. 1 AO, also not as „sonstige Unterlagen“ (Nr. 5): [FG Rheinland-Pfalz, 24 Aug 2011, 2 K 1277/10](https://www.iww.de/quellenmaterial/id/68349), for a hairdresser with complete daily records of income. Confidence medium–high: a lower court and another trade. As long as the calendar exists, a tax audit may ask for it ([§ 200 Abs. 1 AO](https://www.gesetze-im-internet.de/ao_1977/__200.html)); how far health data protects it is a question for the **StB** (see A-20).

What follows:

- Past appointments go after the deletion period, also those of current patients. The date of the treatment stays in the entries and services. The list of REQ-CAL-12 makes sure nothing is lost.
- They neither start nor extend the 10 years of the record.
- If a missed appointment matters for the treatment, „In Karteikarte vermerken“ writes a draft of a note into the record. The user edits and saves it.
- **Persons who never became patients** have no record and no retention duty. Name and phone go with their last appointment. If they become a patient, the appointment moves to the new record and the contact is deleted later with the old versions.
- **A claim** for a missed appointment is a reason to keep it (Art. 17 Abs. 3 lit. e GDPR). The mark „Für Forderung behalten“ ends when the user removes it, at the latest three years after the end of the year ([§§ 195](https://www.gesetze-im-internet.de/bgb/__195.html), [199 BGB](https://www.gesetze-im-internet.de/bgb/__199.html)).
- Deleted appointments stay in rotating backups, as deleted records do (L-09, up to a year). For appointments that is longer than their own period. **DSB.**
- Patients with master data but no treatment ever are a gap of the existing retention rules, not of the calendar. The contact makes them rare. Decision Q5-6.

### 3.3 Access of the patient and calendar files

- **Art. 15 GDPR** covers everything stored about the person, so also appointments, notes and old versions while they exist. The same rule as A-26: complete, without names of other people. Confidence high that they belong in it, medium for old versions.
- **A calendar file leaves the encryption** and usually ends in the cloud of a phone maker. That would be a transfer to a processor and perhaps to a third country (Art. 28, 44 ff. GDPR; DSK paper, no. 2, for service providers). Without names, types and notes only the practitioner's own times are left. Since the owner's decision of 2026-12-27 (Q5-4, A-31) the Inhaber can switch names on. Then the file holds names of people with an appointment in a health practice, which are health data, in a file that is not encrypted; a phone that copies it into a cloud may need a contract with that company (Art. 28 GDPR), and whoever can open the file or the phone sees them. A data-protection officer should look at this before a practice switches it on; the page says so. Copies that are already on phones cannot be called back.
- **A connected calendar (REQ-CAL-19, since 2026-12-31)** is a direct transfer to the provider. With times only it says when the practitioner is busy. With names the provider processes health data for the practice: Art. 28 GDPR, and Art. 44 ff. if it is outside the EU (Apple). openPrax cannot check whether there is a contract; the page warns before names can be chosen, and the documents of the practice name the provider (A-93).

### 3.4 Missed appointments

| Question | Finding | Confidence |
| --- | --- | --- |
| Is there a claim? | [§ 615 BGB](https://www.gesetze-im-internet.de/bgb/__615.html) applies to treatment contracts ([BGH, 12 May 2022, III ZR 78/21](https://openjur.de/u/2398228.html), full text read). It is the agreed fee itself, not damages. Needed: default of acceptance. Whether an appointment is a date fixed by the calendar (§ 296 BGB) or only organises the day depends on the circumstances: time reserved for one patient, recognisable for them, a notice period in the form. No claim if the practice could not have treated anyway (§ 297 BGB). | high for the rule, low for a single case |
| How much? | The agreed fee, less what was saved, earned with someone else in that time, or maliciously not earned (§ 615 S. 2). | high |
| 24-hour clause, flat amount | A form is AGB. The BGH left the validity **open**. Reported as void: 24 h and €75 without a way to show lack of fault (LG Berlin, 15 Apr 2005, 55 S 310/04); no fee when both sides moved the appointment (OLG Stuttgart, 17 Apr 2007, 1 U 154/06) — both only via the [Verbraucherzentrale](https://www.verbraucherzentrale.de/wissen/gesundheit-pflege/aerztinnen-und-kliniken/gebuehr-fuer-verpassten-arzttermin-ist-das-zulaessig-13939). For lump-sum damages the patient must be allowed to prove a lower loss ([§ 309 Nr. 5 BGB](https://www.gesetze-im-internet.de/bgb/__309.html)). | medium. **RA** for the wording |
| Who owes it? | The contracting party; for small children the parents (BGH, above). | high |
| VAT | **Unclear.** Three answers are possible: not taxable, because nothing was supplied; exempt like the treatment; taxable at 19 %, because a healing treatment did not take place (§ 4 Nr. 14 UStG exempts treatments that are „durchgeführt“). The [BMF letter of 12 Nov 2026](https://www.bundesfinanzministerium.de/Content/DE/Downloads/BMF_Schreiben/Steuerarten/Umsatzsteuer/Umsatzsteuer-Anwendungserlass/2026-11-12-abgrenzung-entgelt.pdf?__blob=publicationFile&v=3) (UStAE 1.3 Abs. 16d, after CJEU C-622/23) treats payments after the recipient ends a contract that was already begun as consideration. It is about taxable services and does not mention missed appointments, § 615 or healing treatments. | low. **StB before anything is built** |
| Reimbursed by insurers? | Not researched. The invoice only says what it is. | – |

Consequence: phase 5 records the facts (state, time of the cancellation, notice period) and shows the list. The invoice comes with P5-21 after the answer, as a separate invoice, without diagnosis, with an amount typed by the user.

### 3.5 Reminders (phase 5b)

- **Data protection:** the DSK demands **express consent** for messages about appointments, also mere reminders, and proof of it. Contact data only for the chosen channel. Confidence high (view of the authorities; no court decision found).
- **§ 7 UWG:** advertising by electronic mail needs prior express consent ([Abs. 2 Nr. 2](https://www.gesetze-im-internet.de/uwg_2004/__7.html)). Whether a plain reminder is advertising: a [dental trade article](https://www.zwp-online.info/zwpnews/wirtschaft-und-recht/recht/recall-und-datenschutz-terminerinnerungen-rechts-sicher-gestalten) says no; no court decision found. „Kommen Sie doch wieder“ (recall) very likely is. **RA.**
- openPrax already has the consent „Terminerinnerungen“ (`ConsentKind::Terminerinnerung`). Before 5b it needs the channel in its text (email or SMS).
- Rules for 5b: no sending without consent valid on that day; text without type and practice speciality; no automatic recall; a processor contract for any SMS service (Art. 28 GDPR).

### 3.6 Holidays

The rules, the act and the link for each state are in [`docs/holidays.md`](../holidays.md) (P5-03, read on 2026-12-24); the table in the program is `domain/src/holiday.rs`. The full text of the act could be read on an official page for six states (Bayern, Brandenburg, Bremen, Niedersachsen, Nordrhein-Westfalen, Sachsen); for the others only in a copy or from the laws that changed it, for Mecklenburg-Vorpommern not at all.

- **Traps:** 8 March in Berlin since 2019 and in Mecklenburg-Vorpommern since 2023; 20 September in Thüringen since 2019; 31 October in all states in 2017 and in the four northern states every year since 2018; Buß- und Bettag only in Sachsen; Berlin once on 8 May 2020, 8 May 2025 and 17 June 2028.
- **Only in some places:** Fronleichnam in Sachsen and Thüringen, Mariä Himmelfahrt in Bayern (in the Saarland everywhere), 8 August in the city of Augsburg. Bayern has two such days with different places, so `calendar.local_holidays` has to name the days; one switch for all is not enough.
- **Easter and Whit Sunday** are listed for Brandenburg (named in the act) and Hessen (the act makes every Sunday a holiday), not for the others. The calendar marks Sundays anyway.
- **Years:** the table begins in 2017. For earlier years it returns nothing, which means „not known“; the calendar must not show that as „no holidays“.
- **Two holidays on one day** stay two entries (1 May and Christi Himmelfahrt, next in 2160).

## 4. Data model (schema v15)

### 4.1 Decisions (ADR-012)

1. **Wall-clock time, not UTC.** The specification stores timestamps in UTC. An appointment is not a moment in the past but a promise: „Montag um zehn“. If the rules for summer time change, UTC would move it. Stored are the day and minutes since midnight. *When something was recorded* (`valid_from`, `notice_at`) stays UTC.
2. **One time zone per practice**, setting `calendar.time_zone`, default `Europe/Berlin`. „Today“ in the calendar and for its deletion follows it, not `TimeZone::system()`. Conversion only for the .ics file, the line for „now“ and the notice period, with `jiff` (disambiguation „compatible“ for the hour that comes twice, refusal for the one that is missing). Switch on the feature `tzdb-bundle-always`, so that a system without zone data gives the same results.
3. **Versions instead of changes in place**, although no law demands it here: „Der Termin war doch um elf“ is the usual dispute, and a claim needs proof. The history lives no longer than the appointment.
4. **No parent table.** Nothing refers to an appointment, so one table with `(appointment_id, version)` is enough: one row and one audit event per change.
5. **No link from services, entries or invoices to an appointment.** „Belongs together“ means same patient and same day and is derived. A stored link would have to survive the deletion or block it.
6. **Series are plain appointments** with a common `series_id`. No recurrence rule (RRULE): exceptions, conflicts and deletion would all need special cases.
7. **Overlaps are allowed by the database.** Two patients at once are normal in many practices (infusion and consultation). A constraint would force people to lie.

### 4.2 What changes how

| Table | Content | Changes | Audited |
| --- | --- | --- | --- |
| `calendar_resource` | Practitioners (with or without a user) and rooms | In place; switched off, not deleted | Yes |
| `appointment_type`, `appointment_type_service` | „Erstgespräch 90 min“, colour, proposed services | In place | Yes, services within the type's snapshot |
| `work_schedule`, `work_slot` | Opening hours of the practice, working hours per resource | Never; a new set from a day on, or in place of the one with the same day. Old sets are deleted when no day that is kept needs them | Yes, slots within the snapshot |
| `absence` | Closed or absent from – to | In place; deleted after the deletion period | Yes |
| `appointment_contact` | Name and phone of someone without a record | In place; deleted with the last appointment | Yes |
| `appointment_version` | Everything about an appointment | **Never; a new version** | Yes |
| `practice_detail` | `calendar.time_zone`, `.state` (code of the state), `.local_holidays` (names of the chosen days, one per line; none by default), `.grid_min` (15), `.delete_after_months` (3), `.notice_hours` (24), `.therapists_see_all` (`1`; see section 6), `.file_names` (`1`: names in the calendar file; anything else, also missing: off; set on its own, never with the others) | In place | Yes, as today |

The path of the calendar file belongs to the computer, not to the database, and so does what the program knows about the file on that disk: whether it holds names (`holds_names`). It is set before a file with names is written and cleared only after one without names was written, so a failed write never makes the program believe the file is clean.

### 4.3 Schema

The schema is in `crates/openprax-store/src/migrations/v015_calendar.sql`. Next to what 4.2 says, the database refuses: a gap in the versions, an appointment with a room as practitioner or the other way round, a change of the person (only somebody without a record may become a patient), a state other than „Geplant“ and „Fehleingabe“ for a blocked time, a time past midnight, overlapping hours in one set, and two sets for the same resource and day.

**State** is stored, because it is a statement by a person: „Geplant“ → „Angekommen“ → „Erledigt“; „Nicht erschienen“; „Abgesagt (Patient)“, „Abgesagt (Praxis)“; „Fehleingabe“. Every step can be corrected by a new version. Not every step is direct: what a claim rests on (missed, cancelled) never becomes „Erledigt“ with one click, only by way of „Geplant“. „Angekommen“ and „Erledigt“ need the day to have come, „Nicht erschienen“ the beginning to have passed. Once an appointment took place, was missed or cancelled, only its note can change. Moving somebody who had arrived to another day makes it „Geplant“ again. *Derived*: „Offen“ (planned, but over), „Kurzfristig abgesagt“ (`notice_at` later than start minus notice period), „ohne Eintrag“, „ohne Leistung“, conflicts, lanes.

### 4.4 Audit chain, deletion, start check

- **What stays after deletion.** A deleted appointment has few unknown fields: without a salt, somebody with the key could try all days and times until the hash in the audit chain fits. Since schema v14 every event has a random salt that is deleted with the row (P4-26, T39).
- **Deletion** runs in the background check after unlocking, at most once a day, in one transaction: put the appointment's id into `purge_guard` (it has no foreign key), delete all versions, one `record_purge` per version, then contacts without appointments, old absences and old schedules. The user column stays empty (done by the program). Decisive is the day of the newest version. Every run leaves an event `calendar_clean_up` with its day; what the next run may do follows from the days in between (table in ADR-012).
- **The start check** no longer keeps purged rows in memory (P4-26). With 15,000 appointments a year there will be more than 200,000 after ten years.
- **Deleting or blocking a record.** Purge removes remaining appointments first (new step in `remove_content`). A record with upcoming appointments, or with one kept for a claim, cannot be deleted. Blocking with upcoming appointments asks whether to cancel them.
- **Treatment ended:** booking for such a patient shows „Behandlung ist beendet“ and offers to reopen it.

### 4.5 Export

`appointments` joins the patient export: id, all versions with day, start, duration, practitioner, room, type, note, state, time of cancellation, author, time of the change. No colleagues beyond the names already exported today. **Schema v3, shared with phase 6** (P5-01). `appointment_contact` goes into `NOT_EXPORTED` with the reason „kein Patient; eigenes Blatt“.

## 5. Screens and workflows

### 5.1 Drawing the calendar in Slint

Slint (1.18) has a date picker but no calendar widget.

- **All geometry comes from Rust.** A pure function in `openprax-domain` turns appointments into blocks: column, lane, number of lanes, first minute, minutes, texts, state. Slint only multiplies. So the hard part has unit tests and a proptest (blocks in one lane never overlap; every appointment appears exactly once; the number of lanes is the largest number of simultaneous appointments).
- **Absolute positions in a `ScrollView` with an explicit content height**: `slots × slot height`, slot height in `rem` (1.5rem per 15 minutes), so that 100–200 % works. No nested layouts inside blocks: Slint reports wrong heights for wrapped text there. A block shows one to three single lines with `overflow: elide`; Rust decides how many from its length.
- **One `TouchArea` for the whole grid**, which computes the slot from the mouse position, plus one per block. A `TouchArea` per slot would create thousands of elements.
- **Order of drawing:** hours outside the working time (hatched, not only grey), closures and holidays with their name in the head, lines, blocks, line for „now“ (moved once a minute, only while the page is visible).
- **Colours:** eight pairs from a reviewed palette (`REVIEWED` in `a11y_check.rs`, at least 4.5:1, light and dark), given to the type. State as symbol and text: „✓“, „abgesagt“ struck through, „nicht erschienen“. Check that the bundled font has the symbols.
- **Narrow windows and large fonts** (`Screen.narrow`): instead of a grid a list per day with rows of explicit height. The user can choose the list at any time; it is also the better view for screen readers.
- The page and its models exist only while it is open (idle memory).
- **The focus stays in view** (`scroll.rs`, for all pages). Slint moves the focus with Tab but does not scroll to it, and skips text fields that are scrolled away as a whole. At 200 % most forms are longer than the window.

### 5.2 Page „Kalender“ (Strg+T)

Head: „Heute“, back and forward, date, „Tag | Woche | Monat | Liste“, practitioner or room, „Neuer Termin“, „Drucken“. Next to it, or below when narrow: the chosen appointment with its actions and history.

Keys count only while the grid has the focus, so letters never disturb typing: arrows move the cursor by slot and column, Page up/down by week (in the month by month), Pos1 = today, Enter = open or book, Einfg or „+“ = book also where something is, T/W/M/L = view, V = move („Verschieben“: choose the slot with the arrows, Enter; Esc gives up), A = arrived, E = done, Entf = cancel, N = hide names. All of them are also buttons. Strg+Umschalt+T opens the form for a new appointment from any page.

The cursor goes over an appointment in one step, not slot by slot; left and right go first through appointments at the same time, then to the next column. In the list it goes from row to row, and the heading of a day is a row, too, so that an empty day can be chosen. While the form is open, Enter takes the slot under the cursor into the form.

The form is part of the page and not a window in front of it: the calendar stays visible while somebody is on the phone, and shows where the new appointment would be. The grid is one stop in the tab order. Dragging with the mouse may come later; it is never the only way.

### 5.3 Workflows

- **Book.** Enter on a slot, or „Neuer Termin“ anywhere (command palette). One line understands „mo 14:30 müller 60 erstgespräch“; below it the same as fields, filled while typing. Patient search as in the palette. Without a hit: „Als neuen Patienten anlegen“ or „Nur Name und Telefon“. With several hits nobody is chosen: Enter alone must not book the wrong one of two people with the same name. What the line does not understand is shown, never guessed. *Accept:* booking a known patient in under 10 s without the mouse; proptest: the parser never panics and shows every result before saving.
- **Conflicts** are listed under the fields while typing: „Raum 1 ist von 14:00 bis 15:00 belegt (Müller)“. The button then reads „Trotzdem eintragen“; the first Enter in a field only moves the focus there, the second one saves.
- **Next free time.** Length, practitioner, optional room, weekdays, morning or afternoon → the next ten. Respects working hours, absences and holidays. *Accept:* < 100 ms over six months.
- **Series.** „Wiederholen: alle _ Wochen, _ mal“, preview per date, skip or move single dates. No interval is filled in (REQ-MDR-2).
- **Move and cancel.** Cancelling asks who cancelled and when the message came (default: now); no field for a reason. A late cancellation is shown as such, without a consequence.
- **On the day.** The start page shows „Heute“: time, name, type, room, state. One key each for arrived, open card, done.
- **From the appointment to the record.** Enter opens the card (logged as today). The new entry gets the day of the appointment as its date. „Erledigt“ opens the panel „Leistungen“ with the services of the type, or of the last visit as now, unsaved.
- **On the card:** „Termine“ with the next ones and those not deleted yet, „Neuer Termin“, „Termine drucken“.
- **Missed.** List „Nicht erschienen und kurzfristig abgesagt“ with day, booked since, time of the cancellation, „Für Forderung behalten“, „In Karteikarte vermerken“, and with P5-21 „Ausfallhonorar“.
- **Open ends** (REQ-CAL-12): a count on the start page, only if there are any. *As built:* both lists are on one page, „Nachbereitung“, with appointments before today; those of today are in „Heute“. A finished one is listed if there is *neither* an entry *nor* a service of its day, because one of them is enough to keep the date of the treatment. So a treatment without a fee does not stay on the list for months, but a forgotten fee is not found here either. Appointments of blocked records are left out, because nothing may be added to them. The Empfang does not see which finished ones lack an entry.

### 5.4 Printing and files

- **„Tagesliste“** (Typst, A4): one day, all practitioners or one. Foot: „Enthält Gesundheitsdaten. Nach Gebrauch vernichten.“ Also the answer to a power cut: „Morgen drucken“.
- **„Terminzettel“** for the patient: the next appointments of one patient with the address of the practice. No type, because it is carried around.
- **Calendar file.** A small writer of our own ([RFC 5545](https://www.rfc-editor.org/rfc/rfc5545)): CRLF, folding at 75 octets, UTC times (so no `VTIMEZONE`), `SUMMARY:Belegt` (with the option on: `SUMMARY:` and the name of the person, escaped (backslash, semicolon and comma get a backslash) and with every control character turned into a blank, folded at 75 octets without cutting a character or an escape; „Belegt“ for a blocked record, a blocked time and a name that is empty), `CLASS:PRIVATE`, `UID` as a hash of the id. One practitioner per file. Written once on request, or kept up to date in a chosen file after every change and never while locked. The dialog says what a new file holds: „Eine neue Datei enthält nur Zeiten, keine Namen.“ or, with names, that it holds the names, that whoever can open the file or the phone sees them, and that copies on phones cannot be called back.
- **Names in the calendar file** (E-19) are chosen on the page „Kalender einrichten“, not in the form of the other rules, so that saving the rules cannot switch them on. Switching on needs a ticked box next to the warning (not encrypted; names of people with an appointment in a health practice are health data; phones often copy calendars to a cloud, which can need a contract; anyone who can open the file or phone sees the names). Switching off is one step. Whoever switches rewrites the file that is kept up to date at once, without or with names. If that fails (the stick is gone), the page says that the old file still holds names, the calendar page says so as long as it is true, and the file is written again as soon as the calendar opens and the place is there. The access log tells whether a file held names: „Kalenderdatei gespeichert (nur Zeiten)“, „… (mit Namen)“, and when a file that is kept up to date starts to hold names „… enthält jetzt Namen“. „Namen verbergen“ (T40) is for the screen only and does not change the file.

## 6. Rights

Two new permissions, `ReadCalendar` and `WriteAppointments`. Resources, hours, absences, types and settings need `ManagePractice`.

| | Inhaber | Therapeut | Empfang | Abrechnung |
| --- | --- | --- | --- | --- |
| See the calendar, day list, card panel „Termine“ | yes | yes | yes | no |
| Book, move, cancel, set the state | yes | yes | yes | no |
| The two rows above for the appointments of others (E-18) | yes | yes; no, if the Inhaber limits it | yes | no |
| Limit the Therapeuten to their own appointments (E-18) | yes (`ManagePractice`) | no | no | no |
| Name behind a „Gesperrte Akte“ | yes (`ReadBlocked`, reason, logged) | no | no | no |
| From the appointment to entries | yes | yes | no: opens master data | no |
| Propose services after „Erledigt“ | yes | yes | no | – |
| Missed appointments | yes | yes | yes | with P5-21: day, name and state only |
| Write an „Ausfallhonorar“ (P5-21) | yes | no | no | yes |
| Sheet for a person without a record (Art. 15) | yes (`ExportRecords`) | yes | no | no |
| Calendar file | yes | own times | no | no |
| Switch names in the calendar file on or off (E-19) | yes (`ManagePractice`) | no | no | no |
| Rooms, hours, types, absences, deletion period | yes | no | no | no |
| Confirm the date of the computer before the deletion goes on (ADR-012) | yes (`DeleteRecords`) | no | no | no |

**Only their own (owner's decision E-18 of 2026-12-27, A-32).** `calendar.therapists_see_all` in `practice_detail`: `1` or missing is everybody (default), anything else is only the calendars whose `resource.user` is the signed-in Therapeut. Every function in `openprax-app` that reads or changes appointments asks `Session::calendar_sight`; what is not in it is left out of lists and refused (`Forbidden`) when it is asked for by its ID, also for persons without a record who come only to others. Hints about conflicts say when a room or a patient is taken, not for whom or with whom. The slip for the patient says that appointments with others are not on it. A Therapeut without a calendar of their own sees no appointment; the calendar, the card and the start page say why and whom to ask. A limited Therapeut has no view of a room: with only their own bookings in it, the room would look free. Lists, counts and empty pages say that they are about the own calendar. The setting is on the page „Kalender einrichten“, which names every Therapeut who has no calendar yet; the records of processing (A 6) say what is set.

The automatic deletion needs no right: it runs for whoever is signed in, because nobody chooses what is deleted. The calendar shows „Gesperrte Akte“ to the Inhaber too, also after the record was opened with a reason; only the list on the opened card and the history of its appointments are complete then. For a blocked record an appointment can still be cancelled, withdrawn or kept for a claim, nothing else.

Logged in the access log: opening the record of a patient (as today), day list, calendar file, sheet for a person without a record, name behind a blocked record. Not logged: looking at a day or week, as with the lists of invoices (T35); stated in the record of processing.

## 7. Performance budgets

**Reference data**, on top of today's: 3 practitioners, 2 rooms, 20 appointments per practitioner and day, 250 days a year. Deletion period 12 months (the worst allowed) and 5,000 upcoming ones: 20,000 appointments in 30,000 versions. In the audit chain also ten years of deleted ones: 150,000 appointments, 225,000 versions, 225,000 purge events.

| Metric | Budget |
| --- | --- |
| Open day or week, incl. conflicts and lanes | < 100 ms |
| Open month | < 100 ms |
| Book, move, change the state, incl. conflict check | < 30 ms |
| Save a series of 52 | < 200 ms |
| Conflicts while typing | < 50 ms per keystroke |
| Next free time over six months | < 100 ms |
| Open a Karteikarte, now with „Termine“ | < 100 ms (unchanged) |
| Day list as PDF | < 300 ms |
| Daily deletion (60 appointments) | < 200 ms, in the background |
| Idle memory, week view open | **< 150 MB (unchanged; 150 MB today, P4-25)** |
| Start check | measured and noted (12 s today); must not keep a list of deleted rows |

Idle memory is the tightest one. If unloading the page does not suffice, memory has to be found elsewhere before this phase is released (P4-25), not by raising the budget silently.

## 8. New threats (T40–T49; the salt is T39)

| # | STRIDE | Threat | Mitigation |
| --- | --- | --- | --- |
| T40 | I | Names on a screen that people at the reception can read | Button and key „Namen verbergen“ (initials) for the calendar and „Heute“; automatic lock (T3) as before; hint about the position of the screen in the TOM template |
| T41 | I | A calendar file lands in a cloud folder | By default it holds no names, types or notes (REQ-CAL-14); only the times are visible. With the option (E-19, off by default, only the Inhaber, deliberate confirmation next to the warning) only the name of the person is added, never for blocked records or blocked times; switching off rewrites a file that is kept at once, and a file that could not be rewritten is reported; copies on phones cannot be called back; warning; logged with „mit Namen“ |
| T42 | I | A printed day list is left lying about | Only what is needed; note in the foot; private temporary file; logged; paper is up to the practice |
| T43 | I | Illnesses end up in types and notes, visible to Empfang | No such field; hint in the dialog and when creating types; Q5-7. Cannot be enforced |
| T44 | I | Old appointments pile up into a profile of a patient | Automatic deletion (REQ-CAL-7), no statistics |
| T45 | I | The calendar shows blocked or deleted patients | Name resolved in one place in the app layer, by right and state (REQ-CAL-10) |
| T46 | I | Reasons for the absence of employees become known | No reason stored; colleagues see „Abwesend“ |
| T47 | R/T | The history of an appointment is changed to claim a fee, or a claim is denied | Versions, audit chain, `notice_at` is a statement by the user and shown as such, together with when it was entered |
| T48 | T/D | Wrong time zone or clock: appointments move, or are deleted too early | Practice time instead of system zone; no deletion when the clock is before the last run of the deletion or more than 40 days after it: then ask first; after a break of more than a week one day later (ADR-012) |
| T49 | T | Text in names or notes acts as code | Typst gets data only (T22); the .ics holds no free text at all, except the name when the option is on: escaped, control characters replaced, folded; tests with names that try to end the line, add a property or an event |

Existing entries touched: T3 (the calendar is the page most often left open; its models are dropped on lock), T18 (blocked records), T35 (role Abrechnung).

## 9. Open decisions

Every row can be built with the assumption; nothing waits except P5-21.

| # | Decision | Recommendation = assumption for now | Who |
| --- | --- | --- | --- |
| Q5-1 (A-28) | Deletion period | 3 months, adjustable 1–12; the same for persons without a record | Owner, **DSB** |
| Q5-2 (A-29) | „Ausfallhonorar“ in this phase? | Record facts and list now; the invoice only after the answer on VAT (P5-21). Until then practices write it outside openPrax | Owner, **StB**, **RA** |
| Q5-3 (A-30) | Does the role Abrechnung see the calendar? | No; with P5-21 only the list of missed appointments | Owner |
| Q5-4 (A-31) | Names or patient numbers in the calendar file | **Decided by the owner on 2026-12-27:** an option for the name of the person, off by default, never patient numbers, types, notes, phone numbers or birth dates. The earlier answer was „Never; „Belegt“ is enough to see whether there is time“. A data-protection officer should look at it | Owner, **DSB** |
| Q5-5 (A-32) | Do Therapeuten see and change each other's appointments? | **Decided by the owner on 2026-12-27:** yes by default, and the Inhaber can limit them to their own (section 6) | Owner, **DSB** |
| Q5-6 (A-33) | Delete master data of people who were never treated before 10 years have passed | Yes, on request of the Inhaber, if there is no entry, service, invoice or file. Its own ticket outside this phase | Owner, **DSB** |
| Q5-7 (A-34) | Free note on an appointment | Yes, 200 characters, with the hint. Without it people write into the name | Owner |
| Q5-8 (A-35) | Notice period and grid | 24 hours, 15 minutes; both adjustable. The 24 hours have no legal force of their own | Owner |
| Q5-9 (A-36) | Holidays change by law | Table in the program, reviewed for every release; own closing days bridge the gap | Owner |
| Q5-10 (A-37) | Appointments stay in backups longer than their period | Accept, describe in the TOM template | **DSB** |
| Q5-11 (A-38) | Reminders in 5b: which channel first | Email through the practice's own mail program (a prepared message, sent by hand): no processor, no network code | Owner, **RA** |

Side result: § 630f BGB now says „Behandlungsakte“ (read in the original), which settles the open wording question of L-02.

## 10. Backlog

Order = build order. Every ticket ends with tests and, if visible, a line in the changelog.

**Shared files**, because phase 6 is built at the same time:

| Code | Files |
| --- | --- |
| **M** | `openprax-store/src/migrations/`, `migrate.rs`, `SNAPSHOTS` in `audit.rs` |
| **X** | `openprax-store/src/export.rs`, `openprax-app/src/export.rs`, `schema/patient-export-v4.json` |
| **P** | `purge.rs`, `retention.rs` |
| **R** | `openprax-domain/src/role.rs` |
| **U** | `openprax-ui`: `main.rs`, `main.slint`, `shell.slint` |
| **K** | `commands.rs`, `a11y_check.rs`, `e2e.rs` |
| **B** | `benches/budgets.rs`, `xtask/src/fake.rs`, `demo.rs`, `docs/performance.md` |
| **D** | Compliance templates, `docs/` registers (assumptions, legal review, threat model, glossary), quick-start guide |
| **V** | Billing: `VatKind`, invoice template, Z3, DATEV |
| **C** | `CHANGELOG.md` |

New files belong to phase 5 alone: `domain/src/calendar.rs`, `domain/src/holiday.rs`, `store/src/calendar.rs`, `app/src/calendar.rs`, `ui/src/calendar_ui.rs`, `ui/ui/calendar.slint`, `docs/src/daylist.rs` with its template.

| Ticket | Content | Crates | Needs | Parallel? | Shared |
| --- | --- | --- | --- | --- | --- |
| **Foundations** | | | | | |
| **P5-01** | **Common ground with phase 6, one ticket on `main` before the branches split.** Numbers are in `docs/spec/README.md` (the schema version is the *position* in `MIGRATIONS`, so P5-04 has to be merged before the migration of phase 6; if phase 6 is ready first, swap the numbers instead of leaving a gap). Export v3 with both new parts, optional until built. Add once: both pages with navigation entry and empty module, all new permissions, palette entries, one heading per phase in the changelog. | all | – | **No, first** | M X R U K D C |
| **P5-02** | Practice time: day and minutes, `jiff` conversion, `tzdb-bundle-always`, states and allowed steps, late cancellation. | domain | – | yes | – |
| **P5-03** | Holidays: Easter, table of the states with links to the acts, local ones. | domain | – | yes | – |
| **P5-04** | Schema v15 with triggers and snapshots; lists `EXPORTED` / `NOT_EXPORTED`; appointments in `remove_content`. ADR-012. | store | P5-01 | no | M X P D |
| **P5-05** | *Done with P4-26:* start check without a list of deleted rows. | store | – | – | – |
| **P5-06** | Conflicts, lanes and blocks, next free time as pure functions with proptests. | domain | P5-02 | yes | – |
| **P5-07** | Store and session: read a range, book, move, state, rights, names of blocked records, persons without a record. | store, app | P5-04, P5-06 | no | – |
| **P5-08** | Settings: practitioners, rooms, hours, absences, types with services, state, zone, deletion period. | app, ui | P5-03, P5-07 | yes | U K C |
| **P5-09** | Automatic deletion with clock check, claims kept, old absences and schedules. | store, app | P5-07 | yes | P |
| **Calendar** | | | | | |
| **P5-10** | Page with day view: grid component, cursor, details, hiding names. | ui | P5-07 | no | U K C |
| **P5-11** | Week, month and list view, layout at 200 %. | ui | P5-10 | yes | K |
| **P5-12** | Dialog „Termin“, quick line with parser, person without a record → patient. | domain, app, ui | P5-10 | no | K C |
| **P5-13** | Move, cancel, states, history. | ui | P5-12 | no | K C |
| **P5-14** | Series with preview. **Done.** | domain, app, ui | P5-12 | yes | K C |
| **P5-15** | „Nächster freier Termin“. **Done.** | app, ui | P5-12 | yes | K C |
| **Connections** | | | | | |
| **P5-16** | Card panel „Termine“, start page „Heute“, note into the record, warnings on ending, blocking, deleting. **Done.** | app, ui | P5-13 | yes | U K P C |
| **P5-17** | „Erledigt“ → services; lists of open ends (REQ-CAL-12). **Done.** | app, ui | P5-16 | yes | U C |
| **P5-18** | „Tagesliste“ and „Terminzettel“. **Done.** | docs, app, ui | P5-07 | yes | C |
| **P5-19** | Calendar file, with names as an option of the Inhaber (E-19, 2026-12-27). **Done.** | domain, app, ui | P5-07 | yes | C |
| **P5-20** | List of missed appointments, keeping for a claim. **Done.** | app, ui | P5-13 | yes | C |
| **P5-21** | **Blocked by the tax adviser (Q5-2).** „Ausfallhonorar“: recorded agreement, amount by hand with a hint at § 615 S. 2, own invoice without diagnosis. If it is not taxable: a new VAT kind. The `CHECK` on `vat` is unnamed in three tables, so they are rebuilt in a **migration of its own** (snapshots must stay the same byte for byte); exports follow. | all | P5-20, answer | alone | M V X D C |
| **Compliance** | | | | | |
| **P5-22** | Appointments in the Art. 15 export (v3) and sheet for persons without a record. | store, app | P5-07 | yes | X C |
| **P5-23** | Templates: records of processing (calendar now inside openPrax), patient notice (turns approved ones into drafts: **once together with phase 6**), DSFA, TOM. **Done:** A 6 and A 7 in the records, the patient notice, TOM and DSFA; the patient notice is a draft again for every practice that approved the old text (the approval holds a fingerprint of the template), so the one release with phase 6 is this one. | docs | P5-19 | yes | D C |
| **Gate** | | | | | |
| **P5-24** | Demo and reference data, budgets, idle memory. **Done**: idle memory 147–148 MB with the week view open (budget 150 MB), reference data with the mix of section 7 (`benches/calendar.rs`, `cargo xtask fake-data`), budgets for the lists of open ends and of missed appointments and for the day list as PDF, numbers in `docs/performance.md`; the demo (c00–c60) is in `demo_calendar.rs`. | app, xtask | P5-17 | yes | B |
| **P5-25** | Threat model, registers, glossary, quick-start guide. **Part done:** glossary, a calendar section in the quick-start guide (and the number of setup steps made right), known problems. Threat model and registers checked against the code on 2026-12-27 (new: T77; T30 with the password). **Open:** the guide after the usability test (P5-27). | – | P5-23 | yes | D |
| **P5-26** | Review by a data-protection officer (3.1, 3.2) and a lawyer (3.4, 3.5). | – | P5-23 | yes | D |
| **P5-27** | Usability test: book by phone, move, day with ten patients, at 100 % and 200 %. | – | P5-24 | yes | – |
| **P5-28** | Release. | – | all but P5-21 | no | C |

**Working next to phase 6.** Merge P5-01 and P5-04 early. Then only U, K, X, D and C are touched by both; keep these commits small and merge `main` daily. P5-02, P5-03 and P5-06 can start at once, in parallel, without touching anything phase 6 needs. If phase 6 changes `VatKind` for the sale of products, that work and P5-21 must not run at the same time.

## 11. Not verified

- The length of the „short period“ for deletion: no source gives a number.
- VAT on the „Ausfallhonorar“ and the validity of 24-hour clauses: open, see 3.4.
- Court decisions on reminders by email or SMS: none found. The recommendations of the Bundesärztekammer could not be downloaded.
- LG Berlin 55 S 310/04 and OLG Stuttgart 1 U 154/06: only as reported by the Verbraucherzentrale.
- Holidays: the acts that could be read only in a copy, and the list in the act of Mecklenburg-Vorpommern (rows marked „not verified“ in `docs/holidays.md`).
- Employment law on absences.
- Memory and speed figures for the new parts are estimates; nothing was built or measured. The German labels of Slint's date picker were not checked.
