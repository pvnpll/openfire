use std::collections::HashMap;

use crate::github::models::{
    AuthorMergedPrDetail, AuthorOpenPrDetail, GitHubComment, GitHubIssueDetail, GitHubPrSummary,
    GitHubRepoInfo, GitHubReviewSummary, IssueRef, RepoFilesSnapshot,
};
use crate::types::{CheckRunSummary, CompetingPr, IssueState, MergeableState, PrState};

/// Complete deterministic test dataset covering all OpenFire Rule-4, Watchtower, and Exporter paths.
#[derive(Debug, Clone)]
pub struct CanonicalDataset {
    pub repos: HashMap<String, GitHubRepoInfo>,
    pub files: HashMap<String, RepoFilesSnapshot>,
    pub issues: HashMap<(String, u64), GitHubIssueDetail>,
    pub issue_comments: HashMap<(String, u64), Vec<GitHubComment>>,
    pub linked_prs: HashMap<(String, u64), Vec<CompetingPr>>,
    pub repo_prs: HashMap<String, Vec<GitHubPrSummary>>,
    pub pr_comments: HashMap<(String, u64), Vec<GitHubComment>>,
    pub author_open_prs: HashMap<String, Vec<AuthorOpenPrDetail>>,
    pub author_merged_prs: HashMap<String, Vec<AuthorMergedPrDetail>>,
}

/// Builds the canonical fixture dataset used across `openfire-core` unit and integration tests.
#[must_use]
pub fn canonical_dataset() -> CanonicalDataset {
    let mut repos = HashMap::new();
    let mut files = HashMap::new();
    let mut issues = HashMap::new();
    let mut issue_comments = HashMap::new();
    let mut linked_prs = HashMap::new();
    let mut repo_prs = HashMap::new();
    let mut pr_comments = HashMap::new();

    // 1. acme/open-ready: permissive repo with ready, claimed, unlinked-PR, linked-PR, and gated issues.
    repos.insert(
        "acme/open-ready".to_string(),
        GitHubRepoInfo {
            full_name: "acme/open-ready".to_string(),
            html_url: "https://github.com/acme/open-ready".to_string(),
            description: Some("Fast developer CLI toolkit".to_string()),
            stargazers_count: 14_200,
            language: Some("TypeScript".to_string()),
            license_spdx: Some("MIT".to_string()),
            archived: false,
            disabled: false,
            pushed_at: Some("2026-12-01T15:00:00Z".to_string()),
            pull_request_creation_policy: Some("all".to_string()),
        },
    );
    files.insert(
        "acme/open-ready".to_string(),
        RepoFilesSnapshot {
            contributing_md: Some(
                "# Contributing\nExternal contributors are welcome! Open a PR linked to an issue and run `pnpm test`."
                    .to_string(),
            ),
            pr_template: Some(
                "## Summary\nFixes #<issue>\n## Verification\n- [ ] Added unit tests\n"
                    .to_string(),
            ),
            issue_templates: vec![],
            agent_docs: vec![],
        },
    );

    issues.insert(
        ("acme/open-ready".to_string(), 101),
        GitHubIssueDetail {
            repo: "acme/open-ready".to_string(),
            number: 101,
            title: "CLI crashes with TypeError when config path contains spaces".to_string(),
            html_url: "https://github.com/acme/open-ready/issues/101".to_string(),
            state: IssueState::Open,
            author: "user-a".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string(), "good first issue".to_string()],
            body: "## Steps to Reproduce\n1. Run `acme init --config \"my dir/config.json\"`\n\nExpected: Quotes preserved.\nActual: Throws `TypeError` in `src/cli/config.ts`.".to_string(),
            created_at: "2026-11-28T09:00:00Z".to_string(),
            updated_at: "2026-12-01T08:00:00Z".to_string(),
            comments_count: 1,
        },
    );
    issue_comments.insert(
        ("acme/open-ready".to_string(), 101),
        vec![GitHubComment {
            author: "core-maintainer".to_string(),
            author_association: Some("MEMBER".to_string()),
            is_bot: false,
            created_at: "2026-11-29T10:00:00Z".to_string(),
            body: "Reproduced locally on macOS and Linux. Minimal fix in `resolveConfigPath`."
                .to_string(),
            html_url: "https://github.com/acme/open-ready/issues/101#issuecomment-1".to_string(),
        }],
    );

    issues.insert(
        ("acme/open-ready".to_string(), 102),
        GitHubIssueDetail {
            repo: "acme/open-ready".to_string(),
            number: 102,
            title: "Preserve UTF-8 BOM when writing lockfile".to_string(),
            html_url: "https://github.com/acme/open-ready/issues/102".to_string(),
            state: IssueState::Open,
            author: "user-b".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string()],
            body: "Repro: save lockfile on Windows; BOM gets stripped unexpectedly.".to_string(),
            created_at: "2026-11-27T09:00:00Z".to_string(),
            updated_at: "2026-12-01T09:00:00Z".to_string(),
            comments_count: 1,
        },
    );
    issue_comments.insert(
        ("acme/open-ready".to_string(), 102),
        vec![GitHubComment {
            author: "eager-dev".to_string(),
            author_association: Some("NONE".to_string()),
            is_bot: false,
            created_at: "2026-11-30T11:00:00Z".to_string(),
            body: "/claim - I am working on this right now and will open a PR soon.".to_string(),
            html_url: "https://github.com/acme/open-ready/issues/102#issuecomment-2".to_string(),
        }],
    );

    issues.insert(
        ("acme/open-ready".to_string(), 103),
        GitHubIssueDetail {
            repo: "acme/open-ready".to_string(),
            number: 103,
            title: "Retry transient 502 error in plugin registry client".to_string(),
            html_url: "https://github.com/acme/open-ready/issues/103".to_string(),
            state: IssueState::Open,
            author: "user-c".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string()],
            body: "Registry client aborts immediately on 502 instead of retrying twice."
                .to_string(),
            created_at: "2026-11-26T12:00:00Z".to_string(),
            updated_at: "2026-12-01T12:00:00Z".to_string(),
            comments_count: 0,
        },
    );
    // Notice: NO entry in `linked_prs` for (acme/open-ready, 103), testing fallback PR search discovery!

    issues.insert(
        ("acme/open-ready".to_string(), 104),
        GitHubIssueDetail {
            repo: "acme/open-ready".to_string(),
            number: 104,
            title: "Trim trailing slashes in API base URL".to_string(),
            html_url: "https://github.com/acme/open-ready/issues/104".to_string(),
            state: IssueState::Open,
            author: "user-d".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string()],
            body: "Double slashes cause 404 on strict proxies.".to_string(),
            created_at: "2026-11-25T10:00:00Z".to_string(),
            updated_at: "2026-12-01T10:00:00Z".to_string(),
            comments_count: 0,
        },
    );
    linked_prs.insert(
        ("acme/open-ready".to_string(), 104),
        vec![CompetingPr {
            number: 205,
            title: "fix: normalize trailing slashes in base URL".to_string(),
            state: PrState::Open,
            author: "contributor-x".to_string(),
            url: "https://github.com/acme/open-ready/pull/205".to_string(),
            source: "timeline_cross_reference".to_string(),
        }],
    );

    repo_prs.insert(
        "acme/open-ready".to_string(),
        vec![
            GitHubPrSummary {
                repo: "acme/open-ready".to_string(),
                number: 199,
                title: "fix: add 502 backoff to plugin registry client (#103)".to_string(),
                html_url: "https://github.com/acme/open-ready/pull/199".to_string(),
                state: PrState::Open,
                author: "other-contributor".to_string(),
                is_bot: false,
                is_draft: false,
                created_at: "2026-12-01T10:00:00Z".to_string(),
                updated_at: "2026-12-01T11:30:00Z".to_string(),
                merged_at: None,
                body: "Addresses #103 with exponential retry.".to_string(),
            },
            GitHubPrSummary {
                repo: "acme/open-ready".to_string(),
                number: 180,
                title: "fix: quote filenames in export output".to_string(),
                html_url: "https://github.com/acme/open-ready/pull/180".to_string(),
                state: PrState::Merged,
                author: "external-dev-1".to_string(),
                is_bot: false,
                is_draft: false,
                created_at: "2026-11-29T10:00:00Z".to_string(),
                updated_at: "2026-11-30T04:00:00Z".to_string(),
                merged_at: Some("2026-11-30T04:00:00Z".to_string()),
                body: "Fixes filename escaping.".to_string(),
            },
            GitHubPrSummary {
                repo: "acme/open-ready".to_string(),
                number: 179,
                title: "fix: handle empty proxy header gracefully".to_string(),
                html_url: "https://github.com/acme/open-ready/pull/179".to_string(),
                state: PrState::Merged,
                author: "external-dev-2".to_string(),
                is_bot: false,
                is_draft: false,
                created_at: "2026-11-27T08:00:00Z".to_string(),
                updated_at: "2026-11-27T20:00:00Z".to_string(),
                merged_at: Some("2026-11-27T20:00:00Z".to_string()),
                body: "Fixes empty header crash.".to_string(),
            },
            GitHubPrSummary {
                repo: "acme/open-ready".to_string(),
                number: 175,
                title: "chore(deps): bump vitest".to_string(),
                html_url: "https://github.com/acme/open-ready/pull/175".to_string(),
                state: PrState::Merged,
                author: "dependabot[bot]".to_string(),
                is_bot: true,
                is_draft: false,
                created_at: "2026-11-25T00:00:00Z".to_string(),
                updated_at: "2026-11-25T01:00:00Z".to_string(),
                merged_at: Some("2026-11-25T01:00:00Z".to_string()),
                body: "Bumps vitest.".to_string(),
            },
        ],
    );

    // 2. lockedcorp/collaborators-only: explicitly blocks non-collaborator PRs.
    repos.insert(
        "lockedcorp/collaborators-only".to_string(),
        GitHubRepoInfo {
            full_name: "lockedcorp/collaborators-only".to_string(),
            html_url: "https://github.com/lockedcorp/collaborators-only".to_string(),
            description: Some("Locked down repository".to_string()),
            stargazers_count: 8_900,
            language: Some("Python".to_string()),
            license_spdx: Some("Apache-2.0".to_string()),
            archived: false,
            disabled: false,
            pushed_at: Some("2026-12-01T14:00:00Z".to_string()),
            pull_request_creation_policy: Some("collaborators_only".to_string()),
        },
    );
    files.insert(
        "lockedcorp/collaborators-only".to_string(),
        RepoFilesSnapshot::default(),
    );
    issues.insert(
        ("lockedcorp/collaborators-only".to_string(), 42),
        GitHubIssueDetail {
            repo: "lockedcorp/collaborators-only".to_string(),
            number: 42,
            title: "Support Python 3.13 datetime parsing".to_string(),
            html_url: "https://github.com/lockedcorp/collaborators-only/issues/42".to_string(),
            state: IssueState::Open,
            author: "reporter-1".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string(), "help wanted".to_string()],
            body: "Fails when parsing naive ISO string under Python 3.13.".to_string(),
            created_at: "2026-11-20T09:00:00Z".to_string(),
            updated_at: "2026-12-01T09:00:00Z".to_string(),
            comments_count: 0,
        },
    );

    // 3. strictorg/approved-gatekeeper: requires `approved` label on issues before PRs.
    repos.insert(
        "strictorg/approved-gatekeeper".to_string(),
        GitHubRepoInfo {
            full_name: "strictorg/approved-gatekeeper".to_string(),
            html_url: "https://github.com/strictorg/approved-gatekeeper".to_string(),
            description: Some("Gatekept project needing approved label".to_string()),
            stargazers_count: 19_500,
            language: Some("Java".to_string()),
            license_spdx: Some("MIT".to_string()),
            archived: false,
            disabled: false,
            pushed_at: Some("2026-12-01T18:00:00Z".to_string()),
            pull_request_creation_policy: Some("all".to_string()),
        },
    );
    files.insert(
        "strictorg/approved-gatekeeper".to_string(),
        RepoFilesSnapshot {
            contributing_md: Some(
                "# Contributing\nOnly open pull requests for issues with the `approved` label. Unapproved PRs are closed automatically."
                    .to_string(),
            ),
            pr_template: None,
            issue_templates: vec![],
            agent_docs: vec![],
        },
    );
    issues.insert(
        ("strictorg/approved-gatekeeper".to_string(), 55),
        GitHubIssueDetail {
            repo: "strictorg/approved-gatekeeper".to_string(),
            number: 55,
            title: "NullPointerException in HttpClient header canonicalizer".to_string(),
            html_url: "https://github.com/strictorg/approved-gatekeeper/issues/55".to_string(),
            state: IssueState::Open,
            author: "java-user".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string()],
            body: "Steps to reproduce: send null header map to `HeaderCanonicalizer.normalize`."
                .to_string(),
            created_at: "2026-11-28T10:00:00Z".to_string(),
            updated_at: "2026-12-01T11:00:00Z".to_string(),
            comments_count: 0,
        },
    );
    issues.insert(
        ("strictorg/approved-gatekeeper".to_string(), 56),
        GitHubIssueDetail {
            repo: "strictorg/approved-gatekeeper".to_string(),
            number: 56,
            title: "Escape backslash in CSV cell exporter".to_string(),
            html_url: "https://github.com/strictorg/approved-gatekeeper/issues/56".to_string(),
            state: IssueState::Open,
            author: "java-user-2".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string(), "approved".to_string()],
            body: "Steps to reproduce: export a cell ending with `\\`; output breaks CSV parser."
                .to_string(),
            created_at: "2026-11-29T10:00:00Z".to_string(),
            updated_at: "2026-12-01T11:30:00Z".to_string(),
            comments_count: 0,
        },
    );
    repo_prs.insert(
        "strictorg/approved-gatekeeper".to_string(),
        vec![GitHubPrSummary {
            repo: "strictorg/approved-gatekeeper".to_string(),
            number: 300,
            title: "fix: attempted patch without approved label".to_string(),
            html_url: "https://github.com/strictorg/approved-gatekeeper/pull/300".to_string(),
            state: PrState::Closed,
            author: "random-dev".to_string(),
            is_bot: false,
            is_draft: false,
            created_at: "2026-11-29T08:00:00Z".to_string(),
            updated_at: "2026-11-29T09:00:00Z".to_string(),
            merged_at: None,
            body: "Fixes unapproved issue.".to_string(),
        }],
    );
    pr_comments.insert(
        ("strictorg/approved-gatekeeper".to_string(), 300),
        vec![GitHubComment {
            author: "triage-bot[bot]".to_string(),
            author_association: Some("NONE".to_string()),
            is_bot: true,
            created_at: "2026-11-29T09:00:00Z".to_string(),
            body: "Closing automatically: this issue does not have the `approved` label required before submitting a PR."
                .to_string(),
            html_url: "https://github.com/strictorg/approved-gatekeeper/pull/300#issuecomment-1"
                .to_string(),
        }],
    );

    // 4. calorg/open-pr-gatekeeper: requires `open for pull requests` label or prior assignment.
    repos.insert(
        "calorg/open-pr-gatekeeper".to_string(),
        GitHubRepoInfo {
            full_name: "calorg/open-pr-gatekeeper".to_string(),
            html_url: "https://github.com/calorg/open-pr-gatekeeper".to_string(),
            description: Some("Calendar scheduler enforcing open-for-PR gate".to_string()),
            stargazers_count: 34_000,
            language: Some("TypeScript".to_string()),
            license_spdx: Some("AGPL-3.0".to_string()),
            archived: false,
            disabled: false,
            pushed_at: Some("2026-12-01T16:00:00Z".to_string()),
            pull_request_creation_policy: Some("all".to_string()),
        },
    );
    files.insert(
        "calorg/open-pr-gatekeeper".to_string(),
        RepoFilesSnapshot {
            contributing_md: Some(
                "Before coding, ensure the issue has the `open for pull requests` label and comment to request assignment."
                    .to_string(),
            ),
            pr_template: Some(
                "- [ ] Linked issue has `open for pull requests` label".to_string(),
            ),
            issue_templates: vec![],
            agent_docs: vec![],
        },
    );
    issues.insert(
        ("calorg/open-pr-gatekeeper".to_string(), 77),
        GitHubIssueDetail {
            repo: "calorg/open-pr-gatekeeper".to_string(),
            number: 77,
            title: "Timezone offset rendered incorrectly in DST week view".to_string(),
            html_url: "https://github.com/calorg/open-pr-gatekeeper/issues/77".to_string(),
            state: IssueState::Open,
            author: "cal-user".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string(), "help wanted".to_string()],
            body: "Repro: switch to America/New_York during November DST transition.".to_string(),
            created_at: "2026-11-28T14:00:00Z".to_string(),
            updated_at: "2026-12-01T14:00:00Z".to_string(),
            comments_count: 0,
        },
    );
    issues.insert(
        ("calorg/open-pr-gatekeeper".to_string(), 78),
        GitHubIssueDetail {
            repo: "calorg/open-pr-gatekeeper".to_string(),
            number: 78,
            title: "Fix keyboard focus trap when closing booking modal".to_string(),
            html_url: "https://github.com/calorg/open-pr-gatekeeper/issues/78".to_string(),
            state: IssueState::Open,
            author: "cal-user-2".to_string(),
            assignees: vec![],
            labels: vec!["bug".to_string(), "open for pull requests".to_string()],
            body: "Escape key closes dialog but leaves `aria-hidden` on root container."
                .to_string(),
            created_at: "2026-11-29T14:00:00Z".to_string(),
            updated_at: "2026-12-01T14:30:00Z".to_string(),
            comments_count: 0,
        },
    );
    repo_prs.insert(
        "calorg/open-pr-gatekeeper".to_string(),
        vec![GitHubPrSummary {
            repo: "calorg/open-pr-gatekeeper".to_string(),
            number: 410,
            title: "fix: attempted patch without assignment".to_string(),
            html_url: "https://github.com/calorg/open-pr-gatekeeper/pull/410".to_string(),
            state: PrState::Closed,
            author: "drive-by-dev".to_string(),
            is_bot: false,
            is_draft: false,
            created_at: "2026-11-30T10:00:00Z".to_string(),
            updated_at: "2026-11-30T11:00:00Z".to_string(),
            merged_at: None,
            body: "Fix issue.".to_string(),
        }],
    );
    pr_comments.insert(
        ("calorg/open-pr-gatekeeper".to_string(), 410),
        vec![GitHubComment {
            author: "cal-maintainer".to_string(),
            author_association: Some("MAINTAINER".to_string()),
            is_bot: false,
            created_at: "2026-11-30T11:00:00Z".to_string(),
            body: "Closing: please ask to be assigned and wait for the `open for pull requests` label first."
                .to_string(),
            html_url: "https://github.com/calorg/open-pr-gatekeeper/pull/410#issuecomment-1"
                .to_string(),
        }],
    );

    // 5. Watchtower & Exporter canonical contributor PRs under `test-contributor`.
    let mut author_open_prs = HashMap::new();
    author_open_prs.insert(
        "test-contributor".to_string(),
        vec![
            AuthorOpenPrDetail {
                repo: "acme/open-ready".to_string(),
                number: 801,
                title: "fix: resolve config paths with spaces".to_string(),
                url: "https://github.com/acme/open-ready/pull/801".to_string(),
                is_draft: false,
                created_at: "2026-11-30T10:00:00Z".to_string(),
                updated_at: "2026-12-01T17:00:00Z".to_string(),
                head_ref_oid: "sha-801".to_string(),
                mergeable: MergeableState::Conflicting,
                merge_state_status: "DIRTY".to_string(),
                review_decision: Some("REVIEW_REQUIRED".to_string()),
                unresolved_threads: 0,
                latest_reviews: vec![],
                check_runs: vec![CheckRunSummary {
                    name: "unit-tests".to_string(),
                    status: "COMPLETED".to_string(),
                    conclusion: Some("FAILURE".to_string()),
                    url: Some("https://github.com/acme/open-ready/runs/1".to_string()),
                }],
                actions_runs: vec![],
            },
            AuthorOpenPrDetail {
                repo: "strictorg/approved-gatekeeper".to_string(),
                number: 802,
                title: "fix: escape trailing backslash in CSV cell".to_string(),
                url: "https://github.com/strictorg/approved-gatekeeper/pull/802".to_string(),
                is_draft: false,
                created_at: "2026-11-30T12:00:00Z".to_string(),
                updated_at: "2026-12-01T16:30:00Z".to_string(),
                head_ref_oid: "sha-802".to_string(),
                mergeable: MergeableState::Mergeable,
                merge_state_status: "BLOCKED".to_string(),
                review_decision: Some("REVIEW_REQUIRED".to_string()),
                unresolved_threads: 0,
                latest_reviews: vec![],
                check_runs: vec![],
                actions_runs: vec![CheckRunSummary {
                    name: "CI Gate".to_string(),
                    status: "COMPLETED".to_string(),
                    conclusion: Some("ACTION_REQUIRED".to_string()),
                    url: Some(
                        "https://github.com/strictorg/approved-gatekeeper/actions/runs/9"
                            .to_string(),
                    ),
                }],
            },
            AuthorOpenPrDetail {
                repo: "acme/open-ready".to_string(),
                number: 803,
                title: "fix: avoid duplicate slash in API URL builder".to_string(),
                url: "https://github.com/acme/open-ready/pull/803".to_string(),
                is_draft: false,
                created_at: "2026-11-29T09:00:00Z".to_string(),
                updated_at: "2026-12-01T18:00:00Z".to_string(),
                head_ref_oid: "sha-803".to_string(),
                mergeable: MergeableState::Mergeable,
                merge_state_status: "CLEAN".to_string(),
                review_decision: Some("APPROVED".to_string()),
                unresolved_threads: 0,
                latest_reviews: vec![GitHubReviewSummary {
                    author: "core-maintainer".to_string(),
                    state: "APPROVED".to_string(),
                    submitted_at: "2026-12-01T17:50:00Z".to_string(),
                    commit_oid: Some("sha-803".to_string()),
                }],
                check_runs: vec![CheckRunSummary {
                    name: "lint-and-test".to_string(),
                    status: "COMPLETED".to_string(),
                    conclusion: Some("SUCCESS".to_string()),
                    url: Some("https://github.com/acme/open-ready/runs/3".to_string()),
                }],
                actions_runs: vec![],
            },
            AuthorOpenPrDetail {
                repo: "calorg/open-pr-gatekeeper".to_string(),
                number: 804,
                title: "fix(a11y): restore root inertness on modal close".to_string(),
                url: "https://github.com/calorg/open-pr-gatekeeper/pull/804".to_string(),
                is_draft: false,
                created_at: "2026-12-01T09:00:00Z".to_string(),
                updated_at: "2026-12-01T15:00:00Z".to_string(),
                head_ref_oid: "sha-804".to_string(),
                mergeable: MergeableState::Mergeable,
                merge_state_status: "BLOCKED".to_string(),
                review_decision: Some("REVIEW_REQUIRED".to_string()),
                unresolved_threads: 0,
                latest_reviews: vec![],
                check_runs: vec![CheckRunSummary {
                    name: "playwright".to_string(),
                    status: "COMPLETED".to_string(),
                    conclusion: Some("SUCCESS".to_string()),
                    url: Some("https://github.com/calorg/open-pr-gatekeeper/runs/4".to_string()),
                }],
                actions_runs: vec![],
            },
            AuthorOpenPrDetail {
                repo: "acme/open-ready".to_string(),
                number: 806,
                title: "fix: handle stale commit approval after force-push".to_string(),
                url: "https://github.com/acme/open-ready/pull/806".to_string(),
                is_draft: false,
                created_at: "2026-11-28T08:00:00Z".to_string(),
                updated_at: "2026-12-01T14:00:00Z".to_string(),
                head_ref_oid: "new-sha-222".to_string(),
                mergeable: MergeableState::Mergeable,
                merge_state_status: "BLOCKED".to_string(),
                review_decision: Some("REVIEW_REQUIRED".to_string()),
                unresolved_threads: 1,
                latest_reviews: vec![GitHubReviewSummary {
                    author: "core-maintainer".to_string(),
                    state: "APPROVED".to_string(),
                    submitted_at: "2026-11-30T09:00:00Z".to_string(),
                    commit_oid: Some("old-sha-111".to_string()),
                }],
                check_runs: vec![CheckRunSummary {
                    name: "lint-and-test".to_string(),
                    status: "COMPLETED".to_string(),
                    conclusion: Some("SUCCESS".to_string()),
                    url: None,
                }],
                actions_runs: vec![],
            },
        ],
    );

    let mut author_merged_prs = HashMap::new();
    author_merged_prs.insert(
        "test-contributor".to_string(),
        vec![AuthorMergedPrDetail {
            repo: "acme/open-ready".to_string(),
            repo_url: "https://github.com/acme/open-ready".to_string(),
            repo_description: Some("Fast developer CLI toolkit".to_string()),
            primary_language: Some("TypeScript".to_string()),
            license_spdx: Some("MIT".to_string()),
            number: 901,
            title: "fix: normalize Windows path separators in cache key".to_string(),
            url: "https://github.com/acme/open-ready/pull/901".to_string(),
            body: "## Problem\nCache lookup missed on Windows because paths kept backslashes.\n\n## Solution\nNormalize separators via POSIX slash conversion before hashing.\n\n## Verification\n- Added regression test in `src/cache.test.ts`\n- `pnpm test` passed (48 tests)".to_string(),
            created_at: "2026-11-15T10:00:00Z".to_string(),
            merged_at: "2026-11-17T14:30:00Z".to_string(),
            merged_by: Some("core-maintainer".to_string()),
            merge_commit_oid: "abcdef1234567890abcdef1234567890abcdef12".to_string(),
            closing_issues: vec![IssueRef {
                number: 88,
                title: "Cache lookup misses on Windows".to_string(),
                url: "https://github.com/acme/open-ready/issues/88".to_string(),
            }],
            additions: 42,
            deletions: 8,
            changed_files: 2,
            files: vec![
                "src/cache/key.ts".to_string(),
                "src/cache/key.test.ts".to_string(),
            ],
            approvers: vec!["core-maintainer".to_string()],
        }],
    );

    CanonicalDataset {
        repos,
        files,
        issues,
        issue_comments,
        linked_prs,
        repo_prs,
        pr_comments,
        author_open_prs,
        author_merged_prs,
    }
}
