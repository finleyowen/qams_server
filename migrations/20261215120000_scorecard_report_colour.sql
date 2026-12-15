-- Optional primary colour for a scorecard's reports (CSS hex, e.g. '#2563eb').
-- The report palette is generated from it; NULL keeps the default styling.
ALTER TABLE scorecards ADD COLUMN report_color CHAR(7) NULL AFTER default_period_days;
