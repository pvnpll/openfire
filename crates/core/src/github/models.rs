use serde::{Deserialize, Serialize};

use crate::types::{CheckRunSummary, CompetingPr, IssueState, MergeableState, PrState};

/// PR filter state for GitHub queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrQueryState {
    Open,
    Closed,
    All,
}

impl PrQueryState {
    /// Returns the lowercase REST API query parameter string.
    #[must_use]
    pub const fn as_rest_param(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::All => "all",
        }
    }
}

/// Repository metadata used for eligibility checks and scoring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRepoInfo {
    pub full_name: String,
    pub html_url: String,
    pub description: Option<String>,
    pub stargazers_count: u64,
    pub language: Option<String>,
    pub license_spdx: Option<String>,
    pub archived: bool,
    pub disabled: bool,
    pub pushed_at: Option<String>,
    pub pull_request_creation_policy: Option<String>,
}

/// Contributing and AI/agent policy docs fetched from a repository root and `.github/`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoFilesSnapshot {
    pub contributing_md: Option<String>,
    pub pr_template: Option<String>,
    pub issue_templates: Vec<(String, String)>,
    #[serde(default)]
    pub agent_docs: Vec<(String, String)>,
}

/// Normalized GitHub issue payload returned by search or issue endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubIssueDetail {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub html_url: String,
    pub state: IssueState,
    pub author: String,
    pub assignees: Vec<String>,
    pub labels: Vec<String>,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
    pub comments_count: u32,
}

/// Comment attached to a GitHub issue or pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubComment {
    pub author: String,
    pub author_association: Option<String>,
    pub is_bot: bool,
    pub created_at: String,
    pub body: String,
    pub html_url: String,
}

/// Lightweight GitHub PR representation for overlap and velocity checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubPrSummary {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub html_url: String,
    pub state: PrState,
    pub author: String,
    pub is_bot: bool,
    pub is_draft: bool,
    pub created_at: String,
    pub updated_at: String,
    pub merged_at: Option<String>,
    pub body: String,
}

/// Review entry on an open or merged pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubReviewSummary {
    pub author: String,
    pub state: String,
    pub submitted_at: String,
    pub commit_oid: Option<String>,
}

/// Detailed open PR payload used by the PR Watchtower.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorOpenPrDetail {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub is_draft: bool,
    pub created_at: String,
    pub updated_at: String,
    pub head_ref_oid: String,
    pub mergeable: MergeableState,
    pub merge_state_status: String,
    pub review_decision: Option<String>,
    pub unresolved_threads: u32,
    pub latest_reviews: Vec<GitHubReviewSummary>,
    pub check_runs: Vec<CheckRunSummary>,
    pub actions_runs: Vec<CheckRunSummary>,
}

/// Closing issue reference attached to a merged pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueRef {
    pub number: u64,
    pub title: String,
    pub url: String,
}

/// Detailed merged PR payload used by the portfolio exporter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorMergedPrDetail {
    pub repo: String,
    pub repo_url: String,
    pub repo_description: Option<String>,
    pub primary_language: Option<String>,
    pub license_spdx: Option<String>,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub body: String,
    pub created_at: String,
    pub merged_at: String,
    pub merged_by: Option<String>,
    pub merge_commit_oid: String,
    pub closing_issues: Vec<IssueRef>,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub files: Vec<String>,
    pub approvers: Vec<String>,
}

/// Per-repository cached bundle of metadata, policy docs, and recent PRs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoBundle {
    pub info: GitHubRepoInfo,
    pub files: RepoFilesSnapshot,
    pub recent_closed_prs: Vec<GitHubPrSummary>,
    pub recent_closed_pr_comments: Vec<(u64, Vec<GitHubComment>)>,
}

/// Helper alias re-exported cleanly by cache consumers.
pub type LinkedPrList = Vec<CompetingPr>;
