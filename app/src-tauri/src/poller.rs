//! Polls watched repos on GitHub and GitLab for merges and direct pushes
//! to the default branch, and stores what it finds. Read only calls. Tokens
//! come from the environment or from the gh and glab command line tools,
//! stay in memory, and are never written to the database or logs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use chrono::{DateTime, SecondsFormat, Utc};
use green_chains::feed::{
    NewEvent, WatchedRepo, github_commit_event, github_pr_event, gitlab_commit_event,
    gitlab_mr_event,
};
use green_chains::store::Store;
use serde_json::Value;

/// How far back the first poll of a new repo looks.
const FIRST_LOOK_BACK_HOURS: i64 = 24;
/// Overlap with the previous poll, so nothing slips between two polls.
const OVERLAP_MINUTES: i64 = 10;
/// At most this many commits are checked for a PR or MR per poll.
const MAX_COMMITS: usize = 30;

pub struct Poller {
    db_path: PathBuf,
    pub poll_now: Arc<AtomicBool>,
}

impl Poller {
    pub fn new(db_path: PathBuf) -> Self {
        Poller {
            db_path,
            poll_now: Arc::new(AtomicBool::new(true)),
        }
    }

    /// Run forever on a background thread.
    pub fn spawn(self) {
        std::thread::spawn(move || {
            let mut tokens: HashMap<String, Option<String>> = HashMap::new();
            loop {
                let force = self.poll_now.swap(false, Ordering::SeqCst);
                if let Err(e) = self.tick(force, &mut tokens) {
                    eprintln!("green-chains-app: repo poll: {e:#}");
                }
                for _ in 0..30 {
                    std::thread::sleep(Duration::from_secs(2));
                    if self.poll_now.load(Ordering::SeqCst) {
                        break;
                    }
                }
            }
        });
    }

    fn tick(&self, force: bool, tokens: &mut HashMap<String, Option<String>>) -> Result<()> {
        let mut store = Store::open(&self.db_path)?;
        let every = chrono::Duration::minutes(store.poll_minutes()?);
        let now = Utc::now();
        for repo in store.watched_repos()? {
            let last = repo.last_polled_at.as_deref().and_then(parse);
            let due = force || last.is_none_or(|t| now - t >= every);
            if !due {
                continue;
            }
            let since = match last {
                Some(t) => t - chrono::Duration::minutes(OVERLAP_MINUTES),
                None => now - chrono::Duration::hours(FIRST_LOOK_BACK_HOURS),
            };
            let key = format!("{}:{}", repo.host, repo.host_name());
            let token = tokens
                .entry(key)
                .or_insert_with(|| find_token(&repo))
                .clone();
            match poll_repo(&repo, token.as_deref(), since) {
                Ok((branch, events)) => {
                    store.record_events(repo.id, &events)?;
                    store.mark_polled(repo.id, Some(&branch), None)?;
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    store.mark_polled(repo.id, None, Some(&msg))?;
                }
            }
        }
        Ok(())
    }
}

fn parse(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

fn iso(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Percent encode one path segment or query value.
fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Tokens

/// A read token for the repo's host: env first, then the gh or glab tool.
/// None means unauthenticated calls, which work for public repos.
fn find_token(repo: &WatchedRepo) -> Option<String> {
    let host = repo.host_name();
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let from_cli = |tool: &str, args: &[&str]| -> Option<String> {
        let bin = find_binary(tool)?;
        let out = Command::new(bin).args(args).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let t = String::from_utf8(out.stdout).ok()?.trim().to_string();
        (!t.is_empty()).then_some(t)
    };
    if repo.host == "github" {
        let env_token = if host == "github.com" {
            env("GITHUB_TOKEN").or_else(|| env("GH_TOKEN"))
        } else {
            env("GH_ENTERPRISE_TOKEN").or_else(|| env("GITHUB_TOKEN"))
        };
        env_token.or_else(|| from_cli("gh", &["auth", "token", "--hostname", host]))
    } else {
        env("GITLAB_TOKEN")
            .or_else(|| from_cli("glab", &["config", "get", "token", "--host", host]))
    }
}

/// Apps started from Finder do not get the shell PATH, so look in the usual
/// places too.
fn find_binary(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(Path::new(&home).join(".local/bin"));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

// ---------------------------------------------------------------------------
// HTTP

struct Client {
    agent: ureq::Agent,
    host: String,
    token: Option<String>,
}

impl Client {
    fn new(host: &str, token: Option<&str>) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            // The system's trust store, so a company proxy's CA works too.
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .http_status_as_error(false)
            .build()
            .into();
        Client {
            agent,
            host: host.to_string(),
            token: token.map(String::from),
        }
    }

    fn get(&self, url: &str) -> Result<Value> {
        let mut req = self.agent.get(url).header("User-Agent", "green-chains");
        if self.host == "github" {
            req = req
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28");
            if let Some(t) = &self.token {
                req = req.header("Authorization", &format!("Bearer {t}"));
            }
        } else if let Some(t) = &self.token {
            req = req.header("PRIVATE-TOKEN", t);
        }
        let mut resp = req.call().map_err(|e| anyhow!("request failed: {e}"))?;
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| anyhow!("reading the answer failed: {e}"))?;
        if status >= 400 {
            let hint = match (status, self.token.is_some()) {
                (401, _) | (403, false) | (404, false) => {
                    if self.host == "github" {
                        " (no access: set GITHUB_TOKEN or run gh auth login)"
                    } else {
                        " (no access: set GITLAB_TOKEN or run glab auth login)"
                    }
                }
                (404, true) => " (not found, or the token cannot see this repo)",
                _ => "",
            };
            bail!("HTTP {status}{hint}");
        }
        serde_json::from_str(&body).map_err(|e| anyhow!("unexpected answer: {e}"))
    }
}

fn as_list(v: Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a,
        _ => vec![],
    }
}

/// Poll one repo. Returns its default branch and the events since `since`.
pub fn poll_repo(
    repo: &WatchedRepo,
    token: Option<&str>,
    since: DateTime<Utc>,
) -> Result<(String, Vec<NewEvent>)> {
    let client = Client::new(&repo.host, token);
    if repo.host == "github" {
        poll_github(&client, repo, since)
    } else {
        poll_gitlab(&client, repo, since)
    }
}

fn poll_github(
    c: &Client,
    repo: &WatchedRepo,
    since: DateTime<Utc>,
) -> Result<(String, Vec<NewEvent>)> {
    let api = format!("{}/repos/{}", repo.api_base(), repo.path);
    let branch = match &repo.default_branch {
        Some(b) => b.clone(),
        None => c
            .get(&api)?
            .get("default_branch")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("no default branch in the repo answer"))?
            .to_string(),
    };
    let mut events = Vec::new();
    let mut merge_shas = HashSet::new();
    let pulls = c.get(&format!(
        "{api}/pulls?state=closed&base={}&sort=updated&direction=desc&per_page=50",
        enc(&branch)
    ))?;
    for pr in as_list(pulls) {
        let merged = pr.get("merged_at").and_then(Value::as_str).and_then(parse);
        if merged.is_none_or(|m| m < since) {
            continue;
        }
        if let Some(sha) = pr.get("merge_commit_sha").and_then(Value::as_str) {
            merge_shas.insert(sha.to_string());
        }
        // The list has no merged_by; the single PR does.
        let n = pr.get("number").and_then(Value::as_i64).unwrap_or_default();
        let full = c.get(&format!("{api}/pulls/{n}")).unwrap_or(pr);
        if let Some(e) = github_pr_event(&full) {
            events.push(e);
        }
    }
    let commits = c.get(&format!(
        "{api}/commits?sha={}&since={}&per_page=100",
        enc(&branch),
        enc(&iso(since))
    ))?;
    for commit in as_list(commits).into_iter().take(MAX_COMMITS) {
        let Some(sha) = commit.get("sha").and_then(Value::as_str) else {
            continue;
        };
        if merge_shas.contains(sha) {
            continue;
        }
        // A commit that came in through a PR is not a direct push.
        let prs = c.get(&format!("{api}/commits/{sha}/pulls"))?;
        if as_list(prs).is_empty()
            && let Some(e) = github_commit_event(&commit)
        {
            events.push(e);
        }
    }
    Ok((branch, events))
}

fn poll_gitlab(
    c: &Client,
    repo: &WatchedRepo,
    since: DateTime<Utc>,
) -> Result<(String, Vec<NewEvent>)> {
    let api = format!("{}/projects/{}", repo.api_base(), enc(&repo.path));
    let branch = match &repo.default_branch {
        Some(b) => b.clone(),
        None => c
            .get(&api)?
            .get("default_branch")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("no default branch in the project answer"))?
            .to_string(),
    };
    let mut events = Vec::new();
    let mut merge_shas = HashSet::new();
    let mrs = c.get(&format!(
        "{api}/merge_requests?state=merged&target_branch={}&updated_after={}&per_page=50",
        enc(&branch),
        enc(&iso(since))
    ))?;
    for mr in as_list(mrs) {
        let merged = mr.get("merged_at").and_then(Value::as_str).and_then(parse);
        if merged.is_none_or(|m| m < since) {
            continue;
        }
        for k in ["merge_commit_sha", "squash_commit_sha", "sha"] {
            if let Some(s) = mr.get(k).and_then(Value::as_str) {
                merge_shas.insert(s.to_string());
            }
        }
        if let Some(e) = gitlab_mr_event(&mr) {
            events.push(e);
        }
    }
    let commits = c.get(&format!(
        "{api}/repository/commits?ref_name={}&since={}&per_page=100",
        enc(&branch),
        enc(&iso(since))
    ))?;
    for commit in as_list(commits).into_iter().take(MAX_COMMITS) {
        let Some(sha) = commit.get("id").and_then(Value::as_str) else {
            continue;
        };
        if merge_shas.contains(sha) {
            continue;
        }
        let mrs = c.get(&format!("{api}/repository/commits/{sha}/merge_requests"))?;
        if as_list(mrs).is_empty()
            && let Some(e) = gitlab_commit_event(&commit)
        {
            events.push(e);
        }
    }
    Ok((branch, events))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_paths_and_times() {
        assert_eq!(enc("platform/devops/tf"), "platform%2Fdevops%2Ftf");
        assert_eq!(enc("2026-12-30T10:00:00Z"), "2026-12-30T10%3A00%3A00Z");
        assert_eq!(enc("release/1.2"), "release%2F1.2");
    }
}
