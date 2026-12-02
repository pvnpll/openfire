import { execFile } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { promisify } from "node:util";
import { NextResponse } from "next/server";

const execFileAsync = promisify(execFile);

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

function resolveRepoRoot(): string {
  const cwd = process.cwd();
  if (fs.existsSync(path.join(cwd, "Cargo.toml")) && fs.existsSync(path.join(cwd, "crates"))) {
    return cwd;
  }
  const twoUp = path.resolve(cwd, "..", "..");
  if (
    fs.existsSync(path.join(twoUp, "Cargo.toml")) &&
    fs.existsSync(path.join(twoUp, "crates"))
  ) {
    return twoUp;
  }
  return cwd;
}

function readEnvFileToken(filePath: string): string | null {
  if (!fs.existsSync(filePath)) {
    return null;
  }
  try {
    const content = fs.readFileSync(filePath, "utf8");
    for (const rawLine of content.split(/\r?\n/)) {
      const trimmed = rawLine.trim();
      if (!trimmed || trimmed.startsWith("#")) {
        continue;
      }
      const line = trimmed.startsWith("export ")
        ? trimmed.slice("export ".length).trimStart()
        : trimmed;
      const eqIdx = line.indexOf("=");
      if (eqIdx <= 0) {
        continue;
      }
      const key = line.slice(0, eqIdx).trim();
      if (key !== "GITHUB_TOKEN") {
        continue;
      }
      let val = line.slice(eqIdx + 1).trim();
      if (
        (val.startsWith('"') && val.endsWith('"')) ||
        (val.startsWith("'") && val.endsWith("'"))
      ) {
        val = val.slice(1, -1).trim();
      }
      if (val.length > 0) {
        return val;
      }
    }
  } catch {
    return null;
  }
  return null;
}

function hasConfiguredGitHubToken(repoRoot: string): boolean {
  if (typeof process.env.GITHUB_TOKEN === "string" && process.env.GITHUB_TOKEN.trim().length > 0) {
    return true;
  }
  return Boolean(
    readEnvFileToken(path.join(repoRoot, ".env.local")) ??
      readEnvFileToken(path.join(repoRoot, ".env"))
  );
}

function resolveOpenFireCommand(repoRoot: string): { cmd: string; prefixArgs: string[] } {
  const debugBin = path.join(repoRoot, "target", "debug", "openfire");
  const releaseBin = path.join(repoRoot, "target", "release", "openfire");
  if (fs.existsSync(releaseBin)) {
    return { cmd: releaseBin, prefixArgs: [] };
  }
  if (fs.existsSync(debugBin)) {
    return { cmd: debugBin, prefixArgs: [] };
  }
  return {
    cmd: "cargo",
    prefixArgs: ["run", "-q", "-p", "openfire-cli", "--"],
  };
}

function isValidIssueTarget(raw: string): boolean {
  const trimmed = raw.trim();
  return /^(?:https?:\/\/github\.com\/[^/\s]+\/[^/\s]+\/issues\/\d+(?:[#?].*)?|[^/\s]+\/[^/\s]+#\d+)$/i.test(
    trimmed
  );
}

export async function GET() {
  const repoRoot = resolveRepoRoot();
  const configured = hasConfiguredGitHubToken(repoRoot);
  return NextResponse.json(
    {
      service: "openfire-web-local",
      status: "ok",
      configured,
    },
    {
      status: 200,
      headers: { "cache-control": "no-store" },
    }
  );
}

export async function POST(request: Request) {
  let body: { url?: unknown };
  try {
    body = (await request.json()) as { url?: unknown };
  } catch {
    return NextResponse.json(
      {
        error:
          'Invalid JSON body. Expected {"url": "https://github.com/owner/repo/issues/123"}.',
        code: "invalid_json",
      },
      { status: 400 }
    );
  }

  const target = typeof body.url === "string" ? body.url.trim() : "";
  if (!target || !isValidIssueTarget(target)) {
    return NextResponse.json(
      {
        configured: true,
        error:
          "Expected a GitHub issue URL (https://github.com/owner/repo/issues/123) or owner/repo#123.",
        code: "invalid_issue_url",
      },
      { status: 400 }
    );
  }

  const repoRoot = resolveRepoRoot();
  if (!hasConfiguredGitHubToken(repoRoot)) {
    return NextResponse.json(
      {
        configured: false,
        code: "missing_github_token",
        error:
          "Live inspection requires GITHUB_TOKEN in .env.local (or Vercel Environment Variables). Copy .env.example to .env.local and add your token, then retry.",
      },
      { status: 503 }
    );
  }

  const { cmd, prefixArgs } = resolveOpenFireCommand(repoRoot);
  const cargoBinDir = process.env.HOME ? path.join(process.env.HOME, ".cargo", "bin") : "";
  const envPath = cargoBinDir
    ? `${cargoBinDir}${path.delimiter}${process.env.PATH ?? ""}`
    : process.env.PATH;

  try {
    const { stdout } = await execFileAsync(
      cmd,
      [...prefixArgs, "check", target, "--json"],
      {
        cwd: repoRoot,
        timeout: 30_000,
        maxBuffer: 2 * 1024 * 1024,
        env: {
          ...process.env,
          PATH: envPath,
        },
      }
    );

    const parsed = JSON.parse(stdout) as { issue?: unknown; preCheck?: unknown };
    return NextResponse.json(
      {
        configured: true,
        issue: parsed.issue,
        preCheck: parsed.preCheck,
      },
      { status: 200, headers: { "cache-control": "no-store" } }
    );
  } catch (error) {
    const err = error as { stderr?: string; message?: string };
    const stderr = (err.stderr ?? err.message ?? "Rust CLI execution failed").trim();
    const status = stderr.includes("404") || stderr.toLowerCase().includes("not found")
      ? 404
      : stderr.includes("401") || stderr.toLowerCase().includes("unauthorized")
        ? 401
        : 502;
    return NextResponse.json(
      {
        configured: true,
        code: "check_failed",
        error: stderr.replace(/^error:\s*/i, ""),
      },
      { status }
    );
  }
}
