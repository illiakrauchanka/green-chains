//! The Dashboard: what got done in a period, split into real improvements
//! and toil, grouped by the area (system) each thread touched. Read only.
//!
//! A thread counts in a period when it was finished as done inside it.
//! Dropped threads are counted apart and never as work done. Areas group
//! by the part before the slash, so "kubernetes/argocd" and
//! "kubernetes/ingress" both land under "kubernetes".

use std::collections::BTreeMap;

use anyhow::Result;
use chrono::{DateTime, Datelike, Duration, SecondsFormat, Utc};
use serde::Serialize;

use crate::store::{Store, now, sched_hours, work_text};

/// Name used for threads that have no area yet.
pub const NO_AREA: &str = "no area";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Dashboard {
    pub generated_at: String,
    /// How durations are counted, for example "working hours only, mon tue ...".
    pub time_basis: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    pub totals: Totals,
    /// Areas with the most improvements first.
    pub areas: Vec<AreaGroup>,
    /// Weeks (Monday start, work time zone) with done threads, oldest first.
    pub weeks: Vec<Week>,
    /// Improvements finished in the period, newest first.
    pub improvements: Vec<DashItem>,
    /// Toil finished in the period, newest first.
    pub toil: Vec<DashItem>,
    /// Done threads in the period with no category yet, newest first.
    pub uncategorized: Vec<DashItem>,
    /// Open threads marked as improvements: what is on the way.
    pub in_progress: Vec<DashItem>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Totals {
    /// Threads finished as done in the period.
    pub done: i64,
    pub improvements: i64,
    pub toil: i64,
    pub uncategorized: i64,
    /// Threads dropped in the period.
    pub dropped: i64,
    /// Share of categorized done threads that were improvements, 0 to 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub improvement_share: Option<i64>,
    /// Distinct areas that got at least one improvement.
    pub areas_improved: i64,
    /// Open threads marked as improvements.
    pub in_progress: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct AreaGroup {
    /// Top level area, for example "kubernetes", or "no area".
    pub area: String,
    pub improvements: i64,
    pub toil: i64,
    pub uncategorized: i64,
    pub in_progress: i64,
    /// Second level areas under this one, with their counts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<AreaPart>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct AreaPart {
    /// The full area, for example "kubernetes/argocd".
    pub area: String,
    pub improvements: i64,
    pub toil: i64,
    pub uncategorized: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Week {
    /// Monday of the week, YYYY-MM-DD in the work time zone.
    pub start: String,
    pub improvements: i64,
    pub toil: i64,
    pub uncategorized: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DashItem {
    pub thread_id: i64,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_type: Option<String>,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    /// From opening to closing (or to now while open), in working time.
    pub took: String,
    pub took_hours: f64,
}

fn top(area: &str) -> &str {
    area.split('/').next().unwrap_or(area)
}

impl Store {
    /// The Dashboard for the last `days` days, or all time with None.
    pub fn dashboard(&self, days: Option<u32>) -> Result<Dashboard> {
        let sched = self.schedule()?;
        let tz = sched.tz();
        let since = days.map(|d| {
            (Utc::now() - Duration::days(i64::from(d))).to_rfc3339_opts(SecondsFormat::Millis, true)
        });
        let mut stmt = self.conn().prepare(
            "SELECT t.id, t.title, t.category, t.area, tt.key, t.status, t.created_at,
                    t.closed_at, t.resolution
             FROM threads t LEFT JOIN thread_types tt ON tt.id = t.thread_type_id
             WHERE t.status = 'open'
                OR (?1 IS NULL OR t.closed_at >= ?1)
             ORDER BY coalesce(t.closed_at, t.created_at) DESC, t.id DESC",
        )?;
        let rows = stmt
            .query_map([since.as_deref()], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut totals = Totals::default();
        let mut areas: BTreeMap<String, AreaGroup> = BTreeMap::new();
        let mut parts: BTreeMap<String, AreaPart> = BTreeMap::new();
        let mut weeks: BTreeMap<String, Week> = BTreeMap::new();
        let (mut improvements, mut toil, mut uncategorized, mut in_progress) =
            (vec![], vec![], vec![], vec![]);

        for (id, title, category, area, thread_type, status, created_at, closed_at, resolution) in
            rows
        {
            let hours = sched_hours(&sched, &created_at, closed_at.as_deref());
            let item = DashItem {
                thread_id: id,
                title,
                category: category.clone(),
                area: area.clone(),
                thread_type,
                created_at,
                closed_at: closed_at.clone(),
                resolution,
                took: work_text(&sched, hours),
                took_hours: (hours * 100.0).round() / 100.0,
            };
            let area_name = area.clone().unwrap_or_else(|| NO_AREA.to_string());
            let group_key = top(&area_name).to_string();

            match status.as_str() {
                "open" => {
                    if category.as_deref() == Some("improvement") {
                        totals.in_progress += 1;
                        let g = areas.entry(group_key.clone()).or_default();
                        g.area = group_key;
                        g.in_progress += 1;
                        in_progress.push(item);
                    }
                }
                "dropped" => totals.dropped += 1,
                _ => {
                    totals.done += 1;
                    let g = areas.entry(group_key.clone()).or_default();
                    g.area = group_key;
                    let part = if area_name.contains('/') {
                        let p = parts.entry(area_name.clone()).or_default();
                        p.area = area_name.clone();
                        Some(p)
                    } else {
                        None
                    };
                    let week = closed_at
                        .as_deref()
                        .and_then(|c| DateTime::parse_from_rfc3339(c).ok())
                        .map(|c| {
                            let local = c.with_timezone(&tz).date_naive();
                            let monday = local
                                - Duration::days(i64::from(local.weekday().num_days_from_monday()));
                            monday.format("%Y-%m-%d").to_string()
                        });
                    let w = week.map(|start| {
                        weeks.entry(start.clone()).or_insert(Week {
                            start,
                            improvements: 0,
                            toil: 0,
                            uncategorized: 0,
                        })
                    });
                    match category.as_deref() {
                        Some("improvement") => {
                            totals.improvements += 1;
                            g.improvements += 1;
                            if let Some(p) = part {
                                p.improvements += 1;
                            }
                            if let Some(w) = w {
                                w.improvements += 1;
                            }
                            improvements.push(item);
                        }
                        Some("toil") => {
                            totals.toil += 1;
                            g.toil += 1;
                            if let Some(p) = part {
                                p.toil += 1;
                            }
                            if let Some(w) = w {
                                w.toil += 1;
                            }
                            toil.push(item);
                        }
                        _ => {
                            totals.uncategorized += 1;
                            g.uncategorized += 1;
                            if let Some(p) = part {
                                p.uncategorized += 1;
                            }
                            if let Some(w) = w {
                                w.uncategorized += 1;
                            }
                            uncategorized.push(item);
                        }
                    }
                }
            }
        }

        let categorized = totals.improvements + totals.toil;
        if categorized > 0 {
            totals.improvement_share =
                Some(((totals.improvements as f64 / categorized as f64) * 100.0).round() as i64);
        }
        for (name, part) in parts {
            if let Some(g) = areas.get_mut(top(&name)) {
                g.parts.push(part);
            }
        }
        let mut areas: Vec<AreaGroup> = areas.into_values().collect();
        for g in &mut areas {
            g.parts.sort_by(|a, b| {
                b.improvements
                    .cmp(&a.improvements)
                    .then((b.improvements + b.toil).cmp(&(a.improvements + a.toil)))
                    .then(a.area.cmp(&b.area))
            });
        }
        totals.areas_improved = areas
            .iter()
            .filter(|g| g.improvements > 0 && g.area != NO_AREA)
            .count() as i64;
        // Most improvements first, "no area" always last.
        areas.sort_by(|a, b| {
            (a.area == NO_AREA)
                .cmp(&(b.area == NO_AREA))
                .then(b.improvements.cmp(&a.improvements))
                .then(b.in_progress.cmp(&a.in_progress))
                .then((b.toil + b.uncategorized).cmp(&(a.toil + a.uncategorized)))
                .then(a.area.cmp(&b.area))
        });

        Ok(Dashboard {
            generated_at: now(),
            time_basis: sched.describe().basis,
            since,
            days,
            totals,
            areas,
            weeks: weeks.into_values().collect(),
            improvements,
            toil,
            uncategorized,
            in_progress,
        })
    }
}
