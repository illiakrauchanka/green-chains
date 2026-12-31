# Data model

This is the first version of the Green Chains data model. It lives in SQLite and is written so that a small Rust server (sqlx or rusqlite) can own the database later, with an MCP server and a browser UI on top.

The schema is in [`migrations/0001_init.sql`](../migrations/0001_init.sql). Starter task types are in [`migrations/0002_seed_thread_types.sql`](../migrations/0002_seed_thread_types.sql), the open thread limit is in [`migrations/0003_open_thread_limit.sql`](../migrations/0003_open_thread_limit.sql), the incident type is in [`migrations/0004_incident_type.sql`](../migrations/0004_incident_type.sql), and the work schedule is in [`migrations/0005_work_schedule.sql`](../migrations/0005_work_schedule.sql).

## Vocabulary

* **Thread**: one work task, such as "bump EKS to 1.31" or "fix the Wiz finding on the public bucket".
* **Bead**: one stage of a thread, such as "open PR", "peer approval" or "apply to prod". Beads sit on the thread in order.
* **Head**: the current open bead of a thread. It shows where the task stopped and who it waits on.
* **Ref**: a link to something outside Green Chains, such as a ticket, a Slack thread, a Wiz finding, a CVE or a PR.
* **Branch**: a new thread that started from a bead of another thread.

## Entities

### thread_types and stage_templates

Different kinds of task go through different stages. A thread type names a kind of task, and its stage templates list the stages it usually has, in order.

| Column | Meaning |
| --- | --- |
| `thread_types.key` | Stable name used by code and by Claude, for example `change` |
| `stage_templates.position` | Order of the stage inside the type, starting at 1 |
| `stage_templates.key` | Stable stage name, for example `mgmt_approval` |

Templates are suggestions, not rules. A thread can have no type at all, and a bead can be a stage that no template lists. The seed migration adds three types to start with: `change`, `security` and `ask`. [`migrations/0004_incident_type.sql`](../migrations/0004_incident_type.sql) adds `incident`, with the stages triage, find the cause, mitigate, permanent fix and postmortem.

### threads

| Column | Meaning |
| --- | --- |
| `title` | Short name of the task |
| `thread_type_id` | Optional kind of task |
| `parent_bead_id` | Set when this thread branched off a bead of another thread |
| `source` | Where the task came from: `slack`, `ticket`, `ciso`, `wiz`, `cve`, `self` or `other` |
| `status` | `open`, `done` or `dropped` |
| `description` | Free text |
| `created_at`, `updated_at`, `closed_at` | Timestamps. `closed_at` is set exactly when the thread is not open |

The link to the original Slack DM, ticket or finding is stored as a ref on the thread.

### beads

| Column | Meaning |
| --- | --- |
| `thread_id` | The thread this bead belongs to |
| `position` | Order on the thread, starting at 1, unique per thread |
| `stage_template_id` | Optional template this bead was created from |
| `title` | Stage name, copied from the template or typed freely |
| `status` | `active`, `waiting`, `done` or `skipped` |
| `started_at`, `ended_at` | When the stage started and ended. `ended_at` is empty exactly while the bead is open |
| `notes` | Free text |
| `created_by` | `user` or `claude`, so automatic beads can be told apart |

States of a bead:

* `active`: work on this stage is in progress.
* `waiting`: the stage is blocked on someone else, such as a reviewer or a manager. The people it waits on are in `bead_people` with the role `waiting_on`.
* `done`: the stage finished.
* `skipped`: the stage turned out not to be needed.

`active` and `waiting` are the open states. A thread has at most one open bead at a time, so its head is always well defined. Moving a thread forward means closing the head and opening the next bead, in one transaction.

### people and bead_people

People are the reviewers, approvers, managers and requesters that show up on beads. Each person can carry a Slack user id, a GitHub login and an email, so Claude can match them from whatever it is reading.

`bead_people` says who took part in a bead and how. Roles are `owner`, `reviewer`, `approver`, `waiting_on`, `requester` and `involved`. The same person can have more than one role on one bead.

People sit on beads, not on threads. Everyone involved in a thread is the union of its beads.

### resolution

`threads.resolution` (migration 0007) says how a closed thread ended, in one short line, for example "Resolved by product team without me". `finish_thread` requires it and also writes it as the last note of the bead that gets closed. Reopening a thread clears it. Resolutions and PR summaries are capped at 120 characters and a single bead note at 200, so they stay readable at a glance.

### category and area

`threads.category` (migration 0010) says what kind of work a thread was: `toil` is routine upkeep that keeps things running (change a config, grant access, bump a version on request), `improvement` is a lasting change that makes a system better (automation, reliability, security hardening, cost). Empty means not categorized yet, which is where every thread from before the migration starts. `threads.area` is the system it touched, free text normalized to lower case with dashes for spaces and at most two levels split by a slash, for example `kubernetes/argocd`, `security`, `aws/iam` or a repository name. The Dashboard and `improvements_report` count threads finished as done in a period and group them by the part before the slash. Dropped threads never count as work done.

### due_at

`threads.due_at` (migration 0008) is the optional deadline of the whole thread, UTC. A plain date like `2027-01-05` is stored as the end of that working day in the work schedule's time zone. Claude sets it only from a concrete date the user or the source gave, and asks for the exact day when it hears something vague like "next week". Answers carry `due` (the deadline in the work time zone) and `overdue`.

### refs

A ref is an external link with a `kind` (`ticket`, `slack`, `wiz`, `cve`, `pr`, `mr`, `doc` or `other`), a `url`, an optional `label` and an optional `summary`. The summary is one short plain sentence on what a PR or MR changes, for example "Bumps the EKS cluster from 1.30 to 1.31" (migration 0006). Nobody reads long MR descriptions, so the review request that the desktop app copies for a reviewer carries this sentence. Sending a link that the same thread or bead already has fills in its label or summary instead of adding a second copy.

A ref belongs to either a thread or a bead, never both:

* On a thread, it says where the task came from.
* On a bead, it is the evidence for that stage, such as the PR that was opened or the Slack thread where approval was asked.

Refs are indexed by `(kind, url)`, so before Claude creates a thread it can check whether a Slack thread or Wiz finding already has one.

### thread_links

Graph edges between threads, beyond branching. `kind` is `blocks`, `related` or `duplicates`. A link from a thread to itself is rejected. `blocks` reads as "from blocks to".

### my_pr_sources and my_prs

A snapshot of open PRs and MRs for the desktop app's My PRs and NYA tabs, one source row per host (with the login the token belongs to, when it was last fetched and the last error) and one row per open PR or MR. The app replaces a host's rows of one kind on every fetch, so there is no history here. Reviewers and approvers are JSON arrays of names; `review_state` is `changes_requested`, `waiting`, `approved` or `none`; `ci` is `success`, `failure`, `pending` or null. `kind` says which list a row belongs to: `mine` (the user's own, My PRs tab) or `review` (other people's where the user is asked to review, NYA tab); more kinds can be added later without a schema change, and `author` is who opened the PR. The daily fetch hour is `settings.my_prs_poll_hour` (default 11, local clock).

## The graph

There are two kinds of edge:

1. **Branch**: `threads.parent_bead_id` points at the bead the new thread grew out of. Example: while waiting on approval for an EKS upgrade, a reviewer asks for an IAM fix first. The IAM fix becomes its own thread, branched off the approval bead.
2. **Link**: a row in `thread_links` between any two threads.

Branches always start a new thread, so a thread itself stays a simple line of beads. The application should refuse a branch whose parent bead belongs to the same thread or to one of its own descendants.

## Open thread limit

At most seven threads can be open at the same time. This is a work in progress limit: when all seven slots are taken, the way to start something new is to finish a thread (approvals in, pushed, merged) or drop one, and let the new thread take its place.

The limit is stored in the `settings` table under `max_open_threads`, and two triggers from [`migrations/0003_open_thread_limit.sql`](../migrations/0003_open_thread_limit.sql) enforce it:

* Inserting a new open thread fails when the limit is reached.
* Reopening a `done` or `dropped` thread fails the same way.

Both fail with the message `open thread limit reached: finish or drop a thread first`, which the server and the MCP tools can pass straight back, so Claude knows to ask which thread to close.

Closing a thread and opening its replacement in one transaction works, because the check counts open threads at the moment of each statement.

To change the limit, update the row, for example `UPDATE settings SET value = '10' WHERE key = 'max_open_threads'`. Deleting the row turns the limit off. Lowering the limit below the current number of open threads keeps those threads and only blocks new ones until enough are closed.

## Working hours

Time on a bead counts only inside a work schedule, the way an SLA in Jira does. A bead that waits from Friday 17:00 to Monday 10:00 has waited two working hours, not 65 hours, because the night, the weekend and the time before the working day drop out.

The schedule lives in the `settings` table, seeded by [`migrations/0005_work_schedule.sql`](../migrations/0005_work_schedule.sql):

| Key | Default | Meaning |
| --- | --- | --- |
| `work_schedule_enabled` | `1` | `0` turns working hours off, and every duration is wall clock time |
| `work_time_zone` | `America/Argentina/Buenos_Aires` | IANA time zone the working day is read in |
| `work_days` | `mon,tue,wed,thu,fri` | Working days |
| `work_start`, `work_end` | `09:00`, `18:00` | Start and end of the working day, local time. A day that ends after midnight is not supported |

Timestamps stay as they are, in UTC; only the reported durations change. The server reports both: `waited`, `duration` and `age` in working time, and `waited_wall`, `duration_wall` and `age_wall` in wall clock time, plus `time_basis`, a line that says how the times were counted. Working time reads in hours (`27h 30m`), because a "day" of working time would be ambiguous. Open threads are sorted by working time waited.

Change the schedule with the `set_work_schedule` tool, for example to `10:00` to `19:00`, or by hand with `UPDATE settings SET value = '10:00' WHERE key = 'work_start'`. A broken value in the table falls back to the default schedule rather than failing every read. Holidays and days off are not in the schedule yet.

## The thread_heads view

`thread_heads` lists every open thread with its head bead and `hours_open`, the time since that bead started. This is what the UI shows first and what stale bead reminders read. An open thread with no open bead shows up with empty bead columns, which usually means its next bead still needs to be created.

Time spent per stage, for later analytics, comes straight from `ended_at` minus `started_at` on closed beads, grouped by `stage_template_id` or by thread type.

## Deletes

* Deleting a thread deletes its beads, refs and links.
* Deleting a bead deletes its refs and people rows. Threads that branched off it keep existing, with `parent_bead_id` set to empty.
* A person who appears on any bead cannot be deleted. Merge or rename instead, so history stays intact.
* Deleting a template or a type leaves beads and threads in place, with the reference cleared. Beads keep their own `title`, so history does not change.

## Conventions

* All tables are `STRICT`, which needs SQLite 3.37 or newer. The SQLite bundled with sqlx and rusqlite is newer than that.
* Timestamps are `TEXT` in UTC, RFC 3339 with milliseconds, for example `2026-12-30T23:15:00.000Z`. They sort correctly as text, are readable in the `sqlite3` shell, and work with `julianday()` for durations. Both `chrono` and `time` read and write them.
* Enums are `TEXT` columns with `CHECK` constraints. Adding a value later means a new migration that rebuilds the table, which is the usual SQLite way.
* Foreign keys need `PRAGMA foreign_keys = ON` on every connection. sqlx turns it on by default. With rusqlite, run the pragma right after opening.
* `updated_at` is set by the application, not by triggers, to keep the schema simple.
* The server applies the files in `migrations/` in order and records how many it applied in `PRAGMA user_version`, so a new migration only needs a new numbered file and a line in `src/store.rs`.

## Not in this version

These are left for later, once the server exists and real use shows what is needed:

* An event log of every state change, for a full audit trail.
* Reminder settings per bead, such as a due time or a snooze.
* Holidays and days off in the work schedule.
* Tags or projects for grouping threads.
* Full text search over titles and notes (SQLite FTS5).
