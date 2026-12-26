import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, vi } from "vitest";
import { ApiContext } from "../api";
import { fakeApi, preferences, snapshot, view } from "../test/fake";
import type { PullRow, Pulls } from "../types";
import { MainWindow } from "./MainWindow";

afterEach(() => { cleanup(); vi.useRealTimers(); });

const pull = (more: Partial<PullRow> = {}): PullRow => ({
  repo: "me/app", number: 12, title: "Add login", author: "sam", draft: false, headSha: "abc",
  url: "https://github.com/me/app/pull/12", updatedAt: new Date().toISOString(),
  review: "approved", ready: false, ...more,
});
const answer = (rows: PullRow[] = [], failed: Pulls["failed"] = []): Pulls => ({ rows, failed });

async function show(first: Pulls, ...rest: (Pulls | Error)[]) {
  const fake = fakeApi(snapshot([], { accounts: [{ id: "a1", name: "sam-at-work", problem: null }], owners: { "me/app": "a1" } }), preferences());
  fake.api.listPulls.mockResolvedValueOnce(first);
  for (const next of rest) {
    if (next instanceof Error) fake.api.listPulls.mockRejectedValueOnce(next);
    else fake.api.listPulls.mockResolvedValueOnce(next);
  }
  render(<ApiContext.Provider value={fake.api}><MainWindow /></ApiContext.Provider>);
  await act(async () => {});
  return fake;
}
const press = async (name: string | RegExp) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name })));
};
const open = () => press(/^Pull requests/);

test("pull_requests_sit_under_running_now_with_their_number", async () => {
  await show(answer([pull(), pull({ number: 13 })]));
  const items = [...document.querySelectorAll("button.nav.top")].map((b) => b.textContent);
  expect(items.slice(-3)).toEqual(["Running now", "Pull requests2", "Insights"]);
});

test("a_row_shows_checks_review_and_draft", async () => {
  const fake = await show(answer([pull({ review: "changesRequested", draft: true })]));
  await open();
  await act(async () => fake.emit(snapshot([view({ headSha: "abc", conclusion: "failure" })])));
  expect(screen.getByRole("heading", { name: "Pull requests" })).toBeTruthy();
  const row = screen.getByRole("listitem").textContent;
  for (const part of ["Add login", "#12", "sam", "Checks failed", "Changes requested", "Draft"]) expect(row).toContain(part);
  expect(screen.queryByRole("button", { name: "Select" })).toBeNull();
  expect(screen.queryByRole("group", { name: "Filter runs" })).toBeNull();
});

test("its_button_opens_github", async () => {
  const fake = await show(answer([pull()]));
  await open();
  await press("Open pull request 12 on GitHub");
  expect(fake.api.openUrl).toHaveBeenCalledWith("https://github.com/me/app/pull/12");
});

test("says_when_there_are_none", async () => {
  await show(answer());
  await open();
  expect(screen.getByText("No open pull requests")).toBeTruthy();
});

test("names_the_repository_it_could_not_read_and_its_account", async () => {
  await show(answer([], [{ repo: "me/app", reason: "The token needs Pull requests: Read-only." }]));
  await open();
  expect(screen.getByRole("alert").textContent).toBe("me/app (sam-at-work): The token needs Pull requests: Read-only.");
  expect(screen.queryByText("No open pull requests")).toBeNull();
});

test("refreshes_every_two_minutes_and_on_refresh", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  const fake = await show(answer());
  await act(async () => { vi.advanceTimersByTime(120_000); });
  expect(fake.api.listPulls).toHaveBeenCalledTimes(2);
  await press("Refresh");
  expect(fake.api.listPulls).toHaveBeenCalledTimes(3);
});

test("a_failed_refresh_keeps_the_rows", async () => {
  await show(answer([pull()]), new Error("no network"));
  await open();
  await press("Refresh");
  expect(screen.getByText("Add login")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("no network");
});

test("checks_follow_each_snapshot_without_asking_again", async () => {
  const fake = await show(answer([pull()]));
  await open();
  await act(async () => fake.emit(snapshot([view({ headSha: "abc", status: "inProgress", conclusion: null })])));
  expect(screen.getByRole("listitem").textContent).toContain("Checks running");
  await act(async () => fake.emit(snapshot([view({ headSha: "abc" })])));
  expect(screen.getByRole("listitem").textContent).toContain("Checks passed");
  expect(fake.api.listPulls).toHaveBeenCalledTimes(1);
});

test("claims_nothing_about_checks_it_has_not_read", async () => {
  const fake = await show(answer([pull()]));
  await open();
  await act(async () => fake.emit(snapshot([], { repoErrors: [{ repo: "me/app", message: "Offline" }] })));
  expect(screen.getByRole("listitem").textContent).toContain("Checks not read yet");
});

test("a_late_answer_does_not_replace_a_newer_one", async () => {
  const fake = await show(answer());
  await open();
  let late: (value: Pulls) => void = () => {};
  fake.api.listPulls.mockImplementationOnce(() => new Promise((resolve) => { late = resolve; }));
  await press("Refresh");
  fake.api.listPulls.mockResolvedValueOnce(answer([pull({ title: "Newer" })]));
  await press("Refresh");
  await act(async () => late(answer([pull({ title: "Older" })])));
  expect(screen.getByText("Newer")).toBeTruthy();
  expect(screen.queryByText("Older")).toBeNull();
});

test("does_not_ask_while_the_window_is_hidden", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  const fake = await show(answer());
  fake.api.isShown.mockResolvedValue(false);
  await act(async () => { vi.advanceTimersByTime(240_000); });
  expect(fake.api.listPulls).toHaveBeenCalledTimes(1);
  fake.api.isShown.mockResolvedValue(true);
  await act(async () => { fireEvent.focus(window); });
  expect(fake.api.listPulls).toHaveBeenCalledTimes(2);
});

test("a_ready_row_says_so", async () => {
  const fake = await show(answer([pull({ ready: true })]));
  await open();
  expect(screen.getByRole("listitem").textContent).toContain("Ready to merge · Approved");
  // What the list of runs says is newer.
  await act(async () => fake.emit(snapshot([view({ headSha: "abc", status: "inProgress", conclusion: null })])));
  expect(screen.getByRole("listitem").textContent).toContain("Checks running");
  expect(screen.getByRole("listitem").textContent).not.toContain("Ready to merge");
});

test("a_link_to_pull_requests_opens_them_anew", async () => {
  const fake = await show(answer(), answer([pull({ ready: true })]));
  await act(async () => fake.ask({ kind: "pulls" }));
  expect(screen.getByRole("heading", { name: "Pull requests" })).toBeTruthy();
  expect(screen.getByRole("listitem").textContent).toContain("Ready to merge");
});
