//! Checks the built in jargon list that the desktop app shows in its status
//! bar (app/ui/jargon.js): enough entries, four filled fields each, no
//! duplicates, and phrases short enough for the bar.

use std::collections::HashSet;

fn entries() -> Vec<Vec<String>> {
    let src = include_str!("../app/ui/jargon.js");
    src.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("[\""))
        .map(|l| {
            let l = l.trim_end_matches(',');
            serde_json::from_str::<Vec<String>>(l).unwrap_or_else(|e| panic!("bad entry {l}: {e}"))
        })
        .collect()
}

#[test]
fn jargon_list_is_complete_and_clean() {
    let list = entries();
    assert!(list.len() >= 150, "only {} phrases", list.len());
    let mut seen = HashSet::new();
    for e in &list {
        assert_eq!(e.len(), 4, "phrase, meaning, when, example: {e:?}");
        assert!(e.iter().all(|s| !s.trim().is_empty()), "empty field: {e:?}");
        assert!(
            e.iter()
                .all(|s| !s.contains('\u{2014}') && !s.contains('\u{2013}')),
            "long dash in {e:?}"
        );
        assert!(
            e[0].chars().count() <= 30,
            "phrase too long for the bar: {}",
            e[0]
        );
        assert!(
            seen.insert(e[0].to_lowercase()),
            "duplicate phrase: {}",
            e[0]
        );
    }
}
