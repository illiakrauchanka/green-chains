//! The Green Chains database: migrations and every read and write the MCP
//! tools need. Everything here is synchronous rusqlite, so it can be tested
//! without the MCP layer.

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;

use crate::schedule::{self, Schedule, WorkSchedule, human_work_duration};

/// Migrations in order. The database's `user_version` is the number of
/// migrations already applied.
const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_init", include_str!("../migrations/0001_init.sql")),
    (
        "0002_seed_thread_types",
        include_str!("../migrations/0002_seed_thread_types.sql"),
    ),
    (
        "0003_open_thread_limit",
        include_str!("../migrations/0003_open_thread_limit.sql"),
    ),
    (
        "0004_incident_type",
        include_str!("../migrations/0004_incident_type.sql"),
    ),
    (
        "0005_work_schedule",
        include_str!("../migrations/0005_work_schedule.sql"),
    ),
    (
        "0006_ref_summary",
        include_str!("../migrations/0006_ref_summary.sql"),
    ),
    (
        "0007_thread_resolution",
        include_str!("../migrations/0007_thread_resolution.sql"),
    ),
    (
        "0008_thread_due",
        include_str!("../migrations/0008_thread_due.sql"),
    ),
    (
        "0009_repo_feed",
        include_str!("../migrations/0009_repo_feed.sql"),
    ),
    (
        "0010_thread_category",
        include_str!("../migrations/0010_thread_category.sql"),
    ),
    ("0011_my_prs", include_str!("../migrations/0011_my_prs.sql")),
    (
        "0012_review_requests",
        include_str!("../migrations/0012_review_requests.sql"),
    ),
];

/// The message the open thread limit triggers raise.
pub const LIMIT_MESSAGE: &str = "open thread limit reached";
/// Longest resolution or PR summary, in characters. These are read at a
/// glance, so they must stay one short line.
pub const MAX_SHORT: usize = 120;
/// Longest single note added to a bead, in characters.
pub const MAX_NOTE: usize = 200;

/// What kind of work a thread is: routine upkeep or a lasting improvement.
pub const CATEGORIES: &[&str] = &["toil", "improvement"];
/// Longest area name, in characters.
pub const MAX_AREA: usize = 40;

pub const THREAD_SOURCES: &[&str] = &["slack", "ticket", "ciso", "wiz", "cve", "self", "other"];
pub const REF_KINDS: &[&str] = &["ticket", "slack", "wiz", "cve", "pr", "mr", "doc", "other"];
pub const PERSON_ROLES: &[&str] = &[
    "owner",
    "reviewer",
    "approver",
    "waiting_on",
    "requester",
    "involved",
];

pub struct Store {
    conn: Connection,
}

// ---------------------------------------------------------------------------
// Inputs

#[derive(Debug, Clone, Default)]
pub struct RefInput {
    pub kind: String,
    pub url: String,
    pub label: Option<String>,
    /// One short sentence on what a PR or MR changes.
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PersonInput {
    pub name: String,
    pub role: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewThread {
    pub title: String,
    pub thread_type: Option<String>,
    pub source: Option<String>,
    pub description: Option<String>,
    pub parent_bead_id: Option<i64>,
    pub refs: Vec<RefInput>,
    pub first_bead: Option<NewBead>,
    pub created_by: Option<String>,
    /// Deadline: RFC 3339, or a plain date meaning the end of that working day.
    pub due: Option<String>,
    /// toil or improvement.
    pub category: Option<String>,
    /// The system it touched, for example "kubernetes/argocd".
    pub area: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewBead {
    pub title: Option<String>,
    pub stage_key: Option<String>,
    pub status: Option<String>,
    pub notes: Option<String>,
    pub people: Vec<PersonInput>,
    pub refs: Vec<RefInput>,
    pub started_at: Option<String>,
    pub created_by: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct BeadUpdate {
    pub status: Option<String>,
    pub note: Option<String>,
    pub people: Vec<PersonInput>,
    pub refs: Vec<RefInput>,
}

// ---------------------------------------------------------------------------
// Outputs

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RefOut {
    pub id: i64,
    pub kind: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// One short sentence on what a PR or MR changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PersonOut {
    pub name: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BeadOut {
    pub id: i64,
    pub position: i64,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage_key: Option<String>,
    pub status: String,
    pub started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    /// How long the bead took, or how long it has been open so far, in
    /// working time (see the work schedule).
    pub duration: String,
    pub hours: f64,
    /// The same span in wall clock time.
    pub duration_wall: String,
    pub hours_wall: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub created_by: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<PersonOut>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<RefOut>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AreaCount {
    pub area: String,
    pub threads: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ThreadSummary {
    pub id: i64,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_type: Option<String>,
    pub source: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ThreadOut {
    pub id: i64,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_type: Option<String>,
    pub source: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
    /// For a closed thread: one short sentence on how it ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    /// Deadline, UTC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    /// The deadline in the work time zone, for example "Fri 2 Jan 18:00".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    /// True when an open thread is past its deadline.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub overdue: bool,
    /// toil or improvement; absent while not categorized.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The system it touched, for example "kubernetes/argocd".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    /// The Slack thread the task lives in: the thread's own slack ref, or
    /// else the first slack ref on one of its beads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slack_url: Option<String>,
    /// Total time from opening to closing, or to now while open, in
    /// working time.
    pub age: String,
    /// The same span in wall clock time.
    pub age_wall: String,
    /// How durations are counted, for example "working hours only, mon tue ...".
    pub time_basis: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_bead_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_thread: Option<ThreadSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<ThreadSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<RefOut>,
    pub beads: Vec<BeadOut>,
    /// Stages the thread type usually has that no bead covers yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggested_next_stages: Vec<StageOut>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HeadOut {
    pub thread_id: i64,
    pub thread_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_type: Option<String>,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bead_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bead_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bead_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bead_started_at: Option<String>,
    /// Deadline, UTC, and in the work time zone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub overdue: bool,
    /// How long the current bead has waited, in working time, for example "13h 20m".
    pub waited: String,
    pub hours_open: f64,
    /// The same wait in wall clock time, for example "2d 4h".
    pub waited_wall: String,
    pub hours_open_wall: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waiting_on: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<RefOut>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OpenThreads {
    pub open: i64,
    /// How waits are counted, for example "working hours only, mon tue ...".
    pub time_basis: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slots_left: Option<i64>,
    pub threads: Vec<HeadOut>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StageOut {
    pub position: i64,
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ThreadTypeOut {
    pub key: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub stages: Vec<StageOut>,
}

// ---------------------------------------------------------------------------
// Errors

/// The open thread limit was hit. Carries the open threads so the caller
/// can ask which one to finish or drop.
#[derive(Debug)]
pub struct LimitReached {
    pub limit: i64,
    pub open: Vec<HeadOut>,
}

impl std::fmt::Display for LimitReached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "Open thread limit reached: {} of {} threads are open. Finish or drop one of them \
             first (finish_thread), then try again. Ask the user which one if it is not obvious.",
            self.open.len(),
            self.limit
        )?;
        writeln!(f, "Open threads, longest waiting first:")?;
        for h in &self.open {
            let head = h.bead_title.as_deref().unwrap_or("no open bead");
            writeln!(
                f,
                "  #{} {}: {} ({})",
                h.thread_id, h.thread_title, head, h.waited
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for LimitReached {}

// ---------------------------------------------------------------------------
// Time helpers

/// Current time in the schema's format: UTC, RFC 3339, milliseconds.
pub fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Parse any RFC 3339 time and write it in the schema's format.
pub fn normalize_time(input: &str) -> Result<String> {
    let parsed = DateTime::parse_from_rfc3339(input.trim()).with_context(|| {
        format!("'{input}' is not an RFC 3339 time, for example 2026-12-30T23:15:00Z")
    })?;
    Ok(parsed
        .with_timezone(&Utc)
        .to_rfc3339_opts(SecondsFormat::Millis, true))
}

fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

pub(crate) fn hours_between(start: &str, end: Option<&str>) -> f64 {
    let Some(start) = parse_time(start) else {
        return 0.0;
    };
    let end = end.and_then(parse_time).unwrap_or_else(Utc::now);
    let secs = (end - start).num_seconds().max(0);
    (secs as f64 / 3600.0 * 100.0).round() / 100.0
}

pub(crate) fn sched_hours(sched: &Schedule, start: &str, end: Option<&str>) -> f64 {
    let Some(start) = parse_time(start) else {
        return 0.0;
    };
    let end = end.and_then(parse_time).unwrap_or_else(Utc::now);
    sched.work_hours(start, end)
}

/// Working time reads in hours; with the schedule off it reads like wall time.
pub(crate) fn work_text(sched: &Schedule, hours: f64) -> String {
    if sched.enabled {
        human_work_duration(hours)
    } else {
        human_duration(hours)
    }
}

/// Changes to the work schedule; None keeps the current value.
#[derive(Debug, Clone, Default)]
pub struct ScheduleUpdate {
    pub enabled: Option<bool>,
    pub time_zone: Option<String>,
    pub days: Option<String>,
    pub start: Option<String>,
    pub end: Option<String>,
}

/// Short human duration: "45m", "3h 10m", "2d 4h".
pub fn human_duration(hours: f64) -> String {
    let minutes = (hours * 60.0).round() as i64;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    let (days, rem) = (minutes / 1440, minutes % 1440);
    let (h, m) = (rem / 60, rem % 60);
    if days > 0 {
        if h > 0 {
            format!("{days}d {h}h")
        } else {
            format!("{days}d")
        }
    } else if m > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{h}h")
    }
}

/// A category as stored: None or empty means not categorized.
fn clean_category(value: Option<&str>) -> Result<Option<String>> {
    match value
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty())
    {
        Some(v) => {
            check_enum("category", &v, CATEGORIES)?;
            Ok(Some(v))
        }
        None => Ok(None),
    }
}

/// An area as stored: lower case, words joined with dashes, at most two
/// levels split by a slash, for example "Kubernetes / Argo CD" becomes
/// "kubernetes/argo-cd". None or empty means no area.
pub fn clean_area(value: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let parts: Vec<String> = raw
        .split('/')
        .map(|p| {
            p.split_whitespace()
                .collect::<Vec<_>>()
                .join("-")
                .to_lowercase()
        })
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return Ok(None);
    }
    if parts.len() > 2 {
        bail!("an area has at most two levels, for example kubernetes/argocd");
    }
    let area = parts.join("/");
    if area.chars().count() > MAX_AREA {
        bail!("area is longer than {MAX_AREA} characters; use a short system name");
    }
    Ok(Some(area))
}

fn check_enum(field: &str, value: &str, allowed: &[&str]) -> Result<()> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        bail!(
            "{field} must be one of {}, got '{value}'",
            allowed.join(", ")
        )
    }
}

fn check_created_by(value: Option<&str>) -> Result<&str> {
    let v = value.unwrap_or("claude");
    check_enum("created_by", v, &["user", "claude"])?;
    Ok(v)
}

fn is_limit_error(e: &rusqlite::Error) -> bool {
    e.to_string().contains(LIMIT_MESSAGE)
}

// ---------------------------------------------------------------------------
// Store

impl Store {
    /// Open (or create) the database at `path` and apply pending migrations.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("cannot open database {}", path.display()))?;
        Self::from_connection(conn)
    }

    /// A fresh in-memory database, for tests.
    pub fn open_in_memory() -> Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        // WAL lets a future UI read while the MCP server writes. In memory
        // databases ignore it.
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        let mut store = Store { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<()> {
        let applied: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if applied as usize > MIGRATIONS.len() {
            bail!(
                "database schema version {applied} is newer than this server knows ({}); update green-chains-mcp",
                MIGRATIONS.len()
            );
        }
        for (i, (name, sql)) in MIGRATIONS.iter().enumerate().skip(applied as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)
                .with_context(|| format!("migration {name} failed"))?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// The connection, for other modules of the crate.
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    /// Run a closure in a transaction. A failure rolls everything back.
    fn write<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn limit(&self) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'max_open_threads'",
                [],
                |r| r.get(0),
            )
            .optional()?)
    }

    fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// The work schedule. Missing rows fall back to the defaults; a broken
    /// value falls back to the default schedule rather than failing reads.
    pub fn schedule(&self) -> Result<Schedule> {
        let get = |k: &str, d: &str| -> Result<String> {
            Ok(self.setting(k)?.unwrap_or_else(|| d.to_string()))
        };
        let enabled = get("work_schedule_enabled", "1")?.trim() != "0";
        let parsed = Schedule::parse(
            enabled,
            &get("work_time_zone", schedule::DEFAULT_TIME_ZONE)?,
            &get("work_days", schedule::DEFAULT_DAYS)?,
            &get("work_start", schedule::DEFAULT_START)?,
            &get("work_end", schedule::DEFAULT_END)?,
        );
        Ok(parsed.unwrap_or_else(|_| {
            let mut fallback = Schedule::default();
            fallback.enabled = enabled;
            fallback
        }))
    }

    /// Keep the computer awake and showing online (the unlabeled box in the
    /// app's status bar). On unless the user has unticked it, so a missing
    /// row means on.
    pub fn keep_awake(&self) -> Result<bool> {
        Ok(self
            .setting("keep_awake")?
            .map(|v| v.trim() != "0")
            .unwrap_or(true))
    }

    pub fn set_keep_awake(&mut self, on: bool) -> Result<bool> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES ('keep_awake', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [if on { "1" } else { "0" }],
        )?;
        Ok(on)
    }

    pub fn work_schedule(&self) -> Result<WorkSchedule> {
        Ok(self.schedule()?.describe())
    }

    /// Change the work schedule. The new schedule is checked as a whole
    /// before anything is saved.
    pub fn set_work_schedule(&mut self, update: ScheduleUpdate) -> Result<WorkSchedule> {
        let current = self.work_schedule()?;
        let enabled = update.enabled.unwrap_or(current.enabled);
        let time_zone = update.time_zone.unwrap_or(current.time_zone);
        let start = update.start.unwrap_or(current.start);
        let end = update.end.unwrap_or(current.end);
        let days_in = update.days.unwrap_or_else(|| current.days.join(","));
        let parsed = Schedule::parse(enabled, &time_zone, &days_in, &start, &end)?;
        let shown = parsed.describe();
        self.write(|tx| {
            for (k, v) in [
                (
                    "work_schedule_enabled",
                    if enabled { "1" } else { "0" }.to_string(),
                ),
                ("work_time_zone", shown.time_zone.clone()),
                ("work_days", shown.days.join(",")),
                ("work_start", shown.start.clone()),
                ("work_end", shown.end.clone()),
            ] {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    params![k, v],
                )?;
            }
            Ok(())
        })?;
        Ok(shown)
    }

    fn limit_error(&self) -> anyhow::Error {
        match (self.limit(), self.list_open()) {
            (Ok(Some(limit)), Ok(open)) => LimitReached {
                limit,
                open: open.threads,
            }
            .into(),
            _ => anyhow!("open thread limit reached: finish or drop a thread first"),
        }
    }

    // --- threads ----------------------------------------------------------

    /// Open a new thread. If no first bead is given and the thread type has
    /// stage templates, the first template becomes the first bead.
    pub fn open_thread(&mut self, input: NewThread) -> Result<ThreadOut> {
        let title = input.title.trim().to_string();
        if title.is_empty() {
            bail!("title must not be empty");
        }
        let source = input.source.clone().unwrap_or_else(|| "other".into());
        check_enum("source", &source, THREAD_SOURCES)?;
        let created_by = check_created_by(input.created_by.as_deref())?.to_string();
        let category = clean_category(input.category.as_deref())?;
        let area = clean_area(input.area.as_deref())?;
        let due = match input
            .due
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            Some(d) => Some(parse_due(&self.schedule()?, d)?),
            None => None,
        };

        let result = self.write(|tx| {
            let type_id = match &input.thread_type {
                Some(key) => Some(thread_type_id(tx, key)?),
                None => None,
            };
            if let Some(parent) = input.parent_bead_id {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM beads WHERE id = ?1)",
                    [parent],
                    |r| r.get(0),
                )?;
                if !exists {
                    bail!("parent bead {parent} does not exist");
                }
            }
            let ts = now();
            tx.execute(
                "INSERT INTO threads (title, thread_type_id, parent_bead_id, source, description, created_at, updated_at, due_at, category, area)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8, ?9)",
                params![title, type_id, input.parent_bead_id, source, input.description, ts, due, category, area],
            )?;
            let thread_id = tx.last_insert_rowid();
            for r in &input.refs {
                insert_ref(tx, Some(thread_id), None, r)?;
            }
            let mut first = input.first_bead.clone();
            if first.is_none() && type_id.is_some() {
                first = Some(NewBead::default());
            }
            if let Some(mut bead) = first {
                if bead.created_by.is_none() {
                    bead.created_by = Some(created_by.clone());
                }
                insert_bead(tx, thread_id, &bead)?;
            }
            Ok(thread_id)
        });

        match result {
            Ok(id) => self.show_thread(id),
            Err(e)
                if e.downcast_ref::<rusqlite::Error>()
                    .is_some_and(is_limit_error) =>
            {
                Err(self.limit_error())
            }
            Err(e) => Err(e),
        }
    }

    /// Finish a thread as done, or drop it. The open bead, if any, is closed
    /// first: done when the thread is done, skipped when it is dropped.
    /// Close a thread as done or dropped. `resolution` is required: one
    /// short sentence on how it ended, so a closed thread never just stops.
    pub fn finish_thread(
        &mut self,
        thread_id: i64,
        status: &str,
        resolution: &str,
    ) -> Result<ThreadOut> {
        check_enum("status", status, &["done", "dropped"])?;
        let resolution = resolution.trim();
        check_short("resolution", resolution, MAX_SHORT)?;
        if resolution.is_empty() {
            bail!(
                "a resolution is required: one short sentence on why the thread is {status}, \
                 for example \"Resolved by the platform team without me\""
            );
        }
        self.write(|tx| {
            let current = thread_status(tx, thread_id)?;
            if current != "open" {
                bail!("thread {thread_id} is already {current}");
            }
            let ts = now();
            if let Some(bead_id) = open_bead_id(tx, thread_id)? {
                let bead_status = if status == "done" { "done" } else { "skipped" };
                let note = format!("Thread {status}: {resolution}");
                close_bead_tx(tx, bead_id, bead_status, Some(&note), &ts)?;
            }
            tx.execute(
                "UPDATE threads SET status = ?2, closed_at = ?3, updated_at = ?3, resolution = ?4
                 WHERE id = ?1",
                params![thread_id, status, ts, resolution],
            )?;
            Ok(())
        })?;
        self.show_thread(thread_id)
    }

    /// Reopen a done or dropped thread. Subject to the open thread limit.
    pub fn reopen_thread(&mut self, thread_id: i64) -> Result<ThreadOut> {
        let result = self.write(|tx| {
            let current = thread_status(tx, thread_id)?;
            if current == "open" {
                bail!("thread {thread_id} is already open");
            }
            tx.execute(
                "UPDATE threads SET status = 'open', closed_at = NULL, resolution = NULL, updated_at = ?2
                 WHERE id = ?1",
                params![thread_id, now()],
            )?;
            Ok(())
        });
        match result {
            Ok(()) => self.show_thread(thread_id),
            Err(e)
                if e.downcast_ref::<rusqlite::Error>()
                    .is_some_and(is_limit_error) =>
            {
                Err(self.limit_error())
            }
            Err(e) => Err(e),
        }
    }

    // --- beads ------------------------------------------------------------

    /// Add a bead to an open thread. When `close_current` is set and the
    /// thread has an open bead, that bead is closed as done first, in the
    /// same transaction, so the thread moves forward one stage.
    pub fn add_bead(
        &mut self,
        thread_id: i64,
        bead: NewBead,
        close_current: bool,
        close_note: Option<&str>,
    ) -> Result<ThreadOut> {
        self.write(|tx| {
            let current = thread_status(tx, thread_id)?;
            if current != "open" {
                bail!("thread {thread_id} is {current}; reopen it before adding beads");
            }
            if let Some(open) = open_bead_id(tx, thread_id)? {
                if !close_current {
                    bail!(
                        "thread {thread_id} already has an open bead ({open}). Close it first \
                         (close_bead) or call add_bead with close_current = true"
                    );
                }
                let ts = match &bead.started_at {
                    Some(t) => normalize_time(t)?,
                    None => now(),
                };
                close_bead_tx(tx, open, "done", close_note, &ts)?;
            }
            insert_bead(tx, thread_id, &bead)?;
            Ok(())
        })?;
        self.show_thread(thread_id)
    }

    /// Close the open bead of a thread as done or skipped.
    pub fn close_bead(
        &mut self,
        thread_id: i64,
        status: &str,
        note: Option<&str>,
        ended_at: Option<&str>,
    ) -> Result<ThreadOut> {
        check_enum("status", status, &["done", "skipped"])?;
        let ts = match ended_at {
            Some(t) => normalize_time(t)?,
            None => now(),
        };
        self.write(|tx| {
            thread_status(tx, thread_id)?;
            let Some(bead_id) = open_bead_id(tx, thread_id)? else {
                bail!("thread {thread_id} has no open bead to close");
            };
            close_bead_tx(tx, bead_id, status, note, &ts)
        })?;
        self.show_thread(thread_id)
    }

    /// Change the open bead of a thread: switch between active and waiting,
    /// add a note, people or refs.
    pub fn update_bead(&mut self, thread_id: i64, update: BeadUpdate) -> Result<ThreadOut> {
        if let Some(s) = &update.status {
            check_enum("status", s, &["active", "waiting"])?;
        }
        self.write(|tx| {
            thread_status(tx, thread_id)?;
            let Some(bead_id) = open_bead_id(tx, thread_id)? else {
                bail!("thread {thread_id} has no open bead; add one with add_bead");
            };
            let ts = now();
            if let Some(s) = &update.status {
                tx.execute(
                    "UPDATE beads SET status = ?2, updated_at = ?3 WHERE id = ?1",
                    params![bead_id, s, ts],
                )?;
            }
            if let Some(note) = update.note.as_deref() {
                append_bead_note(tx, bead_id, note)?;
            }
            for p in &update.people {
                attach_person(tx, bead_id, p, default_role(update.status.as_deref()))?;
            }
            for r in &update.refs {
                insert_ref(tx, None, Some(bead_id), r)?;
            }
            touch_bead(tx, bead_id, &ts)?;
            touch_thread(tx, thread_id, &ts)?;
            Ok(())
        })?;
        self.show_thread(thread_id)
    }

    // --- reads ------------------------------------------------------------

    /// Open threads with their head bead, longest waiting first.
    pub fn list_open(&self) -> Result<OpenThreads> {
        let sched = self.schedule()?;
        let mut stmt = self.conn.prepare(
            "SELECT h.thread_id, h.thread_title, tt.key, h.source, h.bead_id, h.bead_title,
                    h.bead_status, h.bead_started_at, t.created_at, t.due_at
             FROM thread_heads h
             JOIN threads t ON t.id = h.thread_id
             LEFT JOIN thread_types tt ON tt.id = t.thread_type_id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut threads = Vec::with_capacity(rows.len());
        for (
            thread_id,
            thread_title,
            thread_type,
            source,
            bead_id,
            bead_title,
            bead_status,
            started,
            created,
            due_at,
        ) in rows
        {
            // A thread with no open bead has waited since its last change.
            let since = match &started {
                Some(s) => s.clone(),
                None => self.last_activity(thread_id).unwrap_or(created),
            };
            let hours = sched_hours(&sched, &since, None);
            let wall = hours_between(&since, None);
            let waiting_on = match bead_id {
                Some(b) => bead_people(&self.conn, b)?
                    .into_iter()
                    .filter(|p| p.role == "waiting_on")
                    .map(|p| p.name)
                    .collect(),
                None => vec![],
            };
            threads.push(HeadOut {
                thread_id,
                thread_title,
                thread_type,
                source,
                bead_id,
                bead_title,
                bead_status,
                bead_started_at: started,
                due: due_label(&sched, due_at.as_deref()),
                overdue: is_overdue(due_at.as_deref(), true),
                due_at,
                waited: work_text(&sched, hours),
                hours_open: hours,
                waited_wall: human_duration(wall),
                hours_open_wall: wall,
                waiting_on,
                refs: refs_for(&self.conn, Some(thread_id), None)?,
            });
        }
        threads.sort_by(|a, b| {
            b.hours_open
                .total_cmp(&a.hours_open)
                .then(b.hours_open_wall.total_cmp(&a.hours_open_wall))
        });
        let open = threads.len() as i64;
        let limit = self.limit()?;
        Ok(OpenThreads {
            open,
            time_basis: sched.describe().basis,
            limit,
            slots_left: limit.map(|l| (l - open).max(0)),
            threads,
        })
    }

    /// Thread ids for the board: open threads oldest first, then up to
    /// `closed_limit` closed ones, newest first, when asked for.
    pub fn thread_ids(&self, include_closed: bool, closed_limit: usize) -> Result<Vec<i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM threads WHERE status = 'open' ORDER BY created_at, id")?;
        let mut ids = stmt
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if include_closed {
            let mut stmt = self.conn.prepare(
                "SELECT id FROM threads WHERE status <> 'open'
                 ORDER BY closed_at DESC, id DESC LIMIT ?1",
            )?;
            ids.extend(
                stmt.query_map([closed_limit as i64], |r| r.get::<_, i64>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?,
            );
        }
        Ok(ids)
    }

    fn last_activity(&self, thread_id: i64) -> Option<String> {
        self.conn
            .query_row(
                "SELECT max(coalesce(ended_at, started_at)) FROM beads WHERE thread_id = ?1",
                [thread_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
    }

    /// One thread with all its beads, refs, people, parent and branches.
    pub fn show_thread(&self, thread_id: i64) -> Result<ThreadOut> {
        let sched = self.schedule()?;
        let row = self
            .conn
            .query_row(
                "SELECT t.id, t.title, tt.key, t.source, t.status, t.description, t.created_at,
                        t.updated_at, t.closed_at, t.parent_bead_id, t.thread_type_id, t.resolution,
                        t.due_at, t.category, t.area
                 FROM threads t LEFT JOIN thread_types tt ON tt.id = t.thread_type_id
                 WHERE t.id = ?1",
                [thread_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, Option<String>>(8)?,
                        r.get::<_, Option<i64>>(9)?,
                        r.get::<_, Option<i64>>(10)?,
                        r.get::<_, Option<String>>(11)?,
                        r.get::<_, Option<String>>(12)?,
                        r.get::<_, Option<String>>(13)?,
                        r.get::<_, Option<String>>(14)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| anyhow!("thread {thread_id} does not exist"))?;
        let (
            id,
            title,
            thread_type,
            source,
            status,
            description,
            created_at,
            updated_at,
            closed_at,
            parent_bead_id,
            type_id,
            resolution,
            due_at,
            category,
            area,
        ) = row;

        let mut stmt = self.conn.prepare(
            "SELECT b.id, b.position, b.title, st.key, b.status, b.started_at, b.ended_at,
                    b.notes, b.created_by, b.stage_template_id
             FROM beads b LEFT JOIN stage_templates st ON st.id = b.stage_template_id
             WHERE b.thread_id = ?1 ORDER BY b.position",
        )?;
        let raw = stmt
            .query_map([id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, String>(8)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut beads = Vec::with_capacity(raw.len());
        for (bid, position, btitle, stage_key, bstatus, started_at, ended_at, notes, created_by) in
            raw
        {
            let hours = sched_hours(&sched, &started_at, ended_at.as_deref());
            let wall = hours_between(&started_at, ended_at.as_deref());
            beads.push(BeadOut {
                id: bid,
                position,
                title: btitle,
                stage_key,
                status: bstatus,
                started_at,
                ended_at,
                duration: work_text(&sched, hours),
                hours,
                duration_wall: human_duration(wall),
                hours_wall: wall,
                notes,
                created_by,
                people: bead_people(&self.conn, bid)?,
                refs: refs_for(&self.conn, None, Some(bid))?,
            });
        }

        let parent_thread = match parent_bead_id {
            Some(b) => self
                .conn
                .query_row(
                    "SELECT t.id, t.title, tt.key, t.source, t.status FROM beads b
                     JOIN threads t ON t.id = b.thread_id
                     LEFT JOIN thread_types tt ON tt.id = t.thread_type_id
                     WHERE b.id = ?1",
                    [b],
                    summary_row,
                )
                .optional()?,
            None => None,
        };
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.title, tt.key, t.source, t.status FROM threads t
             JOIN beads b ON b.id = t.parent_bead_id
             LEFT JOIN thread_types tt ON tt.id = t.thread_type_id
             WHERE b.thread_id = ?1 ORDER BY t.id",
        )?;
        let branches = stmt
            .query_map([id], summary_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let suggested_next_stages = if status == "open" {
            match type_id {
                Some(tid) => {
                    let used: Vec<String> =
                        beads.iter().filter_map(|b| b.stage_key.clone()).collect();
                    stages_for(&self.conn, tid)?
                        .into_iter()
                        .filter(|s| !used.contains(&s.key))
                        .collect()
                }
                None => vec![],
            }
        } else {
            vec![]
        };

        let age = work_text(
            &sched,
            sched_hours(&sched, &created_at, closed_at.as_deref()),
        );
        let age_wall = human_duration(hours_between(&created_at, closed_at.as_deref()));
        let is_open = status == "open";
        let thread_refs = refs_for(&self.conn, Some(id), None)?;
        let slack_url = thread_refs
            .iter()
            .chain(beads.iter().flat_map(|b| b.refs.iter()))
            .find(|r| r.kind == "slack")
            .map(|r| r.url.clone());
        Ok(ThreadOut {
            id,
            title,
            thread_type,
            source,
            status,
            description,
            created_at,
            updated_at,
            closed_at,
            resolution,
            due: due_label(&sched, due_at.as_deref()),
            overdue: is_overdue(due_at.as_deref(), is_open),
            due_at,
            category,
            area,
            slack_url,
            age,
            age_wall,
            time_basis: sched.describe().basis,
            parent_bead_id,
            parent_thread,
            branches,
            refs: thread_refs,
            beads,
            suggested_next_stages,
        })
    }

    /// Threads (any status) that already carry a ref with this url, on the
    /// thread or on one of its beads. Used to avoid duplicate threads.
    pub fn find_by_ref(&self, url: &str) -> Result<Vec<ThreadSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT t.id, t.title, tt.key, t.source, t.status
             FROM refs r
             LEFT JOIN beads b ON b.id = r.bead_id
             JOIN threads t ON t.id = coalesce(r.thread_id, b.thread_id)
             LEFT JOIN thread_types tt ON tt.id = t.thread_type_id
             WHERE r.url = ?1
             ORDER BY t.id",
        )?;
        Ok(stmt
            .query_map([url.trim()], summary_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Threads whose title contains `query`, any case, open and closed,
    /// newest first. Used to find an existing thread before changing it.
    pub fn search_threads(&self, query: &str) -> Result<Vec<ThreadSummary>> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            bail!("give a few words of the thread title to search for");
        }
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.title, tt.key, t.source, t.status FROM threads t
             LEFT JOIN thread_types tt ON tt.id = t.thread_type_id
             ORDER BY t.id DESC",
        )?;
        // Filtered here, because SQLite LIKE ignores case for ASCII only.
        Ok(stmt
            .query_map([], summary_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|t| t.title.to_lowercase().contains(&needle))
            .collect())
    }

    /// Threads that missed their deadline: still open past it, or closed
    /// after it. Oldest deadline first.
    pub fn missed_deadlines(&self) -> Result<Vec<ThreadSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.title, tt.key, t.source, t.status FROM threads t
             LEFT JOIN thread_types tt ON tt.id = t.thread_type_id
             WHERE t.due_at IS NOT NULL
               AND ((t.status = 'open' AND t.due_at < ?1) OR (t.status <> 'open' AND t.closed_at > t.due_at))
             ORDER BY t.due_at",
        )?;
        Ok(stmt
            .query_map([now()], summary_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Set, change or clear (None or empty) the deadline of an open thread.
    pub fn set_deadline(&mut self, thread_id: i64, due: Option<&str>) -> Result<ThreadOut> {
        let due = match due.map(str::trim).filter(|d| !d.is_empty()) {
            Some(d) => Some(parse_due(&self.schedule()?, d)?),
            None => None,
        };
        self.write(|tx| {
            let current = thread_status(tx, thread_id)?;
            if current != "open" {
                bail!("thread {thread_id} is {current}; deadlines are for open threads");
            }
            tx.execute(
                "UPDATE threads SET due_at = ?2, updated_at = ?3 WHERE id = ?1",
                params![thread_id, due, now()],
            )?;
            Ok(())
        })?;
        self.show_thread(thread_id)
    }

    /// Set or change the resolution of a closed thread.
    pub fn set_resolution(&mut self, thread_id: i64, resolution: &str) -> Result<ThreadOut> {
        let resolution = resolution.trim();
        if resolution.is_empty() {
            bail!("the resolution must not be empty");
        }
        check_short("resolution", resolution, MAX_SHORT)?;
        self.write(|tx| {
            let current = thread_status(tx, thread_id)?;
            if current == "open" {
                bail!(
                    "thread {thread_id} is still open; close it with finish_thread and a resolution"
                );
            }
            tx.execute(
                "UPDATE threads SET resolution = ?2, updated_at = ?3 WHERE id = ?1",
                params![thread_id, resolution, now()],
            )?;
            Ok(())
        })?;
        self.show_thread(thread_id)
    }

    /// Set or change the category and the area of a thread, open or closed.
    /// A field left as None stays as it is; an empty string clears it.
    pub fn set_category(
        &mut self,
        thread_id: i64,
        category: Option<&str>,
        area: Option<&str>,
    ) -> Result<ThreadOut> {
        if category.is_none() && area.is_none() {
            bail!("give a category (toil or improvement), an area, or both");
        }
        let category = category.map(|c| clean_category(Some(c))).transpose()?;
        let area = area.map(|a| clean_area(Some(a))).transpose()?;
        self.write(|tx| {
            thread_status(tx, thread_id)?;
            if let Some(c) = &category {
                tx.execute(
                    "UPDATE threads SET category = ?2 WHERE id = ?1",
                    params![thread_id, c],
                )?;
            }
            if let Some(a) = &area {
                tx.execute(
                    "UPDATE threads SET area = ?2 WHERE id = ?1",
                    params![thread_id, a],
                )?;
            }
            tx.execute(
                "UPDATE threads SET updated_at = ?2 WHERE id = ?1",
                params![thread_id, now()],
            )?;
            Ok(())
        })?;
        self.show_thread(thread_id)
    }

    /// Set, replace or clear (None or empty) the Slack thread of a thread,
    /// open or closed. It is stored as the thread's slack ref, so
    /// find_by_ref and the prompt hook find the thread by that link.
    pub fn set_slack_thread(&mut self, thread_id: i64, url: Option<&str>) -> Result<ThreadOut> {
        let url = url.map(str::trim).filter(|u| !u.is_empty());
        if let Some(u) = url
            && (!u.starts_with("https://") || u.chars().any(char::is_whitespace))
        {
            bail!("give the Slack thread as one https link, for example from Copy link");
        }
        self.write(|tx| {
            thread_status(tx, thread_id)?;
            tx.execute(
                "DELETE FROM refs WHERE thread_id = ?1 AND kind = 'slack'",
                [thread_id],
            )?;
            if let Some(u) = url {
                insert_ref(
                    tx,
                    Some(thread_id),
                    None,
                    &RefInput {
                        kind: "slack".into(),
                        url: u.into(),
                        label: Some("Slack thread".into()),
                        summary: None,
                    },
                )?;
            }
            tx.execute(
                "UPDATE threads SET updated_at = ?2 WHERE id = ?1",
                params![thread_id, now()],
            )?;
            Ok(())
        })?;
        self.show_thread(thread_id)
    }

    /// Areas already in use, most used first, so new threads reuse the
    /// same names instead of inventing near duplicates.
    pub fn areas(&self) -> Result<Vec<AreaCount>> {
        let mut stmt = self.conn.prepare(
            "SELECT area, count(*) AS n FROM threads WHERE area IS NOT NULL
             GROUP BY area ORDER BY n DESC, area",
        )?;
        Ok(stmt
            .query_map([], |r| {
                Ok(AreaCount {
                    area: r.get(0)?,
                    threads: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Delete a thread with its beads, refs and links. `confirm_title` must
    /// equal the thread's title, so a wrong id cannot delete the wrong thread.
    /// Threads that branched off its beads stay, without a parent.
    pub fn delete_thread(&mut self, thread_id: i64, confirm_title: &str) -> Result<ThreadSummary> {
        self.write(|tx| {
            let summary = tx
                .query_row(
                    "SELECT t.id, t.title, tt.key, t.source, t.status FROM threads t
                     LEFT JOIN thread_types tt ON tt.id = t.thread_type_id WHERE t.id = ?1",
                    [thread_id],
                    summary_row,
                )
                .optional()?
                .ok_or_else(|| anyhow!("thread {thread_id} does not exist"))?;
            if summary.title.trim() != confirm_title.trim() {
                bail!(
                    "confirm_title does not match: thread {thread_id} is titled \"{}\"",
                    summary.title
                );
            }
            tx.execute("DELETE FROM threads WHERE id = ?1", [thread_id])?;
            Ok(summary)
        })
    }

    pub fn thread_types(&self) -> Result<Vec<ThreadTypeOut>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, key, name, description FROM thread_types ORDER BY id")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(id, key, name, description)| {
                Ok(ThreadTypeOut {
                    key,
                    name,
                    description,
                    stages: stages_for(&self.conn, id)?,
                })
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Transaction helpers

fn summary_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadSummary> {
    Ok(ThreadSummary {
        id: r.get(0)?,
        title: r.get(1)?,
        thread_type: r.get(2)?,
        source: r.get(3)?,
        status: r.get(4)?,
    })
}

fn thread_type_id(conn: &Connection, key: &str) -> Result<i64> {
    conn.query_row("SELECT id FROM thread_types WHERE key = ?1", [key], |r| {
        r.get(0)
    })
    .optional()?
    .ok_or_else(|| {
        let known: Vec<String> = conn
            .prepare("SELECT key FROM thread_types ORDER BY id")
            .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
            .unwrap_or_default();
        anyhow!(
            "unknown thread type '{key}'; known types: {}",
            known.join(", ")
        )
    })
}

fn thread_status(conn: &Connection, thread_id: i64) -> Result<String> {
    conn.query_row(
        "SELECT status FROM threads WHERE id = ?1",
        [thread_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| anyhow!("thread {thread_id} does not exist"))
}

fn open_bead_id(conn: &Connection, thread_id: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM beads WHERE thread_id = ?1 AND status IN ('active', 'waiting')",
            [thread_id],
            |r| r.get(0),
        )
        .optional()?)
}

fn stages_for(conn: &Connection, type_id: i64) -> Result<Vec<StageOut>> {
    let mut stmt = conn.prepare(
        "SELECT position, key, name FROM stage_templates WHERE thread_type_id = ?1 ORDER BY position",
    )?;
    Ok(stmt
        .query_map([type_id], |r| {
            Ok(StageOut {
                position: r.get(0)?,
                key: r.get(1)?,
                name: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn default_role(status: Option<&str>) -> &'static str {
    if status == Some("waiting") {
        "waiting_on"
    } else {
        "involved"
    }
}

fn insert_bead(tx: &Transaction, thread_id: i64, bead: &NewBead) -> Result<i64> {
    let status = bead.status.clone().unwrap_or_else(|| "active".into());
    check_enum("status", &status, &["active", "waiting"])?;
    let created_by = check_created_by(bead.created_by.as_deref())?;

    let (type_id,): (Option<i64>,) = tx.query_row(
        "SELECT thread_type_id FROM threads WHERE id = ?1",
        [thread_id],
        |r| Ok((r.get(0)?,)),
    )?;
    let position: i64 = tx.query_row(
        "SELECT coalesce(max(position), 0) + 1 FROM beads WHERE thread_id = ?1",
        [thread_id],
        |r| r.get(0),
    )?;

    // Pick the stage template: the one named by stage_key, or with no
    // title given, the next template of the type that no bead used yet.
    let template: Option<(i64, String)> = match (&bead.stage_key, type_id) {
        (Some(key), Some(tid)) => Some(
            tx.query_row(
                "SELECT id, name FROM stage_templates WHERE thread_type_id = ?1 AND key = ?2",
                params![tid, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| anyhow!("thread type has no stage '{key}'"))?,
        ),
        (Some(key), None) => bail!("stage '{key}' given, but thread {thread_id} has no type"),
        (None, Some(tid)) if bead.title.is_none() => tx
            .query_row(
                "SELECT st.id, st.name FROM stage_templates st
                 WHERE st.thread_type_id = ?1
                   AND st.id NOT IN (SELECT stage_template_id FROM beads
                                     WHERE thread_id = ?2 AND stage_template_id IS NOT NULL)
                 ORDER BY st.position LIMIT 1",
                params![tid, thread_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?,
        _ => None,
    };

    let title = match (&bead.title, &template) {
        (Some(t), _) if !t.trim().is_empty() => t.trim().to_string(),
        (_, Some((_, name))) => name.clone(),
        _ => bail!("a bead needs a title (or a stage_key on a typed thread)"),
    };
    let started_at = match &bead.started_at {
        Some(t) => normalize_time(t)?,
        None => now(),
    };

    if let Some(n) = &bead.notes {
        check_short("notes", n, MAX_NOTE)?;
    }
    tx.execute(
        "INSERT INTO beads (thread_id, position, stage_template_id, title, status, started_at, notes, created_by, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?6)",
        params![thread_id, position, template.as_ref().map(|t| t.0), title, status, started_at, bead.notes, created_by],
    )?;
    let bead_id = tx.last_insert_rowid();
    for p in &bead.people {
        attach_person(tx, bead_id, p, default_role(Some(&status)))?;
    }
    for r in &bead.refs {
        insert_ref(tx, None, Some(bead_id), r)?;
    }
    touch_thread(tx, thread_id, &started_at)?;
    Ok(bead_id)
}

fn close_bead_tx(
    tx: &Transaction,
    bead_id: i64,
    status: &str,
    note: Option<&str>,
    ended_at: &str,
) -> Result<()> {
    let started: String = tx.query_row(
        "SELECT started_at FROM beads WHERE id = ?1",
        [bead_id],
        |r| r.get(0),
    )?;
    if ended_at < started.as_str() {
        bail!("end time {ended_at} is before the bead started ({started})");
    }
    if let Some(note) = note {
        append_bead_note(tx, bead_id, note)?;
    }
    tx.execute(
        "UPDATE beads SET status = ?2, ended_at = ?3, updated_at = ?3 WHERE id = ?1",
        params![bead_id, status, ended_at],
    )?;
    let thread_id: i64 = tx.query_row(
        "SELECT thread_id FROM beads WHERE id = ?1",
        [bead_id],
        |r| r.get(0),
    )?;
    touch_thread(tx, thread_id, ended_at)?;
    Ok(())
}

fn append_bead_note(tx: &Transaction, bead_id: i64, note: &str) -> Result<()> {
    let note = note.trim();
    if note.is_empty() {
        return Ok(());
    }
    check_short("note", note, MAX_NOTE)?;
    tx.execute(
        "UPDATE beads SET notes = CASE WHEN notes IS NULL OR notes = '' THEN ?2 ELSE notes || char(10) || ?2 END
         WHERE id = ?1",
        params![bead_id, note],
    )?;
    Ok(())
}

fn touch_thread(tx: &Transaction, thread_id: i64, ts: &str) -> Result<()> {
    // Never move updated_at backwards when a past time is backfilled.
    tx.execute(
        "UPDATE threads SET updated_at = max(updated_at, ?2) WHERE id = ?1",
        params![thread_id, ts],
    )?;
    Ok(())
}

fn touch_bead(tx: &Transaction, bead_id: i64, ts: &str) -> Result<()> {
    tx.execute(
        "UPDATE beads SET updated_at = ?2 WHERE id = ?1",
        params![bead_id, ts],
    )?;
    Ok(())
}

/// Refuse text longer than `max` characters with a message that asks for
/// one short line.
fn check_short(field: &str, text: &str, max: usize) -> Result<()> {
    let n = text.trim().chars().count();
    if n > max {
        bail!(
            "{field} is {n} characters, the limit is {max}. Write one short line, like a thesis, \
             for example \"Resolved by product team without me\""
        );
    }
    Ok(())
}

/// A deadline in the schema's format. A plain date (2027-01-02) means the
/// end of that working day in the work time zone.
fn parse_due(sched: &Schedule, input: &str) -> Result<String> {
    let input = input.trim();
    if let Ok(day) = chrono::NaiveDate::parse_from_str(input, "%Y-%m-%d") {
        return Ok(sched
            .end_of_day(day)
            .to_rfc3339_opts(SecondsFormat::Millis, true));
    }
    normalize_time(input).map_err(|_| {
        anyhow!("'{input}' is not a deadline; use a date like 2027-01-02 or an RFC 3339 time")
    })
}

fn due_label(sched: &Schedule, due_at: Option<&str>) -> Option<String> {
    due_at.and_then(parse_time).map(|d| sched.local_label(d))
}

fn is_overdue(due_at: Option<&str>, open: bool) -> bool {
    open && due_at.and_then(parse_time).is_some_and(|d| d < Utc::now())
}

/// Trimmed text, or nothing when it is empty.
fn clean(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|v| !v.is_empty()).map(String::from)
}

fn insert_ref(
    tx: &Transaction,
    thread_id: Option<i64>,
    bead_id: Option<i64>,
    r: &RefInput,
) -> Result<()> {
    check_enum("ref kind", &r.kind, REF_KINDS)?;
    let url = r.url.trim();
    if url.is_empty() {
        bail!("ref url must not be empty");
    }
    let label = clean(r.label.as_deref());
    let summary = clean(r.summary.as_deref());
    if let Some(s) = &summary {
        check_short("summary", s, MAX_SHORT)?;
    }
    // The same link again on the same thread or bead fills in its label
    // or summary instead of adding a second copy.
    let existing: Option<i64> = tx
        .query_row(
            "SELECT id FROM refs WHERE thread_id IS ?1 AND bead_id IS ?2 AND url = ?3",
            params![thread_id, bead_id, url],
            |row| row.get(0),
        )
        .optional()?;
    match existing {
        Some(id) => {
            tx.execute(
                "UPDATE refs SET label = coalesce(?2, label), summary = coalesce(?3, summary)
                 WHERE id = ?1",
                params![id, label, summary],
            )?;
        }
        None => {
            tx.execute(
                "INSERT INTO refs (thread_id, bead_id, kind, url, label, summary)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![thread_id, bead_id, r.kind, url, label, summary],
            )?;
        }
    }
    Ok(())
}

/// Find a person by display name, GitHub login, Slack id or email (case
/// insensitive), or create them with that display name.
fn person_id(tx: &Transaction, name: &str) -> Result<i64> {
    let name = name.trim().trim_start_matches('@');
    if name.is_empty() {
        bail!("person name must not be empty");
    }
    if let Some(id) = tx
        .query_row(
            "SELECT id FROM people
             WHERE lower(display_name) = lower(?1) OR lower(github_login) = lower(?1)
                OR lower(slack_user_id) = lower(?1) OR lower(email) = lower(?1)
             ORDER BY id LIMIT 1",
            [name],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    tx.execute("INSERT INTO people (display_name) VALUES (?1)", [name])?;
    Ok(tx.last_insert_rowid())
}

fn attach_person(tx: &Transaction, bead_id: i64, p: &PersonInput, default: &str) -> Result<()> {
    let role = p.role.clone().unwrap_or_else(|| default.to_string());
    check_enum("role", &role, PERSON_ROLES)?;
    let pid = person_id(tx, &p.name)?;
    tx.execute(
        "INSERT OR IGNORE INTO bead_people (bead_id, person_id, role) VALUES (?1, ?2, ?3)",
        params![bead_id, pid, role],
    )?;
    Ok(())
}

fn bead_people(conn: &Connection, bead_id: i64) -> Result<Vec<PersonOut>> {
    let mut stmt = conn.prepare(
        "SELECT p.display_name, bp.role FROM bead_people bp JOIN people p ON p.id = bp.person_id
         WHERE bp.bead_id = ?1 ORDER BY bp.role, p.display_name",
    )?;
    Ok(stmt
        .query_map([bead_id], |r| {
            Ok(PersonOut {
                name: r.get(0)?,
                role: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn refs_for(
    conn: &Connection,
    thread_id: Option<i64>,
    bead_id: Option<i64>,
) -> Result<Vec<RefOut>> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, url, label, summary FROM refs
         WHERE (?1 IS NOT NULL AND thread_id = ?1) OR (?2 IS NOT NULL AND bead_id = ?2)
         ORDER BY id",
    )?;
    Ok(stmt
        .query_map(params![thread_id, bead_id], |r| {
            Ok(RefOut {
                id: r.get(0)?,
                kind: r.get(1)?,
                url: r.get(2)?,
                label: r.get(3)?,
                summary: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}
