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

* Claude Code hooks that push beads automatically after a commit, a push, a new MR or the end of a session
* A local server written in Rust with a browser UI
* macOS system notifications that remind you about unclosed chains and open the thread on click

## Status

The SQLite data model and the MCP server for Claude Code work. Hooks, the browser UI and notifications come next.

## Use with Claude Code

Green Chains ships a local MCP server, `green-chains-mcp`, that talks to Claude Code over stdio. It needs Rust 1.89 or newer and brings its own SQLite, so nothing else has to be installed.

Install the binary:

```sh
cargo install --git https://github.com/illiakrauchanka/green-chains
```

Register it with Claude Code for all your projects:

```sh
claude mcp add --scope user green-chains -- green-chains-mcp
```

Check that it is connected with `claude mcp list`, or with `/mcp` inside Claude Code. Then ask Claude things like "open a thread for the Wiz finding on the public bucket", "the PR got approved, move it on" or "what is waiting on someone right now".

The database lives at `~/.green-chains/green-chains.db` and is created on first start, with the migrations from `migrations/` applied in order. To keep it elsewhere, set `GREEN_CHAINS_DB` or pass `--db`:

```sh
claude mcp add --scope user --env GREEN_CHAINS_DB=$HOME/work/chains.db green-chains -- green-chains-mcp
```

`green-chains-mcp --print-db` shows which file will be used. The file is plain SQLite, so `sqlite3 ~/.green-chains/green-chains.db 'SELECT * FROM thread_heads'` works too.

### Tools

| Tool | What it does |
| --- | --- |
| `open_thread` | Opens a task with a title, an optional type (`change`, `security`, `ask`), a source and refs such as a ticket, a Slack thread or a Wiz finding. A typed thread starts at the first stage of its type. |
| `add_bead` | Adds the next stage. By default it closes the current bead as done first, so the thread moves forward in one step. |
| `update_bead` | Marks the current bead as waiting on someone, or active again, and adds notes, people and refs. |
| `close_bead` | Closes the current bead as done or skipped, with an end time and a note. |
| `finish_thread` | Completes a thread (`done`) or cancels it (`dropped`) and frees a slot. |
| `reopen_thread` | Opens a closed thread again, if a slot is free. |
| `list_open_threads` | Open threads with their current bead, who it waits on and how long it has waited, longest first, plus free slots. |
| `show_thread` | One thread with every bead, durations, people, refs, its parent and its branches. |
| `find_thread_by_ref` | Finds a thread that already carries a link, so the same ask is not tracked twice. |
| `list_thread_types` | The thread types and the stages each one usually has. |

When all seven slots are taken, `open_thread` fails with a message that lists the open threads, longest waiting first, so Claude can ask which one to finish or drop.

### Development

```sh
cargo test
cargo run -- --db /tmp/green-chains.db
```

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
        text key UK "change, security, ask"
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
        text key PK "max_open_threads"
        text value "7"
    }
```

Each thread has at most one open bead, and at most seven threads can be open at once, so a new thread starts only after another one is finished or dropped.

The full description of every table, state and rule is in [docs/data-model.md](docs/data-model.md).
