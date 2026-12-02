use std::collections::HashSet;

use crate::github::{AuthorOpenPrDetail, GitHubClient, GitHubClientError};
use crate::types::{MergeableState, PullRequestStatusItem, WatchtowerCategory};

/// Queries open pull requests authored by `author` and classifies them for Watchtower triage.
pub async fn fetch_pull_request_watchtower(
    client: &dyn GitHubClient,
    author: &str,
    limit: u8,
) -> Result<Vec<PullRequestStatusItem>, GitHubClientError> {
    let prs = client.list_author_open_prs(author, limit).await?;
    let mut items: Vec<PullRequestStatusItem> = prs.iter().map(classify_open_pr).collect();

    items.sort_by(|a, b| {
        category_priority(a.category)
            .cmp(&category_priority(b.category))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| {
                a.repo
                    .to_ascii_lowercase()
                    .cmp(&b.repo.to_ascii_lowercase())
            })
            .then_with(|| b.number.cmp(&a.number))
    });

    Ok(items)
}

/// Deterministic Watchtower classifier separating author-actionable PRs from maintainer-waiting PRs
/// without misclassifying `ACTION_REQUIRED` CI approval gates as code failures.
#[must_use]
pub fn classify_open_pr(pr: &AuthorOpenPrDetail) -> PullRequestStatusItem {
    let mut failing_checks = Vec::new();
    let mut action_required_workflows = Vec::new();
    let mut passing_checks_count = 0_u32;
    let mut seen_checks = HashSet::new();

    for check in pr.check_runs.iter().chain(pr.actions_runs.iter()) {
        let dedup_key = format!(
            "{}::{}",
            check.name.trim().to_ascii_lowercase(),
            check.url.as_deref().unwrap_or("")
        );
        if !seen_checks.insert(dedup_key) {
            continue;
        }

        let conclusion = check
            .conclusion
            .as_deref()
            .map(str::to_ascii_uppercase)
            .unwrap_or_default();

        match conclusion.as_str() {
            "ACTION_REQUIRED" => action_required_workflows.push(check.clone()),
            "FAILURE" | "TIMED_OUT" | "ERROR" | "STARTUP_FAILURE" => {
                failing_checks.push(check.clone());
            }
            "SUCCESS" => {
                passing_checks_count += 1;
            }
            _ => {}
        }
    }

    let mut action_reasons = Vec::new();
    let merge_state_upper = pr.merge_state_status.trim().to_ascii_uppercase();

    if pr.mergeable == MergeableState::Conflicting || merge_state_upper == "DIRTY" {
        action_reasons.push("Merge conflicts detected against base branch".to_string());
    }

    if pr.unresolved_threads > 0 {
        let noun = if pr.unresolved_threads == 1 {
            "thread"
        } else {
            "threads"
        };
        action_reasons.push(format!(
            "{} unresolved review {noun}",
            pr.unresolved_threads
        ));
    }

    let changes_requested = pr
        .review_decision
        .as_deref()
        .is_some_and(|d| d.eq_ignore_ascii_case("CHANGES_REQUESTED"))
        || pr
            .latest_reviews
            .iter()
            .any(|rev| rev.state.eq_ignore_ascii_case("CHANGES_REQUESTED"));
    if changes_requested {
        action_reasons.push("Changes requested in maintainer review".to_string());
    }

    if !failing_checks.is_empty() {
        let names = failing_checks
            .iter()
            .take(3)
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        action_reasons.push(format!(
            "{} failing CI check(s): {names}",
            failing_checks.len()
        ));
    }

    let has_stale_approval = !pr.head_ref_oid.is_empty()
        && pr
            .review_decision
            .as_deref()
            .is_some_and(|d| !d.eq_ignore_ascii_case("APPROVED"))
        && pr.latest_reviews.iter().any(|rev| {
            rev.state.eq_ignore_ascii_case("APPROVED")
                && rev
                    .commit_oid
                    .as_deref()
                    .is_some_and(|oid| !oid.is_empty() && oid != pr.head_ref_oid)
        });

    let category = if !action_reasons.is_empty() {
        WatchtowerCategory::NeedsAction
    } else if !pr.is_draft
        && pr.mergeable == MergeableState::Mergeable
        && pr
            .review_decision
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case("APPROVED"))
        && matches!(merge_state_upper.as_str(), "CLEAN" | "HAS_HOOKS")
        && action_required_workflows.is_empty()
    {
        action_reasons.push("Approved, checks passing, and cleanly mergeable".to_string());
        WatchtowerCategory::ReadyToMerge
    } else {
        if !action_required_workflows.is_empty() {
            let wf_names = action_required_workflows
                .iter()
                .map(|w| w.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            action_reasons.push(format!(
                "Waiting for maintainer to approve workflow: {wf_names} (action_required)"
            ));
        }
        if has_stale_approval {
            action_reasons.push(
                "Prior approval covered an earlier commit; awaiting maintainer re-review"
                    .to_string(),
            );
        }
        if pr.is_draft {
            action_reasons.push("Draft PR awaiting completion by author".to_string());
        } else if !pr
            .review_decision
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case("APPROVED"))
        {
            action_reasons.push("Awaiting maintainer review".to_string());
        } else if merge_state_upper == "BEHIND" {
            action_reasons.push("Branch is behind base branch".to_string());
        } else if action_reasons.is_empty() {
            action_reasons.push("Waiting on repository merge rules".to_string());
        }
        WatchtowerCategory::Waiting
    };

    PullRequestStatusItem {
        repo: pr.repo.clone(),
        number: pr.number,
        title: pr.title.clone(),
        url: pr.url.clone(),
        is_draft: pr.is_draft,
        updated_at: pr.updated_at.clone(),
        head_ref_oid: pr.head_ref_oid.clone(),
        mergeable: pr.mergeable,
        merge_state_status: pr.merge_state_status.clone(),
        review_decision: pr.review_decision.clone(),
        category,
        action_reasons,
        unresolved_threads: pr.unresolved_threads,
        failing_checks,
        action_required_workflows,
        passing_checks_count,
    }
}

const fn category_priority(cat: WatchtowerCategory) -> u8 {
    match cat {
        WatchtowerCategory::NeedsAction => 1,
        WatchtowerCategory::ReadyToMerge => 2,
        WatchtowerCategory::Waiting => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::MockGitHubClient;

    #[tokio::test]
    async fn separates_needs_action_ready_to_merge_and_action_required_waiting() {
        let mock = MockGitHubClient::with_canonical_fixtures();
        let items = fetch_pull_request_watchtower(&mock, "test-contributor", 20)
            .await
            .expect("watchtower");

        assert_eq!(items.len(), 5);

        let pr_801 = items.iter().find(|p| p.number == 801).expect("801");
        assert_eq!(pr_801.category, WatchtowerCategory::NeedsAction);
        assert_eq!(pr_801.failing_checks.len(), 1);
        assert!(
            pr_801
                .action_reasons
                .iter()
                .any(|r| r.contains("Merge conflicts"))
        );

        // #802 has ACTION_REQUIRED workflow approval pending: must stay Waiting, NOT NeedsAction.
        let pr_802 = items.iter().find(|p| p.number == 802).expect("802");
        assert_eq!(pr_802.category, WatchtowerCategory::Waiting);
        assert!(pr_802.failing_checks.is_empty());
        assert_eq!(pr_802.action_required_workflows.len(), 1);
        assert_eq!(pr_802.action_required_workflows[0].name, "CI Gate");

        let pr_803 = items.iter().find(|p| p.number == 803).expect("803");
        assert_eq!(pr_803.category, WatchtowerCategory::ReadyToMerge);
        assert_eq!(pr_803.passing_checks_count, 1);

        let pr_804 = items.iter().find(|p| p.number == 804).expect("804");
        assert_eq!(pr_804.category, WatchtowerCategory::Waiting);

        let pr_806 = items.iter().find(|p| p.number == 806).expect("806");
        assert_eq!(pr_806.category, WatchtowerCategory::NeedsAction);
        assert_eq!(pr_806.unresolved_threads, 1);

        // NeedsAction items must appear before ReadyToMerge and Waiting.
        assert_eq!(items[0].category, WatchtowerCategory::NeedsAction);
        assert_eq!(items[1].category, WatchtowerCategory::NeedsAction);
        assert_eq!(items[2].category, WatchtowerCategory::ReadyToMerge);
    }
}
