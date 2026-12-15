use askama::Template;
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderValue},
    response::{Html, IntoResponse, Response},
    Form,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

use qams_core::{Report, Review, Scorecard};
use crate::{db, error::{AppError, Result}, models::{grade_for, GradeRow, OptionColors, ReviewRow}, palette::Palette, AppState};
use rust_xlsxwriter::{Color, Format, FormatAlign, FormatBorder, Workbook, Worksheet};

// ── Shared presentation types ─────────────────────────────────────────────────

/// A link to a neighbouring page in a report's page sequence.
pub struct NavLink {
    pub href:  String,
    pub label: String,
}

/// Previous/next links for a report page. Pages run in the same order as the
/// Excel export's sheets: summary, agent index, then each agent.
pub struct ReportNav {
    pub prev: Option<NavLink>,
    pub next: Option<NavLink>,
}

/// Which page of a report is being shown, for building its `ReportNav`.
#[derive(PartialEq)]
enum ReportPage {
    Summary,
    AgentIndex,
    Agent(u64),
}

/// A column header in a cross-report table (summary or agent index).
pub struct ColLabel {
    pub label:      String,
    pub is_current: bool,
}

/// A data cell in a cross-report table.
pub struct TableCell {
    pub is_empty: bool,
    pub value:    f64,
    pub display:  String,
    /// The scorecard grade this score falls in, if the scorecard has grades.
    pub grade:    Option<GradeRow>,
}

impl TableCell {
    fn some(score: f64, grades: &[GradeRow]) -> Self {
        TableCell {
            is_empty: false,
            value:    score * 100.0,
            display:  format!("{:.0}%", score * 100.0),
            grade:    grade_for(grades, score).cloned(),
        }
    }
    fn none() -> Self {
        TableCell { is_empty: true, value: 0.0, display: String::new(), grade: None }
    }
}

/// A row in the overall summary table.
pub struct SummaryRow {
    pub criterion: String,
    pub cells:     Vec<TableCell>,
}

/// A row in the agent-report index table.
pub struct AgentIndexRow {
    pub agent_id:   u64,
    pub agent_name: String,
    pub cells:      Vec<TableCell>,
}

/// A report's span of review columns in the individual agent view.
pub struct ReportGroup {
    pub label:      String,
    pub span:       usize,
    pub is_current: bool,
}

/// A column header in the individual agent view.
pub struct ReviewHeader {
    pub date:          String,
    pub reviewer:      String,
    pub score_display: Option<String>,
    pub grade:         Option<GradeRow>,
}

/// A cell in the individual agent criterion table.
pub struct AgentCriterionCell {
    pub option:      String,
    pub css_class:   String,
    pub has_comment: bool,
    pub comment:     String,
    /// The selected option's own colours; when set they replace `css_class`.
    pub colors:      Option<OptionColors>,
}

/// A row in the individual agent criterion table.
pub struct AgentCriterionRow {
    pub criterion: String,
    pub cells:     Vec<AgentCriterionCell>,
}

// ── Templates ─────────────────────────────────────────────────────────────────

#[derive(Template)]
#[template(path = "reports_list.html")]
struct ListTemplate {
    reports: Vec<crate::models::ReportRow>,
}

/// Scorecard data enriched with the last report end date for auto-fill.
pub struct ScorecardWithLastReport {
    pub id:                  u64,
    pub name:                String,
    pub default_period_days: Option<u32>,
    /// ISO date string of most recent report end, or empty string.
    pub last_report_end:     String,
}

#[derive(Template)]
#[template(path = "reports_new.html")]
struct NewTemplate {
    scorecards: Vec<ScorecardWithLastReport>,
}

#[derive(Template)]
#[template(path = "reports_summary.html")]
struct SummaryTemplate {
    report_id:     u64,
    report_label:  String,
    column_labels: Vec<ColLabel>,
    rows:          Vec<SummaryRow>,
    grades:         Vec<GradeRow>,
    nav:                  ReportNav,
    /// Styling from the scorecard's report colour, if it has one.
    palette:              Option<Palette>,
}

#[derive(Template)]
#[template(path = "reports_agents.html")]
struct AgentIndexTemplate {
    report_id:     u64,
    report_label:  String,
    column_labels: Vec<ColLabel>,
    rows:          Vec<AgentIndexRow>,
    grades:         Vec<GradeRow>,
    nav:                  ReportNav,
    /// Styling from the scorecard's report colour, if it has one.
    palette:              Option<Palette>,
}

#[derive(Template)]
#[template(path = "reports_agent.html")]
struct AgentPageTemplate {
    report_id:      u64,
    report_label:   String,
    agent_name:     String,
    report_groups:  Vec<ReportGroup>,
    review_headers: Vec<ReviewHeader>,
    criterion_rows: Vec<AgentCriterionRow>,
    grades:         Vec<GradeRow>,
    nav:                  ReportNav,
    /// Styling from the scorecard's report colour, if it has one.
    palette:              Option<Palette>,
}

fn render<T: Template>(t: T) -> Result<impl IntoResponse> {
    t.render()
        .map(Html)
        .map_err(|e| AppError::Internal(format!("Template error: {e}")))
}

// ── Handlers ──────────────────────────────────────────────────────────────────

pub async fn list(State(state): State<AppState>) -> Result<impl IntoResponse> {
    let reports = db::list_reports(&state.db).await?;
    render(ListTemplate { reports })
}

pub async fn new_form(State(state): State<AppState>) -> Result<impl IntoResponse> {
    let scorecard_rows = db::list_scorecards(&state.db).await?;
    let mut scorecards = Vec::new();
    for sc in scorecard_rows {
        let last_end = db::last_report_end_date(&state.db, sc.id).await?
            .map(|d| d.to_string())
            .unwrap_or_default();
        scorecards.push(ScorecardWithLastReport {
            id:                  sc.id,
            name:                sc.name,
            default_period_days: sc.default_period_days,
            last_report_end:     last_end,
        });
    }
    render(NewTemplate { scorecards })
}

/// GET /reports/{id} — a report opens on its overall summary, the first page
/// (and first Excel sheet) of a report.
pub async fn show(Path(id): Path<u64>) -> impl IntoResponse {
    axum::response::Redirect::to(&format!("/reports/{id}/summary"))
}

pub async fn summary(
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<impl IntoResponse> {
    let (report, scorecard) = load_report_with_history(&state, id).await?;
    let grades = report_grades(&state, id).await?;
    let palette = report_palette(&state, id).await?;
    let nav = report_nav(id, &chain_agent_links(&state, &report).await?, ReportPage::Summary);
    let chain = report.report_chain();

    let column_labels: Vec<ColLabel> = chain.iter().map(|r| ColLabel {
        label:      r.label().to_string(),
        is_current: std::ptr::eq(*r, &report),
    }).collect();

    let rows: Vec<SummaryRow> = scorecard.criterion_order().iter().map(|crit| {
        let cells = chain.iter().map(|r| {
            match r.team_criterion_average(&scorecard, crit) {
                Some(avg) => TableCell::some(avg, &grades),
                None      => TableCell::none(),
            }
        }).collect();
        SummaryRow { criterion: crit.clone(), cells }
    }).collect();

    render(SummaryTemplate {
        report_id:    id,
        report_label: report.label().to_string(),
        column_labels,
        rows,
        grades,
        nav,
        palette,
    })
}

pub async fn agent_index(
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<impl IntoResponse> {
    let (report, _scorecard) = load_report_with_history(&state, id).await?;
    let grades = report_grades(&state, id).await?;
    let palette = report_palette(&state, id).await?;
    let nav = report_nav(id, &chain_agent_links(&state, &report).await?, ReportPage::AgentIndex);
    let chain = report.report_chain();

    let column_labels: Vec<ColLabel> = chain.iter().map(|r| ColLabel {
        label:      r.label().to_string(),
        is_current: std::ptr::eq(*r, &report),
    }).collect();

    // Collect all agents across the whole chain, in first-seen order.
    let mut all_agents: Vec<String> = Vec::new();
    for r in &chain {
        for agent in r.agents() {
            if !all_agents.iter().any(|a| a == agent) {
                all_agents.push(agent.to_string());
            }
        }
    }

    // Resolve agent names → DB ids for links.
    let agents_db = db::list_agents(&state.db).await?;
    let name_to_id: HashMap<&str, u64> = agents_db.iter()
        .map(|a| (a.name.as_str(), a.id))
        .collect();

    let rows: Vec<AgentIndexRow> = all_agents.iter().map(|agent| {
        let cells = chain.iter().map(|r| {
            match r.agent_average_score(agent) {
                Some(avg) => TableCell::some(avg, &grades),
                None      => TableCell::none(),
            }
        }).collect();
        AgentIndexRow {
            agent_id:   name_to_id.get(agent.as_str()).copied().unwrap_or(0),
            agent_name: agent.clone(),
            cells,
        }
    }).collect();

    render(AgentIndexTemplate {
        report_id:    id,
        report_label: report.label().to_string(),
        column_labels,
        rows,
        grades,
        nav,
        palette,
    })
}

pub async fn agent_page(
    State(state): State<AppState>,
    Path((id, agent_id)): Path<(u64, u64)>,
) -> Result<impl IntoResponse> {
    let (report, scorecard) = load_report_with_history(&state, id).await?;
    let grades = report_grades(&state, id).await?;
    let palette = report_palette(&state, id).await?;
    let nav = report_nav(id, &chain_agent_links(&state, &report).await?, ReportPage::Agent(agent_id));
    let agent = db::get_agent(&state.db, agent_id).await?;
    let agent_name = &agent.name;

    // Columns: every review for this agent in this report and the previous
    // reports shown alongside it, oldest report first, chronological within.
    let chain = report.report_chain();
    let mut report_groups: Vec<ReportGroup> = Vec::new();
    let mut agent_reviews: Vec<&Review> = Vec::new();
    for item in &chain {
        let reviews = item.agent_reviews(agent_name);
        if reviews.is_empty() {
            continue;
        }
        report_groups.push(ReportGroup {
            label:      item.label().to_string(),
            span:       reviews.len(),
            is_current: std::ptr::eq(*item, &report),
        });
        agent_reviews.extend(reviews);
    }

    let review_headers: Vec<ReviewHeader> = agent_reviews.iter().map(|r| {
        let score_pct = r.effective_score() * 100.0;
        ReviewHeader {
            date:          r.date().to_string(),
            reviewer:      r.reviewer().to_string(),
            score_display: Some(format!("{score_pct:.0}%")),
            grade:         grade_for(&grades, r.effective_score()).cloned(),
        }
    }).collect();

    let option_colors = db::option_colors(&state.db).await?;

    // Rows: one per criterion, cells in the same review order. Indexed by
    // review so a review that skipped a criterion leaves a gap rather than
    // shifting later selections under the wrong header.
    let criterion_rows: Vec<AgentCriterionRow> = scorecard.criterion_order().iter().map(|crit_name| {
        let crit = scorecard.criterion(crit_name);
        let max_pts = crit.map(|c| c.max_points()).unwrap_or(0);
        let cells: Vec<AgentCriterionCell> = agent_reviews.iter().map(|review| {
            let Some(option) = review.selection(crit_name) else {
                return AgentCriterionCell {
                    option:      "—".to_string(),
                    css_class:   "no-data".to_string(),
                    has_comment: false,
                    comment:     String::new(),
                    colors:      None,
                };
            };
            let css_class = crit
                .and_then(|c| c.option(option))
                .map(|score| match score {
                    qams_core::CriterionScore::Autofail       => "opt-autofail",
                    qams_core::CriterionScore::NotApplicable  => "opt-na",
                    qams_core::CriterionScore::Points(p) if *p == max_pts && max_pts > 0 => "opt-full",
                    _ => "",
                })
                .unwrap_or("")
                .to_string();

            let comment = review.comment(crit_name).unwrap_or("").trim().to_string();
            AgentCriterionCell {
                option:      option.to_string(),
                css_class,
                has_comment: !comment.is_empty(),
                comment,
                colors:      option_colors.get(option).cloned(),
            }
        }).collect();

        AgentCriterionRow { criterion: crit_name.clone(), cells }
    }).collect();

    render(AgentPageTemplate {
        report_id:      id,
        report_label:   report.label().to_string(),
        agent_name:     agent_name.clone(),
        report_groups,
        review_headers,
        criterion_rows,
        grades,
        nav,
        palette,
    })
}

/// GET /reports/{id}/export — the whole report (overall summary,
/// agent-report index and one sheet per agent) as a single Excel workbook.
pub async fn export(
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<impl IntoResponse> {
    let row                 = db::get_report(&state.db, id).await?;
    let (report, scorecard) = load_report_with_history(&state, id).await?;
    let grades              = db::list_grades(&state.db, row.scorecard_id).await?;
    let option_colors       = db::option_colors(&state.db).await?;

    let palette = Palette::for_scorecard(db::get_scorecard(&state.db, row.scorecard_id).await?.report_color.as_deref());

    let workbook_bytes = build_report_workbook(&report, &scorecard, &grades, &option_colors, palette.as_ref())?;
    let filename = sanitize_filename(&format!("{}-{}.xlsx", report.label().to_lowercase(), id));

    let mut response = Response::new(Body::from(workbook_bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            .map_err(|e| AppError::Internal(format!("Header error: {e}")))?,
    );
    Ok(response)
}

#[derive(Deserialize)]
pub struct GenerateForm {
    pub scorecard_id:        u64,
    pub label:               Option<String>,
    pub start_date:          String,
    pub end_date:            String,
    /// Stored as a plain string so we can handle the empty-string case that
    /// HTML forms submit when a number input is left blank.
    pub accumulation_period: Option<String>,
}

pub async fn generate(
    State(state): State<AppState>,
    Form(form): Form<GenerateForm>,
) -> Result<impl IntoResponse> {
    let start = chrono::NaiveDate::parse_from_str(&form.start_date, "%Y-%m-%d")
        .map_err(|_| AppError::BadRequest("Invalid start_date".into()))?;
    let end = chrono::NaiveDate::parse_from_str(&form.end_date, "%Y-%m-%d")
        .map_err(|_| AppError::BadRequest("Invalid end_date".into()))?;

    if end < start {
        return Err(AppError::BadRequest("end_date must be on or after start_date".into()));
    }

    let accumulation_period: Option<u32> = match form.accumulation_period.as_deref() {
        None | Some("") => None,
        Some(s) => Some(s.parse::<u32>()
            .map_err(|_| AppError::BadRequest("accumulation_period must be a positive integer".into()))?),
    };

    let label = form.label.as_deref().filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{}_to_{}", start, end));
    let id = db::insert_report(
        &state.db, form.scorecard_id, &label, start, end, accumulation_period,
    ).await?;

    Ok(axum::response::Redirect::to(&format!("/reports/{id}/summary")))
}

// ── Core assembly ─────────────────────────────────────────────────────────────

pub async fn load_report_with_history(state: &AppState, report_id: u64) -> Result<(Report, Scorecard)> {
    let row      = db::get_report(&state.db, report_id).await?;
    let scorecard = db::load_scorecard_core(&state.db, row.scorecard_id).await?;
    let agent_names = build_agent_name_map(state, row.scorecard_id).await?;

    let review_rows = db::list_reviews_in_range(
        &state.db, row.scorecard_id, row.start_date, row.end_date,
    ).await?;
    let reviews = review_rows_to_core(&review_rows, &agent_names);

    let limit = match row.accumulation_period {
        Some(n) => n,
        None    => db::count_previous_reports(&state.db, row.scorecard_id, row.start_date).await?,
    };

    let mut previous_reports = Vec::new();
    if limit > 0 {
        let prev_rows = db::previous_reports(
            &state.db, row.scorecard_id, row.start_date, limit,
        ).await?;
        for prev_row in &prev_rows {
            let prev_reviews = review_rows_to_core(
                &db::list_reviews_in_range(
                    &state.db, prev_row.scorecard_id, prev_row.start_date, prev_row.end_date,
                ).await?,
                &agent_names,
            );
            previous_reports.push(Report::new(
                prev_row.label.clone(),
                prev_row.start_date.to_string(),
                prev_row.end_date.to_string(),
                prev_reviews,
                vec![],
            ));
        }
        previous_reports.reverse(); // oldest first
    }

    Ok((Report::new(
        row.label.clone(),
        row.start_date.to_string(),
        row.end_date.to_string(),
        reviews,
        previous_reports,
    ), scorecard))
}

/// (id, name) of every agent with reviews in this report or the previous
/// reports shown alongside it, in first-seen order (oldest report first) —
/// the same order as the agent index rows and the Excel agent sheets.
async fn chain_agent_links(state: &AppState, report: &Report) -> Result<Vec<(u64, String)>> {
    let mut names: Vec<&str> = Vec::new();
    for item in report.report_chain() {
        for agent in item.agents() {
            if !names.contains(&agent) {
                names.push(agent);
            }
        }
    }
    let agents_db = db::list_agents(&state.db).await?;
    Ok(names.iter()
        .filter_map(|name| agents_db.iter().find(|a| a.name == *name))
        .map(|a| (a.id, a.name.clone()))
        .collect())
}

/// Previous/next links for `page`, following the Excel sheet order. The
/// summary's "previous" is the reports list; the last agent has no "next".
fn report_nav(report_id: u64, agents: &[(u64, String)], page: ReportPage) -> ReportNav {
    let base = format!("/reports/{report_id}");
    let mut pages: Vec<(ReportPage, NavLink)> = vec![
        (ReportPage::Summary,    NavLink { href: format!("{base}/summary"),  label: "Overall Summary".into() }),
        (ReportPage::AgentIndex, NavLink { href: format!("{base}/agents"),   label: "Agent-Review Index".into() }),
    ];
    for (id, name) in agents {
        pages.push((ReportPage::Agent(*id), NavLink { href: format!("{base}/agents/{id}"), label: name.clone() }));
    }

    // An agent page reached directly but not in the sequence (no reviews in
    // these reports) still gets a way back to the index.
    let Some(pos) = pages.iter().position(|(p, _)| *p == page) else {
        let (_, index) = pages.swap_remove(1);
        return ReportNav { prev: Some(index), next: None };
    };

    let mut links: Vec<Option<NavLink>> = pages.into_iter().map(|(_, link)| Some(link)).collect();
    let prev = if pos == 0 {
        Some(NavLink { href: "/reports".into(), label: "All reports".into() })
    } else {
        links[pos - 1].take()
    };
    let next = links.get_mut(pos + 1).and_then(Option::take);
    ReportNav { prev, next }
}

/// The palette from the report's scorecard colour, if it has one.
async fn report_palette(state: &AppState, report_id: u64) -> Result<Option<Palette>> {
    let row = db::get_report(&state.db, report_id).await?;
    let scorecard = db::get_scorecard(&state.db, row.scorecard_id).await?;
    Ok(Palette::for_scorecard(scorecard.report_color.as_deref()))
}

/// Grades of the scorecard a report was generated from, lowest first.
async fn report_grades(state: &AppState, report_id: u64) -> Result<Vec<GradeRow>> {
    let row = db::get_report(&state.db, report_id).await?;
    db::list_grades(&state.db, row.scorecard_id).await
}

async fn build_agent_name_map(state: &AppState, _scorecard_id: u64) -> Result<HashMap<u64, String>> {
    Ok(db::list_agents(&state.db).await?.into_iter().map(|a| (a.id, a.name)).collect())
}

fn review_rows_to_core(rows: &[ReviewRow], agent_names: &HashMap<u64, String>) -> Vec<Review> {
    rows.iter().map(|r| {
        let agent_name = agent_names.get(&r.agent_id)
            .cloned()
            .unwrap_or_else(|| format!("Agent {}", r.agent_id));

        let selections: HashMap<String, String> = r.selections.0.as_object()
            .map(|o| o.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect())
            .unwrap_or_default();

        let comments: HashMap<String, String> = r.comments.0.as_object()
            .map(|o| o.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect())
            .unwrap_or_default();

        Review::new(agent_name, r.reviewer.clone(), r.date.to_string(),
            selections, comments, r.score, r.adj_score, HashMap::new())
    }).collect()
}
// ── Excel export ──────────────────────────────────────────────────────────────

fn xlsx_err(e: rust_xlsxwriter::XlsxError) -> AppError {
    AppError::Internal(format!("Workbook error: {e}"))
}

fn build_report_workbook(
    report: &Report,
    scorecard: &Scorecard,
    grades: &[GradeRow],
    option_colors: &HashMap<String, OptionColors>,
    palette: Option<&Palette>,
) -> Result<Vec<u8>> {
    let mut workbook = Workbook::new();
    let style = SheetStyle::new(palette);
    let scores = ScoreFormats::new(grades, &style.cell);

    // Overall summary: criteria × reports
    let chain = report.report_chain();
    let summary = workbook.add_worksheet();
    summary.set_name("Overall Summary").map_err(xlsx_err)?;
    style.apply_tab(summary);
    let labels: Vec<&str> = chain.iter().map(|item| item.label()).collect();
    style.border_table(summary, 1 + scorecard.criterion_order().len() as u32, 1 + chain.len() as u16)?;
    style.write_header_row(summary, "Criterion", &labels)?;
    for (row, criterion) in scorecard.criterion_order().iter().enumerate() {
        style.write_row_label(summary, row as u32 + 1, criterion)?;
        for (col, item) in chain.iter().enumerate() {
            if let Some(avg) = item.team_criterion_average(scorecard, criterion) {
                scores.write(summary, row as u32 + 1, col as u16 + 1, avg)?;
            }
        }
    }

    // Agent-report index: agents × reports
    let mut agents: Vec<&str> = Vec::new();
    for item in &chain {
        for agent in item.agents() {
            if !agents.contains(&agent) {
                agents.push(agent);
            }
        }
    }

    let agent_index = workbook.add_worksheet();
    agent_index.set_name("Agent-Review Index").map_err(xlsx_err)?;
    style.apply_tab(agent_index);
    style.border_table(agent_index, 1 + agents.len() as u32, 1 + chain.len() as u16)?;
    style.write_header_row(agent_index, "Agent", &labels)?;
    for (row, agent) in agents.iter().enumerate() {
        style.write_row_label(agent_index, row as u32 + 1, agent)?;
        for (col, item) in chain.iter().enumerate() {
            if let Some(avg) = item.agent_average_score(agent) {
                scores.write(agent_index, row as u32 + 1, col as u16 + 1, avg)?;
            }
        }
    }

    // One sheet per agent with reviews anywhere in the report, i.e. in this
    // report or any previous report shown on the Summary and Agent Index.
    let mut used_names: HashSet<String> = ["Overall Summary", "Agent-Review Index"]
        .iter().map(|s| s.to_lowercase()).collect();
    for agent in &agents {
        let sheet_name = unique_sheet_name(agent, &mut used_names);
        let sheet = workbook.add_worksheet();
        sheet.set_name(&sheet_name).map_err(xlsx_err)?;
        style.apply_tab(sheet);
        // Oldest report first, each report's reviews chronological.
        let (reviews, labels): (Vec<&Review>, Vec<String>) = chain.iter()
            .flat_map(|item| item.agent_reviews(agent).into_iter().map(move |review| {
                (review, format!("{}: {}", item.label(), review.date()))
            }))
            .unzip();
        style.border_table(
            sheet,
            HEADER_ROWS + 1 + scorecard.criterion_order().len() as u32,
            pair_col(reviews.len()),
        )?;
        write_paired_headers(sheet, &style, "Criterion", &labels, "Selection", "Comment")?;

        let score_row = HEADER_ROWS;
        // The score row needs no label: it's the only numeric row. Keep the
        // cell styled as part of the header column.
        sheet.write_blank(score_row, 0, &style.row_label).map_err(xlsx_err)?;
        for (r, review) in reviews.iter().enumerate() {
            scores.write(sheet, score_row, pair_col(r), review.effective_score())?;
        }
        // Index by review rather than using `agent_criterion_selections`, so a
        // review that skipped a criterion leaves a gap instead of shifting
        // later selections into the wrong column.
        for (i, criterion) in scorecard.criterion_order().iter().enumerate() {
            let row = score_row + 1 + i as u32;
            style.write_row_label(sheet, row, criterion)?;
            for (r, review) in reviews.iter().enumerate() {
                let col = pair_col(r);
                if let Some(option) = review.selection(criterion) {
                    match option_colors.get(option) {
                        Some(colors) => {
                            let format = style.cell.clone()
                                .set_background_color(hex_color(&colors.bg))
                                .set_font_color(hex_color(&colors.text));
                            sheet.write_string_with_format(row, col, option, &format).map_err(xlsx_err)?;
                        }
                        None => style.write_text(sheet, row, col, option)?,
                    }
                }
                if let Some(comment) = non_empty(review.comment(criterion)) {
                    style.write_comment(sheet, row, col + 1, comment)?;
                }
            }
        }
    }

    workbook.save_to_buffer().map_err(xlsx_err)
}

/// Cell formats for percentage scores, one per grade (same order as the
/// grades) plus a plain one for scores below every grade or with no grades.
struct ScoreFormats<'a> {
    grades: &'a [GradeRow],
    graded: Vec<Format>,
    plain:  Format,
}

impl<'a> ScoreFormats<'a> {
    /// Scores are written as 0–100 and displayed like the HTML report ("85%").
    const NUM_FORMAT: &'static str = "0\"%\"";

    fn new(grades: &'a [GradeRow], cell: &Format) -> Self {
        let graded = grades.iter().map(|g| {
            cell.clone()
                .set_num_format(Self::NUM_FORMAT)
                .set_background_color(hex_color(&g.bg_color))
                .set_font_color(hex_color(&g.text_color))
        }).collect();
        ScoreFormats { grades, graded, plain: cell.clone().set_num_format(Self::NUM_FORMAT) }
    }

    /// Writes a score given as a fraction (0.0–1.0), coloured by its grade.
    fn write(&self, sheet: &mut Worksheet, row: u32, col: u16, score: f64) -> Result<()> {
        let format = grade_for(self.grades, score)
            .and_then(|g| self.grades.iter().position(|x| x.id == g.id))
            .map(|i| &self.graded[i])
            .unwrap_or(&self.plain);
        sheet.write_number_with_format(row, col, score * 100.0, format).map_err(xlsx_err)?;
        Ok(())
    }
}

/// Parses a validated `#rrggbb` grade colour.
fn hex_color(hex: &str) -> Color {
    Color::RGB(u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0))
}

/// Excel sheet names must be ≤31 chars, unique (case-insensitively) and free
/// of `/ \\ ? * [ ] :`.
fn unique_sheet_name(value: &str, used: &mut HashSet<String>) -> String {
    let cleaned: String = value.chars()
        .map(|ch| if "/\\?*[]:".contains(ch) { ' ' } else { ch })
        .collect();
    let base: String = match cleaned.trim() {
        ""      => "Agent".to_string(),
        trimmed => trimmed.chars().take(31).collect(),
    };

    let mut name = base.clone();
    let mut n = 2;
    while !used.insert(name.to_lowercase()) {
        let suffix = format!(" ({n})");
        let keep = 31 - suffix.chars().count();
        name = format!("{}{suffix}", base.chars().take(keep).collect::<String>());
        n += 1;
    }
    name
}

fn sanitize_filename(value: &str) -> String {
    let cleaned: String = value.chars()
        .map(|ch| if "/\\?*[]:<>|\" ".contains(ch) { '-' } else { ch })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == '-').to_string();
    if cleaned.is_empty() { "report.xlsx".to_string() } else { cleaned }
}

/// Cell formats for every sheet. Every cell is centred horizontally and
/// vertically with a thin border; headers and the header column also take the
/// scorecard's report palette, if it has one (otherwise they're just bold).
struct SheetStyle {
    /// Any other cell: data, blanks inside a table.
    cell:       Format,
    /// Comments: like `cell`, wrapped so long comments grow the row.
    comment:    Format,
    /// Top header row: report or review labels. Wraps, so long labels grow
    /// the row instead of being cut off.
    header:     Format,
    /// Second header row on agent sheets ("Selection" / "Comment").
    sub_header: Format,
    /// The row-label column's header ("Criterion" / "Agent"). Wraps, as does
    /// `row_label`, so long names grow the row instead of being cut off.
    label:      Format,
    /// The row labels beneath it (criterion and agent names).
    row_label:  Format,
    tab:        Option<Color>,
}

impl SheetStyle {
    fn new(palette: Option<&Palette>) -> Self {
        // The workbook's default font colour is the theme's dark text colour,
        // which LibreOffice keeps black even when dark mode darkens the cell
        // background. "Automatic" follows the background in LibreOffice and
        // Excel alike, and is black on Excel's normal white sheet.
        let mut cell = Format::new()
            .set_font_color(Color::Automatic)
            .set_align(FormatAlign::Center)
            .set_align(FormatAlign::VerticalCenter)
            .set_border(FormatBorder::Thin);
        if let Some(p) = palette {
            cell = cell.set_border_color(hex_color(&p.border));
        }
        let bold = cell.clone().set_bold();
        let comment = cell.clone().set_text_wrap();

        match palette {
            None => SheetStyle {
                header:     bold.clone().set_text_wrap(),
                sub_header: bold.clone(),
                label:      bold.set_text_wrap(),
                row_label:  cell.clone().set_text_wrap(),
                cell,
                comment,
                tab:        None,
            },
            Some(p) => {
                let filled = |bg: &str, fg: &str| bold.clone()
                    .set_background_color(hex_color(bg))
                    .set_font_color(hex_color(fg));
                SheetStyle {
                    header:     filled(&p.primary, &p.on_primary).set_text_wrap(),
                    sub_header: filled(&p.tint, &p.strong),
                    label:      filled(&p.primary, &p.on_primary).set_text_wrap(),
                    row_label:  filled(&p.column, &p.on_column).set_text_wrap(),
                    cell,
                    comment,
                    tab:        Some(hex_color(&p.primary)),
                }
            }
        }
    }

    /// Lays bordered blank cells over a table's whole area (`rows` × `cols`
    /// from A1), so its empty cells are bordered too. Written cells replace them.
    fn border_table(&self, sheet: &mut Worksheet, rows: u32, cols: u16) -> Result<()> {
        for row in 0..rows {
            for col in 0..cols {
                sheet.write_blank(row, col, &self.cell).map_err(xlsx_err)?;
            }
        }
        Ok(())
    }

    fn write_text(&self, sheet: &mut Worksheet, row: u32, col: u16, text: &str) -> Result<()> {
        sheet.write_string_with_format(row, col, text, &self.cell).map_err(xlsx_err)?;
        Ok(())
    }

    fn write_comment(&self, sheet: &mut Worksheet, row: u32, col: u16, comment: &str) -> Result<()> {
        sheet.write_string_with_format(row, col, comment, &self.comment).map_err(xlsx_err)?;
        Ok(())
    }

    fn apply_tab(&self, sheet: &mut Worksheet) {
        if let Some(color) = self.tab {
            sheet.set_tab_color(color);
        }
    }

    /// A row label in the header column (column A).
    fn write_row_label(&self, sheet: &mut Worksheet, row: u32, text: &str) -> Result<()> {
        sheet.write_string_with_format(row, 0, text, &self.row_label).map_err(xlsx_err)?;
        Ok(())
    }

    /// The single header row of the Overall Summary and Agent-Review Index.
    fn write_header_row(&self, sheet: &mut Worksheet, row_label: &str, labels: &[&str]) -> Result<()> {
        sheet.set_column_width(0, FIRST_COLUMN_WIDTH).map_err(xlsx_err)?;
        sheet.write_string_with_format(0, 0, row_label, &self.label).map_err(xlsx_err)?;
        for (col, text) in labels.iter().enumerate() {
            sheet.set_column_width(col as u16 + 1, REPORT_COLUMN_WIDTH).map_err(xlsx_err)?;
            sheet.write_string_with_format(0, col as u16 + 1, *text, &self.header).map_err(xlsx_err)?;
        }
        Ok(())
    }
}

/// Width of every sheet's first column (criterion and agent names), in
/// Excel's character units.
const FIRST_COLUMN_WIDTH: f64 = 22.0;

/// Width of each report's column on the Overall Summary and Agent-Review
/// Index: room for a long report label to wrap between words.
const REPORT_COLUMN_WIDTH: f64 = 16.0;

/// Header rows above the data on agent sheets: the review labels, then
/// "Selection" / "Comment" beneath each.
const HEADER_ROWS: u32 = 2;

/// First column of the `idx`th column pair on an agent sheet. Each review
/// takes two columns, selection then comment, after the row-label column.
fn pair_col(idx: usize) -> u16 {
    1 + 2 * idx as u16
}

/// Writes the two header rows for a sheet with one column pair per label,
/// and sizes the columns.
fn write_paired_headers(
    sheet: &mut Worksheet,
    style: &SheetStyle,
    row_label: &str,
    labels: &[String],
    first: &str,
    second: &str,
) -> Result<()> {
    let (header, sub_header, label) = (&style.header, &style.sub_header, &style.label);

    sheet.merge_range(0, 0, 1, 0, row_label, label).map_err(xlsx_err)?;
    sheet.set_column_width(0, FIRST_COLUMN_WIDTH).map_err(xlsx_err)?;

    for (i, text) in labels.iter().enumerate() {
        let col = pair_col(i);
        sheet.merge_range(0, col, 0, col + 1, text, header).map_err(xlsx_err)?;
        sheet.write_string_with_format(1, col, first, sub_header).map_err(xlsx_err)?;
        sheet.write_string_with_format(1, col + 1, second, sub_header).map_err(xlsx_err)?;
        sheet.set_column_width(col, 14).map_err(xlsx_err)?;
        sheet.set_column_width(col + 1, 40).map_err(xlsx_err)?;
    }

    sheet.set_freeze_panes(HEADER_ROWS, 1).map_err(xlsx_err)?;
    // Print landscape, all columns on one page width, repeating the headers.
    sheet.set_landscape();
    sheet.set_print_fit_to_pages(1, 0);
    sheet.set_repeat_rows(0, HEADER_ROWS - 1).map_err(xlsx_err)?;
    Ok(())
}

fn non_empty(comment: Option<&str>) -> Option<&str> {
    comment.map(str::trim).filter(|c| !c.is_empty())
}
