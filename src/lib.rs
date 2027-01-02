//! Green Chains: a tracker of work tasks that stall while they wait on
//! other people, with an MCP server so Claude Code can read and update it.

pub mod board;
pub mod dashboard;
pub mod feed;
pub mod hook;
pub mod my_prs;
pub mod report;
pub mod schedule;
pub mod server;
pub mod stats;
pub mod store;

use std::path::PathBuf;

/// Environment variable that sets the database path.
pub const DB_ENV: &str = "GREEN_CHAINS_DB";

/// Where the database lives: `--db`, then `GREEN_CHAINS_DB`, then
/// `~/.green-chains/green-chains.db`.
pub fn resolve_db_path(flag: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(p) = flag {
        return Ok(expand_home(p));
    }
    if let Some(p) = std::env::var_os(DB_ENV).filter(|v| !v.is_empty()) {
        return Ok(expand_home(PathBuf::from(p)));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or_else(|| {
            anyhow::anyhow!("cannot find the home directory; pass --db or set {DB_ENV}")
        })?;
    Ok(PathBuf::from(home)
        .join(".green-chains")
        .join("green-chains.db"))
}

fn expand_home(p: PathBuf) -> PathBuf {
    match (p.strip_prefix("~"), std::env::var_os("HOME")) {
        (Ok(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => p,
    }
}
