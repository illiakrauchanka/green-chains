-- Work in progress limit: at most N open threads at a time.
--
-- The limit lives in settings under max_open_threads (7 by default).
-- When the limit is reached, opening a new thread, or reopening a closed
-- one, is rejected until another thread is done or dropped. Closing one
-- thread and opening its replacement in the same transaction works, since
-- the check counts open threads at the moment of each statement.
--
-- Change the limit:   UPDATE settings SET value = '10' WHERE key = 'max_open_threads';
-- Turn it off:        DELETE FROM settings WHERE key = 'max_open_threads';
-- Lowering the limit below the current number of open threads keeps the
-- existing ones and only blocks new ones until enough are closed.

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT, WITHOUT ROWID;

INSERT INTO settings (key, value) VALUES ('max_open_threads', '7');

CREATE TRIGGER threads_open_limit_on_insert
BEFORE INSERT ON threads
WHEN NEW.status = 'open'
 AND (SELECT count(*) FROM threads WHERE status = 'open')
     >= (SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'max_open_threads')
BEGIN
    SELECT RAISE(ABORT, 'open thread limit reached: finish or drop a thread first');
END;

CREATE TRIGGER threads_open_limit_on_reopen
BEFORE UPDATE OF status ON threads
WHEN NEW.status = 'open'
 AND OLD.status <> 'open'
 AND (SELECT count(*) FROM threads WHERE status = 'open')
     >= (SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'max_open_threads')
BEGIN
    SELECT RAISE(ABORT, 'open thread limit reached: finish or drop a thread first');
END;
