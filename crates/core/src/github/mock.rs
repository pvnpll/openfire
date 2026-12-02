use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use crate::github::client::GitHubClient;
use crate::github::error::GitHubClientError;
use crate::github::fixtures::{CanonicalDataset, canonical_dataset};
use crate::github::models::{
    AuthorMergedPrDetail, AuthorOpenPrDetail, GitHubComment, GitHubIssueDetail, GitHubPrSummary,
    GitHubRepoInfo, PrQueryState, RepoFilesSnapshot,
};
use crate::github::rate_limit::GitHubRateLimit;
use crate::types::{CompetingPr, IssueState, PrState};

/// Call counters recorded by [`MockGitHubClient`] for cache and concurrency assertions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MockCallCounts {
    pub search_issues: usize,
    pub get_repo_info: usize,
    pub get_repo_files: usize,
    pub get_issue: usize,
    pub list_issue_comments: usize,
    pub list_linked_prs: usize,
    pub search_repo_prs: usize,
    pub list_repo_prs: usize,
    pub list_pr_comments: usize,
    pub list_author_open_prs: usize,
    pub list_author_merged_prs: usize,
}

/// Deterministic in-memory [`GitHubClient`] backed by [`CanonicalDataset`] fixtures.
#[derive(Debug)]
pub struct MockGitHubClient {
    dataset: CanonicalDataset,
    counts: Arc<Mutex<MockCallCounts>>,
    artificial_delay: Mutex<Option<Duration>>,
    rate_limit: Mutex<Option<GitHubRateLimit>>,
}

impl MockGitHubClient {
    /// Constructs a mock client using a custom [`CanonicalDataset`].
    #[must_use]
    pub fn new(dataset: CanonicalDataset) -> Self {
        Self {
            dataset,
            counts: Arc::new(Mutex::new(MockCallCounts::default())),
            artificial_delay: Mutex::new(None),
            rate_limit: Mutex::new(Some(GitHubRateLimit {
                limit: 5000,
                remaining: 4999,
                reset_epoch: Some(1_764_700_000),
                resource: Some("core".to_string()),
            })),
        }
    }

    /// Constructs a mock client preloaded with canonical edge-case fixtures.
    #[must_use]
    pub fn with_canonical_fixtures() -> Self {
        Self::new(canonical_dataset())
    }

    /// Configures an optional simulated network delay per API call (for concurrency tests).
    pub fn set_artificial_delay(&self, delay: Duration) {
        if let Ok(mut guard) = self.artificial_delay.lock() {
            *guard = Some(delay);
        }
    }

    /// Returns a snapshot of invocation counts across all client methods.
    #[must_use]
    pub fn call_counts(&self) -> MockCallCounts {
        self.counts
            .lock()
            .expect("call counts mutex should not be poisoned")
            .clone()
    }

    /// Mutable access to underlying fixtures for specialized scenario tests.
    pub fn dataset_mut(&mut self) -> &mut CanonicalDataset {
        &mut self.dataset
    }

    async fn maybe_delay(&self) {
        let delay = self.artificial_delay.lock().ok().and_then(|guard| *guard);
        if let Some(d) = delay
            && !d.is_zero()
        {
            tokio::time::sleep(d).await;
        }
    }

    fn record_call(&self, bump: impl FnOnce(&mut MockCallCounts)) {
        if let Ok(mut guard) = self.counts.lock() {
            bump(&mut guard);
        }
    }
}

#[async_trait]
impl GitHubClient for MockGitHubClient {
    async fn search_issues(
        &self,
        query: &str,
        per_page: u8,
    ) -> Result<Vec<GitHubIssueDetail>, GitHubClientError> {
        self.record_call(|c| c.search_issues += 1);
        self.maybe_delay().await;

        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err(GitHubClientError::InvalidInput(
                "issue search query must not be empty".to_string(),
            ));
        }

        let repo_filter = extract_qualifier(trimmed, "repo:");
        let lang_filter = extract_qualifier(trimmed, "language:");
        let label_filters = extract_all_qualifiers(trimmed, "label:");
        let wants_unassigned = trimmed.contains("no:assignee");
        let terms: Vec<String> = remaining_search_terms(trimmed);

        let mut matches: Vec<GitHubIssueDetail> = self
            .dataset
            .issues
            .values()
            .filter(|issue| issue.state == IssueState::Open)
            .filter(|issue| {
                repo_filter
                    .as_ref()
                    .is_none_or(|target| issue.repo.eq_ignore_ascii_case(target))
            })
            .filter(|issue| {
                lang_filter.as_ref().is_none_or(|target| {
                    self.dataset
                        .repos
                        .get(&issue.repo)
                        .and_then(|r| r.language.as_deref())
                        .is_some_and(|lang| lang.eq_ignore_ascii_case(target))
                })
            })
            .filter(|issue| {
                label_filters.is_empty()
                    || label_filters.iter().any(|wanted| {
                        issue
                            .labels
                            .iter()
                            .any(|lbl| lbl.eq_ignore_ascii_case(wanted))
                    })
            })
            .filter(|issue| !wants_unassigned || issue.assignees.is_empty())
            .filter(|issue| {
                let haystack = format!("{} {}", issue.title, issue.body).to_ascii_lowercase();
                terms.iter().all(|term| haystack.contains(term))
            })
            .cloned()
            .collect();

        matches.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then(b.number.cmp(&a.number))
        });
        matches.truncate(usize::from(per_page.max(1)));
        Ok(matches)
    }

    async fn get_repo_info(
        &self,
        owner: &str,
        repo: &str,
    ) -> Result<GitHubRepoInfo, GitHubClientError> {
        self.record_call(|c| c.get_repo_info += 1);
        self.maybe_delay().await;

        let slug = repo_slug(owner, repo);
        self.dataset
            .repos
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&slug))
            .map(|(_, v)| v.clone())
            .ok_or(GitHubClientError::NotFound { resource: slug })
    }

    async fn get_repo_files(
        &self,
        owner: &str,
        repo: &str,
    ) -> Result<RepoFilesSnapshot, GitHubClientError> {
        self.record_call(|c| c.get_repo_files += 1);
        self.maybe_delay().await;

        let slug = repo_slug(owner, repo);
        if let Some(files) = self
            .dataset
            .files
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&slug))
            .map(|(_, v)| v.clone())
        {
            return Ok(files);
        }

        if self
            .dataset
            .repos
            .keys()
            .any(|k| k.eq_ignore_ascii_case(&slug))
        {
            Ok(RepoFilesSnapshot::default())
        } else {
            Err(GitHubClientError::NotFound { resource: slug })
        }
    }

    async fn get_issue(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> Result<GitHubIssueDetail, GitHubClientError> {
        self.record_call(|c| c.get_issue += 1);
        self.maybe_delay().await;

        let slug = repo_slug(owner, repo);
        self.dataset
            .issues
            .iter()
            .find(|((r, n), _)| *n == number && r.eq_ignore_ascii_case(&slug))
            .map(|(_, v)| v.clone())
            .ok_or_else(|| GitHubClientError::NotFound {
                resource: format!("{slug}#{number}"),
            })
    }

    async fn list_issue_comments(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> Result<Vec<GitHubComment>, GitHubClientError> {
        self.record_call(|c| c.list_issue_comments += 1);
        self.maybe_delay().await;

        let slug = repo_slug(owner, repo);
        Ok(self
            .dataset
            .issue_comments
            .iter()
            .find(|((r, n), _)| *n == number && r.eq_ignore_ascii_case(&slug))
            .map(|(_, v)| v.clone())
            .unwrap_or_default())
    }

    async fn list_linked_prs(
        &self,
        owner: &str,
        repo: &str,
        issue_number: u64,
    ) -> Result<Vec<CompetingPr>, GitHubClientError> {
        self.record_call(|c| c.list_linked_prs += 1);
        self.maybe_delay().await;

        let slug = repo_slug(owner, repo);
        Ok(self
            .dataset
            .linked_prs
            .iter()
            .find(|((r, n), _)| *n == issue_number && r.eq_ignore_ascii_case(&slug))
            .map(|(_, v)| v.clone())
            .unwrap_or_default())
    }

    async fn search_repo_prs(
        &self,
        owner: &str,
        repo: &str,
        query: &str,
        state: PrQueryState,
        per_page: u8,
    ) -> Result<Vec<GitHubPrSummary>, GitHubClientError> {
        self.record_call(|c| c.search_repo_prs += 1);
        self.maybe_delay().await;

        let slug = repo_slug(owner, repo);
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();

        let mut prs: Vec<GitHubPrSummary> = self
            .dataset
            .repo_prs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&slug))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|pr| match_pr_state(pr.state, state))
            .filter(|pr| {
                if terms.is_empty() {
                    return true;
                }
                let haystack = format!("{} {}", pr.title, pr.body).to_ascii_lowercase();
                terms.iter().all(|t| haystack.contains(t))
            })
            .collect();

        prs.truncate(usize::from(per_page.max(1)));
        Ok(prs)
    }

    async fn list_repo_prs(
        &self,
        owner: &str,
        repo: &str,
        state: PrQueryState,
        per_page: u8,
    ) -> Result<Vec<GitHubPrSummary>, GitHubClientError> {
        self.record_call(|c| c.list_repo_prs += 1);
        self.maybe_delay().await;

        let slug = repo_slug(owner, repo);
        let mut prs: Vec<GitHubPrSummary> = self
            .dataset
            .repo_prs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&slug))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|pr| match_pr_state(pr.state, state))
            .collect();

        prs.truncate(usize::from(per_page.max(1)));
        Ok(prs)
    }

    async fn list_pr_comments(
        &self,
        owner: &str,
        repo: &str,
        pr_number: u64,
    ) -> Result<Vec<GitHubComment>, GitHubClientError> {
        self.record_call(|c| c.list_pr_comments += 1);
        self.maybe_delay().await;

        let slug = repo_slug(owner, repo);
        Ok(self
            .dataset
            .pr_comments
            .iter()
            .find(|((r, n), _)| *n == pr_number && r.eq_ignore_ascii_case(&slug))
            .map(|(_, v)| v.clone())
            .unwrap_or_default())
    }

    async fn list_author_open_prs(
        &self,
        author: &str,
        limit: u8,
    ) -> Result<Vec<AuthorOpenPrDetail>, GitHubClientError> {
        self.record_call(|c| c.list_author_open_prs += 1);
        self.maybe_delay().await;

        let normalized = author.trim();
        let mut prs = self
            .dataset
            .author_open_prs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(normalized))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        prs.truncate(usize::from(limit.max(1)));
        Ok(prs)
    }

    async fn list_author_merged_prs(
        &self,
        author: &str,
        limit: u8,
    ) -> Result<Vec<AuthorMergedPrDetail>, GitHubClientError> {
        self.record_call(|c| c.list_author_merged_prs += 1);
        self.maybe_delay().await;

        let normalized = author.trim();
        let mut prs = self
            .dataset
            .author_merged_prs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(normalized))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        prs.truncate(usize::from(limit.max(1)));
        Ok(prs)
    }

    fn last_rate_limit(&self) -> Option<GitHubRateLimit> {
        self.rate_limit.lock().ok().and_then(|guard| guard.clone())
    }
}

fn repo_slug(owner: &str, repo: &str) -> String {
    format!("{}/{}", owner.trim(), repo.trim())
}

fn match_pr_state(actual: PrState, filter: PrQueryState) -> bool {
    match filter {
        PrQueryState::Open => actual == PrState::Open,
        PrQueryState::Closed => matches!(actual, PrState::Closed | PrState::Merged),
        PrQueryState::All => true,
    }
}

fn tokenize_query(query: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in query.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn extract_qualifier(query: &str, prefix: &str) -> Option<String> {
    tokenize_query(query).into_iter().find_map(|tok| {
        tok.strip_prefix(prefix)
            .map(|val| val.trim_matches('"').to_string())
    })
}

fn extract_all_qualifiers(query: &str, prefix: &str) -> Vec<String> {
    tokenize_query(query)
        .into_iter()
        .filter_map(|tok| tok.strip_prefix(prefix).map(str::to_string))
        .flat_map(|val| {
            val.split(',')
                .map(|part| part.trim().trim_matches('"').to_string())
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn remaining_search_terms(query: &str) -> Vec<String> {
    tokenize_query(query)
        .into_iter()
        .filter(|tok| !tok.contains(':') && !tok.starts_with('-'))
        .map(|tok| tok.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn canonical_fixtures_cover_all_policy_and_pr_traps() {
        let mock = MockGitHubClient::with_canonical_fixtures();

        let locked = mock
            .get_repo_info("lockedcorp", "collaborators-only")
            .await
            .expect("lockedcorp");
        assert_eq!(
            locked.pull_request_creation_policy.as_deref(),
            Some("collaborators_only")
        );

        let approved_comments = mock
            .list_pr_comments("strictorg", "approved-gatekeeper", 300)
            .await
            .expect("pr comments");
        assert!(approved_comments[0].body.contains("`approved` label"));

        let cal_issue = mock
            .get_issue("calorg", "open-pr-gatekeeper", 78)
            .await
            .expect("cal issue");
        assert!(
            cal_issue
                .labels
                .iter()
                .any(|l| l == "open for pull requests")
        );

        let claim_comments = mock
            .list_issue_comments("acme", "open-ready", 102)
            .await
            .expect("claim comments");
        assert!(claim_comments[0].body.contains("/claim"));

        let linked_103 = mock
            .list_linked_prs("acme", "open-ready", 103)
            .await
            .expect("linked 103");
        assert!(linked_103.is_empty());
        let search_103 = mock
            .search_repo_prs("acme", "open-ready", "103", PrQueryState::Open, 10)
            .await
            .expect("search 103");
        assert_eq!(search_103.len(), 1);
        assert_eq!(search_103[0].number, 199);

        let open_prs = mock
            .list_author_open_prs("test-contributor", 20)
            .await
            .expect("open prs");
        assert!(open_prs.iter().any(|pr| {
            pr.actions_runs
                .iter()
                .any(|run| run.conclusion.as_deref() == Some("ACTION_REQUIRED"))
        }));

        let ts_issues = mock
            .search_issues("language:TypeScript label:\"good first issue\"", 10)
            .await
            .expect("search");
        assert_eq!(ts_issues.len(), 1);
        assert_eq!(ts_issues[0].number, 101);
        assert_eq!(mock.call_counts().search_issues, 1);
    }
}
