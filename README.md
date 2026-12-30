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
