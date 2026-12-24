-- Schema v15 (P5-04): calendar (spec phase 5, ADR-012).
--
-- Times are wall-clock times of the practice: a day and minutes since midnight,
-- never UTC. What happened at a moment (`valid_from`, `notice_at`) stays UTC.
-- An appointment is not part of the treatment record: it is deleted soon after
-- its day and does not touch the retention of the record. Overlaps are allowed.

-- Practitioners and rooms. Switched off, never deleted: appointments refer to
-- them.
CREATE TABLE calendar_resource (
    id         TEXT PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind IN ('person', 'room')),
    user_id    TEXT UNIQUE REFERENCES user (id),
    name       TEXT NOT NULL CHECK (name <> ''),
    colour     INTEGER NOT NULL CHECK (colour BETWEEN 0 AND 7),
    position   INTEGER NOT NULL,
    active     INTEGER NOT NULL CHECK (active IN (0, 1)),
    updated_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    CHECK (kind = 'person' OR user_id IS NULL)
) STRICT;

CREATE TABLE appointment_type (
    id           TEXT PRIMARY KEY,
    title        TEXT NOT NULL CHECK (title <> ''),
    duration_min INTEGER NOT NULL CHECK (duration_min BETWEEN 5 AND 1440),
    colour       INTEGER NOT NULL CHECK (colour BETWEEN 0 AND 7),
    active       INTEGER NOT NULL CHECK (active IN (0, 1)),
    updated_at   TEXT NOT NULL,
    author_id    TEXT NOT NULL REFERENCES user (id)
) STRICT;

-- Services proposed when such an appointment is done; part of the snapshot of
-- the type.
CREATE TABLE appointment_type_service (
    type_id    TEXT NOT NULL REFERENCES appointment_type (id),
    position   INTEGER NOT NULL CHECK (position > 0),
    service_id TEXT NOT NULL REFERENCES service (id),
    quantity   INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 999),
    PRIMARY KEY (type_id, position)
) STRICT;

-- One set of hours per resource and first day; no resource = the opening hours
-- of the practice. A set never changes, a new one takes its place.
CREATE TABLE work_schedule (
    id          TEXT PRIMARY KEY,
    resource_id TEXT REFERENCES calendar_resource (id),
    valid_from  TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id)
) STRICT;
-- An index of its own: NULL is never equal to NULL in a UNIQUE constraint.
CREATE UNIQUE INDEX work_schedule_start ON work_schedule (coalesce(resource_id, ''), valid_from);

CREATE TABLE work_slot (
    schedule_id TEXT NOT NULL REFERENCES work_schedule (id),
    weekday     INTEGER NOT NULL CHECK (weekday BETWEEN 1 AND 7), -- 1 = Monday
    start_min   INTEGER NOT NULL CHECK (start_min BETWEEN 0 AND 1439),
    end_min     INTEGER NOT NULL CHECK (end_min > start_min AND end_min <= 1440),
    PRIMARY KEY (schedule_id, weekday, start_min)
) STRICT;

-- No resource = the whole practice is closed. There is no column for the
-- reason: it could be an illness.
CREATE TABLE absence (
    id          TEXT PRIMARY KEY,
    resource_id TEXT REFERENCES calendar_resource (id),
    from_day    TEXT NOT NULL,
    to_day      TEXT NOT NULL CHECK (to_day >= from_day),
    start_min   INTEGER CHECK (start_min BETWEEN 0 AND 1439),
    end_min     INTEGER CHECK (end_min > start_min AND end_min <= 1440),
    updated_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id),
    CHECK ((start_min IS NULL) = (end_min IS NULL))
) STRICT;

-- Someone with an appointment but without a record: name and phone number,
-- nothing else (REQ-CAL-8).
CREATE TABLE appointment_contact (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL CHECK (name <> ''),
    phone      TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;

-- The newest version counts. There is no parent table, because nothing refers
-- to an appointment. Without patient and contact it is a blocked time.
CREATE TABLE appointment_version (
    appointment_id TEXT NOT NULL,
    version        INTEGER NOT NULL CHECK (version > 0),
    -- Booked together with others.
    series_id      TEXT,
    patient_id     TEXT REFERENCES patient (id),
    contact_id     TEXT REFERENCES appointment_contact (id),
    person_id      TEXT NOT NULL REFERENCES calendar_resource (id),
    room_id        TEXT REFERENCES calendar_resource (id),
    day            TEXT NOT NULL,
    start_min      INTEGER NOT NULL CHECK (start_min BETWEEN 0 AND 1439),
    duration_min   INTEGER NOT NULL CHECK (duration_min >= 5 AND start_min + duration_min <= 1440),
    type_id        TEXT REFERENCES appointment_type (id),
    -- The name of the type when it was booked, or of a blocked time.
    title          TEXT NOT NULL,
    note           TEXT NOT NULL,
    status         TEXT NOT NULL CHECK (status IN ('planned', 'arrived', 'done', 'missed',
        'cancelled_patient', 'cancelled_practice', 'withdrawn')),
    -- When the patient cancelled, as the user says; decides whether it was in
    -- time.
    notice_at      TEXT CHECK (notice_at IS NULL OR status = 'cancelled_patient'),
    -- 1 = needed for a claim, not deleted with the others.
    hold           INTEGER NOT NULL CHECK (hold IN (0, 1)),
    valid_from     TEXT NOT NULL,
    author_id      TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (appointment_id, version),
    CHECK (patient_id IS NULL OR contact_id IS NULL),
    CHECK (patient_id IS NOT NULL OR contact_id IS NOT NULL OR status IN ('planned', 'withdrawn')),
    CHECK (hold = 0 OR status IN ('missed', 'cancelled_patient'))
) STRICT;
CREATE INDEX appointment_day ON appointment_version (day, person_id);
CREATE INDEX appointment_patient ON appointment_version (patient_id, day) WHERE patient_id IS NOT NULL;
CREATE INDEX appointment_contact_ref ON appointment_version (contact_id) WHERE contact_id IS NOT NULL;
CREATE INDEX appointment_series ON appointment_version (series_id, day) WHERE series_id IS NOT NULL;

-- --- Rules -------------------------------------------------------------------

CREATE TRIGGER calendar_resource_kind BEFORE UPDATE ON calendar_resource
WHEN NEW.kind <> OLD.kind OR NEW.id <> OLD.id
BEGIN SELECT RAISE(ABORT, 'a practitioner never becomes a room'); END;
CREATE TRIGGER calendar_resource_no_delete BEFORE DELETE ON calendar_resource
BEGIN SELECT RAISE(ABORT, 'calendar_resource is never deleted'); END;
CREATE TRIGGER appointment_type_no_delete BEFORE DELETE ON appointment_type
BEGIN SELECT RAISE(ABORT, 'appointment_type is never deleted'); END;

CREATE TRIGGER work_schedule_no_update BEFORE UPDATE ON work_schedule
BEGIN SELECT RAISE(ABORT, 'work_schedule never changes'); END;
CREATE TRIGGER work_slot_no_update BEFORE UPDATE ON work_slot
BEGIN SELECT RAISE(ABORT, 'work_slot never changes'); END;
CREATE TRIGGER work_slot_overlap BEFORE INSERT ON work_slot
WHEN EXISTS (SELECT 1 FROM work_slot WHERE schedule_id = NEW.schedule_id AND weekday = NEW.weekday
             AND start_min < NEW.end_min AND NEW.start_min < end_min)
BEGIN SELECT RAISE(ABORT, 'working hours overlap'); END;

CREATE TRIGGER appointment_version_order BEFORE INSERT ON appointment_version
WHEN NEW.version <> 1 + (SELECT coalesce(max(version), 0) FROM appointment_version
                         WHERE appointment_id = NEW.appointment_id)
BEGIN SELECT RAISE(ABORT, 'appointment versions must follow each other'); END;
CREATE TRIGGER appointment_version_resources BEFORE INSERT ON appointment_version
WHEN (SELECT kind FROM calendar_resource WHERE id = NEW.person_id) IS NOT 'person'
  OR (NEW.room_id IS NOT NULL
      AND (SELECT kind FROM calendar_resource WHERE id = NEW.room_id) IS NOT 'room')
BEGIN SELECT RAISE(ABORT, 'an appointment is with a practitioner in a room'); END;
-- A contact may become a patient. A patient never becomes somebody else, and
-- neither does a contact.
CREATE TRIGGER appointment_version_same_person BEFORE INSERT ON appointment_version
WHEN EXISTS (SELECT 1 FROM appointment_version o
             WHERE o.appointment_id = NEW.appointment_id AND o.version = NEW.version - 1
             AND (NEW.patient_id IS NOT o.patient_id OR NEW.contact_id IS NOT o.contact_id)
             AND NOT (o.contact_id IS NOT NULL AND NEW.patient_id IS NOT NULL))
BEGIN SELECT RAISE(ABORT, 'the appointment belongs to somebody else'); END;

CREATE TRIGGER appointment_version_no_update BEFORE UPDATE ON appointment_version
BEGIN SELECT RAISE(ABORT, 'appointment_version is append-only'); END;
-- Deleted as a whole, after the deletion period or with the record. The guard
-- of v7 holds the ID of the appointment then.
CREATE TRIGGER appointment_version_no_delete BEFORE DELETE ON appointment_version
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.appointment_id)
BEGIN SELECT RAISE(ABORT, 'appointment_version is append-only'); END;
