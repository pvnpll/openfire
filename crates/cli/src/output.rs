use std::path::Path;

use openfire_core::{
    DiscoveryReport, GitHubIssueDetail, PreCheckResult, PreCheckVerdict, PullRequestStatusItem,
    RadarSnapshot, WatchtowerCategory,
};

/// Formats discovery results for terminal inspection.
#[must_use]
pub fn format_scan_text(report: &DiscoveryReport, show_filtered: bool) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "OpenFire Scan — {} inspected | {} ready | {} filtered\n",
        report.scanned_count,
        report.ready_issues.len(),
        report.filtered_out.len()
    ));

    if report.ready_issues.is_empty() {
        out.push_str("\nNo READY issues passed Rule-4 pre-checks.\n");
    } else {
        out.push_str("\nREADY ISSUES:\n");
        for issue in &report.ready_issues {
            let watch_tag = if issue.in_watchlist {
                " [watchlist]"
            } else {
                ""
            };
            let median = issue
                .velocity
                .median_merge_hours
                .map_or_else(|| "n/a".to_string(), |h| format!("{h:.1}h"));
            out.push_str(&format!(
                "  [{:>3}/100] {}#{} ({}){} — {}\n",
                issue.score.total,
                issue.repo,
                issue.number,
                issue.stack.as_str(),
                watch_tag,
                issue.title
            ));
            out.push_str(&format!(
                "           URL: {} | Median merge: {} ({} merged) | V{} A{} H{} F{}\n",
                issue.url,
                median,
                issue.velocity.recent_external_merged_count,
                issue.score.velocity,
                issue.score.actionability,
                issue.score.repo_health,
                issue.score.stack_fit
            ));
            out.push_str(&format!("           Repro: {}\n", issue.repro_summary));
        }
    }

    if show_filtered && !report.filtered_out.is_empty() {
        out.push_str("\nFILTERED OUT (AUDIT):\n");
        for item in &report.filtered_out {
            let reason = item
                .pre_check
                .reasons
                .first()
                .map_or("filtered by policy", String::as_str);
            out.push_str(&format!(
                "  [{}] {}#{} — {} ({})\n",
                verdict_label(item.pre_check.verdict),
                item.repo,
                item.number,
                item.title,
                reason
            ));
        }
    }

    if !report.warnings.is_empty() {
        out.push_str("\nWARNINGS:\n");
        for warning in &report.warnings {
            out.push_str(&format!("  [{}] {}\n", warning.scope, warning.message));
        }
    }

    out
}

/// Formats a single Rule-4 issue audit for terminal inspection.
#[must_use]
pub fn format_check_text(issue: &GitHubIssueDetail, check: &PreCheckResult) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "[{}] {}#{} — {}\n",
        verdict_label(check.verdict),
        issue.repo,
        issue.number,
        issue.title
    ));
    out.push_str(&format!("URL: {}\n", issue.html_url));
    out.push_str(&format!(
        "Repo PR Policy: {} | Stars: {} | Archived: {}\n",
        check.policy.pull_request_creation_policy, check.policy.stars, check.policy.archived
    ));

    if !check.reasons.is_empty() {
        out.push_str("Reasons:\n");
        for reason in &check.reasons {
            out.push_str(&format!("  - {reason}\n"));
        }
    }

    if !check.claim_signals.is_empty() {
        out.push_str("Claim Signals:\n");
        for claim in &check.claim_signals {
            out.push_str(&format!(
                "  - @{} ({}): \"{}\" [{}]\n",
                claim.author, claim.created_at, claim.excerpt, claim.url
            ));
        }
    }

    if !check.competing_prs.is_empty() {
        out.push_str("Competing PRs:\n");
        for pr in &check.competing_prs {
            out.push_str(&format!(
                "  - PR #{} by @{} ({:?}, {}): {}\n",
                pr.number, pr.author, pr.state, pr.source, pr.url
            ));
        }
    }

    out
}

/// Formats PR Watchtower results cleanly into actionable vs waiting buckets.
#[must_use]
pub fn format_prs_text(author: &str, items: &[PullRequestStatusItem]) -> String {
    let mut out = String::new();
    let needs_action = items
        .iter()
        .filter(|p| p.category == WatchtowerCategory::NeedsAction)
        .count();
    let ready_to_merge = items
        .iter()
        .filter(|p| p.category == WatchtowerCategory::ReadyToMerge)
        .count();
    let waiting = items
        .iter()
        .filter(|p| p.category == WatchtowerCategory::Waiting)
        .count();

    out.push_str(&format!(
        "PR Watchtower (@{author}) — {} total | {} Needs Action | {} Ready to Merge | {} Waiting\n",
        items.len(),
        needs_action,
        ready_to_merge,
        waiting
    ));

    if items.is_empty() {
        out.push_str("\nNo open pull requests found.\n");
        return out;
    }

    for item in items {
        let tag = match item.category {
            WatchtowerCategory::NeedsAction => "NEEDS ACTION",
            WatchtowerCategory::ReadyToMerge => "READY TO MERGE",
            WatchtowerCategory::Waiting => "WAITING",
        };
        out.push_str(&format!(
            "\n  [{tag}] {}#{} — {}\n",
            item.repo, item.number, item.title
        ));
        out.push_str(&format!("           URL: {}\n", item.url));
        for reason in &item.action_reasons {
            out.push_str(&format!("           - {reason}\n"));
        }
    }

    out
}

/// Formats confirmation summary after writing `snapshot.json`.
#[must_use]
pub fn format_snapshot_summary_text(out_path: &Path, snapshot: &RadarSnapshot) -> String {
    format!(
        "Wrote OpenFire snapshot to {}\nSummary: {} ready | {} filtered | {} open PRs ({} needs action) | {} merged exports\n",
        out_path.display(),
        snapshot.summary.ready_count,
        snapshot.summary.filtered_count,
        snapshot.summary.open_prs_count,
        snapshot.summary.needs_action_prs_count,
        snapshot.summary.merged_export_count
    )
}

const fn verdict_label(verdict: PreCheckVerdict) -> &'static str {
    match verdict {
        PreCheckVerdict::Ready => "READY",
        PreCheckVerdict::Gated => "GATED",
        PreCheckVerdict::Claimed => "CLAIMED",
        PreCheckVerdict::HasPr => "HAS_PR",
        PreCheckVerdict::Blocked => "BLOCKED",
    }
}
