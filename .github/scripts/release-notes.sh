#!/usr/bin/env bash
# Writes the release notes for one version to stdout.
# Usage: release-notes.sh VERSION [PREVIOUS_TAG]
# The "What's new" part is the "### VERSION" section of UPDATING.md,
# then comes the download table, then the commits since PREVIOUS_TAG.
set -euo pipefail

version="$1"
previous="${2:-}"

cd "$(git rev-parse --show-toplevel)"

echo "## What's new in ${version}"
echo
section="$(awk -v v="### ${version}" '
  $0 == v { on = 1; next }
  on && /^### / { exit }
  on && /^## / { exit }
  on { print }
' UPDATING.md | sed -e '/./,$!d')"
if [ -n "$section" ]; then
  printf '%s\n' "$section"
else
  echo "See the commits below."
fi

cat <<'NOTES'

## Downloads

| System | File |
| --- | --- |
| macOS, Apple silicon (M1 and newer) | `Green-Chains_*_aarch64.dmg` |
| macOS, Intel | `Green-Chains_*_x64.dmg` |
| Windows 10 and 11 | `Green-Chains_*_x64-setup.exe` or `Green-Chains_*_x64_en-US.msi` |
| Ubuntu and Debian | `Green-Chains_*_amd64.deb` |
| Other Linux | `Green-Chains_*_amd64.AppImage` |
| MCP server for Claude Code | `green-chains-mcp-*` for your system |

The builds are not signed yet, so the system warns on the first start.

* macOS: drag the app to Applications, then run `xattr -dr com.apple.quarantine "/Applications/Green Chains.app"` once, or open it with right click, Open.
* Windows: SmartScreen says "Windows protected your PC". Click More info, then Run anyway.
* AppImage: `chmod +x Green-Chains_*.AppImage` before the first start.

The MCP server archive holds one binary, `green-chains-mcp` (`green-chains-mcp.exe` on Windows). Put it in `~/.cargo/bin` or anywhere on `PATH`, then install the Claude Code plugin as the README says. `cargo install` from the README still works too.
NOTES

echo
if [ -n "$previous" ]; then
  echo "## Commits since ${previous}"
  range="${previous}..HEAD"
else
  echo "## Latest commits"
  range="HEAD"
fi
echo
git log --no-merges --max-count=50 --format='* %s (%h)' "$range"
