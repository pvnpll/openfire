use crate::github::{GitHubClient, GitHubClientError, GitHubPrSummary, PrQueryState};
use crate::time_util::hours_between;
use crate::types::{PrState, RepoVelocityMetrics};

const VELOCITY_PR_SAMPLE_SIZE: u8 = 20;

/// Fetches recent closed pull requests for `owner/repo` and computes merge velocity metrics.
pub async fn compute_repo_velocity(
    client: &dyn GitHubClient,
    owner: &str,
    repo: &str,
) -> Result<RepoVelocityMetrics, GitHubClientError> {
    let closed_prs = client
        .list_repo_prs(owner, repo, PrQueryState::Closed, VELOCITY_PR_SAMPLE_SIZE)
        .await?;
    Ok(calculate_velocity_metrics(&closed_prs))
}

/// Computes external contributor merge count and median time-to-merge from closed PRs,
/// ignoring automated dependency bots (`is_bot == true`).
#[must_use]
pub fn calculate_velocity_metrics(closed_prs: &[GitHubPrSummary]) -> RepoVelocityMetrics {
    let human_closed: Vec<&GitHubPrSummary> = closed_prs.iter().filter(|pr| !pr.is_bot).collect();
    let recent_sample_size = human_closed.len() as u32;

    let mut merge_durations: Vec<f64> = Vec::new();
    let mut recent_external_merged_count = 0_u32;

    for pr in human_closed {
        if pr.state != PrState::Merged {
            continue;
        }
        let Some(merged_at) = pr.merged_at.as_deref() else {
            continue;
        };
        recent_external_merged_count += 1;
        if let Some(hours) = hours_between(&pr.created_at, merged_at) {
            merge_durations.push(hours.max(0.0));
        }
    }

    let median_merge_hours = median_rounded(&mut merge_durations);

    RepoVelocityMetrics {
        recent_external_merged_count,
        recent_sample_size,
        median_merge_hours,
    }
}

fn median_rounded(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    let raw_median = if values.len().is_multiple_of(2) {
        f64::midpoint(values[mid - 1], values[mid])
    } else {
        values[mid]
    };
    Some((raw_median * 10.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::fixtures::canonical_dataset;

    #[test]
    fn calculates_median_merge_hours_ignoring_bots() {
        let ds = canonical_dataset();
        let prs = &ds.repo_prs["acme/open-ready"];
        let closed: Vec<GitHubPrSummary> = prs
            .iter()
            .filter(|pr| pr.state != PrState::Open)
            .cloned()
            .collect();

        // Human merged PRs: #180 (18h) and #179 (12h); Dependabot PR #175 (1h) excluded.
        let metrics = calculate_velocity_metrics(&closed);
        assert_eq!(metrics.recent_sample_size, 2);
        assert_eq!(metrics.recent_external_merged_count, 2);
        assert_eq!(metrics.median_merge_hours, Some(15.0));
    }

    #[test]
    fn returns_none_median_when_zero_human_prs_merged() {
        let unmerged = vec![GitHubPrSummary {
            repo: "strictorg/approved-gatekeeper".to_string(),
            number: 300,
            title: "closed unmerged".to_string(),
            html_url: "https://github.com/strictorg/approved-gatekeeper/pull/300".to_string(),
            state: PrState::Closed,
            author: "contributor".to_string(),
            is_bot: false,
            is_draft: false,
            created_at: "2026-12-01T00:00:00Z".to_string(),
            updated_at: "2026-12-01T02:00:00Z".to_string(),
            merged_at: None,
            body: String::new(),
        }];

        let metrics = calculate_velocity_metrics(&unmerged);
        assert_eq!(metrics.recent_sample_size, 1);
        assert_eq!(metrics.recent_external_merged_count, 0);
        assert_eq!(metrics.median_merge_hours, None);
    }
}
