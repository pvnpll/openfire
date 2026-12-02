use async_trait::async_trait;

use crate::types::CompetingPr;

use super::error::GitHubClientError;
use super::models::{
    AuthorMergedPrDetail, AuthorOpenPrDetail, GitHubComment, GitHubIssueDetail, GitHubPrSummary,
    GitHubRepoInfo, PrQueryState, RepoFilesSnapshot,
};
use super::rate_limit::GitHubRateLimit;

/// Async GitHub REST + GraphQL abstraction allowing live requests and offline mock fixtures.
#[async_trait]
pub trait GitHubClient: Send + Sync {
    async fn search_issues(
        &self,
        query: &str,
        per_page: u8,
    ) -> Result<Vec<GitHubIssueDetail>, GitHubClientError>;

    async fn get_repo_info(
        &self,
        owner: &str,
        repo: &str,
    ) -> Result<GitHubRepoInfo, GitHubClientError>;

    async fn get_repo_files(
        &self,
        owner: &str,
        repo: &str,
    ) -> Result<RepoFilesSnapshot, GitHubClientError>;

    async fn get_issue(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> Result<GitHubIssueDetail, GitHubClientError>;

    async fn list_issue_comments(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> Result<Vec<GitHubComment>, GitHubClientError>;

    async fn list_linked_prs(
        &self,
        owner: &str,
        repo: &str,
        issue_number: u64,
    ) -> Result<Vec<CompetingPr>, GitHubClientError>;

    async fn search_repo_prs(
        &self,
        owner: &str,
        repo: &str,
        query: &str,
        state: PrQueryState,
        per_page: u8,
    ) -> Result<Vec<GitHubPrSummary>, GitHubClientError>;

    async fn list_repo_prs(
        &self,
        owner: &str,
        repo: &str,
        state: PrQueryState,
        per_page: u8,
    ) -> Result<Vec<GitHubPrSummary>, GitHubClientError>;

    async fn list_pr_comments(
        &self,
        owner: &str,
        repo: &str,
        pr_number: u64,
    ) -> Result<Vec<GitHubComment>, GitHubClientError>;

    async fn list_author_open_prs(
        &self,
        author: &str,
        limit: u8,
    ) -> Result<Vec<AuthorOpenPrDetail>, GitHubClientError>;

    async fn list_author_merged_prs(
        &self,
        author: &str,
        limit: u8,
    ) -> Result<Vec<AuthorMergedPrDetail>, GitHubClientError>;

    fn last_rate_limit(&self) -> Option<GitHubRateLimit>;
}
