use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::config::DEFAULT_STACK_PROFILES;
use crate::exporter::export_merged_contributions;
use crate::github::{
    CachedGitHubClient, GitHubClient, GitHubClientError, GitHubIssueDetail, run_bounded,
};
use crate::precheck::evaluate_known_issue;
use crate::radar::scoring::{extract_repro_summary, score_candidate};
use crate::radar::velocity::compute_repo_velocity;
use crate::time_util::{now_iso_utc, parse_iso_utc_epoch, utc_date_days_ago};
use crate::types::{
    CandidateIssue, ExportedContribution, PreCheckVerdict, PullRequestStatusItem, RadarConfig,
    RadarSnapshot, RadarSummary, StackKey, StackProfile, WatchtowerCategory,
};
use crate::watchtower::fetch_pull_request_watchtower;

const SEARCH_CONCURRENCY: usize = 2;
const PRECHECK_CONCURRENCY: usize = 3;
const MAX_ISSUES_PER_SEARCH: usize = 30;
const RADAR_SNAPSHOT_SCHEMA_VERSION: u8 = 1;

/// Non-fatal per-query or per-issue warning captured during a radar discovery pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryWarning {
    pub scope: String,
    pub message: String,
}

/// Partitioned, ranked discovery results returned by [`discover_candidates`].
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoveryReport {
    pub scanned_count: usize,
    pub ready_issues: Vec<CandidateIssue>,
    pub filtered_out: Vec<CandidateIssue>,
    pub warnings: Vec<DiscoveryWarning>,
}

#[derive(Debug, Clone)]
struct SearchJob {
    stack: StackKey,
    is_watchlist_source: bool,
    query: String,
    per_page: u8,
    label: String,
}

#[derive(Debug, Clone)]
struct RawCandidate {
    issue: GitHubIssueDetail,
    stack: StackKey,
    in_watchlist: bool,
}

/// Builds the GitHub issue search query string for a language [`StackProfile`].
#[must_use]
pub fn build_stack_search_query(profile: &StackProfile) -> String {
    let since_date = utc_date_days_ago(profile.min_created_days_ago);
    let primary_lang = profile.languages.first().copied().unwrap_or("typescript");
    let labels_clause = profile
        .query_labels
        .iter()
        .map(|lbl| {
            if lbl.contains(' ') {
                format!("\"{lbl}\"")
            } else {
                (*lbl).to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(",");

    if labels_clause.is_empty() {
        format!(
            "is:issue is:open no:assignee stars:>=200 language:{primary_lang} created:>={since_date} sort:updated-desc"
        )
    } else {
        format!(
            "is:issue is:open no:assignee stars:>=200 language:{primary_lang} label:{labels_clause} created:>={since_date} sort:updated-desc"
        )
    }
}

/// Discovers open unassigned issues across requested stacks and watchlist repos,
/// deduplicates by `owner/repo#number`, runs Rule-4 pre-checks concurrently, and ranks results.
pub async fn discover_candidates(
    client: Arc<dyn GitHubClient>,
    config: &RadarConfig,
) -> Result<DiscoveryReport, GitHubClientError> {
    let cached: Arc<CachedGitHubClient> = Arc::new(CachedGitHubClient::new(client));
    let jobs = build_search_jobs(config);
    if jobs.is_empty() {
        return Ok(DiscoveryReport {
            scanned_count: 0,
            ready_issues: Vec::new(),
            filtered_out: Vec::new(),
            warnings: Vec::new(),
        });
    }

    let search_results = run_bounded(jobs, SEARCH_CONCURRENCY, {
        let client = Arc::clone(&cached);
        move |job| {
            let client = Arc::clone(&client);
            async move {
                let res = client.search_issues(&job.query, job.per_page).await;
                (job, res)
            }
        }
    })
    .await;

    let mut warnings = Vec::new();
    let watchlist_set: HashSet<String> = config
        .watchlist
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();

    let mut deduped: HashMap<String, RawCandidate> = HashMap::new();
    let mut insert_order: Vec<String> = Vec::new();

    for (job, res) in search_results {
        match res {
            Ok(issues) => {
                for issue in issues {
                    let repo_lower = issue.repo.to_ascii_lowercase();
                    let id = format!("{repo_lower}#{}", issue.number);
                    let in_watchlist =
                        job.is_watchlist_source || watchlist_set.contains(&repo_lower);

                    if let Some(existing) = deduped.get_mut(&id) {
                        existing.in_watchlist |= in_watchlist;
                        if existing.stack == StackKey::Watchlist && job.stack != StackKey::Watchlist
                        {
                            existing.stack = job.stack;
                        }
                    } else {
                        insert_order.push(id.clone());
                        deduped.insert(
                            id,
                            RawCandidate {
                                issue,
                                stack: job.stack,
                                in_watchlist,
                            },
                        );
                    }
                }
            }
            Err(GitHubClientError::Unauthorized) => return Err(GitHubClientError::Unauthorized),
            Err(err) => {
                warnings.push(DiscoveryWarning {
                    scope: job.label,
                    message: err.to_string(),
                });
            }
        }
    }

    let mut candidates: Vec<RawCandidate> = insert_order
        .into_iter()
        .filter_map(|id| deduped.remove(&id))
        .collect();

    // Prioritize watchlist items first so cap enforcement keeps curated targets intact.
    candidates.sort_by_key(|a| std::cmp::Reverse(a.in_watchlist));
    let total_cap = config
        .max_issues_per_stack
        .max(1)
        .saturating_mul(config.stacks.len().max(1) + 1)
        .min(120);
    candidates.truncate(total_cap);

    let now_epoch = parse_iso_utc_epoch(&now_iso_utc()).unwrap_or(0);
    let eval_results = run_bounded(candidates, PRECHECK_CONCURRENCY, {
        let client = Arc::clone(&cached);
        move |raw| {
            let client = Arc::clone(&client);
            async move { evaluate_raw_candidate(client.as_ref(), raw, now_epoch).await }
        }
    })
    .await;

    let mut ready_issues = Vec::new();
    let mut filtered_out = Vec::new();
    let mut scanned_count = 0_usize;

    for outcome in eval_results {
        match outcome {
            Ok(candidate) => {
                scanned_count += 1;
                if candidate.pre_check.verdict == PreCheckVerdict::Ready {
                    ready_issues.push(candidate);
                } else {
                    filtered_out.push(candidate);
                }
            }
            Err((_scope, GitHubClientError::Unauthorized)) => {
                return Err(GitHubClientError::Unauthorized);
            }
            Err((scope, err)) => {
                warnings.push(DiscoveryWarning {
                    scope,
                    message: err.to_string(),
                });
            }
        }
    }

    ready_issues.sort_by(|a, b| {
        b.in_watchlist
            .cmp(&a.in_watchlist)
            .then_with(|| b.score.total.cmp(&a.score.total))
            .then_with(|| {
                a.repo
                    .to_ascii_lowercase()
                    .cmp(&b.repo.to_ascii_lowercase())
            })
            .then_with(|| b.number.cmp(&a.number))
    });

    filtered_out.sort_by(|a, b| {
        filtered_verdict_rank(a.pre_check.verdict)
            .cmp(&filtered_verdict_rank(b.pre_check.verdict))
            .then_with(|| b.in_watchlist.cmp(&a.in_watchlist))
            .then_with(|| b.score.total.cmp(&a.score.total))
            .then_with(|| {
                a.repo
                    .to_ascii_lowercase()
                    .cmp(&b.repo.to_ascii_lowercase())
            })
            .then_with(|| b.number.cmp(&a.number))
    });

    Ok(DiscoveryReport {
        scanned_count,
        ready_issues,
        filtered_out,
        warnings,
    })
}

/// Builds a serializable [`RadarSnapshot`] combining discovery candidates, Watchtower PRs,
/// and merged portfolio exports with accurate summary counts.
#[must_use]
pub fn build_radar_snapshot(
    config: &RadarConfig,
    discovery: DiscoveryReport,
    watchtower: Vec<PullRequestStatusItem>,
    merged_exports: Vec<ExportedContribution>,
) -> RadarSnapshot {
    let ready_count = discovery.ready_issues.len();
    let filtered_count = discovery.filtered_out.len();
    let open_prs_count = watchtower.len();
    let needs_action_prs_count = watchtower
        .iter()
        .filter(|pr| pr.category == WatchtowerCategory::NeedsAction)
        .count();
    let merged_export_count = merged_exports.len();

    RadarSnapshot {
        schema_version: RADAR_SNAPSHOT_SCHEMA_VERSION,
        generated_at: now_iso_utc(),
        author: config.github_user.clone(),
        watchlist: config.watchlist.clone(),
        summary: RadarSummary {
            ready_count,
            filtered_count,
            open_prs_count,
            needs_action_prs_count,
            merged_export_count,
        },
        ready_issues: discovery.ready_issues,
        filtered_out: discovery.filtered_out,
        watchtower,
        merged_exports,
    }
}

/// Runs discovery, Watchtower open PR triage, and merged contribution export concurrently
/// to produce a complete [`RadarSnapshot`] plus non-fatal discovery warnings.
pub async fn generate_radar_snapshot_with_warnings(
    client: Arc<dyn GitHubClient>,
    config: &RadarConfig,
    pr_limit: u8,
) -> Result<(RadarSnapshot, Vec<DiscoveryWarning>), GitHubClientError> {
    let discovery_fut = discover_candidates(Arc::clone(&client), config);

    let (discovery, watchtower, merged_exports) = match config.github_user.as_deref() {
        Some(author) if !author.trim().is_empty() => {
            let watchtower_fut = fetch_pull_request_watchtower(client.as_ref(), author, pr_limit);
            let export_fut = export_merged_contributions(client.as_ref(), author, pr_limit);
            tokio::try_join!(discovery_fut, watchtower_fut, export_fut)?
        }
        _ => {
            let discovery = discovery_fut.await?;
            (discovery, Vec::new(), Vec::new())
        }
    };

    let warnings = discovery.warnings.clone();
    let snapshot = build_radar_snapshot(config, discovery, watchtower, merged_exports);
    Ok((snapshot, warnings))
}

/// Runs discovery, Watchtower open PR triage, and merged contribution export concurrently
/// to produce a complete [`RadarSnapshot`].
pub async fn generate_radar_snapshot(
    client: Arc<dyn GitHubClient>,
    config: &RadarConfig,
    pr_limit: u8,
) -> Result<RadarSnapshot, GitHubClientError> {
    let (snapshot, _) = generate_radar_snapshot_with_warnings(client, config, pr_limit).await?;
    Ok(snapshot)
}

fn build_search_jobs(config: &RadarConfig) -> Vec<SearchJob> {
    let per_page = config.max_issues_per_stack.clamp(1, MAX_ISSUES_PER_SEARCH) as u8;
    let mut jobs = Vec::new();
    let mut seen_stacks = HashSet::new();

    for stack in &config.stacks {
        if *stack == StackKey::Watchlist || !seen_stacks.insert(*stack) {
            continue;
        }
        if let Some(profile) = DEFAULT_STACK_PROFILES.iter().find(|p| p.key == *stack) {
            jobs.push(SearchJob {
                stack: *stack,
                is_watchlist_source: false,
                query: build_stack_search_query(profile),
                per_page,
                label: format!("stack:{}", stack.as_str()),
            });
        }
    }

    if !config.watchlist.is_empty() {
        let watchlist_per_repo = config.max_issues_per_stack.clamp(1, 15) as u8;
        for slug in &config.watchlist {
            jobs.push(SearchJob {
                stack: StackKey::Watchlist,
                is_watchlist_source: true,
                query: format!("repo:{slug} is:issue is:open no:assignee"),
                per_page: watchlist_per_repo,
                label: format!("watchlist:{slug}"),
            });
        }
    }

    jobs
}

async fn evaluate_raw_candidate(
    client: &dyn GitHubClient,
    raw: RawCandidate,
    now_epoch_secs: i64,
) -> Result<CandidateIssue, (String, GitHubClientError)> {
    let scope = format!("{}#{}", raw.issue.repo, raw.issue.number);
    let Some((owner, repo)) = raw.issue.repo.split_once('/') else {
        return Err((
            scope.clone(),
            GitHubClientError::InvalidInput(format!("malformed repo slug `{}`", raw.issue.repo)),
        ));
    };

    let (pre_check, velocity, repo_info) = tokio::try_join!(
        evaluate_known_issue(client, owner, repo, &raw.issue),
        compute_repo_velocity(client, owner, repo),
        client.get_repo_info(owner, repo),
    )
    .map_err(|err| (scope, err))?;

    let effective_stack = resolve_effective_stack(raw.stack, repo_info.language.as_deref());
    let score = score_candidate(
        &raw.issue,
        &repo_info,
        &velocity,
        effective_stack,
        raw.in_watchlist,
        now_epoch_secs,
    );
    let repro_summary = extract_repro_summary(&raw.issue);

    Ok(CandidateIssue {
        id: format!(
            "{}#{}",
            raw.issue.repo.to_ascii_lowercase(),
            raw.issue.number
        ),
        repo: raw.issue.repo,
        number: raw.issue.number,
        title: raw.issue.title,
        url: raw.issue.html_url,
        state: raw.issue.state,
        created_at: raw.issue.created_at,
        updated_at: raw.issue.updated_at,
        labels: raw.issue.labels,
        comments_count: raw.issue.comments_count,
        stack: effective_stack,
        in_watchlist: raw.in_watchlist,
        repro_summary,
        pre_check,
        velocity,
        score,
    })
}

fn resolve_effective_stack(source_stack: StackKey, primary_language: Option<&str>) -> StackKey {
    if source_stack != StackKey::Watchlist {
        return source_stack;
    }

    match primary_language.map(str::to_ascii_lowercase).as_deref() {
        Some("java") => StackKey::Java,
        Some("typescript" | "javascript") => StackKey::Typescript,
        Some("python") => StackKey::Python,
        _ => StackKey::Watchlist,
    }
}

const fn filtered_verdict_rank(verdict: PreCheckVerdict) -> u8 {
    match verdict {
        PreCheckVerdict::HasPr => 1,
        PreCheckVerdict::Claimed => 2,
        PreCheckVerdict::Gated => 3,
        PreCheckVerdict::Blocked => 4,
        PreCheckVerdict::Ready => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::MockGitHubClient;
    use crate::types::{CheckRunSummary, MergeableState};

    #[tokio::test]
    async fn discovers_deduplicates_prioritizes_watchlist_and_filters_traps() {
        let mock = Arc::new(MockGitHubClient::with_canonical_fixtures());
        let config = RadarConfig {
            github_user: Some("test-contributor".to_string()),
            stacks: vec![StackKey::Typescript, StackKey::Java, StackKey::Python],
            watchlist: vec!["acme/open-ready".to_string()],
            max_issues_per_stack: 10,
        };

        let report = discover_candidates(Arc::clone(&mock) as Arc<dyn GitHubClient>, &config)
            .await
            .expect("discover");

        assert!(report.warnings.is_empty());

        // Ready should only contain truly clean or gate-satisfied issues (no traps!).
        let ready_ids: Vec<&str> = report.ready_issues.iter().map(|i| i.id.as_str()).collect();
        assert!(ready_ids.contains(&"acme/open-ready#101"));
        assert!(ready_ids.contains(&"strictorg/approved-gatekeeper#56"));
        assert!(ready_ids.contains(&"calorg/open-pr-gatekeeper#78"));
        assert!(!ready_ids.contains(&"acme/open-ready#102"));
        assert!(!ready_ids.contains(&"acme/open-ready#103"));
        assert!(!ready_ids.contains(&"acme/open-ready#104"));
        assert!(!ready_ids.contains(&"lockedcorp/collaborators-only#42"));

        // Watchlist repo acme/open-ready#101 should rank first among Ready candidates.
        assert_eq!(report.ready_issues[0].id, "acme/open-ready#101");
        assert!(report.ready_issues[0].in_watchlist);

        // Zero duplicate issue entries across stack + watchlist searches.
        let mut all_ids: Vec<&str> = report
            .ready_issues
            .iter()
            .chain(report.filtered_out.iter())
            .map(|i| i.id.as_str())
            .collect();
        let raw_len = all_ids.len();
        all_ids.sort_unstable();
        all_ids.dedup();
        assert_eq!(all_ids.len(), raw_len);

        // Filtered out contains the traps with accurate verdicts.
        let claimed = report
            .filtered_out
            .iter()
            .find(|i| i.id == "acme/open-ready#102")
            .expect("102 filtered");
        assert_eq!(claimed.pre_check.verdict, PreCheckVerdict::Claimed);

        let blocked = report
            .filtered_out
            .iter()
            .find(|i| i.id == "lockedcorp/collaborators-only#42")
            .expect("42 filtered");
        assert_eq!(blocked.pre_check.verdict, PreCheckVerdict::Blocked);

        // Per-run repo info caching avoids duplicate upstream get_repo_info fetches across
        // issues sharing acme/open-ready (issues 101, 102, 103, 104 share one repo call).
        let counts = mock.call_counts();
        assert_eq!(counts.get_repo_info, 4);
    }

    #[tokio::test]
    async fn watchlist_only_mode_skips_language_searches() {
        let mock = Arc::new(MockGitHubClient::with_canonical_fixtures());
        let config = RadarConfig {
            github_user: None,
            stacks: vec![StackKey::Watchlist],
            watchlist: vec!["lockedcorp/collaborators-only".to_string()],
            max_issues_per_stack: 10,
        };

        let report = discover_candidates(Arc::clone(&mock) as Arc<dyn GitHubClient>, &config)
            .await
            .expect("watchlist only");

        assert!(report.ready_issues.is_empty());
        assert_eq!(report.filtered_out.len(), 1);
        assert_eq!(
            report.filtered_out[0].id,
            "lockedcorp/collaborators-only#42"
        );
        assert_eq!(mock.call_counts().search_issues, 1);
    }

    #[tokio::test]
    async fn builds_valid_camel_case_radar_snapshot_schema() {
        let mock = Arc::new(MockGitHubClient::with_canonical_fixtures());
        let config = RadarConfig {
            github_user: Some("test-contributor".to_string()),
            stacks: vec![StackKey::Typescript],
            watchlist: vec!["acme/open-ready".to_string()],
            max_issues_per_stack: 10,
        };

        let discovery = discover_candidates(mock, &config).await.expect("discover");
        let watchtower = vec![PullRequestStatusItem {
            repo: "acme/open-ready".to_string(),
            number: 801,
            title: "fix: spaces in path".to_string(),
            url: "https://github.com/acme/open-ready/pull/801".to_string(),
            is_draft: false,
            updated_at: "2026-12-01T17:00:00Z".to_string(),
            head_ref_oid: "sha-801".to_string(),
            mergeable: MergeableState::Conflicting,
            merge_state_status: "DIRTY".to_string(),
            review_decision: None,
            category: WatchtowerCategory::NeedsAction,
            action_reasons: vec!["Merge conflicts detected".to_string()],
            unresolved_threads: 0,
            failing_checks: vec![CheckRunSummary {
                name: "unit-tests".to_string(),
                status: "COMPLETED".to_string(),
                conclusion: Some("FAILURE".to_string()),
                url: None,
            }],
            action_required_workflows: vec![],
            passing_checks_count: 0,
        }];

        let snapshot = build_radar_snapshot(&config, discovery, watchtower, vec![]);
        assert_eq!(snapshot.schema_version, 1);
        assert_eq!(snapshot.summary.ready_count, snapshot.ready_issues.len());
        assert_eq!(snapshot.summary.filtered_count, snapshot.filtered_out.len());
        assert_eq!(snapshot.summary.open_prs_count, 1);
        assert_eq!(snapshot.summary.needs_action_prs_count, 1);

        let value = serde_json::to_value(&snapshot).expect("serialize snapshot");
        assert!(value.get("readyIssues").is_some());
        assert!(value.get("filteredOut").is_some());
        assert!(value.get("watchtower").is_some());
        assert!(value["readyIssues"][0].get("reproSummary").is_some());
        assert!(value["readyIssues"][0].get("preCheck").is_some());
        assert!(value["readyIssues"][0]["score"].get("total").is_some());
    }

    #[tokio::test]
    async fn generate_radar_snapshot_populates_discovery_watchtower_and_exports() {
        let mock = Arc::new(MockGitHubClient::with_canonical_fixtures());
        let config = RadarConfig {
            github_user: Some("test-contributor".to_string()),
            stacks: vec![StackKey::Typescript],
            watchlist: vec!["acme/open-ready".to_string()],
            max_issues_per_stack: 10,
        };

        let snapshot = generate_radar_snapshot(mock, &config, 20)
            .await
            .expect("full snapshot");
        assert!(!snapshot.ready_issues.is_empty());
        assert_eq!(snapshot.summary.open_prs_count, 5);
        assert_eq!(snapshot.summary.needs_action_prs_count, 2);
        assert_eq!(snapshot.summary.merged_export_count, 1);
    }
}
