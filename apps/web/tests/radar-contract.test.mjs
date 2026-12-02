import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";

test("snapshot.json satisfies OpenFire camelCase schema contract", () => {
  const snapshotPath = path.join(process.cwd(), "data", "snapshot.json");
  assert.equal(fs.existsSync(snapshotPath), true, "snapshot.json must exist");

  const parsed = JSON.parse(fs.readFileSync(snapshotPath, "utf8"));
  assert.equal(parsed.schemaVersion, 1);
  assert.ok(typeof parsed.generatedAt === "string" && parsed.generatedAt.length > 0);
  assert.ok(Array.isArray(parsed.readyIssues));
  assert.ok(Array.isArray(parsed.filteredOut));
  assert.ok(Array.isArray(parsed.watchtower));
  assert.ok(Array.isArray(parsed.mergedExports));
  assert.equal(parsed.summary.readyCount, parsed.readyIssues.length);
  assert.equal(parsed.summary.filteredCount, parsed.filteredOut.length);
  assert.equal(parsed.summary.openPrsCount, parsed.watchtower.length);
  assert.equal(parsed.summary.mergedExportCount, parsed.mergedExports.length);

  for (const issue of parsed.readyIssues) {
    assert.equal(issue.preCheck.verdict, "ready");
    assert.ok(typeof issue.reproSummary === "string" && issue.reproSummary.length > 0);
    assert.ok(issue.score.total >= 0 && issue.score.total <= 100);
  }

  for (const trap of parsed.filteredOut) {
    assert.notEqual(trap.preCheck.verdict, "ready");
    assert.ok(trap.preCheck.reasons.length > 0);
  }

  const waitingActionRequired = parsed.watchtower.find(
    (pr) => pr.actionRequiredWorkflows.length > 0
  );
  assert.ok(waitingActionRequired, "seed watchtower includes action_required example");
  assert.equal(waitingActionRequired.category, "waiting");
  assert.equal(waitingActionRequired.failingChecks.length, 0);

  for (const contrib of parsed.mergedExports) {
    assert.ok(contrib.prNumber > 0);
    assert.ok(contrib.commitSha.length >= 7);
    assert.ok(Array.isArray(contrib.files));
  }

  const vercelJsonPath = path.resolve(process.cwd(), "..", "..", "vercel.json");
  const vercelConfig = JSON.parse(fs.readFileSync(vercelJsonPath, "utf8"));
  assert.equal(vercelConfig.services.web.root, "apps/web");
  assert.equal(vercelConfig.services.api.root, "services/api");
  assert.equal(vercelConfig.services.api.entrypoint, "api/check.rs");
});
