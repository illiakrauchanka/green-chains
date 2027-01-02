---
name: green-chains
description: Track work tasks and incidents in Green Chains with the green-chains MCP tools. Use when a new task, review ask, security finding or incident starts, when work moves to its next stage (commit, push, PR or MR opened, approval asked, merged, applied), when a Green Chains hook reports activity, and when the user asks what is waiting on whom.
---

# Green Chains

Green Chains keeps a local record of work tasks that stall while they wait on other people. A **thread** is one task. Its **beads** are the stages in order, and the open bead (the head) shows where the task stopped and who it waits on. The data lives in a local SQLite file; nothing leaves the machine.

The user does most of their work through Claude and will not log stages by hand, so recording is Claude's job. Record as the work happens, in the same turn, without asking first. Keep each write short.

## Keep it short

Every text you write into Green Chains is a thesis: one line, under about 10 words, no list, no filler, no explanation of how you got there. That covers resolutions, PR summaries, notes and titles. The user reads these at a glance. Good: "Resolved by product team without me". Too long: "The ticket was resolved by the product team while I was not involved, so there is nothing more to do here." The server refuses a resolution or summary over 120 characters and a note over 200.

## Deadlines

A deadline belongs to the whole thread, not to a bead. Set it with `due` on `open_thread`, or later with `set_deadline`.

* When you open a thread and nobody named a date, ask the user once: "By what date is this needed?"
* If the answer or the source is vague ("next week", "soon"), ask for the exact day and store that date, for example `2027-01-05`. A plain date means the end of that working day.
* If the user says there is no deadline, leave it empty. Never guess a date.
* When a new date comes up later, update it with `set_deadline`.

## Category and area

Every thread gets a category and an area, so the Dashboard can show what the user really improved. Set both on `open_thread`, or later with `set_category`.

* **Category:** `improvement` for a lasting change that makes a system better (automation, reliability, security hardening, cost, speed, a new capability). `toil` for routine upkeep that keeps things running (change a config, grant access, bump a version on request, answer a Slack ask). If it is genuinely unclear, ask the user once.
* **Area:** the system it touched, lower case, at most two levels: `kubernetes/argocd`, `kubernetes/ingress`, `security`, `aws/iam`, `terraform`, or the repository name. Call `list_areas` first and reuse a name that fits instead of inventing a near duplicate.
* When the user asks to categorize older threads, go through them (`search_threads`, `show_thread`), propose category and area for each in one short list, and set them with `set_category` once they agree.
* When the task lives in a Slack thread (the ask came from Slack, or the discussion moved there), attach that link with `set_slack_thread`. The app shows it as a Slack button on the chain.
* For "what did I improve this month" or a review, use `improvements_report` with `days`.
* For "what did I do today", a daily report or a standup, use `daily_report` (optional `date` and `days`) and give its `text`. It only lists stages closed as done, so close a bead when the stage is really done (merged, applied, in production).

## Existing threads

When the user talks about a thread that already exists, open or closed, find it with `search_threads` (a few words of the title) or `find_thread_by_ref`, and change that thread. Never open a new thread to record something about an existing one.

* To add or fix the resolution of a closed thread: `set_resolution` on that thread.
* To remove a duplicate or a mistake: show the user which thread (title, status, how long it took), and only after they agree call `delete_thread` with its exact title as `confirm_title`.

## When to open a thread

Open a thread when a piece of work starts that could stall or take more than one sitting:

* an ask from Slack, a ticket, a CISO request, a Wiz finding or a CVE
* a change that will need a PR or MR, approvals and an apply
* an incident or alert, for example "a server went down in a region"
* a review or approval the user is waiting on from someone else

Before opening, call `find_thread_by_ref` with the task's link (Slack thread, ticket, Wiz finding, PR), so the same task is never tracked twice. If a thread already has the link, continue that thread.

Pick a type when one fits (`list_thread_types` shows them): `change`, `security`, `ask` or `incident`. A typed thread starts at the first stage of its type. Put every link you have into `refs`.

At most seven threads can be open. When `open_thread` fails on the limit, show the user the open threads it lists and ask which one to finish or drop. Never drop a thread on your own.

## Moving a thread on

* **Next stage:** `add_bead`. It closes the current bead as done and opens the next one in one call. Use the type's next stage when it fits, or give your own title.
* **Blocked on someone:** `update_bead` with `status: waiting` and `waiting_on` set to the person, for example the reviewer or approver.
* **New facts on the same stage:** `update_bead` with a `note` and any new `refs`, such as the PR link.
* **PR or MR links:** give every `pr` or `mr` ref a `summary`: what the change does, written from the diff or the commit message, for example "Bumps EKS from 1.30 to 1.31" or "Gives data team read access to Grafana prod". No ticket numbers, no jargon. It goes straight into the review request the user copies for the reviewer. To add a summary to a link that is already there, send the same url again with the summary.
* **Done or no longer needed:** `finish_thread` with `done` or `dropped` and a `resolution`, which is required: how it ended, from what the user said, for example "Resolved by product team without me" or "Merged and applied in prod".

A thread has **one open bead at a time**. Do not create beads for future stages. Write the planned next steps into the open bead's notes instead, for example "Next: get approval from Alex, then apply in prod".

Typical moments to write a bead:

| What happened | What to record |
| --- | --- |
| A PR or MR was opened | `add_bead` (or `update_bead` on an "Open PR" bead) with the PR link as a ref, then mark it waiting on the reviewers |
| An approval was asked for | `update_bead`, waiting on the approver |
| It was approved or merged | `add_bead` for the next stage |
| Terraform or Terragrunt was applied | `add_bead` or `update_bead` with what was applied and where |
| Someone went quiet or is away | `update_bead` with a note about who and since when |

## Incidents

For an incident, open an `incident` thread first, then investigate. As each finding comes in, add it to the open bead's notes with `update_bead`, so the chain holds the evidence:

* metrics and dashboards checked (Prometheus, Grafana) and what they showed
* log queries (Loki and others) and the lines that matter
* recent deploys and who made them
* recent Terraform or Terragrunt changes, with the commit or MR and its author
* the timeline: when it started, when it was mitigated

Move to the next stage (find the cause, mitigate, permanent fix, postmortem) with `add_bead` as the investigation moves on. Add links to dashboards, log queries, commits and MRs as refs with kind `doc`, `pr`, `mr` or `other`.

## Hooks

The plugin's hooks add short notes to the conversation:

* at session start: the open threads, and any activity from earlier sessions that was never recorded
* when a prompt contains a task link: whether a thread already has it
* after a commit, push, PR or MR, merge, apply or deploy: what ran, and which thread already carries the PR link
* at the end of a turn that ran such work without writing a bead: one reminder

Each note is a prompt to decide, not an order. If the work belongs to a thread, record it. If it starts a new task, open one. If it is unrelated (a scratch repo, a typo fix), no write is needed, and one line saying so is enough after a turn end reminder.

## Working hours

Waits and durations count working time only, from the work schedule (by default Monday to Friday, 09:00 to 18:00, Buenos Aires time). Nights and weekends drop out. Say "working time" when you report them; the `*_wall` fields have the wall clock time if the user asks. When the user says when they work ("I work 10 to 19", "I'm in Minsk this month"), update it with `set_work_schedule`.

## Reflecting on open threads

When a session starts with open threads, or the user asks what is stuck, look at `list_open_threads`. The longest waiting thread comes first. Mention a thread that has waited more than a day on someone, and suggest a nudge or the next step. Use `show_thread` for the full history of one thread.
