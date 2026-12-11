export type StackKey = "java" | "typescript" | "python" | "watchlist";

export type PreCheckVerdict =
  | "ready"
  | "gated"
  | "claimed"
  | "has_pr"
  | "blocked";

export type PolicyGateType =
  | "collaborators_only"
  | "archived_or_disabled"
  | "ai_contribution_restricted"
  | "ai_disclosure_notice"
  | "requires_approved_label"
  | "requires_open_for_pr_label"
  | "requires_claim_command"
  | "requires_prior_assignment"
  | "needs_maintainer_decision"
  | "cla_notice";

export interface PolicyGateSignal {
  gateType: PolicyGateType;
  blocking: boolean;
  detail: string;
  source: string;
}

export interface RepoPolicyAudit {
  repo: string;
  url: string;
  stars: number;
  primaryLanguage: string | null;
  license: string | null;
  archived: boolean;
  disabled: boolean;
  pullRequestCreationPolicy: string;
  gates: PolicyGateSignal[];
  notes: string[];
}

export interface ClaimSignal {
  author: string;
  createdAt: string;
  excerpt: string;
  url: string;
}

export type PrState = "OPEN" | "CLOSED" | "MERGED";

export interface CompetingPr {
  number: number;
  title: string;
  state: PrState;
  author: string;
  url: string;
  source: string;
}

export interface PreCheckResult {
  verdict: PreCheckVerdict;
  reasons: string[];
  policy: RepoPolicyAudit;
  claimSignals: ClaimSignal[];
  competingPrs: CompetingPr[];
  inspectedAt: string;
}

export interface ScoreBreakdown {
  velocity: number;
  actionability: number;
  repoHealth: number;
  stackFit: number;
  total: number;
}

export interface RepoVelocityMetrics {
  recentExternalMergedCount: number;
  recentSampleSize: number;
  medianMergeHours: number | null;
}

export type IssueState = "OPEN" | "CLOSED";

export interface CandidateIssue {
  id: string;
  repo: string;
  number: number;
  title: string;
  url: string;
  state: IssueState;
  createdAt: string;
  updatedAt: string;
  labels: string[];
  commentsCount: number;
  stack: StackKey;
  inWatchlist: boolean;
  reproSummary: string;
  preCheck: PreCheckResult;
  velocity: RepoVelocityMetrics;
  score: ScoreBreakdown;
}

export type WatchtowerCategory = "needs_action" | "ready_to_merge" | "waiting";

export interface CheckRunSummary {
  name: string;
  status: string;
  conclusion: string | null;
  url: string | null;
}

export type MergeableState = "MERGEABLE" | "CONFLICTING" | "UNKNOWN";

export interface PullRequestStatusItem {
  repo: string;
  number: number;
  title: string;
  url: string;
  isDraft: boolean;
  updatedAt: string;
  headRefOid: string;
  mergeable: MergeableState;
  mergeStateStatus: string;
  reviewDecision: string | null;
  category: WatchtowerCategory;
  actionReasons: string[];
  unresolvedThreads: number;
  failingChecks: CheckRunSummary[];
  actionRequiredWorkflows: CheckRunSummary[];
  passingChecksCount: number;
}

export interface ExportedContributionFile {
  path: string;
  note: string;
}

export interface ContributionStats {
  additions: number;
  deletions: number;
  changedFiles: number;
}

export interface ExportedContribution {
  slug: string;
  repo: string;
  repoName: string;
  repoTagline: string;
  repoUrl: string;
  prNumber: number;
  prTitle: string;
  prUrl: string;
  issueNumber: number | null;
  issueTitle: string | null;
  issueUrl: string | null;
  commitSha: string;
  commitUrl: string;
  mergedAt: string;
  mergedAtLabel: string;
  language: string;
  license: string;
  reviewedBy: string;
  summary: string;
  problem: string;
  solution: string;
  verification: string;
  files: ExportedContributionFile[];
  stats: ContributionStats;
  tech: string[];
}

export interface RadarSummary {
  readyCount: number;
  filteredCount: number;
  openPrsCount: number;
  needsActionPrsCount: number;
  mergedExportCount: number;
}

export interface RadarSnapshot {
  schemaVersion: number;
  generatedAt: string;
  author: string | null;
  watchlist: string[];
  summary: RadarSummary;
  readyIssues: CandidateIssue[];
  filteredOut: CandidateIssue[];
  watchtower: PullRequestStatusItem[];
  mergedExports: ExportedContribution[];
}
