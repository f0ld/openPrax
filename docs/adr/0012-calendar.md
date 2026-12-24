# ADR-012: Appointments in practice time, versioned, deleted soon

- Status: Accepted
- Date: 2026-12-24
- Tickets: P5-02, P5-04, P5-06 to P5-09, P5-22

## Context

An appointment is a promise about a day and a time, it says that somebody is
treated here, and it is not part of the treatment record: the data-protection
authorities want it deleted soon after its day (section 3.2 of the
specification of phase 5). That is the opposite of everything else openPrax
stores, which is kept for ten years and never deleted by itself.

## Decision

- **Wall-clock time, not UTC.** Stored are the day and minutes since midnight.
  If the rules for summer time change, „Montag um zehn“ stays at ten. What
  happened at a moment (when a version was written, when somebody cancelled)
  stays UTC.
- **One zone per practice**, not that of the computer. The zone data is built in
  (`tzdb-bundle-always`), so every computer gives the same result. Times that
  the clock skips are refused, of an hour that comes twice the first one counts.
- **Versions instead of changes**, in one table without a parent, because
  nothing refers to an appointment. The newest version counts. The history lives
  no longer than the appointment.
- **No link from entries, services or invoices.** „Belongs together“ means same
  patient and same day. A link would have to survive the deletion or block it.
- **Series are plain appointments** with a common ID, without a rule for
  repeating.
- **The database allows overlaps.** Two patients at once are normal in many
  practices. Conflicts are hints with a reason.
- **Persons without a record** have a name and a phone number in a table of
  their own, which goes with their last appointment. When they become a patient,
  a new version names the record; the old versions stay as they were.
- **Deletion is automatic**, once a day, 1 to 12 months after the day of the
  newest version (default 3). An appointment kept for a claim stays until the
  claim is time-barred, three years after the end of its year. Appointments
  neither start nor move the retention of a record. A record with upcoming or
  kept appointments cannot be deleted.
- **Hours** are sets with a first day. A set never changes; one with the same
  first day replaces it. Sets and absences go when no day that is kept needs
  them.

### The clock decides what is deleted

Deletion cannot be undone, and a computer with an empty battery or a wrong year
is common. So every run leaves an event with its day in the audit log, and the
next run compares:

| Since the last run | What happens |
| --- | --- |
| never ran | the day is noted, nothing is deleted |
| same day | nothing |
| 1 to 7 days | deletion |
| 8 to 40 days (28 with a deletion period of one month) | the day is noted; deletion the next day |
| more, or the clock went back | the user is asked whether the date is right; still nothing is deleted on that day |

Only an answer by the Inhaber sets the new day. With this no jump that nobody
is asked about can reach an appointment that is still ahead: the longest silent
jump is as long as the shortest deletion period or shorter.

The specification wanted to compare with the last event of any kind in the
audit log. That does not hold: opening the practice writes events itself, so
with a wrong clock the last event would already carry the wrong time when the
deletion looks at it.

## Consequences

- `calendar_clean_up` events do not count as a change of the practice, or every
  day would need a new backup. The purge events of deleted appointments do.
- After a wrong clock was confirmed by mistake, the deletion of the next day is
  wrong too. The question therefore names both days and the number of
  appointments that would go.
- Deleted appointments stay in older backups until those are rotated out (A-37).
- A restored backup brings back appointments that were deleted since. The next
  run asks or waits a day and then deletes them again.
- Changing the zone moves no appointment. It changes „now“, the notice period
  and, later, the calendar file.
- Statistics about patients who miss appointments are not possible after a few
  months. That is intended.
