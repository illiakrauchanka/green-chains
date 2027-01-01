use green_chains::store::{
    BeadUpdate, LimitReached, NewBead, NewThread, PersonInput, RefInput, Store, human_duration,
};

fn thread(title: &str) -> NewThread {
    NewThread {
        title: title.into(),
        ..Default::default()
    }
}

fn bead(title: &str) -> NewBead {
    NewBead {
        title: Some(title.into()),
        ..Default::default()
    }
}

#[test]
fn migrations_apply_once_and_are_idempotent() {
    let dir = std::env::temp_dir().join(format!("gc-test-{}", std::process::id()));
    let path = dir.join("nested").join("gc.db");
    let s = Store::open(&path).unwrap();
    assert_eq!(s.schema_version().unwrap(), 12);
    assert_eq!(s.limit().unwrap(), Some(7));
    drop(s);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.schema_version().unwrap(), 12);
    assert_eq!(s.thread_types().unwrap().len(), 4);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typed_thread_starts_at_first_stage_and_walks_templates() {
    let mut s = Store::open_in_memory().unwrap();
    let t = s
        .open_thread(NewThread {
            title: "Bump EKS to 1.31".into(),
            thread_type: Some("change".into()),
            source: Some("ticket".into()),
            refs: vec![RefInput {
                kind: "ticket".into(),
                url: "https://jira.example/INFRA-1".into(),
                label: None,
                summary: None,
            }],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(t.beads.len(), 1);
    assert_eq!(t.beads[0].title, "Open PR");
    assert_eq!(t.beads[0].created_by, "claude");
    assert_eq!(t.suggested_next_stages.len(), 3);

    // No title: the next unused template is picked, and the head is closed.
    let t = s
        .add_bead(t.id, NewBead::default(), true, Some("PR 42 opened"))
        .unwrap();
    assert_eq!(t.beads.len(), 2);
    assert_eq!(t.beads[0].status, "done");
    assert!(t.beads[0].ended_at.is_some());
    assert_eq!(t.beads[0].notes.as_deref(), Some("PR 42 opened"));
    assert_eq!(t.beads[1].stage_key.as_deref(), Some("review"));

    // Jump to a named stage.
    let t = s
        .add_bead(
            t.id,
            NewBead {
                stage_key: Some("apply_prod".into()),
                ..Default::default()
            },
            true,
            None,
        )
        .unwrap();
    assert_eq!(t.beads[2].title, "Apply to prod");
    assert_eq!(
        t.suggested_next_stages
            .iter()
            .map(|s| s.key.as_str())
            .collect::<Vec<_>>(),
        ["mgmt_approval"]
    );
}

#[test]
fn free_beads_on_untyped_thread() {
    let mut s = Store::open_in_memory().unwrap();
    let t = s.open_thread(thread("Ask from Slack")).unwrap();
    assert!(t.beads.is_empty());
    let t = s.add_bead(t.id, bead("Clarify"), true, None).unwrap();
    let t = s.add_bead(t.id, bead("Do it"), true, None).unwrap();
    assert_eq!(
        t.beads
            .iter()
            .map(|b| b.status.as_str())
            .collect::<Vec<_>>(),
        ["done", "active"]
    );
    assert!(
        s.add_bead(t.id, NewBead::default(), true, None).is_err(),
        "untyped bead needs a title"
    );
    assert!(
        s.add_bead(t.id, bead("Extra"), false, None).is_err(),
        "open head blocks without close_current"
    );
}

#[test]
fn waiting_on_shows_in_open_list() {
    let mut s = Store::open_in_memory().unwrap();
    let a = s.open_thread(thread("A")).unwrap();
    s.add_bead(a.id, bead("Peer approval"), true, None).unwrap();
    s.update_bead(
        a.id,
        BeadUpdate {
            status: Some("waiting".into()),
            people: vec![PersonInput {
                name: "@dana".into(),
                role: Some("waiting_on".into()),
            }],
            note: Some("pinged in Slack".into()),
            ..Default::default()
        },
    )
    .unwrap();
    // Same person found again by a different spelling, not duplicated.
    s.update_bead(
        a.id,
        BeadUpdate {
            people: vec![PersonInput {
                name: "Dana".into(),
                role: Some("reviewer".into()),
            }],
            ..Default::default()
        },
    )
    .unwrap();

    let list = s.list_open().unwrap();
    assert_eq!(list.open, 1);
    assert_eq!(list.limit, Some(7));
    assert_eq!(list.slots_left, Some(6));
    let head = &list.threads[0];
    assert_eq!(head.bead_status.as_deref(), Some("waiting"));
    assert_eq!(head.waiting_on, vec!["dana".to_string()]);
    let shown = s.show_thread(a.id).unwrap();
    assert_eq!(shown.beads[0].people.len(), 2);
}

#[test]
fn close_bead_with_backfilled_time_and_guards() {
    let mut s = Store::open_in_memory().unwrap();
    let t = s.open_thread(thread("T")).unwrap();
    let t = s
        .add_bead(
            t.id,
            NewBead {
                title: Some("Review".into()),
                started_at: Some("2026-12-01T10:00:00+03:00".into()),
                ..Default::default()
            },
            true,
            None,
        )
        .unwrap();
    assert_eq!(t.beads[0].started_at, "2026-12-01T07:00:00.000Z");
    assert!(
        s.close_bead(t.id, "done", None, Some("2026-11-30T00:00:00Z"))
            .is_err(),
        "end before start"
    );
    assert!(s.close_bead(t.id, "maybe", None, None).is_err());
    let t = s
        .close_bead(t.id, "done", Some("approved"), Some("2026-12-03T11:00:00Z"))
        .unwrap();
    // Dec 1 04:00 to Dec 3 08:00 in Buenos Aires: two full working days.
    assert_eq!(t.beads[0].duration, "18h");
    assert_eq!(t.beads[0].duration_wall, "2d 4h");
    assert!(
        s.close_bead(t.id, "done", None, None).is_err(),
        "no open bead left"
    );
}

#[test]
fn finish_and_drop_close_the_head() {
    let mut s = Store::open_in_memory().unwrap();
    let a = s
        .open_thread(NewThread {
            title: "A".into(),
            thread_type: Some("ask".into()),
            ..Default::default()
        })
        .unwrap();
    let b = s
        .open_thread(NewThread {
            title: "B".into(),
            thread_type: Some("ask".into()),
            ..Default::default()
        })
        .unwrap();
    let a = s.finish_thread(a.id, "done", "shipped").unwrap();
    assert_eq!(a.status, "done");
    assert_eq!(a.beads[0].status, "done");
    assert_eq!(a.resolution.as_deref(), Some("shipped"));
    assert_eq!(a.beads[0].notes.as_deref(), Some("Thread done: shipped"));
    let b = s
        .finish_thread(b.id, "dropped", "no longer needed")
        .unwrap();
    assert_eq!(b.beads[0].status, "skipped");
    assert!(
        s.finish_thread(b.id, "done", "again").is_err(),
        "already closed"
    );
    assert!(
        s.add_bead(b.id, bead("x"), true, None).is_err(),
        "closed thread takes no beads"
    );
    assert_eq!(s.list_open().unwrap().open, 0);
}

#[test]
fn limit_of_seven_is_reported_with_open_threads() {
    let mut s = Store::open_in_memory().unwrap();
    let mut ids = vec![];
    for i in 1..=7 {
        ids.push(s.open_thread(thread(&format!("Task {i}"))).unwrap().id);
    }
    let e = s.open_thread(thread("Task 8")).unwrap_err();
    let limit = e
        .downcast_ref::<LimitReached>()
        .expect("LimitReached error");
    assert_eq!(limit.limit, 7);
    assert_eq!(limit.open.len(), 7);
    let msg = e.to_string();
    assert!(msg.contains("7 of 7"), "{msg}");
    assert!(msg.contains("Task 3"), "{msg}");

    // Nothing was written by the failed attempt.
    assert_eq!(s.list_open().unwrap().open, 7);

    s.finish_thread(ids[0], "dropped", "freeing a slot")
        .unwrap();
    s.open_thread(thread("Task 8")).unwrap();
    let e = s.reopen_thread(ids[0]).unwrap_err();
    assert!(e.downcast_ref::<LimitReached>().is_some());
}

#[test]
fn branches_and_refs_lookup() {
    let mut s = Store::open_in_memory().unwrap();
    let parent = s
        .open_thread(NewThread {
            title: "EKS upgrade".into(),
            thread_type: Some("change".into()),
            ..Default::default()
        })
        .unwrap();
    let head = parent.beads[0].id;
    let url = "https://example.slack.com/archives/C1/p1";
    let child = s
        .open_thread(NewThread {
            title: "IAM fix first".into(),
            parent_bead_id: Some(head),
            first_bead: Some(NewBead {
                title: Some("Open PR".into()),
                refs: vec![RefInput {
                    kind: "slack".into(),
                    url: url.into(),
                    label: None,
                    summary: None,
                }],
                ..Default::default()
            }),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(child.parent_thread.as_ref().unwrap().id, parent.id);
    assert_eq!(s.show_thread(parent.id).unwrap().branches[0].id, child.id);
    assert_eq!(s.find_by_ref(url).unwrap()[0].id, child.id);
    assert!(s.find_by_ref("https://nowhere").unwrap().is_empty());
    assert!(
        s.open_thread(NewThread {
            title: "x".into(),
            parent_bead_id: Some(9999),
            ..Default::default()
        })
        .is_err()
    );
}

#[test]
fn bad_inputs_are_rejected_cleanly() {
    let mut s = Store::open_in_memory().unwrap();
    assert!(s.open_thread(thread("  ")).is_err());
    let e = s
        .open_thread(NewThread {
            title: "x".into(),
            thread_type: Some("nope".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert!(e.to_string().contains("change"), "{e}");
    assert!(
        s.open_thread(NewThread {
            title: "x".into(),
            source: Some("email".into()),
            ..Default::default()
        })
        .is_err()
    );
    let e = s
        .open_thread(NewThread {
            title: "x".into(),
            refs: vec![RefInput {
                kind: "jira".into(),
                url: "u".into(),
                label: None,
                summary: None,
            }],
            ..Default::default()
        })
        .unwrap_err();
    assert!(e.to_string().contains("ref kind"), "{e}");
    assert_eq!(
        s.list_open().unwrap().open,
        0,
        "failed opens leave nothing behind"
    );
    assert!(s.show_thread(42).is_err());
}

#[test]
fn durations_read_well() {
    assert_eq!(human_duration(0.2), "12m");
    assert_eq!(human_duration(3.0), "3h");
    assert_eq!(human_duration(3.5), "3h 30m");
    assert_eq!(human_duration(48.0), "2d");
    assert_eq!(human_duration(52.0), "2d 4h");
}

#[test]
fn work_schedule_can_change_and_is_checked() {
    let mut s = Store::open_in_memory().unwrap();
    let w = s.work_schedule().unwrap();
    assert!(w.enabled);
    assert_eq!(w.time_zone, "America/Argentina/Buenos_Aires");
    assert_eq!(w.days, vec!["mon", "tue", "wed", "thu", "fri"]);
    assert_eq!((w.start.as_str(), w.end.as_str()), ("09:00", "18:00"));

    let w = s
        .set_work_schedule(green_chains::store::ScheduleUpdate {
            start: Some("10:00".into()),
            end: Some("19:30".into()),
            days: Some("mon-thu".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(w.days, vec!["mon", "tue", "wed", "thu"]);
    assert_eq!(w.hours_per_day, 9.5);
    assert_eq!(s.work_schedule().unwrap(), w);

    // A bad value changes nothing.
    assert!(
        s.set_work_schedule(green_chains::store::ScheduleUpdate {
            time_zone: Some("Nowhere/City".into()),
            ..Default::default()
        })
        .is_err()
    );
    assert_eq!(s.work_schedule().unwrap(), w);

    // Off: working time equals wall time.
    let t = s.open_thread(thread("T")).unwrap();
    let t = s
        .add_bead(
            t.id,
            NewBead {
                title: Some("Review".into()),
                started_at: Some("2026-12-03T12:00:00Z".into()),
                ..Default::default()
            },
            true,
            None,
        )
        .unwrap();
    let t = s
        .close_bead(t.id, "done", None, Some("2026-12-07T12:00:00Z"))
        .unwrap();
    // Thu 09:00 to Mon 09:00 local: Thursday 10:00 to 19:30 counts, Friday and the weekend do not.
    assert_eq!(t.beads[0].duration, "9h 30m");
    assert_eq!(t.beads[0].duration_wall, "4d");
    s.set_work_schedule(green_chains::store::ScheduleUpdate {
        enabled: Some(false),
        ..Default::default()
    })
    .unwrap();
    let t = s.show_thread(t.id).unwrap();
    assert_eq!(t.beads[0].duration, "4d");
    assert_eq!(t.time_basis, "wall clock time");
}

#[test]
fn finishing_needs_a_resolution_and_reopening_clears_it() {
    let mut s = Store::open_in_memory().unwrap();
    let t = s.open_thread(thread("Clarify ticket")).unwrap();
    let err = s.finish_thread(t.id, "dropped", "   ").unwrap_err();
    assert!(err.to_string().contains("resolution is required"), "{err}");
    assert_eq!(s.list_open().unwrap().open, 1, "still open after the error");

    let t = s
        .finish_thread(
            t.id,
            "dropped",
            " Resolved by the platform team without me ",
        )
        .unwrap();
    assert_eq!(
        t.resolution.as_deref(),
        Some("Resolved by the platform team without me")
    );
    let t = s.reopen_thread(t.id).unwrap();
    assert_eq!(t.status, "open");
    assert!(t.resolution.is_none());
}

#[test]
fn long_texts_are_refused_so_they_stay_short() {
    let mut s = Store::open_in_memory().unwrap();
    let t = s.open_thread(thread("Short texts")).unwrap();
    let long = "word ".repeat(40);
    let err = s.finish_thread(t.id, "done", &long).unwrap_err();
    assert!(err.to_string().contains("limit is 120"), "{err}");
    let err = s
        .add_bead(
            t.id,
            NewBead {
                title: Some("Review".into()),
                notes: Some("x".repeat(201)),
                ..Default::default()
            },
            true,
            None,
        )
        .unwrap_err();
    assert!(err.to_string().contains("limit is 200"), "{err}");
    s.add_bead(t.id, bead("Review"), true, None).unwrap();
    let err = s
        .update_bead(
            t.id,
            BeadUpdate {
                refs: vec![RefInput {
                    kind: "pr".into(),
                    url: "https://example.com/pr/1".into(),
                    label: None,
                    summary: Some(long.clone()),
                }],
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(err.to_string().contains("summary"), "{err}");
    // A short one is fine.
    s.finish_thread(t.id, "done", "Resolved by product team without me")
        .unwrap();
}

#[test]
fn resolution_can_be_set_later_on_the_same_closed_thread() {
    let mut s = Store::open_in_memory().unwrap();
    let t = s
        .open_thread(thread("Прадукт: не хапае адной кнопкі"))
        .unwrap();
    assert!(
        s.set_resolution(t.id, "too early").is_err(),
        "an open thread closes with finish_thread"
    );
    s.finish_thread(t.id, "done", "Shipped").unwrap();
    let t2 = s
        .set_resolution(t.id, "Прадукт вырашыў сам, без мяне")
        .unwrap();
    assert_eq!(t2.id, t.id);
    assert_eq!(
        t2.resolution.as_deref(),
        Some("Прадукт вырашыў сам, без мяне")
    );
    assert!(s.set_resolution(t.id, &"x".repeat(121)).is_err());
    assert!(s.set_resolution(t.id, "  ").is_err());
    // No second thread was made.
    assert_eq!(s.search_threads("кнопкі").unwrap().len(), 1);
}

#[test]
fn search_finds_open_and_closed_threads_by_title_in_any_case() {
    let mut s = Store::open_in_memory().unwrap();
    let a = s
        .open_thread(thread("Прадукт: не хапае адной кнопкі"))
        .unwrap();
    s.open_thread(thread("Bump EKS")).unwrap();
    s.finish_thread(a.id, "done", "Shipped").unwrap();
    let found = s.search_threads("ПРАДУКТ").unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, a.id);
    assert_eq!(found[0].status, "done");
    assert_eq!(s.search_threads("eks").unwrap().len(), 1);
    assert!(s.search_threads(" ").is_err());
}

#[test]
fn delete_needs_the_exact_title_and_removes_everything() {
    let mut s = Store::open_in_memory().unwrap();
    let keep = s.open_thread(thread("Duplicate")).unwrap();
    let dup = s.open_thread(thread("Duplicate")).unwrap();
    s.add_bead(
        dup.id,
        NewBead {
            title: Some("Clarify".into()),
            refs: vec![RefInput {
                kind: "ticket".into(),
                url: "https://jira.example/X-1".into(),
                label: None,
                summary: None,
            }],
            ..Default::default()
        },
        true,
        None,
    )
    .unwrap();
    assert!(s.delete_thread(dup.id, "Something else").is_err());
    assert_eq!(
        s.list_open().unwrap().open,
        2,
        "nothing deleted on a mismatch"
    );
    let gone = s.delete_thread(dup.id, " Duplicate ").unwrap();
    assert_eq!(gone.id, dup.id);
    assert!(s.show_thread(dup.id).is_err());
    assert!(
        s.find_by_ref("https://jira.example/X-1")
            .unwrap()
            .is_empty()
    );
    assert_eq!(s.show_thread(keep.id).unwrap().title, "Duplicate");
    assert!(
        s.delete_thread(dup.id, "Duplicate").is_err(),
        "already gone"
    );
}

#[test]
fn deadlines_belong_to_the_thread_and_flag_overdue() {
    let mut s = Store::open_in_memory().unwrap();
    // A plain date is the end of that working day, 18:00 Buenos Aires = 21:00 UTC.
    let t = s
        .open_thread(NewThread {
            title: "Grafana access".into(),
            due: Some("2099-01-06".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(t.due_at.as_deref(), Some("2099-01-06T21:00:00.000Z"));
    assert_eq!(t.due.as_deref(), Some("Tue 6 Jan 18:00"));
    assert!(!t.overdue);
    let head = &s.list_open().unwrap().threads[0];
    assert_eq!(head.due.as_deref(), Some("Tue 6 Jan 18:00"));

    let t = s.set_deadline(t.id, Some("2020-01-02T10:00:00Z")).unwrap();
    assert!(t.overdue);
    assert!(s.list_open().unwrap().threads[0].overdue);

    let t = s.set_deadline(t.id, None).unwrap();
    assert!(t.due_at.is_none() && !t.overdue);
    assert!(s.set_deadline(t.id, Some("next week")).is_err());

    s.finish_thread(t.id, "done", "Shipped").unwrap();
    assert!(
        s.set_deadline(t.id, Some("2099-01-06")).is_err(),
        "closed threads take no deadline"
    );
}

#[test]
fn keep_awake_is_on_by_default_and_remembers_an_untick() {
    let mut s = Store::open_in_memory().unwrap();
    assert!(s.keep_awake().unwrap());
    assert!(!s.set_keep_awake(false).unwrap());
    assert!(!s.keep_awake().unwrap());
    assert!(s.set_keep_awake(true).unwrap());
    assert!(s.keep_awake().unwrap());
}
