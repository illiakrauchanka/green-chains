-- An incident thread type, for outages and alerts that Claude helps
-- investigate. Its findings (metrics, logs, recent deploys, Terraform or
-- Terragrunt changes) go into bead notes as the investigation moves on.

INSERT INTO thread_types (key, name, description) VALUES
    ('incident', 'Incident', 'An outage or alert: find the cause, mitigate, fix and write it up');

INSERT INTO stage_templates (thread_type_id, position, key, name)
SELECT id, s.position, s.key, s.name
FROM thread_types
JOIN (
              SELECT 'incident' AS type, 1 AS position, 'triage' AS key, 'Triage and impact' AS name
    UNION ALL SELECT 'incident', 2, 'investigate', 'Find the cause'
    UNION ALL SELECT 'incident', 3, 'mitigate',    'Mitigate'
    UNION ALL SELECT 'incident', 4, 'fix',         'Permanent fix'
    UNION ALL SELECT 'incident', 5, 'postmortem',  'Postmortem'
) AS s ON s.type = thread_types.key;
