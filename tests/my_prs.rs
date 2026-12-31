use chrono::{TimeZone, Utc};
use chrono_tz::America::Argentina::Buenos_Aires as BA;
use green_chains::my_prs::{NewMyPr, daily_due, github_ci, github_my_pr, gitlab_my_mr};
use green_chains::store::Store;
use serde_json::json;

fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

#[test]
fn daily_fetch_runs_at_eleven_local() {
    // 11:00 in Buenos Aires is 14:00 UTC.
    let at = |h, mi| BA.with_ymd_and_hms(2027, 1, 5, h, mi, 0).unwrap();
    // Never fetched: due at once.
    assert!(daily_due(None, at(9, 0), 11));
    // Fetched yesterday at 11: not due at 10:59, due at 11:00.
    let yesterday = utc(2027, 1, 4, 14, 0);
    assert!(!daily_due(Some(yesterday), at(10, 59), 11));
    assert!(daily_due(Some(yesterday), at(11, 0), 11));
    // Fetched today at 11:02: not due again today.
    assert!(!daily_due(Some(utc(2027, 1, 5, 14, 2)), at(18, 0), 11));
    // App was closed all yesterday: the missed fetch runs on start, even at 9.
    assert!(daily_due(Some(utc(2027, 1, 3, 14, 5)), at(9, 0), 11));
    // Opened at 15:00 after a fetch this morning at 9 (yesterday's slot): due.
    assert!(daily_due(Some(utc(2027, 1, 5, 12, 0)), at(15, 0), 11));
}

#[test]
fn parses_a_github_pr_with_reviews_and_ci() {
    let item = json!({
        "number": 42, "title": "Bump EKS", "html_url": "https://github.com/acme/infra/pull/42",
        "repository_url": "https://api.github.com/repos/acme/infra",
        "created_at": "2026-12-20T10:00:00Z", "updated_at": "2026-12-30T10:00:00Z", "draft": false
    });
    let pr = json!({
        "draft": false,
        "requested_reviewers": [{"login": "dana"}],
        "requested_teams": [{"slug": "platform"}]
    });
    let reviews = vec![
        json!({"user": {"login": "alex"}, "state": "CHANGES_REQUESTED"}),
        json!({"user": {"login": "alex"}, "state": "APPROVED"}),
        json!({"user": {"login": "max"}, "state": "COMMENTED"}),
        json!({"user": {"login": "olga"}, "state": "APPROVED"}),
        json!({"user": {"login": "olga"}, "state": "DISMISSED"}),
        json!({"user": {"login": "me"}, "state": "APPROVED"}),
    ];
    let ci = github_ci(
        Some(
            &json!({"check_runs": [{"status": "completed", "conclusion": "success"}, {"status": "in_progress"}]}),
        ),
        Some(&json!({"state": "pending", "total_count": 0})),
    );
    let p = github_my_pr(&item, Some(&pr), &reviews, ci, "me").unwrap();
    assert_eq!(p.repo, "acme/infra");
    assert_eq!(p.approved_by, vec!["alex"]);
    assert!(p.changes_by.is_empty());
    assert_eq!(p.waiting_on, vec!["dana", "team platform"]);
    assert_eq!(p.ci.as_deref(), Some("pending"));
    assert_eq!(p.review_state(), "waiting");
    assert_eq!(p.opened_at, "2026-12-20T10:00:00.000Z");
}

#[test]
fn github_ci_states() {
    assert_eq!(github_ci(None, None), None);
    assert_eq!(
        github_ci(
            Some(&json!({"check_runs": []})),
            Some(&json!({"state": "pending", "total_count": 0}))
        ),
        None
    );
    let fail = json!({"check_runs": [{"status": "completed", "conclusion": "failure"}]});
    assert_eq!(github_ci(Some(&fail), None).as_deref(), Some("failure"));
    let ok = json!({"check_runs": [{"status": "completed", "conclusion": "success"}, {"status": "completed", "conclusion": "skipped"}]});
    assert_eq!(github_ci(Some(&ok), None).as_deref(), Some("success"));
    let st = json!({"state": "error", "total_count": 1});
    assert_eq!(github_ci(Some(&ok), Some(&st)).as_deref(), Some("failure"));
}

#[test]
fn parses_a_gitlab_mr() {
    let mr = json!({
        "iid": 7, "title": "Draft: tune HPA", "web_url": "https://gitlab.acme.io/platform/tf/-/merge_requests/7",
        "references": {"full": "platform/tf!7"}, "created_at": "2026-12-28T09:00:00.000+03:00",
        "draft": true, "reviewers": [{"username": "dana"}, {"username": "alex"}],
        "head_pipeline": {"status": "failed"}, "detailed_merge_status": "not_approved"
    });
    let approvals = json!({"approved_by": [{"user": {"username": "alex"}}]});
    let p = gitlab_my_mr(&mr, Some(&approvals)).unwrap();
    assert_eq!(p.repo, "platform/tf");
    assert_eq!(p.number, 7);
    assert!(p.draft);
    assert_eq!(p.approved_by, vec!["alex"]);
    assert_eq!(p.waiting_on, vec!["dana"]);
    assert_eq!(p.ci.as_deref(), Some("failure"));
    assert_eq!(p.opened_at, "2026-12-28T06:00:00.000Z");
}

#[test]
fn stores_a_snapshot_per_host_oldest_first() {
    let dir = std::env::temp_dir().join(format!("gc-myprs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("t.db");
    let _ = std::fs::remove_file(&db);
    let mut s = Store::open(&db).unwrap();
    assert_eq!(s.my_prs_poll_hour().unwrap(), 11);
    let pr = |n: i64, at: &str| NewMyPr {
        repo: "acme/infra".into(),
        number: n,
        title: format!("PR {n}"),
        url: format!("https://github.com/acme/infra/pull/{n}"),
        opened_at: at.into(),
        ..Default::default()
    };
    s.replace_my_prs(
        "github",
        "https://github.com",
        "me",
        &[
            pr(2, "2026-12-29T00:00:00.000Z"),
            pr(1, "2026-12-01T00:00:00.000Z"),
        ],
    )
    .unwrap();
    let got = s.my_prs().unwrap();
    assert_eq!(
        got.prs.iter().map(|p| p.number).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(got.prs[0].review_state, "none");
    assert_eq!(got.sources[0].login.as_deref(), Some("me"));
    let src = vec![("github".to_string(), "https://github.com".to_string())];
    assert!(s.my_prs_last_polled(&src).unwrap().is_some());
    // A new fetch replaces the old rows; a failed one keeps them.
    s.replace_my_prs(
        "github",
        "https://github.com",
        "me",
        &[pr(3, "2026-12-30T00:00:00.000Z")],
    )
    .unwrap();
    s.mark_my_prs_error("github", "https://github.com", "HTTP 401")
        .unwrap();
    let got = s.my_prs().unwrap();
    assert_eq!(got.prs.len(), 1);
    assert_eq!(got.prs[0].number, 3);
    assert_eq!(got.sources[0].last_error.as_deref(), Some("HTTP 401"));
    s.set_my_prs_poll_hour(9).unwrap();
    assert_eq!(s.my_prs().unwrap().poll_hour, 9);
    assert!(s.set_my_prs_poll_hour(24).is_err());
}
