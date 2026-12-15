-- ============================================================
-- QAMS sample data
-- Run after all migrations have been applied.
-- Can be loaded into a database that already has data: ids are
-- assigned by the database, and criterion options are looked up
-- by name (existing options, and their colours, are reused).
-- Running it twice adds a second copy of the scorecard, agents,
-- reviews and reports.
-- ============================================================

-- ── Scorecard ────────────────────────────────────────────────
INSERT INTO scorecards (name, default_period_days) VALUES ('My Scorecard 1', 7);
SET @scorecard = LAST_INSERT_ID();

-- ── Criteria ─────────────────────────────────────────────────
INSERT INTO criteria (scorecard_id, name, position) VALUES (@scorecard, 'Greeting', 0);
SET @greeting = LAST_INSERT_ID();
INSERT INTO criteria (scorecard_id, name, position) VALUES (@scorecard, 'Compliance', 1);
SET @compliance = LAST_INSERT_ID();
INSERT INTO criteria (scorecard_id, name, position) VALUES (@scorecard, 'Resolution', 2);
SET @resolution = LAST_INSERT_ID();
INSERT INTO criteria (scorecard_id, name, position) VALUES (@scorecard, 'Tone', 3);
SET @tone = LAST_INSERT_ID();

-- ── Criterion options (shared across criteria and scorecards) ──
-- Existing options with these names are kept as they are.
INSERT IGNORE INTO criterion_options (name) VALUES
  ('YES'), ('NO'), ('N/A'), ('GREAT'), ('GOOD'), ('POOR');

SET @yes   = (SELECT id FROM criterion_options WHERE name = 'YES');
SET @no    = (SELECT id FROM criterion_options WHERE name = 'NO');
SET @na    = (SELECT id FROM criterion_options WHERE name = 'N/A');
SET @great = (SELECT id FROM criterion_options WHERE name = 'GREAT');
SET @good  = (SELECT id FROM criterion_options WHERE name = 'GOOD');
SET @poor  = (SELECT id FROM criterion_options WHERE name = 'POOR');

-- ── Scored criterion options (what each option scores per criterion) ──
-- Greeting: YES(1) / NO(0) / N/A
INSERT INTO scored_criterion_options (criterion_id, option_id, position, score_type, points) VALUES
  (@greeting, @yes, 0, 'points', 1),
  (@greeting, @no,  1, 'points', 0),
  (@greeting, @na,  2, 'na',     NULL);

-- Compliance: YES(1) / NO — autofail / N/A
INSERT INTO scored_criterion_options (criterion_id, option_id, position, score_type, points) VALUES
  (@compliance, @yes, 0, 'points',   1),
  (@compliance, @no,  1, 'autofail', NULL),
  (@compliance, @na,  2, 'na',       NULL);

-- Resolution: GREAT(3) / GOOD(2) / POOR(1) / N/A
INSERT INTO scored_criterion_options (criterion_id, option_id, position, score_type, points) VALUES
  (@resolution, @great, 0, 'points', 3),
  (@resolution, @good,  1, 'points', 2),
  (@resolution, @poor,  2, 'points', 1),
  (@resolution, @na,    3, 'na',     NULL);

-- Tone: YES(1) / NO(0)
INSERT INTO scored_criterion_options (criterion_id, option_id, position, score_type, points) VALUES
  (@tone, @yes, 0, 'points', 1),
  (@tone, @no,  1, 'points', 0);

-- ── Agents ───────────────────────────────────────────────────
INSERT INTO agents (name, metadata) VALUES ('Alice Nguyen', '{"team": "Team A", "start_date": "2025-01-15"}');
SET @alice = LAST_INSERT_ID();
INSERT INTO agents (name, metadata) VALUES ('Ben Carter',   '{"team": "Team B", "start_date": "2025-03-01"}');
SET @ben = LAST_INSERT_ID();
INSERT INTO agents (name, metadata) VALUES ('Clara Singh',  '{"team": "Team A", "start_date": "2025-06-10"}');
SET @clara = LAST_INSERT_ID();

-- ── Reviews — Week 1 (2026-07-07 to 2026-07-13) ──────────────
-- Alice: perfect score
INSERT INTO reviews (scorecard_id, agent_id, reviewer, date, selections, comments, score) VALUES
  (@scorecard, @alice, 'QA Officer', '2026-07-09',
   '{"Greeting":"YES","Compliance":"YES","Resolution":"GREAT","Tone":"YES"}',
   '{}',
   1.0);

-- Ben: missed greeting, good resolution
INSERT INTO reviews (scorecard_id, agent_id, reviewer, date, selections, comments, score) VALUES
  (@scorecard, @ben, 'QA Officer', '2026-07-10',
   '{"Greeting":"NO","Compliance":"YES","Resolution":"GOOD","Tone":"YES"}',
   '{"Greeting":"Did not introduce himself"}',
   0.8333);

-- Clara: N/A on compliance, poor resolution
INSERT INTO reviews (scorecard_id, agent_id, reviewer, date, selections, comments, score) VALUES
  (@scorecard, @clara, 'QA Officer', '2026-07-11',
   '{"Greeting":"YES","Compliance":"N/A","Resolution":"POOR","Tone":"NO"}',
   '{"Resolution":"Customer issue was not resolved","Tone":"Sounded impatient"}',
   0.4);

-- Ben: second review, autofail on compliance
INSERT INTO reviews (scorecard_id, agent_id, reviewer, date, selections, comments, score) VALUES
  (@scorecard, @ben, 'QA Officer', '2026-07-12',
   '{"Greeting":"YES","Compliance":"NO","Resolution":"GOOD","Tone":"YES"}',
   '{"Compliance":"Failed to read mandatory disclosure"}',
   0.0);

-- ── Reviews — Week 2 (2026-07-14 to 2026-07-20) ──────────────
-- Alice: near-perfect
INSERT INTO reviews (scorecard_id, agent_id, reviewer, date, selections, comments, score) VALUES
  (@scorecard, @alice, 'QA Officer', '2026-07-15',
   '{"Greeting":"YES","Compliance":"YES","Resolution":"GOOD","Tone":"YES"}',
   '{}',
   0.8571);

-- Ben: improved, no autofail this week
INSERT INTO reviews (scorecard_id, agent_id, reviewer, date, selections, comments, score) VALUES
  (@scorecard, @ben, 'QA Officer', '2026-07-16',
   '{"Greeting":"YES","Compliance":"YES","Resolution":"GREAT","Tone":"YES"}',
   '{}',
   1.0);

-- Clara: improved tone, still struggling with resolution
INSERT INTO reviews (scorecard_id, agent_id, reviewer, date, selections, comments, score) VALUES
  (@scorecard, @clara, 'QA Officer', '2026-07-17',
   '{"Greeting":"YES","Compliance":"YES","Resolution":"POOR","Tone":"YES"}',
   '{"Resolution":"Escalated but did not follow up"}',
   0.6667);

-- Alice: second review this week with adjusted score
INSERT INTO reviews (scorecard_id, agent_id, reviewer, date, selections, comments, score, adj_score) VALUES
  (@scorecard, @alice, 'QA Officer', '2026-07-18',
   '{"Greeting":"YES","Compliance":"YES","Resolution":"GREAT","Tone":"YES"}',
   '{}',
   1.0, 0.95);

-- ── Reports ───────────────────────────────────────────────────
INSERT INTO reports (scorecard_id, label, start_date, end_date, accumulation_period) VALUES
  (@scorecard, 'Week 1', '2026-07-07', '2026-07-13', NULL),
  (@scorecard, 'Week 2', '2026-07-14', '2026-07-20', NULL);
