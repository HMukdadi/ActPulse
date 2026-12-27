import { getCurrentWindow } from "@tauri-apps/api/window";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createContext, useContext } from "react";
import type { Account, Branches, Costs, Listing, MergeTarget, MergeWay, MinutesReport, Preferences, Pulls, RunnerList, Trends, Snapshot, Startable, View } from "./types";

type Unlisten = () => void;

export interface Api {
  getSnapshot(): Promise<Snapshot | null>;
  refresh(): Promise<void>;
  rerun(repo: string, runId: number, all: boolean): Promise<void>;
  cancel(repo: string, runId: number): Promise<void>;
  failedLog(repo: string, runId: number): Promise<string>;
  runLog(repo: string, runId: number): Promise<{ text: string; hidden: number }>;
  saveLog(repo: string, runId: number): Promise<string>;
  copyError(repo: string, runId: number, forAi: boolean): Promise<void>;
  runTargets(repo: string): Promise<Branches>;
  startable(repo: string, branch: string): Promise<Startable>;
  startWorkflow(repo: string, workflowId: number, branch: string, inputs: [string, string][]): Promise<void>;
  dismiss(runId: number, attempt: number): Promise<void>;
  /** One notification when the run ends, or not after all. */
  ringWhenDone(repo: string, runId: number, on: boolean): Promise<void>;
  listRepos(): Promise<Listing>;
  listPulls(): Promise<Pulls>;
  /** The way the repository merges. */
  mergeWay(repo: string): Promise<MergeWay>;
  /** Merges what was shown, after ActPulse has looked at it again. */
  mergePull(target: MergeTarget, way: MergeWay): Promise<void>;
  /** Merges what was shown once its checks pass. */
  mergeLater(target: MergeTarget, way: MergeWay): Promise<void>;
  /** False when it was already being merged. */
  cancelMerge(repo: string, number: number): Promise<boolean>;
  listMinutes(): Promise<MinutesReport>;
  listRunners(): Promise<RunnerList>;
  listTrends(): Promise<Trends>;
  listCosts(): Promise<Costs>;
  /** False while the window is hidden in the tray. */
  isShown(): Promise<boolean>;
  /** No notifications before `until`; null resumes them. */
  pauseNotifications(until: string | null): Promise<void>;
  listAccounts(): Promise<Account[]>;
  ghLogins(): Promise<string[]>;
  addAccount(token: string | null, user: string | null): Promise<void>;
  signInAgain(id: string, token: string | null): Promise<void>;
  removeAccount(id: string): Promise<void>;
  getSettings(): Promise<Preferences>;
  saveSettings(preferences: Preferences): Promise<void>;
  openUrl(url: string): Promise<void>;
  showMain(): Promise<void>;
  appVersion(): Promise<string>;
  /** Whether a notification can be clicked after it leaves the screen. */
  linksWork(): Promise<boolean>;
  /** The newer version that can be installed, if there is one, and what it changes, one line each. */
  checkUpdate(): Promise<{ version: string; notes: string } | null>;
  /** The version before the last update, null in it when unknown. Null when there is no news to show. */
  updatedFrom(): Promise<{ from: string | null } | null>;
  newsSeen(): Promise<void>;
  installUpdate(): Promise<void>;
  onSnapshot(callback: (snapshot: Snapshot) => void): Promise<Unlisten>;
  /** The view a clicked notification asked for. Gives it once. */
  takeView(): Promise<View | null>;
  onViewAsked(callback: () => void): Promise<Unlisten>;
  /** A pull request was merged, or is no longer waited for. */
  onPullsChanged(callback: () => void): Promise<Unlisten>;
}

export const tauriApi: Api = {
  getSnapshot: () => invoke("get_snapshot"),
  refresh: () => invoke("refresh"),
  rerun: (repo, runId, all) => invoke("rerun", { repo, runId, all }),
  cancel: (repo, runId) => invoke("cancel", { repo, runId }),
  failedLog: (repo, runId) => invoke("failed_log", { repo, runId }),
  runLog: (repo, runId) => invoke("run_log", { repo, runId }),
  saveLog: (repo, runId) => invoke("save_log", { repo, runId }),
  copyError: (repo, runId, forAi) => invoke("copy_error", { repo, runId, forAi }),
  runTargets: (repo) => invoke("run_targets", { repo }),
  startable: (repo, branch) => invoke("startable", { repo, branch }),
  startWorkflow: (repo, workflowId, branch, inputs) => invoke("start_workflow", { repo, workflowId, branch, inputs }),
  dismiss: (runId, attempt) => invoke("dismiss", { runId, attempt }),
  ringWhenDone: (repo, runId, on) => invoke("ring_when_done", { repo, runId, on }),
  listRepos: () => invoke("list_repos"),
  listPulls: () => invoke("list_pulls"),
  mergeWay: (repo) => invoke("merge_way", { repo }),
  mergePull: (target, way) => invoke("merge_pull", { target, way }),
  mergeLater: (target, way) => invoke("merge_later", { target, way }),
  cancelMerge: (repo, number) => invoke("cancel_merge", { repo, number }),
  listMinutes: () => invoke("list_minutes"),
  listRunners: () => invoke("list_runners"),
  listTrends: () => invoke("list_trends"),
  listCosts: () => invoke("list_costs"),
  isShown: () => getCurrentWindow().isVisible(),
  pauseNotifications: (until) => invoke("pause_notifications", { until }),
  getSettings: () => invoke("get_settings"),
  saveSettings: (preferences) => invoke("save_settings", { preferences }),
  listAccounts: () => invoke("list_accounts"),
  ghLogins: () => invoke("gh_logins"),
  addAccount: (token, user) => invoke("add_account", { token, user }),
  signInAgain: (id, token) => invoke("sign_in_again", { id, token }),
  removeAccount: (id) => invoke("remove_account", { id }),
  openUrl: (url) => invoke("open_url", { url }),
  showMain: () => invoke("show_main_window"),
  appVersion: getVersion,
  linksWork: () => invoke("links_work"),
  checkUpdate: () => invoke("check_update"),
  updatedFrom: () => invoke("updated_from"),
  newsSeen: () => invoke("news_seen"),
  installUpdate: () => invoke("install_update"),
  onSnapshot: (callback) => listen<Snapshot>("snapshot-updated", (e) => callback(e.payload)),
  takeView: () => invoke("take_view"),
  onViewAsked: (callback) => listen("view-asked", callback),
  onPullsChanged: (callback) => listen("pulls-changed", callback),
};

export const ApiContext = createContext<Api>(tauriApi);
export const useApi = () => useContext(ApiContext);
