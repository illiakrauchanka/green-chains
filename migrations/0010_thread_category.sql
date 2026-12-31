-- What kind of work a thread was, and which system it touched, so the
-- Dashboard can show the real improvements of a period apart from routine
-- work.
--
--   category  toil         routine work that keeps things running: change a
--                          config, grant access, bump a version on request
--             improvement  a lasting change that makes a system better
--             NULL         not categorized yet (every thread from before this
--                          migration starts here)
--   area      free text, lower case, optionally two levels with a slash:
--             "kubernetes/argocd", "security", "aws/iam", or a repository
--             name. The Dashboard groups by the part before the slash.

ALTER TABLE threads ADD COLUMN category TEXT
    CHECK (category IS NULL OR category IN ('toil', 'improvement'));
ALTER TABLE threads ADD COLUMN area TEXT;

CREATE INDEX threads_category_closed ON threads (category, closed_at);
