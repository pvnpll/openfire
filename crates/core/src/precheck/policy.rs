use crate::github::{
    GitHubClient, GitHubClientError, GitHubComment, GitHubIssueDetail, PrQueryState, RepoBundle,
};
use crate::types::{PolicyGateSignal, PolicyGateType, RepoPolicyAudit};

const CLOSED_PRS_SAMPLE_SIZE: u8 = 20;
const MAX_CLOSED_PR_THREAD_FETCHES: usize = 6;

/// Fetches repository metadata, policy docs, and recent closed PR feedback,
/// returning a complete [`RepoPolicyAudit`].
pub async fn inspect_repo_policy(
    client: &dyn GitHubClient,
    owner: &str,
    repo: &str,
) -> Result<RepoPolicyAudit, GitHubClientError> {
    let (info, files, recent_closed_prs) = tokio::try_join!(
        client.get_repo_info(owner, repo),
        client.get_repo_files(owner, repo),
        client.list_repo_prs(owner, repo, PrQueryState::Closed, CLOSED_PRS_SAMPLE_SIZE),
    )?;

    let target_prs: Vec<u64> = recent_closed_prs
        .iter()
        .filter(|pr| pr.merged_at.is_none() && !pr.is_bot)
        .take(MAX_CLOSED_PR_THREAD_FETCHES)
        .map(|pr| pr.number)
        .collect();

    let recent_closed_pr_comments =
        fetch_pr_comments_bounded(client, owner, repo, &target_prs).await?;

    let bundle = RepoBundle {
        info,
        files,
        recent_closed_prs,
        recent_closed_pr_comments,
    };

    Ok(audit_repo_bundle(&bundle))
}

async fn fetch_pr_comments_bounded(
    client: &dyn GitHubClient,
    owner: &str,
    repo: &str,
    pr_numbers: &[u64],
) -> Result<Vec<(u64, Vec<GitHubComment>)>, GitHubClientError> {
    let mut collected = Vec::with_capacity(pr_numbers.len());
    for chunk in pr_numbers.chunks(4) {
        match chunk {
            [a, b, c, d] => {
                let (ra, rb, rc, rd) = tokio::try_join!(
                    client.list_pr_comments(owner, repo, *a),
                    client.list_pr_comments(owner, repo, *b),
                    client.list_pr_comments(owner, repo, *c),
                    client.list_pr_comments(owner, repo, *d),
                )?;
                collected.extend([(*a, ra), (*b, rb), (*c, rc), (*d, rd)]);
            }
            [a, b, c] => {
                let (ra, rb, rc) = tokio::try_join!(
                    client.list_pr_comments(owner, repo, *a),
                    client.list_pr_comments(owner, repo, *b),
                    client.list_pr_comments(owner, repo, *c),
                )?;
                collected.extend([(*a, ra), (*b, rb), (*c, rc)]);
            }
            [a, b] => {
                let (ra, rb) = tokio::try_join!(
                    client.list_pr_comments(owner, repo, *a),
                    client.list_pr_comments(owner, repo, *b),
                )?;
                collected.extend([(*a, ra), (*b, rb)]);
            }
            [a] => {
                let ra = client.list_pr_comments(owner, repo, *a).await?;
                collected.push((*a, ra));
            }
            _ => {}
        }
    }
    Ok(collected)
}

/// Evaluates a [`RepoBundle`] deterministically into a [`RepoPolicyAudit`].
#[must_use]
pub fn audit_repo_bundle(bundle: &RepoBundle) -> RepoPolicyAudit {
    let info = &bundle.info;
    let policy_raw = info
        .pull_request_creation_policy
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());

    let mut gates = Vec::new();
    let mut notes = Vec::new();

    if info.archived || info.disabled {
        push_gate_once(
            &mut gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::ArchivedOrDisabled,
                blocking: true,
                detail: "Repository is archived or disabled and does not accept PRs".to_string(),
                source: "repository_metadata".to_string(),
            },
        );
    }

    if policy_raw == "collaborators_only" {
        push_gate_once(
            &mut gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::CollaboratorsOnly,
                blocking: true,
                detail: "Repository setting `pull_request_creation_policy` is `collaborators_only`"
                    .to_string(),
                source: "repository_metadata".to_string(),
            },
        );
    }

    let mut doc_sources: Vec<(String, &str)> = Vec::new();
    if let Some(contributing) = bundle.files.contributing_md.as_deref() {
        doc_sources.push(("CONTRIBUTING.md".to_string(), contributing));
    }
    if let Some(pr_tpl) = bundle.files.pr_template.as_deref() {
        doc_sources.push(("PULL_REQUEST_TEMPLATE.md".to_string(), pr_tpl));
    }
    for (name, content) in &bundle.files.issue_templates {
        doc_sources.push((format!(".github/ISSUE_TEMPLATE/{name}"), content));
    }
    for (name, content) in &bundle.files.agent_docs {
        doc_sources.push((name.clone(), content.as_str()));
    }

    for (source, text) in &doc_sources {
        scan_text_for_policy_signals(text, source, &mut gates);
    }

    for (pr_number, comments) in &bundle.recent_closed_pr_comments {
        let source = format!("closed_pr_#{pr_number}");
        for comment in comments {
            scan_text_for_policy_signals(&comment.body, &source, &mut gates);
        }
    }

    for gate in &gates {
        notes.push(format!("{} ({})", gate.detail, gate.source));
    }

    if policy_raw == "all" && !gates.iter().any(|g| g.blocking) {
        notes.push(
            "External pull requests enabled (`pull_request_creation_policy: all`)".to_string(),
        );
    } else if gates.is_empty() {
        notes.push("No gatekeeper rules detected in contributing docs or closed PRs".to_string());
    }

    RepoPolicyAudit {
        repo: info.full_name.clone(),
        url: info.html_url.clone(),
        stars: info.stargazers_count,
        primary_language: info.language.clone(),
        license: info.license_spdx.clone(),
        archived: info.archived,
        disabled: info.disabled,
        pull_request_creation_policy: policy_raw,
        gates,
        notes,
    }
}

/// Checks whether a blocking repository gatekeeper rule is already satisfied on a specific issue.
#[must_use]
pub fn is_gate_satisfied_for_issue(gate: &PolicyGateSignal, issue: &GitHubIssueDetail) -> bool {
    if !gate.blocking {
        return true;
    }

    match gate.gate_type {
        PolicyGateType::RequiresApprovedLabel => has_any_label(issue, &["approved"]),
        PolicyGateType::RequiresOpenForPrLabel => has_any_label(
            issue,
            &[
                "open for pull requests",
                "open-for-pull-requests",
                "open for pr",
                "open-for-pr",
                "ready for dev",
                "ready-for-dev",
                "accepting prs",
            ],
        ),
        PolicyGateType::RequiresPriorAssignment => !issue.assignees.is_empty(),
        PolicyGateType::CollaboratorsOnly
        | PolicyGateType::ArchivedOrDisabled
        | PolicyGateType::AiContributionRestricted
        | PolicyGateType::RequiresClaimCommand
        | PolicyGateType::NeedsMaintainerDecision => false,
        PolicyGateType::ClaNotice | PolicyGateType::AiDisclosureNotice => true,
    }
}

fn has_any_label(issue: &GitHubIssueDetail, accepted: &[&str]) -> bool {
    issue.labels.iter().any(|label| {
        let normalized = label.trim().to_ascii_lowercase();
        accepted.iter().any(|target| normalized == *target)
    })
}

fn scan_text_for_policy_signals(text: &str, source: &str, gates: &mut Vec<PolicyGateSignal>) {
    let lower = text.to_ascii_lowercase();

    if matches_ai_contribution_restriction(&lower, source) {
        push_gate_once(
            gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::AiContributionRestricted,
                blocking: true,
                detail: "Repository AI/agent instructions restrict automated-agent or AI-generated pull requests"
                    .to_string(),
                source: source.to_string(),
            },
        );
    } else if matches_ai_disclosure_notice(&lower) {
        push_gate_once(
            gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::AiDisclosureNotice,
                blocking: false,
                detail: "Requires AI-usage disclosure, human review, or concise PR-drafting rules"
                    .to_string(),
                source: source.to_string(),
            },
        );
    }

    if contains_any(
        &lower,
        &[
            "not accepting external pull requests",
            "do not accept external pull requests",
            "not accept external pull requests",
            "only accept pull requests from collaborators",
            "only collaborators can open pull requests",
            "pull requests from external contributors are not accepted",
        ],
    ) {
        push_gate_once(
            gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::CollaboratorsOnly,
                blocking: true,
                detail: "Docs or closed PR policy restricts PRs to collaborators".to_string(),
                source: source.to_string(),
            },
        );
    }

    if matches_approved_label_gate(&lower) {
        push_gate_once(
            gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::RequiresApprovedLabel,
                blocking: true,
                detail: "Repository requires the issue to carry an `approved` label before PRs"
                    .to_string(),
                source: source.to_string(),
            },
        );
    }

    if matches_open_for_pr_label_gate(&lower) {
        push_gate_once(
            gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::RequiresOpenForPrLabel,
                blocking: true,
                detail: "Repository requires the `open for pull requests` / ready label before PRs"
                    .to_string(),
                source: source.to_string(),
            },
        );
    }

    if matches_strict_claim_command(&lower) {
        push_gate_once(
            gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::RequiresClaimCommand,
                blocking: true,
                detail: "Repository requires running `/claim` before opening a pull request"
                    .to_string(),
                source: source.to_string(),
            },
        );
    }

    if matches_strict_prior_assignment(&lower) {
        push_gate_once(
            gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::RequiresPriorAssignment,
                blocking: true,
                detail: "Repository requires prior issue assignment before opening a pull request"
                    .to_string(),
                source: source.to_string(),
            },
        );
    }

    if contains_any(
        &lower,
        &[
            "contributor license agreement",
            "sign the cla",
            "sign our cla",
            "cla-assistant",
            "easycla",
            "developer certificate of origin",
            "signed-off-by",
        ],
    ) {
        push_gate_once(
            gates,
            PolicyGateSignal {
                gate_type: PolicyGateType::ClaNotice,
                blocking: false,
                detail: "Requires Contributor License Agreement (CLA) or DCO sign-off on PR"
                    .to_string(),
                source: source.to_string(),
            },
        );
    }
}

fn matches_approved_label_gate(lower: &str) -> bool {
    let explicit_label = contains_any(
        lower,
        &[
            "`approved` label",
            "'approved' label",
            "\"approved\" label",
            "label `approved`",
            "label 'approved'",
            "label \"approved\"",
            "approved label",
        ],
    );

    if explicit_label
        && contains_any(
            lower,
            &[
                "only",
                "must",
                "require",
                "before",
                "does not have",
                "without",
                "unapproved",
                "closing",
            ],
        )
    {
        return true;
    }

    contains_any(
        lower,
        &[
            "reference an approved issue",
            "only open pull requests for approved issues",
            "unapproved prs are closed",
            "unapproved prs will be closed",
        ],
    )
}

fn matches_open_for_pr_label_gate(lower: &str) -> bool {
    contains_any(
        lower,
        &[
            "open for pull requests",
            "open-for-pull-requests",
            "`open for pr`",
            "`ready-for-dev`",
            "`ready for dev`",
        ],
    ) && contains_any(
        lower,
        &[
            "label",
            "wait for",
            "ensure",
            "must have",
            "require",
            "before",
        ],
    )
}

fn matches_strict_claim_command(lower: &str) -> bool {
    lower.contains("/claim")
        && contains_any(
            lower,
            &[
                "must comment `/claim`",
                "must comment /claim",
                "comment `/claim` before",
                "comment /claim before",
                "require `/claim`",
                "requires `/claim`",
                "use `/claim` before",
            ],
        )
}

fn matches_strict_prior_assignment(lower: &str) -> bool {
    // Do not treat "ask to be assigned or wait for `open for pull requests`" as strict assignee-only
    // when the open-for-PR label gate is the primary greenlight mechanism on the same line.
    if contains_any(lower, &["open for pull requests", "open-for-pull-requests"]) {
        return false;
    }

    contains_any(
        lower,
        &[
            "must be assigned to you before",
            "must be assigned before opening a pr",
            "must be assigned before submitting a pr",
            "please ask to be assigned before opening",
            "do not submit prs for unassigned issues",
            "only accept prs from assigned contributors",
            "unassigned prs will be closed",
            "without being assigned first",
            "and i am assigned",
        ],
    )
}

fn is_agent_policy_source(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    lower.ends_with("agents.md")
        || lower.ends_with("claude.md")
        || lower.ends_with("ai_policy.md")
        || lower.ends_with("contributing_ai.md")
}

fn matches_ai_contribution_restriction(lower: &str, source: &str) -> bool {
    if contains_any(
        lower,
        &[
            "automated agents not to open pull requests",
            "agents are strictly forbidden",
            "do not accept ai-generated pull requests",
            "do not accept ai-generated prs",
            "do not accept contributions implemented by an ai",
            "implemented by an ai model will not be accepted",
            "not accept contributions implemented by",
            "not accept ai-generated code",
            "do not accept ai-assisted",
            "no ai-generated pull requests",
            "no ai-generated prs",
            "no ai-generated code",
            "no llm-generated",
            "ai-generated pull requests will be closed",
            "ai-generated prs will be closed",
            "ai-generated pull requests are not accepted",
            "ai-generated prs are not accepted",
            "requires human-authored contributions",
            "human-authored contributions only",
            "human-only contributions",
            "ban ai-generated",
            "prohibit ai-generated",
            "you may not: push branches, open prs",
            "may not: push branches, open prs",
            "do not run agents or bots",
            "do not run automated agents",
        ],
    ) {
        return true;
    }

    if is_agent_policy_source(source)
        && contains_any(
            lower,
            &[
                "do not open pull requests",
                "never open pull requests",
                "do not submit pull requests",
                "do not open prs",
                "never open prs",
                "do not push branches",
            ],
        )
    {
        return true;
    }

    false
}

fn matches_ai_disclosure_notice(lower: &str) -> bool {
    contains_any(
        lower,
        &[
            "ai-generated content",
            "ai-generated code",
            "ai assistance",
            "ai-assistance",
            "ai-assisted",
            "disclose ai",
            "must disclose its usage",
            "ai disclosure",
            "ai usage",
            "llm involvement",
            "helping a user draft an issue or pr",
        ],
    )
}

fn contains_any(haystack: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|p| haystack.contains(p))
}

fn push_gate_once(gates: &mut Vec<PolicyGateSignal>, signal: PolicyGateSignal) {
    if let Some(existing) = gates.iter_mut().find(|g| g.gate_type == signal.gate_type) {
        if !existing.source.contains(&signal.source) {
            existing.source = format!("{}, {}", existing.source, signal.source);
        }
        return;
    }
    gates.push(signal);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::fixtures::canonical_dataset;

    #[test]
    fn detects_collaborators_only_policy() {
        let ds = canonical_dataset();
        let bundle = RepoBundle {
            info: ds.repos["lockedcorp/collaborators-only"].clone(),
            files: ds.files["lockedcorp/collaborators-only"].clone(),
            recent_closed_prs: vec![],
            recent_closed_pr_comments: vec![],
        };

        let audit = audit_repo_bundle(&bundle);
        assert!(
            audit
                .gates
                .iter()
                .any(|g| g.gate_type == PolicyGateType::CollaboratorsOnly && g.blocking)
        );
    }

    #[test]
    fn distinguishes_cla_notice_as_non_blocking_advisory() {
        let mut bundle_repo = canonical_dataset().repos["acme/open-ready"].clone();
        bundle_repo.full_name = "claorg/welcome".to_string();
        let bundle = RepoBundle {
            info: bundle_repo,
            files: crate::github::RepoFilesSnapshot {
                contributing_md: Some(
                    "All contributors must sign our CLA via cla-assistant on first PR. Note that code reviews require PR approval by codeowners."
                        .to_string(),
                ),
                pr_template: None,
                issue_templates: vec![],
                agent_docs: vec![],
            },
            recent_closed_prs: vec![],
            recent_closed_pr_comments: vec![],
        };

        let audit = audit_repo_bundle(&bundle);
        assert!(audit.gates.iter().all(|g| !g.blocking));
        assert_eq!(audit.gates.len(), 1);
        assert_eq!(audit.gates[0].gate_type, PolicyGateType::ClaNotice);
    }

    #[test]
    fn detects_ai_agent_pr_restriction_in_agents_md() {
        let mut bundle_repo = canonical_dataset().repos["acme/open-ready"].clone();
        bundle_repo.full_name = "bioorg/no-agent-prs".to_string();
        let bundle = RepoBundle {
            info: bundle_repo,
            files: crate::github::RepoFilesSnapshot {
                contributing_md: Some("External contributions welcome.".to_string()),
                pr_template: None,
                issue_templates: vec![],
                agent_docs: vec![(
                    "AGENTS.md".to_string(),
                    "# Instructions for automated agents\nDo not open pull requests against this repository.\nRequires human-authored contributions.".to_string(),
                )],
            },
            recent_closed_prs: vec![],
            recent_closed_pr_comments: vec![],
        };

        let audit = audit_repo_bundle(&bundle);
        assert!(audit.gates.iter().any(|g| {
            g.gate_type == PolicyGateType::AiContributionRestricted
                && g.blocking
                && g.source == "AGENTS.md"
        }));
    }

    #[test]
    fn detects_permissive_ai_disclosure_as_non_blocking_advisory() {
        let mut bundle_repo = canonical_dataset().repos["acme/open-ready"].clone();
        bundle_repo.full_name = "prettierorg/ai-disclosure".to_string();
        let bundle = RepoBundle {
            info: bundle_repo,
            files: crate::github::RepoFilesSnapshot {
                contributing_md: Some(
                    "Do not open pull requests without linking an issue.".to_string(),
                ),
                pr_template: Some(
                    "- [ ] I have reviewed the AI-generated content before submitting.".to_string(),
                ),
                issue_templates: vec![],
                agent_docs: vec![],
            },
            recent_closed_prs: vec![],
            recent_closed_pr_comments: vec![],
        };

        let audit = audit_repo_bundle(&bundle);
        assert!(audit.gates.iter().all(|g| !g.blocking));
        assert_eq!(audit.gates.len(), 1);
        assert_eq!(audit.gates[0].gate_type, PolicyGateType::AiDisclosureNotice);
    }

    #[test]
    fn detects_without_being_assigned_first_prior_assignment_gate() {
        let mut bundle_repo = canonical_dataset().repos["acme/open-ready"].clone();
        bundle_repo.full_name = "pydanticorg/assigned-only".to_string();
        let bundle = RepoBundle {
            info: bundle_repo,
            files: crate::github::RepoFilesSnapshot {
                contributing_md: Some(
                    "Any pull request fixing an existing issue without being assigned first will be closed."
                        .to_string(),
                ),
                pr_template: Some(
                    "* [ ] I have read the contributing guide and I am assigned".to_string(),
                ),
                issue_templates: vec![],
                agent_docs: vec![],
            },
            recent_closed_prs: vec![],
            recent_closed_pr_comments: vec![],
        };

        let audit = audit_repo_bundle(&bundle);
        assert!(
            audit
                .gates
                .iter()
                .any(|g| { g.gate_type == PolicyGateType::RequiresPriorAssignment && g.blocking })
        );
    }

    #[test]
    fn detects_ai_model_implementation_ban_in_pr_template() {
        let mut bundle_repo = canonical_dataset().repos["acme/open-ready"].clone();
        bundle_repo.full_name = "typeset/human-only".to_string();
        let bundle = RepoBundle {
            info: bundle_repo,
            files: crate::github::RepoFilesSnapshot {
                contributing_md: Some(
                    "**Contributions implemented by an AI model will not be accepted.**"
                        .to_string(),
                ),
                pr_template: Some(
                    "In particular, please keep in mind that we do not accept contributions implemented by an AI model."
                        .to_string(),
                ),
                issue_templates: vec![],
                agent_docs: vec![],
            },
            recent_closed_prs: vec![],
            recent_closed_pr_comments: vec![],
        };

        let audit = audit_repo_bundle(&bundle);
        assert!(
            audit
                .gates
                .iter()
                .any(|g| g.gate_type == PolicyGateType::AiContributionRestricted && g.blocking)
        );
    }
}
