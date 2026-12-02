pub mod config;
pub mod exporter;
pub mod github;
pub mod precheck;
pub mod radar;
pub mod time_util;
pub mod types;
pub mod watchtower;

pub use config::{
    ConfigError, DEFAULT_STACK_PROFILES, DEFAULT_WATCHLIST, EnvOptions, ResolvedRadarConfig,
    load_merged_env, parse_dotenv, resolve_github_token, resolve_github_user, resolve_radar_config,
    resolve_watchlist,
};
pub use exporter::{
    export_merged_contributions, format_contributions_json, format_contributions_ts,
    format_merged_contribution,
};
pub use github::{
    CachedGitHubClient, CanonicalDataset, GitHubClient, GitHubClientError, GitHubComment,
    GitHubIssueDetail, GitHubPrSummary, GitHubRateLimit, GitHubRepoInfo, GitHubReviewSummary,
    IssueRef, LinkedPrList, MockCallCounts, MockGitHubClient, PrQueryState, RepoBundle,
    RepoFilesSnapshot, ReqwestGitHubClient, RetryPolicy, canonical_dataset, parse_retry_after_secs,
    run_bounded,
};
pub use precheck::{
    audit_repo_bundle, check_issue_eligibility, evaluate_issue_from_parts, evaluate_known_issue,
    inspect_repo_policy, parse_issue_url,
};
pub use radar::{
    DiscoveryReport, DiscoveryWarning, build_radar_snapshot, build_stack_search_query,
    calculate_velocity_metrics, compute_repo_velocity, discover_candidates, extract_repro_summary,
    generate_radar_snapshot, generate_radar_snapshot_with_warnings, score_candidate,
};
pub use types::*;
pub use watchtower::{classify_open_pr, fetch_pull_request_watchtower};
