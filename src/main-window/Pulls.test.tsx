import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, vi } from "vitest";
import { ApiContext } from "../api";
import { fakeApi, preferences, snapshot, view } from "../test/fake";
import type { PullRow, Pulls } from "../types";
import { MainWindow } from "./MainWindow";

afterEach(() => { cleanup(); vi.useRealTimers(); });

const pull = (more: Partial<PullRow> = {}): PullRow => ({
  repo: "me/app", number: 12, title: "Add login", author: "sam", draft: false, headSha: "abc", base: "main",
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

const merge = () => press("Merge pull request 12");
const row = () => screen.getByRole("listitem").textContent;
const ready = (more: Partial<PullRow> = {}) => pull({ ready: true, ...more });
const target = { repo: "me/app", number: 12, sha: "abc", base: "main" };

test("only_a_ready_row_can_be_merged", async () => {
  const fake = await show(answer([ready(), pull({ number: 13 })]));
  await open();
  expect(screen.getAllByRole("button", { name: /^Merge/ })).toHaveLength(1);
  await act(async () => fake.emit(snapshot([view({ headSha: "abc", conclusion: "failure" })])));
  expect(screen.queryByRole("button", { name: /^Merge/ })).toBeNull();
});

test("asks_before_merging", async () => {
  const fake = await show(answer([ready()]));
  await open();
  await merge();
  expect(row()).toContain("Merge into main as one commit? This can start a deployment.");
  expect(document.activeElement?.textContent).toBe("Not now");
  await press("Not now");
  expect(row()).not.toContain("Merge into main");
  expect(fake.api.mergePull).not.toHaveBeenCalled();
});

test("yes_merges_what_was_shown_once", async () => {
  const fake = await show(answer([ready()]));
  fake.api.mergePull.mockImplementation(() => new Promise(() => {}));
  await open();
  await merge();
  const yes = screen.getByRole("button", { name: "Yes, merge" });
  await act(async () => { fireEvent.click(yes); fireEvent.click(yes); });
  expect(fake.api.mergePull.mock.calls).toEqual([[target, "squash"]]);
  expect((screen.getByRole("button", { name: "Merge pull request 12" }) as HTMLButtonElement).disabled).toBe(true);
  expect(row()).toContain("Merging…");
});

test("a_merged_one_says_so_and_the_list_is_read_again", async () => {
  const fake = await show(answer([ready()]), answer([ready()]), answer());
  await open();
  await merge();
  await press("Yes, merge");
  expect(fake.api.listPulls).toHaveBeenCalledTimes(2);
  // GitHub's list may be behind for a moment.
  expect(row()).toContain("Merged · ");
  expect(screen.queryByRole("button", { name: /^Merge/ })).toBeNull();
  await press("Refresh");
  expect(screen.getByText("No open pull requests")).toBeTruthy();
  expect(screen.getByText("Merged app #12 into main.")).toBeTruthy();
});

test("a_refusal_is_shown_and_can_be_tried_again", async () => {
  const fake = await show(answer([ready()]), answer([ready()]));
  fake.api.mergePull.mockRejectedValueOnce("Its checks have not all passed.");
  await open();
  await merge();
  await press("Yes, merge");
  expect(screen.getByRole("alert").textContent).toBe("app #12: Its checks have not all passed.");
  // Whatever it refused for may be news to the list.
  expect(fake.api.listPulls).toHaveBeenCalledTimes(2);
  await merge();
  expect(row()).toContain("Merge into main as one commit?");
});

test("a_way_that_cannot_be_read_asks_nothing", async () => {
  const fake = await show(answer([ready()]));
  fake.api.mergeWay.mockRejectedValueOnce("No connection to GitHub.");
  await open();
  await merge();
  expect(screen.getByRole("alert").textContent).toBe("No connection to GitHub.");
  expect(screen.queryByRole("button", { name: "Yes, merge" })).toBeNull();
});

test("a_change_closes_the_question", async () => {
  for (const change of [{ headSha: "new" }, { base: "release" }, { ready: false }]) {
    await show(answer([ready()]), answer([ready(change)]));
    await open();
    await merge();
    await press("Refresh");
    expect(screen.queryByRole("button", { name: "Yes, merge" })).toBeNull();
    cleanup();
  }
});

test("each_way_has_its_words", async () => {
  for (const [way, words] of [["merge", "with a merge commit"], ["rebase", "by adding its commits"]] as const) {
    const fake = await show(answer([ready()]));
    fake.api.mergeWay.mockResolvedValueOnce(way);
    await open();
    await merge();
    expect(row()).toContain(`Merge into main ${words}?`);
    await press("Yes, merge");
    expect(fake.api.mergePull).toHaveBeenCalledWith(target, way);
    cleanup();
  }
});

test("a_refusal_is_shown_on_any_view", async () => {
  const fake = await show(answer([ready()]));
  let refuse = (_: string) => {};
  fake.api.mergePull.mockImplementation(() => new Promise((_, reject) => { refuse = reject; }));
  await open();
  await merge();
  await press("Yes, merge");
  await press(/^Running now/);
  await act(async () => refuse("It may have been merged. Look on GitHub before you try again."));
  expect(screen.getByRole("alert").textContent).toContain("app #12: It may have been merged.");
});

test("an_unclear_answer_stays_when_the_list_cannot_be_read", async () => {
  const fake = await show(answer([ready()]), answer([], [{ repo: "me/app", reason: "No connection to GitHub." }]));
  fake.api.mergePull.mockRejectedValueOnce("It may have been merged.");
  await open();
  await merge();
  await press("Yes, merge");
  expect(screen.getByText("app #12: It may have been merged.")).toBeTruthy();
  expect(screen.queryByRole("listitem")).toBeNull();
});

test("a_merge_under_way_is_not_asked_for_again", async () => {
  const fake = await show(answer([ready()]));
  fake.api.mergePull.mockImplementation(() => new Promise(() => {}));
  await open();
  await merge();
  await press("Yes, merge");
  await press(/^Running now/);
  await open();
  expect(row()).toContain("Merging…");
  expect((screen.getByRole("button", { name: "Merge pull request 12" }) as HTMLButtonElement).disabled).toBe(true);
});

test("two_refusals_are_both_shown", async () => {
  const fake = await show(answer([ready(), ready({ number: 13 })]));
  const refuse: ((reason: string) => void)[] = [];
  fake.api.mergePull.mockImplementation(() => new Promise((_, reject) => { refuse.push(reject); }));
  await open();
  for (const number of [12, 13]) {
    await press(`Merge pull request ${number}`);
    await press("Yes, merge");
  }
  await act(async () => refuse.forEach((no) => no("It may have been merged.")));
  for (const number of [12, 13]) expect(screen.getByText(`app #${number}: It may have been merged.`)).toBeTruthy();
});
