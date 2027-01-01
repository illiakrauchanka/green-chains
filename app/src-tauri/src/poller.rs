//! Polls watched repos on GitHub and GitLab for merges and direct pushes
//! to the default branch, and once a day fetches the user's own open PRs
//! and MRs for the My PRs tab and the ones waiting on the user's review for
//! the NYA tab. Read only calls. Tokens
//! come from the environment or from the gh and glab command line tools,
//! stay in memory, and are never written to the database or logs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use chrono::{DateTime, SecondsFormat, Utc};
use green_chains::feed::{
    NewEvent, WatchedRepo, github_commit_event, github_pr_event, gitlab_commit_event,
    gitlab_mr_event,
};
use green_chains::my_prs::{
    KIND_MINE, KIND_REVIEW, NewMyPr, daily_due, github_ci, github_my_pr, gitlab_my_mr, waits_on_me,
};
use green_chains::store::Store;
use serde_json::Value;

/// How far back the first poll of a new repo looks.
const FIRST_LOOK_BACK_HOURS: i64 = 24;
/// Overlap with the previous poll, so nothing slips between two polls.
const OVERLAP_MINUTES: i64 = 10;
/// At most this many commits are checked for a PR or MR per poll.
const MAX_COMMITS: usize = 30;
/// The daily My PRs fetch never starts on its own twice within this gap.
const MY_PRS_MIN_GAP: Duration = Duration::from_secs(3600);
/// At most this many PRs or MRs per list (own, review requests) per host.
const MAX_MY_PRS: usize = 500;
/// List pages of this size (the most GitHub and GitLab give per page).
const PAGE: usize = 100;
/// Detail calls for this many PRs run at the same time.
const DETAIL_WORKERS: usize = 8;

pub struct Poller {
    db_path: PathBuf,
    pub poll_now: Arc<AtomicBool>,
    /// Fetch the user's open PRs now instead of waiting for the daily hour.
    pub my_prs_now: Arc<AtomicBool>,
}

impl Poller {
    pub fn new(db_path: PathBuf) -> Self {
        Poller {
            db_path,
            poll_now: Arc::new(AtomicBool::new(true)),
            my_prs_now: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Run forever on a background thread.
    pub fn spawn(self) {
        std::thread::spawn(move || {
            let mut tokens: HashMap<String, Option<String>> = HashMap::new();
            // When the daily My PRs fetch last started on its own. Even if
            // the result cannot be saved, it never starts again within an
            // hour, so GitHub is not asked every minute.
            let mut last_auto_mine: Option<Instant> = None;
            loop {
                let force = self.poll_now.swap(false, Ordering::SeqCst);
                if let Err(e) = self.tick(force, &mut tokens) {
                    eprintln!("green-chains-app: repo poll: {e:#}");
                }
                let force_mine = self.my_prs_now.swap(false, Ordering::SeqCst);
                let recent = last_auto_mine.is_some_and(|t| t.elapsed() < MY_PRS_MIN_GAP);
                if let Err(e) =
                    self.tick_my_prs(force_mine, recent, &mut last_auto_mine, &mut tokens)
                {
                    eprintln!("green-chains-app: my PRs: {e:#}");
                }
                for _ in 0..30 {
                    std::thread::sleep(Duration::from_secs(2));
                    if self.poll_now.load(Ordering::SeqCst)
                        || self.my_prs_now.load(Ordering::SeqCst)
                    {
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
            let token = cached_token(tokens, &repo.host, repo.host_name());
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

impl Poller {
    /// Once a day at the set hour (local clock), or now when asked: fetch
    /// the user's open PRs and MRs on every host that has a token. Hosts
    /// are github.com plus every host of a watched repo.
    fn tick_my_prs(
        &self,
        force: bool,
        recent: bool,
        last_auto: &mut Option<Instant>,
        tokens: &mut HashMap<String, Option<String>>,
    ) -> Result<()> {
        if !force && recent {
            return Ok(());
        }
        let mut store = Store::open(&self.db_path)?;
        let mut hosts: Vec<(String, String)> = vec![("github".into(), "https://github.com".into())];
        for r in store.watched_repos()? {
            let pair = (r.host.clone(), r.base_url.clone());
            if !hosts.contains(&pair) {
                hosts.push(pair);
            }
        }
        // github.com without a token and without a watched repo there is
        // not one of the user's hosts; leave it out.
        let watched_github = store
            .watched_repos()?
            .iter()
            .any(|r| r.base_url == "https://github.com");
        let mut sources = Vec::new();
        for (host, base) in hosts {
            let name = base
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .to_string();
            let token = cached_token(tokens, &host, &name);
            if token.is_none() && base == "https://github.com" && !watched_github {
                continue;
            }
            sources.push((host, base, token));
        }
        let pairs: Vec<(String, String)> = sources
            .iter()
            .map(|(h, b, _)| (h.clone(), b.clone()))
            .collect();
        let last = store.my_prs_last_polled(&pairs)?.as_deref().and_then(parse);
        let hour = store.my_prs_poll_hour()?;
        if !force && !daily_due(last, chrono::Local::now(), hour) {
            return Ok(());
        }
        if !force {
            *last_auto = Some(Instant::now());
        }
        eprintln!(
            "green-chains-app: fetching my PRs ({})",
            if force { "Check now" } else { "daily" }
        );
        for (host, base, token) in sources {
            match fetch_my_prs(&host, &base, token.as_deref()) {
                Ok(f) => {
                    store.replace_prs(&host, &base, &f.login, KIND_MINE, &f.mine)?;
                    // A failed review list keeps the last one and shows the
                    // error, without losing the fresh My PRs list.
                    match f.review {
                        Ok(prs) => store.replace_prs(&host, &base, &f.login, KIND_REVIEW, &prs)?,
                        Err(e) => store.mark_my_prs_error(
                            &host,
                            &base,
                            &format!("review requests: {e:#}"),
                        )?,
                    }
                }
                Err(e) => store.mark_my_prs_error(&host, &base, &format!("{e:#}"))?,
            }
        }
        Ok(())
    }
}

fn cached_token(
    tokens: &mut HashMap<String, Option<String>>,
    host: &str,
    host_name: &str,
) -> Option<String> {
    tokens
        .entry(format!("{host}:{host_name}"))
        .or_insert_with(|| find_token(host, host_name))
        .clone()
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
// My open PRs

/// REST API root for a host's web base.
fn api_root(host: &str, base: &str) -> String {
    match (host, base) {
        ("github", "https://github.com") => "https://api.github.com".into(),
        ("github", b) => format!("{b}/api/v3"),
        (_, b) => format!("{b}/api/v4"),
    }
}

/// One host's fetch: who the token is, their own open PRs, and the open
/// PRs waiting on their review (its own result, so one failing search does
/// not lose the other list).
struct HostFetch {
    login: String,
    mine: Vec<NewMyPr>,
    review: Result<Vec<NewMyPr>>,
}

/// The user's open PRs (GitHub) or MRs (GitLab) on one host, and the ones
/// waiting on their review, with the login the token belongs to.
fn fetch_my_prs(host: &str, base: &str, token: Option<&str>) -> Result<HostFetch> {
    if token.is_none() {
        bail!(
            "no token, so the API cannot tell who you are ({})",
            if host == "github" {
                "set GITHUB_TOKEN or run gh auth login"
            } else {
                "set GITLAB_TOKEN or run glab auth login"
            }
        );
    }
    let c = Client::new(host, token);
    let api = api_root(host, base);
    if host == "github" {
        let me = github_login(&c, &api)?;
        let mine = github_search(&c, &api, &me, &format!("author:{me}"))?;
        // Asked by name only; requests to a team the user is in are left
        // out for now. GitHub drops the request once they review.
        let review = github_search(&c, &api, &me, &format!("user-review-requested:{me}"));
        Ok(HostFetch {
            login: me,
            mine,
            review,
        })
    } else {
        let me = gitlab_login(&c, &api)?;
        let mine = gitlab_list(&c, &api, "scope=created_by_me")?;
        let review = gitlab_list(
            &c,
            &api,
            &format!("scope=all&reviewer_username={}", enc(&me)),
        )
        .map(|v| v.into_iter().filter(|p| waits_on_me(p, &me)).collect());
        Ok(HostFetch {
            login: me,
            mine,
            review,
        })
    }
}

fn github_login(c: &Client, api: &str) -> Result<String> {
    Ok(c.get(&format!("{api}/user"))?
        .get("login")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("no login in the user answer"))?
        .to_string())
}

/// Open PRs matching `filter` (for example author:me), oldest first. Reads
/// every page of the search, up to MAX_MY_PRS.
fn github_search(c: &Client, api: &str, me: &str, filter: &str) -> Result<Vec<NewMyPr>> {
    let q = format!("is:pr is:open archived:false {filter}");
    let mut items = Vec::new();
    for page in 1.. {
        let found = c.get(&format!(
            "{api}/search/issues?q={}&sort=created&order=asc&per_page={PAGE}&page={page}",
            enc(&q)
        ))?;
        let total = found
            .get("total_count")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let got = as_list(found.get("items").cloned().unwrap_or(Value::Null));
        let n = got.len();
        items.extend(got);
        if n < PAGE || items.len() >= total.min(MAX_MY_PRS) {
            break;
        }
    }
    items.truncate(MAX_MY_PRS);
    Ok(in_parallel(&items, |item| github_detail(c, me, item)))
}

/// One search item with its reviewers, reviews and CI. None when the PR
/// turns out to be closed already.
fn github_detail(c: &Client, me: &str, item: &Value) -> Option<NewMyPr> {
    let repo_api = item.get("repository_url").and_then(Value::as_str)?;
    let n = item.get("number").and_then(Value::as_i64)?;
    // One failing detail call should not lose the PR itself.
    let pr = c.get(&format!("{repo_api}/pulls/{n}")).ok();
    if pr
        .as_ref()
        .and_then(|p| p.get("state")?.as_str())
        .is_some_and(|st| st != "open")
    {
        return None;
    }
    let reviews = c
        .get(&format!("{repo_api}/pulls/{n}/reviews?per_page=100"))
        .map(as_list)
        .unwrap_or_default();
    let sha = pr
        .as_ref()
        .and_then(|p| p.get("head")?.get("sha")?.as_str())
        .map(String::from);
    let ci = sha.and_then(|sha| {
        let runs = c
            .get(&format!("{repo_api}/commits/{sha}/check-runs?per_page=100"))
            .ok();
        let status = c.get(&format!("{repo_api}/commits/{sha}/status")).ok();
        github_ci(runs.as_ref(), status.as_ref())
    });
    github_my_pr(item, pr.as_ref(), &reviews, ci, me)
}

/// Run `f` over `items` on a few threads and keep the order.
fn in_parallel<F>(items: &[Value], f: F) -> Vec<NewMyPr>
where
    F: Fn(&Value) -> Option<NewMyPr> + Sync,
{
    let mut out: Vec<Option<NewMyPr>> = vec![None; items.len()];
    let chunk = items.len().div_ceil(DETAIL_WORKERS).max(1);
    std::thread::scope(|s| {
        for (slots, part) in out.chunks_mut(chunk).zip(items.chunks(chunk)) {
            let f = &f;
            s.spawn(move || {
                for (slot, item) in slots.iter_mut().zip(part) {
                    *slot = f(item);
                }
            });
        }
    });
    out.into_iter().flatten().collect()
}

fn gitlab_login(c: &Client, api: &str) -> Result<String> {
    Ok(c.get(&format!("{api}/user"))?
        .get("username")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("no username in the user answer"))?
        .to_string())
}

/// Open MRs matching `filter` (a query string such as scope=created_by_me),
/// oldest first. Reads every page, up to MAX_MY_PRS.
fn gitlab_list(c: &Client, api: &str, filter: &str) -> Result<Vec<NewMyPr>> {
    let mut mrs = Vec::new();
    for page in 1.. {
        let got = as_list(c.get(&format!(
            "{api}/merge_requests?{filter}&state=opened&order_by=created_at&sort=asc&per_page={PAGE}&page={page}"
        ))?);
        let n = got.len();
        mrs.extend(got);
        if n < PAGE || mrs.len() >= MAX_MY_PRS {
            break;
        }
    }
    mrs.truncate(MAX_MY_PRS);
    Ok(in_parallel(&mrs, |mr| {
        let pid = mr.get("project_id").and_then(Value::as_i64)?;
        let iid = mr.get("iid").and_then(Value::as_i64)?;
        let url = format!("{api}/projects/{pid}/merge_requests/{iid}");
        // The single MR has head_pipeline; the list does not.
        let full = c.get(&url).unwrap_or_else(|_| mr.clone());
        let approvals = c.get(&format!("{url}/approvals")).ok();
        gitlab_my_mr(&full, approvals.as_ref())
    }))
}

// ---------------------------------------------------------------------------
// Tokens

/// A read token for the repo's host: env first, then the gh or glab tool.
/// None means unauthenticated calls, which work for public repos.
fn find_token(kind: &str, host: &str) -> Option<String> {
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
    if kind == "github" {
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
