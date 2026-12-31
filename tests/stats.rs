use chrono::{Duration, SecondsFormat, Utc};
use green_chains::store::{NewBead, NewThread, PersonInput, ScheduleUpdate, Store};

fn at(hours_ago: f64) -> String {
    (Utc::now() - Duration::seconds((hours_ago * 3600.0) as i64))
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn waiting_bead(title: &str, who: &str, started: String) -> NewBead {
    NewBead {
        title: Some(title.into()),
        status: Some("waiting".into()),
        started_at: Some(started),
        people: vec![PersonInput {
            name: who.into(),
            role: Some("waiting_on".into()),
        }],
        ..Default::default()
    }
}

/// Alex: 4h ten days ago and 2h three days ago. Boss: 1h ten days ago and
/// about 1h right now, still open. Wall clock time, so the numbers are exact.
fn sample() -> Store {
    let mut s = Store::open_in_memory().unwrap();
    s.set_work_schedule(ScheduleUpdate {
        enabled: Some(false),
        ..Default::default()
    })
    .unwrap();
    let d10 = 240.0;
    let a = s
        .open_thread(NewThread {
            title: "Bump EKS".into(),
            ..Default::default()
        })
        .unwrap();
    s.add_bead(
        a.id,
        waiting_bead("Peer approval", "Alex", at(d10)),
        false,
        None,
    )
    .unwrap();
    s.close_bead(a.id, "done", None, Some(&at(d10 - 4.0)))
        .unwrap();
    s.add_bead(
        a.id,
        waiting_bead("Management approval", "Boss", at(d10 - 4.0)),
        false,
        None,
    )
    .unwrap();
    s.close_bead(a.id, "done", None, Some(&at(d10 - 5.0)))
        .unwrap();
    s.finish_thread(a.id, "done", "Shipped").unwrap();

    let b = s
        .open_thread(NewThread {
            title: "Grafana access".into(),
            ..Default::default()
        })
        .unwrap();
    s.add_bead(b.id, waiting_bead("Review", "alex", at(72.0)), false, None)
        .unwrap();
    s.close_bead(b.id, "done", None, Some(&at(70.0))).unwrap();

    let c = s
        .open_thread(NewThread {
            title: "Rotate certs".into(),
            ..Default::default()
        })
        .unwrap();
    s.add_bead(c.id, waiting_bead("Approval", "Boss", at(1.0)), false, None)
        .unwrap();
    s
}

#[test]
fn people_sorted_by_total_wait_with_counts() {
    let s = sample();
    let st = s.wait_stats(None).unwrap();
    assert_eq!(st.people.len(), 2);
    let alex = &st.people[0];
    assert_eq!(alex.name.to_lowercase(), "alex");
    assert_eq!(alex.waits, 2);
    assert_eq!(alex.open_waits, 0);
    assert_eq!(alex.threads, 2);
    assert!(
        (alex.total_hours - 6.0).abs() < 0.05,
        "{}",
        alex.total_hours
    );
    assert!((alex.average_hours - 3.0).abs() < 0.05);
    assert!((alex.longest_hours - 4.0).abs() < 0.05);
    assert_eq!(alex.longest_wait.bead_title, "Peer approval");
    assert_eq!(alex.longest_wait.thread_title, "Bump EKS");
    // Its beads, longest first.
    let titles: Vec<_> = alex.beads.iter().map(|b| b.bead_title.as_str()).collect();
    assert_eq!(titles, vec!["Peer approval", "Review"]);

    let boss = &st.people[1];
    assert_eq!(boss.waits, 2);
    assert_eq!(boss.open_waits, 1);
    assert!(
        (boss.total_hours - 2.0).abs() < 0.05,
        "{}",
        boss.total_hours
    );
    assert!(boss.beads.iter().any(|b| b.open && b.ended_at.is_none()));
}

#[test]
fn a_period_counts_only_waits_inside_it() {
    let s = sample();
    let st = s.wait_stats(Some(7)).unwrap();
    assert_eq!(st.days, Some(7));
    assert!(st.since.is_some());
    let alex = st
        .people
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case("alex"))
        .unwrap();
    assert_eq!(alex.waits, 1);
    assert!((alex.total_hours - 2.0).abs() < 0.05);
    let boss = st
        .people
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case("boss"))
        .unwrap();
    assert_eq!(boss.waits, 1);
    assert_eq!(boss.open_waits, 1);
    assert!((boss.total_hours - 1.0).abs() < 0.05);
    // Alex still waited longest in total.
    assert!(st.people[0].name.eq_ignore_ascii_case("alex"));
}

#[test]
fn a_wait_that_started_before_the_period_counts_from_its_start() {
    let mut s = Store::open_in_memory().unwrap();
    s.set_work_schedule(ScheduleUpdate {
        enabled: Some(false),
        ..Default::default()
    })
    .unwrap();
    let t = s
        .open_thread(NewThread {
            title: "Long one".into(),
            ..Default::default()
        })
        .unwrap();
    // Open for 10 days, but a 1 day period counts only 24 hours of it.
    s.add_bead(
        t.id,
        waiting_bead("Approval", "dana", at(240.0)),
        false,
        None,
    )
    .unwrap();
    let st = s.wait_stats(Some(1)).unwrap();
    assert!((st.people[0].total_hours - 24.0).abs() < 0.05);
    let all = s.wait_stats(None).unwrap();
    assert!((all.people[0].total_hours - 240.0).abs() < 0.05);
}

#[test]
fn nobody_waited_means_an_empty_list() {
    let s = Store::open_in_memory().unwrap();
    let st = s.wait_stats(Some(30)).unwrap();
    assert!(st.people.is_empty());
    let j = serde_json::to_value(&st).unwrap();
    assert_eq!(j["days"], 30);
    assert!(j["time_basis"].is_string());
}
