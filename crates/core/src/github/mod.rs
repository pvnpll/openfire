pub mod cache;
pub mod client;
pub mod error;
pub mod fixtures;
pub mod live;
pub mod mock;
pub mod models;
pub mod rate_limit;

pub use cache::{CachedGitHubClient, run_bounded};
pub use client::GitHubClient;
pub use error::GitHubClientError;
pub use fixtures::{CanonicalDataset, canonical_dataset};
pub use live::ReqwestGitHubClient;
pub use mock::{MockCallCounts, MockGitHubClient};
pub use models::{
    AuthorMergedPrDetail, AuthorOpenPrDetail, GitHubComment, GitHubIssueDetail, GitHubPrSummary,
    GitHubRepoInfo, GitHubReviewSummary, IssueRef, LinkedPrList, PrQueryState, RepoBundle,
    RepoFilesSnapshot,
};
pub use rate_limit::{GitHubRateLimit, RetryPolicy, parse_retry_after_secs};
