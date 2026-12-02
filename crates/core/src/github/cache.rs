use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::{OnceCell, Semaphore};
use tokio::task::JoinSet;

use crate::github::client::GitHubClient;
use crate::github::error::GitHubClientError;
use crate::github::models::{
    AuthorMergedPrDetail, AuthorOpenPrDetail, GitHubComment, GitHubIssueDetail, GitHubPrSummary,
    GitHubRepoInfo, PrQueryState, RepoBundle, RepoFilesSnapshot,
};
use crate::github::rate_limit::GitHubRateLimit;
use crate::types::CompetingPr;

const DEFAULT_CLOSED_PRS_FOR_BUNDLE: u8 = 20;
const MAX_CLOSED_PR_COMMENT_FETCHES: usize = 6;
const BUNDLE_COMMENT_CONCURRENCY: usize = 4;

type RepoKey = (String, String);
type RepoPrsKey = (String, String, u8, u8);
type NumberKey = (String, String, u64);

type CacheMap<K, V> = Mutex<HashMap<K, Arc<OnceCell<V>>>>;

/// Per-run in-memory coalescing cache around any [`GitHubClient`] implementation.
///
/// Concurrent callers requesting metadata, policy files, closed PRs, or comments for the
/// same repository share a single upstream request via [`OnceCell`].
pub struct CachedGitHubClient {
    inner: Arc<dyn GitHubClient>,
    repo_info: CacheMap<RepoKey, GitHubRepoInfo>,
    repo_files: CacheMap<RepoKey, RepoFilesSnapshot>,
    repo_prs: CacheMap<RepoPrsKey, Vec<GitHubPrSummary>>,
    pr_comments: CacheMap<NumberKey, Vec<GitHubComment>>,
    issues: CacheMap<NumberKey, GitHubIssueDetail>,
    issue_comments: CacheMap<NumberKey, Vec<GitHubComment>>,
    linked_prs: CacheMap<NumberKey, Vec<CompetingPr>>,
    repo_bundles: CacheMap<RepoKey, RepoBundle>,
}

impl std::fmt::Debug for CachedGitHubClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let info_count = self.repo_info.lock().map(|g| g.len()).unwrap_or(0);
        let bundle_count = self.repo_bundles.lock().map(|g| g.len()).unwrap_or(0);
        f.debug_struct("CachedGitHubClient")
            .field("cached_repos", &info_count)
            .field("cached_bundles", &bundle_count)
            .finish()
    }
}

impl CachedGitHubClient {
    /// Wraps an upstream [`GitHubClient`] with per-run request coalescing and caching.
    #[must_use]
    pub fn new(inner: Arc<dyn GitHubClient>) -> Self {
        Self {
            inner,
            repo_info: Mutex::new(HashMap::new()),
            repo_files: Mutex::new(HashMap::new()),
            repo_prs: Mutex::new(HashMap::new()),
            pr_comments: Mutex::new(HashMap::new()),
            issues: Mutex::new(HashMap::new()),
            issue_comments: Mutex::new(HashMap::new()),
            linked_prs: Mutex::new(HashMap::new()),
            repo_bundles: Mutex::new(HashMap::new()),
        }
    }

    /// Returns a reference to the wrapped [`GitHubClient`].
    #[must_use]
    pub fn inner(&self) -> &Arc<dyn GitHubClient> {
        &self.inner
    }

    /// Fetches and caches a repository's metadata, policy docs, recent closed PRs,
    /// and recent closed-PR comment threads together, coalescing concurrent callers.
    pub async fn get_repo_bundle(
        self: &Arc<Self>,
        owner: &str,
        repo: &str,
    ) -> Result<RepoBundle, GitHubClientError> {
        let key = repo_key(owner, repo);
        let cell = cell_for(&self.repo_bundles, key);
        let owner_owned = owner.to_string();
        let repo_owned = repo.to_string();
        let this = Arc::clone(self);

        cell.get_or_try_init(|| async move {
            let (info, files, recent_closed_prs) = tokio::try_join!(
                this.get_repo_info(&owner_owned, &repo_owned),
                this.get_repo_files(&owner_owned, &repo_owned),
                this.list_repo_prs(
                    &owner_owned,
                    &repo_owned,
                    PrQueryState::Closed,
                    DEFAULT_CLOSED_PRS_FOR_BUNDLE
                ),
            )?;

            let target_pr_numbers: Vec<u64> = recent_closed_prs
                .iter()
                .filter(|pr| pr.merged_at.is_none() && !pr.is_bot)
                .take(MAX_CLOSED_PR_COMMENT_FETCHES)
                .map(|pr| pr.number)
                .collect();

            let comment_results = run_bounded(target_pr_numbers, BUNDLE_COMMENT_CONCURRENCY, {
                let client = Arc::clone(&this);
                let owner = owner_owned.clone();
                let repo = repo_owned.clone();
                move |pr_number| {
                    let client = Arc::clone(&client);
                    let owner = owner.clone();
                    let repo = repo.clone();
                    async move {
                        let comments = client.list_pr_comments(&owner, &repo, pr_number).await?;
                        Ok::<(u64, Vec<GitHubComment>), GitHubClientError>((pr_number, comments))
                    }
                }
            })
            .await;

            let mut recent_closed_pr_comments = Vec::with_capacity(comment_results.len());
            for result in comment_results {
                recent_closed_pr_comments.push(result?);
            }

            Ok(RepoBundle {
                info,
                files,
                recent_closed_prs,
                recent_closed_pr_comments,
            })
        })
        .await
        .cloned()
    }
}

#[async_trait]
impl GitHubClient for CachedGitHubClient {
    async fn search_issues(
        &self,
        query: &str,
        per_page: u8,
    ) -> Result<Vec<GitHubIssueDetail>, GitHubClientError> {
        self.inner.search_issues(query, per_page).await
    }

    async fn get_repo_info(
        &self,
        owner: &str,
        repo: &str,
    ) -> Result<GitHubRepoInfo, GitHubClientError> {
        let cell = cell_for(&self.repo_info, repo_key(owner, repo));
        cell.get_or_try_init(|| self.inner.get_repo_info(owner, repo))
            .await
            .cloned()
    }

    async fn get_repo_files(
        &self,
        owner: &str,
        repo: &str,
    ) -> Result<RepoFilesSnapshot, GitHubClientError> {
        let cell = cell_for(&self.repo_files, repo_key(owner, repo));
        cell.get_or_try_init(|| self.inner.get_repo_files(owner, repo))
            .await
            .cloned()
    }

    async fn get_issue(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> Result<GitHubIssueDetail, GitHubClientError> {
        let cell = cell_for(&self.issues, number_key(owner, repo, number));
        cell.get_or_try_init(|| self.inner.get_issue(owner, repo, number))
            .await
            .cloned()
    }

    async fn list_issue_comments(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> Result<Vec<GitHubComment>, GitHubClientError> {
        let cell = cell_for(&self.issue_comments, number_key(owner, repo, number));
        cell.get_or_try_init(|| self.inner.list_issue_comments(owner, repo, number))
            .await
            .cloned()
    }

    async fn list_linked_prs(
        &self,
        owner: &str,
        repo: &str,
        issue_number: u64,
    ) -> Result<Vec<CompetingPr>, GitHubClientError> {
        let cell = cell_for(&self.linked_prs, number_key(owner, repo, issue_number));
        cell.get_or_try_init(|| self.inner.list_linked_prs(owner, repo, issue_number))
            .await
            .cloned()
    }

    async fn search_repo_prs(
        &self,
        owner: &str,
        repo: &str,
        query: &str,
        state: PrQueryState,
        per_page: u8,
    ) -> Result<Vec<GitHubPrSummary>, GitHubClientError> {
        self.inner
            .search_repo_prs(owner, repo, query, state, per_page)
            .await
    }

    async fn list_repo_prs(
        &self,
        owner: &str,
        repo: &str,
        state: PrQueryState,
        per_page: u8,
    ) -> Result<Vec<GitHubPrSummary>, GitHubClientError> {
        let state_tag = match state {
            PrQueryState::Open => 0_u8,
            PrQueryState::Closed => 1_u8,
            PrQueryState::All => 2_u8,
        };
        let (owner_norm, repo_norm) = repo_key(owner, repo);
        let key = (owner_norm, repo_norm, state_tag, per_page);
        let cell = cell_for(&self.repo_prs, key);
        cell.get_or_try_init(|| self.inner.list_repo_prs(owner, repo, state, per_page))
            .await
            .cloned()
    }

    async fn list_pr_comments(
        &self,
        owner: &str,
        repo: &str,
        pr_number: u64,
    ) -> Result<Vec<GitHubComment>, GitHubClientError> {
        let cell = cell_for(&self.pr_comments, number_key(owner, repo, pr_number));
        cell.get_or_try_init(|| self.inner.list_pr_comments(owner, repo, pr_number))
            .await
            .cloned()
    }

    async fn list_author_open_prs(
        &self,
        author: &str,
        limit: u8,
    ) -> Result<Vec<AuthorOpenPrDetail>, GitHubClientError> {
        self.inner.list_author_open_prs(author, limit).await
    }

    async fn list_author_merged_prs(
        &self,
        author: &str,
        limit: u8,
    ) -> Result<Vec<AuthorMergedPrDetail>, GitHubClientError> {
        self.inner.list_author_merged_prs(author, limit).await
    }

    fn last_rate_limit(&self) -> Option<GitHubRateLimit> {
        self.inner.last_rate_limit()
    }
}

/// Executes an async worker across `items` with at most `concurrency` active tasks,
/// preserving the original item order in the returned output vector.
pub async fn run_bounded<T, R, F, Fut>(items: Vec<T>, concurrency: usize, worker: F) -> Vec<R>
where
    T: Send + 'static,
    R: Send + 'static,
    F: Fn(T) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
{
    let total = items.len();
    if total == 0 {
        return Vec::new();
    }

    let semaphore = Arc::new(Semaphore::new(concurrency.max(1)));
    let worker = Arc::new(worker);
    let mut join_set = JoinSet::new();

    for (index, item) in items.into_iter().enumerate() {
        let semaphore = Arc::clone(&semaphore);
        let worker = Arc::clone(&worker);
        join_set.spawn(async move {
            let _permit = semaphore
                .acquire_owned()
                .await
                .expect("semaphore should stay open");
            let value = worker(item).await;
            (index, value)
        });
    }

    let mut ordered: Vec<Option<R>> = (0..total).map(|_| None).collect();
    while let Some(joined) = join_set.join_next().await {
        match joined {
            Ok((index, value)) => ordered[index] = Some(value),
            Err(join_err) if join_err.is_panic() => {
                std::panic::resume_unwind(join_err.into_panic());
            }
            Err(join_err) => {
                panic!("bounded task cancelled unexpectedly: {join_err}");
            }
        }
    }

    ordered
        .into_iter()
        .map(|slot| slot.expect("every task should populate its result slot"))
        .collect()
}

fn repo_key(owner: &str, repo: &str) -> RepoKey {
    (
        owner.trim().to_ascii_lowercase(),
        repo.trim().to_ascii_lowercase(),
    )
}

fn number_key(owner: &str, repo: &str, number: u64) -> NumberKey {
    let (owner_norm, repo_norm) = repo_key(owner, repo);
    (owner_norm, repo_norm, number)
}

fn cell_for<K, V>(map: &CacheMap<K, V>, key: K) -> Arc<OnceCell<V>>
where
    K: Eq + Hash,
{
    let mut guard = map.lock().expect("cache map mutex should not be poisoned");
    Arc::clone(
        guard
            .entry(key)
            .or_insert_with(|| Arc::new(OnceCell::new())),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;
    use crate::github::mock::MockGitHubClient;

    #[tokio::test]
    async fn run_bounded_preserves_order_and_respects_concurrency_limit() {
        let active = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let items: Vec<usize> = (0..12).collect();

        let outputs = run_bounded(items, 3, {
            let active = Arc::clone(&active);
            let max_seen = Arc::clone(&max_seen);
            move |item| {
                let active = Arc::clone(&active);
                let max_seen = Arc::clone(&max_seen);
                async move {
                    let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_seen.fetch_max(current, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis((12 - item as u64) * 2)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    item * 10
                }
            }
        })
        .await;

        assert_eq!(outputs, (0..12).map(|i| i * 10).collect::<Vec<_>>());
        assert!(max_seen.load(Ordering::SeqCst) <= 3);
        assert!(max_seen.load(Ordering::SeqCst) >= 2);
    }

    #[tokio::test]
    async fn cached_client_coalesces_concurrent_repo_bundle_requests() {
        let mock = Arc::new(MockGitHubClient::with_canonical_fixtures());
        mock.set_artificial_delay(Duration::from_millis(20));
        let cached = Arc::new(CachedGitHubClient::new(
            Arc::clone(&mock) as Arc<dyn GitHubClient>
        ));

        let mut handles = Vec::new();
        for _ in 0..8 {
            let client = Arc::clone(&cached);
            handles.push(tokio::spawn(async move {
                client.get_repo_bundle("acme", "open-ready").await
            }));
        }

        for handle in handles {
            let bundle = handle.await.expect("join").expect("bundle");
            assert_eq!(bundle.info.full_name, "acme/open-ready");
        }

        let counts = mock.call_counts();
        assert_eq!(counts.get_repo_info, 1);
        assert_eq!(counts.get_repo_files, 1);
        assert_eq!(counts.list_repo_prs, 1);
    }
}
