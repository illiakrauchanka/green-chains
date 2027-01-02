use green_chains::feed::NewEvent;
use green_chains::store::{NewBead, NewThread, PersonInput, RefInput, Store};

fn bead(title: &str, started_at: &str) -> NewBead {
    NewBead {
        title: Some(title.into()),
        started_at: Some(started_at.into()),
        ..Default::default()
    }
}

fn temp_db(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("gc-report-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("db.sqlite");
    (dir, db)
}

#[test]
fn only_done_work_by_local_day_newest_first() {
    let (dir, db) = temp_db("days");
    let mut s = Store::open(&db).unwrap();

    // Thread A: open MR on Dec 10 (Buenos Aires), then wait on a reviewer,
    // then merge on Dec 11 late evening local time (Dec 12 UTC).
    let a = s
        .open_thread(NewThread {
            title: "Bump EKS to 1.31".into(),
            area: Some("kubernetes".into()),
            category: Some("toil".into()),
            first_bead: Some(bead("Open MR", "2026-12-10T12:00:00Z")),
            ..Default::default()
        })
        .unwrap()
        .id;
    s.add_bead(
        a,
        NewBead {
            title: Some("Peer approval".into()),
            started_at: Some("2026-12-10T15:00:00Z".into()),
            people: vec![PersonInput {
                name: "Dana".into(),
                role: Some("waiting_on".into()),
            }],
            ..Default::default()
        },
        true,
        None,
    )
    .unwrap();
    // The approval bead closes when the merge bead starts: it waited on
    // Dana, so it is not the user's own work and stays out.
    s.add_bead(
        a,
        NewBead {
            title: Some("Merge MR".into()),
            started_at: Some("2026-12-11T20:00:00Z".into()),
            refs: vec![RefInput {
                kind: "mr".into(),
                url: "https://github.com/acme/infra/pull/7".into(),
                label: Some("!7".into()),
                summary: None,
            }],
            ..Default::default()
        },
        true,
        None,
    )
    .unwrap();
    s.close_bead(a, "done", None, Some("2026-12-12T01:30:00Z"))
        .unwrap();

    // Thread B: a skipped bead never counts.
    let b = s
        .open_thread(NewThread {
            title: "Not needed".into(),
            first_bead: Some(bead("Ask security", "2026-12-10T12:00:00Z")),
            ..Default::default()
        })
        .unwrap()
        .id;
    s.close_bead(b, "skipped", None, Some("2026-12-10T13:00:00Z"))
        .unwrap();

    // Merges in a watched repo: one by the user that a bead already links
    // to, one direct push by the user, one by someone else.
    let repo = s.watch_repo("https://github.com/acme/infra", None).unwrap();
    let ev = |id: &str, kind: &str, author: &str, url: &str, at: &str| NewEvent {
        kind: kind.into(),
        external_id: id.into(),
        title: format!("Event {id}"),
        author: Some(author.into()),
        merged_by: None,
        url: url.into(),
        happened_at: at.into(),
    };
    s.record_events(
        repo.id,
        &[
            ev(
                "7",
                "merge",
                "Me",
                "https://github.com/acme/infra/pull/7",
                "2026-12-12T01:20:00Z",
            ),
            ev(
                "abc",
                "push",
                "me",
                "https://github.com/acme/infra/commit/abc",
                "2026-12-11T14:00:00Z",
            ),
            ev(
                "8",
                "merge",
                "dana",
                "https://github.com/acme/infra/pull/8",
                "2026-12-11T15:00:00Z",
            ),
        ],
    )
    .unwrap();
    drop(s);
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute(
            "INSERT INTO my_pr_sources (host, base_url, login) VALUES ('github', 'https://github.com', 'me')",
            [],
        )
        .unwrap();
    }
    let s = Store::open(&db).unwrap();

    let r = s.done_report(Some("2026-12-12"), Some(3)).unwrap();
    assert_eq!(r.from, "2026-12-10");
    assert_eq!(r.to, "2026-12-12");
    let dates: Vec<&str> = r.days.iter().map(|d| d.date.as_str()).collect();
    // Dec 12 has nothing done in local time, so only two days, newest first.
    assert_eq!(dates, ["2026-12-11", "2026-12-10"]);

    let dec11 = &r.days[0];
    assert_eq!(dec11.threads.len(), 1);
    let t = &dec11.threads[0];
    assert_eq!(t.title, "Bump EKS to 1.31");
    assert!(!t.finished);
    let titles: Vec<&str> = t.beads.iter().map(|b| b.title.as_str()).collect();
    assert_eq!(titles, ["Merge MR"]);
    assert_eq!(t.beads[0].time, "22:30");
    assert_eq!(t.last_at, "22:30");
    // The merge of PR 7 is told once, on the bead; Dana's merge is not ours.
    assert_eq!(dec11.merges.len(), 1);
    assert_eq!(dec11.merges[0].kind, "push");
    assert_eq!(dec11.totals.beads_done, 1);
    assert_eq!(dec11.totals.pushes, 1);
    assert_eq!(dec11.totals.merges, 0);
    assert!(
        dec11
            .text
            .starts_with("Done on Fri 11 Dec 2026: 1 stage done, 1 direct push")
    );
    assert!(
        dec11
            .text
            .contains("  - Merge MR https://github.com/acme/infra/pull/7")
    );

    let dec10 = &r.days[1];
    let titles: Vec<&str> = dec10
        .threads
        .iter()
        .flat_map(|t| t.beads.iter().map(|b| b.title.as_str()))
        .collect();
    // Open MR only: the approval waited on Dana, Ask security was skipped.
    assert_eq!(titles, ["Open MR"]);
    assert_eq!(r.totals.beads_done, 2);
    assert!(r.text.contains("\n\nDone on Thu 10 Dec 2026"));

    // A single empty day.
    let empty = s.done_report(Some("2026-12-01"), None).unwrap();
    assert!(empty.days.is_empty());
    assert_eq!(empty.text, "Nothing done on Tue 1 Dec 2026");

    assert!(s.done_report(None, Some(0)).is_err());
    assert!(s.done_report(None, Some(400)).is_err());
    assert!(s.done_report(Some("tomorrow"), None).is_err());
    drop(s);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn finished_threads_show_today_and_dropped_do_not() {
    let mut s = Store::open_in_memory().unwrap();
    let t = s
        .open_thread(NewThread {
            title: "Rotate RDS certs".into(),
            area: Some("aws/rds".into()),
            ..Default::default()
        })
        .unwrap()
        .id;
    s.finish_thread(t, "done", "Applied in prod").unwrap();
    let d = s
        .open_thread(NewThread {
            title: "Old ask".into(),
            ..Default::default()
        })
        .unwrap()
        .id;
    s.finish_thread(d, "dropped", "No longer needed").unwrap();

    let r = s.done_report(None, None).unwrap();
    assert_eq!(r.days.len(), 1);
    let day = &r.days[0];
    assert_eq!(day.threads.len(), 1);
    assert_eq!(day.threads[0].title, "Rotate RDS certs");
    assert!(day.threads[0].finished);
    assert_eq!(
        day.threads[0].resolution.as_deref(),
        Some("Applied in prod")
    );
    assert_eq!(day.totals.threads_finished, 1);
    assert!(
        day.text
            .contains("- Rotate RDS certs (aws/rds): finished, Applied in prod")
    );
}
