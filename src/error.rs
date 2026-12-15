#![allow(dead_code)]

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Database error: {0}")]
    Db(#[from] sqlx::Error),

    #[error("Not found")]
    NotFound,

    #[error("Bad request: {0}")]
    BadRequest(String),

    /// The request conflicts with existing data, e.g. deleting a record that
    /// others depend on. The message is shown to the user as-is.
    #[error("{0}")]
    Conflict(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = match &self {
            AppError::NotFound       => StatusCode::NOT_FOUND,
            AppError::BadRequest(_)  => StatusCode::BAD_REQUEST,
            AppError::Conflict(_)    => StatusCode::CONFLICT,
            AppError::Db(_)
            | AppError::Internal(_)  => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, self.to_string()).into_response()
    }
}

pub type Result<T> = std::result::Result<T, AppError>;
