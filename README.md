![A hand in a plaid sleeve holding a round holder with strands of green glass beads](assets/green-chains.svg)

# Green Chains

Green Chains is a personal tool for keeping track of work tasks that stall.

## The idea

Each thread is one task. Each bead on the thread is a stage of that task, for example opening a PR, getting approval, getting management approval and applying to prod. Different kinds of tasks have different stages, so the chain shows the last bead where each task stopped and who it is waiting on.

Tasks come from many places: Slack DMs, tickets, security asks from the CISO and Wiz findings.

Each bead records:

* start and end time
* links to the ticket, Slack thread or Wiz finding, when they exist
* notes
* the people involved

## How it should work

Claude pushes beads automatically as work moves forward and keeps reviewing open chains, so nothing is forgotten while it waits on someone.

## Planned

* macOS system notifications that remind you about unclosed chains and open the thread on click

## Status

The SQLite data model, the MCP server, the Claude Code plugin with hooks and a read only desktop app work. Notifications come next.

## Install in Claude Code

Green Chains has two parts: the `green-chains-mcp` binary, written in Rust, and a Claude Code plugin that registers it as an MCP server, adds hooks and teaches Claude when to write beads. The binary needs Rust 1.89 or newer and brings its own SQLite.

```sh
cargo install --force --git https://github.com/illiakrauchanka/green-chains green-chains
claude plugin marketplace add illiakrauchanka/green-chains
claude plugin install green-chains@green-chains
```

Inside Claude Code the last two lines can be one command: `/plugin install green-chains --marketplace illiakrauchanka/green-chains`. Start a new session, or run `/reload-plugins`, and `/mcp` shows `plugin:green-chains:green-chains` as connected.

If you registered the server by hand before (`claude mcp add ... green-chains`), remove that entry so the tools are not listed twice:

```sh
claude mcp remove --scope user green-chains
```

To update an existing install, follow [UPDATING.md](UPDATING.md). The repository holds two Rust packages, so `cargo install` needs the package name `green-chains` at the end. To update later, install the binary again with the same `cargo install` line, then run `claude plugin marketplace update green-chains` and `claude plugin update green-chains@green-chains`.

The plugin finds the binary on `PATH` and also in `~/.cargo/bin`, `$CARGO_HOME/bin`, `/opt/homebrew/bin` and `/usr/local/bin`, because Claude Code started from the Dock, Spotlight or an IDE on macOS does not read your shell profile. To use a binary somewhere else, set `GREEN_CHAINS_MCP_BIN` to its full path.

### What the plugin does

| Part | What it does |
| --- | --- |
| MCP server | The twenty five tools listed below, as `mcp__plugin_green-chains_green-chains__*` |
| Session start hook | Tells Claude which threads are open, where each one stopped and who it waits on, and lists commits or PRs from earlier sessions that never made it onto a thread |
| Prompt hook | When a prompt contains a PR, MR, Slack, Jira, Wiz, CVE or issue link, tells Claude whether a thread already has it |
| Bash hook | After `git commit`, `git push`, `gh pr create` or `merge`, `glab mr create` or `merge`, `terraform`, `tofu` or `terragrunt` `apply` or `destroy`, `helm upgrade` or `install` and `kubectl apply`, tells Claude what ran, in which repo and branch, with the PR or MR link, and which thread already carries that link |
| Turn end hook | When a turn ran such a command and wrote no bead, reminds Claude once before it stops |
| Session end hook | Keeps anything still unrecorded for the start of the next session |
| `green-chains` skill | When to open a thread, how to move it on with one open bead at a time, and how to write incident findings (metrics, logs, recent deploys, Terraform or Terragrunt changes) into bead notes |
| `/green-chains:review` | Walks through the open threads, longest waiting first, with a suggested next step for each |

The hooks never write beads themselves, because choosing the thread a push belongs to needs judgment. They give Claude the facts and Claude calls the tools. They run locally, make no network calls, finish in a few milliseconds and fail open: if the binary is missing or the database is broken, they print nothing and the session goes on. Their small state files live next to the database in `~/.green-chains/hooks/`.

### Options

| Option | Default | Meaning |
| --- | --- | --- |
| `db_path` | empty | Database file. Empty means `GREEN_CHAINS_DB` when set, otherwise `~/.green-chains/green-chains.db` |
| `turn_end_reminder` | `true` | With `false`, Claude gets no reminder at the end of a turn, and unrecorded work shows up at the start of the next session instead |

Set them with `/plugin configure green-chains@green-chains` inside Claude Code, or with `--config db_path=...` on `claude plugin install`.

### Without the plugin

The MCP server also works on its own, without hooks or the skill:

```sh
claude mcp add --scope user green-chains -- green-chains-mcp
```

### Database

The database lives at `~/.green-chains/green-chains.db`  and is created on first start, with the migrations from `migrations/` applied in order. To keep it elsewhere, set the `db_path` option, set `GREEN_CHAINS_DB`, or pass `--db` when you run the server yourself. `green-chains-mcp --print-db` shows which file will be used.

### Tools

| Tool | What it does |
| --- | --- |
| `open_thread` | Opens a task with a title, an optional type (`change`, `security`, `ask`, `incident`), a source and refs such as a ticket, a Slack thread or a Wiz finding. A typed thread starts at the first stage of its type. |
| `add_bead` | Adds the next stage. By default it closes the current bead as done first, so the thread moves forward in one step. |
| `update_bead` | Marks the current bead as waiting on someone, or active again, and adds notes, people and refs. |
| `close_bead` | Closes the current bead as done or skipped, with an end time and a note. |
| `finish_thread` | Completes a thread (`done`) or cancels it (`dropped`) and frees a slot. A short `resolution` is required, for example "Resolved by product team without me". |
| `reopen_thread` | Opens a closed thread again, if a slot is free. |
| `list_open_threads` | Open threads with their current bead, who it waits on and how long it has waited, longest first, plus free slots. |
| `show_thread` | One thread with every bead, durations, people, refs, its parent and its branches. |
| `find_thread_by_ref` | Finds a thread that already carries a link, so the same ask is not tracked twice. |
| `list_thread_types` | The thread types and the stages each one usually has. |
| `get_work_schedule` | The working hours that durations are counted in. |
| `set_work_schedule` | Changes the time zone, working days, start or end of the working day, or turns working hours off. |
| `watch_repo` | Adds a GitHub or GitLab repo (link or owner/name) to the repo feed. |
| `unwatch_repo` | Removes a repo from the repo feed. |
| `repo_feed` | Watched repos and the latest merges and direct pushes, with self merges flagged. |
| `set_repo_poll_minutes` | How often the app checks the repos, 30 minutes by default. |
| `search_threads` | Finds open or closed threads by a few words of the title, so Claude changes the right thread instead of opening a new one. |
| `set_deadline` | Sets, changes or clears the deadline of an open thread. `open_thread` takes `due` too. A plain date means the end of that working day. |
| `set_resolution` | Sets or changes the resolution of a closed thread. |
| `delete_thread` | Deletes a thread, for example a duplicate. Needs the exact title as a check, and Claude asks you first. |
| `set_category` | Marks a thread, open or closed, as `toil` (routine upkeep) or `improvement` (a lasting change to a system) and sets its `area`, for example `kubernetes/argocd` or `security`. `open_thread` takes both too. |
| `set_slack_thread` | Attaches, replaces or removes the Slack thread of a thread. The app shows it as a Slack button on the chain that opens the thread. |
| `list_areas` | Areas already in use, most used first, so Claude reuses the same names. |
| `daily_report` | What you actually got done, day by day: beads closed as done, threads finished as done, and your own merges and direct pushes in watched repos. Waiting on others and open work are left out. Optional `date` (last day, default today) and `days` (default 1). Has a `text` field ready to paste into a standup. The Report tab shows the same. |
| `improvements_report` | What got done in a period: improvements and toil by area, week by week, the list of improvements and what is on the way. Optional `days`. The Dashboard tab shows the same. |
| `people_wait_stats` | Who your beads waited on: per person the number of waits, total, average and longest wait in working time, and open waits now. Optional `days`. |

### Working hours

Waits and durations count working time only, like an SLA in Jira: by default Monday to Friday, 09:00 to 18:00, in `America/Argentina/Buenos_Aires`. A bead that waits from Friday 17:00 to Monday 10:00 has waited 2 hours, not 65. Every answer also carries the wall clock time (`waited_wall`, `duration_wall`, `age_wall`). To change the schedule, tell Claude, for example "I work 10 to 19 now", and it calls `set_work_schedule`. Details are in [docs/data-model.md](docs/data-model.md#working-hours).

When all seven slots are taken, `open_thread` fails with a message that lists the open threads, longest waiting first, so Claude can ask which one to finish or drop.

### Development

```sh
cargo test
cargo run -- --db /tmp/green-chains.db
echo '{"source":"startup"}' | cargo run -q -- hook session-start --db /tmp/green-chains.db
claude --plugin-dir ./plugin
claude plugin validate ./plugin
```

The hook code is in `src/hook.rs`, the plugin in `plugin/`, and the marketplace file in `.claude-plugin/marketplace.json`.

## Desktop app

![Green Chains desktop app](assets/app.png)

A small [Tauri](https://tauri.app) app shows your threads the way the picture above does: each open thread hangs from the rail as a strand, done beads are green, the current bead glows (amber when it waits on someone, with their name), and the usual next stages are dashed. A thread with a deadline ends in a red line with a hatched tag, amber within a day and solid red once overdue. Free slots up to the limit of seven are dimmed. Click a thread or a bead for its working time, wall time, notes, people and links; links open in your browser. Every title, note and link has a copy button, a thread has "Copy summary" for Slack, and a bead that waits on someone has a ready request to copy, for example "Hi Alex, could you please review and approve my PR: Bumps the EKS cluster from 1.30 to 1.31." with the PR and ticket links under it. Any http or https address inside a request, a note, a description or a resolution is a link too, so one click opens the PR or the ticket in your browser. The sentence is the PR link's `summary`, which Claude writes from the diff. "Show closed" adds the last 30 closed threads, each with its resolution under the description. The People tab ranks who your beads waited on, in working hours, slowest first, for the last 7, 30 or 90 days or all time; click a name to see every bead that waited on them. The Dashboard tab shows what you improved in the last 7, 14, 30 or 90 days or all time: how many threads were real improvements and how many were toil, a strand of beads per week, every area (system) with improvements in green and toil in slate, the list of improvements with their resolutions, and the improvements still on the way. "Copy report" puts it on the clipboard as text for a review or a standup. Claude sets each thread's category and area as it records the work; to fill in older threads, ask it to "categorize my Green Chains threads". The window rereads the database every 3 seconds, so beads that Claude writes show up on their own. The app only reads.

The Report tab, after NYA, shows what you got done, one card per day, newest on top: stages closed as done (with the time and the PR or MR link), threads finished as done with their resolution, and your own merges and direct pushes in watched repos that no stage already links to. Only finished work counts. Open work, dropped threads, skipped stages and stages that only waited on someone else (an approval, a review) are left out, and days with nothing done are skipped. Days are days in the work schedule's time zone. It starts with the last 7 days; "Show 7 more days" goes further back. "Copy day" and "Copy all" put it on the clipboard as text for a standup or Slack.

The repo feed column is hidden for now, on every tab, the way My PRs already had it. Watched repos are still polled and stored, so your own merges still show on the Report tab, and the feed can come back by setting `SHOW_REPO_FEED` to `true` in `app/ui/app.js`. What the feed showed: merged PRs and MRs and direct pushes to the default branch of the repos you watch, newest at the bottom, older ones a scroll up. Self merges and direct pushes get a red tag. Add repos by telling Claude Code, for example "Watch https://github.com/org/repo in Green Chains" (a self hosted GitLab works too). The app checks every 30 minutes, or on Check now, while it runs. It reads tokens from `GITHUB_TOKEN` or `GITLAB_TOKEN`, or from `gh` and `glab` if you are logged in, keeps them in memory only and only reads. Hover "N repos" at the top of the feed to see every watched repo.

The status bar at the bottom shows, from left to right, on macOS an unlabeled keep awake box (see below), the working hours durations count in (hover for the full schedule), a corporate English phrase of the hour to learn (hover it for the meaning, when to use it and an example, click it to copy the example sentence; about 200 built in, shuffled, no repeats in a row) and the database path.

Keep awake (macOS only for now): while the box at the left of the status bar is ticked, which it is by default, the Mac does not go to idle sleep and Teams and Slack keep showing you as online. Every 30 seconds the app calls IOKit's `IOPMAssertionDeclareUserActivity` (what `caffeinate -u` does), which resets the system idle timer those apps read, and holds a `PreventUserIdleSystemSleep` assertion. Untick the box and both are released, so the Mac sleeps again after its own Energy Saver time. The choice is kept in the `keep_awake` setting. If the idle timer still grows past a minute, the app nudges the cursor one pixel and back; macOS allows that only once Green Chains is allowed under System Settings > Privacy & Security > Accessibility. On Windows and Linux the box is hidden.

The My PRs tab lists your own open pull requests (GitHub) and merge requests (GitLab), oldest first, in the columns Age (in days), Status (CI), Repo, PR (with its review state: approvals, changes requested or in review) and Waiting on, plus a copy button for the link; click a row to open it. The repo feed hides while this tab is open, so the table uses the whole window. "You" is whoever the token belongs to, and the list covers every repo that token can see on github.com and on each host of a watched repo, not only the watched repos. The app fetches it once a day at 11:00 on the computer's clock while it runs; if the app was closed then, it fetches on the next start. Check now fetches right away. To use another hour, set `my_prs_poll_hour` (0 to 23) in the `settings` table.

The NYA tab (Need Your Attention) lists open pull requests and merge requests of other people where you are added as a reviewer, oldest first, with the same columns as My PRs except that the last one is Author, the person waiting on you. On GitHub it covers requests to you by name (not to a team you are in), and a PR drops off once you review it; on GitLab an MR drops off once you approve it. It uses the same daily fetch, Check now button and tokens as My PRs.

Both tabs have a search box and a name picker at the top right of the list header. The search matches the title, repo, PR number, author and reviewer names, and every word has to match (Esc clears it, Cmd+F or Ctrl+F jumps to it). On My PRs the picker lists the reviewers your PRs still wait on, so picking one shows only the PRs waiting on that person; on NYA it lists the authors. The two combine, and the header shows how many of the PRs are shown. The filter logic is in `app/ui/pr_filter.js`, tested with `node --test tests/ui/pr_filter.test.js`.

The Theme picker at the top right switches the colors: Green (the original dark green), Dark (neutral graphite with the same accents, for night work), Light, or Auto, the default, which uses Dark while the system is in dark mode and Green otherwise. The choice is kept by the window, not in the database.

It uses the system WebView, so it is a few megabytes, and it reads the same database as the MCP server (`--db`, then `GREEN_CHAINS_DB`, then `~/.green-chains/green-chains.db`). An app started from Finder does not see `GREEN_CHAINS_DB` from your shell profile, so keep the default path or pass `--db`.

### Download a ready build

Every release on the [Releases page](https://github.com/illiakrauchanka/green-chains/releases/latest) has the app built by GitHub Actions for each system, so there is nothing to compile:

| System | File |
| --- | --- |
| macOS, Apple silicon | `Green-Chains_<version>_aarch64.dmg` |
| macOS, Intel | `Green-Chains_<version>_x64.dmg` |
| Windows | `Green-Chains_<version>_x64-setup.exe` or `Green-Chains_<version>_x64_en-US.msi` |
| Ubuntu and Debian | `Green-Chains_<version>_amd64.deb` (`sudo apt install ./Green-Chains_*_amd64.deb`) |
| Other Linux | `Green-Chains_<version>_amd64.AppImage` (`chmod +x` it, then run it) |

The same release has the MCP server binary for each system, `green-chains-mcp-<target>.tar.gz` (`.zip` on Windows). Unpack it into `~/.cargo/bin` or anywhere on `PATH` instead of running `cargo install`.

The builds are not signed or notarized yet. On macOS, after dragging the app to Applications, run `xattr -dr com.apple.quarantine "/Applications/Green Chains.app"` once, or open it with right click, Open. On Windows, SmartScreen asks first: click More info, then Run anyway. Signing can be added later with an Apple Developer ID and a Windows code signing certificate stored as repository secrets.

### Build it yourself

Quickest way on macOS, a plain binary:

```sh
cargo install --force --git https://github.com/illiakrauchanka/green-chains green-chains-app
green-chains-app
```

As a real `.app` for the Dock and Spotlight:

```sh
cargo install tauri-cli --version "^2" --locked
git clone https://github.com/illiakrauchanka/green-chains && cd green-chains/app/src-tauri
cargo tauri build --bundles app
cp -R "../../target/release/bundle/macos/Green Chains.app" /Applications/
```

The app is not signed, so the first time open it with right click, Open. On Linux it needs the WebKitGTK 4.1 development packages listed in the [Tauri prerequisites](https://tauri.app/start/prerequisites/).

The front end is plain HTML, CSS and JavaScript in `app/ui`, with no Node build step. The Rust side is `app/src-tauri`, and the data it shows comes from `Store::board` in `src/board.rs`. To work on it:

```sh
cd app/src-tauri && cargo tauri dev -- -- --db /tmp/green-chains.db
```

Opening `app/ui/index.html` straight in a browser shows sample data, which is handy for layout work.

## Data model

Green Chains keeps everything in one SQLite database. A thread is a task, its beads are the stages in order, and a branch is a new thread that grows out of a bead.


```mermaid
erDiagram
    THREAD_TYPES ||--o{ STAGE_TEMPLATES : "defines"
    THREAD_TYPES |o--o{ THREADS : "types"
    THREADS ||--o{ BEADS : "has"
    STAGE_TEMPLATES |o--o{ BEADS : "suggests"
    BEADS |o--o{ THREADS : "branches into"
    BEADS ||--o{ BEAD_PEOPLE : "involves"
    PEOPLE ||--o{ BEAD_PEOPLE : "takes part in"
    THREADS |o--o{ REFS : "came from"
    BEADS |o--o{ REFS : "evidence"
    THREADS ||--o{ THREAD_LINKS : "from"
    THREADS ||--o{ THREAD_LINKS : "to"

    THREAD_TYPES {
        int id PK
        text key UK "change, security, ask, incident"
        text name
    }
    STAGE_TEMPLATES {
        int id PK
        int thread_type_id FK
        int position
        text key "open_pr, review, apply_prod"
        text name
    }
    THREADS {
        int id PK
        text title
        int thread_type_id FK
        int parent_bead_id FK "set on a branch"
        text source "slack, ticket, ciso, wiz, cve"
        text status "open, done, dropped"
        text category "toil, improvement"
        text area "kubernetes/argocd, security"
        text created_at
        text closed_at
    }
    BEADS {
        int id PK
        int thread_id FK
        int position
        int stage_template_id FK
        text title
        text status "active, waiting, done, skipped"
        text started_at
        text ended_at
        text notes
        text created_by "user, claude"
    }
    PEOPLE {
        int id PK
        text display_name
        text slack_user_id UK
        text github_login UK
        text email UK
    }
    BEAD_PEOPLE {
        int bead_id PK, FK
        int person_id PK, FK
        text role PK "owner, reviewer, approver, waiting_on"
    }
    REFS {
        int id PK
        int thread_id FK "either thread"
        int bead_id FK "or bead"
        text kind "ticket, slack, wiz, cve, pr"
        text url
    }
    THREAD_LINKS {
        int from_thread_id PK, FK
        int to_thread_id PK, FK
        text kind PK "blocks, related, duplicates"
    }
    SETTINGS {
        text key PK "max_open_threads, work_start, work_end, work_days, work_time_zone"
        text value "7, 09:00, 18:00, mon to fri, America/Argentina/Buenos_Aires"
    }
```

Each thread has at most one open bead, and at most seven threads can be open at once, so a new thread starts only after another one is finished or dropped.

The full description of every table, state and rule is in [docs/data-model.md](docs/data-model.md).

## Releases

Two GitHub Actions workflows live in `.github/workflows`:

* `ci.yml` builds the workspace and runs the tests on Ubuntu on every push to `main` and on pull requests.
* `release.yml` builds the app and the MCP server on macOS (Apple silicon and Intel), Windows and Ubuntu, and publishes a GitHub Release with notes taken from the version's section in [UPDATING.md](UPDATING.md) plus the commits since the previous tag. The release stays a draft until every build has finished. The workflow token is read only; only the job that creates the draft and the job that uploads the files and publishes get `contents: write`, and the build jobs hand their files over as workflow artifacts.

To release, bump the version in `Cargo.toml`, `app/src-tauri/Cargo.toml` and `app/src-tauri/tauri.conf.json`, add its section to UPDATING.md, push to `main`, then push a tag with the same version:

```sh
git tag v0.12.0
git push origin v0.12.0
```

"Run workflow" on the Release workflow in the Actions tab does the same for the version in `Cargo.toml`. The workflow refuses a tag that does not match the three versions.
