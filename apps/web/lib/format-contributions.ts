import type { ExportedContribution } from "./types";

/** Formats exported contributions into a TypeScript array matching `OpenSourceContribution[]`. */
export function toContributionsTypeScript(
  items: ExportedContribution[]
): string {
  if (items.length === 0) {
    return "export const openSourceContributions: OpenSourceContribution[] = [];\n";
  }

  const normalized = items.map((item) => ({
    slug: item.slug,
    repo: item.repo,
    repoName: item.repoName,
    repoTagline: item.repoTagline,
    repoUrl: item.repoUrl,
    prNumber: item.prNumber,
    prTitle: item.prTitle,
    prUrl: item.prUrl,
    issueNumber: item.issueNumber ?? 0,
    issueTitle: item.issueTitle ?? item.prTitle,
    issueUrl: item.issueUrl ?? item.prUrl,
    commitSha: item.commitSha,
    commitUrl: item.commitUrl,
    mergedAt: item.mergedAt,
    mergedAtLabel: item.mergedAtLabel,
    language: item.language,
    license: item.license,
    reviewedBy: item.reviewedBy,
    summary: item.summary,
    problem: item.problem,
    solution: item.solution,
    verification: item.verification,
    files: item.files,
    stats: item.stats,
    tech: item.tech,
  }));

  const body = normalized
    .map((entry) =>
      JSON.stringify(entry, null, 2)
        .split("\n")
        .map((line) => `  ${line}`)
        .join("\n")
    )
    .join(",\n");

  return `export const openSourceContributions: OpenSourceContribution[] = [\n${body},\n];\n`;
}

/** Formats exported contributions as pretty-printed JSON. */
export function toContributionsJson(items: ExportedContribution[]): string {
  return `${JSON.stringify(items, null, 2)}\n`;
}
