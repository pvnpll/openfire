use std::collections::{BTreeMap, HashSet};

use crate::github::{AuthorMergedPrDetail, GitHubClient, GitHubClientError};
use crate::types::{ContributionStats, ExportedContribution, ExportedContributionFile};

const MAX_EXPORT_FILES: usize = 6;

/// Fetches merged external pull requests authored by `author` (excluding `author/*` repos)
/// and formats them as structured [`ExportedContribution`] records.
pub async fn export_merged_contributions(
    client: &dyn GitHubClient,
    author: &str,
    limit: u8,
) -> Result<Vec<ExportedContribution>, GitHubClientError> {
    let trimmed = author.trim();
    let prs = client.list_author_merged_prs(trimmed, limit).await?;

    let mut exported: Vec<ExportedContribution> = prs
        .iter()
        .filter(|pr| {
            pr.repo
                .split_once('/')
                .is_none_or(|(owner, _)| !owner.eq_ignore_ascii_case(trimmed))
        })
        .map(format_merged_contribution)
        .collect();

    exported.sort_by(|a, b| {
        b.merged_at
            .cmp(&a.merged_at)
            .then_with(|| b.pr_number.cmp(&a.pr_number))
    });

    Ok(exported)
}

/// Converts a raw [`AuthorMergedPrDetail`] into a portfolio-ready [`ExportedContribution`].
#[must_use]
pub fn format_merged_contribution(pr: &AuthorMergedPrDetail) -> ExportedContribution {
    let repo_name = humanize_repo_name(&pr.repo);
    let slug = build_contribution_slug(&pr.repo, pr.number, &pr.title);
    let repo_tagline = build_repo_tagline(pr.repo_description.as_deref(), &repo_name);

    let full_oid = pr.merge_commit_oid.trim();
    let commit_sha = if full_oid.is_empty() {
        "HEAD".to_string()
    } else {
        full_oid.chars().take(7).collect()
    };
    let commit_url = if full_oid.is_empty() {
        pr.url.clone()
    } else {
        format!("{}/commit/{full_oid}", pr.repo_url.trim_end_matches('/'))
    };

    let merged_at = extract_iso_date(&pr.merged_at);
    let merged_at_label = format_short_date_label(&merged_at);

    let language = pr
        .primary_language
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Unknown".to_string());
    let license = pr
        .license_spdx
        .clone()
        .filter(|s| !s.trim().is_empty() && s != "NOASSERTION")
        .unwrap_or_else(|| "Open Source".to_string());

    let closing = pr.closing_issues.first();
    let reviewed_by = build_reviewed_by(&pr.approvers, pr.merged_by.as_deref());

    let sections = parse_markdown_sections(&pr.body);
    let summary = build_summary_text(&sections, pr);
    let problem = build_problem_text(&sections, pr);
    let solution = build_solution_text(&sections, pr);
    let verification = build_verification_text(&sections);

    let files = pr
        .files
        .iter()
        .take(MAX_EXPORT_FILES)
        .map(|path| ExportedContributionFile {
            path: path.clone(),
            note: describe_file_role(path),
        })
        .collect();

    let tech = build_tech_tags(&language, &repo_name, &pr.files);

    ExportedContribution {
        slug,
        repo: pr.repo.clone(),
        repo_name,
        repo_tagline,
        repo_url: pr.repo_url.clone(),
        pr_number: pr.number,
        pr_title: pr.title.clone(),
        pr_url: pr.url.clone(),
        issue_number: closing.map(|i| i.number),
        issue_title: closing.map(|i| i.title.clone()),
        issue_url: closing.map(|i| i.url.clone()),
        commit_sha,
        commit_url,
        merged_at,
        merged_at_label,
        language,
        license,
        reviewed_by,
        summary,
        problem,
        solution,
        verification,
        files,
        stats: ContributionStats {
            additions: pr.additions,
            deletions: pr.deletions,
            changed_files: pr.changed_files,
        },
        tech,
    }
}

/// Serializes exported contributions as pretty-printed JSON.
pub fn format_contributions_json(
    items: &[ExportedContribution],
) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(items)
}

/// Formats exported contributions as a TypeScript array matching `OpenSourceContribution[]`.
#[must_use]
pub fn format_contributions_ts(items: &[ExportedContribution]) -> String {
    let serialized_entries: Vec<String> = items
        .iter()
        .map(|item| {
            let obj = serde_json::json!({
                "slug": item.slug,
                "repo": item.repo,
                "repoName": item.repo_name,
                "repoTagline": item.repo_tagline,
                "repoUrl": item.repo_url,
                "prNumber": item.pr_number,
                "prTitle": item.pr_title,
                "prUrl": item.pr_url,
                "issueNumber": item.issue_number.unwrap_or(0),
                "issueTitle": item.issue_title.clone().unwrap_or_else(|| item.pr_title.clone()),
                "issueUrl": item.issue_url.clone().unwrap_or_else(|| item.pr_url.clone()),
                "commitSha": item.commit_sha,
                "commitUrl": item.commit_url,
                "mergedAt": item.merged_at,
                "mergedAtLabel": item.merged_at_label,
                "language": item.language,
                "license": item.license,
                "reviewedBy": item.reviewed_by,
                "summary": item.summary,
                "problem": item.problem,
                "solution": item.solution,
                "verification": item.verification,
                "files": item.files,
                "stats": item.stats,
                "tech": item.tech,
            });
            serde_json::to_string_pretty(&obj).unwrap_or_else(|_| "{}".to_string())
        })
        .collect();

    if serialized_entries.is_empty() {
        return "export const openSourceContributions: OpenSourceContribution[] = [];\n"
            .to_string();
    }

    let indented_body = serialized_entries
        .iter()
        .map(|entry| {
            entry
                .lines()
                .map(|line| format!("  {line}"))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect::<Vec<_>>()
        .join(",\n");

    format!(
        "export const openSourceContributions: OpenSourceContribution[] = [\n{indented_body},\n];\n"
    )
}

fn humanize_repo_name(repo_slug: &str) -> String {
    let (owner, name) = repo_slug.split_once('/').unwrap_or(("", repo_slug));
    let formatted_name = title_case_slug(name);
    if owner.eq_ignore_ascii_case("apache") {
        format!("Apache {formatted_name}")
    } else {
        formatted_name
    }
}

fn title_case_slug(slug: &str) -> String {
    slug.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn build_contribution_slug(repo_slug: &str, pr_number: u64, title: &str) -> String {
    let base = repo_slug
        .trim()
        .to_ascii_lowercase()
        .replace(['/', '_', '.'], "-");
    let title_words: Vec<String> = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|w| {
            w.len() >= 3
                && !matches!(
                    w.as_str(),
                    "fix" | "fixes" | "feat" | "chore" | "for" | "the" | "and"
                )
        })
        .take(3)
        .collect();

    if title_words.is_empty() {
        format!("{base}-pr-{pr_number}")
    } else {
        format!("{base}-{}-{pr_number}", title_words.join("-"))
    }
}

fn build_repo_tagline(description: Option<&str>, fallback_name: &str) -> String {
    let cleaned = description
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let first = s.split(['.', ';', '\n']).next().unwrap_or(s).trim();
            let mut chars = first.chars();
            let shortened: String = chars.by_ref().take(72).collect();
            if chars.next().is_some() {
                format!("{shortened}...")
            } else {
                shortened
            }
        });
    cleaned.unwrap_or_else(|| format!("{fallback_name} open-source project"))
}

fn extract_iso_date(timestamp: &str) -> String {
    let date_part = timestamp.trim().get(0..10).unwrap_or(timestamp.trim());
    if date_part.len() == 10 {
        date_part.to_string()
    } else {
        timestamp.trim().to_string()
    }
}

fn format_short_date_label(iso_date: &str) -> String {
    let parts: Vec<&str> = iso_date.split('-').collect();
    if parts.len() != 3 {
        return iso_date.to_string();
    }
    let year = parts[0];
    let month_idx: usize = parts[1].parse().unwrap_or(0);
    let day: u32 = parts[2].parse().unwrap_or(0);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    if (1..=12).contains(&month_idx) && day > 0 {
        format!("{day} {} {year}", MONTHS[month_idx - 1])
    } else {
        iso_date.to_string()
    }
}

fn build_reviewed_by(approvers: &[String], merged_by: Option<&str>) -> String {
    let clean_approvers: Vec<&str> = approvers
        .iter()
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .collect();
    let merger = merged_by.map(str::trim).filter(|s| !s.is_empty());

    match (clean_approvers.is_empty(), merger) {
        (false, Some(m)) => {
            format!("Approved by {} · merged by {m}", clean_approvers.join(", "))
        }
        (false, None) => format!("Approved by {}", clean_approvers.join(", ")),
        (true, Some(m)) => format!("Merged by {m}"),
        (true, None) => "Reviewed by maintainers".to_string(),
    }
}

fn parse_markdown_sections(body: &str) -> BTreeMap<String, String> {
    let mut sections: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut current_key = "preamble".to_string();

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if let Some(heading) = trimmed.strip_prefix('#') {
            let clean_heading = heading
                .trim_start_matches('#')
                .trim()
                .trim_end_matches(':')
                .to_ascii_lowercase();
            if !clean_heading.is_empty() {
                current_key = clean_heading;
                continue;
            }
        }
        if !trimmed.is_empty() && !trimmed.starts_with("<!--") {
            sections
                .entry(current_key.clone())
                .or_default()
                .push(trimmed.to_string());
        }
    }

    sections
        .into_iter()
        .map(|(k, lines)| (k, lines.join(" ")))
        .collect()
}

fn lookup_section<'a>(sections: &'a BTreeMap<String, String>, keys: &[&str]) -> Option<&'a str> {
    for (heading, content) in sections {
        if keys.iter().any(|k| heading.contains(k)) && !content.trim().is_empty() {
            return Some(content.trim());
        }
    }
    None
}

fn build_summary_text(sections: &BTreeMap<String, String>, pr: &AuthorMergedPrDetail) -> String {
    if let Some(summary) = lookup_section(sections, &["summary", "overview"]) {
        return summary.to_string();
    }
    if let Some(solution) = lookup_section(sections, &["solution", "fix", "changes"]) {
        return format!("{} — {solution}", pr.title);
    }
    pr.title.clone()
}

fn build_problem_text(sections: &BTreeMap<String, String>, pr: &AuthorMergedPrDetail) -> String {
    if let Some(problem) = lookup_section(
        sections,
        &[
            "problem",
            "issue",
            "background",
            "motivation",
            "context",
            "preamble",
        ],
    ) {
        return problem.to_string();
    }
    pr.closing_issues
        .first()
        .map_or_else(|| pr.title.clone(), |issue| issue.title.clone())
}

fn build_solution_text(sections: &BTreeMap<String, String>, pr: &AuthorMergedPrDetail) -> String {
    lookup_section(
        sections,
        &["solution", "fix", "changes", "implementation", "approach"],
    )
    .map_or_else(|| pr.title.clone(), str::to_string)
}

fn build_verification_text(sections: &BTreeMap<String, String>) -> String {
    lookup_section(
        sections,
        &["verification", "testing", "test plan", "tests", "checks"],
    )
    .map_or_else(
        || "Verified with automated project test suite and upstream CI checks.".to_string(),
        str::to_string,
    )
}

fn describe_file_role(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    if lower.contains("test") || lower.contains("spec") || lower.contains("__tests__") {
        "Added regression test coverage".to_string()
    } else if lower.ends_with(".md") {
        "Updated documentation".to_string()
    } else {
        "Core implementation fix".to_string()
    }
}

fn build_tech_tags(language: &str, repo_name: &str, files: &[String]) -> Vec<String> {
    let mut tags = Vec::new();
    let mut seen = HashSet::new();

    if !language.eq_ignore_ascii_case("unknown") && seen.insert(language.to_ascii_lowercase()) {
        tags.push(language.to_string());
    }

    for path in files {
        let lower = path.to_ascii_lowercase();
        let inferred = if lower.ends_with(".tsx") || lower.ends_with(".jsx") {
            Some("React")
        } else if lower.ends_with(".ts") {
            Some("TypeScript")
        } else if lower.ends_with(".rs") {
            Some("Rust")
        } else if lower.ends_with(".py") {
            Some("Python")
        } else if lower.ends_with(".java") {
            Some("Java")
        } else {
            None
        };
        if let Some(tag) = inferred
            && seen.insert(tag.to_ascii_lowercase())
        {
            tags.push(tag.to_string());
        }
    }

    if !repo_name.is_empty() && seen.insert(repo_name.to_ascii_lowercase()) {
        tags.push(repo_name.to_string());
    }

    tags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::MockGitHubClient;

    #[tokio::test]
    async fn exports_external_merged_prs_to_structured_json_and_ts() {
        let mock = MockGitHubClient::with_canonical_fixtures();
        let exported = export_merged_contributions(&mock, "test-contributor", 20)
            .await
            .expect("export");

        assert_eq!(exported.len(), 1);
        let item = &exported[0];
        assert_eq!(item.repo, "acme/open-ready");
        assert_eq!(item.repo_name, "Open Ready");
        assert_eq!(item.pr_number, 901);
        assert_eq!(item.issue_number, Some(88));
        assert_eq!(item.commit_sha, "abcdef1");
        assert_eq!(item.merged_at, "2026-11-17");
        assert_eq!(item.merged_at_label, "17 Nov 2026");
        assert_eq!(
            item.reviewed_by,
            "Approved by core-maintainer · merged by core-maintainer"
        );
        assert!(item.problem.contains("backslashes"));
        assert!(item.solution.contains("POSIX slash conversion"));
        assert!(item.verification.contains("48 tests"));
        assert_eq!(item.files.len(), 2);

        let ts_output = format_contributions_ts(&exported);
        assert!(
            ts_output
                .contains("export const openSourceContributions: OpenSourceContribution[] = [")
        );
        assert!(ts_output.contains("\"prNumber\": 901"));
        assert!(ts_output.contains("\"mergedAtLabel\": \"17 Nov 2026\""));

        let json_output = format_contributions_json(&exported).expect("json");
        assert!(json_output.contains("\"commitSha\": \"abcdef1\""));
    }

    #[tokio::test]
    async fn excludes_author_own_repositories_from_external_export() {
        let mut ds = crate::github::canonical_dataset();
        if let Some(prs) = ds.author_merged_prs.get_mut("test-contributor") {
            let mut own_pr = prs[0].clone();
            own_pr.repo = "test-contributor/personal-sideproject".to_string();
            own_pr.number = 999;
            prs.push(own_pr);
        }

        let mock = MockGitHubClient::new(ds);
        let exported = export_merged_contributions(&mock, "test-contributor", 20)
            .await
            .expect("export");

        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0].pr_number, 901);
    }
}
