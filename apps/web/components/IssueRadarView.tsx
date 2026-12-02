"use client";

import { useMemo, useState } from "react";
import Link from "next/link";
import { buildAgentBrief } from "@/lib/agent-brief";
import type {
  CandidateIssue,
  PreCheckVerdict,
  RadarSnapshot,
  StackKey,
} from "@/lib/types";

type StackFilter = "all" | "watchlist_only" | StackKey;
type SortMode =
  | "recommended"
  | "score"
  | "velocity"
  | "stars"
  | "updated";

const STACK_FILTER_OPTIONS: { key: StackFilter; label: string }[] = [
  { key: "all", label: "All Ready" },
  { key: "watchlist_only", label: "Watchlist Only" },
  { key: "typescript", label: "TypeScript" },
  { key: "java", label: "Java" },
  { key: "python", label: "Python" },
  { key: "watchlist", label: "Watchlist Stack" },
];

const EXTERNAL_ARROW = (
  <svg width="11" height="11" viewBox="0 0 12 12" fill="none" aria-hidden="true">
    <path
      d="M10 2L2 10M10 2H5M10 2V7"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
    />
  </svg>
);

function formatVerdictBadge(verdict: PreCheckVerdict): {
  label: string;
  className: string;
} {
  switch (verdict) {
    case "ready":
      return {
        label: "READY",
        className:
          "border-emerald-600/35 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300",
      };
    case "has_pr":
      return {
        label: "HAS PR",
        className:
          "border-amber-600/35 bg-amber-500/10 text-amber-800 dark:text-amber-300",
      };
    case "claimed":
      return {
        label: "CLAIMED",
        className:
          "border-amber-600/35 bg-amber-500/10 text-amber-800 dark:text-amber-300",
      };
    case "gated":
      return {
        label: "GATED",
        className: "border-subtle bg-elevated text-fg-muted",
      };
    case "blocked":
      return {
        label: "BLOCKED",
        className:
          "border-red-600/35 bg-red-500/10 text-red-700 dark:text-red-300",
      };
  }
}

function formatMedianHours(hours: number | null): string {
  if (hours === null) {
    return "n/a";
  }
  if (hours < 24) {
    return `${hours.toFixed(1)}h`;
  }
  return `${(hours / 24).toFixed(1)}d`;
}

function matchesSearch(issue: CandidateIssue, query: string): boolean {
  if (!query) {
    return true;
  }
  const q = query.toLowerCase();
  const haystack = [
    issue.repo,
    `${issue.repo}#${issue.number}`,
    `#${issue.number}`,
    issue.title,
    issue.reproSummary,
    issue.stack,
    issue.preCheck.verdict,
    ...issue.labels,
    ...issue.preCheck.reasons,
  ]
    .join(" ")
    .toLowerCase();
  return haystack.includes(q);
}

function matchesStackFilter(
  issue: CandidateIssue,
  filter: StackFilter
): boolean {
  switch (filter) {
    case "all":
      return true;
    case "watchlist_only":
      return issue.inWatchlist;
    case "watchlist":
      return issue.stack === "watchlist" || issue.inWatchlist;
    default:
      return issue.stack === filter;
  }
}

function sortIssues(
  issues: CandidateIssue[],
  mode: SortMode
): CandidateIssue[] {
  const copy = [...issues];
  copy.sort((a, b) => {
    if (mode === "recommended") {
      if (a.inWatchlist !== b.inWatchlist) {
        return a.inWatchlist ? -1 : 1;
      }
      return b.score.total - a.score.total;
    }
    if (mode === "score") {
      return b.score.total - a.score.total;
    }
    if (mode === "velocity") {
      const av = a.velocity.medianMergeHours ?? Number.POSITIVE_INFINITY;
      const bv = b.velocity.medianMergeHours ?? Number.POSITIVE_INFINITY;
      if (av !== bv) {
        return av - bv;
      }
      return b.velocity.recentExternalMergedCount - a.velocity.recentExternalMergedCount;
    }
    if (mode === "stars") {
      return b.preCheck.policy.stars - a.preCheck.policy.stars;
    }
    return b.updatedAt.localeCompare(a.updatedAt);
  });
  return copy;
}

export function IssueRadarView({ snapshot }: { snapshot: RadarSnapshot }) {
  const [stackFilter, setStackFilter] = useState<StackFilter>("all");
  const [sortMode, setSortMode] = useState<SortMode>("recommended");
  const [query, setQuery] = useState("");
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState("");

  const trimmedQuery = query.trim();

  const visibleReady = useMemo(() => {
    const filtered = snapshot.readyIssues.filter(
      (issue) =>
        matchesStackFilter(issue, stackFilter) &&
        matchesSearch(issue, trimmedQuery)
    );
    return sortIssues(filtered, sortMode);
  }, [snapshot.readyIssues, stackFilter, sortMode, trimmedQuery]);

  const visibleFiltered = useMemo(
    () =>
      snapshot.filteredOut.filter(
        (issue) =>
          matchesStackFilter(issue, stackFilter) &&
          matchesSearch(issue, trimmedQuery)
      ),
    [snapshot.filteredOut, stackFilter, trimmedQuery]
  );

  async function handleCopyBrief(issue: CandidateIssue) {
    const brief = buildAgentBrief(issue);
    try {
      await navigator.clipboard.writeText(brief);
      setCopiedId(issue.id);
      setAnnouncement(`Copied implementation brief for ${issue.repo}#${issue.number}`);
      window.setTimeout(() => {
        setCopiedId((prev) => (prev === issue.id ? null : prev));
      }, 2000);
    } catch {
      setAnnouncement("Clipboard write was blocked by browser permissions.");
    }
  }

  return (
    <div className="mx-auto max-w-6xl px-5 py-10 sm:px-8 sm:py-12">
      <div role="status" aria-live="polite" className="visually-hidden">
        {announcement}
      </div>

      {/* Editorial Header */}
      <section className="border-b border-subtle pb-8">
        <p className="font-mono-tight text-[11px] uppercase tracking-[0.18em] text-fg-subtle">
          Rule-4 Verified Contribution Discovery
        </p>
        <div className="mt-3 flex flex-col justify-between gap-6 md:flex-row md:items-end">
          <div className="max-w-2xl">
            <h1 className="text-3xl font-light tracking-tight text-fg sm:text-4xl">
              Issue Radar
            </h1>
            <p className="mt-2.5 text-sm leading-relaxed text-fg-muted">
              Every candidate issue below is verified against repository PR
              policy settings, contributing docs, claim comments, and competing
              open PRs before hitting your queue.
            </p>
          </div>
          <div className="flex flex-wrap gap-3 font-mono-tight text-xs text-fg-muted tabular-nums">
            <span className="rounded border border-subtle bg-elevated px-3 py-1.5">
              Snapshot: {snapshot.generatedAt.slice(0, 10)}
            </span>
            <span className="rounded border border-subtle bg-elevated px-3 py-1.5">
              Watchlist: {snapshot.watchlist.length} repos
            </span>
          </div>
        </div>

        {/* Summary KPI Strip */}
        <dl className="mt-8 grid grid-cols-2 gap-3 sm:grid-cols-4">
          <div className="rounded-lg border border-subtle bg-elevated/60 p-4">
            <dt className="font-mono-tight text-[11px] uppercase tracking-wider text-fg-subtle">
              Ready Issues
            </dt>
            <dd className="mt-1 text-2xl font-light tracking-tight text-fg tabular-nums">
              {snapshot.summary.readyCount}
            </dd>
          </div>
          <div className="rounded-lg border border-subtle bg-elevated/60 p-4">
            <dt className="font-mono-tight text-[11px] uppercase tracking-wider text-fg-subtle">
              Filtered Traps
            </dt>
            <dd className="mt-1 text-2xl font-light tracking-tight text-fg tabular-nums">
              {snapshot.summary.filteredCount}
            </dd>
          </div>
          <div className="rounded-lg border border-subtle bg-elevated/60 p-4">
            <dt className="font-mono-tight text-[11px] uppercase tracking-wider text-fg-subtle">
              Open PRs ({snapshot.summary.needsActionPrsCount} action)
            </dt>
            <dd className="mt-1 text-2xl font-light tracking-tight text-fg tabular-nums">
              {snapshot.summary.openPrsCount}
            </dd>
          </div>
          <div className="rounded-lg border border-subtle bg-elevated/60 p-4">
            <dt className="font-mono-tight text-[11px] uppercase tracking-wider text-fg-subtle">
              Merged Exports
            </dt>
            <dd className="mt-1 text-2xl font-light tracking-tight text-fg tabular-nums">
              {snapshot.summary.mergedExportCount}
            </dd>
          </div>
        </dl>
      </section>

      {/* Filter & Sort Controls */}
      <section className="border-b border-subtle py-6" aria-label="Filters">
        <div className="flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
          <div className="flex flex-wrap gap-1.5" role="group" aria-label="Stack filters">
            {STACK_FILTER_OPTIONS.map((option) => {
              const selected = stackFilter === option.key;
              return (
                <button
                  key={option.key}
                  type="button"
                  aria-pressed={selected}
                  onClick={() => setStackFilter(option.key)}
                  className={`min-h-9 rounded-md border px-3 py-1.5 text-xs transition-colors ${
                    selected
                      ? "border-fg bg-fg font-medium text-on-fg"
                      : "border-subtle bg-surface text-fg-muted hover:border-fg-muted hover:text-fg"
                  }`}
                >
                  {option.label}
                </button>
              );
            })}
          </div>

          <div className="flex flex-col gap-3 sm:flex-row sm:items-center">
            <div>
              <label htmlFor="radar-search" className="visually-hidden">
                Search issues by repo, title, or label
              </label>
              <input
                id="radar-search"
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Filter repo, title, or label..."
                className="min-h-9 w-full rounded-md border border-subtle bg-surface px-3 py-1.5 text-xs text-fg placeholder:text-fg-subtle sm:w-64"
              />
            </div>

            <div className="flex items-center gap-2">
              <label
                htmlFor="radar-sort"
                className="font-mono-tight text-[11px] uppercase tracking-wider text-fg-subtle"
              >
                Sort
              </label>
              <select
                id="radar-sort"
                value={sortMode}
                onChange={(e) => setSortMode(e.target.value as SortMode)}
                className="min-h-9 rounded-md border border-subtle bg-surface px-2.5 py-1.5 text-xs text-fg"
              >
                <option value="recommended">Watchlist + Score</option>
                <option value="score">Score (High to Low)</option>
                <option value="velocity">Fastest Merge Velocity</option>
                <option value="stars">Repository Stars</option>
                <option value="updated">Recently Updated</option>
              </select>
            </div>
          </div>
        </div>
      </section>

      {/* Ready Candidates List */}
      <section className="py-8" aria-labelledby="ready-issues-heading">
        <div className="mb-6 flex items-baseline justify-between gap-4">
          <h2
            id="ready-issues-heading"
            className="text-lg font-medium tracking-tight text-fg"
          >
            Verified Ready Candidates ({visibleReady.length})
          </h2>
          <Link
            href="/inspect"
            className="font-mono-tight text-xs text-fg-muted underline-offset-4 hover:text-fg hover:underline"
          >
            Inspect arbitrary URL →
          </Link>
        </div>

        {visibleReady.length === 0 ? (
          <div className="rounded-lg border border-subtle bg-elevated/40 p-8 text-center">
            <p className="text-sm text-fg-muted">
              No Ready candidates match the current stack or search filter.
              {visibleFiltered.length > 0 &&
                ` (${visibleFiltered.length} matching item(s) shown in Filtered Out Audit below.)`}
            </p>
            {(stackFilter !== "all" || trimmedQuery !== "") && (
              <button
                type="button"
                onClick={() => {
                  setStackFilter("all");
                  setQuery("");
                }}
                className="mt-4 min-h-9 rounded-md border border-subtle px-3.5 py-1.5 text-xs text-fg hover:border-fg"
              >
                Reset filters
              </button>
            )}
          </div>
        ) : (
          <ul className="divide-y divide-[var(--border)] border-y border-subtle">
            {visibleReady.map((issue) => {
              const badge = formatVerdictBadge(issue.preCheck.verdict);
              const isCopied = copiedId === issue.id;
              return (
                <li key={issue.id} className="py-7">
                  <article className="flex flex-col gap-5 lg:flex-row lg:gap-8">
                    {/* Left metadata rail */}
                    <div className="shrink-0 space-y-2 lg:w-52">
                      <div className="flex flex-wrap items-center gap-2">
                        <span
                          className={`rounded-full border px-2 py-0.5 font-mono-tight text-[10px] font-medium tracking-wider ${badge.className}`}
                        >
                          {badge.label}
                        </span>
                        <span className="rounded border border-subtle bg-elevated px-2 py-0.5 font-mono-tight text-xs font-medium text-fg tabular-nums">
                          {issue.score.total}/100
                        </span>
                        {issue.inWatchlist && (
                          <span className="rounded border border-fg px-1.5 py-0.5 font-mono-tight text-[10px] uppercase tracking-wider text-fg">
                            Watchlist
                          </span>
                        )}
                      </div>

                      <p className="font-mono-tight text-xs text-fg">
                        {issue.repo}#{issue.number}
                      </p>

                      <p className="font-mono-tight text-[11px] text-fg-muted tabular-nums">
                        {issue.preCheck.policy.primaryLanguage ?? issue.stack} ·{" "}
                        {issue.preCheck.policy.stars.toLocaleString("en-US")} ★ ·{" "}
                        {issue.preCheck.policy.license ?? "OSS"}
                      </p>

                      <p className="font-mono-tight text-[11px] text-fg-subtle tabular-nums">
                        Merge median:{" "}
                        {formatMedianHours(issue.velocity.medianMergeHours)} (
                        {issue.velocity.recentExternalMergedCount} merged)
                      </p>

                      <p className="font-mono-tight text-[11px] text-fg-subtle tabular-nums">
                        V{issue.score.velocity} · A{issue.score.actionability} ·
                        H{issue.score.repoHealth} · F{issue.score.stackFit}
                      </p>
                    </div>

                    {/* Right main content */}
                    <div className="min-w-0 flex-1">
                      <h3 className="text-lg font-normal tracking-tight text-fg sm:text-xl">
                        <a
                          href={issue.url}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="inline-flex items-baseline gap-1.5 underline-offset-4 hover:underline"
                        >
                          <span>{issue.title}</span>
                          {EXTERNAL_ARROW}
                        </a>
                      </h3>

                      <p className="mt-2 text-sm leading-relaxed text-fg-muted">
                        {issue.reproSummary}
                      </p>

                      {issue.labels.length > 0 && (
                        <ul
                          className="mt-3 flex flex-wrap gap-1.5"
                          aria-label="Issue labels"
                        >
                          {issue.labels.map((label) => (
                            <li
                              key={label}
                              className="rounded border border-subtle px-2 py-0.5 font-mono-tight text-[11px] text-fg-muted"
                            >
                              {label}
                            </li>
                          ))}
                        </ul>
                      )}

                      <ul
                        className="mt-4 space-y-1 border-l-2 border-subtle pl-3 text-xs text-fg-muted"
                        aria-label="Rule-4 verification evidence"
                      >
                        {issue.preCheck.reasons.map((reason) => (
                          <li key={reason}>{reason}</li>
                        ))}
                      </ul>

                      <div className="mt-5 flex flex-wrap items-center gap-2.5">
                        <button
                          type="button"
                          onClick={() => handleCopyBrief(issue)}
                          className="inline-flex min-h-9 items-center rounded-md border border-fg bg-fg px-3.5 py-1.5 text-xs font-medium text-on-fg transition-opacity hover:opacity-90"
                        >
                          {isCopied ? "Copied Agent Brief" : "Copy Agent Brief"}
                        </button>
                        <Link
                          href={`/inspect?url=${encodeURIComponent(issue.url)}`}
                          className="inline-flex min-h-9 items-center rounded-md border border-subtle px-3 py-1.5 text-xs text-fg-muted transition-colors hover:border-fg hover:text-fg"
                        >
                          Re-check live
                        </Link>
                      </div>
                    </div>
                  </article>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {/* Collapsible Searchable Filtered Out Audit */}
      <section className="pt-4 pb-8" aria-labelledby="filtered-audit-label">
        <h2 id="filtered-audit-label" className="visually-hidden">
          Filtered Out Issue Audit
        </h2>
        <details
          key={
            trimmedQuery.length > 0 &&
            visibleReady.length === 0 &&
            visibleFiltered.length > 0
              ? `audit-open-${trimmedQuery}`
              : "audit-default"
          }
          {...(trimmedQuery.length > 0 &&
          visibleReady.length === 0 &&
          visibleFiltered.length > 0
            ? { open: true }
            : {})}
          className="group rounded-lg border border-subtle bg-elevated/40"
        >
          <summary className="flex min-h-11 cursor-pointer list-none items-center justify-between gap-4 px-5 py-3.5 text-sm font-medium text-fg">
            <span>
              Filtered Out Audit ({visibleFiltered.length} blocked, gated,
              claimed, or competing-PR traps removed)
            </span>
            <span className="font-mono-tight text-xs text-fg-subtle group-open:hidden">
              Expand audit +
            </span>
            <span className="hidden font-mono-tight text-xs text-fg-subtle group-open:inline">
              Collapse audit −
            </span>
          </summary>

          <div className="border-t border-subtle px-5 py-4">
            {visibleFiltered.length === 0 ? (
              <p className="py-3 text-xs text-fg-muted">
                No filtered issues match the active filters.
              </p>
            ) : (
              <ul className="divide-y divide-[var(--border)]">
                {visibleFiltered.map((issue) => {
                  const badge = formatVerdictBadge(issue.preCheck.verdict);
                  return (
                    <li key={issue.id} className="py-4">
                      <div className="flex flex-wrap items-center gap-2">
                        <span
                          className={`rounded-full border px-2 py-0.5 font-mono-tight text-[10px] font-medium tracking-wider ${badge.className}`}
                        >
                          {badge.label}
                        </span>
                        <a
                          href={issue.url}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="inline-flex items-baseline gap-1 font-mono-tight text-xs font-medium text-fg underline-offset-4 hover:underline"
                        >
                          <span>
                            {issue.repo}#{issue.number}
                          </span>
                          {EXTERNAL_ARROW}
                        </a>
                        <span className="text-xs text-fg-muted">
                          — {issue.title}
                        </span>
                      </div>

                      <ul className="mt-2 space-y-1 pl-1 text-xs text-fg-muted">
                        {issue.preCheck.reasons.map((reason) => (
                          <li key={reason}>• {reason}</li>
                        ))}
                      </ul>

                      {issue.preCheck.competingPrs.length > 0 && (
                        <div className="mt-2 flex flex-wrap gap-2 pl-1">
                          {issue.preCheck.competingPrs.map((pr) => (
                            <a
                              key={pr.number}
                              href={pr.url}
                              target="_blank"
                              rel="noopener noreferrer"
                              className="inline-flex items-center gap-1 rounded border border-subtle px-2 py-0.5 font-mono-tight text-[11px] text-fg-muted hover:border-fg hover:text-fg"
                            >
                              PR #{pr.number} ({pr.state.toLowerCase()})
                              {EXTERNAL_ARROW}
                            </a>
                          ))}
                        </div>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        </details>
      </section>
    </div>
  );
}
