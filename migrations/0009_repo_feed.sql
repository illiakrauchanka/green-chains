-- Repo feed: repositories to watch for merges and direct pushes to the
-- default branch, and what was seen there. The desktop app polls them with
-- read only tokens it finds on the machine (GITHUB_TOKEN, GITLAB_TOKEN, gh
-- or glab); tokens are never stored here.

CREATE TABLE watched_repos (
    id             INTEGER PRIMARY KEY,
    host           TEXT    NOT NULL CHECK (host IN ('github', 'gitlab')),
    -- Web base, for example https://github.com or https://gitlab.example.com
    base_url       TEXT    NOT NULL,
    -- owner/name on GitHub, group/subgroup/project on GitLab
    path           TEXT    NOT NULL,
    default_branch TEXT,
    last_polled_at TEXT,
    last_error     TEXT,
    created_at     TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (host, base_url, path)
) STRICT;

CREATE TABLE repo_events (
    id          INTEGER PRIMARY KEY,
    repo_id     INTEGER NOT NULL REFERENCES watched_repos (id) ON DELETE CASCADE,
    kind        TEXT    NOT NULL CHECK (kind IN ('merge', 'push')),
    -- PR or MR number for a merge, commit sha for a push
    external_id TEXT    NOT NULL,
    title       TEXT    NOT NULL,
    author      TEXT,
    merged_by   TEXT,
    self_merged INTEGER NOT NULL DEFAULT 0 CHECK (self_merged IN (0, 1)),
    url         TEXT    NOT NULL,
    happened_at TEXT    NOT NULL,
    seen_at     TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (repo_id, kind, external_id)
) STRICT;

CREATE INDEX repo_events_by_time ON repo_events (happened_at);

INSERT INTO settings (key, value) VALUES ('repo_poll_minutes', '30');
