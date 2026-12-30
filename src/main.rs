use std::path::PathBuf;

use anyhow::{Result, bail};
use green_chains::{DB_ENV, resolve_db_path, server::GreenChains, store::Store};
use rmcp::{ServiceExt, transport::stdio};

const USAGE: &str = "\
green-chains-mcp: MCP server for Green Chains over stdio

Usage: green-chains-mcp [--db PATH]

Options:
  --db PATH      SQLite database file (default: $GREEN_CHAINS_DB, then ~/.green-chains/green-chains.db)
  --print-db     Print the database path that would be used and exit
  -h, --help     Show this help
  -V, --version  Show the version
";

#[tokio::main]
async fn main() -> Result<()> {
    let mut db: Option<PathBuf> = None;
    let mut print_db = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--db" => match args.next() {
                Some(p) => db = Some(PathBuf::from(p)),
                None => bail!("--db needs a path"),
            },
            s if s.starts_with("--db=") => db = Some(PathBuf::from(&s[5..])),
            "--print-db" => print_db = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("green-chains-mcp {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            other => bail!("unknown argument '{other}'\n\n{USAGE}"),
        }
    }

    let path = resolve_db_path(db)?;
    if print_db {
        println!("{}", path.display());
        return Ok(());
    }

    // stdout carries the MCP protocol, so everything else goes to stderr.
    let store = Store::open(&path)?;
    eprintln!(
        "green-chains-mcp {}: database {} (schema {}, override with --db or {DB_ENV})",
        env!("CARGO_PKG_VERSION"),
        path.display(),
        store.schema_version()?
    );
    let service = GreenChains::new(store).serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
