-- My open PRs: the user's own open pull requests (GitHub) and merge
-- requests (GitLab), as last fetched by the desktop app. The app replaces
-- the rows of one host on every fetch, so this is a snapshot, not history.
-- The fetch runs once a day at my_prs_poll_hour (local clock of the
-- machine), or right away from the tab's Check now button.

CREATE TABLE my_pr_sources (
    host           TEXT NOT NULL CHECK (host IN ('github', 'gitlab')),
    -- Web base, for example https://github.com
    base_url       TEXT NOT NULL,
    -- The login the token belongs to, so "my" is whoever the token is.
    login          TEXT,
    last_polled_at TEXT,
    last_error     TEXT,
    PRIMARY KEY (host, base_url)
) STRICT;

CREATE TABLE my_prs (
    id                INTEGER PRIMARY KEY,
    host              TEXT    NOT NULL,
    base_url          TEXT    NOT NULL,
    -- owner/name or group/subgroup/project
    repo              TEXT    NOT NULL,
    number            INTEGER NOT NULL,
    title             TEXT    NOT NULL,
    url               TEXT    NOT NULL,
    draft             INTEGER NOT NULL DEFAULT 0 CHECK (draft IN (0, 1)),
    opened_at         TEXT    NOT NULL,
    updated_at        TEXT,
    -- changes_requested, waiting, approved or none
    review_state      TEXT    NOT NULL,
    -- JSON arrays of names
    approved_by       TEXT    NOT NULL DEFAULT '[]',
    changes_by        TEXT    NOT NULL DEFAULT '[]',
    waiting_on        TEXT    NOT NULL DEFAULT '[]',
    -- success, failure, pending or NULL when the PR has no checks
    ci                TEXT,
    FOREIGN KEY (host, base_url) REFERENCES my_pr_sources (host, base_url) ON DELETE CASCADE,
    UNIQUE (host, base_url, repo, number)
) STRICT;

INSERT INTO settings (key, value) VALUES ('my_prs_poll_hour', '11');
