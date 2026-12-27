// Mirrors the Rust structs sent over Tauri (serde camelCase).
export type RunStatus = "queued" | "waiting" | "inProgress" | "completed";
export type Conclusion = "success" | "failure" | "timedOut" | "cancelled" | "skipped" | "other";

export interface Run {
  id: number;
  attempt: number;
  repo: string;
  workflowId: number;
  workflow: string;
  branch: string;
  /** The commit it ran on. */
  headSha: string;
  /** What started it, such as `push` or `pull_request`. */
  event: string;
  status: RunStatus;
  conclusion: Conclusion | null;
  commitMessage: string;
  actor: string;
  url: string;
  createdAt: string;
  startedAt: string;
  updatedAt: string;
}

export interface RunView {
  run: Run;
  needsYou: boolean;
  streak: { count: number; capped: boolean };
  failedStep: string | null;
  /** GitHub never started it: the reason, or "" when that is not known. */
  refused: string | null;
  /** The user asked to be told when it ends. */
  belled: boolean;
  /** It takes much longer than usual. */
  slow: boolean;
}

export type Connection = { kind: "ok" | "signedOut" | "noRepos" | "offline" };

/** Why one account's repositories are not being checked. */
export type Problem = { kind: "signIn" } | { kind: "rateLimited"; until: string };

export interface Account {
  id: string;
  name: string;
  source: "gh" | "token";
}

export interface Listing {
  repos: { name: string; accounts: string[]; default: string }[];
  failed: { account: string; message: string }[];
}

export interface Snapshot {
  runs: RunView[];
  connection: Connection;
  repoErrors: { repo: string; message: string }[];
  accounts: { id: string; name: string; problem: Problem | null }[];
  /** Which account reads each repository. */
  owners: Record<string, string>;
  updatedAt: string;
  /** Set while notifications are paused. */
  pausedUntil: string | null;
}

export interface PullRow {
  /** owner/name */
  repo: string;
  number: number;
  title: string;
  author: string;
  draft: boolean;
  headSha: string;
  /** The branch it goes into. */
  base: string;
  url: string;
  updatedAt: string;
  review: "approved" | "changesRequested" | "notReviewed";
  /** It could be merged at the last look. */
  ready: boolean;
  /** It gets merged once its checks pass. */
  waiting: boolean;
}

/** As one commit, with a merge commit, or by adding its commits. */
export type MergeWay = "squash" | "merge" | "rebase";

export interface MergeTarget {
  repo: string;
  number: number;
  sha: string;
  base: string;
}

/** The open pull requests, and the repositories that could not be read. */
export interface Pulls {
  rows: PullRow[];
  failed: { repo: string; reason: string }[];
}

export interface Share {
  name: string;
  minutes: number;
}

export interface Minutes {
  total: number;
  /** What the minutes cost before the allowance is taken off. */
  usedCents: number;
  /** Dollars charged beyond what the plan includes. */
  billed: number;
  byRunner: Share[];
  byRepo: Share[];
}

export interface MinutesReport {
  /** `from` is when the minutes were read, if they are not from now. */
  accounts: {
    name: string; minutes: Minutes | null; from: string | null; problem: string | null;
    /** What the month is heading for; null when there is too little to go by. */
    forecastCents: number | null;
  }[];
  /** Dollars a month. */
  included: number;
  /** Some could not be asked because there was no connection. */
  offline: boolean;
  readAt: string;
}

/** A repository whose figures are not from now. */
export interface Old {
  repo: string;
  from: string;
  reason: string;
}

export interface RunnerList {
  offline: boolean;
  old: Old[];
  repos: { repo: string; runners: { id: number; name: string; os: string; online: boolean; busy: boolean }[] }[];
  failed: { repo: string; reason: string }[];
}

export interface Figures {
  runs: number;
  /** Percent; null when nothing passed or failed. */
  failureRate: number | null;
  medianSecs: number | null;
}

export interface Trends {
  offline: boolean;
  old: Old[];
  rows: { repo: string; workflow: string; all: Figures; recent: Figures; earlier: Figures }[];
  partial: { repo: string; from: string }[];
  failed: { repo: string; reason: string }[];
}

/** This month's costs, worked out from job times. */
export interface Costs {
  offline: boolean;
  old: Old[];
  /** `cents` is null when GitHub gives no price. */
  rows: { repo: string; workflow: string; runs: number; minutes: number; cents: number | null }[];
  /** Runs that tested files which had passed before. */
  again: { runs: number; minutes: number; cents: number | null };
  /** Ended runs whose job times have not been read. */
  uncounted: number;
  /** Why GitHub's prices are missing. */
  unpriced: string | null;
  partial: { repo: string; from: string }[];
  failed: { repo: string; reason: string }[];
}

export interface Preferences {
  includedDollars: number;
  watched: string[];
  mutes: { repos: string[]; workflows: number[] };
  quiet: { start: string; end: string } | null;
  autostart: boolean;
  theme: "system" | "light" | "dark";
  owners: Record<string, string>;
}

export interface Branches {
  default: string;
  names: string[];
}

export interface Input {
  name: string;
  description: string;
  required: boolean;
  default: string;
  kind: "text" | "number" | "boolean" | "choice" | "environment";
  options: string[];
}

export interface Startable {
  workflows: { id: number; name: string; inputs: Input[] }[];
  unreadable: { name: string; reason: string; url: string }[];
  /** null when GitHub would not list them. */
  environments: string[] | null;
}

/** What a clicked notification asks to see. */
export type View = { kind: "run"; run: RunKey; problem: string | null } | { kind: "insights" } | { kind: "pulls" };

export type RunKey = [runId: number, attempt: number];
