//! My open PRs and review requests: the user's own open pull requests and
//! merge requests (kind `mine`, My PRs tab) and other people's that wait on
//! the user's review (kind `review`, NYA tab), as the desktop app last
//! fetched them. "My" is whoever the token on the machine belongs to. This
//! module stores, parses and decides when the daily fetch is due; the
//! desktop app does the HTTP calls.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use chrono::{DateTime, Days, NaiveTime, TimeZone, Utc};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

use crate::store::{Store, normalize_time, now};

/// The hour of the day (local clock) of the daily fetch when nothing is set.
pub const DEFAULT_POLL_HOUR: u32 = 11;

/// The user's own open PRs and MRs.
pub const KIND_MINE: &str = "mine";
/// Open PRs and MRs where the user is asked to review.
pub const KIND_REVIEW: &str = "review";

/// One open PR or MR, ready to store.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewMyPr {
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    /// Who opened it.
    pub author: Option<String>,
    pub draft: bool,
    pub opened_at: String,
    pub updated_at: Option<String>,
    pub approved_by: Vec<String>,
    pub changes_by: Vec<String>,
    pub waiting_on: Vec<String>,
    pub ci: Option<String>,
}

impl NewMyPr {
    /// changes_requested, waiting, approved or none. Changes requested
    /// wins, then anyone still asked to review, then approvals.
    pub fn review_state(&self) -> &'static str {
        if !self.changes_by.is_empty() {
            "changes_requested"
        } else if !self.waiting_on.is_empty() {
            "waiting"
        } else if !self.approved_by.is_empty() {
            "approved"
        } else {
            "none"
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MyPr {
    pub host: String,
    pub repo: String,
    pub repo_url: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub draft: bool,
    pub opened_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    pub review_state: String,
    pub approved_by: Vec<String>,
    pub changes_by: Vec<String>,
    pub waiting_on: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ci: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MyPrSource {
    pub host: String,
    pub base_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_polled_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MyPrs {
    /// Which list this is: `mine` or `review`.
    pub kind: String,
    /// Hour of the daily fetch, local clock.
    pub poll_hour: u32,
    pub sources: Vec<MyPrSource>,
    /// Oldest first.
    pub prs: Vec<MyPr>,
}

/// Whether the daily fetch is due. The fetch belongs to the latest
/// `hour`:00 that has passed on the local clock; it is due when the last
/// fetch was before that. So a machine that was off at 11 fetches on the
/// next start, and a start at 9 does not fetch again if yesterday's 11
/// o'clock fetch ran.
pub fn daily_due<Tz: TimeZone>(last: Option<DateTime<Utc>>, now: DateTime<Tz>, hour: u32) -> bool {
    let Some(last) = last else { return true };
    let tz = now.timezone();
    let at = NaiveTime::from_hms_opt(hour.min(23), 0, 0).expect("valid hour");
    let slot_on = |d: chrono::NaiveDate| {
        tz.from_local_datetime(&d.and_time(at))
            .earliest()
            .map(|t| t.with_timezone(&Utc))
    };
    let today = now.date_naive();
    let now_utc = now.with_timezone(&Utc);
    let slot = match slot_on(today) {
        Some(t) if t <= now_utc => Some(t),
        _ => today.checked_sub_days(Days::new(1)).and_then(slot_on),
    };
    match slot {
        Some(s) => last < s,
        // A clock change ate the hour two days running: fetch daily.
        None => now_utc - last >= chrono::Duration::hours(24),
    }
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for p in path {
        cur = cur.get(p)?;
    }
    cur.as_str()
}

fn list(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// owner/name from a search item's repository_url (.../repos/owner/name).
fn repo_from_api_url(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("/repos/")?;
    let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
    (parts.len() == 2).then(|| parts.join("/"))
}

/// The latest review per reviewer decides: approved, changes requested,
/// or dismissed (clears it). Comments alone do not count.
pub fn github_reviews(reviews: &[Value], me: &str) -> (Vec<String>, Vec<String>) {
    let mut last: BTreeMap<String, String> = BTreeMap::new();
    for r in reviews {
        let (Some(who), Some(st)) = (str_at(r, &["user", "login"]), str_at(r, &["state"])) else {
            continue;
        };
        if who.eq_ignore_ascii_case(me) {
            continue;
        }
        match st {
            "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED" => {
                last.insert(who.to_string(), st.to_string());
            }
            _ => {}
        }
    }
    let pick = |want: &str| {
        last.iter()
            .filter(|(_, s)| s.as_str() == want)
            .map(|(w, _)| w.clone())
            .collect::<Vec<_>>()
    };
    (pick("APPROVED"), pick("CHANGES_REQUESTED"))
}

/// One CI state from GitHub's check runs and the combined commit status.
pub fn github_ci(check_runs: Option<&Value>, status: Option<&Value>) -> Option<String> {
    let mut any = false;
    let mut pending = false;
    for run in list(check_runs.and_then(|c| c.get("check_runs"))) {
        any = true;
        if str_at(run, &["status"]) != Some("completed") {
            pending = true;
            continue;
        }
        if matches!(
            str_at(run, &["conclusion"]),
            Some("failure" | "timed_out" | "cancelled" | "action_required" | "startup_failure")
        ) {
            return Some("failure".into());
        }
    }
    if let Some(s) = status {
        let count = s.get("total_count").and_then(Value::as_i64).unwrap_or(0);
        if count > 0 {
            any = true;
            match str_at(s, &["state"]) {
                Some("failure" | "error") => return Some("failure".into()),
                Some("pending") => pending = true,
                _ => {}
            }
        }
    }
    match (any, pending) {
        (false, _) => None,
        (true, true) => Some("pending".into()),
        (true, false) => Some("success".into()),
    }
}

/// A PR from GitHub: the search item, the single PR (for reviewers), its
/// reviews and its CI state.
pub fn github_my_pr(
    item: &Value,
    pr: Option<&Value>,
    reviews: &[Value],
    ci: Option<String>,
    me: &str,
) -> Option<NewMyPr> {
    // GitHub's search index lags behind: a PR closed a minute ago can still
    // come back from an is:open search. The single PR is always current.
    if pr
        .and_then(|p| str_at(p, &["state"]))
        .is_some_and(|st| st != "open")
    {
        return None;
    }
    let repo = repo_from_api_url(str_at(item, &["repository_url"])?)?;
    let (approved_by, changes_by) = github_reviews(reviews, me);
    let mut waiting_on = Vec::new();
    if let Some(pr) = pr {
        for u in list(pr.get("requested_reviewers")) {
            if let Some(l) = str_at(u, &["login"]) {
                waiting_on.push(l.to_string());
            }
        }
        for t in list(pr.get("requested_teams")) {
            if let Some(s) = str_at(t, &["slug"]) {
                waiting_on.push(format!("team {s}"));
            }
        }
    }
    let draft = pr
        .and_then(|p| p.get("draft"))
        .or_else(|| item.get("draft"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Some(NewMyPr {
        repo,
        number: item.get("number")?.as_i64()?,
        title: str_at(item, &["title"]).unwrap_or("(no title)").to_string(),
        url: str_at(item, &["html_url"])?.to_string(),
        author: str_at(item, &["user", "login"]).map(String::from),
        draft,
        opened_at: normalize_time(str_at(item, &["created_at"])?).ok()?,
        updated_at: str_at(item, &["updated_at"]).and_then(|t| normalize_time(t).ok()),
        approved_by,
        changes_by,
        waiting_on,
        ci,
    })
}

/// An MR from GitLab: the list item (or single MR, which also has
/// head_pipeline) and its approvals.
pub fn gitlab_my_mr(mr: &Value, approvals: Option<&Value>) -> Option<NewMyPr> {
    if str_at(mr, &["state"]).is_some_and(|st| st != "opened") {
        return None;
    }
    let full_ref = str_at(mr, &["references", "full"])?;
    let repo = full_ref.split('!').next()?.to_string();
    let approved_by: Vec<String> = list(approvals.and_then(|a| a.get("approved_by")))
        .iter()
        .filter_map(|a| str_at(a, &["user", "username"]).map(String::from))
        .collect();
    let waiting_on: Vec<String> = list(mr.get("reviewers"))
        .iter()
        .filter_map(|r| str_at(r, &["username"]))
        .filter(|u| !approved_by.iter().any(|a| a == u))
        .map(String::from)
        .collect();
    let changes_by = if str_at(mr, &["detailed_merge_status"]) == Some("requested_changes") {
        vec!["a reviewer".to_string()]
    } else {
        vec![]
    };
    let ci = str_at(mr, &["head_pipeline", "status"]).map(|s| {
        match s {
            "success" => "success",
            "failed" | "canceled" => "failure",
            _ => "pending",
        }
        .to_string()
    });
    let draft = mr
        .get("draft")
        .or_else(|| mr.get("work_in_progress"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Some(NewMyPr {
        repo,
        number: mr.get("iid")?.as_i64()?,
        title: str_at(mr, &["title"]).unwrap_or("(no title)").to_string(),
        url: str_at(mr, &["web_url"])?.to_string(),
        author: str_at(mr, &["author", "username"]).map(String::from),
        draft,
        opened_at: normalize_time(str_at(mr, &["created_at"])?).ok()?,
        updated_at: str_at(mr, &["updated_at"]).and_then(|t| normalize_time(t).ok()),
        approved_by,
        changes_by,
        waiting_on,
        ci,
    })
}

/// Whether a review request still waits on `me`. GitHub drops a reviewer
/// from the request once they review, so every hit there waits. GitLab
/// keeps reviewers listed after they approve, so an MR that `me` approved
/// no longer waits on them.
pub fn waits_on_me(pr: &NewMyPr, me: &str) -> bool {
    !pr.approved_by.iter().any(|a| a.eq_ignore_ascii_case(me))
}

fn names(json: String) -> Vec<String> {
    serde_json::from_str(&json).unwrap_or_default()
}

fn to_json(v: &[String]) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "[]".into())
}

impl Store {
    /// Hour of the daily fetch on the local clock, 0 to 23.
    pub fn my_prs_poll_hour(&self) -> Result<u32> {
        let v: Option<String> = self
            .conn()
            .query_row(
                "SELECT value FROM settings WHERE key = 'my_prs_poll_hour'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.and_then(|s| s.trim().parse().ok())
            .filter(|h: &u32| *h <= 23)
            .unwrap_or(DEFAULT_POLL_HOUR))
    }

    pub fn set_my_prs_poll_hour(&mut self, hour: u32) -> Result<u32> {
        if hour > 23 {
            bail!("the hour is 0 to 23");
        }
        self.conn().execute(
            "INSERT INTO settings (key, value) VALUES ('my_prs_poll_hour', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [hour.to_string()],
        )?;
        Ok(hour)
    }

    /// When the last successful fetch of a host ran, oldest across hosts.
    /// None when a host was never fetched.
    pub fn my_prs_last_polled(&self, sources: &[(String, String)]) -> Result<Option<String>> {
        let mut oldest: Option<String> = None;
        for (host, base) in sources {
            let t: Option<String> = self
                .conn()
                .query_row(
                    "SELECT last_polled_at FROM my_pr_sources WHERE host = ?1 AND base_url = ?2",
                    params![host, base],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            match t {
                None => return Ok(None),
                Some(t) => {
                    if oldest.as_ref().is_none_or(|o| &t < o) {
                        oldest = Some(t);
                    }
                }
            }
        }
        Ok(oldest)
    }

    /// Replace the user's own PRs stored for one host with a fresh fetch.
    pub fn replace_my_prs(
        &mut self,
        host: &str,
        base_url: &str,
        login: &str,
        prs: &[NewMyPr],
    ) -> Result<()> {
        self.replace_prs(host, base_url, login, KIND_MINE, prs)
    }

    /// Replace the stored PRs of one kind (`mine`, `review`) for one host
    /// with a fresh fetch. Other kinds stay as they are.
    pub fn replace_prs(
        &mut self,
        host: &str,
        base_url: &str,
        login: &str,
        kind: &str,
        prs: &[NewMyPr],
    ) -> Result<()> {
        let tx = self.conn_mut().transaction()?;
        tx.execute(
            "INSERT INTO my_pr_sources (host, base_url, login, last_polled_at, last_error)
             VALUES (?1, ?2, ?3, ?4, NULL)
             ON CONFLICT (host, base_url) DO UPDATE SET
               login = excluded.login, last_polled_at = excluded.last_polled_at, last_error = NULL",
            params![host, base_url, login, now()],
        )?;
        tx.execute(
            "DELETE FROM my_prs WHERE host = ?1 AND base_url = ?2 AND kind = ?3",
            params![host, base_url, kind],
        )?;
        for p in prs {
            tx.execute(
                "INSERT INTO my_prs (host, base_url, kind, repo, number, title, url, author, draft,
                   opened_at, updated_at, review_state, approved_by, changes_by, waiting_on, ci)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                 ON CONFLICT (host, base_url, kind, repo, number) DO NOTHING",
                params![
                    host,
                    base_url,
                    kind,
                    p.repo,
                    p.number,
                    p.title,
                    p.url,
                    p.author,
                    p.draft,
                    p.opened_at,
                    p.updated_at,
                    p.review_state(),
                    to_json(&p.approved_by),
                    to_json(&p.changes_by),
                    to_json(&p.waiting_on),
                    p.ci
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Record a failed fetch. What was stored before stays, and the fetch
    /// counts as done for the day, so a broken token does not retry every
    /// minute; Check now retries.
    pub fn mark_my_prs_error(&mut self, host: &str, base_url: &str, error: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO my_pr_sources (host, base_url, last_polled_at, last_error)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (host, base_url) DO UPDATE SET
               last_polled_at = excluded.last_polled_at, last_error = excluded.last_error",
            params![host, base_url, now(), error],
        )?;
        Ok(())
    }

    /// Everything the My PRs tab shows, oldest PR first.
    pub fn my_prs(&self) -> Result<MyPrs> {
        self.prs_of_kind(KIND_MINE)
    }

    /// Everything the NYA tab shows: PRs and MRs waiting on the user's
    /// review, oldest first.
    pub fn review_prs(&self) -> Result<MyPrs> {
        self.prs_of_kind(KIND_REVIEW)
    }

    /// The sources and the stored PRs of one kind, oldest first.
    pub fn prs_of_kind(&self, kind: &str) -> Result<MyPrs> {
        let mut stmt = self.conn().prepare(
            "SELECT host, base_url, login, last_polled_at, last_error
             FROM my_pr_sources ORDER BY host, base_url",
        )?;
        let sources = stmt
            .query_map([], |r| {
                Ok(MyPrSource {
                    host: r.get(0)?,
                    base_url: r.get(1)?,
                    login: r.get(2)?,
                    last_polled_at: r.get(3)?,
                    last_error: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stmt = self.conn().prepare(
            "SELECT host, base_url, repo, number, title, url, draft, opened_at, updated_at,
                    review_state, approved_by, changes_by, waiting_on, ci, author
             FROM my_prs WHERE kind = ?1 ORDER BY opened_at, id",
        )?;
        let prs = stmt
            .query_map([kind], |r| {
                let base: String = r.get(1)?;
                let repo: String = r.get(2)?;
                Ok(MyPr {
                    host: r.get(0)?,
                    repo_url: format!("{base}/{repo}"),
                    repo,
                    number: r.get(3)?,
                    title: r.get(4)?,
                    url: r.get(5)?,
                    draft: r.get(6)?,
                    opened_at: r.get(7)?,
                    updated_at: r.get(8)?,
                    review_state: r.get(9)?,
                    approved_by: names(r.get(10)?),
                    changes_by: names(r.get(11)?),
                    waiting_on: names(r.get(12)?),
                    ci: r.get(13)?,
                    author: r.get(14)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(MyPrs {
            kind: kind.to_string(),
            poll_hour: self.my_prs_poll_hour()?,
            sources,
            prs,
        })
    }
}
