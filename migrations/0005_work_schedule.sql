-- Working hours. Time on a bead counts only inside this schedule, the way
-- an SLA does: nights, weekends and days off drop out. Wall clock time is
-- still reported next to it.
--
-- Change it with the set_work_schedule tool, or by hand, for example:
--   UPDATE settings SET value = '10:00' WHERE key = 'work_start';
--   UPDATE settings SET value = '0' WHERE key = 'work_schedule_enabled';

INSERT INTO settings (key, value) VALUES
    ('work_schedule_enabled', '1'),
    ('work_time_zone',        'America/Argentina/Buenos_Aires'),
    ('work_days',             'mon,tue,wed,thu,fri'),
    ('work_start',            '09:00'),
    ('work_end',              '18:00');
