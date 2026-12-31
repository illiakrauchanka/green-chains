use green_chains::store::{BeadUpdate, NewBead, NewThread, PersonInput, RefInput, Store};
use serde_json::Value;

fn thread(title: &str, kind: Option<&str>) -> NewThread {
    NewThread {
        title: title.into(),
        thread_type: kind.map(Into::into),
        ..Default::default()
    }
}

fn board_json(s: &Store, closed: bool) -> Value {
    serde_json::to_value(s.board(closed).unwrap()).unwrap()
}

#[test]
fn empty_board_shows_all_slots_free() {
    let s = Store::open_in_memory().unwrap();
    let b = board_json(&s, false);
    assert_eq!(b["open"], 0);
    assert_eq!(b["limit"], 7);
    assert_eq!(b["slots_left"], 7);
    assert_eq!(b["include_closed"], false);
    assert_eq!(b["threads"].as_array().unwrap().len(), 0);
    assert!(b["time_basis"].as_str().unwrap().len() > 3);
    assert!(b["generated_at"].as_str().unwrap().ends_with('Z'));
}

#[test]
fn open_threads_keep_slot_order_and_carry_beads_and_waits() {
    let mut s = Store::open_in_memory().unwrap();
    let a = s.open_thread(thread("Bump EKS", Some("change"))).unwrap();
    let b = s.open_thread(thread("Wiz finding", None)).unwrap();
    s.add_bead(
        a.id,
        NewBead {
            title: Some("Peer approval".into()),
            refs: vec![RefInput {
                kind: "pr".into(),
                url: "https://example.com/pr/1".into(),
                label: Some("PR 1".into()),
                summary: None,
            }],
            ..Default::default()
        },
        true,
        Some("opened"),
    )
    .unwrap();
    s.update_bead(
        a.id,
        BeadUpdate {
            status: Some("waiting".into()),
            people: vec![PersonInput {
                name: "dana".into(),
                role: Some("waiting_on".into()),
            }],
            note: Some("pinged".into()),
            ..Default::default()
        },
    )
    .unwrap();

    let j = board_json(&s, false);
    assert_eq!(j["open"], 2);
    assert_eq!(j["slots_left"], 5);
    let threads = j["threads"].as_array().unwrap();
    // Oldest first, whatever waited longest.
    assert_eq!(threads[0]["id"], a.id);
    assert_eq!(threads[1]["id"], b.id);

    let t = &threads[0];
    assert_eq!(t["thread_type"], "change");
    assert_eq!(t["status"], "open");
    assert_eq!(t["waiting_on"][0], "dana");
    assert!(t["waited"].is_string());
    assert!(t["waited_wall"].is_string());
    let beads = t["beads"].as_array().unwrap();
    assert_eq!(beads.len(), 2);
    assert_eq!(beads[0]["status"], "done");
    assert_eq!(beads[1]["status"], "waiting");
    assert_eq!(beads[1]["title"], "Peer approval");
    assert_eq!(beads[1]["refs"][0]["url"], "https://example.com/pr/1");
    for b in beads {
        assert!(b["duration"].is_string());
        assert!(b["duration_wall"].is_string());
        assert!(b["hours"].is_number());
    }
    // A thread with no type has no badge and nothing waits on anyone.
    assert!(threads[1].get("thread_type").is_none());
    assert!(threads[1].get("waiting_on").is_none());
}

#[test]
fn closed_threads_only_when_asked_and_after_open_ones() {
    let mut s = Store::open_in_memory().unwrap();
    let a = s.open_thread(thread("Done one", None)).unwrap();
    let b = s.open_thread(thread("Still open", None)).unwrap();
    let c = s.open_thread(thread("Dropped one", None)).unwrap();
    s.finish_thread(a.id, "done", "Shipped").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    s.finish_thread(c.id, "dropped", "not needed").unwrap();

    let j = board_json(&s, false);
    let ids: Vec<i64> = j["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![b.id]);

    let j = board_json(&s, true);
    assert_eq!(j["include_closed"], true);
    assert_eq!(j["open"], 1);
    let threads = j["threads"].as_array().unwrap();
    let ids: Vec<i64> = threads.iter().map(|t| t["id"].as_i64().unwrap()).collect();
    // Open first, then closed newest first.
    assert_eq!(ids, vec![b.id, c.id, a.id]);
    assert_eq!(threads[1]["status"], "dropped");
    assert!(threads[1].get("waited").is_none());
}

#[test]
fn board_reads_a_database_file_written_elsewhere() {
    let dir = std::env::temp_dir().join(format!("gc-board-{}", std::process::id()));
    let path = dir.join("gc.db");
    let mut writer = Store::open(&path).unwrap();
    let reader = Store::open(&path).unwrap();
    assert_eq!(reader.board(false).unwrap().open, 0);
    writer
        .open_thread(thread("From the MCP server", None))
        .unwrap();
    // The app keeps one connection open and sees new writes.
    assert_eq!(reader.board(false).unwrap().open, 1);
    drop((writer, reader));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pr_summary_is_stored_and_the_same_link_fills_it_in() {
    let mut s = Store::open_in_memory().unwrap();
    let t = s.open_thread(thread("Bump EKS", Some("change"))).unwrap();
    let pr = |summary: Option<&str>| RefInput {
        kind: "pr".into(),
        url: "https://example.com/pr/7".into(),
        label: None,
        summary: summary.map(Into::into),
    };
    s.update_bead(
        t.id,
        BeadUpdate {
            refs: vec![pr(None)],
            ..Default::default()
        },
    )
    .unwrap();
    // Same url again with a summary: filled in, not duplicated.
    let shown = s
        .update_bead(
            t.id,
            BeadUpdate {
                refs: vec![pr(Some("  Bumps the EKS cluster from 1.30 to 1.31  "))],
                ..Default::default()
            },
        )
        .unwrap();
    let refs = &shown.beads[0].refs;
    assert_eq!(refs.len(), 1);
    assert_eq!(
        refs[0].summary.as_deref(),
        Some("Bumps the EKS cluster from 1.30 to 1.31")
    );
    // A later call without a summary keeps it.
    let shown = s
        .update_bead(
            t.id,
            BeadUpdate {
                refs: vec![pr(None)],
                ..Default::default()
            },
        )
        .unwrap();
    assert!(shown.beads[0].refs[0].summary.is_some());

    let j = board_json(&s, false);
    assert_eq!(
        j["threads"][0]["beads"][0]["refs"][0]["summary"],
        "Bumps the EKS cluster from 1.30 to 1.31"
    );
}

#[test]
fn missed_deadlines_count_open_late_and_closed_late_threads() {
    let mut s = Store::open_in_memory().unwrap();
    let late_open = s
        .open_thread(NewThread {
            title: "Late and open".into(),
            due: Some("2020-01-02".into()),
            ..Default::default()
        })
        .unwrap();
    let late_closed = s
        .open_thread(NewThread {
            title: "Closed late".into(),
            due: Some("2020-01-03".into()),
            ..Default::default()
        })
        .unwrap();
    s.finish_thread(late_closed.id, "done", "Shipped late")
        .unwrap();
    let in_time = s
        .open_thread(NewThread {
            title: "In time".into(),
            due: Some("2099-01-02".into()),
            ..Default::default()
        })
        .unwrap();
    s.finish_thread(in_time.id, "done", "Shipped").unwrap();
    s.open_thread(thread("No deadline", None)).unwrap();

    let j = board_json(&s, false);
    let ids: Vec<i64> = j["missed_deadlines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![late_open.id, late_closed.id]);
    assert_eq!(j["threads"][0]["overdue"], true);
}
