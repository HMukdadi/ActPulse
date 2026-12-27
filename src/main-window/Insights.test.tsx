import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, vi } from "vitest";
import { ApiContext } from "../api";
import { Settings } from "../settings/Settings";
import { fakeApi, preferences, snapshot } from "../test/fake";
import type { Costs, MinutesReport, RunnerList, Trends } from "../types";
import { MainWindow } from "./MainWindow";

afterEach(() => { cleanup(); vi.useRealTimers(); });

const minutes: MinutesReport = {
  included: 12,
  offline: false,
  readAt: new Date().toISOString(),
  accounts: [
    { name: "me", problem: null, from: null, forecastCents: null, minutes: { total: 1203, usedCents: 722, billed: 1.5, byRunner: [{ name: "Linux", minutes: 1200 }, { name: "Windows", minutes: 3 }], byRepo: [{ name: "app", minutes: 1203 }] } },
    { name: "work", problem: "Billing needs one more permission.", from: null, forecastCents: null, minutes: null },
  ],
};
const runners: RunnerList = {
  offline: false,
  old: [],
  repos: [{ repo: "me/app", runners: [
    { id: 1, name: "box", os: "Linux", online: true, busy: true },
    { id: 2, name: "old", os: "Linux", online: false, busy: false },
    { id: 3, name: "spare", os: "Linux", online: true, busy: false },
  ] }],
  failed: [{ repo: "me/api", reason: "The token needs Administration: Read-only." }],
};
const figures = (runs: number, failureRate: number | null, medianSecs: number | null) => ({ runs, failureRate, medianSecs });
const trends: Trends = {
  offline: false,
  old: [],
  rows: [{ repo: "me/app", workflow: "CI", all: figures(12, 25, 200), recent: figures(4, 50, 240), earlier: figures(8, 12, 180) }],
  partial: [{ repo: "me/app", from: "2026-12-10T00:00:00Z" }],
  failed: [],
};

const costs = (more: Partial<Costs> = {}): Costs => ({
  offline: false, old: [], partial: [], failed: [], uncounted: 0, unpriced: null, again: { runs: 0, minutes: 0, cents: null },
  rows: [
    { repo: "me/app", workflow: "CI", runs: 130, minutes: 1113, cents: 668 },
    { repo: "me/app", workflow: "Deploy", runs: 1, minutes: 1, cents: 1 },
  ],
  ...more,
});

async function open(change: (fake: ReturnType<typeof fakeApi>) => void = () => {}) {
  const fake = fakeApi(snapshot([]), preferences());
  fake.api.listMinutes.mockResolvedValue(minutes);
  fake.api.listRunners.mockResolvedValue(runners);
  fake.api.listTrends.mockResolvedValue(trends);
  change(fake);
  render(<ApiContext.Provider value={fake.api}><MainWindow /></ApiContext.Provider>);
  await act(async () => {});
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "Insights" })));
  return fake;
}
const page = () => document.querySelector(".list")!.textContent!;

test("insights_is_a_view_without_run_controls", async () => {
  await open();
  expect(screen.getByRole("heading", { name: "Insights" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Select" })).toBeNull();
  expect(screen.queryByRole("group", { name: "Filter runs" })).toBeNull();
});

test("usage_shows_the_cost_the_minutes_the_shares_and_the_bill", async () => {
  await open();
  for (const part of ["$7.22 of $12", "1,203 minutes", "app 1,203", "Linux 1,200", "$1.50 billed", "Billing needs one more permission."]) {
    expect(page()).toContain(part);
  }
});

test("runners_show_their_state_and_a_refused_repository", async () => {
  await open();
  for (const part of ["box", "Busy", "Offline", "Idle", "me/api: The token needs Administration: Read-only."]) {
    expect(page()).toContain(part);
  }
});

test("no_runners_says_so", async () => {
  await open((fake) => fake.api.listRunners.mockResolvedValue({ repos: [], failed: [], old: [], offline: false }));
  expect(page()).toContain("No self-hosted runners");
});

test("a_workflow_row_compares_the_last_week", async () => {
  await open();
  for (const part of ["CI", "12 runs", "25% failed", "3 min 20 s", "Last 7 days: 50% failed, 4 min", "before: 12% failed, 3 min", "Only since"]) {
    expect(page()).toContain(part);
  }
});

test("one_failing_section_leaves_the_others", async () => {
  await open((fake) => fake.api.listMinutes.mockRejectedValue("boom"));
  expect(page()).toContain("Could not read the usage: boom");
  expect(page()).toContain("box");
  expect(page()).toContain("12 runs");
});

test("refresh_reads_insights_again", async () => {
  const fake = await open();
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "Refresh" })));
  expect(fake.api.listMinutes).toHaveBeenCalledTimes(2);
  expect(fake.api.listRunners).toHaveBeenCalledTimes(2);
});

test("an_allowance_of_nothing_is_not_overrun", async () => {
  await open((fake) => fake.api.listMinutes.mockResolvedValue({ ...minutes, included: 0 }));
  expect(page()).toContain("$7.22 used");
  expect(page()).not.toContain("of $0");
});

async function settings(includedDollars: number) {
  const fake = fakeApi(snapshot([]), preferences({ includedDollars }));
  render(<ApiContext.Provider value={fake.api}><Settings onClose={() => {}} onChooseRepos={() => {}} onAddAccount={() => {}} onSignInAgain={() => {}} /></ApiContext.Provider>);
  await act(async () => {});
  return fake;
}
const pick = (name: string) => act(async () => fireEvent.click(screen.getByRole("radio", { name })));
const saved = async (fake: ReturnType<typeof fakeApi>) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "Save" })));
  return fake.api.saveSettings.mock.calls[0][0].includedDollars;
};

test("the_plan_sets_the_allowance", async () => {
  const fake = await settings(12);
  expect(screen.queryByLabelText("Dollars a month")).toBeNull();
  await pick("Pro, $18");
  expect(await saved(fake)).toBe(18);
});

test("another_allowance_can_be_typed", async () => {
  const fake = await settings(12);
  await pick("Other");
  await act(async () => fireEvent.change(screen.getByLabelText("Dollars a month"), { target: { value: "18" } }));
  expect(screen.getByLabelText("Dollars a month")).toBeTruthy();
  await act(async () => fireEvent.change(screen.getByLabelText("Dollars a month"), { target: { value: "300" } }));
  expect(await saved(fake)).toBe(300);
});

test("a_saved_allowance_of_ones_own_is_shown", async () => {
  await settings(300);
  expect((screen.getByLabelText("Dollars a month") as HTMLInputElement).value).toBe("300");
});

test("trends_are_read_again_while_the_page_stays_open", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  const fake = await open();
  await act(async () => { vi.advanceTimersByTime(15 * 60_000); });
  expect(fake.api.listTrends).toHaveBeenCalledTimes(2);
});

test("old_figures_say_when_they_are_from", async () => {
  const today = new Date(); today.setHours(0, 5, 0, 0);
  const reason = "No connection to GitHub.";
  const old = [{ repo: "me/app", from: today.toISOString(), reason }];
  await open((fake) => {
    fake.api.listMinutes.mockResolvedValue({ ...minutes, accounts: [{ ...minutes.accounts[0], problem: reason, from: today.toISOString() }] });
    fake.api.listRunners.mockResolvedValue({ ...runners, failed: [], old });
    fake.api.listTrends.mockResolvedValue({ ...trends, old: [{ repo: "me/app", from: "2026-01-02T12:00:00", reason }] });
  });
  expect(page().split("From 00:05: No connection to GitHub.")).toHaveLength(3);
  expect(page()).toContain(`From ${new Date("2026-01-02T12:00:00").toLocaleDateString()} 12:00: No connection to GitHub.`);
  for (const part of ["$7.22 of $12", "box", "12 runs"]) expect(page()).toContain(part);
});

test("no_read_time_beside_old_figures", async () => {
  await open((fake) => fake.api.listMinutes.mockResolvedValue({ ...minutes, accounts: [minutes.accounts[0], { ...minutes.accounts[0], name: "work", from: minutes.readAt, problem: "No connection to GitHub." }] }));
  expect(page()).not.toMatch(/Read \d+/);
  expect(page()).toContain("Public repositories may be counted");
});

test("tries_again_every_minute_while_offline", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  const fake = await open((fake) => {
    fake.api.listMinutes.mockResolvedValue({ ...minutes, offline: true });
    fake.api.listRunners.mockResolvedValue({ ...runners, offline: true });
    fake.api.listTrends.mockResolvedValue({ ...trends, offline: true });
  });
  const lists = [fake.api.listMinutes, fake.api.listRunners, fake.api.listTrends];
  for (const list of lists) expect(list).toHaveBeenCalledTimes(1);
  await act(async () => { vi.advanceTimersByTime(60_000); });
  for (const list of lists) expect(list).toHaveBeenCalledTimes(2);
  // Connected again: back to the slow pace, without asking once more.
  fake.api.listTrends.mockResolvedValue(trends);
  await act(async () => { vi.advanceTimersByTime(60_000); });
  expect(fake.api.listTrends).toHaveBeenCalledTimes(3);
  await act(async () => { vi.advanceTimersByTime(5 * 60_000); });
  expect(fake.api.listTrends).toHaveBeenCalledTimes(3);
});

test("keeps_the_slow_pace_otherwise", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  const fake = await open();
  await act(async () => { vi.advanceTimersByTime(4 * 60_000); });
  for (const list of [fake.api.listMinutes, fake.api.listRunners, fake.api.listTrends]) expect(list).toHaveBeenCalledTimes(1);
});

test("reads_the_usage_again_in_a_new_month", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"], now: Date.parse("2026-12-31T23:59:30Z") });
  const fake = await open();
  await act(async () => { vi.advanceTimersByTime(20_000); });
  expect(fake.api.listMinutes).toHaveBeenCalledTimes(1);
  await act(async () => { vi.advanceTimersByTime(20_000); });
  expect(fake.api.listMinutes).toHaveBeenCalledTimes(2);
  expect(fake.api.listRunners).toHaveBeenCalledTimes(1);
});

const heading = (forecastCents: number | null) =>
  open((fake) => fake.api.listMinutes.mockResolvedValue({ ...minutes, accounts: [{ ...minutes.accounts[0], forecastCents }] }));

test("shows_where_the_month_is_heading", async () => {
  await heading(1300);
  expect(page()).toContain("Heading for about $13.00 of $12 this month");
});

test("no_forecast_says_nothing", async () => {
  await heading(null);
  expect(page()).toContain("$7.22 of $12");
  expect(page()).not.toContain("Heading");
});

const costSection = () => screen.getByRole("heading", { name: "Cost by workflow, this month" }).parentElement!;

test("shows_what_each_workflow_costs", async () => {
  await open((fake) => fake.api.listCosts.mockResolvedValue(costs()));
  const items = [...costSection().querySelectorAll(".item")].map((i) => i.textContent);
  expect(items).toEqual(["CIapp · 130 runs · 1,113 minutes$6.68", "Deployapp · 1 run · 1 minute$0.01"]);
  expect(costSection().textContent).toContain("Worked out from job times. GitHub bills only per repository.");
  expect(costSection().textContent).not.toContain("tested again");
});

test("minutes_only_without_billing", async () => {
  await open((fake) => fake.api.listCosts.mockResolvedValue(costs({
    rows: [{ repo: "me/app", workflow: "CI", runs: 2, minutes: 9, cents: null }], again: { runs: 1, minutes: 4, cents: null },
  })));
  expect(costSection().querySelector(".item")!.textContent).toBe("CIapp · 2 runs · 9 minutes");
  expect(costSection().textContent).toContain("Same code tested again: 4 minutes in 1 run.");
  expect(costSection().textContent).not.toContain("$");
});

test("says_why_there_are_no_dollars", async () => {
  await open((fake) => fake.api.listCosts.mockResolvedValue(costs({ unpriced: "No connection to GitHub." })));
  expect(costSection().textContent).toContain("No prices: No connection to GitHub.");
});

test("less_than_a_cent_is_not_nothing", async () => {
  await open((fake) => fake.api.listCosts.mockResolvedValue(costs({
    rows: [{ repo: "me/app", workflow: "CI", runs: 1, minutes: 1, cents: 0 }], again: { runs: 1, minutes: 1, cents: 0 },
  })));
  expect(costSection().querySelector("strong")!.textContent).toBe("under $0.01");
  expect(costSection().textContent).toContain("Same code tested again: 1 minute in 1 run, under $0.01.");
});

test("says_what_testing_again_costs", async () => {
  await open((fake) => fake.api.listCosts.mockResolvedValue(costs({ again: { runs: 50, minutes: 558, cents: 335 } })));
  expect(costSection().textContent).toContain("Same code tested again: 558 minutes in 50 runs, about $3.35.");
});

test("names_the_uncounted_runs", async () => {
  await open((fake) => fake.api.listCosts.mockResolvedValue(costs({ uncounted: 12, partial: [{ repo: "me/app", from: "2026-12-10T00:00:00Z" }] })));
  expect(costSection().textContent).toContain("12 runs are not counted yet.");
  expect(costSection().textContent).toContain("for app: it has more runs than can be read.");
});

test("no_costs_yet_says_so", async () => {
  await open();
  expect(costSection().textContent).toContain("Nothing used GitHub's machines this month.");
});

test("costs_stay_without_a_connection", async () => {
  const from = new Date(Date.now() - 3600_000).toISOString();
  await open((fake) => fake.api.listCosts.mockResolvedValue(costs({ offline: true, old: [{ repo: "me/app", from, reason: "No connection to GitHub." }] })));
  expect(costSection().textContent).toMatch(/app\. From .*: No connection to GitHub\./);
  expect(costSection().textContent).toContain("$6.68");
});

test("a_new_month_asks_for_costs_again", async () => {
  vi.useFakeTimers({ now: new Date("2026-12-31T23:59:30Z"), toFake: ["Date", "setInterval", "clearInterval"] });
  const fake = await open();
  expect(fake.api.listCosts).toHaveBeenCalledTimes(1);
  await act(async () => { vi.advanceTimersByTime(60_000); });
  expect(fake.api.listCosts).toHaveBeenCalledTimes(2);
});
