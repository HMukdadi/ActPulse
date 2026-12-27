import type { Run } from "../types";

export type Checks = "passed" | "failed" | "running" | "none";

/** What the latest run of each workflow and trigger on this commit adds up to. */
export function checksOf(headSha: string, runs: Run[]): Checks {
  const latest = new Map<string, Run>();
  for (const run of runs) {
    // A skipped run checked nothing, so it does not replace one that did.
    if (run.headSha !== headSha || run.conclusion === "skipped") continue;
    // A push and a pull request run of one workflow are separate checks.
    const check = `${run.workflowId} ${run.event}`;
    const kept = latest.get(check);
    if (!kept || Date.parse(run.startedAt) > Date.parse(kept.startedAt)) latest.set(check, run);
  }
  const all = [...latest.values()];
  if (all.some((r) => r.status === "completed" && (r.conclusion === "failure" || r.conclusion === "timedOut"))) return "failed";
  if (all.some((r) => r.status !== "completed")) return "running";
  return all.some((r) => r.conclusion === "success") ? "passed" : "none";
}
