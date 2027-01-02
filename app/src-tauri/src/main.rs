//! Green Chains desktop app. Shows the threads from the same SQLite
//! database the MCP server writes, as strings of beads. Read only.

// No console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod keep_awake;
mod poller;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use green_chains::{board::Board, resolve_db_path, store::Store};
use serde::Serialize;

struct AppState {
    db_path: PathBuf,
    store: Mutex<Option<Store>>,
    poll_now: Arc<AtomicBool>,
    my_prs_now: Arc<AtomicBool>,
    keep_awake: Arc<AtomicBool>,
}

#[derive(Serialize)]
struct BoardReply {
    db_path: String,
    #[serde(flatten)]
    board: Board,
}

/// Everything the window draws, read fresh on every call.
#[tauri::command]
fn board(state: tauri::State<'_, AppState>, include_closed: bool) -> Result<BoardReply, String> {
    let mut guard = state.store.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        // Opened lazily so a database that appears later, or a failed
        // first open, recovers on the next refresh.
        *guard = Some(Store::open(&state.db_path).map_err(|e| format!("{e:#}"))?);
    }
    let store = guard.as_ref().expect("store was just set");
    match store.board(include_closed) {
        Ok(board) => Ok(BoardReply {
            db_path: state.db_path.display().to_string(),
            board,
        }),
        Err(e) => {
            *guard = None;
            Err(format!("{e:#}"))
        }
    }
}

/// Who the beads waited on, per person, for the People tab. `days`
/// limits it to the last so many days; none means all time.
#[tauri::command]
fn wait_stats(
    state: tauri::State<'_, AppState>,
    days: Option<u32>,
) -> Result<green_chains::stats::WaitStats, String> {
    let mut guard = state.store.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(Store::open(&state.db_path).map_err(|e| format!("{e:#}"))?);
    }
    let store = guard.as_ref().expect("store was just set");
    store.wait_stats(days).map_err(|e| {
        *guard = None;
        format!("{e:#}")
    })
}

/// The Dashboard tab: improvements and toil finished in the last `days`
/// days (all time with none), by area.
#[tauri::command]
fn dashboard(
    state: tauri::State<'_, AppState>,
    days: Option<u32>,
) -> Result<green_chains::dashboard::Dashboard, String> {
    let mut guard = state.store.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(Store::open(&state.db_path).map_err(|e| format!("{e:#}"))?);
    }
    let store = guard.as_ref().expect("store was just set");
    store.dashboard(days).map_err(|e| {
        *guard = None;
        format!("{e:#}")
    })
}

/// The Report tab: what was done each day, newest first, for the `days`
/// days up to today in the work time zone.
#[tauri::command]
fn done_report(
    state: tauri::State<'_, AppState>,
    days: Option<u32>,
) -> Result<green_chains::report::DoneReport, String> {
    let mut guard = state.store.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(Store::open(&state.db_path).map_err(|e| format!("{e:#}"))?);
    }
    let store = guard.as_ref().expect("store was just set");
    store.done_report(None, days).map_err(|e| {
        *guard = None;
        format!("{e:#}")
    })
}

/// The repo feed column: watched repos and the latest merges and pushes.
#[tauri::command]
fn repo_feed(state: tauri::State<'_, AppState>) -> Result<green_chains::feed::Feed, String> {
    let mut guard = state.store.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(Store::open(&state.db_path).map_err(|e| format!("{e:#}"))?);
    }
    let store = guard.as_ref().expect("store was just set");
    store.repo_feed(60).map_err(|e| {
        *guard = None;
        format!("{e:#}")
    })
}

/// The My PRs tab: the user's own open PRs and MRs as last fetched.
#[tauri::command]
fn my_prs(state: tauri::State<'_, AppState>) -> Result<green_chains::my_prs::MyPrs, String> {
    let mut guard = state.store.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(Store::open(&state.db_path).map_err(|e| format!("{e:#}"))?);
    }
    let store = guard.as_ref().expect("store was just set");
    store.my_prs().map_err(|e| {
        *guard = None;
        format!("{e:#}")
    })
}

/// The NYA (Need Your Attention) tab: open PRs and MRs waiting on the
/// user's review, as last fetched.
#[tauri::command]
fn review_prs(state: tauri::State<'_, AppState>) -> Result<green_chains::my_prs::MyPrs, String> {
    let mut guard = state.store.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(Store::open(&state.db_path).map_err(|e| format!("{e:#}"))?);
    }
    let store = guard.as_ref().expect("store was just set");
    store.review_prs().map_err(|e| {
        *guard = None;
        format!("{e:#}")
    })
}

/// Fetch the user's open PRs (and review requests) now instead of waiting for the daily hour.
#[tauri::command]
fn poll_my_prs_now(state: tauri::State<'_, AppState>) {
    state.my_prs_now.store(true, Ordering::SeqCst);
}

/// Poll every watched repo now instead of waiting for the interval.
#[tauri::command]
fn poll_repos_now(state: tauri::State<'_, AppState>) {
    state.poll_now.store(true, Ordering::SeqCst);
}

#[derive(Serialize)]
struct KeepAwake {
    /// False where this build cannot keep the computer awake; the window
    /// then hides the box.
    supported: bool,
    on: bool,
}

/// The keep awake box in the status bar: whether it shows and is ticked.
#[tauri::command]
fn keep_awake_state(state: tauri::State<'_, AppState>) -> KeepAwake {
    KeepAwake {
        supported: keep_awake::SUPPORTED,
        on: state.keep_awake.load(Ordering::SeqCst),
    }
}

/// Tick or untick the keep awake box. Takes effect at once and is saved in
/// the settings table, so the next start remembers it.
#[tauri::command]
fn set_keep_awake(state: tauri::State<'_, AppState>, on: bool) -> Result<KeepAwake, String> {
    state.keep_awake.store(on, Ordering::SeqCst);
    let mut guard = state.store.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(Store::open(&state.db_path).map_err(|e| format!("{e:#}"))?);
    }
    let store = guard.as_mut().expect("store was just set");
    if let Err(e) = store.set_keep_awake(on) {
        *guard = None;
        return Err(format!("{e:#}"));
    }
    Ok(KeepAwake {
        supported: keep_awake::SUPPORTED,
        on,
    })
}

/// Open a ref (PR, ticket, Slack link) in the default browser. Only http
/// and https links, so a stored value can never start another program.
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    let url = url.trim();
    let ok = (url.starts_with("https://") || url.starts_with("http://"))
        && !url.chars().any(|c| c.is_control() || c.is_whitespace());
    if !ok {
        return Err("only http and https links can be opened".into());
    }
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Put text on the system clipboard. The window tries the browser
/// clipboard first and falls back to this, which works whatever the
/// WebView allows.
#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("clip", &[])];
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    let mut last = String::from("no clipboard tool found");
    for (cmd, args) in candidates {
        let child = Command::new(cmd)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                last = format!("{cmd}: {e}");
                continue;
            }
        };
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        if status.success() {
            return Ok(());
        }
        last = format!("{cmd} exited with {status}");
    }
    Err(last)
}

fn db_flag() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--db" {
            return args.next().map(PathBuf::from);
        }
        if let Some(p) = a.strip_prefix("--db=") {
            return Some(PathBuf::from(p));
        }
    }
    None
}

fn main() {
    let db_path = match resolve_db_path(db_flag()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("green-chains-app: {e:#}");
            std::process::exit(2);
        }
    };
    let poller = poller::Poller::new(db_path.clone());
    let poll_now = poller.poll_now.clone();
    let my_prs_now = poller.my_prs_now.clone();
    poller.spawn();
    // On unless the user unticked it; also on when the database cannot be
    // read yet, since that is the default.
    let keep_awake_on = Store::open(&db_path)
        .and_then(|s| s.keep_awake())
        .unwrap_or(true);
    let keep_awake_flag = Arc::new(AtomicBool::new(keep_awake_on));
    keep_awake::spawn(keep_awake_flag.clone());
    tauri::Builder::default()
        .manage(AppState {
            db_path,
            store: Mutex::new(None),
            poll_now,
            my_prs_now,
            keep_awake: keep_awake_flag,
        })
        .invoke_handler(tauri::generate_handler![
            board,
            wait_stats,
            dashboard,
            done_report,
            repo_feed,
            poll_repos_now,
            my_prs,
            review_prs,
            poll_my_prs_now,
            open_url,
            copy_text,
            keep_awake_state,
            set_keep_awake
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Green Chains app");
}
