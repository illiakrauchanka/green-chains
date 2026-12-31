-- Optional deadline for a thread, UTC RFC 3339 like every other time. A
-- deadline given as a plain date means the end of that working day in the
-- work schedule's time zone. Set it only when the user or the source names
-- a date; Green Chains never invents one.

ALTER TABLE threads ADD COLUMN due_at TEXT;
