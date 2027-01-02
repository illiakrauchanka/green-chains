# Updating Green Chains

Steps for updating Green Chains on a machine where it is already installed. Written so that Claude Code can follow them one by one after `git pull`. Run every command from any folder; none of them needs this checkout.

Current version: **0.17.1** (see `version` in `Cargo.toml`).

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

Or skip the build: download the file for your system from the [latest release](https://github.com/illiakrauchanka/green-chains/releases/latest) (dmg for macOS, msi or setup.exe for Windows, deb or AppImage for Linux) and install it over the old one. Each release also has the `green-chains-mcp` binary for every system, which replaces step 1.

## 4. Notes for this version

### 0.17.1

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional; there is no migration and the database stays at schema 12.
* The top bar keeps its size: the Green Chains title, the tabs (Threads, People, Dashboard, My PRs, NYA, Report) and the controls on the right no longer shrink or wrap when the window gets narrower or the repo feed is pinned or unpinned. On a very narrow window the bar scrolls sideways instead.
* Each tab is now as wide as its bold label, so switching tabs no longer nudges the tabs next to it.
* To check it after updating: make the window narrow, the tabs stay the same size; click through the tabs, none of them moves.

### 0.17.0

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional; there is no migration, the database stays at schema 12, and the MCP server and the plugin only changed their version.
* The repo feed (the Watch Repositories column) is back, on the Threads tab only. It stays hidden on People, Dashboard, My PRs, NYA and Report. 0.15.0 had hidden it on every tab by mistake. Watched repos were polled the whole time, so nothing was lost.
* The feed has a Pinned checkbox in its header, on by default. Pinned: the feed stays at the right edge and the threads scroll sideways under it, so with 10 open threads you scroll right with the trackpad to see the rest. Unpinned: the feed sits after the last thread and scrolls with them. The choice is kept across restarts.
* The open thread limit (`max_open_threads` in the `settings` table, for example 10) sets how many columns the board has; the feed works with any value.
* To check it after updating: open Threads, the Repo feed column is on the right with Pinned ticked; scroll the threads sideways and the feed stays put; untick Pinned and it moves to the end of the threads.

### 0.16.0

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional; there is no migration, the database stays at schema 12, and the MCP server and the plugin only changed their version.
* My PRs has a search box and a reviewer picker at the top right of the "Your open PRs" header. The search matches the title, the repo, the PR number (with or without #), the author and any reviewer name; every word you type has to match. Esc clears it, and Cmd+F (Ctrl+F) jumps to it.
* The reviewer picker lists everyone your open PRs still wait on. Pick a name to see only the PRs waiting on that person; "All reviewers" shows everything again. Search and picker work together, and the header shows "(3 of 12)" while a filter is on. Copy list copies only the PRs shown.
* NYA has the same box, with an author picker instead: pick a name to see only the PRs that person waits on you to review.
* The search and the pick are kept while you switch tabs, separately for My PRs and NYA, and cleared when the app restarts.
* To check it after updating: open My PRs, pick a reviewer in the picker, and only the rows with that name under Waiting on stay.

### 0.15.0

* Do all three steps above. There is no migration; the database stays at schema 12. The MCP server has a new tool, `daily_report`, and the plugin's skill mentions it, so update the binary and the plugin as well as the app.
* The app has a sixth tab, Report, after NYA: what you got done, one card per day, newest on top. It lists stages (beads) closed as done, with their time and PR or MR link, threads finished as done with their resolution, and your own merges and direct pushes in watched repos. Open work, dropped threads, skipped beads and beads that waited on someone else (an approval, a review) are left out. Days with nothing done are skipped. It shows the last 7 days; "Show 7 more days" goes further back. "Copy day" and "Copy all" copy it as text.
* In Claude Code, ask "what did I do today in Green Chains" or "daily report for the last 5 days"; Claude calls `daily_report` and gives its text.
* The repo feed column on the right is hidden on every tab now, as it already was on My PRs. Watched repos are still polled, so your own merges still appear on the Report tab. Nothing to do on update. (0.17.0 brings it back on Threads.)
* To check it after updating: open the Report tab. If today has finished beads they are in the top card; `/mcp` in Claude Code should list `daily_report` under green-chains.

### 0.14.0

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional; nothing in the database, the MCP server or the plugin changed apart from the version.
* Themes: a Theme picker at the top right, next to Show closed, with Auto, Green, Dark and Light. Green is the original dark green look. Dark is neutral graphite with the same green, amber and red accents, for night work. Light is a light background with darker text colors so badges and links stay readable.
* Auto, the default, follows the system appearance: Dark while macOS is in dark mode, Green otherwise. With macOS set to Auto under System Settings > Appearance, the app turns dark in the evening by itself and back in the morning.
* The choice is kept by the app window itself (localStorage key `gc.theme`), not in the database.
* To check it after updating: pick Dark in the Theme picker and the background turns graphite at once; pick Auto again to follow the system.

### 0.13.2

* Only the app changed. Run step 3 (update and start the desktop app), then open My PRs and press Check now once to fill the full list.
* Fix: My PRs and NYA showed at most 50 PRs, because the fetch read only the first page of 50. With more than 50 open, closing one just let the 51st move up, so the count stayed at 50. The fetch now reads every page (up to 500 PRs per host), and the number in the header is the count of PRs in the list.
* Details for many PRs are fetched 8 at a time, so a long list takes about a minute, not several. The Check now button waits up to 10 minutes for the fetch.

### 0.13.1

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional; nothing in the database changed.
* Fix: a PR you just closed stayed on My PRs (and NYA) after Check now. Two causes. GitHub's search index lags behind, so a PR closed a minute ago can still come back from an "open PRs" search; every PR is now checked against the PR itself and dropped when it is closed or merged (GitLab MRs the same way). And Check now reread the list after a fixed 15 seconds, often before the fetch had finished; now the button reads "Fetching from GitHub…" until the fetch is saved, then shows the fresh list.

### 0.13.0

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional; there is no migration, the choice is kept as the `keep_awake` row in the settings table.
* Keep awake, macOS only: an unlabeled checkbox at the left of the status bar, ticked by default. While it is ticked the Mac does not go to idle sleep and Teams and Slack keep you online (green): every 30 seconds the app calls IOKit's `IOPMAssertionDeclareUserActivity`, which resets the system idle timer, and holds a `PreventUserIdleSystemSleep` assertion. Untick it and the Mac sleeps again after its usual Energy Saver time. On Windows and Linux the box is hidden.
* Once the new app is running, the old cursor script is no longer needed. To check it works: leave the Mac alone for two minutes, then run `ioreg -c IOHIDSystem | awk '/HIDIdleTime/ {print $NF/1000000000; exit}'`. It should print a number under about 30 (seconds). `pmset -g assertions` should list "Green Chains keep awake".
* If the idle time keeps growing past 60 seconds anyway, the app falls back to nudging the cursor one pixel and back, and prints a line about it when started from a terminal. That needs Green Chains (or the terminal you start it from) allowed under System Settings > Privacy & Security > Accessibility.

### 0.12.1

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional.
* Jargon of the hour: click the phrase in the status bar to copy its example sentence, ready to paste into a chat; the bar shows "Copied" for a moment. The hover card has a Copy example button too, and stays open while the mouse moves up into it.

### 0.12.0

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional; nothing in the database or the MCP server changed.
* Status bar, middle: a corporate English phrase of the hour (low hanging fruit, circle back, move the needle and about 200 more, built into the app, no network). It changes every hour in a shuffled order, so no phrase comes twice in a row and all of them come once before any repeats. Hover the phrase to open a card above it with what it means, when to use it and an example. A long phrase ends with an ellipsis instead of running into the two sides.
* Status bar, left: a clock icon and the short schedule, for example `Mon-Fri 9-18`, instead of the whole "working hours only ..." line. The time zone is left out; hover it for the full text. The database path on the right stays.
* Repo feed: hover "N repos" to see the URL of every watched repo, one per line, with space between them.

### 0.11.2

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional.
* My PRs and NYA no longer reread every 3 seconds. They reread the local database once a minute, and the top right shows when GitHub or GitLab was last asked ("fetched 2h ago") instead of "updated just now". That reread never calls GitHub; only the daily fetch at 11:00 and Check now do.
* Extra guard: the daily fetch never starts on its own twice within an hour, even if saving its result fails. Each real fetch prints one line, `green-chains-app: fetching my PRs (daily)` or `(Check now)`, when the app runs from a terminal, so you can count the calls.

### 0.11.1

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional; nothing in the database or the MCP server changed.
* My PRs and NYA tabs: the PR column is about a third narrower and long titles end with an ellipsis (hover a title to read it whole). Waiting on (Author on NYA) wraps instead of being cut, so every reviewer still assigned is visible.

### 0.11.0

* Do all three steps above. Migration `0012_review_requests` raises the database schema to 12, and an older `green-chains-mcp` refuses a schema 12 database, so update the MCP server binary as well as the app. The plugin itself did not change apart from its version. Your existing My PRs rows are kept.
* The app has a fifth tab, NYA (Need Your Attention; hover the tab for the full name): open PRs (GitHub) and MRs (GitLab) of other people where you are added as a reviewer, oldest first. Same columns as My PRs, except the last one is Author, the person waiting on you. The repo feed hides on this tab too.
* It uses the same daily fetch at `my_prs_poll_hour` (11:00 by default) and the same Check now button, on either tab, and the same tokens as My PRs. No new setup.
* For now only requests to you by name count. On GitHub a request to a team you are in is left out, and a PR drops off once you review it. On GitLab an MR drops off once you approve it.
* After updating, open the app, go to the NYA tab and press Check now to fill it right away.

### 0.10.1

* Only the app changed. Run step 3 (update and start the desktop app). Steps 1 and 2 are optional; nothing in the database or the MCP server changed.
* My PRs tab: ages are always in days (0d, 30d, 45d), the columns are Age, Status, Repo, PR, Waiting on, every status badge has the same width so the column lines up, the review state sits under the PR title, names in Waiting on are smaller, and the repo feed hides while My PRs is open so the table uses the whole window.

### 0.10.0

* Do all three steps above. Migration `0011_my_prs` raises the database schema to 11, and an older `green-chains-mcp` refuses a schema 11 database, so update the MCP server binary as well as the app. The plugin itself did not change apart from its version.
* The app has a My PRs tab: your own open PRs (GitHub) and MRs (GitLab), oldest first, with age, review state, who it waits on and CI. It fetches once a day at 11:00 on the computer's clock while the app runs, on the next start if the app was closed at 11, and right away on the tab's Check now button.
* It needs a token that knows who you are: `GITHUB_TOKEN` or `gh auth login` for GitHub, `GITLAB_TOKEN` or `glab auth login` for GitLab. Without one the tab shows an error for that host. Check it with `gh auth status` (and `glab auth status` for GitLab).
* Hosts: github.com, plus the host of every watched repo (for example your company's GitLab). The list is every open PR of yours that the token can see on those hosts, not only in watched repos.
* To change the hour, for example to 10:00:

  ```sh
  sqlite3 "$(green-chains-mcp --print-db)" "UPDATE settings SET value = '10' WHERE key = 'my_prs_poll_hour'"
  ```

### 0.9.0

* Migration `0010_thread_category` adds `category` (toil or improvement) and `area` to threads. Old threads start with no category, so the Dashboard counts them as "not categorized". To fill them in, ask Claude Code: "categorize my Green Chains threads". It proposes a category and area for each thread and sets them with `set_category` once you agree.
* New MCP tools: `set_category`, `list_areas`, `improvements_report`, `set_slack_thread`.
* The app has a Dashboard tab next to Threads and People, a Slack button on chains that have a Slack thread, and the rail above the strands now spans all of them.

## Keeping this file current

Whoever pushes a change that needs a step on update (a new version, a migration, a new binary or plugin change) updates the version above and adds a section under "Notes for this version", newest first.

The release notes on GitHub are built from the version's section here, so write it before tagging. To publish a release, push a tag that matches the version, for example `git tag v0.12.0 && git push origin v0.12.0`; the Release workflow builds every system and publishes it. See Releases in the README.
