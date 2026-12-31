-- Why a thread closed, in one short sentence, for example "Resolved by the
-- platform team without me" or "Merged and applied in prod". finish_thread
-- requires it, so a closed thread always says how it ended. Threads closed
-- before this migration have none. Reopening a thread clears it.

ALTER TABLE threads ADD COLUMN resolution TEXT;
