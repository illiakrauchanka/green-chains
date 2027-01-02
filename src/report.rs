//! The Report: what was actually done, day by day. Read only.
//!
//! Only finished work counts: beads closed as done, threads finished as
//! done, and merges or direct pushes by the user in watched repos. Open
//! work, dropped threads, skipped beads and beads that only waited on
//! someone else (an approval, a review) are left out, because they are
//! not something the user did. Days are days in the work schedule's time
//! zone, newest first, and days with nothing done are left out.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use chrono::{DateTime, Duration, NaiveDate, SecondsFormat, TimeZone, Utc};
use chrono_tz::Tz;
use rusqlite::params;
use serde::Serialize;

use crate::store::{Store, now};

/// The most days one report can cover.
pub const MAX_DAYS: u32 = 366;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DoneReport {
    pub generated_at: String,
    pub time_zone: String,
    /// First and last day covered, YYYY-MM-DD in the work time zone.
    pub from: String,
    pub to: String,
    pub totals: ReportTotals,
    /// Days with something done, newest first.
    pub days: Vec<ReportDay>,
    /// The whole report as plain text, ready to paste.
    pub text: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ReportTotals {
    pub threads_finished: i64,
    pub beads_done: i64,
    pub merges: i64,
    pub pushes: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReportDay {
    /// YYYY-MM-DD in the work time zone.
    pub date: String,
    /// For people, for example "Fri 2 Jan 2027".
    pub label: String,
    pub totals: ReportTotals,
    /// Threads with work done that day, latest first.
    pub threads: Vec<ReportThread>,
    /// Merges and direct pushes by the user in watched repos that no bead
    /// of the day already links to, latest first.
    pub merges: Vec<ReportMerge>,
    /// This day as plain text, ready to paste.
    pub text: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReportThread {
    pub thread_id: i64,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    /// The thread was finished as done that day.
    pub finished: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    /// Beads closed as done that day, in the order they were closed.
    pub beads: Vec<ReportBead>,
    /// Local time of the last thing done on it that day, HH:MM.
    pub last_at: String,
    #[serde(skip)]
    last_utc: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReportBead {
    pub bead_id: i64,
    pub title: String,
    /// When it was closed, UTC.
    pub ended_at: String,
    /// Local time, HH:MM.
    pub time: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// PR, MR and ticket links on the bead.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<ReportLink>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReportLink {
    pub kind: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReportMerge {
    /// merge or push
    pub kind: String,
    pub repo: String,
    pub title: String,
    pub url: String,
    pub happened_at: String,
    /// Local time, HH:MM.
    pub time: String,
    pub self_merged: bool,
}

/// Start of a local day, as UTC.
fn day_start(tz: Tz, day: NaiveDate) -> DateTime<Utc> {
    let midnight = day.and_hms_opt(0, 0, 0).expect("midnight exists");
    tz.from_local_datetime(&midnight)
        .earliest()
        .or_else(|| {
            tz.from_local_datetime(&(midnight + Duration::hours(1)))
                .earliest()
        })
        .expect("a local time exists within an hour")
        .with_timezone(&Utc)
}

fn iso(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn local(tz: Tz, at: &str) -> Option<DateTime<Tz>> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|t| t.with_timezone(&tz))
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn totals_text(t: &ReportTotals) -> String {
    let mut parts = vec![];
    if t.threads_finished > 0 {
        parts.push(plural(
            t.threads_finished,
            "thread finished",
            "threads finished",
        ));
    }
    if t.beads_done > 0 {
        parts.push(plural(t.beads_done, "stage done", "stages done"));
    }
    if t.merges > 0 {
        parts.push(plural(t.merges, "merge", "merges"));
    }
    if t.pushes > 0 {
        parts.push(plural(t.pushes, "direct push", "direct pushes"));
    }
    if parts.is_empty() {
        "nothing done".into()
    } else {
        parts.join(", ")
    }
}

fn day_text(d: &ReportDay) -> String {
    let mut lines = vec![format!("Done on {}: {}", d.label, totals_text(&d.totals))];
    for t in &d.threads {
        let mut head = format!("- {}", t.title);
        if let Some(a) = &t.area {
            head.push_str(&format!(" ({a})"));
        }
        if t.finished {
            head.push_str(": finished");
            if let Some(r) = &t.resolution {
                head.push_str(&format!(", {r}"));
            }
        }
        lines.push(head);
        for b in &t.beads {
            let mut line = format!("  - {}", b.title);
            if let Some(l) = b.links.iter().find(|l| l.kind == "pr" || l.kind == "mr") {
                line.push_str(&format!(" {}", l.url));
            }
            lines.push(line);
        }
    }
    for m in &d.merges {
        let what = if m.kind == "push" { "Pushed" } else { "Merged" };
        lines.push(format!("- {what} in {}: {} {}", m.repo, m.title, m.url));
    }
    lines.join("\n")
}

impl Store {
    /// What was done on each of `days` days ending with `to` (today in the
    /// work time zone when None), newest first.
    pub fn done_report(&self, to: Option<&str>, days: Option<u32>) -> Result<DoneReport> {
        let days = days.unwrap_or(1);
        if days == 0 || days > MAX_DAYS {
            bail!("days must be between 1 and {MAX_DAYS}, got {days}");
        }
        let sched = self.schedule()?;
        let tz = sched.tz();
        let last = match to.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .map_err(|_| anyhow::anyhow!("'{s}' is not a date, for example 2027-01-02"))?,
            None => Utc::now().with_timezone(&tz).date_naive(),
        };
        let first = last - Duration::days(i64::from(days) - 1);
        let (start, end) = (
            iso(day_start(tz, first)),
            iso(day_start(tz, last + Duration::days(1))),
        );
        let hm = |at: &str| {
            local(tz, at)
                .map(|t| t.format("%H:%M").to_string())
                .unwrap_or_default()
        };
        let date_of = |at: &str| local(tz, at).map(|t| t.date_naive());

        // date -> thread id -> thread
        let mut by_day: BTreeMap<NaiveDate, BTreeMap<i64, ReportThread>> = BTreeMap::new();
        let conn = self.conn();
        let thread_row = |id: i64| -> Result<(String, Option<String>, Option<String>)> {
            Ok(conn.query_row(
                "SELECT title, category, area FROM threads WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        };
        let blank = |id: i64| -> Result<ReportThread> {
            let (title, category, area) = thread_row(id)?;
            Ok(ReportThread {
                thread_id: id,
                title,
                category,
                area,
                finished: false,
                resolution: None,
                beads: vec![],
                last_at: String::new(),
                last_utc: String::new(),
            })
        };

        // Beads closed as done, except the ones that only waited on others.
        let mut stmt = conn.prepare(
            "SELECT b.id, b.thread_id, b.title, b.ended_at, b.notes
             FROM beads b
             WHERE b.status = 'done' AND b.ended_at >= ?1 AND b.ended_at < ?2
               AND NOT EXISTS (SELECT 1 FROM bead_people bp
                               WHERE bp.bead_id = b.id AND bp.role = 'waiting_on')
             ORDER BY b.ended_at, b.id",
        )?;
        let beads = stmt
            .query_map(params![start, end], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut links_stmt = conn.prepare(
            "SELECT kind, url, label FROM refs
             WHERE bead_id = ?1 AND kind IN ('pr', 'mr', 'ticket')
             ORDER BY id",
        )?;
        for (id, thread_id, title, ended_at, notes) in beads {
            let Some(day) = date_of(&ended_at) else {
                continue;
            };
            let links = links_stmt
                .query_map([id], |r| {
                    Ok(ReportLink {
                        kind: r.get(0)?,
                        url: r.get(1)?,
                        label: r.get(2)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let threads = by_day.entry(day).or_default();
            let t = match threads.entry(thread_id) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => e.insert(blank(thread_id)?),
            };
            if ended_at > t.last_utc {
                t.last_utc = ended_at.clone();
            }
            t.beads.push(ReportBead {
                bead_id: id,
                title,
                time: hm(&ended_at),
                ended_at,
                notes: notes.filter(|n| !n.trim().is_empty()),
                links,
            });
        }

        // Threads finished as done.
        let mut stmt = conn.prepare(
            "SELECT id, closed_at, resolution FROM threads
             WHERE status = 'done' AND closed_at >= ?1 AND closed_at < ?2",
        )?;
        let finished = stmt
            .query_map(params![start, end], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, closed_at, resolution) in finished {
            let Some(day) = date_of(&closed_at) else {
                continue;
            };
            let threads = by_day.entry(day).or_default();
            let t = match threads.entry(id) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => e.insert(blank(id)?),
            };
            t.finished = true;
            t.resolution = resolution;
            if closed_at > t.last_utc {
                t.last_utc = closed_at;
            }
        }

        // Merges and direct pushes by the user in watched repos. "The user"
        // is whoever the host's token belongs to, as the My PRs fetch found.
        let mut stmt = conn.prepare(
            "SELECT e.kind, w.path, e.title, e.url, e.happened_at, e.self_merged
             FROM repo_events e
             JOIN watched_repos w ON w.id = e.repo_id
             JOIN my_pr_sources s ON s.host = w.host AND s.base_url = w.base_url
             WHERE e.happened_at >= ?1 AND e.happened_at < ?2
               AND s.login IS NOT NULL AND s.login <> ''
               AND (lower(coalesce(e.author, '')) = lower(s.login)
                    OR lower(coalesce(e.merged_by, '')) = lower(s.login))
             ORDER BY e.happened_at DESC, e.id DESC",
        )?;
        let events = stmt
            .query_map(params![start, end], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut merges_by_day: BTreeMap<NaiveDate, Vec<ReportMerge>> = BTreeMap::new();
        for (kind, repo, title, url, happened_at, self_merged) in events {
            let Some(day) = date_of(&happened_at) else {
                continue;
            };
            merges_by_day.entry(day).or_default().push(ReportMerge {
                kind,
                repo,
                title,
                url,
                time: hm(&happened_at),
                happened_at,
                self_merged: self_merged != 0,
            });
        }

        let mut all_days: Vec<NaiveDate> =
            by_day.keys().chain(merges_by_day.keys()).copied().collect();
        all_days.sort_unstable();
        all_days.dedup();

        let mut totals = ReportTotals::default();
        let mut out_days = vec![];
        for day in all_days.into_iter().rev() {
            let mut threads: Vec<ReportThread> = by_day
                .remove(&day)
                .map(|m| m.into_values().collect())
                .unwrap_or_default();
            for t in &mut threads {
                t.last_at = hm(&t.last_utc);
            }
            threads.sort_by(|a, b| {
                b.last_utc
                    .cmp(&a.last_utc)
                    .then(b.thread_id.cmp(&a.thread_id))
            });
            // A merge a bead of the day already links to is told once.
            let linked: Vec<&str> = threads
                .iter()
                .flat_map(|t| t.beads.iter())
                .flat_map(|b| b.links.iter().map(|l| l.url.trim_end_matches('/')))
                .collect();
            let merges: Vec<ReportMerge> = merges_by_day
                .remove(&day)
                .unwrap_or_default()
                .into_iter()
                .filter(|m| !linked.contains(&m.url.trim_end_matches('/')))
                .collect();
            let mut t = ReportTotals {
                threads_finished: threads.iter().filter(|t| t.finished).count() as i64,
                beads_done: threads.iter().map(|t| t.beads.len() as i64).sum(),
                merges: merges.iter().filter(|m| m.kind == "merge").count() as i64,
                pushes: merges.iter().filter(|m| m.kind == "push").count() as i64,
            };
            if t == ReportTotals::default() {
                continue;
            }
            totals.threads_finished += t.threads_finished;
            totals.beads_done += t.beads_done;
            totals.merges += t.merges;
            totals.pushes += t.pushes;
            let mut d = ReportDay {
                date: day.format("%Y-%m-%d").to_string(),
                label: day.format("%a %-d %b %Y").to_string(),
                totals: std::mem::take(&mut t),
                threads,
                merges,
                text: String::new(),
            };
            d.text = day_text(&d);
            out_days.push(d);
        }

        let text = if out_days.is_empty() {
            if first == last {
                format!("Nothing done on {}", last.format("%a %-d %b %Y"))
            } else {
                format!(
                    "Nothing done from {} to {}",
                    first.format("%-d %b"),
                    last.format("%-d %b %Y")
                )
            }
        } else {
            out_days
                .iter()
                .map(|d| d.text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n")
        };

        Ok(DoneReport {
            generated_at: now(),
            time_zone: tz.name().to_string(),
            from: first.format("%Y-%m-%d").to_string(),
            to: last.format("%Y-%m-%d").to_string(),
            totals,
            days: out_days,
            text,
        })
    }
}
