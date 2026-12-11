pub mod claims;
pub mod policy;
pub mod prs;

use std::collections::HashSet;

use crate::github::{GitHubClient, GitHubClientError, GitHubComment, GitHubIssueDetail};
use crate::time_util::now_iso_utc;
use crate::types::{
    CompetingPr, IssueState, PolicyGateSignal, PolicyGateType, PrState, PreCheckResult,
    PreCheckVerdict, RepoPolicyAudit,
};

pub use claims::{detect_issue_triage_blocker, extract_claim_signals};
pub use policy::{audit_repo_bundle, inspect_repo_policy, is_gate_satisfied_for_issue};
pub use prs::{find_competing_prs, matches_issue_number_reference, merge_competing_prs};

/// Parses either `https://github.com/<owner>/<repo>/issues/<number>` or `<owner>/<repo>#<number>`.
pub fn parse_issue_url(input: &str) -> Result<(String, String, u64), GitHubClientError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(GitHubClientError::InvalidInput(
            "issue URL or reference must not be empty".to_string(),
        ));
    }

    if let Some((slug_part, num_part)) = trimmed.split_once('#')
        && !trimmed.starts_with("http://")
        && !trimmed.starts_with("https://")
    {
        let (owner, repo) = split_owner_repo(slug_part)?;
        let clean_num = num_part.trim();
        let number = clean_num.parse::<u64>().map_err(|_| {
            GitHubClientError::InvalidInput(format!("invalid issue number in `{trimmed}`"))
        })?;
        if number == 0 {
            return Err(GitHubClientError::InvalidInput(
                "issue number must be >= 1".to_string(),
            ));
        }
        return Ok((owner, repo, number));
    }

    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let path = without_query
        .strip_prefix("https://github.com/")
        .or_else(|| without_query.strip_prefix("http://github.com/"))
        .ok_or_else(|| {
            GitHubClientError::InvalidInput(format!(
                "expected a GitHub issue URL (`https://github.com/owner/repo/issues/123`), got `{trimmed}`"
            ))
        })?;

    let parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    if parts.len() != 4 || parts[2] != "issues" {
        return Err(GitHubClientError::InvalidInput(format!(
            "URL must point to `/issues/<number>`, got `{trimmed}`"
        )));
    }

    let owner = parts[0].trim();
    let repo = parts[1].trim();
    if !is_valid_slug_part(owner) || !is_valid_slug_part(repo) {
        return Err(GitHubClientError::InvalidInput(format!(
            "invalid GitHub owner or repository name in `{trimmed}`"
        )));
    }

    let number = parts[3].parse::<u64>().map_err(|_| {
        GitHubClientError::InvalidInput(format!("invalid issue number `{}`", parts[3]))
    })?;
    if number == 0 {
        return Err(GitHubClientError::InvalidInput(
            "issue number must be >= 1".to_string(),
        ));
    }

    Ok((owner.to_string(), repo.to_string(), number))
}

/// Fetches an issue and executes the complete Rule-4 pre-check pipeline against `client`.
pub async fn check_issue_eligibility(
    client: &dyn GitHubClient,
    owner: &str,
    repo: &str,
    number: u64,
) -> Result<(GitHubIssueDetail, PreCheckResult), GitHubClientError> {
    let issue = client.get_issue(owner, repo, number).await?;
    let pre_check = evaluate_known_issue(client, owner, repo, &issue).await?;
    Ok((issue, pre_check))
}

/// Evaluates Rule-4 pre-check eligibility for an already-fetched [`GitHubIssueDetail`].
pub async fn evaluate_known_issue(
    client: &dyn GitHubClient,
    owner: &str,
    repo: &str,
    issue: &GitHubIssueDetail,
) -> Result<PreCheckResult, GitHubClientError> {
    let (policy, comments, competing_prs) = tokio::try_join!(
        inspect_repo_policy(client, owner, repo),
        client.list_issue_comments(owner, repo, issue.number),
        find_competing_prs(client, owner, repo, issue),
    )?;

    Ok(evaluate_issue_from_parts(
        issue,
        policy,
        &comments,
        competing_prs,
    ))
}

/// Pure Rule-4 classifier operating on already-fetched repository, comment, and PR artifacts.
#[must_use]
pub fn evaluate_issue_from_parts(
    issue: &GitHubIssueDetail,
    mut policy: RepoPolicyAudit,
    comments: &[GitHubComment],
    competing_prs: Vec<CompetingPr>,
) -> PreCheckResult {
    let inspected_at = now_iso_utc();
    let claim_signals = extract_claim_signals(comments);
    let triage_blocker = detect_issue_triage_blocker(issue, comments);

    if let Some(reason) = triage_blocker.as_ref()
        && !policy
            .gates
            .iter()
            .any(|g| g.gate_type == PolicyGateType::NeedsMaintainerDecision)
    {
        policy.gates.push(PolicyGateSignal {
            gate_type: PolicyGateType::NeedsMaintainerDecision,
            blocking: true,
            detail: reason.clone(),
            source: "issue_triage".to_string(),
        });
    }

    let mut hard_block_reasons = Vec::new();
    for gate in &policy.gates {
        if gate.blocking
            && matches!(
                gate.gate_type,
                PolicyGateType::ArchivedOrDisabled
                    | PolicyGateType::CollaboratorsOnly
                    | PolicyGateType::AiContributionRestricted
            )
        {
            hard_block_reasons.push(gate.detail.clone());
        }
    }
    if issue.state == IssueState::Closed {
        hard_block_reasons.push(format!("Issue #{} is already closed", issue.number));
    }
    if !hard_block_reasons.is_empty() {
        return PreCheckResult {
            verdict: PreCheckVerdict::Blocked,
            reasons: dedup_strings(hard_block_reasons),
            policy,
            claim_signals,
            competing_prs,
            inspected_at,
        };
    }

    let blocking_prs: Vec<&CompetingPr> = competing_prs
        .iter()
        .filter(|pr| matches!(pr.state, PrState::Open | PrState::Merged))
        .collect();
    if !blocking_prs.is_empty() {
        let reasons = blocking_prs
            .iter()
            .map(|pr| {
                let state_label = match pr.state {
                    PrState::Open => "open",
                    PrState::Merged => "merged",
                    PrState::Closed => "closed",
                };
                format!(
                    "Competing {state_label} PR #{} by @{} ({})",
                    pr.number, pr.author, pr.source
                )
            })
            .collect();
        return PreCheckResult {
            verdict: PreCheckVerdict::HasPr,
            reasons: dedup_strings(reasons),
            policy,
            claim_signals,
            competing_prs,
            inspected_at,
        };
    }

    if !issue.assignees.is_empty() || !claim_signals.is_empty() {
        let mut reasons = Vec::new();
        if !issue.assignees.is_empty() {
            let handles = issue
                .assignees
                .iter()
                .map(|a| format!("@{a}"))
                .collect::<Vec<_>>()
                .join(", ");
            reasons.push(format!("Issue is already assigned to {handles}"));
        }
        for claim in &claim_signals {
            reasons.push(format!(
                "Active claim comment by @{}: \"{}\"",
                claim.author, claim.excerpt
            ));
        }
        return PreCheckResult {
            verdict: PreCheckVerdict::Claimed,
            reasons: dedup_strings(reasons),
            policy,
            claim_signals,
            competing_prs,
            inspected_at,
        };
    }

    let mut unsatisfied_gates: Vec<String> = policy
        .gates
        .iter()
        .filter(|gate| gate.blocking && !is_gate_satisfied_for_issue(gate, issue))
        .map(|gate| format!("{} ({})", gate.detail, gate.source))
        .collect();
    if let Some(reason) = triage_blocker {
        unsatisfied_gates.push(reason);
    }
    if !unsatisfied_gates.is_empty() {
        return PreCheckResult {
            verdict: PreCheckVerdict::Gated,
            reasons: dedup_strings(unsatisfied_gates),
            policy,
            claim_signals,
            competing_prs,
            inspected_at,
        };
    }

    let reasons = build_ready_reasons(&policy, comments, &competing_prs, issue);
    PreCheckResult {
        verdict: PreCheckVerdict::Ready,
        reasons,
        policy,
        claim_signals,
        competing_prs,
        inspected_at,
    }
}

fn build_ready_reasons(
    policy: &RepoPolicyAudit,
    comments: &[GitHubComment],
    competing_prs: &[CompetingPr],
    issue: &GitHubIssueDetail,
) -> Vec<String> {
    let mut reasons = Vec::new();
    if policy.pull_request_creation_policy == "all" {
        reasons.push(
            "External pull requests enabled (`pull_request_creation_policy: all`)".to_string(),
        );
    } else {
        reasons.push("No collaborator-only PR restriction detected".to_string());
    }

    for gate in &policy.gates {
        if gate.blocking && is_gate_satisfied_for_issue(gate, issue) {
            reasons.push(format!(
                "Satisfies repo gatekeeper on issue #{}: {}",
                issue.number, gate.detail
            ));
        } else if !gate.blocking {
            reasons.push(format!("Advisory: {}", gate.detail));
        }
    }

    reasons.push(format!(
        "Zero active claims across {} issue comment(s)",
        comments.len()
    ));

    if competing_prs.is_empty() {
        reasons.push("Zero competing PRs referencing this issue".to_string());
    } else {
        reasons.push("No open/merged competing PRs (only closed unmerged attempts)".to_string());
    }

    dedup_strings(reasons)
}

fn dedup_strings(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|item| seen.insert(item.clone()))
        .collect()
}

fn split_owner_repo(slug: &str) -> Result<(String, String), GitHubClientError> {
    let parts: Vec<&str> = slug.trim().split('/').collect();
    if parts.len() != 2 || !is_valid_slug_part(parts[0]) || !is_valid_slug_part(parts[1]) {
        return Err(GitHubClientError::InvalidInput(format!(
            "invalid repository slug `{slug}`"
        )));
    }
    Ok((parts[0].to_string(), parts[1].to_string()))
}

fn is_valid_slug_part(part: &str) -> bool {
    !part.is_empty() && !part.contains("..") && !part.chars().any(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{MockGitHubClient, canonical_dataset};

    #[test]
    fn parses_github_issue_urls_and_rejects_pull_requests() {
        assert_eq!(
            parse_issue_url("https://github.com/acme/open-ready/issues/101").expect("full url"),
            ("acme".to_string(), "open-ready".to_string(), 101)
        );
        assert_eq!(
            parse_issue_url("https://github.com/acme/open-ready/issues/101#issuecomment-5")
                .expect("with fragment"),
            ("acme".to_string(), "open-ready".to_string(), 101)
        );
        assert_eq!(
            parse_issue_url("acme/open-ready#101").expect("shorthand"),
            ("acme".to_string(), "open-ready".to_string(), 101)
        );
        assert!(parse_issue_url("https://github.com/acme/open-ready/pull/101").is_err());
        assert!(parse_issue_url("https://example.com/acme/open-ready/issues/101").is_err());
    }

    #[tokio::test]
    async fn classifies_all_canonical_rule4_verdicts_accurately() {
        let mock = MockGitHubClient::with_canonical_fixtures();

        // 1. Clean Ready issue
        let (_, ready) = check_issue_eligibility(&mock, "acme", "open-ready", 101)
            .await
            .expect("101");
        assert_eq!(ready.verdict, PreCheckVerdict::Ready);
        assert!(ready.claim_signals.is_empty());
        assert!(ready.competing_prs.is_empty());

        // 2. Claimed issue via `/claim` comment
        let (_, claimed) = check_issue_eligibility(&mock, "acme", "open-ready", 102)
            .await
            .expect("102");
        assert_eq!(claimed.verdict, PreCheckVerdict::Claimed);
        assert_eq!(claimed.claim_signals.len(), 1);
        assert_eq!(claimed.claim_signals[0].author, "eager-dev");

        // 3. Unlinked open PR overlap (#199 referencing #103)
        let (_, unlinked_pr) = check_issue_eligibility(&mock, "acme", "open-ready", 103)
            .await
            .expect("103");
        assert_eq!(unlinked_pr.verdict, PreCheckVerdict::HasPr);
        assert_eq!(unlinked_pr.competing_prs.len(), 1);
        assert_eq!(unlinked_pr.competing_prs[0].number, 199);

        // 4. Timeline-linked open PR (#205 referencing #104)
        let (_, linked_pr) = check_issue_eligibility(&mock, "acme", "open-ready", 104)
            .await
            .expect("104");
        assert_eq!(linked_pr.verdict, PreCheckVerdict::HasPr);
        assert_eq!(linked_pr.competing_prs[0].number, 205);

        // 5. Collaborators-only hard repo block
        let (_, blocked) = check_issue_eligibility(&mock, "lockedcorp", "collaborators-only", 42)
            .await
            .expect("42");
        assert_eq!(blocked.verdict, PreCheckVerdict::Blocked);
        assert!(
            blocked
                .reasons
                .iter()
                .any(|r| r.contains("collaborators_only"))
        );

        // 6. Approved-label gatekeeper: missing label -> Gated; carries label -> Ready
        let (_, gated_approved) =
            check_issue_eligibility(&mock, "strictorg", "approved-gatekeeper", 55)
                .await
                .expect("55");
        assert_eq!(gated_approved.verdict, PreCheckVerdict::Gated);

        let (_, ready_approved) =
            check_issue_eligibility(&mock, "strictorg", "approved-gatekeeper", 56)
                .await
                .expect("56");
        assert_eq!(ready_approved.verdict, PreCheckVerdict::Ready);
        assert!(
            ready_approved
                .reasons
                .iter()
                .any(|r| r.contains("Satisfies repo gatekeeper"))
        );

        // 7. Open-for-PR gatekeeper: missing -> Gated; carries -> Ready
        let (_, gated_cal) = check_issue_eligibility(&mock, "calorg", "open-pr-gatekeeper", 77)
            .await
            .expect("77");
        assert_eq!(gated_cal.verdict, PreCheckVerdict::Gated);

        let (_, ready_cal) = check_issue_eligibility(&mock, "calorg", "open-pr-gatekeeper", 78)
            .await
            .expect("78");
        assert_eq!(ready_cal.verdict, PreCheckVerdict::Ready);
    }

    #[tokio::test]
    async fn blocks_closed_issues_and_archived_repos_even_without_other_traps() {
        let mut ds = canonical_dataset();
        if let Some(issue) = ds.issues.get_mut(&("acme/open-ready".to_string(), 101)) {
            issue.state = IssueState::Closed;
        }
        let mock_closed = MockGitHubClient::new(ds);
        let (_, res_closed) = check_issue_eligibility(&mock_closed, "acme", "open-ready", 101)
            .await
            .expect("closed issue");
        assert_eq!(res_closed.verdict, PreCheckVerdict::Blocked);

        let mut ds_archived = canonical_dataset();
        if let Some(repo) = ds_archived.repos.get_mut("acme/open-ready") {
            repo.archived = true;
        }
        let mock_archived = MockGitHubClient::new(ds_archived);
        let (_, res_archived) = check_issue_eligibility(&mock_archived, "acme", "open-ready", 101)
            .await
            .expect("archived");
        assert_eq!(res_archived.verdict, PreCheckVerdict::Blocked);
    }

    #[tokio::test]
    async fn claims_already_assigned_issues_and_gates_triage_labels() {
        let mut ds = canonical_dataset();
        if let Some(issue) = ds.issues.get_mut(&("acme/open-ready".to_string(), 101)) {
            issue.assignees = vec!["assigned-user".to_string()];
        }
        let mock_assigned = MockGitHubClient::new(ds);
        let (_, res_assigned) = check_issue_eligibility(&mock_assigned, "acme", "open-ready", 101)
            .await
            .expect("assigned");
        assert_eq!(res_assigned.verdict, PreCheckVerdict::Claimed);

        let mut ds_triage = canonical_dataset();
        if let Some(issue) = ds_triage
            .issues
            .get_mut(&("acme/open-ready".to_string(), 101))
        {
            issue.labels.push("needs triage".to_string());
        }
        let mock_triage = MockGitHubClient::new(ds_triage);
        let (_, res_triage) = check_issue_eligibility(&mock_triage, "acme", "open-ready", 101)
            .await
            .expect("triage");
        assert_eq!(res_triage.verdict, PreCheckVerdict::Gated);
    }

    #[tokio::test]
    async fn blocks_ai_restricted_repos_and_keeps_disclosure_advisory_ready() {
        let mut ds_blocked = canonical_dataset();
        if let Some(files) = ds_blocked.files.get_mut("acme/open-ready") {
            files.agent_docs.push((
                "AGENTS.md".to_string(),
                "Do not open pull requests against this repository.".to_string(),
            ));
        }
        let mock_blocked = MockGitHubClient::new(ds_blocked);
        let (_, res_blocked) = check_issue_eligibility(&mock_blocked, "acme", "open-ready", 101)
            .await
            .expect("ai restricted");
        assert_eq!(res_blocked.verdict, PreCheckVerdict::Blocked);
        assert!(
            res_blocked
                .reasons
                .iter()
                .any(|r| r.contains("AI/agent instructions"))
        );

        let mut ds_advisory = canonical_dataset();
        if let Some(files) = ds_advisory.files.get_mut("acme/open-ready") {
            files.pr_template = Some(
                "- [ ] I have reviewed the AI-generated content before submitting.".to_string(),
            );
        }
        let mock_advisory = MockGitHubClient::new(ds_advisory);
        let (_, res_advisory) = check_issue_eligibility(&mock_advisory, "acme", "open-ready", 101)
            .await
            .expect("ai disclosure");
        assert_eq!(res_advisory.verdict, PreCheckVerdict::Ready);
        assert!(
            res_advisory
                .reasons
                .iter()
                .any(|r| r.contains("Advisory:") && r.contains("AI-usage disclosure"))
        );
    }
}
