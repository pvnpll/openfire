"use client";

import { useMemo, useState } from "react";
import type { PullRequestStatusItem, WatchtowerCategory } from "@/lib/types";

type CategoryFilter = "all" | WatchtowerCategory;

const FILTER_OPTIONS: { key: CategoryFilter; label: string }[] = [
  { key: "all", label: "All Open PRs" },
  { key: "needs_action", label: "Needs Action" },
  { key: "ready_to_merge", label: "Ready to Merge" },
  { key: "waiting", label: "Waiting on Maintainer" },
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

function categoryBadge(category: WatchtowerCategory): {
  label: string;
  className: string;
} {
  switch (category) {
    case "needs_action":
      return {
        label: "NEEDS ACTION",
        className:
          "border-amber-600/35 bg-amber-500/10 text-amber-800 dark:text-amber-300",
      };
    case "ready_to_merge":
      return {
        label: "READY TO MERGE",
        className:
          "border-emerald-600/35 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300",
      };
    case "waiting":
      return {
        label: "WAITING",
        className: "border-subtle bg-elevated text-fg-muted",
      };
  }
}

export function WatchtowerView({
  prs,
  author,
  generatedAt,
}: {
  prs: PullRequestStatusItem[];
  author: string | null;
  generatedAt: string;
}) {
  const [filter, setFilter] = useState<CategoryFilter>("all");
  const [query, setQuery] = useState("");

  const counts = useMemo(
    () => ({
      all: prs.length,
      needs_action: prs.filter((p) => p.category === "needs_action").length,
      ready_to_merge: prs.filter((p) => p.category === "ready_to_merge").length,
      waiting: prs.filter((p) => p.category === "waiting").length,
    }),
    [prs]
  );

  const visiblePrs = useMemo(() => {
    const q = query.trim().toLowerCase();
    return prs.filter((pr) => {
      if (filter !== "all" && pr.category !== filter) {
        return false;
      }
      if (!q) {
        return true;
      }
      const haystack = [
        pr.repo,
        `#${pr.number}`,
        pr.title,
        ...pr.actionReasons,
      ]
        .join(" ")
        .toLowerCase();
      return haystack.includes(q);
    });
  }, [prs, filter, query]);

  return (
    <div className="mx-auto max-w-6xl px-5 py-10 sm:px-8 sm:py-12">
      <section className="border-b border-subtle pb-8">
        <p className="font-mono-tight text-[11px] uppercase tracking-[0.18em] text-fg-subtle">
          Open Pull Request Triage
        </p>
        <div className="mt-3 flex flex-col justify-between gap-4 md:flex-row md:items-end">
          <div className="max-w-2xl">
            <h1 className="text-3xl font-light tracking-tight text-fg sm:text-4xl">
              PR Watchtower
            </h1>
            <p className="mt-2.5 text-sm leading-relaxed text-fg-muted">
              Separates PRs needing author action (merge conflicts, unresolved
              review threads, real CI failures) from maintainer-waiting PRs
              including <code className="font-mono-tight">action_required</code>{" "}
              workflow approvals.
            </p>
          </div>
          <div className="flex flex-wrap gap-3 font-mono-tight text-xs text-fg-muted tabular-nums">
            <span className="rounded border border-subtle bg-elevated px-3 py-1.5">
              Author: {author ? `@${author}` : "Unconfigured"}
            </span>
            <span className="rounded border border-subtle bg-elevated px-3 py-1.5">
              Snapshot: {generatedAt.slice(0, 10)}
            </span>
          </div>
        </div>
      </section>

      <section className="border-b border-subtle py-6" aria-label="Watchtower filters">
        <div className="flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
          <div className="flex flex-wrap gap-1.5" role="group" aria-label="Status category">
            {FILTER_OPTIONS.map((option) => {
              const selected = filter === option.key;
              return (
                <button
                  key={option.key}
                  type="button"
                  aria-pressed={selected}
                  onClick={() => setFilter(option.key)}
                  className={`min-h-9 rounded-md border px-3 py-1.5 text-xs transition-colors ${
                    selected
                      ? "border-fg bg-fg font-medium text-on-fg"
                      : "border-subtle bg-surface text-fg-muted hover:border-fg-muted hover:text-fg"
                  }`}
                >
                  {option.label} ({counts[option.key]})
                </button>
              );
            })}
          </div>

          <div>
            <label htmlFor="watchtower-search" className="visually-hidden">
              Search open pull requests
            </label>
            <input
              id="watchtower-search"
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Filter repo or PR title..."
              className="min-h-9 w-full rounded-md border border-subtle bg-surface px-3 py-1.5 text-xs text-fg placeholder:text-fg-subtle sm:w-64"
            />
          </div>
        </div>
      </section>

      <section className="py-8" aria-labelledby="watchtower-list-heading">
        <h2
          id="watchtower-list-heading"
          className="mb-6 text-lg font-medium tracking-tight text-fg"
        >
          Tracked Pull Requests ({visiblePrs.length})
        </h2>

        {prs.length === 0 ? (
          <div className="rounded-lg border border-subtle bg-elevated/40 p-8 text-sm text-fg-muted">
            No open pull requests recorded in this snapshot. Set{" "}
            <code className="font-mono-tight">OPENFIRE_GITHUB_USER</code> (or run{" "}
            <code className="font-mono-tight">openfire prs --author &lt;handle&gt;</code>)
            to inspect open PRs.
          </div>
        ) : visiblePrs.length === 0 ? (
          <div className="rounded-lg border border-subtle bg-elevated/40 p-8 text-sm text-fg-muted">
            No open pull requests match the active category or search filter.
          </div>
        ) : (
          <ul className="divide-y divide-[var(--border)] border-y border-subtle">
            {visiblePrs.map((pr) => {
              const badge = categoryBadge(pr.category);
              return (
                <li key={`${pr.repo}#${pr.number}`} className="py-7">
                  <article className="flex flex-col gap-5 lg:flex-row lg:gap-8">
                    <div className="shrink-0 space-y-2 lg:w-52">
                      <div className="flex flex-wrap items-center gap-2">
                        <span
                          className={`rounded-full border px-2 py-0.5 font-mono-tight text-[10px] font-medium tracking-wider ${badge.className}`}
                        >
                          {badge.label}
                        </span>
                        {pr.isDraft && (
                          <span className="rounded border border-subtle px-2 py-0.5 font-mono-tight text-[10px] uppercase text-fg-subtle">
                            Draft
                          </span>
                        )}
                      </div>

                      <p className="font-mono-tight text-xs text-fg">
                        {pr.repo}#{pr.number}
                      </p>

                      <p className="font-mono-tight text-[11px] text-fg-muted tabular-nums">
                        Mergeable: {pr.mergeable.toLowerCase()} ({pr.mergeStateStatus.toLowerCase()})
                      </p>

                      <p className="font-mono-tight text-[11px] text-fg-subtle tabular-nums">
                        Threads: {pr.unresolvedThreads} unresolved · Checks:{" "}
                        {pr.passingChecksCount} passing
                      </p>
                    </div>

                    <div className="min-w-0 flex-1">
                      <h3 className="text-lg font-normal tracking-tight text-fg sm:text-xl">
                        <a
                          href={pr.url}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="inline-flex items-baseline gap-1.5 underline-offset-4 hover:underline"
                        >
                          <span>{pr.title}</span>
                          {EXTERNAL_ARROW}
                        </a>
                      </h3>

                      <ul
                        className="mt-3 space-y-1 border-l-2 border-subtle pl-3 text-xs text-fg-muted"
                        aria-label="Actionability signals"
                      >
                        {pr.actionReasons.map((reason) => (
                          <li key={reason}>{reason}</li>
                        ))}
                      </ul>

                      {pr.failingChecks.length > 0 && (
                        <div className="mt-4 flex flex-wrap gap-2">
                          {pr.failingChecks.map((check) => (
                            <a
                              key={check.name}
                              href={check.url ?? pr.url}
                              target="_blank"
                              rel="noopener noreferrer"
                              className="inline-flex items-center gap-1 rounded border border-red-600/35 bg-red-500/10 px-2.5 py-1 font-mono-tight text-[11px] text-red-700 dark:text-red-300"
                            >
                              Fail: {check.name}
                              {EXTERNAL_ARROW}
                            </a>
                          ))}
                        </div>
                      )}

                      {pr.actionRequiredWorkflows.length > 0 && (
                        <div className="mt-3 flex flex-wrap gap-2">
                          {pr.actionRequiredWorkflows.map((wf) => (
                            <a
                              key={wf.name}
                              href={wf.url ?? pr.url}
                              target="_blank"
                              rel="noopener noreferrer"
                              className="inline-flex items-center gap-1 rounded border border-subtle bg-elevated px-2.5 py-1 font-mono-tight text-[11px] text-fg-muted hover:border-fg hover:text-fg"
                            >
                              Awaiting Maintainer Approval: {wf.name}
                              {EXTERNAL_ARROW}
                            </a>
                          ))}
                        </div>
                      )}
                    </div>
                  </article>
                </li>
              );
            })}
          </ul>
        )}
      </section>
    </div>
  );
}
