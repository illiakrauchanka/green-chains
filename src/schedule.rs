//! Working hours: time on a bead counts only inside the work schedule, the
//! way an SLA in Jira does. Nights, weekends and days off drop out.

use std::str::FromStr;

use anyhow::{Result, bail};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Serialize;

pub const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

pub const DEFAULT_TIME_ZONE: &str = "America/Argentina/Buenos_Aires";
pub const DEFAULT_DAYS: &str = "mon,tue,wed,thu,fri";
pub const DEFAULT_START: &str = "09:00";
pub const DEFAULT_END: &str = "18:00";

/// The work schedule as stored in `settings` and shown by the tools.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WorkSchedule {
    /// false: every duration is plain wall clock time.
    pub enabled: bool,
    /// IANA time zone, for example America/Argentina/Buenos_Aires.
    pub time_zone: String,
    /// Working days, from mon to sun.
    pub days: Vec<String>,
    /// Start and end of the working day, 24 hour HH:MM, local time.
    pub start: String,
    pub end: String,
    /// Working hours in one full working day.
    pub hours_per_day: f64,
    /// One line description, for example "working hours, mon to fri 09:00 to 18:00".
    pub basis: String,
}

/// A parsed schedule, ready to count time with.
#[derive(Debug, Clone)]
pub struct Schedule {
    pub enabled: bool,
    tz: Tz,
    days: [bool; 7],
    start: NaiveTime,
    end: NaiveTime,
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule::parse(
            true,
            DEFAULT_TIME_ZONE,
            DEFAULT_DAYS,
            DEFAULT_START,
            DEFAULT_END,
        )
        .expect("default schedule is valid")
    }
}

pub fn parse_time_of_day(s: &str) -> Result<NaiveTime> {
    let s = s.trim();
    NaiveTime::parse_from_str(s, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(s, "%H:%M:%S"))
        .map_err(|_| anyhow::anyhow!("'{s}' is not a time of day, use 24 hour HH:MM such as 09:00"))
}

/// Days as "mon,tue" or "1,2" (1 is Monday), or ranges like "mon-fri".
pub fn parse_days(s: &str) -> Result<[bool; 7]> {
    let index = |d: &str| -> Result<usize> {
        let d = d.trim().to_ascii_lowercase();
        if let Some(i) = DAY_NAMES.iter().position(|n| d.starts_with(n)) {
            return Ok(i);
        }
        match d.parse::<usize>() {
            Ok(n @ 1..=7) => Ok(n - 1),
            _ => bail!("'{d}' is not a day, use mon, tue, wed, thu, fri, sat or sun"),
        }
    };
    let mut days = [false; 7];
    for part in s.split([',', ' ']).filter(|p| !p.trim().is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (index(a)?, index(b)?);
                let mut i = a;
                loop {
                    days[i] = true;
                    if i == b {
                        break;
                    }
                    i = (i + 1) % 7;
                }
            }
            None => days[index(part)?] = true,
        }
    }
    if !days.iter().any(|d| *d) {
        bail!("the schedule needs at least one working day");
    }
    Ok(days)
}

impl Schedule {
    pub fn parse(
        enabled: bool,
        time_zone: &str,
        days: &str,
        start: &str,
        end: &str,
    ) -> Result<Self> {
        let tz = Tz::from_str(time_zone.trim()).map_err(|_| {
            anyhow::anyhow!(
                "'{time_zone}' is not an IANA time zone, for example {DEFAULT_TIME_ZONE}"
            )
        })?;
        let (start, end) = (parse_time_of_day(start)?, parse_time_of_day(end)?);
        if start >= end {
            bail!("the working day must end after it starts, got {start} to {end}");
        }
        Ok(Schedule {
            enabled,
            tz,
            days: parse_days(days)?,
            start,
            end,
        })
    }

    /// The schedule's time zone.
    pub fn tz(&self) -> Tz {
        self.tz
    }

    pub fn hours_per_day(&self) -> f64 {
        (self.end - self.start).num_minutes() as f64 / 60.0
    }

    pub fn days_text(&self) -> String {
        DAY_NAMES
            .iter()
            .zip(self.days)
            .filter(|(_, on)| *on)
            .map(|(n, _)| *n)
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn describe(&self) -> WorkSchedule {
        let basis = if self.enabled {
            format!(
                "working hours only, {} {} to {} {}",
                self.days_text().replace(',', " "),
                self.start.format("%H:%M"),
                self.end.format("%H:%M"),
                self.tz.name()
            )
        } else {
            "wall clock time".to_string()
        };
        WorkSchedule {
            enabled: self.enabled,
            time_zone: self.tz.name().to_string(),
            days: self.days_text().split(',').map(str::to_string).collect(),
            start: self.start.format("%H:%M").to_string(),
            end: self.end.format("%H:%M").to_string(),
            hours_per_day: self.hours_per_day(),
            basis,
        }
    }

    /// The end of the working day on `day`, in the schedule's time zone.
    pub fn end_of_day(&self, day: NaiveDate) -> DateTime<Utc> {
        self.local(day, self.end)
    }

    /// A time in the schedule's zone for people, for example "Fri 2 Jan 18:00".
    pub fn local_label(&self, at: DateTime<Utc>) -> String {
        at.with_timezone(&self.tz)
            .format("%a %-d %b %H:%M")
            .to_string()
    }

    fn local(&self, day: NaiveDate, t: NaiveTime) -> DateTime<Utc> {
        let naive = day.and_time(t);
        let local = self
            .tz
            .from_local_datetime(&naive)
            .earliest()
            // A time skipped by a daylight saving change: use an hour later.
            .or_else(|| {
                self.tz
                    .from_local_datetime(&(naive + Duration::hours(1)))
                    .earliest()
            })
            .expect("a local time exists within an hour");
        local.with_timezone(&Utc)
    }

    /// Hours between two instants that fall inside the schedule. With the
    /// schedule off, plain wall clock hours.
    pub fn work_hours(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> f64 {
        if to <= from {
            return 0.0;
        }
        if !self.enabled {
            return round2((to - from).num_seconds() as f64 / 3600.0);
        }
        let mut day = from.with_timezone(&self.tz).date_naive();
        let last = to.with_timezone(&self.tz).date_naive();
        let mut seconds = 0i64;
        // Ten years of days is plenty; stops a bad timestamp from spinning.
        for _ in 0..3700 {
            if day > last {
                break;
            }
            if self.days[day.weekday().num_days_from_monday() as usize] {
                let a = self.local(day, self.start).max(from);
                let b = self.local(day, self.end).min(to);
                if b > a {
                    seconds += (b - a).num_seconds();
                }
            }
            match day.succ_opt() {
                Some(next) => day = next,
                None => break,
            }
        }
        round2(seconds as f64 / 3600.0)
    }
}

fn round2(h: f64) -> f64 {
    (h * 100.0).round() / 100.0
}

/// Working time reads in hours, since a "day" of working time is ambiguous:
/// "45m", "3h", "27h 30m".
pub fn human_work_duration(hours: f64) -> String {
    let minutes = (hours * 60.0).round() as i64;
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn counts_only_working_hours() {
        let s = Schedule::default();
        // Thu 2026-12-31 17:00 local to Mon 2027-01-04 10:00 local (UTC-3):
        // 1h on Thursday, 9h on Friday, the weekend drops out, 1h on Monday.
        assert_eq!(
            s.work_hours(t("2026-12-31T20:00:00Z"), t("2027-01-04T13:00:00Z")),
            11.0
        );
        // A night inside one working day boundary counts nothing.
        assert_eq!(
            s.work_hours(t("2026-12-30T22:00:00Z"), t("2026-12-31T11:00:00Z")),
            0.0
        );
        // Twenty minutes in the afternoon.
        assert_eq!(
            s.work_hours(t("2026-12-30T17:00:00Z"), t("2026-12-30T17:20:00Z")),
            0.33
        );
    }

    #[test]
    fn off_means_wall_clock() {
        let s = Schedule::parse(false, "UTC", "mon", "09:00", "10:00").unwrap();
        assert_eq!(
            s.work_hours(t("2026-12-31T20:00:00Z"), t("2027-01-01T20:00:00Z")),
            24.0
        );
    }

    #[test]
    fn parses_days_and_rejects_bad_input() {
        assert_eq!(
            parse_days("mon-fri").unwrap(),
            [true, true, true, true, true, false, false]
        );
        assert_eq!(
            parse_days("sun,1").unwrap(),
            [true, false, false, false, false, false, true]
        );
        assert_eq!(
            parse_days("fri-mon").unwrap(),
            [true, false, false, false, true, true, true]
        );
        assert!(parse_days("").is_err());
        assert!(parse_days("someday").is_err());
        assert!(Schedule::parse(true, "Mars/Base", "mon", "09:00", "18:00").is_err());
        assert!(Schedule::parse(true, "UTC", "mon", "18:00", "09:00").is_err());
        assert!(Schedule::parse(true, "UTC", "mon", "9am", "18:00").is_err());
    }

    #[test]
    fn work_durations_read_in_hours() {
        assert_eq!(human_work_duration(0.5), "30m");
        assert_eq!(human_work_duration(9.0), "9h");
        assert_eq!(human_work_duration(27.5), "27h 30m");
    }
}
