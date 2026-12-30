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

* A local server written in Rust with a browser UI
* An MCP server so Claude Code can read and update chains
* A graph style database where threads can link to each other and beads can branch into new threads
* macOS system notifications that remind you about unclosed chains and open the thread on click

## Status

Early idea. Nothing to install yet.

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
