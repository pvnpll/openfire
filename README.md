# OpenFire

Pre-checked open-source issue discovery, open PR action watchtower, and portfolio contribution exporter built with **Rust** + **Next.js** for `$0` zero-database hosting on **Vercel**.

## Architecture

- `crates/core` (`openfire-core`): Env-first config resolution, async REST + GraphQL GitHub client with per-run request coalescing, Rule-4 pre-check policy engine, merge-velocity scorer, PR watchtower classifier, and portfolio exporter.
- `crates/cli` (`openfire`): Native Rust CLI (`scan`, `check`, `prs`, `export-merged`, `snapshot`).
- `services/api` (`openfire-api`): Vercel Rust Runtime (`vercel_runtime` v2) serverless handler at `/api/check`.
- `apps/web` (`@openfire/web`): Next.js 16 + Tailwind v4 monochrome workbench reading `data/snapshot.json`:
  - `/` — **Issue Radar** (stack/watchlist filters, sorting, Rule-4 evidence badges, Copy Agent Brief, searchable Filtered Out audit)
  - `/prs` — **PR Watchtower** (`Needs Action` vs `Ready to Merge` vs `Waiting`, keeping `action_required` CI approval gates separate)
  - `/export` — **Portfolio Export** (TypeScript / JSON export matching `OpenSourceContribution`)
  - `/inspect` — **Live Pre-Check** calling `POST /api/check`

## Environment Configuration

Copy `.env.example` to `.env.local` (or export variables in your shell / Vercel / GitHub Actions):

```bash
cp .env.example .env.local
```

Set:

- `GITHUB_TOKEN` (required for live GitHub queries and `/api/check`): Kept strictly server-side / local CLI only.
- `OPENFIRE_GITHUB_USER` (required for `prs` / `export-merged`): Target contributor handle (`--author` can override per CLI invocation).
- `OPENFIRE_WATCHLIST` (optional): Comma-separated `owner/repo` list overriding default watchlist.

## Local CLI Commands

```bash
# Discover Ready candidates + show filtered audit traps
cargo run -p openfire-cli -- scan --show-filtered

# Check a single GitHub issue URL or shorthand reference
cargo run -p openfire-cli -- check https://github.com/apache/hop/issues/9820

# Inspect actionable open PRs for your configured user
cargo run -p openfire-cli -- prs --actionable

# Export merged external PRs as TypeScript or JSON
cargo run -p openfire-cli -- export-merged --format ts

# Refresh the web snapshot JSON
cargo run -p openfire-cli -- snapshot --out apps/web/data/snapshot.json
```

## GitHub Actions Snapshot Refresh

[`.github/workflows/refresh-snapshot.yml`](.github/workflows/refresh-snapshot.yml) refreshes `apps/web/data/snapshot.json` every 6 hours using GitHub Actions. Set repository variable `OPENFIRE_GITHUB_USER` (and optional `OPENFIRE_WATCHLIST`) in **Settings → Secrets and variables → Actions → Variables** if you want Watchtower and Merged Exports included in automated runs.

## Vercel Deployment (Services Beta)

[`vercel.json`](vercel.json) configures **Vercel Services** (in Beta on all plans) to deploy `apps/web` alongside `services/api/api/check.rs` (`vercel_runtime` v2) under a single domain:

1. Connect the repository in Vercel.
2. Add `GITHUB_TOKEN` in **Project Settings → Environment Variables** if you want `/inspect` (`POST /api/check`) live on deployed URLs.
3. Deploy with `vercel` (or git push). No hosted database is required.

## Verification

```bash
pnpm lint
pnpm test
pnpm build
```
