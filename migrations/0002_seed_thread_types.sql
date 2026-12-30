-- Starter thread types and their usual stages. Edit freely; beads keep
-- their own title, so changing a template never rewrites history.

INSERT INTO thread_types (key, name, description) VALUES
    ('change',   'Infra change',     'A change that goes through a PR, approvals and a prod apply'),
    ('security', 'Security finding', 'A CISO ask, Wiz finding or CVE that needs a fix and verification'),
    ('ask',      'Slack ask',        'A question or small request that arrived in Slack');

INSERT INTO stage_templates (thread_type_id, position, key, name)
SELECT id, s.position, s.key, s.name
FROM thread_types
JOIN (
              SELECT 'change' AS type, 1 AS position, 'open_pr'       AS key, 'Open PR'               AS name
    UNION ALL SELECT 'change',   2, 'review',        'Peer approval'
    UNION ALL SELECT 'change',   3, 'mgmt_approval', 'Management approval'
    UNION ALL SELECT 'change',   4, 'apply_prod',    'Apply to prod'
    UNION ALL SELECT 'security', 1, 'triage',        'Triage'
    UNION ALL SELECT 'security', 2, 'open_pr',       'Open fix PR'
    UNION ALL SELECT 'security', 3, 'review',        'Approval'
    UNION ALL SELECT 'security', 4, 'apply_prod',    'Apply to prod'
    UNION ALL SELECT 'security', 5, 'verify',        'Verify finding closed'
    UNION ALL SELECT 'ask',      1, 'clarify',       'Clarify'
    UNION ALL SELECT 'ask',      2, 'do',            'Do it'
    UNION ALL SELECT 'ask',      3, 'confirm',       'Confirm with requester'
) AS s ON s.type = thread_types.key;
