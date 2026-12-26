import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, vi } from "vitest";
import { ApiContext } from "../api";
import App from "../App";
import { failed, fakeApi, preferences, running, snapshot } from "../test/fake";
import type { Snapshot } from "../types";

afterEach(() => { cleanup(); vi.useRealTimers(); });

async function show(current: Snapshot) {
  const fake = fakeApi(current, preferences());
  render(<ApiContext.Provider value={fake.api}><App /></ApiContext.Provider>);
  await act(async () => {});
  return fake;
}
const press = async (name: string | RegExp) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name })));
};
const rows = () => document.querySelectorAll("li[data-run]").length;

test("running_now_lists_only_what_is_in_progress", async () => {
  await show(snapshot([failed({ id: 1 }), running({ id: 2, workflowId: 2 })]));
  await press(/Running now/);
  expect(screen.getByRole("heading", { name: "Running now" })).toBeTruthy();
  expect(rows()).toBe(1);
  expect(screen.queryByRole("group", { name: "Filter runs" })).toBeNull();
});

test("running_now_says_when_nothing_is_running", async () => {
  await show(snapshot([failed({ id: 1 })]));
  await press(/Running now/);
  expect(screen.getByText("Nothing is running")).toBeTruthy();
});

test("add_repositories_opens_the_list_and_comes_back_to_the_runs", async () => {
  await show(snapshot([]));
  await press("Add repositories");
  expect(screen.queryByRole("navigation", { name: "Repositories" })).toBeNull();
  await press("Back");
  expect(screen.getByRole("navigation", { name: "Repositories" })).toBeTruthy();
});

test("pauses_for_an_hour", async () => {
  vi.useFakeTimers({ now: new Date(2026, 11, 23, 14, 0), toFake: ["Date"] });
  const fake = await show(snapshot([]));
  await press("Pause notifications");
  await press("For 1 hour");
  expect(fake.api.pauseNotifications).toHaveBeenCalledWith(new Date(2026, 11, 23, 15, 0).toISOString());
});

test("pauses_until_the_next_eight_in_the_morning", async () => {
  vi.useFakeTimers({ now: new Date(2026, 11, 23, 2, 0), toFake: ["Date"] });
  const fake = await show(snapshot([]));
  await press("Pause notifications");
  await press("Until 8:00 AM");
  expect(fake.api.pauseNotifications).toHaveBeenLastCalledWith(new Date(2026, 11, 23, 8, 0).toISOString());
  vi.setSystemTime(new Date(2026, 11, 23, 14, 0));
  await press("Pause notifications");
  await press("Until 8:00 AM");
  expect(fake.api.pauseNotifications).toHaveBeenLastCalledWith(new Date(2026, 11, 24, 8, 0).toISOString());
});

test("shows_a_pause_and_resumes", async () => {
  const fake = await show(snapshot([], { pausedUntil: new Date(Date.now() + 3_600_000).toISOString() }));
  expect(screen.getByText(/Notifications paused until/)).toBeTruthy();
  await press("Resume");
  expect(fake.api.pauseNotifications).toHaveBeenCalledWith(null);
});

test("a_pause_that_has_run_out_is_not_shown", async () => {
  await show(snapshot([], { pausedUntil: new Date(Date.now() - 1000).toISOString() }));
  expect(screen.getByRole("button", { name: "Pause notifications" })).toBeTruthy();
});
