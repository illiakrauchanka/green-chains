-- Review requests: PRs and MRs of other people that wait on the user's
-- review, for the desktop app's NYA (Need Your Attention) tab. They live in
-- the same snapshot table as the user's own PRs, told apart by `kind`:
--   mine    the user's own open PRs and MRs (My PRs tab)
--   review  open PRs and MRs where the user is asked to review (NYA tab)
-- More kinds (for example assigned) can be added later without a schema
-- change, so there is no CHECK on kind. `author` is who opened the PR.
-- SQLite cannot change a UNIQUE constraint in place, so the table is rebuilt.

CREATE TABLE my_prs_new (
    id                INTEGER PRIMARY KEY,
    host              TEXT    NOT NULL,
    base_url          TEXT    NOT NULL,
    kind              TEXT    NOT NULL DEFAULT 'mine',
    repo              TEXT    NOT NULL,
    number            INTEGER NOT NULL,
    title             TEXT    NOT NULL,
    url               TEXT    NOT NULL,
    author            TEXT,
    draft             INTEGER NOT NULL DEFAULT 0 CHECK (draft IN (0, 1)),
    opened_at         TEXT    NOT NULL,
    updated_at        TEXT,
    review_state      TEXT    NOT NULL,
    approved_by       TEXT    NOT NULL DEFAULT '[]',
    changes_by        TEXT    NOT NULL DEFAULT '[]',
    waiting_on        TEXT    NOT NULL DEFAULT '[]',
    ci                TEXT,
    FOREIGN KEY (host, base_url) REFERENCES my_pr_sources (host, base_url) ON DELETE CASCADE,
    UNIQUE (host, base_url, kind, repo, number)
) STRICT;

INSERT INTO my_prs_new (id, host, base_url, kind, repo, number, title, url, draft,
    opened_at, updated_at, review_state, approved_by, changes_by, waiting_on, ci)
SELECT id, host, base_url, 'mine', repo, number, title, url, draft,
    opened_at, updated_at, review_state, approved_by, changes_by, waiting_on, ci
FROM my_prs;

DROP TABLE my_prs;
ALTER TABLE my_prs_new RENAME TO my_prs;
