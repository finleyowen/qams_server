-- Optional display colours for criterion options (CSS hex, e.g. '#16a34a').
-- Both are NULL when the option has no colours of its own.
ALTER TABLE criterion_options
    ADD COLUMN bg_color   CHAR(7) NULL AFTER name,
    ADD COLUMN text_color CHAR(7) NULL AFTER bg_color;
