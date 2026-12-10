-- Separate criterion options (shared, named choices such as "YES" or "N/A")
-- from scored criterion options (an option offered on a particular criterion,
-- with the score it carries there). The same option can then be scored
-- differently on different criteria and scorecards.

-- The existing per-criterion rows become the scored options.
ALTER TABLE criterion_options RENAME TO scored_criterion_options;

-- Shared options. Names are compared exactly (binary collation) because
-- review selections refer to options by name.
CREATE TABLE criterion_options (
    id         BIGINT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    name       VARCHAR(255) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL,
    created_at DATETIME        NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE KEY uq_criterion_option_name (name)
);

INSERT INTO criterion_options (name)
SELECT DISTINCT name COLLATE utf8mb4_bin FROM scored_criterion_options;

-- Point each scored option at its shared option, then drop the copied name.
ALTER TABLE scored_criterion_options ADD COLUMN option_id BIGINT UNSIGNED NULL AFTER criterion_id;

UPDATE scored_criterion_options s
JOIN criterion_options o ON o.name = s.name COLLATE utf8mb4_bin
SET s.option_id = o.id;

ALTER TABLE scored_criterion_options
    DROP INDEX uq_option_name,
    DROP COLUMN name,
    MODIFY option_id BIGINT UNSIGNED NOT NULL,
    ADD CONSTRAINT fk_scored_option FOREIGN KEY (option_id) REFERENCES criterion_options(id),
    ADD UNIQUE KEY uq_scored_option (criterion_id, option_id);
