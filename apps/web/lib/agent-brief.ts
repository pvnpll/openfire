import type { CandidateIssue } from "./types";

/** Builds a structured coding-agent prompt brief from a pre-checked candidate issue. */
export function buildAgentBrief(issue: CandidateIssue): string {
  const medianLabel =
    issue.velocity.medianMergeHours === null
      ? "n/a"
      : `${issue.velocity.medianMergeHours.toFixed(1)}h`;
  const advisoryNotes = issue.preCheck.policy.gates
    .filter((gate) => !gate.blocking)
    .map((gate) => `- Advisory: ${gate.detail} (${gate.source})`);

  const evidenceLines = issue.preCheck.reasons.map((reason) => `- ${reason}`);

  return [
    `# Target Issue: ${issue.repo}#${issue.number}`,
    `Title: ${issue.title}`,
    `Issue URL: ${issue.url}`,
    `Repository: ${issue.preCheck.policy.url} (${issue.preCheck.policy.primaryLanguage ?? issue.stack}, ${issue.preCheck.policy.stars.toLocaleString("en-US")} stars, license: ${issue.preCheck.policy.license ?? "Unspecified"})`,
    `Score: ${issue.score.total}/100 (V${issue.score.velocity} A${issue.score.actionability} H${issue.score.repoHealth} F${issue.score.stackFit}) | Merge Velocity: ${medianLabel} median across ${issue.velocity.recentExternalMergedCount} recent external PR(s)`,
    "",
    "## Rule-4 Pre-Check Verification",
    `- Verdict: ${issue.preCheck.verdict.toUpperCase()} (inspected ${issue.preCheck.inspectedAt})`,
    ...evidenceLines,
    ...advisoryNotes,
    "",
    "## Reproduction & Scope Summary",
    issue.reproSummary,
    "",
    "## Implementation Guidelines",
    "1. Read AGENTS.md, CLAUDE.md, AI_POLICY.md, CONTRIBUTING.md, and PR templates first (stop if AI/agent PRs are restricted; follow any disclosure or concise drafting rules).",
    "2. Reproduce the failure locally with a failing unit/integration test first.",
    "3. Keep the fix tightly scoped to the issue and existing codebase conventions.",
    "4. Run the upstream test suite, linter/formatter, and build checks before preparing a PR referencing this issue.",
  ].join("\n");
}
