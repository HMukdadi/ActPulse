import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach } from "vitest";
import { ApiContext } from "../api";
import { failed, fakeApi, preferences, running, snapshot, view } from "../test/fake";
import type { RunView } from "../types";
import { MainWindow } from "./MainWindow";

afterEach(cleanup);

async function openLog(run: RunView, log = { text: "boom\nfine", hidden: 0 }) {
  const fake = fakeApi(snapshot([run]), preferences());
  fake.api.runLog.mockResolvedValue(log);
  render(<ApiContext.Provider value={fake.api}><MainWindow /></ApiContext.Provider>);
  await screen.findByRole("button", { name: "Refresh" });
  await act(async () => {});
  if (!run.needsYou) await click("All activity");
  await click(/^View logs for/);
  return fake;
}
const click = async (name: string | RegExp) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name })));
};
const type = async (value: string) => {
  await act(async () => fireEvent.change(screen.getByRole("searchbox", { name: "Search the log" }), { target: { value } }));
};
const enter = async (shiftKey = false) => {
  await act(async () => fireEvent.keyDown(screen.getByRole("searchbox", { name: "Search the log" }), { key: "Enter", shiftKey }));
};
const pressed = (name: string) => screen.getByRole("button", { name }).getAttribute("aria-pressed");

test("logs_button_is_on_every_finished_run", async () => {
  const fake = fakeApi(snapshot([view({ workflow: "Done" }), running({ workflow: "Busy" })]), preferences());
  render(<ApiContext.Provider value={fake.api}><MainWindow /></ApiContext.Provider>);
  await screen.findByRole("button", { name: "Refresh" });
  await act(async () => {});
  await click("All activity");
  expect(screen.getByRole("button", { name: /^View logs for Done/ })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^View logs for Busy/ })).toBeNull();
  expect(screen.queryByRole("button", { name: /Copy error for Done/ })).toBeNull();
});

test("a_failed_run_opens_on_the_failed_step_and_can_switch_to_the_full_log", async () => {
  const fake = await openLog(failed());
  expect(pressed("Failed step")).toBe("true");
  expect(screen.getByText("boom in the log")).toBeTruthy();
  expect(fake.api.runLog).not.toHaveBeenCalled();
  await click("Full log");
  expect(pressed("Full log")).toBe("true");
  expect(screen.getByLabelText("Log text").textContent).toBe("boom\nfine");
});

test("a_passed_run_opens_on_the_full_log", async () => {
  const fake = await openLog(view());
  expect(screen.queryByRole("button", { name: "Failed step" })).toBeNull();
  expect(screen.getByLabelText("Log text").textContent).toBe("boom\nfine");
  expect(fake.api.failedLog).not.toHaveBeenCalled();
});

test("search_counts_and_moves_between_matches", async () => {
  await openLog(view(), { text: "A.B one\naxb two\na.b three\na.b four", hidden: 0 });
  await type("a.b");
  expect(screen.getByText("1 of 3")).toBeTruthy();
  await enter();
  expect(screen.getByText("2 of 3")).toBeTruthy();
  await enter(true);
  expect(screen.getByText("1 of 3")).toBeTruthy();
  await enter(true);
  expect(screen.getByText("3 of 3")).toBeTruthy();
  await type("zzz");
  expect(screen.getByText("No matches")).toBeTruthy();
});

test("search_stops_counting_at_1000", async () => {
  await openLog(view(), { text: "a".repeat(1500), hidden: 0 });
  await type("a");
  expect(screen.getByText("1 of 1000+")).toBeTruthy();
  expect(document.querySelectorAll("mark")).toHaveLength(1000);
});

test("says_how_many_lines_are_hidden", async () => {
  await openLog(view(), { text: "end", hidden: 12 });
  expect(screen.getByText("Showing the last 5,000 lines. Save keeps all of them.")).toBeTruthy();
});

test("save_says_where_the_file_went", async () => {
  const fake = await openLog(view({ id: 7 }));
  await click("Save");
  expect(fake.api.saveLog).toHaveBeenCalledWith("me/app", 7);
  expect(screen.getByRole("status").textContent).toBe("Saved to C:\\Downloads\\app-CI-7.log");
});

test("a_log_that_failed_to_load_can_be_tried_again", async () => {
  const fake = fakeApi(snapshot([view()]), preferences());
  fake.api.runLog.mockRejectedValueOnce("No connection to GitHub.").mockResolvedValue({ text: "all good", hidden: 0 });
  render(<ApiContext.Provider value={fake.api}><MainWindow /></ApiContext.Provider>);
  await screen.findByRole("button", { name: "Refresh" });
  await act(async () => {});
  await click("All activity");
  await click(/^View logs for/);
  expect(screen.getByRole("alert").textContent).toContain("No connection to GitHub.");
  await click("Try again");
  expect(screen.getByLabelText("Log text").textContent).toBe("all good");
});
