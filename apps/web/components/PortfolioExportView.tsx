"use client";

import { useMemo, useState } from "react";
import {
  toContributionsJson,
  toContributionsTypeScript,
} from "@/lib/format-contributions";
import type { ExportedContribution } from "@/lib/types";

type ExportFormat = "ts" | "json";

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

export function PortfolioExportView({
  items,
  author,
  generatedAt,
}: {
  items: ExportedContribution[];
  author: string | null;
  generatedAt: string;
}) {
  const [format, setFormat] = useState<ExportFormat>("ts");
  const [copiedSlug, setCopiedSlug] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState("");

  const fullSnippet = useMemo(
    () =>
      format === "ts"
        ? toContributionsTypeScript(items)
        : toContributionsJson(items),
    [format, items]
  );

  async function copyText(text: string, key: string, message: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedSlug(key);
      setAnnouncement(message);
      window.setTimeout(() => {
        setCopiedSlug((prev) => (prev === key ? null : prev));
      }, 2000);
    } catch {
      setAnnouncement("Clipboard copy blocked by browser permissions.");
    }
  }

  return (
    <div className="mx-auto max-w-6xl px-5 py-10 sm:px-8 sm:py-12">
      <div role="status" aria-live="polite" className="visually-hidden">
        {announcement}
      </div>

      <section className="border-b border-subtle pb-8">
        <p className="font-mono-tight text-[11px] uppercase tracking-[0.18em] text-fg-subtle">
          Merged External Contribution Sync
        </p>
        <div className="mt-3 flex flex-col justify-between gap-4 md:flex-row md:items-end">
          <div className="max-w-2xl">
            <h1 className="text-3xl font-light tracking-tight text-fg sm:text-4xl">
              Portfolio Export
            </h1>
            <p className="mt-2.5 text-sm leading-relaxed text-fg-muted">
              Structured TypeScript and JSON exports derived from merged
              external pull requests, matching the{" "}
              <code className="font-mono-tight">OpenSourceContribution</code>{" "}
              portfolio schema.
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

      <section className="border-b border-subtle py-6">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2" role="group" aria-label="Export format">
            <button
              type="button"
              aria-pressed={format === "ts"}
              onClick={() => setFormat("ts")}
              className={`min-h-9 rounded-md border px-3 py-1.5 text-xs transition-colors ${
                format === "ts"
                  ? "border-fg bg-fg font-medium text-on-fg"
                  : "border-subtle bg-surface text-fg-muted hover:text-fg"
              }`}
            >
              TypeScript (`contributions.ts`)
            </button>
            <button
              type="button"
              aria-pressed={format === "json"}
              onClick={() => setFormat("json")}
              className={`min-h-9 rounded-md border px-3 py-1.5 text-xs transition-colors ${
                format === "json"
                  ? "border-fg bg-fg font-medium text-on-fg"
                  : "border-subtle bg-surface text-fg-muted hover:text-fg"
              }`}
            >
              JSON
            </button>
          </div>

          {items.length > 0 && (
            <button
              type="button"
              onClick={() =>
                copyText(
                  fullSnippet,
                  "all",
                  `Copied all ${items.length} exported contribution entries`
                )
              }
              className="inline-flex min-h-9 items-center rounded-md border border-fg bg-fg px-3.5 py-1.5 text-xs font-medium text-on-fg transition-opacity hover:opacity-90"
            >
              {copiedSlug === "all" ? "Copied Export" : "Copy Full Export"}
            </button>
          )}
        </div>
      </section>

      <section className="py-8" aria-labelledby="exported-items-heading">
        <h2
          id="exported-items-heading"
          className="mb-6 text-lg font-medium tracking-tight text-fg"
        >
          Merged External Contributions ({items.length})
        </h2>

        {items.length === 0 ? (
          <div className="rounded-lg border border-subtle bg-elevated/40 p-8 text-sm text-fg-muted">
            No merged external PRs recorded yet. Set{" "}
            <code className="font-mono-tight">OPENFIRE_GITHUB_USER</code> or run{" "}
            <code className="font-mono-tight">
              openfire export-merged --author &lt;handle&gt; --format ts
            </code>{" "}
            to export merged PRs.
          </div>
        ) : (
          <>
            <ul className="divide-y divide-[var(--border)] border-y border-subtle">
              {items.map((item) => {
                const entrySnippet =
                  format === "ts"
                    ? toContributionsTypeScript([item])
                    : toContributionsJson([item]);
                const copied = copiedSlug === item.slug;

                return (
                  <li key={item.slug} className="py-7">
                    <article className="flex flex-col gap-5 lg:flex-row lg:gap-8">
                      <div className="shrink-0 space-y-2 lg:w-52">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="rounded-full border border-emerald-600/35 bg-emerald-500/10 px-2 py-0.5 font-mono-tight text-[10px] font-medium tracking-wider text-emerald-700 dark:text-emerald-300">
                            MERGED
                          </span>
                          <time
                            dateTime={item.mergedAt}
                            className="font-mono-tight text-xs text-fg-subtle tabular-nums"
                          >
                            {item.mergedAtLabel}
                          </time>
                        </div>

                        <p className="font-mono-tight text-xs text-fg">
                          {item.repo}
                        </p>
                        <p className="font-mono-tight text-[11px] text-fg-muted">
                          {item.language} · {item.license}
                        </p>
                        <p className="font-mono-tight text-[11px] text-fg-subtle tabular-nums">
                          +{item.stats.additions} / -{item.stats.deletions} (
                          {item.stats.changedFiles} files)
                        </p>
                      </div>

                      <div className="min-w-0 flex-1 space-y-3">
                        <h3 className="text-lg font-normal tracking-tight text-fg sm:text-xl">
                          <a
                            href={item.prUrl}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="inline-flex items-baseline gap-1.5 underline-offset-4 hover:underline"
                          >
                            <span>{item.prTitle}</span>
                            {EXTERNAL_ARROW}
                          </a>
                        </h3>

                        <p className="text-sm leading-relaxed text-fg-muted">
                          {item.summary}
                        </p>

                        <p className="font-mono-tight text-xs text-fg-subtle">
                          {item.reviewedBy} · Commit{" "}
                          <a
                            href={item.commitUrl}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="underline underline-offset-4 hover:text-fg"
                          >
                            {item.commitSha}
                          </a>
                        </p>

                        <div className="flex flex-wrap items-center gap-2 pt-1">
                          <button
                            type="button"
                            onClick={() =>
                              copyText(
                                entrySnippet,
                                item.slug,
                                `Copied ${item.repo}#${item.prNumber} export snippet`
                              )
                            }
                            className="min-h-9 rounded-md border border-subtle px-3 py-1.5 text-xs text-fg transition-colors hover:border-fg"
                          >
                            {copied ? "Copied Entry" : "Copy Entry Snippet"}
                          </button>
                        </div>
                      </div>
                    </article>
                  </li>
                );
              })}
            </ul>

            <div className="mt-8">
              <h3 className="mb-3 font-mono-tight text-xs uppercase tracking-wider text-fg-subtle">
                Generated {format.toUpperCase()} Output
              </h3>
              <pre className="max-h-96 overflow-auto rounded-lg border border-subtle bg-elevated p-4 font-mono-tight text-xs leading-relaxed text-fg">
                <code>{fullSnippet}</code>
              </pre>
            </div>
          </>
        )}
      </section>
    </div>
  );
}
