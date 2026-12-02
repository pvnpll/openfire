use std::collections::{HashMap, HashSet};

use crate::github::{
    GitHubClient, GitHubClientError, GitHubIssueDetail, GitHubPrSummary, PrQueryState,
};
use crate::types::{CompetingPr, PrState};

const SEARCH_PR_LIMIT: u8 = 25;
const OPEN_PR_SCAN_LIMIT: u8 = 30;

/// Discovers both timeline-linked PRs and unlinked open/merged/closed PRs referencing `issue`.
pub async fn find_competing_prs(
    client: &dyn GitHubClient,
    owner: &str,
    repo: &str,
    issue: &GitHubIssueDetail,
) -> Result<Vec<CompetingPr>, GitHubClientError> {
    let number_query = issue.number.to_string();
    let (linked, searched, recent_open) = tokio::try_join!(
        client.list_linked_prs(owner, repo, issue.number),
        client.search_repo_prs(
            owner,
            repo,
            &number_query,
            PrQueryState::All,
            SEARCH_PR_LIMIT
        ),
        client.list_repo_prs(owner, repo, PrQueryState::Open, OPEN_PR_SCAN_LIMIT),
    )?;

    Ok(merge_competing_prs(
        owner,
        repo,
        issue,
        linked,
        searched,
        recent_open,
    ))
}

/// Deduplicates and ranks discovered linked and unlinked competing PRs deterministically.
#[must_use]
pub fn merge_competing_prs(
    owner: &str,
    repo: &str,
    issue: &GitHubIssueDetail,
    linked: Vec<CompetingPr>,
    searched: Vec<GitHubPrSummary>,
    recent_open: Vec<GitHubPrSummary>,
) -> Vec<CompetingPr> {
    let mut by_number: HashMap<u64, CompetingPr> = HashMap::new();

    for pr in linked {
        by_number.insert(pr.number, pr);
    }

    for pr in searched.into_iter().chain(recent_open) {
        if by_number.contains_key(&pr.number) {
            continue;
        }
        if let Some(source) = detect_pr_issue_overlap(owner, repo, issue, &pr) {
            by_number.insert(
                pr.number,
                CompetingPr {
                    number: pr.number,
                    title: pr.title,
                    state: pr.state,
                    author: pr.author,
                    url: pr.html_url,
                    source,
                },
            );
        }
    }

    let mut result: Vec<CompetingPr> = by_number.into_values().collect();
    result.sort_by(|a, b| {
        pr_priority(b.state)
            .cmp(&pr_priority(a.state))
            .then_with(|| b.number.cmp(&a.number))
    });
    result
}

const fn pr_priority(state: PrState) -> u8 {
    match state {
        PrState::Open => 3,
        PrState::Merged => 2,
        PrState::Closed => 1,
    }
}

fn detect_pr_issue_overlap(
    owner: &str,
    repo: &str,
    issue: &GitHubIssueDetail,
    pr: &GitHubPrSummary,
) -> Option<String> {
    let combined = format!("{}\n{}", pr.title, pr.body);
    if matches_issue_number_reference(&combined, owner, repo, issue.number) {
        return Some("pr_number_reference".to_string());
    }

    if pr.state == PrState::Open && has_strong_title_overlap(&issue.title, &pr.title) {
        return Some("open_pr_title_overlap".to_string());
    }

    None
}

/// Checks whether PR title or body explicitly references issue `number` without matching substrings like `#1030`.
#[must_use]
pub fn matches_issue_number_reference(text: &str, owner: &str, repo: &str, number: u64) -> bool {
    let lower = text.to_ascii_lowercase();
    let num_str = number.to_string();

    // Exact URL form: github.com/owner/repo/issues/<number>
    let url_needle = format!(
        "github.com/{}/{}/issues/{num_str}",
        owner.trim().to_ascii_lowercase(),
        repo.trim().to_ascii_lowercase()
    );
    if contains_bounded_suffix(&lower, &url_needle) {
        return true;
    }

    // Explicit `#<number>` form with non-digit boundary around it.
    let hash_needle = format!("#{num_str}");
    if contains_bounded_hash_ref(&lower, &hash_needle) {
        return true;
    }

    // Keyword + number without `#` (e.g. "fixes 103", "addresses: 103", "issue 103").
    for kw in [
        "fixes",
        "fix",
        "fixed",
        "closes",
        "close",
        "closed",
        "resolves",
        "resolve",
        "resolved",
        "addresses",
        "refs",
        "ref",
        "issue",
    ] {
        let needle_space = format!("{kw} {num_str}");
        let needle_colon = format!("{kw}: {num_str}");
        let needle_colon_tight = format!("{kw}:{num_str}");
        if contains_bounded_suffix(&lower, &needle_space)
            || contains_bounded_suffix(&lower, &needle_colon)
            || contains_bounded_suffix(&lower, &needle_colon_tight)
        {
            return true;
        }
    }

    false
}

fn contains_bounded_hash_ref(lower: &str, hash_needle: &str) -> bool {
    let mut start = 0;
    while let Some(idx) = lower[start..].find(hash_needle) {
        let abs = start + idx;
        let after = abs + hash_needle.len();
        let next_is_digit = lower[after..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit());
        if !next_is_digit {
            return true;
        }
        start = abs + hash_needle.len();
    }
    false
}

fn contains_bounded_suffix(lower: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(idx) = lower[start..].find(needle) {
        let abs = start + idx;
        let before_ok = abs == 0
            || !lower[..abs]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        let after = abs + needle.len();
        let after_ok = after == lower.len()
            || !lower[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit());
        if before_ok && after_ok {
            return true;
        }
        start = abs + needle.len();
    }
    false
}

fn has_strong_title_overlap(issue_title: &str, pr_title: &str) -> bool {
    let issue_tokens = significant_tokens(issue_title);
    let pr_tokens = significant_tokens(pr_title);
    if issue_tokens.len() < 4 || pr_tokens.len() < 3 {
        return false;
    }
    let shared = issue_tokens.intersection(&pr_tokens).count();
    shared >= 4 && (shared * 100 / issue_tokens.len()) >= 60
}

fn significant_tokens(title: &str) -> HashSet<String> {
    const STOP_WORDS: &[&str] = &[
        "when", "with", "from", "that", "this", "into", "upon", "after", "before", "does",
        "should", "error", "issue", "crash", "fails", "failing", "support",
    ];

    title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|tok| tok.len() >= 4 && !STOP_WORDS.contains(&tok.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::MockGitHubClient;
    use crate::types::IssueState;

    #[test]
    fn avoids_partial_number_matches_like_1030_for_103() {
        assert!(!matches_issue_number_reference(
            "Fix bug in PR #1030 line 1031",
            "acme",
            "open-ready",
            103
        ));
        assert!(matches_issue_number_reference(
            "Addresses #103 with backoff",
            "acme",
            "open-ready",
            103
        ));
        assert!(matches_issue_number_reference(
            "closes 103",
            "acme",
            "open-ready",
            103
        ));
    }

    #[tokio::test]
    async fn discovers_unlinked_open_pr_when_timeline_links_are_empty() {
        let mock = MockGitHubClient::with_canonical_fixtures();
        let issue = mock
            .get_issue("acme", "open-ready", 103)
            .await
            .expect("issue 103");

        let prs = find_competing_prs(&mock, "acme", "open-ready", &issue)
            .await
            .expect("competing prs");

        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].number, 199);
        assert_eq!(prs[0].state, PrState::Open);
        assert_eq!(prs[0].source, "pr_number_reference");
    }

    #[test]
    fn matches_open_pr_with_high_title_overlap_even_without_issue_number() {
        let issue = GitHubIssueDetail {
            repo: "acme/open-ready".to_string(),
            number: 500,
            title: "Plugin registry client hangs indefinitely on TLS handshake timeout".to_string(),
            html_url: "https://github.com/acme/open-ready/issues/500".to_string(),
            state: IssueState::Open,
            author: "reporter".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string()],
            body: "Repro details".to_string(),
            created_at: "2026-12-01T00:00:00Z".to_string(),
            updated_at: "2026-12-01T00:00:00Z".to_string(),
            comments_count: 0,
        };
        let open_pr = GitHubPrSummary {
            repo: "acme/open-ready".to_string(),
            number: 600,
            title: "fix: avoid hang in plugin registry client on TLS handshake timeout".to_string(),
            html_url: "https://github.com/acme/open-ready/pull/600".to_string(),
            state: PrState::Open,
            author: "silent-dev".to_string(),
            is_bot: false,
            is_draft: false,
            created_at: "2026-12-01T10:00:00Z".to_string(),
            updated_at: "2026-12-01T11:00:00Z".to_string(),
            merged_at: None,
            body: "Fixes handshake timeout.".to_string(),
        };

        let merged =
            merge_competing_prs("acme", "open-ready", &issue, vec![], vec![], vec![open_pr]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].number, 600);
        assert_eq!(merged[0].source, "open_pr_title_overlap");
    }
}
