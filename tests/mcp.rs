//! End to end: a real MCP client talks to the server over an in memory pipe.

use green_chains::{server::GreenChains, store::Store};
use rmcp::{ServiceExt, model::CallToolRequestParams};
use serde_json::{Value, json};

fn args(v: Value) -> serde_json::Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn text(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect()
}

#[tokio::test]
async fn tools_work_over_mcp() -> anyhow::Result<()> {
    let (server_io, client_io) = tokio::io::duplex(1 << 16);
    let server = tokio::spawn(async move {
        GreenChains::new(Store::open_in_memory()?)
            .serve(server_io)
            .await?
            .waiting()
            .await?;
        anyhow::Ok(())
    });
    let client = ().serve(client_io).await?;

    let tools = client.list_all_tools().await?;
    let names: Vec<_> = tools.iter().map(|t| t.name.to_string()).collect();
    for expected in [
        "open_thread",
        "add_bead",
        "close_bead",
        "finish_thread",
        "list_open_threads",
        "show_thread",
        "get_work_schedule",
        "set_work_schedule",
        "people_wait_stats",
        "search_threads",
        "set_resolution",
        "set_deadline",
        "watch_repo",
        "unwatch_repo",
        "repo_feed",
        "delete_thread",
        "set_category",
        "list_areas",
        "improvements_report",
        "set_slack_thread",
    ] {
        assert!(
            names.contains(&expected.to_string()),
            "missing {expected}: {names:?}"
        );
    }

    let r = client
        .call_tool(
            CallToolRequestParams::new("open_thread").with_arguments(args(json!({
                "title": "Fix public bucket",
                "type": "security",
                "source": "wiz",
                "refs": [{"kind": "wiz", "url": "https://app.wiz.io/issues/1"}]
            }))),
        )
        .await?;
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    let thread: Value = serde_json::from_str(&text(&r))?;
    let id = thread["id"].as_i64().unwrap();
    assert_eq!(thread["beads"][0]["title"], "Triage");

    let r = client
        .call_tool(
            CallToolRequestParams::new("add_bead").with_arguments(args(json!({
                "thread_id": id,
                "stage_key": "review",
                "status": "waiting",
                "people": [{"name": "Dana"}]
            }))),
        )
        .await?;
    assert_ne!(r.is_error, Some(true), "{}", text(&r));

    let r = client
        .call_tool(CallToolRequestParams::new("list_open_threads"))
        .await?;
    let list: Value = serde_json::from_str(&text(&r))?;
    assert_eq!(list["open"], 1);
    assert_eq!(list["threads"][0]["bead_title"], "Approval");
    assert_eq!(list["threads"][0]["waiting_on"][0], "Dana");

    // Errors come back as tool errors with a readable message.
    let r = client
        .call_tool(
            CallToolRequestParams::new("finish_thread").with_arguments(args(
                json!({"thread_id": id, "status": "maybe", "resolution": "x"}),
            )),
        )
        .await?;
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("done, dropped"), "{}", text(&r));

    // Closing without a resolution is refused.
    let r = client
        .call_tool(
            CallToolRequestParams::new("finish_thread")
                .with_arguments(args(json!({"thread_id": id, "status": "done"}))),
        )
        .await;
    let refused = match r {
        Ok(r) => r.is_error == Some(true),
        Err(_) => true,
    };
    assert!(refused, "finish_thread without a resolution must fail");

    // Fill up to the limit and check the message names the open threads.
    for i in 2..=7 {
        client
            .call_tool(
                CallToolRequestParams::new("open_thread")
                    .with_arguments(args(json!({"title": format!("Task {i}")}))),
            )
            .await?;
    }
    let r = client
        .call_tool(
            CallToolRequestParams::new("open_thread")
                .with_arguments(args(json!({"title": "One too many"}))),
        )
        .await?;
    assert_eq!(r.is_error, Some(true));
    let msg = text(&r);
    assert!(msg.contains("Open thread limit reached: 7 of 7"), "{msg}");
    assert!(msg.contains("Fix public bucket"), "{msg}");

    let r = client
        .call_tool(
            CallToolRequestParams::new("people_wait_stats")
                .with_arguments(args(json!({"days": 30}))),
        )
        .await?;
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    let stats: serde_json::Value = serde_json::from_str(&text(&r))?;
    assert_eq!(stats["days"], 30);
    assert!(stats["people"].is_array());

    client.cancel().await?;
    server.await??;
    Ok(())
}
