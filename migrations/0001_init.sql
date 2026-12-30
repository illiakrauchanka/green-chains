-- Green Chains: initial schema.
--
-- Vocabulary: a thread is one work task, a bead is one stage of a thread.
-- See docs/data-model.md for the reasoning behind each table.
--
-- Conventions
--   * Every table is STRICT (SQLite 3.37 or newer).
--   * Timestamps are TEXT in UTC, RFC 3339 with milliseconds,
--     for example 2026-12-30T23:15:00.000Z. They sort as text and work
--     with julianday() for durations.
--   * Enums are TEXT columns guarded by CHECK constraints.
--   * Foreign keys need PRAGMA foreign_keys = ON on every connection.
--     sqlx turns it on by default; with rusqlite set it after opening.

-- Kinds of task and the stages each kind usually goes through.

CREATE TABLE thread_types (
    id          INTEGER PRIMARY KEY,
    key         TEXT    NOT NULL UNIQUE,
    name        TEXT    NOT NULL,
    description TEXT
) STRICT;

CREATE TABLE stage_templates (
    id             INTEGER PRIMARY KEY,
    thread_type_id INTEGER NOT NULL REFERENCES thread_types (id) ON DELETE CASCADE,
    position       INTEGER NOT NULL CHECK (position >= 1),
    key            TEXT    NOT NULL,
    name           TEXT    NOT NULL,
    UNIQUE (thread_type_id, position),
    UNIQUE (thread_type_id, key)
) STRICT;

-- People who show up on beads: reviewers, approvers, whoever we wait on.

CREATE TABLE people (
    id            INTEGER PRIMARY KEY,
    display_name  TEXT NOT NULL,
    slack_user_id TEXT UNIQUE,
    github_login  TEXT UNIQUE,
    email         TEXT UNIQUE,
    notes         TEXT,
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

-- Threads. A thread that branched off a bead of another thread points at
-- that bead through parent_bead_id. SQLite allows the forward reference to
-- beads, which is created next.

CREATE TABLE threads (
    id             INTEGER PRIMARY KEY,
    title          TEXT    NOT NULL,
    thread_type_id INTEGER REFERENCES thread_types (id) ON DELETE SET NULL,
    parent_bead_id INTEGER REFERENCES beads (id) ON DELETE SET NULL,
    source         TEXT    NOT NULL DEFAULT 'other'
                   CHECK (source IN ('slack', 'ticket', 'ciso', 'wiz', 'cve', 'self', 'other')),
    status         TEXT    NOT NULL DEFAULT 'open'
                   CHECK (status IN ('open', 'done', 'dropped')),
    description    TEXT,
    created_at     TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at     TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    closed_at      TEXT,
    CHECK ((status = 'open') = (closed_at IS NULL)),
    CHECK (closed_at IS NULL OR closed_at >= created_at)
) STRICT;

-- Beads. Exactly one open bead (active or waiting) per thread at a time,
-- enforced by the partial unique index further down.

CREATE TABLE beads (
    id                INTEGER PRIMARY KEY,
    thread_id         INTEGER NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
    position          INTEGER NOT NULL CHECK (position >= 1),
    stage_template_id INTEGER REFERENCES stage_templates (id) ON DELETE SET NULL,
    title             TEXT    NOT NULL,
    status            TEXT    NOT NULL DEFAULT 'active'
                      CHECK (status IN ('active', 'waiting', 'done', 'skipped')),
    started_at        TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    ended_at          TEXT,
    notes             TEXT,
    created_by        TEXT    NOT NULL DEFAULT 'user'
                      CHECK (created_by IN ('user', 'claude')),
    updated_at        TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (thread_id, position),
    CHECK ((status IN ('active', 'waiting')) = (ended_at IS NULL)),
    CHECK (ended_at IS NULL OR ended_at >= started_at)
) STRICT;

-- Who is involved in a bead, and how.

CREATE TABLE bead_people (
    bead_id   INTEGER NOT NULL REFERENCES beads (id) ON DELETE CASCADE,
    person_id INTEGER NOT NULL REFERENCES people (id) ON DELETE RESTRICT,
    role      TEXT    NOT NULL DEFAULT 'involved'
              CHECK (role IN ('owner', 'reviewer', 'approver', 'waiting_on', 'requester', 'involved')),
    PRIMARY KEY (bead_id, person_id, role)
) STRICT, WITHOUT ROWID;

-- External references: the ticket, Slack thread, Wiz finding, PR and so on.
-- A ref belongs to either a thread (where the task came from) or a bead
-- (evidence for one stage), never both.

CREATE TABLE refs (
    id         INTEGER PRIMARY KEY,
    thread_id  INTEGER REFERENCES threads (id) ON DELETE CASCADE,
    bead_id    INTEGER REFERENCES beads (id) ON DELETE CASCADE,
    kind       TEXT    NOT NULL
               CHECK (kind IN ('ticket', 'slack', 'wiz', 'cve', 'pr', 'mr', 'doc', 'other')),
    url        TEXT    NOT NULL,
    label      TEXT,
    created_at TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CHECK ((thread_id IS NULL) <> (bead_id IS NULL))
) STRICT;

-- Graph edges between threads, beyond branching.

CREATE TABLE thread_links (
    from_thread_id INTEGER NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
    to_thread_id   INTEGER NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
    kind           TEXT    NOT NULL DEFAULT 'related'
                   CHECK (kind IN ('blocks', 'related', 'duplicates')),
    created_at     TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    PRIMARY KEY (from_thread_id, to_thread_id, kind),
    CHECK (from_thread_id <> to_thread_id)
) STRICT, WITHOUT ROWID;

-- Indexes

CREATE UNIQUE INDEX beads_one_open_per_thread
    ON beads (thread_id) WHERE status IN ('active', 'waiting');
CREATE INDEX beads_open_by_age
    ON beads (started_at) WHERE status IN ('active', 'waiting');
CREATE INDEX beads_stage_template ON beads (stage_template_id);

CREATE INDEX threads_status_updated ON threads (status, updated_at);
CREATE INDEX threads_parent_bead    ON threads (parent_bead_id);
CREATE INDEX threads_type           ON threads (thread_type_id);

CREATE INDEX bead_people_person ON bead_people (person_id, role);

CREATE INDEX refs_lookup ON refs (kind, url);
CREATE INDEX refs_thread ON refs (thread_id);
CREATE INDEX refs_bead   ON refs (bead_id);

CREATE INDEX thread_links_to ON thread_links (to_thread_id);

-- The head of each open thread: its current open bead and how long it has
-- been there. This is what the UI and the stale bead reminders read.

CREATE VIEW thread_heads AS
SELECT
    t.id          AS thread_id,
    t.title       AS thread_title,
    t.source      AS source,
    b.id          AS bead_id,
    b.title       AS bead_title,
    b.status      AS bead_status,
    b.started_at  AS bead_started_at,
    (julianday('now') - julianday(b.started_at)) * 24.0 AS hours_open
FROM threads t
LEFT JOIN beads b
       ON b.thread_id = t.id
      AND b.status IN ('active', 'waiting')
WHERE t.status = 'open';
