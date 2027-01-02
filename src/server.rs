//! The MCP layer: tool definitions over [`Store`].

use std::sync::{Arc, Mutex};

use rmcp::{
    ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::store::{
    self, BeadUpdate, NewBead, NewThread, PersonInput, RefInput, ScheduleUpdate, Store,
};

const INSTRUCTIONS: &str = "\
Green Chains tracks work tasks that stall while they wait on other people. \
A thread is one task, its beads are the stages in order, and the open bead \
(the head) shows where the task stopped and who it waits on.

When to write:
* A new task arrives (a Slack ask, a ticket, a Wiz finding, a CISO request): \
call find_thread_by_ref with its link first, then open_thread with the link as a ref.
* The task moves to the next stage (PR opened, approval asked, merged, applied): \
add_bead, which closes the current bead as done and starts the next one.
* The task is blocked on someone: update_bead with status waiting and waiting_on.
* A deadline belongs to the whole thread (due on open_thread, or set_deadline). \
When opening a thread with no known deadline, ask the user once by what date it is \
needed. If the answer is vague (\"next week\"), ask for the exact day. If there is \
no deadline, leave it empty. Never guess a date.
* Every thread gets a category and an area (open_thread, or set_category later). \
Category: toil is routine upkeep that keeps things running (change a config, grant \
access, bump a version on request, answer an ask); improvement is a lasting change that \
makes a system better (automation, reliability, security hardening, cost, speed). If it \
is not clear which, ask the user once. Area: the system it touched, lower case, at most \
two levels, for example kubernetes/argocd, security, aws/iam or a repository name. Call \
list_areas first and reuse a name that fits. improvements_report feeds the Dashboard.
* daily_report lists what was done each day (the app's Report tab). It only shows \
beads closed as done, so close a bead when its stage is really done (merged, applied, \
in production), not earlier.
* When a task has a Slack thread (the ask came from Slack, or the discussion is there), \
attach it with set_slack_thread, or as a slack ref on open_thread.
* The task is finished or no longer needed: finish_thread with done or dropped \
and a resolution, one short sentence on how it ended.
* The user talks about a thread that already exists, open or closed: find it \
(search_threads, find_thread_by_ref) and change that thread. To add or fix the \
resolution of a closed thread use set_resolution. Never open a new thread to \
record something about an existing one.

Keep every text you write short, like a thesis: one line, under about 10 \
words, no lists, no filler. This holds for resolutions, PR summaries and \
notes. Example: \"Resolved by product team without me\". Long text is refused.

Durations (waited, duration, age) count working hours only, from the work \
schedule (get_work_schedule, set_work_schedule); the *_wall fields are wall \
clock time. Call them working time when you report them.

At most a few threads can be open at once (see list_open_threads). When the \
limit is hit, show the user the open threads and ask which one to finish or drop. \
Do not drop a thread on your own.";

#[derive(Clone)]
pub struct GreenChains {
    store: Arc<Mutex<Store>>,
    tool_router: ToolRouter<Self>,
}

// ---------------------------------------------------------------------------
// Tool arguments

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RefArg {
    /// One of: ticket, slack, wiz, cve, pr, mr, doc, other.
    pub kind: String,
    /// Link to the ticket, Slack thread, Wiz finding, PR and so on.
    pub url: String,
    /// Optional short label, for example "INFRA-123".
    #[serde(default)]
    pub label: Option<String>,
    /// For a pr or mr link: what the change does, as a thesis. One short
    /// line, under about 10 words, at most 120 characters, no list, for
    /// example "Bumps EKS from 1.30 to 1.31". Write it from the diff or the
    /// commit message. It goes into the review
    /// request the desktop app copies for the reviewer. Sending the same
    /// url again on the same thread or bead fills it in.
    #[serde(default)]
    pub summary: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PersonArg {
    /// Display name, GitHub login, Slack user id or email. Unknown names are added.
    pub name: String,
    /// One of: owner, reviewer, approver, waiting_on, requester, involved.
    /// Defaults to waiting_on on a waiting bead and involved otherwise.
    #[serde(default)]
    pub role: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BeadArg {
    /// Stage name, for example "Peer approval". Optional on a typed thread:
    /// without it the next stage template of the type is used.
    #[serde(default)]
    pub title: Option<String>,
    /// Stage template key of the thread type, for example "mgmt_approval".
    #[serde(default)]
    pub stage_key: Option<String>,
    /// active (work in progress, the default) or waiting (blocked on someone).
    #[serde(default)]
    pub status: Option<String>,
    /// Optional note, as a thesis: one short line, at most 200 characters.
    #[serde(default)]
    pub notes: Option<String>,
    /// People involved in this stage, for example the reviewer it waits on.
    #[serde(default)]
    pub people: Vec<PersonArg>,
    /// Evidence for this stage, for example the PR that was opened.
    #[serde(default)]
    pub refs: Vec<RefArg>,
    /// When the stage started, RFC 3339. Defaults to now.
    #[serde(default)]
    pub started_at: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenThreadArgs {
    /// Short name of the task, for example "Bump EKS to 1.31".
    pub title: String,
    /// Thread type key: change, security, ask or incident (see list_thread_types). Optional.
    #[serde(default, rename = "type")]
    pub thread_type: Option<String>,
    /// Where the task came from: slack, ticket, ciso, wiz, cve, self or other.
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Links to where the task came from.
    #[serde(default)]
    pub refs: Vec<RefArg>,
    /// The first stage. Without it a typed thread starts at its first stage
    /// template, and an untyped thread starts with no bead.
    #[serde(default)]
    pub first_bead: Option<BeadArg>,
    /// Set when this task branched off a bead of another thread.
    #[serde(default)]
    pub parent_bead_id: Option<i64>,
    /// user or claude (the default). Marks who recorded it.
    #[serde(default)]
    pub created_by: Option<String>,
    /// Deadline for the whole thread: a date like 2027-01-05 (end of that
    /// working day) or an RFC 3339 time. Only a concrete date the user or
    /// the source gave; never guess one.
    #[serde(default)]
    pub due: Option<String>,
    /// toil (routine upkeep: change a config, grant access, bump on request)
    /// or improvement (a lasting change that makes a system better).
    #[serde(default)]
    pub category: Option<String>,
    /// The system the task touches, lower case, at most two levels, for
    /// example "kubernetes/argocd", "security", "aws/iam" or a repository
    /// name. Reuse a name from list_areas when one fits.
    #[serde(default)]
    pub area: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetCategoryArgs {
    pub thread_id: i64,
    /// toil or improvement. Leave out to keep it; empty string clears it.
    #[serde(default)]
    pub category: Option<String>,
    /// For example "kubernetes/argocd" or "security". Leave out to keep it;
    /// empty string clears it.
    #[serde(default)]
    pub area: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SlackThreadArgs {
    pub thread_id: i64,
    /// The Slack thread link (Copy link on the message). Leave out or empty
    /// to remove it.
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DashboardArgs {
    /// Only threads finished in the last this many days, for example 14 or
    /// 30. Leave out for all time.
    #[serde(default)]
    pub days: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetDeadlineArgs {
    pub thread_id: i64,
    /// A date like 2027-01-05 (end of that working day) or an RFC 3339
    /// time. Leave out or empty to clear the deadline.
    #[serde(default)]
    pub due: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddBeadArgs {
    pub thread_id: i64,
    #[serde(flatten)]
    pub bead: BeadArg,
    /// Close the current open bead as done first (default true). With false,
    /// adding fails while the thread still has an open bead.
    #[serde(default)]
    pub close_current: Option<bool>,
    /// Note to add to the bead that gets closed: one short line, at most 200 characters.
    #[serde(default)]
    pub close_note: Option<String>,
    /// user or claude (the default).
    #[serde(default)]
    pub created_by: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CloseBeadArgs {
    pub thread_id: i64,
    /// done (the default) or skipped.
    #[serde(default)]
    pub status: Option<String>,
    /// Note to add to the bead: one short line, at most 200 characters.
    #[serde(default)]
    pub note: Option<String>,
    /// When the stage ended, RFC 3339. Defaults to now.
    #[serde(default)]
    pub ended_at: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateBeadArgs {
    pub thread_id: i64,
    /// active or waiting.
    #[serde(default)]
    pub status: Option<String>,
    /// Note to append to the open bead: one short line, at most 200 characters.
    #[serde(default)]
    pub note: Option<String>,
    /// Names of people the bead now waits on (role waiting_on).
    #[serde(default)]
    pub waiting_on: Vec<String>,
    /// Other people to attach, with a role.
    #[serde(default)]
    pub people: Vec<PersonArg>,
    #[serde(default)]
    pub refs: Vec<RefArg>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FinishThreadArgs {
    pub thread_id: i64,
    /// done (the task is finished) or dropped (no longer needed).
    pub status: String,
    /// Required: how the thread ended, as a thesis. One short line, under
    /// about 10 words, at most 120 characters, no list, no filler, from what
    /// the user said. For example "Resolved by product team without me" or
    /// "Merged and applied in prod".
    #[serde(alias = "note")]
    pub resolution: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ThreadIdArgs {
    pub thread_id: i64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RepoArgs {
    /// The repo: a web link (https://github.com/org/repo,
    /// https://gitlab.example.com/group/project) or owner/name for github.com.
    pub repo: String,
    /// github or gitlab. Needed only for a self hosted GitLab whose address
    /// does not say gitlab, or a bare group/project on gitlab.com.
    #[serde(default)]
    pub host: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RepoFeedArgs {
    /// How many of the latest merges and pushes to return, 30 by default.
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PollMinutesArgs {
    /// Minutes between polls of each watched repo, 5 to 1440.
    pub minutes: i64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchThreadsArgs {
    /// A few words of the title, any case.
    pub query: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetResolutionArgs {
    pub thread_id: i64,
    /// How the thread ended, as a thesis: one short line, at most 120
    /// characters, for example "Resolved by product team without me".
    pub resolution: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteThreadArgs {
    pub thread_id: i64,
    /// The thread's exact title, as a check that the id is the right one.
    pub confirm_title: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FindByRefArgs {
    /// The exact link, for example a Slack thread or Wiz finding URL.
    pub url: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WaitStatsArgs {
    /// Only count waits in the last this many days, for example 7 or 30.
    /// Leave out for all time.
    #[serde(default)]
    pub days: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetScheduleArgs {
    /// false counts plain wall clock time everywhere; true counts working hours.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// IANA time zone, for example America/Argentina/Buenos_Aires or Europe/Minsk.
    #[serde(default)]
    pub time_zone: Option<String>,
    /// Working days, for example "mon-fri" or "mon,tue,wed,thu".
    #[serde(default)]
    pub days: Option<String>,
    /// Start of the working day, 24 hour HH:MM, for example "09:00".
    #[serde(default)]
    pub start: Option<String>,
    /// End of the working day, 24 hour HH:MM, for example "18:00".
    #[serde(default)]
    pub end: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DailyReportArgs {
    /// Last day of the report, YYYY-MM-DD in the work time zone. Default today.
    #[serde(default)]
    pub date: Option<String>,
    /// How many days to cover, ending with date. Default 1, at most 366.
    #[serde(default)]
    pub days: Option<u32>,
}

// ---------------------------------------------------------------------------
// Conversions

fn refs(v: Vec<RefArg>) -> Vec<RefInput> {
    v.into_iter()
        .map(|r| RefInput {
            kind: r.kind,
            url: r.url,
            label: r.label,
            summary: r.summary,
        })
        .collect()
}

fn people(v: Vec<PersonArg>) -> Vec<PersonInput> {
    v.into_iter()
        .map(|p| PersonInput {
            name: p.name,
            role: p.role,
        })
        .collect()
}

fn bead(b: BeadArg, created_by: Option<String>) -> NewBead {
    NewBead {
        title: b.title,
        stage_key: b.stage_key,
        status: b.status,
        notes: b.notes,
        people: people(b.people),
        refs: refs(b.refs),
        started_at: b.started_at,
        created_by,
    }
}

fn json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string_pretty(value).map_err(|e| e.to_string())
}

fn err(e: anyhow::Error) -> String {
    // LimitReached already reads as a full message; for the rest include
    // the chain so constraint failures are understandable.
    if e.downcast_ref::<store::LimitReached>().is_some() {
        e.to_string()
    } else {
        format!("{e:#}")
    }
}

// ---------------------------------------------------------------------------
// Tools

#[tool_router]
impl GreenChains {
    pub fn new(store: Store) -> Self {
        Self {
            store: Arc::new(Mutex::new(store)),
            tool_router: Self::tool_router(),
        }
    }

    fn with_store<T: Serialize>(
        &self,
        f: impl FnOnce(&mut Store) -> anyhow::Result<T>,
    ) -> Result<String, String> {
        let mut guard = self
            .store
            .lock()
            .map_err(|_| "database lock poisoned".to_string())?;
        let value = f(&mut guard).map_err(err)?;
        json(&value)
    }

    #[tool(
        description = "Open a new thread (one work task). Fails with the list of open threads \
        when the open thread limit is reached. Check find_thread_by_ref first when the task has a link."
    )]
    async fn open_thread(
        &self,
        Parameters(a): Parameters<OpenThreadArgs>,
    ) -> Result<String, String> {
        let created_by = a.created_by.clone();
        let input = NewThread {
            title: a.title,
            thread_type: a.thread_type,
            source: a.source,
            description: a.description,
            parent_bead_id: a.parent_bead_id,
            refs: refs(a.refs),
            first_bead: a.first_bead.map(|b| bead(b, created_by.clone())),
            created_by,
            due: a.due,
            category: a.category,
            area: a.area,
        };
        self.with_store(|s| s.open_thread(input))
    }

    #[tool(
        description = "Add the next bead (stage) to an open thread. By default the current \
        open bead is closed as done first, so the thread moves forward one stage."
    )]
    async fn add_bead(&self, Parameters(a): Parameters<AddBeadArgs>) -> Result<String, String> {
        let new = bead(a.bead, a.created_by);
        let close_current = a.close_current.unwrap_or(true);
        self.with_store(|s| s.add_bead(a.thread_id, new, close_current, a.close_note.as_deref()))
    }

    #[tool(
        description = "Close the open bead of a thread as done or skipped, with its end time \
        and an optional note. The thread stays open until finish_thread."
    )]
    async fn close_bead(&self, Parameters(a): Parameters<CloseBeadArgs>) -> Result<String, String> {
        let status = a.status.unwrap_or_else(|| "done".into());
        self.with_store(|s| {
            s.close_bead(
                a.thread_id,
                &status,
                a.note.as_deref(),
                a.ended_at.as_deref(),
            )
        })
    }

    #[tool(
        description = "Change the open bead of a thread: mark it waiting on someone (or active \
        again), append a note, attach people or refs."
    )]
    async fn update_bead(
        &self,
        Parameters(a): Parameters<UpdateBeadArgs>,
    ) -> Result<String, String> {
        let mut ppl = people(a.people);
        ppl.extend(a.waiting_on.into_iter().map(|name| PersonInput {
            name,
            role: Some("waiting_on".into()),
        }));
        let update = BeadUpdate {
            status: a.status,
            note: a.note,
            people: ppl,
            refs: refs(a.refs),
        };
        self.with_store(|s| s.update_bead(a.thread_id, update))
    }

    #[tool(
        description = "Complete (done) or cancel (dropped) a thread. Its open bead is closed \
        first: done when the thread is done, skipped when it is dropped. Frees a slot under the limit."
    )]
    async fn finish_thread(
        &self,
        Parameters(a): Parameters<FinishThreadArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.finish_thread(a.thread_id, &a.status, &a.resolution))
    }

    #[tool(description = "Reopen a done or dropped thread. Subject to the open thread limit.")]
    async fn reopen_thread(
        &self,
        Parameters(a): Parameters<ThreadIdArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.reopen_thread(a.thread_id))
    }

    #[tool(
        description = "List open threads with their current bead, who it waits on and how long \
        it has waited, longest waiting first, plus the open thread limit and free slots."
    )]
    async fn list_open_threads(&self) -> Result<String, String> {
        self.with_store(|s| s.list_open())
    }

    #[tool(
        description = "Show one thread with all its beads, durations, people, refs, the thread \
        it branched from, its branches and the stages its type usually has next."
    )]
    async fn show_thread(&self, Parameters(a): Parameters<ThreadIdArgs>) -> Result<String, String> {
        self.with_store(|s| s.show_thread(a.thread_id))
    }

    #[tool(
        description = "Find threads (open or closed) that already carry a link, to avoid \
        opening a duplicate thread for the same Slack ask, ticket or finding."
    )]
    async fn find_thread_by_ref(
        &self,
        Parameters(a): Parameters<FindByRefArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.find_by_ref(&a.url))
    }

    #[tool(
        description = "Watch a GitHub or GitLab repo in the repo feed: the desktop app polls \
        it for merged PRs or MRs and direct pushes to the default branch, and flags \
        self merges. Use when the user names repos to follow."
    )]
    async fn watch_repo(&self, Parameters(a): Parameters<RepoArgs>) -> Result<String, String> {
        self.with_store(|s| s.watch_repo(&a.repo, a.host.as_deref()))
    }

    #[tool(description = "Stop watching a repo in the repo feed and forget what was seen there.")]
    async fn unwatch_repo(&self, Parameters(a): Parameters<RepoArgs>) -> Result<String, String> {
        self.with_store(|s| s.unwatch_repo(&a.repo, a.host.as_deref()))
    }

    #[tool(
        description = "The repo feed: watched repos with their last poll and error, and the \
        latest merges and direct pushes, oldest first, with author, who merged and a \
        self_merged flag. The desktop app fills it while it runs. Use for \"what got \
        merged overnight\"."
    )]
    async fn repo_feed(&self, Parameters(a): Parameters<RepoFeedArgs>) -> Result<String, String> {
        self.with_store(|s| s.repo_feed(a.limit.unwrap_or(30).clamp(1, 200)))
    }

    #[tool(description = "Change how often the desktop app polls watched repos, in minutes.")]
    async fn set_repo_poll_minutes(
        &self,
        Parameters(a): Parameters<PollMinutesArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.set_poll_minutes(a.minutes))
    }

    #[tool(
        description = "Find threads, open or closed, whose title contains a few words. Use it \
        before changing a thread the user names, so you update that thread instead of opening \
        a new one."
    )]
    async fn search_threads(
        &self,
        Parameters(a): Parameters<SearchThreadsArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.search_threads(&a.query))
    }

    #[tool(
        description = "Set, change or clear the deadline of an open thread. A deadline \
        belongs to the whole thread. Use a concrete date the user gave; if they said \
        something vague like \"next week\", ask for the exact day first."
    )]
    async fn set_deadline(
        &self,
        Parameters(a): Parameters<SetDeadlineArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.set_deadline(a.thread_id, a.due.as_deref()))
    }

    #[tool(
        description = "Set or change the resolution of a thread that is already closed (done \
        or dropped). To add a resolution to an existing thread, always use this on that \
        thread; never open a new thread for it."
    )]
    async fn set_resolution(
        &self,
        Parameters(a): Parameters<SetResolutionArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.set_resolution(a.thread_id, &a.resolution))
    }

    #[tool(
        description = "Delete a thread with all its beads, refs and links. This cannot be \
        undone. Only call it when the user asked to delete that thread, for example a \
        duplicate, and you have shown them which one (title, status, how long it took) and \
        they agreed. Pass the exact title as confirm_title."
    )]
    async fn delete_thread(
        &self,
        Parameters(a): Parameters<DeleteThreadArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.delete_thread(a.thread_id, &a.confirm_title))
    }

    #[tool(
        description = "Show the work schedule: time zone, working days and hours. Durations \
        such as waited, duration and age count only time inside it; the *_wall fields give \
        plain wall clock time."
    )]
    async fn get_work_schedule(&self) -> Result<String, String> {
        self.with_store(|s| s.work_schedule())
    }

    #[tool(
        description = "Who the user's beads wait on, over open and closed threads: per person \
        the number of waits, open waits now, total, average and longest wait in working time \
        (plus wall time), and every bead that waited on them. Sorted by total wait, most first. \
        Use for \"who am I waiting on most\" or \"who is slowest to review\"."
    )]
    async fn people_wait_stats(
        &self,
        Parameters(a): Parameters<WaitStatsArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.wait_stats(a.days))
    }

    #[tool(
        description = "Change the work schedule. Only the fields given change. Use when the \
        user says when they work, for example \"I work 10 to 19\" or a new time zone."
    )]
    async fn set_work_schedule(
        &self,
        Parameters(a): Parameters<SetScheduleArgs>,
    ) -> Result<String, String> {
        let update = ScheduleUpdate {
            enabled: a.enabled,
            time_zone: a.time_zone,
            days: a.days,
            start: a.start,
            end: a.end,
        };
        self.with_store(|s| s.set_work_schedule(update))
    }

    #[tool(
        description = "Set or change what kind of work a thread is (category: toil or \
        improvement) and which system it touched (area, for example kubernetes/argocd), on an \
        open or closed thread. Fields left out stay as they are; an empty string clears one."
    )]
    async fn set_category(
        &self,
        Parameters(a): Parameters<SetCategoryArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.set_category(a.thread_id, a.category.as_deref(), a.area.as_deref()))
    }

    #[tool(
        description = "Attach, replace or remove the Slack thread of a thread (open or \
        closed). Use it when the task lives in a Slack thread, for example the ask came from \
        Slack or the discussion moved there. The app shows it as a Slack button on the chain."
    )]
    async fn set_slack_thread(
        &self,
        Parameters(a): Parameters<SlackThreadArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.set_slack_thread(a.thread_id, a.url.as_deref()))
    }

    #[tool(
        description = "Areas (systems) already used on threads, most used first. Check it \
        before setting an area, and reuse an existing name when it fits."
    )]
    async fn list_areas(&self) -> Result<String, String> {
        self.with_store(|s| s.areas())
    }

    #[tool(
        description = "What got done in a period: threads finished as done, split into \
        improvements and toil, grouped by area, with weekly counts, the list of improvements \
        and what is still in progress. Use for \"what did I improve this month\" or a \
        report for a review. Optional days, for example 14 or 30."
    )]
    async fn improvements_report(
        &self,
        Parameters(a): Parameters<DashboardArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.dashboard(a.days))
    }

    #[tool(
        description = "What the user actually got done, day by day: beads closed as done, \
        threads finished as done, and the user's own merges and direct pushes in watched \
        repos. Open work, dropped threads, skipped beads and beads that only waited on \
        someone else are left out. Days are in the work time zone, newest first; days with \
        nothing done are skipped. date is the last day (YYYY-MM-DD, default today), days how \
        many days back to cover (default 1). The text field is ready to paste, for example \
        into a daily standup. Use for \"what did I do today\" or \"daily report\"."
    )]
    async fn daily_report(
        &self,
        Parameters(a): Parameters<DailyReportArgs>,
    ) -> Result<String, String> {
        self.with_store(|s| s.done_report(a.date.as_deref(), a.days))
    }

    #[tool(description = "List thread types and the stages each type usually goes through.")]
    async fn list_thread_types(&self) -> Result<String, String> {
        self.with_store(|s| s.thread_types())
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for GreenChains {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("green-chains", env!("CARGO_PKG_VERSION"))
                    .with_title("Green Chains")
                    .with_description(
                        "Tracker of work tasks that stall while they wait on other people",
                    ),
            )
            .with_instructions(INSTRUCTIONS)
    }
}
