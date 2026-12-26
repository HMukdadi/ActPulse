import type { Run, RunView } from "./types";

export type Status = "failed" | "running" | "passed" | "other";

export function statusOf(run: Run): { kind: Status; name: string } {
  switch (run.status) {
    case "queued": return { kind: "running", name: "Queued" };
    case "waiting": return { kind: "running", name: "Waiting for approval" };
    case "inProgress": return { kind: "running", name: "Running" };
  }
  switch (run.conclusion) {
    case "failure": return { kind: "failed", name: "Failed" };
    case "timedOut": return { kind: "failed", name: "Timed out" };
    case "success": return { kind: "passed", name: "Passed" };
    case "cancelled": return { kind: "other", name: "Cancelled" };
    case "skipped": return { kind: "other", name: "Skipped" };
    default: return { kind: "other", name: "Finished" };
  }
}

export function streakLabel({ count, capped }: RunView["streak"]): string {
  if (count === 0) return "";
  if (count === 1) return "first failure";
  return `failed ${count}${capped ? "+" : ""} times`;
}

export function ago(iso: string, now: number): string {
  const seconds = Math.max(0, Math.round((now - Date.parse(iso)) / 1000));
  if (seconds < 60) return `${seconds}s ago`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)} h ago`;
  return `${Math.floor(seconds / 86400)} d ago`;
}

/** The time of day, with the date unless it is today. */
export function clock(iso: string, now: number): string {
  const at = new Date(iso);
  const time = at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
  return at.toDateString() === new Date(now).toDateString() ? time : `${at.toLocaleDateString()} ${time}`;
}

export function elapsed(iso: string, now: number): string {
  const seconds = Math.max(0, Math.round((now - Date.parse(iso)) / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** The name without its owner, unless two watched repos would then look the same. */
export function repoLabel(repo: string, all: string[]): string {
  const short = (full: string) => full.slice(full.indexOf("/") + 1);
  return all.some((other) => other !== repo && short(other) === short(repo)) ? repo : short(repo);
}
