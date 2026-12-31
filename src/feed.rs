//! Repo feed: which repositories to watch, and the merges and direct pushes
//! seen on their default branch. This module only stores and parses; the
//! desktop app does the HTTP calls, so the MCP server needs no network.

use anyhow::{Result, anyhow, bail};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

use crate::store::{Store, normalize_time, now};

/// How often the app polls each repo when nothing is set, in minutes.
pub const DEFAULT_POLL_MINUTES: i64 = 30;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WatchedRepo {
    pub id: i64,
    /// github or gitlab
    pub host: String,
    /// Web base, for example https://github.com
    pub base_url: String,
    /// owner/name or group/subgroup/project
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_polled_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

impl WatchedRepo {
    /// The repo's web page.
    pub fn web_url(&self) -> String {
        format!("{}/{}", self.base_url, self.path)
    }

    /// The REST API root for this repo's host.
    pub fn api_base(&self) -> String {
        match (self.host.as_str(), self.base_url.as_str()) {
            ("github", "https://github.com") => "https://api.github.com".into(),
            ("github", b) => format!("{b}/api/v3"),
            (_, b) => format!("{b}/api/v4"),
        }
    }

    /// Host name without scheme, for token lookup.
    pub fn host_name(&self) -> &str {
        self.base_url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
    }
}

/// One merge or direct push, ready to store.
#[derive(Debug, Clone, PartialEq)]
pub struct NewEvent {
    pub kind: String,
    pub external_id: String,
    pub title: String,
    pub author: Option<String>,
    pub merged_by: Option<String>,
    pub url: String,
    pub happened_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FeedEvent {
    pub id: i64,
    pub repo: String,
    pub repo_url: String,
    pub host: String,
    /// merge or push
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merged_by: Option<String>,
    /// Merged by the same person who opened it, or pushed straight to the
    /// default branch.
    pub self_merged: bool,
    pub url: String,
    pub happened_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Feed {
    pub poll_minutes: i64,
    pub repos: Vec<WatchedRepo>,
    /// Oldest first, newest last.
    pub events: Vec<FeedEvent>,
}

/// Parse what the user gives: a web link (https://github.com/org/repo,
/// https://gitlab.example.com/group/sub/project, with or without .git or a
/// trailing /-/...), or a bare owner/name, which means github.com unless
/// `host` says gitlab (then gitlab.com).
pub fn parse_repo_ref(input: &str, host: Option<&str>) -> Result<(String, String, String)> {
    let s = input.trim().trim_end_matches('/');
    let s = s.strip_suffix(".git").unwrap_or(s);
    if s.is_empty() {
        bail!("give a repo link or owner/name");
    }
    let host = host.map(|h| h.trim().to_lowercase());
    if let Some(h) = &host
        && h != "github"
        && h != "gitlab"
    {
        bail!("host must be github or gitlab");
    }
    let (base, path) = if let Some(rest) = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
    {
        let (domain, path) = rest
            .split_once('/')
            .ok_or_else(|| anyhow!("'{input}' has no repo path"))?;
        // GitLab web links can go on with /-/merge_requests and so on.
        let path = path.split("/-/").next().unwrap_or(path);
        (
            format!("https://{}", domain.to_lowercase()),
            path.to_string(),
        )
    } else if let Some((domain, path)) = s.split_once(':').filter(|(d, _)| d.contains('@')) {
        // git@host:group/project
        let domain = domain.split('@').nth(1).unwrap_or(domain);
        (
            format!("https://{}", domain.to_lowercase()),
            path.to_string(),
        )
    } else {
        let base = match host.as_deref() {
            Some("gitlab") => "https://gitlab.com",
            _ => "https://github.com",
        };
        (base.to_string(), s.to_string())
    };
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let kind = match host.as_deref() {
        Some(h) => h.to_string(),
        None if base.contains("gitlab") => "gitlab".into(),
        None if base == "https://github.com" => "github".into(),
        None => bail!("cannot tell whether {base} is GitHub or GitLab; pass host"),
    };
    if kind == "github" && parts.len() != 2 {
        bail!("a GitHub repo is owner/name, got '{path}'");
    }
    if parts.len() < 2 {
        bail!("a GitLab project is group/project, got '{path}'");
    }
    Ok((kind, base, parts.join("/")))
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for p in path {
        cur = cur.get(p)?;
    }
    cur.as_str()
}

/// A merged pull request from GitHub's pulls API (list or single item).
/// None when it was closed without merging.
pub fn github_pr_event(pr: &Value) -> Option<NewEvent> {
    let merged_at = str_at(pr, &["merged_at"])?;
    Some(NewEvent {
        kind: "merge".into(),
        external_id: pr.get("number")?.as_i64()?.to_string(),
        title: str_at(pr, &["title"]).unwrap_or("(no title)").to_string(),
        author: str_at(pr, &["user", "login"]).map(String::from),
        merged_by: str_at(pr, &["merged_by", "login"]).map(String::from),
        url: str_at(pr, &["html_url"])?.to_string(),
        happened_at: normalize_time(merged_at).ok()?,
    })
}

/// A commit from GitHub's commits API, as a direct push.
pub fn github_commit_event(c: &Value) -> Option<NewEvent> {
    let sha = str_at(c, &["sha"])?;
    let message = str_at(c, &["commit", "message"]).unwrap_or("");
    let when = str_at(c, &["commit", "committer", "date"])
        .or_else(|| str_at(c, &["commit", "author", "date"]))?;
    let author = str_at(c, &["author", "login"])
        .or_else(|| str_at(c, &["commit", "author", "name"]))
        .map(String::from);
    Some(NewEvent {
        kind: "push".into(),
        external_id: sha.to_string(),
        title: first_line(message),
        merged_by: author.clone(),
        author,
        url: str_at(c, &["html_url"])?.to_string(),
        happened_at: normalize_time(when).ok()?,
    })
}

/// A merged merge request from GitLab's merge_requests API.
pub fn gitlab_mr_event(mr: &Value) -> Option<NewEvent> {
    let merged_at = str_at(mr, &["merged_at"])?;
    Some(NewEvent {
        kind: "merge".into(),
        external_id: mr.get("iid")?.as_i64()?.to_string(),
        title: str_at(mr, &["title"]).unwrap_or("(no title)").to_string(),
        author: str_at(mr, &["author", "username"]).map(String::from),
        merged_by: str_at(mr, &["merge_user", "username"])
            .or_else(|| str_at(mr, &["merged_by", "username"]))
            .map(String::from),
        url: str_at(mr, &["web_url"])?.to_string(),
        happened_at: normalize_time(merged_at).ok()?,
    })
}

/// A commit from GitLab's repository commits API, as a direct push.
pub fn gitlab_commit_event(c: &Value) -> Option<NewEvent> {
    let sha = str_at(c, &["id"])?;
    let when = str_at(c, &["committed_date"]).or_else(|| str_at(c, &["created_at"]))?;
    let author = str_at(c, &["author_name"]).map(String::from);
    Some(NewEvent {
        kind: "push".into(),
        external_id: sha.to_string(),
        title: first_line(
            str_at(c, &["title"])
                .or_else(|| str_at(c, &["message"]))
                .unwrap_or(""),
        ),
        merged_by: str_at(c, &["committer_name"])
            .map(String::from)
            .or_else(|| author.clone()),
        author,
        url: str_at(c, &["web_url"])?.to_string(),
        happened_at: normalize_time(when).ok()?,
    })
}

fn first_line(s: &str) -> String {
    let line = s.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        "(no message)".into()
    } else {
        line.chars().take(200).collect()
    }
}

fn repo_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<WatchedRepo> {
    Ok(WatchedRepo {
        id: r.get(0)?,
        host: r.get(1)?,
        base_url: r.get(2)?,
        path: r.get(3)?,
        default_branch: r.get(4)?,
        last_polled_at: r.get(5)?,
        last_error: r.get(6)?,
    })
}

const REPO_COLS: &str = "id, host, base_url, path, default_branch, last_polled_at, last_error";

impl Store {
    /// Start watching a repo. Watching one twice is fine and returns it.
    pub fn watch_repo(&mut self, input: &str, host: Option<&str>) -> Result<WatchedRepo> {
        let (host, base, path) = parse_repo_ref(input, host)?;
        self.conn().execute(
            "INSERT INTO watched_repos (host, base_url, path) VALUES (?1, ?2, ?3)
             ON CONFLICT (host, base_url, path) DO NOTHING",
            params![host, base, path],
        )?;
        Ok(self.conn().query_row(
            &format!("SELECT {REPO_COLS} FROM watched_repos WHERE host = ?1 AND base_url = ?2 AND path = ?3"),
            params![host, base, path],
            repo_row,
        )?)
    }

    /// Stop watching a repo and forget what was seen there. Takes the same
    /// link or owner/name as watch_repo.
    pub fn unwatch_repo(&mut self, input: &str, host: Option<&str>) -> Result<WatchedRepo> {
        let (host, base, path) = parse_repo_ref(input, host)?;
        let repo = self
            .conn()
            .query_row(
                &format!("SELECT {REPO_COLS} FROM watched_repos WHERE host = ?1 AND base_url = ?2 AND path = ?3"),
                params![host, base, path],
                repo_row,
            )
            .optional()?
            .ok_or_else(|| anyhow!("{base}/{path} is not watched"))?;
        self.conn()
            .execute("DELETE FROM watched_repos WHERE id = ?1", [repo.id])?;
        Ok(repo)
    }

    pub fn watched_repos(&self) -> Result<Vec<WatchedRepo>> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {REPO_COLS} FROM watched_repos ORDER BY id"
        ))?;
        Ok(stmt
            .query_map([], repo_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn poll_minutes(&self) -> Result<i64> {
        let v: Option<String> = self
            .conn()
            .query_row(
                "SELECT value FROM settings WHERE key = 'repo_poll_minutes'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.and_then(|s| s.parse().ok())
            .filter(|m: &i64| *m >= 1)
            .unwrap_or(DEFAULT_POLL_MINUTES))
    }

    pub fn set_poll_minutes(&mut self, minutes: i64) -> Result<i64> {
        if !(5..=1440).contains(&minutes) {
            bail!("poll every 5 to 1440 minutes");
        }
        self.conn().execute(
            "INSERT INTO settings (key, value) VALUES ('repo_poll_minutes', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [minutes.to_string()],
        )?;
        Ok(minutes)
    }

    /// Store events for a repo. Ones already stored are skipped. Returns
    /// how many were new.
    pub fn record_events(&mut self, repo_id: i64, events: &[NewEvent]) -> Result<usize> {
        let tx = self.conn_mut().transaction()?;
        let mut added = 0;
        for e in events {
            let self_merged = match (&e.author, &e.merged_by) {
                _ if e.kind == "push" => true,
                (Some(a), Some(m)) => a.eq_ignore_ascii_case(m),
                _ => false,
            };
            added += tx.execute(
                "INSERT INTO repo_events
                   (repo_id, kind, external_id, title, author, merged_by, self_merged, url, happened_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT (repo_id, kind, external_id) DO NOTHING",
                params![
                    repo_id,
                    e.kind,
                    e.external_id,
                    e.title,
                    e.author,
                    e.merged_by,
                    self_merged,
                    e.url,
                    e.happened_at
                ],
            )?;
        }
        tx.commit()?;
        Ok(added)
    }

    /// Record the outcome of a poll: when, the branch found, and the error
    /// if it failed (None clears it).
    pub fn mark_polled(
        &mut self,
        repo_id: i64,
        default_branch: Option<&str>,
        error: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE watched_repos
             SET last_polled_at = ?2, default_branch = coalesce(?3, default_branch), last_error = ?4
             WHERE id = ?1",
            params![repo_id, now(), default_branch, error],
        )?;
        Ok(())
    }

    /// The latest `limit` events, oldest first, with the watched repos.
    pub fn repo_feed(&self, limit: usize) -> Result<Feed> {
        let mut stmt = self.conn().prepare(
            "SELECT e.id, r.path, r.base_url, r.host, e.kind, e.title, e.author, e.merged_by,
                    e.self_merged, e.url, e.happened_at
             FROM repo_events e JOIN watched_repos r ON r.id = e.repo_id
             ORDER BY e.happened_at DESC, e.id DESC LIMIT ?1",
        )?;
        let mut events = stmt
            .query_map([limit as i64], |r| {
                let path: String = r.get(1)?;
                let base: String = r.get(2)?;
                Ok(FeedEvent {
                    id: r.get(0)?,
                    repo_url: format!("{base}/{path}"),
                    repo: path,
                    host: r.get(3)?,
                    kind: r.get(4)?,
                    title: r.get(5)?,
                    author: r.get(6)?,
                    merged_by: r.get(7)?,
                    self_merged: r.get(8)?,
                    url: r.get(9)?,
                    happened_at: r.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        events.reverse();
        Ok(Feed {
            poll_minutes: self.poll_minutes()?,
            repos: self.watched_repos()?,
            events,
        })
    }
}
