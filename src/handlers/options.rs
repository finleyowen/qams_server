use askama::Template;
use axum::{
    extract::{Path, State},
    response::{Html, IntoResponse},
    Form,
};
use serde::Deserialize;

use crate::{db::{self, CriterionOptionUsage}, error::{AppError, Result}, AppState};

// ── Templates ─────────────────────────────────────────────────────────────────

#[derive(Template)]
#[template(path = "options_list.html")]
struct ListTemplate {
    options: Vec<CriterionOptionUsage>,
}

fn render<T: Template>(t: T) -> Result<impl IntoResponse> {
    t.render()
        .map(Html)
        .map_err(|e| AppError::Internal(format!("Template error: {e}")))
}

// ── Handlers ──────────────────────────────────────────────────────────────────

/// GET /options — every criterion option and where it's used.
pub async fn list(State(state): State<AppState>) -> Result<impl IntoResponse> {
    let options = db::list_criterion_options(&state.db).await?;
    render(ListTemplate { options })
}

#[derive(Deserialize)]
pub struct OptionForm {
    pub name: String,
}

/// POST /options
pub async fn create(
    State(state): State<AppState>,
    Form(form): Form<OptionForm>,
) -> Result<impl IntoResponse> {
    let name = form.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("Option name cannot be empty".into()));
    }
    let existing = db::list_criterion_options(&state.db).await?;
    if existing.iter().any(|o| o.option.name == name) {
        return Err(AppError::BadRequest(format!("An option named '{name}' already exists")));
    }
    db::insert_criterion_option(&state.db, name).await?;
    Ok(axum::response::Redirect::to("/options"))
}

/// POST /options/{id}/delete — only options no criterion offers can be deleted.
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<impl IntoResponse> {
    if !db::delete_unused_criterion_option(&state.db, id).await? {
        return Err(AppError::BadRequest(
            "This option is offered by at least one criterion; remove it from those criteria first".into(),
        ));
    }
    Ok(axum::response::Redirect::to("/options"))
}
