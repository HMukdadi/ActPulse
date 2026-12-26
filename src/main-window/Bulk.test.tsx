import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach } from "vitest";
import { ApiContext } from "../api";
import { failed, fakeApi, preferences, running, snapshot, view } from "../test/fake";
import { MainWindow } from "./MainWindow";

afterEach(cleanup);

const runs = () => [
  failed({ id: 1, workflow: "Broken" }),
  failed({ id: 2, workflow: "Flaky" }),
  running({ id: 3, workflow: "Busy" }),
  view({ id: 4, workflow: "Fine" }),
];

async function selecting(data = runs()) {
  const fake = fakeApi(snapshot(data), preferences());
  render(<ApiContext.Provider value={fake.api}><MainWindow /></ApiContext.Provider>);
  await screen.findByRole("button", { name: "Refresh" });
  await act(async () => {});
  await click("All activity");
  await click("Select");
  return fake;
}
const click = async (name: string | RegExp) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name })));
};
const tick = async (workflow: string) => {
  await act(async () => fireEvent.click(screen.getByRole("checkbox", { name: new RegExp(`^Select ${workflow} `) })));
};
const button = (name: string | RegExp) => screen.getByRole("button", { name }) as HTMLButtonElement;

test("select_adds_a_tick_box_to_each_row_and_done_removes_them", async () => {
  await selecting();
  expect(screen.getAllByRole("checkbox")).toHaveLength(4);
  expect(screen.queryByRole("button", { name: /^Re-run failed jobs for/ })).toBeNull();
  await click("Done");
  expect(screen.queryByRole("checkbox")).toBeNull();
});

test("bar_counts_only_runs_each_action_applies_to", async () => {
  await selecting();
  expect(button("Re-run failed (0)").disabled).toBe(true);
  await tick("Broken"); await tick("Busy"); await tick("Fine");
  expect(button("Re-run failed (1)").disabled).toBe(false);
  expect(button("Cancel runs (1)").disabled).toBe(false);
});

test("asks_once_then_sends_one_at_a_time", async () => {
  const fake = await selecting();
  await tick("Flaky"); await tick("Broken");
  await click("Re-run failed (2)");
  expect(screen.getByText("Re-run the failed jobs in 2 runs?")).toBeTruthy();
  expect(fake.api.rerun).not.toHaveBeenCalled();
  await click("Yes, re-run");
  expect(fake.api.rerun.mock.calls).toEqual([["me/app", 1, false], ["me/app", 2, false]]);
  expect(screen.getByText("2 requested.")).toBeTruthy();
  expect(screen.queryAllByRole("checkbox", { checked: true })).toHaveLength(0);
});

test("one_failure_does_not_stop_the_rest", async () => {
  const fake = await selecting();
  fake.api.rerun.mockRejectedValueOnce("GitHub refused: already running");
  await tick("Broken"); await tick("Flaky");
  await click("Re-run failed (2)"); await click("Yes, re-run");
  expect(fake.api.rerun).toHaveBeenCalledTimes(2);
  expect(screen.getByText("1 requested. 1 failed: Broken on me/app main: GitHub refused: already running")).toBeTruthy();
  expect((screen.getByRole("checkbox", { name: /^Select Broken / }) as HTMLInputElement).checked).toBe(true);
});

test("a_run_that_leaves_the_list_is_not_acted_on", async () => {
  const data = runs();
  const fake = await selecting(data);
  await tick("Broken"); await tick("Flaky");
  await act(async () => fake.emit(snapshot(data.slice(1))));
  await click("Re-run failed (1)"); await click("Yes, re-run");
  expect(fake.api.rerun.mock.calls).toEqual([["me/app", 2, false]]);
});

test("cancel_sends_cancel_for_running_runs", async () => {
  const fake = await selecting();
  await tick("Busy"); await tick("Fine");
  await click("Cancel runs (1)"); await click("Yes, cancel");
  expect(fake.api.cancel.mock.calls).toEqual([["me/app", 3]]);
});

test("changing_view_clears_the_ticks", async () => {
  await selecting();
  await tick("Broken");
  await click(/^Needs you/);
  expect(screen.queryByRole("checkbox")).toBeNull();
});

function held(fake: Awaited<ReturnType<typeof selecting>>) {
  let release: () => void = () => {};
  fake.api.rerun.mockImplementationOnce(() => new Promise<void>((resolve) => { release = resolve; }));
  return () => act(async () => release());
}

test("a_run_that_goes_while_sending_is_skipped", async () => {
  const data = runs();
  const fake = await selecting(data);
  const release = held(fake);
  await tick("Broken"); await tick("Flaky");
  await click("Re-run failed (2)"); await click("Yes, re-run");
  await act(async () => fake.emit(snapshot([data[0]])));
  await release();
  expect(fake.api.rerun.mock.calls).toEqual([["me/app", 1, false]]);
  expect(screen.getByText("1 requested. 1 skipped because it changed or left the list.")).toBeTruthy();
});

test("leaving_while_sending_stays_left_and_still_reports", async () => {
  const fake = await selecting();
  const release = held(fake);
  await tick("Broken");
  await click("Re-run failed (1)"); await click("Yes, re-run");
  await click("Done");
  await release();
  expect(screen.queryByRole("checkbox")).toBeNull();
  expect(screen.getByText("1 requested.")).toBeTruthy();
});

test("ticks_the_action_did_not_touch_are_kept", async () => {
  await selecting();
  await tick("Broken"); await tick("Busy");
  await click("Re-run failed (1)"); await click("Yes, re-run");
  expect((screen.getByRole("checkbox", { name: /^Select Busy / }) as HTMLInputElement).checked).toBe(true);
  expect((screen.getByRole("checkbox", { name: /^Select Broken / }) as HTMLInputElement).checked).toBe(false);
});
