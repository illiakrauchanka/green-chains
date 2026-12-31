use green_chains::store::{NewThread, Store, clean_area};

fn thread(title: &str, category: Option<&str>, area: Option<&str>) -> NewThread {
    NewThread {
        title: title.into(),
        category: category.map(Into::into),
        area: area.map(Into::into),
        ..Default::default()
    }
}

#[test]
fn areas_are_normalized() {
    assert_eq!(
        clean_area(Some(" Kubernetes / Argo CD "))
            .unwrap()
            .as_deref(),
        Some("kubernetes/argo-cd")
    );
    assert_eq!(clean_area(Some("  ")).unwrap(), None);
    assert!(clean_area(Some("a/b/c")).is_err());
}

#[test]
fn category_is_checked_and_settable() {
    let mut s = Store::open_in_memory().unwrap();
    assert!(s.open_thread(thread("Bad", Some("chores"), None)).is_err());
    let t = s
        .open_thread(thread("Rotate certs", Some("Toil"), Some("AWS/RDS")))
        .unwrap();
    assert_eq!(t.category.as_deref(), Some("toil"));
    assert_eq!(t.area.as_deref(), Some("aws/rds"));

    // Only the given field changes; an empty string clears.
    let t = s.set_category(t.id, Some("improvement"), None).unwrap();
    assert_eq!(t.category.as_deref(), Some("improvement"));
    assert_eq!(t.area.as_deref(), Some("aws/rds"));
    let t = s.set_category(t.id, None, Some("")).unwrap();
    assert_eq!(t.area, None);
    assert!(s.set_category(t.id, None, None).is_err());

    // Closed threads can be categorized too.
    s.finish_thread(t.id, "done", "Applied in prod").unwrap();
    let t = s.set_category(t.id, Some("toil"), Some("aws")).unwrap();
    assert_eq!(t.category.as_deref(), Some("toil"));
}

#[test]
fn dashboard_groups_by_area_and_period() {
    let dir = std::env::temp_dir().join(format!("gc-dash-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("db.sqlite");
    let _ = std::fs::remove_file(&path);
    let mut s = Store::open(&path).unwrap();

    let done = |s: &mut Store, t: NewThread| {
        let id = s.open_thread(t).unwrap().id;
        s.finish_thread(id, "done", "Done").unwrap();
        id
    };
    done(
        &mut s,
        thread(
            "ArgoCD sync waves",
            Some("improvement"),
            Some("kubernetes/argocd"),
        ),
    );
    done(
        &mut s,
        thread(
            "Ingress autoscaling",
            Some("improvement"),
            Some("kubernetes/ingress"),
        ),
    );
    done(
        &mut s,
        thread(
            "Bump ingress chart",
            Some("toil"),
            Some("kubernetes/ingress"),
        ),
    );
    done(
        &mut s,
        thread("Wiz policy", Some("improvement"), Some("security")),
    );
    done(&mut s, thread("Grant Grafana access", Some("toil"), None));
    done(&mut s, thread("Old thing", None, None));
    let old = done(
        &mut s,
        thread("Last year", Some("improvement"), Some("aws")),
    );
    let dropped = s
        .open_thread(thread("Nope", Some("improvement"), None))
        .unwrap()
        .id;
    s.finish_thread(dropped, "dropped", "Not needed").unwrap();
    s.open_thread(thread(
        "Karpenter",
        Some("improvement"),
        Some("kubernetes/karpenter"),
    ))
    .unwrap();
    drop(s);

    // Move one thread 60 days back.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE threads SET created_at = '2020-01-01T00:00:00.000Z', closed_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-60 days') WHERE id = ?1",
        [old],
    )
    .unwrap();
    drop(conn);
    let s = Store::open(&path).unwrap();

    let d = s.dashboard(Some(30)).unwrap();
    assert_eq!(d.totals.done, 6);
    assert_eq!(d.totals.improvements, 3);
    assert_eq!(d.totals.toil, 2);
    assert_eq!(d.totals.uncategorized, 1);
    assert_eq!(d.totals.dropped, 1);
    assert_eq!(d.totals.in_progress, 1);
    assert_eq!(d.totals.improvement_share, Some(60));
    assert_eq!(d.totals.areas_improved, 2);
    assert_eq!(d.areas[0].area, "kubernetes");
    assert_eq!(d.areas[0].improvements, 2);
    assert_eq!(d.areas[0].toil, 1);
    assert_eq!(d.areas[0].in_progress, 1);
    assert_eq!(d.areas[0].parts[0].area, "kubernetes/ingress");
    assert_eq!(d.areas.last().unwrap().area, "no area");
    assert_eq!(d.improvements.len(), 3);
    assert_eq!(d.in_progress[0].title, "Karpenter");
    assert_eq!(d.weeks.iter().map(|w| w.improvements).sum::<i64>(), 3);

    let all = s.dashboard(None).unwrap();
    assert_eq!(all.totals.improvements, 4);
    assert!(all.areas.iter().any(|a| a.area == "aws"));

    let areas = s.areas().unwrap();
    assert_eq!(areas[0].area, "kubernetes/ingress");
    assert_eq!(areas[0].threads, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn slack_thread_is_set_replaced_and_found() {
    let mut s = Store::open_in_memory().unwrap();
    let t = s
        .open_thread(thread("Grafana access", Some("toil"), None))
        .unwrap();
    assert_eq!(t.slack_url, None);
    assert!(s.set_slack_thread(t.id, Some("not a link")).is_err());
    let a = "https://acme.slack.com/archives/C1/p1700000000000100";
    let b = "https://acme.slack.com/archives/C1/p1700000000000200";
    let t = s.set_slack_thread(t.id, Some(a)).unwrap();
    assert_eq!(t.slack_url.as_deref(), Some(a));
    let t = s.set_slack_thread(t.id, Some(b)).unwrap();
    assert_eq!(t.slack_url.as_deref(), Some(b));
    assert_eq!(t.refs.iter().filter(|r| r.kind == "slack").count(), 1);
    assert_eq!(s.find_by_ref(b).unwrap()[0].id, t.id);
    let t = s.set_slack_thread(t.id, None).unwrap();
    assert_eq!(t.slack_url, None);
}
