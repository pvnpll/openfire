use thiserror::Error;

/// Errors returned by GitHub API adapters.
#[derive(Debug, Error)]
pub enum GitHubClientError {
    #[error("GitHub authentication failed (HTTP 401): check GITHUB_TOKEN")]
    Unauthorized,

    #[error("GitHub rate limited or forbidden (HTTP {status}): {message}")]
    RateLimited {
        status: u16,
        retry_after_secs: Option<u64>,
        reset_epoch: Option<u64>,
        message: String,
    },

    #[error("GitHub resource not found: {resource}")]
    NotFound { resource: String },

    #[error("GitHub server error (HTTP {status}): {message}")]
    ServerError { status: u16, message: String },

    #[error("GitHub HTTP transport error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("GitHub payload parse error: {0}")]
    Serialization(String),

    #[error("GitHub GraphQL error: {0}")]
    GraphQl(String),

    #[error("Invalid GitHub input: {0}")]
    InvalidInput(String),
}

impl GitHubClientError {
    /// Returns whether an operation is safe to retry automatically.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::RateLimited {
                status,
                retry_after_secs,
                ..
            } => *status == 429 || (*status == 403 && retry_after_secs.is_some()),
            Self::ServerError { status, .. } => *status >= 500,
            Self::Http(err) => err.is_timeout() || err.is_connect(),
            Self::Unauthorized
            | Self::NotFound { .. }
            | Self::Serialization(_)
            | Self::GraphQl(_)
            | Self::InvalidInput(_) => false,
        }
    }
}
