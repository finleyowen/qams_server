#![allow(dead_code)]
use crate::{error::{AppError, Result}, models::*};
use sqlx::MySqlPool;
use std::collections::HashMap;
use qams_core::{Criterion, CriterionScore, Scorecard};

// ── Scorecards ────────────────────────────────────────────────────────────────

pub async fn list_scorecards(db: &MySqlPool) -> Result<Vec<ScorecardRow>> {
    Ok(sqlx::query_as!(
        ScorecardRow,
        "SELECT id, name, default_period_days, report_color, created_at FROM scorecards ORDER BY created_at DESC"
    ).fetch_all(db).await?)
}

pub async fn get_scorecard(db: &MySqlPool, id: u64) -> Result<ScorecardRow> {
    sqlx::query_as!(
        ScorecardRow,
        "SELECT id, name, default_period_days, report_color, created_at FROM scorecards WHERE id = ?",
        id
    ).fetch_optional(db).await?
    .ok_or(AppError::NotFound)
}

pub async fn insert_scorecard(db: &MySqlPool, name: &str, default_period_days: Option<u32>) -> Result<u64> {
    let result = sqlx::query!(
        "INSERT INTO scorecards (name, default_period_days) VALUES (?, ?)",
        name, default_period_days
    ).execute(db).await?;
    Ok(result.last_insert_id())
}

pub async fn update_scorecard_name(db: &MySqlPool, id: u64, name: &str, default_period_days: Option<u32>) -> Result<()> {
    sqlx::query!(
        "UPDATE scorecards SET name = ?, default_period_days = ? WHERE id = ?",
        name, default_period_days, id
    ).execute(db).await?;
    Ok(())
}

/// How many reviews and reports use a scorecard. Neither can be deleted in
/// the app, so a scorecard with either is kept.
pub async fn scorecard_usage(db: &MySqlPool, id: u64) -> Result<(u64, u64)> {
    let row = sqlx::query!(
        r#"SELECT (SELECT COUNT(*) FROM reviews WHERE scorecard_id = ?) AS "reviews!: i64",
                  (SELECT COUNT(*) FROM reports WHERE scorecard_id = ?) AS "reports!: i64""#,
        id, id
    ).fetch_one(db).await?;
    Ok((row.reviews as u64, row.reports as u64))
}

/// How many reviews an agent has.
pub async fn agent_review_count(db: &MySqlPool, id: u64) -> Result<u64> {
    let row = sqlx::query!(
        r#"SELECT COUNT(*) AS "count!: i64" FROM reviews WHERE agent_id = ?"#, id
    ).fetch_one(db).await?;
    Ok(row.count as u64)
}

pub async fn delete_scorecard(db: &MySqlPool, id: u64) -> Result<()> {
    sqlx::query!("DELETE FROM scorecards WHERE id = ?", id)
        .execute(db).await?;
    Ok(())
}

// ── Criteria ──────────────────────────────────────────────────────────────────

pub async fn list_criteria(db: &MySqlPool, scorecard_id: u64) -> Result<Vec<CriterionRow>> {
    Ok(sqlx::query_as!(
        CriterionRow,
        "SELECT id, scorecard_id, name, position, created_at
         FROM criteria WHERE scorecard_id = ? ORDER BY position ASC",
        scorecard_id
    ).fetch_all(db).await?)
}

pub async fn insert_criterion(
    db: &MySqlPool,
    scorecard_id: u64,
    name: &str,
    position: u32,
) -> Result<u64> {
    let result = sqlx::query!(
        "INSERT INTO criteria (scorecard_id, name, position) VALUES (?, ?, ?)",
        scorecard_id, name, position
    ).execute(db).await?;
    Ok(result.last_insert_id())
}

pub async fn delete_criteria_for_scorecard(db: &MySqlPool, scorecard_id: u64) -> Result<()> {
    sqlx::query!("DELETE FROM criteria WHERE scorecard_id = ?", scorecard_id)
        .execute(db).await?;
    Ok(())
}

// ── Criterion options ─────────────────────────────────────────────────────────

/// A criterion option with how many criteria offer it.
pub struct CriterionOptionUsage {
    pub option:          CriterionOptionRow,
    pub criterion_count: u64,
    /// Names of the scorecards using it, comma-separated, alphabetical.
    pub scorecards:      String,
}

// Option names use a binary collation (exact matching), which sqlx reads as
// bytes; queries CONVERT them back to text.

pub async fn list_criterion_options(db: &MySqlPool) -> Result<Vec<CriterionOptionUsage>> {
    let rows = sqlx::query!(
        r#"SELECT o.id, CONVERT(o.name USING utf8mb4) AS "name!: String",
                  o.bg_color, o.text_color, o.created_at,
                  COUNT(s.id) AS "criterion_count!: i64",
                  GROUP_CONCAT(DISTINCT sc.name ORDER BY sc.name SEPARATOR ', ') AS scorecards
           FROM criterion_options o
           LEFT JOIN scored_criterion_options s ON s.option_id = o.id
           LEFT JOIN criteria c ON c.id = s.criterion_id
           LEFT JOIN scorecards sc ON sc.id = c.scorecard_id
           GROUP BY o.id, o.name, o.bg_color, o.text_color, o.created_at
           ORDER BY o.name ASC"#
    ).fetch_all(db).await?;
    Ok(rows.into_iter().map(|r| CriterionOptionUsage {
        option:          CriterionOptionRow {
            id:         r.id,
            name:       r.name,
            bg_color:   r.bg_color,
            text_color: r.text_color,
            created_at: r.created_at,
        },
        criterion_count: r.criterion_count as u64,
        scorecards:      r.scorecards.unwrap_or_default(),
    }).collect())
}

pub async fn insert_criterion_option(db: &MySqlPool, name: &str) -> Result<u64> {
    let result = sqlx::query!("INSERT INTO criterion_options (name) VALUES (?)", name)
        .execute(db).await?;
    Ok(result.last_insert_id())
}

/// Deletes an option only if no criterion offers it; returns whether it did.
pub async fn delete_unused_criterion_option(db: &MySqlPool, id: u64) -> Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM criterion_options
         WHERE id = ? AND NOT EXISTS (SELECT 1 FROM scored_criterion_options WHERE option_id = ?)",
        id, id
    ).execute(db).await?;
    Ok(result.rows_affected() > 0)
}

pub async fn get_criterion_option(db: &MySqlPool, id: u64) -> Result<CriterionOptionRow> {
    sqlx::query_as!(
        CriterionOptionRow,
        r#"SELECT id, CONVERT(name USING utf8mb4) AS "name!: String", bg_color, text_color, created_at
           FROM criterion_options WHERE id = ?"#,
        id
    ).fetch_optional(db).await?
    .ok_or(AppError::NotFound)
}

/// One criterion that offers an option, with the score it gives it there.
pub struct OptionUse {
    pub scorecard_id:   u64,
    pub scorecard_name: String,
    pub criterion_name: String,
    /// One of: "points", "na", "autofail"
    pub score_type:     String,
    pub points:         Option<u32>,
}

impl OptionUse {
    /// e.g. "2 points", "Not applicable", "Autofail".
    pub fn score_label(&self) -> String {
        match (self.score_type.as_str(), self.points) {
            ("na", _)       => "Not applicable".into(),
            ("autofail", _) => "Autofail".into(),
            (_, Some(1))    => "1 point".into(),
            (_, p)          => format!("{} points", p.unwrap_or(0)),
        }
    }
}

/// Every criterion offering an option, by scorecard then criterion order.
pub async fn list_option_uses(db: &MySqlPool, option_id: u64) -> Result<Vec<OptionUse>> {
    let rows = sqlx::query!(
        "SELECT sc.id AS scorecard_id, sc.name AS scorecard_name, c.name AS criterion_name,
                s.score_type, s.points
         FROM scored_criterion_options s
         JOIN criteria c    ON c.id = s.criterion_id
         JOIN scorecards sc ON sc.id = c.scorecard_id
         WHERE s.option_id = ?
         ORDER BY sc.name ASC, c.position ASC",
        option_id
    ).fetch_all(db).await?;
    Ok(rows.into_iter().map(|r| OptionUse {
        scorecard_id:   r.scorecard_id,
        scorecard_name: r.scorecard_name,
        criterion_name: r.criterion_name,
        score_type:     r.score_type,
        points:         r.points,
    }).collect())
}

/// Updates an option's name and colours. Review selections store options by
/// name, so a rename also rewrites those selections, in the same transaction.
/// Returns how many reviews were updated.
pub async fn update_criterion_option(
    db: &MySqlPool,
    id: u64,
    new_name: &str,
    colors: Option<&OptionColors>,
) -> Result<u64> {
    let mut tx = db.begin().await?;

    let old_name = sqlx::query!(
        r#"SELECT CONVERT(name USING utf8mb4) AS "name!: String" FROM criterion_options WHERE id = ? FOR UPDATE"#,
        id
    ).fetch_optional(&mut *tx).await?
    .ok_or(AppError::NotFound)?
    .name;

    let (bg, text) = match colors {
        Some(c) => (Some(c.bg.as_str()), Some(c.text.as_str())),
        None    => (None, None),
    };
    sqlx::query!(
        "UPDATE criterion_options SET name = ?, bg_color = ?, text_color = ? WHERE id = ?",
        new_name, bg, text, id
    ).execute(&mut *tx).await?;

    let mut reviews_updated = 0;
    if old_name != new_name {
        // Selections map criterion name → option name; rewrite matching values.
        let reviews = sqlx::query!(
            r#"SELECT id, selections AS "selections: sqlx::types::Json<serde_json::Value>" FROM reviews FOR UPDATE"#
        ).fetch_all(&mut *tx).await?;
        for review in reviews {
            let mut selections = review.selections.0;
            let Some(map) = selections.as_object_mut() else { continue };
            let mut changed = false;
            for value in map.values_mut() {
                if value.as_str() == Some(old_name.as_str()) {
                    *value = serde_json::Value::String(new_name.to_string());
                    changed = true;
                }
            }
            if changed {
                sqlx::query!(
                    "UPDATE reviews SET selections = ? WHERE id = ?",
                    serde_json::to_string(&selections).unwrap_or_default(), review.id
                ).execute(&mut *tx).await?;
                reviews_updated += 1;
            }
        }
    }

    tx.commit().await?;
    Ok(reviews_updated)
}

/// Sets an option's colours, or clears them with `None`.
pub async fn update_criterion_option_colors(
    db: &MySqlPool,
    id: u64,
    colors: Option<&OptionColors>,
) -> Result<()> {
    let (bg, text) = match colors {
        Some(c) => (Some(c.bg.as_str()), Some(c.text.as_str())),
        None    => (None, None),
    };
    sqlx::query!(
        "UPDATE criterion_options SET bg_color = ?, text_color = ? WHERE id = ?",
        bg, text, id
    ).execute(db).await?;
    Ok(())
}

/// Colours of every coloured option, keyed by option name.
pub async fn option_colors(db: &MySqlPool) -> Result<HashMap<String, OptionColors>> {
    let rows = sqlx::query!(
        r#"SELECT CONVERT(name USING utf8mb4) AS "name!: String",
                  bg_color AS "bg_color!", text_color AS "text_color!"
           FROM criterion_options
           WHERE bg_color IS NOT NULL AND text_color IS NOT NULL"#
    ).fetch_all(db).await?;
    Ok(rows.into_iter()
        .map(|r| (r.name, OptionColors { bg: r.bg_color, text: r.text_color }))
        .collect())
}

/// The id of the option with this exact name, creating it if needed.
pub async fn criterion_option_id(conn: &mut sqlx::MySqlConnection, name: &str) -> Result<u64> {
    // LAST_INSERT_ID(id) makes an existing row's id the reported insert id.
    let result = sqlx::query!(
        "INSERT INTO criterion_options (name) VALUES (?)
         ON DUPLICATE KEY UPDATE id = LAST_INSERT_ID(id)",
        name
    ).execute(conn).await?;
    Ok(result.last_insert_id())
}

// ── Scored criterion options ──────────────────────────────────────────────────

pub async fn list_scored_options(db: &MySqlPool, criterion_id: u64) -> Result<Vec<ScoredCriterionOptionRow>> {
    Ok(sqlx::query_as!(
        ScoredCriterionOptionRow,
        r#"SELECT s.id, s.criterion_id, s.option_id, CONVERT(o.name USING utf8mb4) AS "name!",
                s.position, s.score_type, s.points, o.bg_color, o.text_color, s.created_at
         FROM scored_criterion_options s
         JOIN criterion_options o ON o.id = s.option_id
         WHERE s.criterion_id = ? ORDER BY s.position ASC"#,
        criterion_id
    ).fetch_all(db).await?)
}

pub async fn list_scored_options_for_scorecard(
    db: &MySqlPool,
    scorecard_id: u64,
) -> Result<Vec<ScoredCriterionOptionRow>> {
    Ok(sqlx::query_as!(
        ScoredCriterionOptionRow,
        r#"SELECT s.id, s.criterion_id, s.option_id, CONVERT(o.name USING utf8mb4) AS "name!",
                s.position, s.score_type, s.points, o.bg_color, o.text_color, s.created_at
         FROM scored_criterion_options s
         JOIN criterion_options o ON o.id = s.option_id
         JOIN criteria c ON c.id = s.criterion_id
         WHERE c.scorecard_id = ?
         ORDER BY c.position ASC, s.position ASC"#,
        scorecard_id
    ).fetch_all(db).await?)
}

/// Adds `name` (creating the option if new) to a criterion with its score.
pub async fn insert_scored_option(
    conn: &mut sqlx::MySqlConnection,
    criterion_id: u64,
    name: &str,
    position: u32,
    score_type: &str,
    points: Option<u32>,
) -> Result<u64> {
    let option_id = criterion_option_id(&mut *conn, name).await?;
    let result = sqlx::query!(
        "INSERT INTO scored_criterion_options (criterion_id, option_id, position, score_type, points)
         VALUES (?, ?, ?, ?, ?)",
        criterion_id, option_id, position, score_type, points
    ).execute(conn).await?;
    Ok(result.last_insert_id())
}

// ── Build qams_core::Scorecard from DB rows ───────────────────────────────────

/// Loads a fully-populated `qams_core::Scorecard` for the given scorecard ID.
/// Fires two queries (criteria + options for the whole scorecard) then
/// assembles the core type in memory.
pub async fn load_scorecard_core(db: &MySqlPool, scorecard_id: u64) -> Result<Scorecard> {
    let criterion_rows = list_criteria(db, scorecard_id).await?;
    let option_rows    = list_scored_options_for_scorecard(db, scorecard_id).await?;

    // Group options by criterion_id.
    let mut options_by_criterion: HashMap<u64, Vec<&ScoredCriterionOptionRow>> = HashMap::new();
    for opt in &option_rows {
        options_by_criterion.entry(opt.criterion_id).or_default().push(opt);
    }

    // Derive the global option order from the first criterion that has all
    // options — in practice all criteria share the same option column set,
    // so we collect distinct option names in position order across all rows.
    let mut option_order: Vec<String> = Vec::new();
    for opt in &option_rows {
        if !option_order.contains(&opt.name) {
            option_order.push(opt.name.clone());
        }
    }

    let mut criteria_map: HashMap<String, Criterion> = HashMap::new();
    let mut criterion_order: Vec<String> = Vec::new();

    for crit_row in &criterion_rows {
        criterion_order.push(crit_row.name.clone());

        let options: HashMap<String, CriterionScore> = options_by_criterion
            .get(&crit_row.id)
            .map(|opts| {
                opts.iter().map(|opt| {
                    let score = match opt.score_type.as_str() {
                        "na"       => CriterionScore::NotApplicable,
                        "autofail" => CriterionScore::Autofail,
                        _          => CriterionScore::Points(opt.points.unwrap_or(0)),
                    };
                    (opt.name.clone(), score)
                }).collect()
            })
            .unwrap_or_default();

        criteria_map.insert(crit_row.name.clone(), Criterion::new(options));
    }

    Ok(Scorecard::new(criteria_map, option_order, criterion_order))
}

// ── Agents ────────────────────────────────────────────────────────────────────

pub async fn list_agents(db: &MySqlPool) -> Result<Vec<AgentRow>> {
    Ok(sqlx::query_as!(
        AgentRow,
        r#"SELECT id, name, metadata AS "metadata: sqlx::types::Json<serde_json::Value>", created_at
           FROM agents ORDER BY name ASC"#
    ).fetch_all(db).await?)
}

pub async fn get_agent(db: &MySqlPool, id: u64) -> Result<AgentRow> {
    sqlx::query_as!(
        AgentRow,
        r#"SELECT id, name, metadata AS "metadata: sqlx::types::Json<serde_json::Value>", created_at
           FROM agents WHERE id = ?"#,
        id
    ).fetch_optional(db).await?
    .ok_or(AppError::NotFound)
}

pub async fn insert_agent(db: &MySqlPool, name: &str, metadata: &serde_json::Value) -> Result<u64> {
    let result = sqlx::query!(
        "INSERT INTO agents (name, metadata) VALUES (?, ?)",
        name, serde_json::to_string(metadata).unwrap_or_default()
    ).execute(db).await?;
    Ok(result.last_insert_id())
}

pub async fn delete_agent(db: &MySqlPool, id: u64) -> Result<()> {
    sqlx::query!("DELETE FROM agents WHERE id = ?", id)
        .execute(db).await?;
    Ok(())
}

// ── Reviews ───────────────────────────────────────────────────────────────────

pub async fn list_reviews_in_range(
    db: &MySqlPool,
    scorecard_id: u64,
    start_date: chrono::NaiveDate,
    end_date: chrono::NaiveDate,
) -> Result<Vec<ReviewRow>> {
    Ok(sqlx::query_as!(
        ReviewRow,
        r#"SELECT
            id, scorecard_id, agent_id, reviewer, date,
            selections AS "selections: sqlx::types::Json<serde_json::Value>",
            comments   AS "comments:   sqlx::types::Json<serde_json::Value>",
            score, adj_score, created_at
           FROM reviews
           WHERE scorecard_id = ? AND date BETWEEN ? AND ?
           ORDER BY date ASC"#,
        scorecard_id, start_date, end_date
    ).fetch_all(db).await?)
}

pub async fn get_review(db: &MySqlPool, id: u64) -> Result<ReviewRow> {
    sqlx::query_as!(
        ReviewRow,
        r#"SELECT
            id, scorecard_id, agent_id, reviewer, date,
            selections AS "selections: sqlx::types::Json<serde_json::Value>",
            comments   AS "comments:   sqlx::types::Json<serde_json::Value>",
            score, adj_score, created_at
           FROM reviews WHERE id = ?"#,
        id
    ).fetch_optional(db).await?
    .ok_or(AppError::NotFound)
}

pub async fn insert_review(
    db: &MySqlPool,
    scorecard_id: u64,
    agent_id: u64,
    reviewer: &str,
    date: chrono::NaiveDate,
    selections: &serde_json::Value,
    comments: &serde_json::Value,
    score: f64,
    adj_score: Option<f64>,
) -> Result<u64> {
    let result = sqlx::query!(
        "INSERT INTO reviews (scorecard_id, agent_id, reviewer, date, selections, comments, score, adj_score)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        scorecard_id, agent_id, reviewer, date,
        serde_json::to_string(selections).unwrap_or_default(),
        serde_json::to_string(comments).unwrap_or_default(),
        score, adj_score,
    ).execute(db).await?;
    Ok(result.last_insert_id())
}

// ── Reports ───────────────────────────────────────────────────────────────────

pub async fn list_reports(db: &MySqlPool) -> Result<Vec<ReportRow>> {
    Ok(sqlx::query_as!(
        ReportRow,
        "SELECT id, scorecard_id, label, start_date, end_date, accumulation_period, created_at
         FROM reports ORDER BY start_date DESC"
    ).fetch_all(db).await?)
}

pub async fn get_report(db: &MySqlPool, id: u64) -> Result<ReportRow> {
    sqlx::query_as!(
        ReportRow,
        "SELECT id, scorecard_id, label, start_date, end_date, accumulation_period, created_at
         FROM reports WHERE id = ?",
        id
    ).fetch_optional(db).await?
    .ok_or(AppError::NotFound)
}

pub async fn previous_reports(
    db: &MySqlPool,
    scorecard_id: u64,
    before_start_date: chrono::NaiveDate,
    limit: u32,
) -> Result<Vec<ReportRow>> {
    Ok(sqlx::query_as!(
        ReportRow,
        "SELECT id, scorecard_id, label, start_date, end_date, accumulation_period, created_at
         FROM reports
         WHERE scorecard_id = ? AND start_date < ?
         ORDER BY start_date DESC
         LIMIT ?",
        scorecard_id, before_start_date, limit
    ).fetch_all(db).await?)
}

pub async fn insert_report(
    db: &MySqlPool,
    scorecard_id: u64,
    label: &str,
    start_date: chrono::NaiveDate,
    end_date: chrono::NaiveDate,
    accumulation_period: Option<u32>,
) -> Result<u64> {
    let result = sqlx::query!(
        "INSERT INTO reports (scorecard_id, label, start_date, end_date, accumulation_period) VALUES (?, ?, ?, ?, ?)",
        scorecard_id, label, start_date, end_date, accumulation_period
    ).execute(db).await?;
    Ok(result.last_insert_id())
}

/// Returns how many previous reports exist for a scorecard before a given date.
/// Used to implement the "all available" accumulation period default.
pub async fn count_previous_reports(
    db: &MySqlPool,
    scorecard_id: u64,
    before_start_date: chrono::NaiveDate,
) -> Result<u32> {
    let row = sqlx::query!(
        "SELECT COUNT(*) as count FROM reports WHERE scorecard_id = ? AND start_date < ?",
        scorecard_id, before_start_date
    ).fetch_one(db).await?;
    Ok(row.count as u32)
}

/// Returns the end date of the most recent report for a given scorecard,
/// used to auto-fill the next report's start date.
pub async fn last_report_end_date(
    db: &MySqlPool,
    scorecard_id: u64,
) -> Result<Option<chrono::NaiveDate>> {
    let row = sqlx::query!(
        "SELECT end_date FROM reports WHERE scorecard_id = ? ORDER BY end_date DESC LIMIT 1",
        scorecard_id
    ).fetch_optional(db).await?;
    Ok(row.map(|r| r.end_date))
}
pub async fn count_reviews(db: &MySqlPool) -> Result<u64> {
    let row = sqlx::query!("SELECT COUNT(*) as count FROM reviews")
        .fetch_one(db).await?;
    Ok(row.count as u64)
}

// ── Grades ────────────────────────────────────────────────────────────────────

/// Grades for a scorecard, lowest `min_score` first.
pub async fn list_grades(db: &MySqlPool, scorecard_id: u64) -> Result<Vec<GradeRow>> {
    Ok(sqlx::query_as!(
        GradeRow,
        "SELECT id, scorecard_id, name, min_score, bg_color, text_color, created_at
         FROM grades WHERE scorecard_id = ? ORDER BY min_score ASC",
        scorecard_id
    ).fetch_all(db).await?)
}

pub async fn insert_grade(
    db: &MySqlPool,
    scorecard_id: u64,
    name: &str,
    min_score: f64,
    bg_color: &str,
    text_color: &str,
) -> Result<u64> {
    let result = sqlx::query!(
        "INSERT INTO grades (scorecard_id, name, min_score, bg_color, text_color) VALUES (?, ?, ?, ?, ?)",
        scorecard_id, name, min_score, bg_color, text_color
    ).execute(db).await?;
    Ok(result.last_insert_id())
}

pub async fn update_grade(
    db: &MySqlPool,
    scorecard_id: u64,
    id: u64,
    name: &str,
    min_score: f64,
    bg_color: &str,
    text_color: &str,
) -> Result<()> {
    sqlx::query!(
        "UPDATE grades SET name = ?, min_score = ?, bg_color = ?, text_color = ?
         WHERE id = ? AND scorecard_id = ?",
        name, min_score, bg_color, text_color, id, scorecard_id
    ).execute(db).await?;
    Ok(())
}

pub async fn delete_grade(db: &MySqlPool, scorecard_id: u64, id: u64) -> Result<()> {
    sqlx::query!("DELETE FROM grades WHERE id = ? AND scorecard_id = ?", id, scorecard_id)
        .execute(db).await?;
    Ok(())
}
