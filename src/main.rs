use std::io::Read as _;
use std::path::PathBuf;

use anyhow::{Result, bail};
use green_chains::{DB_ENV, hook, resolve_db_path, server::GreenChains, store::Store};
use rmcp::{ServiceExt, transport::stdio};

const USAGE: &str = "\
green-chains-mcp: MCP server for Green Chains over stdio

Usage: green-chains-mcp [--db PATH]
       green-chains-mcp hook EVENT [--db PATH]

Commands:
  hook EVENT     Run a Claude Code hook: reads the event JSON on stdin and
                 prints JSON for Claude Code. EVENT is one of session-start,
                 prompt, post-bash, post-tool, stop, session-end. Always exits 0.

Options:
  --db PATH      SQLite database file (default: $GREEN_CHAINS_DB, then ~/.green-chains/green-chains.db)
  --print-db     Print the database path that would be used and exit
  -h, --help     Show this help
  -V, --version  Show the version
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("hook") {
        run_hook(&args[1..]);
        return Ok(());
    }
    serve(args)
}

/// Hooks fail open: whatever goes wrong, print nothing and exit 0, so a
/// broken database or a bad event never blocks Claude Code.
fn run_hook(args: &[String]) {
    let debug = std::env::var_os("GREEN_CHAINS_HOOK_DEBUG").is_some();
    let Some(event) = args.first() else {
        if debug {
            eprintln!("green-chains hook: missing EVENT");
        }
        return;
    };
    let mut db = None;
    let mut rest = args[1..].iter();
    while let Some(a) = rest.next() {
        if a == "--db" {
            db = rest.next().map(PathBuf::from);
        } else if let Some(p) = a.strip_prefix("--db=") {
            db = Some(PathBuf::from(p));
        }
    }
    let mut raw = String::new();
    // Cap what we read, a Bash result can be large.
    let _ = std::io::stdin().take(4 << 20).read_to_string(&mut raw);
    let input: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
    let Ok(path) = resolve_db_path(db) else {
        return;
    };
    let env = hook::HookEnv::for_db(path);
    let out = std::panic::catch_unwind(|| hook::run(event, &input, &env));
    match out {
        Ok(Some(value)) => println!("{value}"),
        Ok(None) => {}
        Err(_) if debug => eprintln!("green-chains hook {event}: panicked"),
        Err(_) => {}
    }
}

#[tokio::main]
async fn serve(argv: Vec<String>) -> Result<()> {
    let mut db: Option<PathBuf> = None;
    let mut print_db = false;
    let mut args = argv.into_iter();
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
