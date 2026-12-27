import { vi } from "vitest";
import type { Api } from "../api";
import type { Listing, Preferences, Run, RunKey, RunView, Snapshot, View } from "../types";

let nextId = 1000; // above the ids tests choose by hand

export function view(run: Partial<Run> = {}, extra: Partial<RunView> = {}): RunView {
  const id = run.id ?? nextId++;
  const full: Run = {
    id, attempt: 1, repo: "me/app", workflowId: 1, workflow: "CI", branch: "main", headSha: "", event: "push",
    status: "completed", conclusion: "success", commitMessage: "fix login", actor: "me",
    url: `https://github.com/me/app/actions/runs/${id}`,
    createdAt: new Date(Date.now() - 120_000).toISOString(),
    startedAt: new Date(Date.now() - 120_000).toISOString(),
    updatedAt: new Date(Date.now() - 120_000).toISOString(),
    ...run,
  };
  return { run: full, needsYou: false, streak: { count: 0, capped: false }, failedStep: null, refused: null, belled: false, slow: false, ...extra };
}

export const failed = (run: Partial<Run> = {}, extra: Partial<RunView> = {}) =>
  view({ conclusion: "failure", ...run }, { needsYou: true, streak: { count: 1, capped: false }, ...extra });

export const running = (run: Partial<Run> = {}, extra: Partial<RunView> = {}) => view({ status: "inProgress", conclusion: null, ...run }, extra);

export function snapshot(runs: RunView[], more: Partial<Snapshot> = {}): Snapshot {
  return { runs, connection: { kind: "ok" }, repoErrors: [], accounts: [{ id: "a1", name: "me", problem: null }], owners: {}, updatedAt: new Date().toISOString(), pausedUntil: null, ...more };
}

export const preferences = (more: Partial<Preferences> = {}): Preferences => ({
  watched: ["me/app"], mutes: { repos: [], workflows: [] }, quiet: null, autostart: false, theme: "system", owners: { "me/app": "a1" }, includedDollars: 12, ...more,
});

/** Each entry: a repository and the accounts that see it (`a1` if none are named). */
export const listing = (...repos: [string, ...string[]][]): Listing => ({
  repos: repos.map(([name, ...accounts]) => ({ name, accounts: accounts.length ? accounts : ["a1"], default: accounts[0] ?? "a1" })),
  failed: [],
});

/** An in-memory Api; `emit`, `ask` and `openRun` stand in for the events from Rust. */
export function fakeApi(current: Snapshot, settings: Preferences = preferences()) {
  const listeners: { snapshot?: (s: Snapshot) => void; asked?: () => void; pulls?: () => void } = {};
  let asked: View | null = null;
  const ask = (view: View) => { asked = view; listeners.asked?.(); };
  const done = () => vi.fn(async () => {});
  const api = {
    getSnapshot: vi.fn(async () => current),
    refresh: done(),
    rerun: vi.fn<Api["rerun"]>(async () => {}),
    cancel: vi.fn<Api["cancel"]>(async () => {}),
    failedLog: vi.fn<Api["failedLog"]>(async () => "boom in the log"),
    runLog: vi.fn<Api["runLog"]>(async () => ({ text: "boom\nfine", hidden: 0 })),
    saveLog: vi.fn<Api["saveLog"]>(async () => "C:\\Downloads\\app-CI-7.log"),
    runTargets: vi.fn<Api["runTargets"]>(async () => ({ default: "main", names: ["dev", "main"] })),
    startable: vi.fn<Api["startable"]>(async () => ({ workflows: [], unreadable: [], environments: null })),
    startWorkflow: vi.fn<Api["startWorkflow"]>(async () => {}),
    copyError: vi.fn<Api["copyError"]>(async () => {}),
    dismiss: vi.fn<Api["dismiss"]>(async () => {}),
    ringWhenDone: vi.fn<Api["ringWhenDone"]>(async () => {}),
    pauseNotifications: vi.fn<Api["pauseNotifications"]>(async () => {}),
    isShown: vi.fn<Api["isShown"]>(async () => true),
    listPulls: vi.fn<Api["listPulls"]>(async () => ({ rows: [], failed: [] })),
    mergeWay: vi.fn<Api["mergeWay"]>(async () => "squash"),
    mergePull: vi.fn<Api["mergePull"]>(async () => {}),
    mergeLater: vi.fn<Api["mergeLater"]>(async () => {}),
    cancelMerge: vi.fn<Api["cancelMerge"]>(async () => true),
    listMinutes: vi.fn<Api["listMinutes"]>(async () => ({ accounts: [], included: 12, offline: false, readAt: new Date().toISOString() })),
    listRunners: vi.fn<Api["listRunners"]>(async () => ({ repos: [], old: [], failed: [], offline: false })),
    listTrends: vi.fn<Api["listTrends"]>(async () => ({ rows: [], partial: [], old: [], failed: [], offline: false })),
    listCosts: vi.fn<Api["listCosts"]>(async () => ({ rows: [], again: { runs: 0, minutes: 0, cents: null }, uncounted: 0, unpriced: null, partial: [], old: [], failed: [], offline: false })),
    listRepos: vi.fn<Api["listRepos"]>(async () => listing(["me/app"], ["me/api"])),
    listAccounts: vi.fn<Api["listAccounts"]>(async () => [{ id: "a1", name: "me", source: "gh" }]),
    ghLogins: vi.fn<Api["ghLogins"]>(async () => []),
    addAccount: vi.fn<Api["addAccount"]>(async () => {}),
    signInAgain: vi.fn<Api["signInAgain"]>(async () => {}),
    removeAccount: vi.fn<Api["removeAccount"]>(async () => {}),
    getSettings: vi.fn(async () => settings),
    saveSettings: vi.fn<Api["saveSettings"]>(async () => {}),
    openUrl: vi.fn<Api["openUrl"]>(async () => {}),
    showMain: done(),
    appVersion: vi.fn<Api["appVersion"]>(async () => "1.2.3"),
    linksWork: vi.fn<Api["linksWork"]>(async () => true),
    checkUpdate: vi.fn<Api["checkUpdate"]>(async () => null),
    updatedFrom: vi.fn<Api["updatedFrom"]>(async () => null),
    newsSeen: done(),
    installUpdate: done(),
    onSnapshot: vi.fn<Api["onSnapshot"]>(async (cb) => { listeners.snapshot = cb; return () => {}; }),
    onViewAsked: vi.fn<Api["onViewAsked"]>(async (cb) => { listeners.asked = cb; return () => {}; }),
    onPullsChanged: vi.fn<Api["onPullsChanged"]>(async (cb) => { listeners.pulls = cb; return () => {}; }),
    takeView: vi.fn<Api["takeView"]>(async () => { const view = asked; asked = null; return view; }),
  } satisfies Api;
  return {
    api,
    emit: (s: Snapshot) => listeners.snapshot?.(s),
    ask,
    pullsChanged: () => listeners.pulls?.(),
    openRun: (run: RunKey) => ask({ kind: "run", run, problem: null }),
  };
}
