-- One short plain sentence on what a PR or MR changes, for example
-- "Bumps the EKS cluster from 1.30 to 1.31". People skip long MR
-- descriptions, so the request message the app builds for a reviewer
-- carries this sentence instead. Usually set on pr and mr refs.

ALTER TABLE refs ADD COLUMN summary TEXT;
