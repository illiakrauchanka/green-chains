//! Who your beads wait on: per person, how many times a bead waited on
//! them, for how long in total, on average and at most, and how many of
//! those waits are still open. Read only.
//!
//! A wait is a bead with that person in the `waiting_on` role. Its length
//! is the bead's whole span, from its start to its end or to now, because
//! the schema does not record the moment a bead turned to waiting. With a
//! period, only the part of each span inside the period counts.

use std::collections::HashMap;

use anyhow::Result;
use chrono::{Duration, SecondsFormat, Utc};
use serde::Serialize;

use crate::store::{Store, hours_between, human_duration, sched_hours, work_text};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LongestWait {
    pub thread_id: i64,
    pub thread_title: String,
    pub bead_title: String,
    pub open: bool,
}

/// One bead that waited on the person.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WaitItem {
    pub thread_id: i64,
    pub thread_title: String,
    pub bead_id: i64,
    pub bead_title: String,
    pub started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    pub open: bool,
    /// Working time counted for this wait (inside the period, if any).
    pub duration: String,
    pub hours: f64,
    pub duration_wall: String,
    pub hours_wall: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PersonWaits {
    pub name: String,
    /// How many beads waited on this person.
    pub waits: i64,
    /// How many of those are still waiting now.
    pub open_waits: i64,
    /// Distinct threads involved.
    pub threads: i64,
    /// All waits added up, in working time.
    pub total: String,
    pub total_hours: f64,
    pub average: String,
    pub average_hours: f64,
    pub longest: String,
    pub longest_hours: f64,
    pub longest_wait: LongestWait,
    /// The same total in wall clock time.
    pub total_wall: String,
    pub total_hours_wall: f64,
    /// Every bead that waited on this person, longest first.
    pub beads: Vec<WaitItem>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WaitStats {
    /// How durations are counted, for example "working hours only, mon tue ...".
    pub time_basis: String,
    /// Start of the period, when one was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    /// People sorted by total working time waited, most first.
    pub people: Vec<PersonWaits>,
}

struct Acc {
    waits: i64,
    open: i64,
    threads: Vec<i64>,
    total: f64,
    total_wall: f64,
    longest: f64,
    longest_wait: Option<LongestWait>,
    items: Vec<WaitItem>,
}

impl Store {
    /// Per person wait totals over open and closed threads. `days` limits
    /// it to the last so many days; None means all time.
    pub fn wait_stats(&self, days: Option<u32>) -> Result<WaitStats> {
        let sched = self.schedule()?;
        let since = days.map(|d| {
            (Utc::now() - Duration::days(i64::from(d))).to_rfc3339_opts(SecondsFormat::Millis, true)
        });
        let mut stmt = self.conn().prepare(
            "SELECT p.display_name, b.thread_id, t.title, b.title, b.started_at, b.ended_at, b.id
             FROM bead_people bp
             JOIN people p ON p.id = bp.person_id
             JOIN beads b ON b.id = bp.bead_id
             JOIN threads t ON t.id = b.thread_id
             WHERE bp.role = 'waiting_on'
               AND (?1 IS NULL OR b.ended_at IS NULL OR b.ended_at > ?1)
             ORDER BY b.started_at",
        )?;
        let rows = stmt
            .query_map([since.as_deref()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut by_name: HashMap<String, Acc> = HashMap::new();
        for (name, thread_id, thread_title, bead_title, started, ended, bead_id) in rows {
            // Timestamps share one format, so text order is time order.
            let start = match &since {
                Some(s) if s.as_str() > started.as_str() => s.clone(),
                _ => started.clone(),
            };
            let hours = sched_hours(&sched, &start, ended.as_deref());
            let wall = hours_between(&start, ended.as_deref());
            let open = ended.is_none();
            let acc = by_name.entry(name).or_insert(Acc {
                waits: 0,
                open: 0,
                threads: vec![],
                total: 0.0,
                total_wall: 0.0,
                longest: -1.0,
                longest_wait: None,
                items: vec![],
            });
            acc.waits += 1;
            acc.open += i64::from(open);
            if !acc.threads.contains(&thread_id) {
                acc.threads.push(thread_id);
            }
            acc.total += hours;
            acc.total_wall += wall;
            if hours > acc.longest {
                acc.longest = hours;
                acc.longest_wait = Some(LongestWait {
                    thread_id,
                    thread_title: thread_title.clone(),
                    bead_title: bead_title.clone(),
                    open,
                });
            }
            acc.items.push(WaitItem {
                thread_id,
                thread_title,
                bead_id,
                bead_title,
                started_at: started,
                ended_at: ended,
                open,
                duration: work_text(&sched, hours),
                hours,
                duration_wall: human_duration(wall),
                hours_wall: wall,
            });
        }

        let round = |h: f64| (h * 100.0).round() / 100.0;
        let mut people: Vec<PersonWaits> = by_name
            .into_iter()
            .map(|(name, mut a)| {
                a.items.sort_by(|x, y| y.hours.total_cmp(&x.hours));
                let total = round(a.total);
                let average = round(a.total / a.waits as f64);
                let longest = round(a.longest.max(0.0));
                let total_wall = round(a.total_wall);
                PersonWaits {
                    name,
                    waits: a.waits,
                    open_waits: a.open,
                    threads: a.threads.len() as i64,
                    total: work_text(&sched, total),
                    total_hours: total,
                    average: work_text(&sched, average),
                    average_hours: average,
                    longest: work_text(&sched, longest),
                    longest_hours: longest,
                    longest_wait: a.longest_wait.expect("every person has a wait"),
                    total_wall: human_duration(total_wall),
                    total_hours_wall: total_wall,
                    beads: a.items,
                }
            })
            .collect();
        people.sort_by(|a, b| {
            b.total_hours
                .total_cmp(&a.total_hours)
                .then(b.total_hours_wall.total_cmp(&a.total_hours_wall))
                .then(a.name.cmp(&b.name))
        });
        Ok(WaitStats {
            time_basis: sched.describe().basis,
            since,
            days,
            people,
        })
    }
}
