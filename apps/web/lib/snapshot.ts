import fs from "node:fs";
import path from "node:path";
import type { RadarSnapshot } from "./types";

const EMPTY_SNAPSHOT: RadarSnapshot = {
  schemaVersion: 1,
  generatedAt: "1970-01-01T00:00:00Z",
  author: null,
  watchlist: [],
  summary: {
    readyCount: 0,
    filteredCount: 0,
    openPrsCount: 0,
    needsActionPrsCount: 0,
    mergedExportCount: 0,
  },
  readyIssues: [],
  filteredOut: [],
  watchtower: [],
  mergedExports: [],
};

/** Loads the static snapshot bundled at `apps/web/data/snapshot.json` on the server. */
export function loadRadarSnapshot(): RadarSnapshot {
  const snapshotPath = path.join(process.cwd(), "data", "snapshot.json");
  if (!fs.existsSync(snapshotPath)) {
    return EMPTY_SNAPSHOT;
  }

  try {
    const raw = fs.readFileSync(snapshotPath, "utf8");
    const parsed = JSON.parse(raw) as Partial<RadarSnapshot>;
    return {
      ...EMPTY_SNAPSHOT,
      ...parsed,
      summary: {
        ...EMPTY_SNAPSHOT.summary,
        ...(parsed.summary ?? {}),
      },
      watchlist: Array.isArray(parsed.watchlist) ? parsed.watchlist : [],
      readyIssues: Array.isArray(parsed.readyIssues) ? parsed.readyIssues : [],
      filteredOut: Array.isArray(parsed.filteredOut) ? parsed.filteredOut : [],
      watchtower: Array.isArray(parsed.watchtower) ? parsed.watchtower : [],
      mergedExports: Array.isArray(parsed.mergedExports)
        ? parsed.mergedExports
        : [],
    };
  } catch {
    return EMPTY_SNAPSHOT;
  }
}
