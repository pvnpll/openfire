use serde::{Deserialize, Serialize};

/// Supported stack discovery categories in OpenFire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StackKey {
    Java,
    Typescript,
    Python,
    Watchlist,
}

impl StackKey {
    /// Parses a CLI or query stack key string.
    #[must_use]
    pub fn from_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "java" => Some(Self::Java),
            "typescript" | "ts" => Some(Self::Typescript),
            "python" | "py" => Some(Self::Python),
            "watchlist" => Some(Self::Watchlist),
            _ => None,
        }
    }

    /// Returns the lowercase wire representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Java => "java",
            Self::Typescript => "typescript",
            Self::Python => "python",
            Self::Watchlist => "watchlist",
        }
    }
}

/// Final Rule-4 eligibility classification for a candidate issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreCheckVerdict {
    Ready,
    Gated,
    Claimed,
    HasPr,
    Blocked,
}

/// Repository or issue policy gate signal uncovered during pre-check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyGateType {
    CollaboratorsOnly,
    ArchivedOrDisabled,
    AiContributionRestricted,
    AiDisclosureNotice,
    RequiresApprovedLabel,
    RequiresOpenForPrLabel,
    RequiresClaimCommand,
    RequiresPriorAssignment,
    NeedsMaintainerDecision,
    ClaNotice,
}

/// Detailed gate or advisory signal extracted from repo settings, docs, or closed PRs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyGateSignal {
    pub gate_type: PolicyGateType,
    pub blocking: bool,
    pub detail: String,
    pub source: String,
}

/// Repository-level external contribution audit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoPolicyAudit {
    pub repo: String,
    pub url: String,
    pub stars: u64,
    pub primary_language: Option<String>,
    pub license: Option<String>,
    pub archived: bool,
    pub disabled: bool,
    pub pull_request_creation_policy: String,
    pub gates: Vec<PolicyGateSignal>,
    pub notes: Vec<String>,
}

/// Potential claim comment found in an issue thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimSignal {
    pub author: String,
    pub created_at: String,
    pub excerpt: String,
    pub url: String,
}

/// Pull request state matching GitHub API status strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PrState {
    Open,
    Closed,
    Merged,
}

/// Linked or unlinked PR referencing a candidate issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompetingPr {
    pub number: u64,
    pub title: String,
    pub state: PrState,
    pub author: String,
    pub url: String,
    pub source: String,
}

/// Complete Rule-4 pre-check result for a single issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreCheckResult {
    pub verdict: PreCheckVerdict,
    pub reasons: Vec<String>,
    pub policy: RepoPolicyAudit,
    pub claim_signals: Vec<ClaimSignal>,
    pub competing_prs: Vec<CompetingPr>,
    pub inspected_at: String,
}

/// Weighted score breakdown (0–100 scale) for ranking ready issues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreBreakdown {
    pub velocity: u8,
    pub actionability: u8,
    pub repo_health: u8,
    pub stack_fit: u8,
    pub total: u8,
}

/// Recent upstream maintainer responsiveness metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoVelocityMetrics {
    pub recent_external_merged_count: u32,
    pub recent_sample_size: u32,
    pub median_merge_hours: Option<f64>,
}

/// Issue state on GitHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IssueState {
    Open,
    Closed,
}

/// Scored and pre-checked candidate issue shown in Radar or Filtered Audit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateIssue {
    pub id: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: IssueState,
    pub created_at: String,
    pub updated_at: String,
    pub labels: Vec<String>,
    pub comments_count: u32,
    pub stack: StackKey,
    pub in_watchlist: bool,
    pub repro_summary: String,
    pub pre_check: PreCheckResult,
    pub velocity: RepoVelocityMetrics,
    pub score: ScoreBreakdown,
}

/// Static search query preset for a language stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackProfile {
    pub key: StackKey,
    pub label: &'static str,
    pub languages: &'static [&'static str],
    pub query_labels: &'static [&'static str],
    pub min_created_days_ago: u32,
}

/// Runtime scan configuration resolved from CLI args + env.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadarConfig {
    pub github_user: Option<String>,
    pub stacks: Vec<StackKey>,
    pub watchlist: Vec<String>,
    pub max_issues_per_stack: usize,
}

/// PR Watchtower actionability classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchtowerCategory {
    NeedsAction,
    ReadyToMerge,
    Waiting,
}

/// Normalized CI check or workflow run summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckRunSummary {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub url: Option<String>,
}

/// GitHub PR mergeability status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MergeableState {
    Mergeable,
    Conflicting,
    Unknown,
}

/// Tracked open PR item in the Watchtower view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestStatusItem {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub is_draft: bool,
    pub updated_at: String,
    pub head_ref_oid: String,
    pub mergeable: MergeableState,
    pub merge_state_status: String,
    pub review_decision: Option<String>,
    pub category: WatchtowerCategory,
    pub action_reasons: Vec<String>,
    pub unresolved_threads: u32,
    pub failing_checks: Vec<CheckRunSummary>,
    pub action_required_workflows: Vec<CheckRunSummary>,
    pub passing_checks_count: u32,
}

/// File summary within a merged contribution export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedContributionFile {
    pub path: String,
    pub note: String,
}

/// Diff stats for a merged contribution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContributionStats {
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
}

/// Portfolio-ready merged external contribution schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedContribution {
    pub slug: String,
    pub repo: String,
    pub repo_name: String,
    pub repo_tagline: String,
    pub repo_url: String,
    pub pr_number: u64,
    pub pr_title: String,
    pub pr_url: String,
    pub issue_number: Option<u64>,
    pub issue_title: Option<String>,
    pub issue_url: Option<String>,
    pub commit_sha: String,
    pub commit_url: String,
    pub merged_at: String,
    pub merged_at_label: String,
    pub language: String,
    pub license: String,
    pub reviewed_by: String,
    pub summary: String,
    pub problem: String,
    pub solution: String,
    pub verification: String,
    pub files: Vec<ExportedContributionFile>,
    pub stats: ContributionStats,
    pub tech: Vec<String>,
}

/// High-level summary metrics serialized inside RadarSnapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadarSummary {
    pub ready_count: usize,
    pub filtered_count: usize,
    pub open_prs_count: usize,
    pub needs_action_prs_count: usize,
    pub merged_export_count: usize,
}

/// Complete JSON snapshot consumed by the Next.js frontend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadarSnapshot {
    pub schema_version: u8,
    pub generated_at: String,
    pub author: Option<String>,
    pub watchlist: Vec<String>,
    pub summary: RadarSummary,
    pub ready_issues: Vec<CandidateIssue>,
    pub filtered_out: Vec<CandidateIssue>,
    pub watchtower: Vec<PullRequestStatusItem>,
    pub merged_exports: Vec<ExportedContribution>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_key_from_slug_parses_aliases() {
        assert_eq!(StackKey::from_slug("java"), Some(StackKey::Java));
        assert_eq!(StackKey::from_slug("TS"), Some(StackKey::Typescript));
        assert_eq!(StackKey::from_slug("py"), Some(StackKey::Python));
        assert_eq!(StackKey::from_slug("watchlist"), Some(StackKey::Watchlist));
        assert_eq!(StackKey::from_slug("unknown"), None);
    }

    #[test]
    fn snapshot_serializes_with_camel_case_fields() {
        let snapshot = RadarSnapshot {
            schema_version: 1,
            generated_at: "2026-12-02T14:30:00Z".to_string(),
            author: Some("contributor".to_string()),
            watchlist: vec!["apache/hop".to_string()],
            summary: RadarSummary {
                ready_count: 0,
                filtered_count: 0,
                open_prs_count: 0,
                needs_action_prs_count: 0,
                merged_export_count: 0,
            },
            ready_issues: Vec::new(),
            filtered_out: Vec::new(),
            watchtower: Vec::new(),
            merged_exports: Vec::new(),
        };

        let json = serde_json::to_value(&snapshot).expect("serialize snapshot");
        assert_eq!(json["schemaVersion"], 1);
        assert_eq!(json["generatedAt"], "2026-12-02T14:30:00Z");
        assert_eq!(json["summary"]["readyCount"], 0);
        assert!(json.get("readyIssues").is_some());
    }
}
