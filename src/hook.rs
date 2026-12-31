//! Claude Code hooks: `green-chains-mcp hook <event>`.
//!
//! Each hook reads the event JSON from stdin and prints either nothing or
//! one JSON object for Claude Code. Hooks fail open: any error ends in no
//! output and exit code 0, so a broken database never blocks a session.
//! Nothing here touches the network.
//!
//! The hooks never write beads themselves. Deciding which thread a push or
//! a PR belongs to needs judgment, so they hand Claude short facts and let it
//! call the MCP tools. To notice when Claude skipped that, git and PR events
//! are kept in a small per session file until a Green Chains write tool runs.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::store::{self, Store};

/// Hook events this binary understands.
pub const EVENTS: &[&str] = &[
    "session-start",
    "prompt",
    "post-bash",
    "post-tool",
    "stop",
    "session-end",
];

/// MCP tools that write to the tracker. Calling any of them counts as
/// recording the work of this session.
const WRITE_TOOLS: &[&str] = &[
    "open_thread",
    "add_bead",
    "update_bead",
    "close_bead",
    "finish_thread",
    "reopen_thread",
    "set_resolution",
    "delete_thread",
];

const MAX_CONTEXT: usize = 4000;
const MAX_UNRECORDED_SHOWN: usize = 10;
const STALE_SESSION: Duration = Duration::from_secs(7 * 24 * 3600);

/// Where a hook reads and writes.
pub struct HookEnv {
    pub db_path: PathBuf,
    /// Per session event files and the unrecorded log.
    pub state_dir: PathBuf,
}

impl HookEnv {
    pub fn for_db(db_path: PathBuf) -> Self {
        let state_dir = db_path
            .parent()
            .map(|p| p.join("hooks"))
            .unwrap_or_else(|| PathBuf::from("hooks"));
        HookEnv { db_path, state_dir }
    }

    /// The store, only if the database already exists. Hooks never create it.
    fn store(&self) -> Option<Store> {
        if !self.db_path.exists() {
            return None;
        }
        Store::open(&self.db_path).ok()
    }

    fn session_file(&self, session_id: &str) -> PathBuf {
        let safe: String = session_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .take(80)
            .collect();
        self.state_dir.join("sessions").join(format!(
            "{}.jsonl",
            if safe.is_empty() { "unknown" } else { &safe }
        ))
    }

    fn unrecorded_file(&self) -> PathBuf {
        self.state_dir.join("unrecorded.jsonl")
    }
}

/// Run one hook. Returns the JSON to print, if any.
pub fn run(event: &str, input: &Value, env: &HookEnv) -> Option<Value> {
    match event {
        "session-start" => session_start(input, env),
        "prompt" => prompt(input, env),
        "post-bash" => post_bash(input, env),
        "post-tool" => post_tool(input, env),
        "stop" => stop(input, env),
        "session-end" => {
            session_end(input, env);
            None
        }
        _ => None,
    }
}

fn context(event_name: &str, text: String) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": event_name,
            "additionalContext": clip(text, MAX_CONTEXT),
        }
    })
}

fn clip(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mut cut = max;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push_str(" …");
    }
    s
}

fn str_field<'a>(input: &'a Value, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or("")
}

// ---------------------------------------------------------------------------
// Recorded activity

/// One git, PR or apply command Claude ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    pub at: String,
    pub kind: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
}

impl Activity {
    fn describe(&self) -> String {
        let mut s = format!("{} (`{}`)", label(&self.kind), self.command);
        match (&self.repo, &self.branch) {
            (Some(r), Some(b)) => s.push_str(&format!(" in {r} on branch {b}")),
            (Some(r), None) => s.push_str(&format!(" in {r}")),
            (None, Some(b)) => s.push_str(&format!(" on branch {b}")),
            (None, None) => {}
        }
        if !self.urls.is_empty() {
            s.push_str(&format!(", {}", self.urls.join(", ")));
        }
        s
    }
}

fn label(kind: &str) -> &'static str {
    match kind {
        "commit" => "git commit",
        "push" => "git push",
        "pr_create" => "pull request opened",
        "pr_merge" => "pull request merged",
        "mr_create" => "merge request opened",
        "mr_merge" => "merge request merged",
        "apply" => "infrastructure apply",
        "destroy" => "infrastructure destroy",
        "deploy" => "deploy",
        _ => "command",
    }
}

fn read_events(path: &Path) -> Vec<Activity> {
    fs::read_to_string(path)
        .map(|s| {
            s.lines()
                .filter_map(|l| serde_json::from_str::<Activity>(l).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn append_events(path: &Path, events: &[Activity]) -> std::io::Result<()> {
    if events.is_empty() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    for e in events {
        let line = serde_json::to_string(e).map_err(std::io::Error::other)?;
        writeln!(f, "{line}")?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Command classification

/// What kinds of tracked work a shell command did, in order, without
/// repeats. Pure string work, so it is cheap to run on every Bash call.
pub fn classify(command: &str) -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = Vec::new();
    for segment in split_segments(command) {
        if let Some(k) = classify_segment(&segment)
            && !kinds.contains(&k)
        {
            kinds.push(k);
        }
    }
    kinds
}

fn split_segments(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = command.chars().peekable();
    let (mut single, mut double) = (false, false);
    while let Some(c) = chars.next() {
        match c {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            ';' | '\n' | '|' | '&' | '(' | ')' if !single && !double => {
                if (c == '|' || c == '&') && chars.peek() == Some(&c) {
                    chars.next();
                }
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out.push(cur);
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn classify_segment(segment: &str) -> Option<&'static str> {
    let tokens: Vec<&str> = segment
        .split_whitespace()
        .map(|t| t.trim_matches(|c| c == '"' || c == '\''))
        .collect();
    // Skip leading VAR=value, sudo, env, time, command.
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i];
        let assignment = t.contains('=') && !t.starts_with('-') && !t.starts_with('=');
        if assignment || matches!(t, "sudo" | "env" | "time" | "command" | "exec" | "nohup") {
            i += 1;
        } else {
            break;
        }
    }
    let rest = &tokens[i..];
    let (prog, args) = rest.split_first()?;
    let prog = prog.rsplit('/').next().unwrap_or(prog);
    let has = |w: &str| args.contains(&w);

    match prog {
        "git" => {
            let sub = git_subcommand(args)?;
            if has("--dry-run") || has("--help") || has("-h") {
                return None;
            }
            match sub {
                "commit" => Some("commit"),
                "push" if !has("-n") => Some("push"),
                _ => None,
            }
        }
        "gh" => match (args.first().copied(), args.get(1).copied()) {
            (Some("pr"), Some("create")) if !has("--help") => Some("pr_create"),
            (Some("pr"), Some("merge")) if !has("--help") => Some("pr_merge"),
            _ => None,
        },
        "glab" => match (args.first().copied(), args.get(1).copied()) {
            (Some("mr"), Some("create" | "new")) if !has("--help") => Some("mr_create"),
            (Some("mr"), Some("merge" | "accept")) if !has("--help") => Some("mr_merge"),
            _ => None,
        },
        "terraform" | "tofu" | "terragrunt" => {
            if has("-help") || has("--help") {
                None
            } else if has("apply") {
                Some("apply")
            } else if has("destroy") {
                Some("destroy")
            } else {
                None
            }
        }
        "helm" => match args.first().copied() {
            Some("upgrade" | "install") if !has("--dry-run") && !has("--help") => Some("deploy"),
            _ => None,
        },
        "kubectl" => match args.first().copied() {
            Some("apply") if !args.iter().any(|a| a.starts_with("--dry-run")) => Some("deploy"),
            _ => None,
        },
        _ => None,
    }
}

/// The git subcommand after global options such as `-C dir` or `-c k=v`.
fn git_subcommand<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        if matches!(a, "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace") {
            i += 2;
        } else if a.starts_with('-') {
            i += 1;
        } else {
            return Some(a);
        }
    }
    None
}

/// Links in a text, trimmed of trailing punctuation, without repeats.
pub fn find_urls(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, _) in text.match_indices("https://") {
        let rest = &text[i..];
        let end = rest
            .find(|c: char| c.is_whitespace() || "\"'<>`()[]{}".contains(c))
            .unwrap_or(rest.len());
        let url = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if url.len() > "https://".len() + 3 && !out.iter().any(|u| u == url) {
            out.push(url.to_string());
        }
        if out.len() >= 20 {
            break;
        }
    }
    out
}

/// A link to one pull or merge request, such as `.../pull/42`. Links like
/// `.../pull/new/branch` that only offer to open one do not count.
fn is_review_url(url: &str) -> bool {
    ["/pull/", "/merge_requests/"].iter().any(|marker| {
        url.split(marker)
            .nth(1)
            .and_then(|rest| rest.split(['/', '#', '?']).next())
            .is_some_and(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
    })
}

/// Links worth checking against the tracker when they show up in a prompt.
pub fn is_task_url(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    is_review_url(&u)
        || u.contains("slack.com/archives/")
        || u.contains("wiz.io")
        || u.contains("atlassian.net/browse/")
        || u.contains("/browse/")
        || u.contains("/issues/")
        || u.contains("nvd.nist.gov/vuln/")
        || u.contains("cve.org/cverecord")
        || u.contains("linear.app/")
}

fn tool_output_text(input: &Value) -> String {
    match input.get("tool_response") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(o)) => ["stdout", "stderr", "output"]
            .iter()
            .filter_map(|k| o.get(*k).and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Repo folder name and branch, from local git only.
fn git_where(cwd: &str) -> (Option<String>, Option<String>) {
    if cwd.is_empty() || !Path::new(cwd).is_dir() {
        return (None, None);
    }
    let out = Command::new("git")
        .args([
            "-C",
            cwd,
            "rev-parse",
            "--show-toplevel",
            "--abbrev-ref",
            "HEAD",
        ])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(out) = out else {
        return (None, None);
    };
    if !out.status.success() {
        return (None, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let repo = lines
        .next()
        .and_then(|p| Path::new(p).file_name())
        .map(|n| n.to_string_lossy().into_owned());
    let branch = lines
        .next()
        .map(str::to_string)
        .filter(|b| !b.is_empty() && b != "HEAD");
    (repo, branch)
}

// ---------------------------------------------------------------------------
// Open thread summary

fn open_summary(store: &Store) -> Option<(String, i64)> {
    let open = store.list_open().ok()?;
    let mut s = match open.limit {
        Some(l) => format!("{} of {} threads open", open.open, l),
        None => format!("{} threads open", open.open),
    };
    if open.threads.is_empty() {
        return Some((s, 0));
    }
    s.push_str(&format!(" (times count {}):", open.time_basis));
    for t in &open.threads {
        s.push_str(&format!("\n- #{} \"{}\"", t.thread_id, t.thread_title));
        if let Some(k) = &t.thread_type {
            s.push_str(&format!(" [{k}]"));
        }
        match (&t.bead_title, t.bead_status.as_deref()) {
            (Some(b), Some("waiting")) => {
                s.push_str(&format!(" at \"{b}\", waiting"));
                if !t.waiting_on.is_empty() {
                    s.push_str(&format!(" on {}", t.waiting_on.join(", ")));
                }
                s.push_str(&format!(" for {}", t.waited));
            }
            (Some(b), _) => s.push_str(&format!(" at \"{b}\", active for {}", t.waited)),
            (None, _) => s.push_str(&format!(", no open bead, idle for {}", t.waited)),
        }
        match (&t.due, t.overdue) {
            (Some(d), true) => s.push_str(&format!(", OVERDUE since {d}")),
            (Some(d), false) => s.push_str(&format!(", due {d}")),
            _ => {}
        }
    }
    Some((s, open.open))
}

const RULES: &str = "\
How Green Chains is used: a new task or incident gets a thread (find_thread_by_ref \
with its link first, so nothing is tracked twice). Each stage is a bead, and a thread \
has one open bead at a time; planned next steps go in that bead's notes, not in extra \
beads. add_bead moves a thread to its next stage, update_bead marks it waiting on \
someone and adds notes and refs. Findings such as metrics, logs, recent deploys and \
Terraform or Terragrunt changes go into bead notes. The green-chains skill has the \
full workflow.";

fn session_start(_input: &Value, env: &HookEnv) -> Option<Value> {
    prune_stale_sessions(env);
    let mut text = String::from(
        "Green Chains is a local tracker of stalled work tasks (MCP server green-chains). ",
    );
    match env.store().and_then(|s| open_summary(&s)) {
        Some((summary, _)) => {
            text.push_str(&summary);
            text.push('.');
        }
        None => text.push_str("No threads are tracked yet."),
    }

    let unrecorded = take_unrecorded(env);
    if !unrecorded.is_empty() {
        text.push_str("\n\nEarlier sessions ended with this activity not recorded on any thread:");
        for e in unrecorded.iter().rev().take(MAX_UNRECORDED_SHOWN).rev() {
            text.push_str(&format!("\n- {} {}", e.at, e.describe()));
        }
        if unrecorded.len() > MAX_UNRECORDED_SHOWN {
            text.push_str(&format!(
                "\n- and {} older items",
                unrecorded.len() - MAX_UNRECORDED_SHOWN
            ));
        }
    }
    text.push_str("\n\n");
    text.push_str(RULES);
    Some(context("SessionStart", text))
}

/// Read and clear the unrecorded log, so each item is shown once.
fn take_unrecorded(env: &HookEnv) -> Vec<Activity> {
    let path = env.unrecorded_file();
    let events = read_events(&path);
    if !events.is_empty() {
        let _ = fs::remove_file(&path);
    }
    events
}

fn prune_stale_sessions(env: &HookEnv) {
    let Ok(entries) = fs::read_dir(env.state_dir.join("sessions")) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age > STALE_SESSION);
        if old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

// ---------------------------------------------------------------------------
// Events

fn prompt(input: &Value, env: &HookEnv) -> Option<Value> {
    let urls: Vec<String> = find_urls(str_field(input, "prompt"))
        .into_iter()
        .filter(|u| is_task_url(u))
        .take(5)
        .collect();
    if urls.is_empty() {
        return None;
    }
    let store = env.store();
    let mut tracked = Vec::new();
    let mut new = Vec::new();
    for url in urls {
        let hits = store
            .as_ref()
            .and_then(|s| s.find_by_ref(&url).ok())
            .unwrap_or_default();
        if hits.is_empty() {
            new.push(url);
        } else {
            let names: Vec<String> = hits
                .iter()
                .map(|t| format!("#{} \"{}\" ({})", t.id, t.title, t.status))
                .collect();
            tracked.push(format!("{url} is on thread {}", names.join(", ")));
        }
    }
    let mut text = String::from("Green Chains:");
    for t in &tracked {
        text.push_str(&format!("\n- {t}"));
    }
    if !new.is_empty() {
        text.push_str(&format!(
            "\n- Not tracked yet: {}. If this starts a new task or incident, it can get a thread with the link as a ref.",
            new.join(", ")
        ));
    }
    Some(context("UserPromptSubmit", text))
}

fn post_bash(input: &Value, env: &HookEnv) -> Option<Value> {
    let tool_input = input.get("tool_input")?;
    let command = tool_input.get("command").and_then(Value::as_str)?;
    let kinds = classify(command);
    if kinds.is_empty() {
        return None;
    }

    let cwd = str_field(input, "cwd").to_string();
    let (repo, branch) = if kinds.iter().any(|k| {
        matches!(
            *k,
            "commit" | "push" | "pr_create" | "pr_merge" | "mr_create" | "mr_merge"
        )
    }) {
        git_where(&cwd)
    } else {
        (None, None)
    };

    let mut urls: Vec<String> = find_urls(&tool_output_text(input))
        .into_iter()
        .chain(find_urls(command))
        .filter(|u| is_review_url(u))
        .collect();
    urls.dedup();
    urls.truncate(5);

    let short_command = clip(command.lines().next().unwrap_or("").to_string(), 160);
    let activity: Vec<Activity> = kinds
        .iter()
        .map(|k| Activity {
            at: store::now(),
            kind: (*k).to_string(),
            command: short_command.clone(),
            cwd: cwd.clone(),
            repo: repo.clone(),
            branch: branch.clone(),
            urls: urls.clone(),
        })
        .collect();

    let session = str_field(input, "session_id");
    let _ = append_events(&env.session_file(session), &activity);

    let store = env.store();
    let mut text = String::from("Green Chains: ");
    text.push_str(
        &activity
            .iter()
            .map(Activity::describe)
            .collect::<Vec<_>>()
            .join("; "),
    );
    text.push('.');

    let mut known = Vec::new();
    if let Some(s) = &store {
        for url in &urls {
            if let Ok(hits) = s.find_by_ref(url) {
                for t in hits {
                    known.push(format!(
                        "{url} is already on thread #{} \"{}\"",
                        t.id, t.title
                    ));
                }
            }
        }
    }
    if !known.is_empty() {
        text.push_str(&format!(" {}.", known.join("; ")));
    }

    match store.as_ref().and_then(open_summary) {
        Some((summary, n)) if n > 0 => {
            text.push_str(&format!(" Open threads, {summary}"));
            text.push_str(
                "\nIf this work belongs to one of them, it is recorded with add_bead (a new stage) or \
                 update_bead (a note, a ref such as the PR link, or who it waits on). Work that starts \
                 a new task gets open_thread. Unrelated work needs nothing.",
            );
        }
        _ => text.push_str(
            " No threads are open. If this work is a task worth tracking, it gets open_thread with the \
             PR or ticket as a ref.",
        ),
    }
    Some(context("PostToolUse", text))
}

fn post_tool(input: &Value, env: &HookEnv) -> Option<Value> {
    let name = str_field(input, "tool_name");
    let tool = name.rsplit("__").next().unwrap_or(name);
    if WRITE_TOOLS.contains(&tool) {
        let _ = fs::remove_file(env.session_file(str_field(input, "session_id")));
    }
    None
}

/// The plugin's turn_end_reminder option, exported by Claude Code to hooks.
fn turn_end_reminder_on() -> bool {
    !matches!(
        std::env::var("CLAUDE_PLUGIN_OPTION_TURN_END_REMINDER")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "false" | "0" | "no" | "off"
    )
}

fn stop(input: &Value, env: &HookEnv) -> Option<Value> {
    // With the reminder off, events stay until session end and show up at
    // the start of the next session instead.
    if !turn_end_reminder_on() {
        return None;
    }
    if input
        .get("stop_hook_active")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    let path = env.session_file(str_field(input, "session_id"));
    let events = read_events(&path);
    if events.is_empty() {
        return None;
    }
    // Nudge once per batch, then forget it, so a turn never loops.
    let _ = fs::remove_file(&path);
    let mut text = String::from(
        "Green Chains: this turn ran tracked work and no Green Chains thread or bead was written:",
    );
    for e in events.iter().take(MAX_UNRECORDED_SHOWN) {
        text.push_str(&format!("\n- {}", e.describe()));
    }
    text.push_str(
        "\nRecording it means add_bead or update_bead on the matching thread, or open_thread for a new \
         task. If none of it belongs to a tracked task, one line saying so is enough.",
    );
    Some(context("Stop", text))
}

fn session_end(input: &Value, env: &HookEnv) {
    let path = env.session_file(str_field(input, "session_id"));
    let events = read_events(&path);
    if append_events(&env.unrecorded_file(), &events).is_ok() {
        let _ = fs::remove_file(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_commands() {
        assert_eq!(classify("git commit -m 'fix'"), vec!["commit"]);
        assert_eq!(
            classify("git add . && git commit -m \"a && b\" && git push -u origin x"),
            vec!["commit", "push"]
        );
        assert_eq!(classify("git -C /repo push"), vec!["push"]);
        assert_eq!(classify("FOO=1 git push --dry-run"), Vec::<&str>::new());
        assert_eq!(classify("git status; git log"), Vec::<&str>::new());
        assert_eq!(classify("gh pr create --fill"), vec!["pr_create"]);
        assert_eq!(classify("gh pr merge 12 --squash"), vec!["pr_merge"]);
        assert_eq!(classify("gh pr view 12"), Vec::<&str>::new());
        assert_eq!(classify("glab mr create -f"), vec!["mr_create"]);
        assert_eq!(classify("glab mr merge 7"), vec!["mr_merge"]);
        assert_eq!(
            classify("cd live/prod && terragrunt run --all apply"),
            vec!["apply"]
        );
        assert_eq!(classify("terraform plan"), Vec::<&str>::new());
        assert_eq!(classify("terraform apply -help"), Vec::<&str>::new());
        assert_eq!(
            classify("/opt/homebrew/bin/terraform apply tfplan"),
            vec!["apply"]
        );
        assert_eq!(classify("helm upgrade --install x ./chart"), vec!["deploy"]);
        assert_eq!(
            classify("kubectl apply -f a.yaml --dry-run=client"),
            Vec::<&str>::new()
        );
        assert_eq!(classify("echo 'git push'"), Vec::<&str>::new());
        assert_eq!(classify("grep -r 'git commit' ."), Vec::<&str>::new());
    }

    #[test]
    fn finds_urls() {
        let text =
            "Created https://github.com/a/b/pull/3.\nsee (https://x.slack.com/archives/C1/p2)";
        assert_eq!(
            find_urls(text),
            vec![
                "https://github.com/a/b/pull/3".to_string(),
                "https://x.slack.com/archives/C1/p2".to_string()
            ]
        );
        assert!(is_task_url("https://app.wiz.io/issues#~(issue~'1)"));
        assert!(is_review_url("https://github.com/a/b/pull/3/files"));
        assert!(is_review_url("https://gitlab.com/g/p/-/merge_requests/12"));
        assert!(!is_review_url("https://github.com/a/b/pull/new/feat"));
        assert!(!is_task_url("https://docs.rs/serde"));
    }
}
