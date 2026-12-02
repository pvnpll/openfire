"use client";

import { useEffect, useId, useState } from "react";
import { buildAgentBrief } from "@/lib/agent-brief";
import type {
  CandidateIssue,
  PreCheckResult,
  PreCheckVerdict,
} from "@/lib/types";

interface ApiCheckResponse {
  configured?: boolean;
  code?: string;
  error?: string;
  issue?: {
    repo: string;
    number: number;
    title: string;
    htmlUrl: string;
    state: "OPEN" | "CLOSED";
    labels: string[];
    body: string;
    createdAt: string;
    updatedAt: string;
    commentsCount: number;
  };
  preCheck?: PreCheckResult;
}

const ISSUE_PATTERN =
  "https?://github\\.com/[^/\\s]+/[^/\\s]+/issues/\\d+([#?].*)?|[^/\\s]+/[^/\\s]+#\\d+";

function formatVerdictStyle(verdict: PreCheckVerdict): string {
  switch (verdict) {
    case "ready":
      return "border-emerald-600/35 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300";
    case "has_pr":
    case "claimed":
      return "border-amber-600/35 bg-amber-500/10 text-amber-800 dark:text-amber-300";
    case "blocked":
      return "border-red-600/35 bg-red-500/10 text-red-700 dark:text-red-300";
    case "gated":
      return "border-subtle bg-elevated text-fg-muted";
  }
}

function toCandidateForBrief(
  issue: NonNullable<ApiCheckResponse["issue"]>,
  preCheck: PreCheckResult
): CandidateIssue {
  return {
    id: `${issue.repo.toLowerCase()}#${issue.number}`,
    repo: issue.repo,
    number: issue.number,
    title: issue.title,
    url: issue.htmlUrl,
    state: issue.state,
    createdAt: issue.createdAt,
    updatedAt: issue.updatedAt,
    labels: issue.labels,
    commentsCount: issue.commentsCount,
    stack: "watchlist",
    inWatchlist: false,
    reproSummary: issue.body.trim().slice(0, 180) || issue.title,
    preCheck,
    velocity: {
      recentExternalMergedCount: 0,
      recentSampleSize: 0,
      medianMergeHours: null,
    },
    score: {
      velocity: 0,
      actionability: 0,
      repoHealth: 0,
      stackFit: 0,
      total: 0,
    },
  };
}

export function LivePreCheckView({
  initialUrl = "",
}: {
  initialUrl?: string;
}) {
  const inputId = useId();
  const hintId = useId();
  const errorId = useId();

  const [url, setUrl] = useState(initialUrl);
  const [interacted, setInteracted] = useState(false);
  const [clientError, setClientError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [result, setResult] = useState<ApiCheckResponse | null>(null);
  const [apiError, setApiError] = useState<{
    message: string;
    code?: string;
  } | null>(null);
  const [tokenConfigured, setTokenConfigured] = useState<boolean | null>(null);
  const [copied, setCopied] = useState(false);
  const [announcement, setAnnouncement] = useState("");

  useEffect(() => {
    let active = true;
    fetch("/api/check", { method: "GET" })
      .then(async (res) => {
        if (!active || !res.ok) {
          return;
        }
        const data = (await res.json()) as { configured?: boolean };
        if (typeof data.configured === "boolean") {
          setTokenConfigured(data.configured);
        }
      })
      .catch(() => {
        // Ignore network errors when running pure static frontend without Rust service
      });
    return () => {
      active = false;
    };
  }, []);

  function validateTarget(value: string): string | null {
    const trimmed = value.trim();
    if (!trimmed) {
      return "Enter a GitHub issue URL or owner/repo#number reference.";
    }
    if (!new RegExp(`^(?:${ISSUE_PATTERN})$`, "i").test(trimmed)) {
      return "Expected https://github.com/owner/repo/issues/123 (pull request URLs are not issue URLs).";
    }
    return null;
  }

  async function handleSubmit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setInteracted(true);
    setApiError(null);
    setResult(null);
    const validationErr = validateTarget(url);
    setClientError(validationErr);
    if (validationErr) {
      setAnnouncement(validationErr);
      document.getElementById(inputId)?.focus();
      return;
    }

    if (tokenConfigured === false) {
      const msg =
        "Live GitHub inspection requires GITHUB_TOKEN in .env.local (or Vercel Environment Variables). Copy .env.example to .env.local, add GITHUB_TOKEN, and reload.";
      setApiError({
        code: "missing_github_token",
        message: msg,
      });
      setAnnouncement(msg);
      return;
    }

    setLoading(true);

    try {
      const response = await fetch("/api/check", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ url: url.trim() }),
      });

      const contentType = response.headers.get("content-type") ?? "";
      if (!contentType.includes("application/json")) {
        setApiError({
          code: `http_${response.status}`,
          message:
            response.status === 404
              ? "Live /api/check Rust service is unavailable in standalone Next.js dev mode. Run `vercel dev` or use `openfire check <issue-url>` in your terminal."
              : `Unexpected server response (HTTP ${response.status}).`,
        });
        return;
      }

      const payload = (await response.json()) as ApiCheckResponse;
      if (!response.ok) {
        if (payload.configured === false) {
          setTokenConfigured(false);
        }
        setApiError({
          code: payload.code,
          message:
            payload.error ?? `Verification failed (HTTP ${response.status}).`,
        });
        setAnnouncement(payload.error ?? "Issue verification failed.");
        return;
      }

      setTokenConfigured(true);
      setResult(payload);
      if (payload.preCheck) {
        setAnnouncement(
          `Pre-check verdict: ${payload.preCheck.verdict.toUpperCase()}`
        );
      }
    } catch {
      setApiError({
        code: "network_error",
        message:
          "Failed to contact /api/check. Verify your deployment or run `openfire check` locally.",
      });
      setAnnouncement("Failed to reach live check endpoint.");
    } finally {
      setLoading(false);
    }
  }

  async function handleCopyBrief() {
    if (!result?.issue || !result?.preCheck) {
      return;
    }
    const brief = buildAgentBrief(
      toCandidateForBrief(result.issue, result.preCheck)
    );
    try {
      await navigator.clipboard.writeText(brief);
      setCopied(true);
      setAnnouncement("Copied verified Agent Brief to clipboard.");
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      setAnnouncement("Clipboard write blocked.");
    }
  }

  const showClientError = interacted && clientError !== null;
  const describedBy = showClientError ? `${hintId} ${errorId}` : hintId;

  return (
    <div className="mx-auto max-w-4xl px-5 py-10 sm:px-8 sm:py-12">
      <div role="status" aria-live="polite" className="visually-hidden">
        {announcement}
      </div>

      <section className="border-b border-subtle pb-8">
        <p className="font-mono-tight text-[11px] uppercase tracking-[0.18em] text-fg-subtle">
          On-Demand Vercel Rust Runtime Check
        </p>
        <div className="mt-3 flex flex-col justify-between gap-4 sm:flex-row sm:items-end">
          <div>
            <h1 className="text-3xl font-light tracking-tight text-fg sm:text-4xl">
              Live Issue Pre-Check
            </h1>
            <p className="mt-2.5 text-sm leading-relaxed text-fg-muted">
              Runs the <code className="font-mono-tight">openfire-core</code>{" "}
              Rule-4 audit on any public GitHub issue via{" "}
              <code className="font-mono-tight">POST /api/check</code>.
            </p>
          </div>
          {tokenConfigured !== null && (
            <span className="rounded border border-subtle bg-elevated px-3 py-1.5 font-mono-tight text-xs text-fg-muted">
              API Token: {tokenConfigured ? "Configured" : "Not configured"}
            </span>
          )}
        </div>
      </section>

      <section className="py-8">
        {tokenConfigured === false && !apiError && (
          <div className="mb-6 rounded-lg border border-subtle bg-elevated/60 p-4 text-xs text-fg-muted">
            <p className="font-mono-tight font-medium text-fg">
              GITHUB_TOKEN not configured
            </p>
            <p className="mt-1 leading-relaxed">
              Copy <code className="font-mono-tight">.env.example</code> to{" "}
              <code className="font-mono-tight">.env.local</code> and add{" "}
              <code className="font-mono-tight">GITHUB_TOKEN</code> (or configure
              it in Vercel Environment Variables) to enable live Rule-4 checks.
            </p>
          </div>
        )}

        <form onSubmit={handleSubmit} noValidate className="space-y-4">
          <div>
            <label
              htmlFor={inputId}
              className="block text-xs font-medium uppercase tracking-wider text-fg"
            >
              GitHub Issue URL or Slug
            </label>
            <span
              id={hintId}
              className="mt-1 block font-mono-tight text-xs text-fg-subtle"
            >
              Format: https://github.com/owner/repo/issues/123 or owner/repo#123
            </span>

            <div className="mt-2.5 flex flex-col gap-2.5 sm:flex-row">
              <input
                id={inputId}
                type="text"
                required
                value={url}
                aria-invalid={showClientError ? "true" : "false"}
                aria-describedby={describedBy}
                onChange={(e) => {
                  const next = e.target.value;
                  setUrl(next);
                  setApiError(null);
                  if (interacted) {
                    setClientError(validateTarget(next));
                  }
                }}
                onBlur={() => {
                  if (url.trim().length > 0 || interacted) {
                    setInteracted(true);
                    setClientError(validateTarget(url));
                  }
                }}
                placeholder="https://github.com/apache/hop/issues/9820"
                className="min-h-10 flex-1 rounded-md border border-subtle bg-surface px-3.5 py-2 font-mono-tight text-xs text-fg placeholder:text-fg-subtle"
              />
              <button
                type="submit"
                disabled={loading}
                className="min-h-10 rounded-md border border-fg bg-fg px-5 py-2 text-xs font-medium text-on-fg transition-opacity hover:opacity-90 disabled:opacity-50"
              >
                {loading ? "Inspecting..." : "Run Pre-Check"}
              </button>
            </div>

            {showClientError && (
              <p
                id={errorId}
                className="mt-2 font-mono-tight text-xs text-red-700 dark:text-red-300"
              >
                Error: {clientError}
              </p>
            )}
          </div>
        </form>

        {apiError && (
          <div
            role="alert"
            className="mt-6 rounded-lg border border-red-600/35 bg-red-500/10 p-5 text-xs text-red-800 dark:text-red-200"
          >
            <p className="font-mono-tight font-medium">
              Live check unavailable ({apiError.code ?? "error"})
            </p>
            <p className="mt-1.5 leading-relaxed">{apiError.message}</p>
            {url.trim() && (
              <p className="mt-3 font-mono-tight text-[11px] opacity-90">
                CLI equivalent: openfire check {url.trim()}
              </p>
            )}
          </div>
        )}

        {result?.issue && result.preCheck && (
          <article className="mt-8 rounded-lg border border-subtle bg-elevated/40 p-6 space-y-5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex flex-wrap items-center gap-2.5">
                <span
                  className={`rounded-full border px-2.5 py-0.5 font-mono-tight text-xs font-medium ${formatVerdictStyle(
                    result.preCheck.verdict
                  )}`}
                >
                  {result.preCheck.verdict.toUpperCase()}
                </span>
                <span className="font-mono-tight text-xs text-fg-muted">
                  {result.issue.repo}#{result.issue.number}
                </span>
              </div>
              {result.preCheck.verdict === "ready" ? (
                <button
                  type="button"
                  onClick={handleCopyBrief}
                  className="min-h-9 rounded-md border border-fg bg-fg px-3.5 py-1.5 text-xs font-medium text-on-fg"
                >
                  {copied ? "Copied Agent Brief" : "Copy Agent Brief"}
                </button>
              ) : (
                <span className="font-mono-tight text-xs text-fg-subtle">
                  Not ready for agent handoff
                </span>
              )}
            </div>

            <div>
              <h2 className="text-xl font-normal tracking-tight text-fg">
                <a
                  href={result.issue.htmlUrl}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="underline underline-offset-4"
                >
                  {result.issue.title}
                </a>
              </h2>
              <p className="mt-1 font-mono-tight text-xs text-fg-muted">
                PR Policy: {result.preCheck.policy.pullRequestCreationPolicy} ·
                Stars: {result.preCheck.policy.stars.toLocaleString("en-US")} ·
                License: {result.preCheck.policy.license ?? "Unspecified"}
              </p>
            </div>

            <div>
              <h3 className="font-mono-tight text-[11px] uppercase tracking-wider text-fg-subtle">
                Rule-4 Verification Reasons
              </h3>
              <ul className="mt-2 space-y-1 border-l-2 border-subtle pl-3 text-xs text-fg-muted">
                {result.preCheck.reasons.map((reason) => (
                  <li key={reason}>{reason}</li>
                ))}
              </ul>
            </div>

            {result.preCheck.claimSignals.length > 0 && (
              <div>
                <h3 className="font-mono-tight text-[11px] uppercase tracking-wider text-fg-subtle">
                  Claim Signals
                </h3>
                <ul className="mt-2 space-y-1.5 text-xs text-fg-muted">
                  {result.preCheck.claimSignals.map((claim) => (
                    <li key={claim.url}>
                      <a
                        href={claim.url}
                        target="_blank"
                        rel="noopener noreferrer"
                        className="font-mono-tight underline underline-offset-4"
                      >
                        @{claim.author}
                      </a>
                      : &ldquo;{claim.excerpt}&rdquo;
                    </li>
                  ))}
                </ul>
              </div>
            )}

            {result.preCheck.competingPrs.length > 0 && (
              <div>
                <h3 className="font-mono-tight text-[11px] uppercase tracking-wider text-fg-subtle">
                  Competing Pull Requests
                </h3>
                <ul className="mt-2 space-y-1 text-xs text-fg-muted">
                  {result.preCheck.competingPrs.map((pr) => (
                    <li key={pr.number}>
                      <a
                        href={pr.url}
                        target="_blank"
                        rel="noopener noreferrer"
                        className="font-mono-tight underline underline-offset-4"
                      >
                        PR #{pr.number} ({pr.state})
                      </a>{" "}
                      by @{pr.author} — {pr.title}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </article>
        )}
      </section>
    </div>
  );
}
