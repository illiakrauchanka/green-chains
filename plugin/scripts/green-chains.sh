#!/bin/sh
# Runs the green-chains-mcp binary for the plugin: as the MCP server with
# no arguments, or as a hook with "hook EVENT".
#
# Claude Code started from the Dock, Spotlight or an IDE on macOS does not
# read your shell profile, so ~/.cargo/bin is often missing from PATH. This
# script looks in the usual install places itself.
#
# Hooks fail open: if the binary is missing, too old or broken, a hook
# prints nothing and exits 0, so it never blocks a session.

# The plugin's db_path option. The MCP server gets it as
# GREEN_CHAINS_PLUGIN_DB, hooks as CLAUDE_PLUGIN_OPTION_DB_PATH. An empty
# value keeps GREEN_CHAINS_DB or the default path.
plugin_db=${GREEN_CHAINS_PLUGIN_DB:-${CLAUDE_PLUGIN_OPTION_DB_PATH:-}}
case $plugin_db in
  '' | '${'*) ;;
  *) GREEN_CHAINS_DB=$plugin_db; export GREEN_CHAINS_DB ;;
esac

find_bin() {
  if [ -n "${GREEN_CHAINS_MCP_BIN:-}" ] && [ -x "$GREEN_CHAINS_MCP_BIN" ]; then
    printf '%s\n' "$GREEN_CHAINS_MCP_BIN"
    return 0
  fi
  if command -v green-chains-mcp >/dev/null 2>&1; then
    command -v green-chains-mcp
    return 0
  fi
  for candidate in \
    "${CARGO_HOME:-$HOME/.cargo}/bin/green-chains-mcp" \
    "$HOME/.cargo/bin/green-chains-mcp" \
    /opt/homebrew/bin/green-chains-mcp \
    /usr/local/bin/green-chains-mcp; do
    if [ -x "$candidate" ]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  return 1
}

install_hint='cargo install --force --git https://github.com/illiakrauchanka/green-chains green-chains'

bin=$(find_bin)

if [ "${1:-}" = hook ]; then
  event=${2:-}
  if [ -z "$bin" ]; then
    if [ "$event" = session-start ]; then
      printf '{"systemMessage":"Green Chains: green-chains-mcp was not found, so its hooks and MCP server are off. Install it with: %s"}\n' "$install_hint"
    fi
    exit 0
  fi
  # stdin passes through to the binary. Its output is printed only when it
  # succeeded, so a binary from before hooks existed stays quiet.
  if out=$("$bin" "$@" 2>/dev/null); then
    [ -n "$out" ] && printf '%s\n' "$out"
  elif [ "$event" = session-start ]; then
    printf '{"systemMessage":"Green Chains: the installed green-chains-mcp does not support hooks yet. Update it with: %s"}\n' "$install_hint"
  fi
  exit 0
fi

if [ -z "$bin" ]; then
  echo "green-chains: green-chains-mcp was not found on PATH or in ~/.cargo/bin. Install it with: $install_hint" >&2
  exit 127
fi
exec "$bin" "$@"
