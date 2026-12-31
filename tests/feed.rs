use green_chains::feed::{
    NewEvent, github_commit_event, github_pr_event, gitlab_commit_event, gitlab_mr_event,
    parse_repo_ref,
};
use green_chains::store::Store;
use serde_json::json;

#[test]
fn repo_refs_parse_from_links_and_short_names() {
    let p = |s: &str, h: Option<&str>| parse_repo_ref(s, h).unwrap();
    assert_eq!(
        p("https://github.com/acme/infra", None),
        (
            "github".into(),
            "https://github.com".into(),
            "acme/infra".into()
        )
    );
    assert_eq!(p("acme/infra", None).1, "https://github.com");
    assert_eq!(
        p(
            "https://gitlab.acme.io/platform/devops/terraform/-/merge_requests",
            None
        ),
        (
            "gitlab".into(),
            "https://gitlab.acme.io".into(),
            "platform/devops/terraform".into()
        )
    );
    assert_eq!(
        p("git@gitlab.com:group/proj.git", None),
        (
            "gitlab".into(),
            "https://gitlab.com".into(),
            "group/proj".into()
        )
    );
    assert_eq!(p("group/sub/proj", Some("gitlab")).1, "https://gitlab.com");
    // A self hosted GitLab without "gitlab" in its name needs the host.
    assert!(parse_repo_ref("https://git.acme.io/a/b", None).is_err());
    assert_eq!(p("https://git.acme.io/a/b", Some("gitlab")).0, "gitlab");
    assert!(parse_repo_ref("https://github.com/acme", None).is_err());
    assert!(parse_repo_ref("acme/infra", Some("bitbucket")).is_err());
}

#[test]
fn github_and_gitlab_items_become_events() {
    let pr = json!({
        "number": 42, "title": "Bump EKS", "html_url": "https://github.com/acme/infra/pull/42",
        "user": {"login": "alex"}, "merged_by": {"login": "alex"},
        "merged_at": "2026-12-30T22:10:00Z"
    });
    let e = github_pr_event(&pr).unwrap();
    assert_eq!(e.kind, "merge");
    assert_eq!(e.external_id, "42");
    assert_eq!(e.merged_by.as_deref(), Some("alex"));
    assert_eq!(e.happened_at, "2026-12-30T22:10:00.000Z");
    assert!(github_pr_event(&json!({"number": 1, "html_url": "x", "merged_at": null})).is_none());

    let c = json!({
        "sha": "abc123", "html_url": "https://github.com/acme/infra/commit/abc123",
        "author": {"login": "dana"},
        "commit": {"message": "Hotfix ingress\n\nlong body", "committer": {"date": "2026-12-30T23:00:00Z"}}
    });
    let e = github_commit_event(&c).unwrap();
    assert_eq!(
        (e.kind.as_str(), e.title.as_str()),
        ("push", "Hotfix ingress")
    );

    let mr = json!({
        "iid": 7, "title": "Add runner", "web_url": "https://gitlab.acme.io/p/t/-/merge_requests/7",
        "author": {"username": "max"}, "merge_user": {"username": "olga"},
        "merged_at": "2026-12-30T21:00:00.000+03:00"
    });
    let e = gitlab_mr_event(&mr).unwrap();
    assert_eq!(e.merged_by.as_deref(), Some("olga"));
    assert_eq!(e.happened_at, "2026-12-30T18:00:00.000Z");

    let gc = json!({
        "id": "fff", "title": "Direct change", "web_url": "https://gitlab.acme.io/p/t/-/commit/fff",
        "author_name": "Max", "committer_name": "Max", "committed_date": "2026-12-30T20:00:00Z"
    });
    assert_eq!(gitlab_commit_event(&gc).unwrap().kind, "push");
}

#[test]
fn watched_repos_and_events_are_stored_once_and_flag_self_merges() {
    let mut s = Store::open_in_memory().unwrap();
    assert_eq!(s.poll_minutes().unwrap(), 30);
    let r = s.watch_repo("https://github.com/acme/infra", None).unwrap();
    let again = s.watch_repo("acme/infra", None).unwrap();
    assert_eq!(r.id, again.id, "watching twice keeps one entry");
    assert_eq!(r.api_base(), "https://api.github.com");
    let g = s
        .watch_repo("https://gitlab.acme.io/platform/terraform", None)
        .unwrap();
    assert_eq!(g.api_base(), "https://gitlab.acme.io/api/v4");
    assert_eq!(s.watched_repos().unwrap().len(), 2);

    let ev = |id: &str, kind: &str, a: &str, m: &str, at: &str| NewEvent {
        kind: kind.into(),
        external_id: id.into(),
        title: format!("change {id}"),
        author: Some(a.into()),
        merged_by: Some(m.into()),
        url: format!("https://github.com/acme/infra/pull/{id}"),
        happened_at: at.into(),
    };
    let batch = vec![
        ev("1", "merge", "alex", "Alex", "2026-12-30T10:00:00.000Z"),
        ev("2", "merge", "alex", "dana", "2026-12-30T11:00:00.000Z"),
        ev("abc", "push", "dana", "dana", "2026-12-30T12:00:00.000Z"),
    ];
    assert_eq!(s.record_events(r.id, &batch).unwrap(), 3);
    assert_eq!(s.record_events(r.id, &batch).unwrap(), 0, "no duplicates");
    s.mark_polled(r.id, Some("main"), None).unwrap();

    let feed = s.repo_feed(50).unwrap();
    let titles: Vec<_> = feed.events.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["change 1", "change 2", "change abc"],
        "oldest first"
    );
    assert!(feed.events[0].self_merged);
    assert!(!feed.events[1].self_merged);
    assert!(
        feed.events[2].self_merged,
        "a direct push counts as self merged"
    );
    assert_eq!(feed.events[0].repo, "acme/infra");
    assert_eq!(feed.repos[0].default_branch.as_deref(), Some("main"));
    assert_eq!(s.repo_feed(1).unwrap().events.len(), 1);

    s.mark_polled(g.id, None, Some("401 Unauthorized")).unwrap();
    let repos = s.watched_repos().unwrap();
    assert_eq!(repos[1].last_error.as_deref(), Some("401 Unauthorized"));

    let gone = s.unwatch_repo("acme/infra", None).unwrap();
    assert_eq!(gone.id, r.id);
    assert!(
        s.repo_feed(50).unwrap().events.is_empty(),
        "its events go too"
    );
    assert!(s.unwatch_repo("acme/infra", None).is_err());

    assert_eq!(s.set_poll_minutes(15).unwrap(), 15);
    assert_eq!(s.poll_minutes().unwrap(), 15);
    assert!(s.set_poll_minutes(1).is_err());
}
