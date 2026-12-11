use std::collections::HashMap;

use crate::github::{GitHubComment, GitHubIssueDetail};
use crate::types::ClaimSignal;

const MAX_EXCERPT_CHARS: usize = 160;

/// Scans issue comments for active, unwithdrawn contributor claims or assignment requests.
#[must_use]
pub fn extract_claim_signals(comments: &[GitHubComment]) -> Vec<ClaimSignal> {
    let mut active_by_author: HashMap<String, ClaimSignal> = HashMap::new();
    let mut author_order: Vec<String> = Vec::new();

    for comment in comments {
        let stripped = strip_quoted_lines(&comment.body);
        if stripped.is_empty() {
            continue;
        }
        let lower = stripped.to_ascii_lowercase();
        let author_key = comment.author.trim().to_ascii_lowercase();

        if comment.is_bot {
            if matches_bot_claim_notice(&lower) {
                record_claim(
                    &mut active_by_author,
                    &mut author_order,
                    &author_key,
                    comment,
                    &stripped,
                );
            }
            continue;
        }

        if matches_unclaim_phrase(&lower) {
            active_by_author.remove(&author_key);
            continue;
        }

        if matches_claim_phrase(&lower) {
            record_claim(
                &mut active_by_author,
                &mut author_order,
                &author_key,
                comment,
                &stripped,
            );
        }
    }

    author_order
        .into_iter()
        .filter_map(|author| active_by_author.remove(&author))
        .collect()
}

/// Detects whether an issue's labels or maintainer/author notes indicate it is still awaiting triage or decision.
#[must_use]
pub fn detect_issue_triage_blocker(
    issue: &GitHubIssueDetail,
    comments: &[GitHubComment],
) -> Option<String> {
    const BLOCKER_LABELS: &[&str] = &[
        "needs triage",
        "needs-triage",
        "to-triage",
        "to triage",
        "triage",
        "awaiting triage",
        "status-new",
        "status: new",
        "needs maintainer decision",
        "needs decision",
        "needs discussion",
        "needs investigation",
        "needs-investigation",
        "needs consensus",
        "needs-consensus",
        "needs confirmation",
        "needs reproduction",
        "needs-repro",
        "need info",
        "needs info",
        "need-info",
        "needs-info",
        "needs more info",
        "more info needed",
        "more-info-needed",
        "waiting for response",
        "awaiting response",
        "keyword: fixedintrunk",
        "fixedintrunk",
        "fixed-in-trunk",
        "fixed in main",
        "already fixed",
        "umbrella",
        "epic",
        "meta",
        "tracking",
        "tracking-issue",
        "tracking issue",
        "on hold",
        "blocked",
        "pending approval",
        "wontfix",
        "duplicate",
        "invalid",
        "question",
        "rfc",
    ];

    let title_lower = issue.title.trim().to_ascii_lowercase();
    if [
        "umbrella:",
        "[umbrella]",
        "umbrella issue",
        "tracking:",
        "[tracking]",
        "meta:",
        "[meta]",
    ]
    .iter()
    .any(|prefix| title_lower.starts_with(prefix))
    {
        return Some(
            "Issue is an umbrella or tracking ticket rather than a standalone PR".to_string(),
        );
    }

    for label in &issue.labels {
        let norm = label.trim().to_ascii_lowercase();
        if BLOCKER_LABELS.iter().any(|blocked| norm == *blocked) {
            return Some(format!("Issue carries gating/triage label `{label}`"));
        }
    }

    let body_lower = strip_quoted_lines(&issue.body).to_ascii_lowercase();
    if let Some(reason) = find_deferral_phrase(&body_lower) {
        return Some(format!("Issue body indicates {reason}"));
    }

    for comment in comments {
        let is_privileged = matches!(
            comment.author_association.as_deref(),
            Some("OWNER" | "MEMBER" | "COLLABORATOR" | "MAINTAINER")
        );
        if !is_privileged && !comment.is_bot {
            continue;
        }
        let lower = strip_quoted_lines(&comment.body).to_ascii_lowercase();
        if let Some(reason) = find_deferral_phrase(&lower) {
            return Some(format!("Comment by @{} indicates {reason}", comment.author));
        }
    }

    None
}

fn record_claim(
    map: &mut HashMap<String, ClaimSignal>,
    order: &mut Vec<String>,
    author_key: &str,
    comment: &GitHubComment,
    cleaned_body: &str,
) {
    if !map.contains_key(author_key) {
        order.push(author_key.to_string());
    }
    map.insert(
        author_key.to_string(),
        ClaimSignal {
            author: comment.author.clone(),
            created_at: comment.created_at.clone(),
            excerpt: truncate_excerpt(cleaned_body, MAX_EXCERPT_CHARS),
            url: comment.html_url.clone(),
        },
    );
}

fn strip_quoted_lines(body: &str) -> String {
    body.lines()
        .filter(|line| !line.trim_start().starts_with('>'))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn truncate_excerpt(text: &str, max_chars: usize) -> String {
    let single_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}

fn matches_bot_claim_notice(lower: &str) -> bool {
    lower.contains("claimed this issue") || lower.contains("bounty claimed by")
}

fn matches_unclaim_phrase(lower: &str) -> bool {
    contains_command(lower, "/unclaim")
        || contains_any(
            lower,
            &[
                "no longer working on this",
                "stopped working on this",
                "not working on this anymore",
                "dropping my claim",
                "releasing this issue",
                "unclaiming this",
                "feel free to take this",
                "anyone else can take this",
            ],
        )
}

fn matches_claim_phrase(lower: &str) -> bool {
    if contains_any(
        lower,
        &[
            "not working on this",
            "won't work on this",
            "cannot work on this",
        ],
    ) {
        return false;
    }

    for cmd in ["/claim", "/attempt", "/take", "/assign"] {
        if contains_command(lower, cmd) && !mentions_negative_command(lower, cmd) {
            return true;
        }
    }

    contains_any(
        lower,
        &[
            "i'll take this",
            "i will take this",
            "i'd like to take this",
            "i would like to take this",
            "can i take this",
            "may i take this",
            "happy to take this",
            "happy to work on this",
            "interested in working on this",
            "would love to work on this",
            "i'm working on this",
            "i am working on this",
            "working on this",
            "currently working on a fix",
            "i'm working on a fix",
            "i am working on a fix",
            "working on a pr",
            "opening a pr soon",
            "pr incoming",
            "i'd like to work on this",
            "i would like to work on this",
            "can i work on this",
            "may i work on this",
            "like to work on this",
            "want to work on this",
            "mind if i work on this",
            "please assign me",
            "please assign this",
            "assign this to me",
            "assign it to me",
            "assign me to this",
            "assign me this",
            "can you assign this",
            "can you assign it",
            "can you assign me",
            "could you assign me",
            "could someone assign",
            "can someone assign",
            "claiming this",
            "claim this issue",
        ],
    )
}

fn contains_command(lower: &str, cmd: &str) -> bool {
    let mut start = 0;
    while let Some(idx) = lower[start..].find(cmd) {
        let abs = start + idx;
        let before_ok = abs == 0
            || lower[..abs]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || matches!(c, '`' | '(' | ':' | '-'));
        let after = abs + cmd.len();
        let after_ok = after == lower.len()
            || lower[after..].chars().next().is_some_and(|c| {
                c.is_whitespace() || matches!(c, '`' | ',' | '.' | '!' | ':' | ')')
            });

        if before_ok && after_ok {
            return true;
        }
        start = abs + cmd.len();
    }
    false
}

fn mentions_negative_command(lower: &str, cmd: &str) -> bool {
    lower.contains(&format!("don't use {cmd}"))
        || lower.contains(&format!("do not use {cmd}"))
        || lower.contains(&format!("avoid {cmd}"))
}

fn find_deferral_phrase(lower: &str) -> Option<&'static str> {
    let phrases = [
        (
            "needs maintainer approval",
            "maintainer approval is required first",
        ),
        (
            "waiting for maintainer decision",
            "awaiting maintainer decision",
        ),
        (
            "awaiting maintainer decision",
            "awaiting maintainer decision",
        ),
        (
            "awaiting maintainer response",
            "awaiting maintainer response",
        ),
        (
            "awaiting confirmation from maintainers",
            "awaiting maintainer confirmation",
        ),
        ("not ready for a pr", "issue is not ready for a PR yet"),
        (
            "hold off on opening a pr",
            "maintainers asked to hold off on PRs",
        ),
        ("hold off on a pr", "maintainers asked to hold off on PRs"),
        ("waiting on reporter", "awaiting reporter confirmation"),
        ("waiting for reporter", "awaiting reporter confirmation"),
        ("waiting for author", "awaiting reporter confirmation"),
        (
            "needs more information",
            "awaiting additional reproduction info",
        ),
        (
            "is this still needed",
            "maintainer asked whether this is still needed",
        ),
    ];
    for (needle, reason) in phrases {
        if lower.contains(needle) {
            return Some(reason);
        }
    }
    None
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::IssueState;

    fn comment(author: &str, body: &str) -> GitHubComment {
        GitHubComment {
            author: author.to_string(),
            author_association: Some("NONE".to_string()),
            is_bot: false,
            created_at: "2026-12-01T10:00:00Z".to_string(),
            body: body.to_string(),
            html_url: "https://github.com/acme/repo/issues/1#issuecomment-1".to_string(),
        }
    }

    #[test]
    fn handles_active_and_withdrawn_claims_without_quoted_false_positives() {
        let quoted_only = vec![comment(
            "doc-bot",
            "> Please type /claim in your own message",
        )];
        assert!(extract_claim_signals(&quoted_only).is_empty());

        let claimed_then_dropped = vec![
            comment("alice", "I'd like to work on this, /claim"),
            comment("alice", "/unclaim - no longer working on this"),
        ];
        assert!(extract_claim_signals(&claimed_then_dropped).is_empty());

        let active_claim = vec![
            comment("alice", "I'd like to work on this"),
            comment("alice", "no longer working on this"),
            comment("bob", "I am working on a fix and opening a PR soon"),
        ];
        let signals = extract_claim_signals(&active_claim);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].author, "bob");
    }

    #[test]
    fn detects_triage_blocker_labels_and_maintainer_deferrals() {
        let mut issue = GitHubIssueDetail {
            repo: "acme/repo".to_string(),
            number: 1,
            title: "Feature idea".to_string(),
            html_url: "https://github.com/acme/repo/issues/1".to_string(),
            state: IssueState::Open,
            author: "reporter".to_string(),
            assignees: vec![],
            labels: vec!["enhancement".to_string(), "needs decision".to_string()],
            body: "Proposed API tweak".to_string(),
            created_at: "2026-12-01T00:00:00Z".to_string(),
            updated_at: "2026-12-01T00:00:00Z".to_string(),
            comments_count: 0,
        };
        assert!(detect_issue_triage_blocker(&issue, &[]).is_some());

        issue.labels = vec!["bug".to_string()];
        assert!(detect_issue_triage_blocker(&issue, &[]).is_none());

        let maintainer_comment = GitHubComment {
            author: "core".to_string(),
            author_association: Some("MEMBER".to_string()),
            is_bot: false,
            created_at: "2026-12-01T12:00:00Z".to_string(),
            body: "Please hold off on opening a PR until architecture lands.".to_string(),
            html_url: "https://github.com/acme/repo/issues/1#issuecomment-2".to_string(),
        };
        assert!(detect_issue_triage_blocker(&issue, &[maintainer_comment]).is_some());

        for label in [
            "to-triage",
            "status-new",
            "need info",
            "keyword: FixedInTrunk",
        ] {
            issue.labels = vec![label.to_string()];
            assert!(
                detect_issue_triage_blocker(&issue, &[]).is_some(),
                "expected triage blocker for label `{label}`"
            );
        }

        issue.labels = vec!["bug".to_string()];
        issue.title = "Umbrella: Relational database connection issues".to_string();
        assert!(detect_issue_triage_blocker(&issue, &[]).is_some());

        let assign_request = vec![comment(
            "benjaAguilar",
            "Hello! I'd be happy to work on this issue. If someone could assign it to me, that would be great.",
        )];
        assert_eq!(extract_claim_signals(&assign_request).len(), 1);
    }
}
