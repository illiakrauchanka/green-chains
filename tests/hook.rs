//! The hook subcommand, run as Claude Code runs it: event JSON on stdin,
//! JSON or nothing on stdout, always exit code 0.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use green_chains::store::{NewThread, RefInput, Store};
use serde_json::{Value, json};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "green-chains-hook-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run one hook; returns the additionalContext, or None for no output.
fn hook(db: &Path, event: &str, input: Value) -> Option<String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_green-chains-mcp"))
        .args(["hook", event, "--db"])
        .arg(db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "hook {event} failed: {out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    if stdout.trim().is_empty() {
        return None;
    }
    let v: Value = serde_json::from_str(&stdout).expect("hook output is JSON");
    Some(
        v["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_string(),
    )
}

#[test]
fn hooks_follow_a_session() {
    let dir = temp_dir("session");
    let db = dir.join("chains.db");

    // No database yet: session start still answers, and creates nothing.
    let ctx = hook(&db, "session-start", json!({"source": "startup"})).unwrap();
    assert!(ctx.contains("No threads are tracked yet"), "{ctx}");
    assert!(!db.exists());

    let mut store = Store::open(&db).unwrap();
    let thread = store
        .open_thread(NewThread {
            title: "Bump EKS to 1.31".into(),
            thread_type: Some("change".into()),
            refs: vec![RefInput {
                kind: "pr".into(),
                url: "https://github.com/acme/infra/pull/42".into(),
                label: None,
                summary: None,
            }],
            ..Default::default()
        })
        .unwrap();
    drop(store);

    let ctx = hook(&db, "session-start", json!({"source": "startup"})).unwrap();
    assert!(ctx.contains("1 of 7 threads open"), "{ctx}");
    assert!(ctx.contains("Bump EKS to 1.31"), "{ctx}");

    // A Bash call that is not tracked work prints nothing.
    let quiet = json!({
        "session_id": "s1",
        "cwd": dir,
        "tool_name": "Bash",
        "tool_input": {"command": "ls -la"},
        "tool_response": {"stdout": "", "stderr": ""}
    });
    assert_eq!(hook(&db, "post-bash", quiet), None);

    // Merging a PR that a thread already carries points at that thread.
    let merge = json!({
        "session_id": "s1",
        "cwd": dir,
        "tool_name": "Bash",
        "tool_input": {"command": "gh pr merge https://github.com/acme/infra/pull/42 --squash"},
        "tool_response": {"stdout": "Merged", "stderr": ""}
    });
    let ctx = hook(&db, "post-bash", merge).unwrap();
    assert!(ctx.contains("pull request merged"), "{ctx}");
    assert!(
        ctx.contains(&format!("already on thread #{}", thread.id)),
        "{ctx}"
    );

    // The turn ends without a bead: one nudge, then silence.
    let ctx = hook(
        &db,
        "stop",
        json!({"session_id": "s1", "stop_hook_active": false}),
    )
    .unwrap();
    assert!(
        ctx.contains("no Green Chains thread or bead was written"),
        "{ctx}"
    );
    assert_eq!(
        hook(
            &db,
            "stop",
            json!({"session_id": "s1", "stop_hook_active": false})
        ),
        None
    );

    // A push followed by a Green Chains write: nothing left to nudge.
    let push = json!({
        "session_id": "s1",
        "cwd": dir,
        "tool_name": "Bash",
        "tool_input": {"command": "git push origin main"},
        "tool_response": {"stdout": "", "stderr": ""}
    });
    assert!(hook(&db, "post-bash", push.clone()).is_some());
    assert_eq!(
        hook(
            &db,
            "post-tool",
            json!({"session_id": "s1", "tool_name": "mcp__plugin_green-chains_green-chains__add_bead"})
        ),
        None
    );
    assert_eq!(
        hook(
            &db,
            "stop",
            json!({"session_id": "s1", "stop_hook_active": false})
        ),
        None
    );

    // A read tool does not count as recording.
    assert!(hook(&db, "post-bash", push.clone()).is_some());
    hook(
        &db,
        "post-tool",
        json!({"session_id": "s1", "tool_name": "mcp__green-chains__list_open_threads"}),
    );

    // The session ends before the turn could stop: the next session hears of it once.
    assert_eq!(hook(&db, "session-end", json!({"session_id": "s1"})), None);
    let ctx = hook(&db, "session-start", json!({"source": "startup"})).unwrap();
    assert!(ctx.contains("not recorded on any thread"), "{ctx}");
    assert!(ctx.contains("git push"), "{ctx}");
    let ctx = hook(&db, "session-start", json!({"source": "startup"})).unwrap();
    assert!(!ctx.contains("not recorded on any thread"), "{ctx}");

    // Links in a prompt are checked against the tracker.
    let ctx = hook(
        &db,
        "prompt",
        json!({"prompt": "look at https://github.com/acme/infra/pull/42 and https://acme.slack.com/archives/C1/p123"}),
    )
    .unwrap();
    assert!(ctx.contains("is on thread #"), "{ctx}");
    assert!(
        ctx.contains("Not tracked yet: https://acme.slack.com/archives/C1/p123"),
        "{ctx}"
    );
    assert_eq!(hook(&db, "prompt", json!({"prompt": "hello"})), None);

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hooks_fail_open() {
    let dir = temp_dir("broken");
    let db = dir.join("chains.db");
    std::fs::write(&db, b"this is not sqlite").unwrap();

    // Bad JSON, an unknown event and a broken database all end quietly or
    // with a plain answer, and always with exit code 0 (checked in hook()).
    let mut child = Command::new(env!("CARGO_BIN_EXE_green-chains-mcp"))
        .args(["hook", "post-bash", "--db"])
        .arg(&db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"{not json").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(out.stdout.is_empty());

    assert_eq!(hook(&db, "no-such-event", json!({})), None);
    let ctx = hook(&db, "session-start", json!({})).unwrap();
    assert!(ctx.contains("No threads are tracked yet"), "{ctx}");

    std::fs::remove_dir_all(&dir).ok();
}
