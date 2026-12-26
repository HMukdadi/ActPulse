import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach } from "vitest";
import { ApiContext } from "../api";
import App from "../App";
import { failed, fakeApi, preferences, snapshot, view } from "../test/fake";
import { eligible } from "./bulk";
import { MainWindow } from "./MainWindow";

afterEach(cleanup);

async function show(ui: React.ReactNode, fake = fakeApi(snapshot([failed({ id: 1 }), failed({ id: 2, workflowId: 2 })]), preferences())) {
  const rendered = render(<ApiContext.Provider value={fake.api}>{ui}</ApiContext.Provider>);
  await act(async () => {});
  return { fake, rendered };
}
const press = async (name: string | RegExp) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name })));
};
const key = async (name: string, target: Element = document.body) => {
  let kept = true;
  await act(async () => { kept = fireEvent.keyDown(target, { key: name }); });
  return kept;
};
const row = (id: number) => document.querySelector<HTMLElement>(`li[data-run="${id}-1"]`)!;

test("shortcuts_work_while_a_tick_box_has_focus", async () => {
  await show(<MainWindow />);
  await press("Select");
  const box = screen.getAllByRole("checkbox")[0];
  box.focus();
  await key("ArrowDown", box);
  expect(document.activeElement?.tagName).toBe("LI");
});

test("shortcuts_do_nothing_behind_settings", async () => {
  await show(<App />);
  await press("Settings");
  expect(await key("ArrowDown")).toBe(true);
  expect(await key("/")).toBe(true);
});

test("escape_leaves_settings_but_not_from_a_field", async () => {
  await show(<App />);
  await press("Settings");
  await act(async () => fireEvent.click(screen.getByLabelText("Pause notifications at night")));
  await key("Escape", screen.getByLabelText("From"));
  expect(screen.getByRole("heading", { name: "Settings" })).toBeTruthy();
  await key("Escape");
  expect(screen.queryByRole("heading", { name: "Settings" })).toBeNull();
});

test("slash_opens_a_hidden_repository_list", async () => {
  await show(<MainWindow />);
  await press("Hide repository list");
  await key("/");
  expect(document.activeElement).toBe(screen.getByRole("searchbox", { name: "Find a repository" }));
});

test("a_clicked_notification_waits_until_the_window_is_on_screen", async () => {
  const { fake, rendered } = await show(<MainWindow active={false} />);
  await act(async () => fake.openRun([2, 1]));
  expect(document.activeElement).not.toBe(row(2));
  await act(async () => rendered.rerender(<ApiContext.Provider value={fake.api}><MainWindow active /></ApiContext.Provider>));
  expect(document.activeElement).toBe(row(2));
});

test("a_link_to_insights_opens_insights", async () => {
  const { fake } = await show(<MainWindow />);
  await act(async () => fake.ask({ kind: "insights" }));
  expect(screen.getByRole("heading", { level: 1, name: "Insights" })).toBeTruthy();
});

test("a_refused_rerun_says_why", async () => {
  const { fake } = await show(<MainWindow />);
  await act(async () => fake.ask({ kind: "run", run: [2, 1], problem: "Re-run not started: No connection to GitHub." }));
  expect(screen.getByText("Re-run not started: No connection to GitHub.")).toBeTruthy();
  expect(document.activeElement).toBe(row(2));
  await press(/^All activity/);
  expect(screen.queryByText(/^Re-run not started/)).toBeNull();
});

test("a_link_to_insights_reads_them_again", async () => {
  const { fake } = await show(<MainWindow />);
  await act(async () => fake.ask({ kind: "insights" }));
  expect(fake.api.listRunners).toHaveBeenCalledTimes(1);
  await act(async () => fake.ask({ kind: "insights" }));
  expect(fake.api.listRunners).toHaveBeenCalledTimes(2);
});

test("a_view_asked_before_the_window_was_ready_still_opens", async () => {
  const fake = fakeApi(snapshot([failed({ id: 1 }), view({ id: 2 })]));
  fake.openRun([2, 1]);
  await show(<App />, fake);
  expect(document.activeElement).toBe(row(2));
});

test("a_run_is_opened_once_its_list_has_arrived", async () => {
  const fake = fakeApi(snapshot([]));
  fake.api.getSnapshot.mockResolvedValue(null as never);
  fake.openRun([2, 1]);
  await show(<MainWindow />, fake);
  await act(async () => fake.emit(snapshot([failed({ id: 1 }), view({ id: 2 })])));
  expect(document.activeElement).toBe(row(2));
});

test("it_is_opened_only_once", async () => {
  const { fake } = await show(<MainWindow />);
  await act(async () => fake.openRun([2, 1]));
  row(1).focus();
  await act(async () => fake.emit(snapshot([failed({ id: 1 }), failed({ id: 2 })])));
  expect(document.activeElement).toBe(row(1));
});

test("choosing_another_view_drops_a_run_still_waited_for", async () => {
  const { fake } = await show(<MainWindow />);
  await act(async () => fake.openRun([9, 1]));
  await press(/^All activity/);
  await act(async () => fake.emit(snapshot([failed({ id: 1 }), view({ id: 9 })])));
  expect(document.activeElement).not.toBe(row(9));
});

const GONE = "That run is no longer in the list. You can still find it on GitHub.";

test("says_when_the_run_is_no_longer_listed", async () => {
  const { fake } = await show(<MainWindow />);
  await act(async () => fake.openRun([9, 1]));
  expect(screen.getByText(GONE)).toBeTruthy();
  await act(async () => fake.openRun([2, 1]));
  expect(screen.queryByText(GONE)).toBeNull();
});

test("does_not_say_so_before_github_has_answered", async () => {
  const account = { id: "a1", name: "me", problem: { kind: "signIn" as const } };
  const unanswered = [
    null as never,
    snapshot([], { connection: { kind: "offline" } }),
    snapshot([], { repoErrors: [{ repo: "me/app", message: "No." }] }),
    snapshot([], { accounts: [account], owners: { "me/app": "a1" } }),
  ];
  for (const state of unanswered) {
    const fake = fakeApi(snapshot([]));
    fake.api.getSnapshot.mockResolvedValue(state);
    await show(<MainWindow />, fake);
    await act(async () => fake.openRun([9, 1]));
    expect(screen.queryByText(GONE)).toBeNull();
    await act(async () => fake.emit(snapshot([view({ id: 1 })])));
    expect(screen.getByText(GONE)).toBeTruthy();
    cleanup();
  }
});

test("a_refused_rerun_keeps_its_own_note", async () => {
  const { fake } = await show(<MainWindow />);
  await act(async () => fake.ask({ kind: "run", run: [9, 1], problem: "Re-run not started: Not found." }));
  expect(screen.getByText("Re-run not started: Not found.")).toBeTruthy();
  expect(screen.queryByText(GONE)).toBeNull();
});

test("an_old_notification_finds_a_run_that_was_started_again", async () => {
  const { fake } = await show(<MainWindow />, fakeApi(snapshot([view({ id: 2, attempt: 3 })])));
  await act(async () => fake.openRun([2, 1]));
  expect(document.activeElement?.getAttribute("data-run")).toBe("2-3");
});

test("a_link_leaves_the_settings_screen", async () => {
  const { fake } = await show(<App />);
  await press("Settings");
  await act(async () => fake.ask({ kind: "insights" }));
  expect(screen.queryByRole("heading", { name: "Settings" })).toBeNull();
  expect(screen.getByRole("heading", { level: 1, name: "Insights" })).toBeTruthy();
});

test("bulk_rerun_takes_a_cancelled_rerun_that_needs_you", () => {
  const cancelled = view({ conclusion: "cancelled", attempt: 2 }, { needsYou: true });
  expect(eligible(cancelled, "rerun")).toBe(true);
  expect(eligible(view({ status: "inProgress", conclusion: null }, { needsYou: true }), "rerun")).toBe(false);
});

test("settings_sits_in_the_side_bar_and_stays_reachable_when_it_is_hidden", async () => {
  await show(<MainWindow onSettings={() => {}} />);
  const side = () => screen.queryByRole("navigation", { name: "Repositories" });
  const settings = () => screen.getByRole("button", { name: "Settings" });
  expect(side()!.contains(settings())).toBe(true);
  expect(screen.getByRole("banner").contains(screen.getByRole("button", { name: "Refresh" }))).toBe(true);
  await press("Hide repository list");
  expect(side()).toBeNull();
  expect(screen.getByRole("banner").contains(settings())).toBe(true);
});
