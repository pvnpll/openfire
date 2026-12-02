use crate::github::{GitHubIssueDetail, GitHubRepoInfo};
use crate::time_util::parse_iso_utc_epoch;
use crate::types::{RepoVelocityMetrics, ScoreBreakdown, StackKey};

const MAX_REPRO_SUMMARY_CHARS: usize = 180;

/// Computes a weighted 0–100 [`ScoreBreakdown`] (`velocity + actionability + repo_health + stack_fit`).
#[must_use]
pub fn score_candidate(
    issue: &GitHubIssueDetail,
    repo_info: &GitHubRepoInfo,
    velocity: &RepoVelocityMetrics,
    stack: StackKey,
    in_watchlist: bool,
    now_epoch_secs: i64,
) -> ScoreBreakdown {
    let vel = score_velocity(velocity);
    let act = score_actionability(issue, now_epoch_secs);
    let health = score_repo_health(repo_info, now_epoch_secs);
    let fit = score_stack_fit(stack, repo_info.language.as_deref(), in_watchlist);

    ScoreBreakdown {
        velocity: vel,
        actionability: act,
        repo_health: health,
        stack_fit: fit,
        total: vel
            .saturating_add(act)
            .saturating_add(health)
            .saturating_add(fit)
            .min(100),
    }
}

/// Extracts a concise single-paragraph reproduction summary from an issue body (or falls back to title).
#[must_use]
pub fn extract_repro_summary(issue: &GitHubIssueDetail) -> String {
    let cleaned_lines: Vec<&str> = issue
        .body
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with('#')
                && !line.starts_with("<!--")
                && !line.starts_with("![")
                && !line.starts_with("<img")
                && !line.starts_with("```")
        })
        .collect();

    if cleaned_lines.is_empty() {
        return truncate_summary(&issue.title, MAX_REPRO_SUMMARY_CHARS);
    }

    let joined = cleaned_lines.join(" ");
    let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        truncate_summary(&issue.title, MAX_REPRO_SUMMARY_CHARS)
    } else {
        truncate_summary(&collapsed, MAX_REPRO_SUMMARY_CHARS)
    }
}

fn score_velocity(velocity: &RepoVelocityMetrics) -> u8 {
    let median_pts = match velocity.median_merge_hours {
        Some(h) if h <= 12.0 => 18_u8,
        Some(h) if h <= 48.0 => 14_u8,
        Some(h) if h <= 120.0 => 9_u8,
        Some(h) if h <= 336.0 => 4_u8,
        _ => 0_u8,
    };

    let count_pts = match velocity.recent_external_merged_count {
        10.. => 12_u8,
        5..=9 => 9_u8,
        2..=4 => 5_u8,
        1 => 2_u8,
        0 => 0_u8,
    };

    (median_pts + count_pts).min(30)
}

fn score_actionability(issue: &GitHubIssueDetail, now_epoch_secs: i64) -> u8 {
    let lower_body = issue.body.to_ascii_lowercase();
    let mut pts = 0_u8;

    if issue.body.trim().len() >= 120 {
        pts += 6;
    } else if issue.body.trim().len() >= 40 {
        pts += 3;
    }

    if [
        "repro",
        "steps to reproduce",
        "expected",
        "actual",
        "stack trace",
    ]
    .iter()
    .any(|kw| lower_body.contains(kw))
    {
        pts += 4;
    }

    if issue.body.contains('`')
        || [".rs", ".ts", ".tsx", ".java", ".py"]
            .iter()
            .any(|ext| lower_body.contains(ext))
    {
        pts += 4;
    }

    let has_entry_label = issue.labels.iter().any(|l| {
        matches!(
            l.trim().to_ascii_lowercase().as_str(),
            "bug" | "good first issue" | "help wanted" | "regression"
        )
    });
    if has_entry_label {
        pts += 4;
    }

    let has_greenlight_label = issue.labels.iter().any(|l| {
        matches!(
            l.trim().to_ascii_lowercase().as_str(),
            "approved" | "open for pull requests" | "open-for-pull-requests"
        )
    });
    if has_greenlight_label {
        pts += 4;
    }

    if issue.comments_count <= 4 {
        pts += 4;
    } else if issue.comments_count <= 8 {
        pts += 2;
    }

    if let Some(updated_epoch) = parse_iso_utc_epoch(&issue.updated_at) {
        let age_days = (now_epoch_secs - updated_epoch).max(0) / 86_400;
        if age_days <= 7 {
            pts += 4;
        } else if age_days <= 21 {
            pts += 2;
        }
    }

    pts.min(30)
}

fn score_repo_health(repo: &GitHubRepoInfo, now_epoch_secs: i64) -> u8 {
    if repo.archived || repo.disabled {
        return 0;
    }

    let star_pts = match repo.stargazers_count {
        5_000.. => 10_u8,
        1_000..=4_999 => 8_u8,
        200..=999 => 5_u8,
        50..=199 => 3_u8,
        _ => 1_u8,
    };

    let license_pts = match repo
        .license_spdx
        .as_deref()
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        Some("MIT" | "APACHE-2.0" | "BSD-3-CLAUSE" | "BSD-2-CLAUSE" | "ISC" | "MPL-2.0") => 4_u8,
        Some(other) if !other.is_empty() && other != "NOASSERTION" => 2_u8,
        _ => 0_u8,
    };

    let push_pts = repo
        .pushed_at
        .as_deref()
        .and_then(parse_iso_utc_epoch)
        .map_or(0_u8, |pushed_epoch| {
            let age_days = (now_epoch_secs - pushed_epoch).max(0) / 86_400;
            if age_days <= 14 {
                6
            } else if age_days <= 45 {
                3
            } else {
                0
            }
        });

    (star_pts + license_pts + push_pts).min(20)
}

fn score_stack_fit(stack: StackKey, repo_lang: Option<&str>, in_watchlist: bool) -> u8 {
    let normalized_lang = repo_lang.map(str::to_ascii_lowercase);
    let base = match stack {
        StackKey::Java => {
            if normalized_lang.as_deref() == Some("java") {
                16
            } else {
                11
            }
        }
        StackKey::Typescript => {
            if matches!(
                normalized_lang.as_deref(),
                Some("typescript" | "javascript")
            ) {
                16
            } else {
                11
            }
        }
        StackKey::Python => {
            if normalized_lang.as_deref() == Some("python") {
                16
            } else {
                11
            }
        }
        StackKey::Watchlist => 14,
    };

    let watchlist_bonus = if in_watchlist { 4_u8 } else { 0_u8 };
    (base + watchlist_bonus).min(20)
}

fn truncate_summary(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::fixtures::canonical_dataset;

    #[test]
    fn scores_high_velocity_watchlist_candidate_higher_than_slow_stale_repo() {
        let ds = canonical_dataset();
        let now = parse_iso_utc_epoch("2026-12-02T12:00:00Z").expect("now");
        let issue = &ds.issues[&("acme/open-ready".to_string(), 101)];
        let repo = &ds.repos["acme/open-ready"];

        let fast_velocity = RepoVelocityMetrics {
            recent_external_merged_count: 8,
            recent_sample_size: 10,
            median_merge_hours: Some(15.0),
        };
        let slow_velocity = RepoVelocityMetrics {
            recent_external_merged_count: 0,
            recent_sample_size: 5,
            median_merge_hours: None,
        };

        let fast_score =
            score_candidate(issue, repo, &fast_velocity, StackKey::Typescript, true, now);
        let slow_score = score_candidate(
            issue,
            repo,
            &slow_velocity,
            StackKey::Typescript,
            false,
            now,
        );

        assert!(fast_score.total > slow_score.total);
        assert!(fast_score.total <= 100);
        assert_eq!(fast_score.stack_fit, 20);
        assert_eq!(slow_score.velocity, 0);
    }

    #[test]
    fn extracts_clean_repro_summary_stripping_markdown_headings() {
        let ds = canonical_dataset();
        let issue = &ds.issues[&("acme/open-ready".to_string(), 101)];
        let summary = extract_repro_summary(issue);
        assert!(!summary.starts_with('#'));
        assert!(summary.contains("acme init --config"));
    }
}
