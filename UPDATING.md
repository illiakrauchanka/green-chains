# Updating Green Chains

Steps for updating Green Chains on a machine where it is already installed. Written so that Claude Code can follow them one by one after `git pull`. Run every command from any folder; none of them needs this checkout.

Current version: **0.9.0** (see `version` in `Cargo.toml`).

## 1. Update the MCP server binary

```sh
cargo install --force --git https://github.com/illiakrauchanka/green-chains green-chains
```

Check it: `green-chains-mcp --print-db` prints the database path. The database is migrated on the next start; existing data stays.

## 2. Update the Claude Code plugin

```sh
claude plugin marketplace update green-chains
claude plugin update green-chains@green-chains
```

Then start a new Claude Code session, or run `/reload-plugins` in a running one. `/mcp` should show `plugin:green-chains:green-chains` as connected.

## 3. Update and start the desktop app

Quit the running app first, then:

```sh
cargo install --force --git https://github.com/illiakrauchanka/green-chains green-chains-app
green-chains-app
```

If you use the bundled `Green Chains.app` from `/Applications` instead, rebuild it as the README describes under Desktop app and copy it over the old one.

## 4. Notes for this version

### 0.9.0

* Migration `0010_thread_category` adds `category` (toil or improvement) and `area` to threads. Old threads start with no category, so the Dashboard counts them as "not categorized". To fill them in, ask Claude Code: "categorize my Green Chains threads". It proposes a category and area for each thread and sets them with `set_category` once you agree.
* New MCP tools: `set_category`, `list_areas`, `improvements_report`, `set_slack_thread`.
* The app has a Dashboard tab next to Threads and People, a Slack button on chains that have a Slack thread, and the rail above the strands now spans all of them.

## Keeping this file current

Whoever pushes a change that needs a step on update (a new version, a migration, a new binary or plugin change) updates the version above and adds a section under "Notes for this version", newest first.
