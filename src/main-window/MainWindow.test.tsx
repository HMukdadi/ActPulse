import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, vi } from "vitest";
import { ApiContext } from "../api";
import { failed, fakeApi, preferences, running, snapshot, view } from "../test/fake";
import type { Snapshot } from "../types";
import { MainWindow } from "./MainWindow";

afterEach(cleanup);

async function open(data: Snapshot, watched = ["me/app"]) {
  const fake = fakeApi(data, preferences({ watched }));
  render(
    <ApiContext.Provider value={fake.api}>
      <MainWindow />
    </ApiContext.Provider>,
  );
  await screen.findByRole("button", { name: "Refresh" });
  await act(async () => {});
  return fake;
}

const sidebar = () => within(screen.getByRole("navigation", { name: "Repositories" }));
const rows = () => screen.queryAllByRole("listitem");
const click = async (name: string | RegExp) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name })));
};
const key = async (name: string) => {
  await act(async () => fireEvent.keyDown(document.activeElement ?? document.body, { key: name }));
};

test("needs_you_is_selected_by_default", async () => {
  await open(snapshot([failed({ branch: "broken" }), view({ branch: "fine" })]));
  expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Needs you");
  expect(rows()).toHaveLength(1);
  expect(screen.getByText("broken")).toBeTruthy();
});

test("repo_view_hides_repo_name_and_shows_filters", async () => {
  await open(snapshot([failed(), view(), view({ repo: "me/api" })]), ["me/app", "me/api"]);
  await act(async () => fireEvent.click(sidebar().getByRole("button", { name: /^app/ })));
  expect(screen.getByRole("group", { name: "Filter runs" })).toBeTruthy();
  expect(rows()).toHaveLength(2);
  expect(within(rows()[0]).queryByText("app")).toBeNull();
  await click(/^Passed/);
  expect(rows()).toHaveLength(1);
});

test("status_has_a_text_name", async () => {
  await open(snapshot([failed(), running(), view()]));
  await act(async () => fireEvent.click(sidebar().getByRole("button", { name: /^All activity/ })));
  for (const name of ["Failed", "Running", "Passed"]) expect(screen.getByRole("img", { name })).toBeTruthy();
});

test("streak_label_says_first_failure_or_failed_N_times", async () => {
  await open(snapshot([
    failed({ branch: "a" }),
    failed({ branch: "b" }, { streak: { count: 3, capped: false }, failedStep: "Run tests" }),
    failed({ branch: "c" }, { streak: { count: 50, capped: true } }),
  ]));
  expect(screen.getByText(/first failure/)).toBeTruthy();
  expect(screen.getByText(/failed 3 times/)).toBeTruthy();
  expect(screen.getByText(/failed 50\+ times/)).toBeTruthy();
  expect(screen.getByText("Run tests")).toBeTruthy();
});

test("cancel_asks_to_confirm", async () => {
  const { api } = await open(snapshot([running({ id: 5 })]));
  await act(async () => fireEvent.click(sidebar().getByRole("button", { name: /^All activity/ })));
  await click(/^Cancel Deploy|^Cancel CI/);
  expect(api.cancel).not.toHaveBeenCalled();
  await click("Yes, cancel");
  expect(api.cancel).toHaveBeenCalledWith("me/app", 5);
});

test("rerun_button_disables_while_sending_and_shows_error_on_failure", async () => {
  const { api } = await open(snapshot([failed({ id: 6 })]));
  let fail!: (reason: string) => void;
  api.rerun.mockImplementation(() => new Promise<void>((_, reject) => { fail = reject; }));
  await click(/^Re-run failed jobs/);
  const button = screen.getByRole("button", { name: /^Re-run failed jobs/ }) as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  await act(async () => fail("GitHub refused."));
  expect(button.disabled).toBe(false);
  expect(screen.getByRole("alert").textContent).toContain("GitHub refused.");
});

test("copy_menu_offers_both_choices_and_shows_check_before_pasting", async () => {
  const { api } = await open(snapshot([failed({ id: 7 })]));
  await click(/^Copy error for/);
  expect(screen.getByRole("menuitem", { name: /^Copy error/ })).toBeTruthy();
  await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: /^Copy for AI/ })));
  expect(api.copyError).toHaveBeenCalledWith("me/app", 7, true);
  expect(screen.getByText(/check for private names or data before you paste/i)).toBeTruthy();
});

test("keys_R_L_slash_and_arrows_work", async () => {
  const { api } = await open(snapshot([failed({ id: 8 }), failed({ id: 9, branch: "dev" })]));
  await key("ArrowDown");
  await key("ArrowDown");
  expect(document.activeElement).toBe(rows()[1]);
  await key("ArrowUp");
  await key("r");
  expect(api.rerun).toHaveBeenCalledWith("me/app", 8, false);
  await key("l");
  expect(api.failedLog).toHaveBeenCalledWith("me/app", 8);
  expect(screen.getByText("boom in the log")).toBeTruthy();
  await key("Escape");
  expect(screen.queryByText("boom in the log")).toBeNull();
  await key("/");
  expect(document.activeElement).toBe(screen.getByRole("searchbox"));
});

test("empty_states", async () => {
  const { emit } = await open(snapshot([]));
  expect(screen.getByText("Nothing needs you")).toBeTruthy();
  await act(async () => fireEvent.click(sidebar().getByRole("button", { name: /^app/ })));
  expect(screen.getByText("No runs yet in app")).toBeTruthy();
  await act(async () => emit(snapshot([], { connection: { kind: "offline" } })));
  expect(screen.getByText(/Offline/)).toBeTruthy();
  await act(async () => emit(snapshot([], { repoErrors: [{ repo: "me/app", message: "Access refused." }] })));
  expect(screen.getByText(/Access refused/)).toBeTruthy();
});

test("long_branch_name_truncates_with_title", async () => {
  const branch = "feat/auth-token-refresh-and-session-expiry-handling";
  await open(snapshot([failed({ branch })]));
  expect(screen.getByText(branch).closest("[title]")?.getAttribute("title")).toContain(branch);
});

test("sidebar_search_filters_and_hide_button_works", async () => {
  await open(snapshot([]), ["me/app", "me/website"]);
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "web" } });
  expect(sidebar().queryByRole("button", { name: /^app/ })).toBeNull();
  expect(sidebar().getByRole("button", { name: /^website/ })).toBeTruthy();
  await click("Hide repository list");
  expect(screen.queryByRole("navigation", { name: "Repositories" })).toBeNull();
  expect(screen.getByRole("button", { name: "Show repository list" })).toBeTruthy();
});

test("rerun_menu_offers_rerun_all", async () => {
  const { api } = await open(snapshot([failed({ id: 10 })]));
  await click(/^More re-run options/);
  await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: /Re-run all jobs/ })));
  expect(api.rerun).toHaveBeenCalledWith("me/app", 10, true);
});

test("dismiss_removes_from_needs_you", async () => {
  const run = failed({ id: 11 });
  const { api, emit } = await open(snapshot([run]));
  await click(/^Dismiss/);
  expect(api.dismiss).toHaveBeenCalledWith(11, 1);
  await act(async () => emit(snapshot([{ ...run, needsYou: false }])));
  expect(screen.getByText("Nothing needs you")).toBeTruthy();
});

test("open_on_github_uses_run_url", async () => {
  const run = failed({ id: 12 });
  const { api } = await open(snapshot([run]));
  await click(/^Open on GitHub/);
  expect(api.openUrl).toHaveBeenCalledWith(run.run.url);
});

test("open_run_event_selects_the_run", async () => {
  const { openRun } = await open(snapshot([failed(), view({ id: 13, branch: "target" })]));
  await act(async () => openRun([13, 1]));
  expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("All activity");
  expect(document.activeElement?.textContent).toContain("target");
});

test("escape_closes_a_menu_and_returns_focus_to_its_button", async () => {
  await open(snapshot([failed()]));
  await click(/^Copy error for/);
  await key("Escape");
  expect(screen.queryByRole("menu")).toBeNull();
  expect(document.activeElement?.getAttribute("aria-haspopup")).toBe("menu");
});

test("needs_you_is_not_titled_twice", async () => {
  await open(snapshot([failed()]));
  expect(screen.queryByRole("heading", { level: 2, name: /^Needs you/ })).toBeNull();
});

test("up_and_down_are_left_to_dropdowns", async () => {
  await open(snapshot([view()]));
  const list = document.createElement("select");
  document.body.append(list);
  const down = new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true });
  list.dispatchEvent(down);
  expect(down.defaultPrevented).toBe(false);
  list.remove();
});

const two = (problem: Snapshot["accounts"][number]["problem"] = null) => ({
  accounts: [{ id: "a1", name: "me", problem: null }, { id: "a2", name: "work", problem }],
  owners: { "me/app": "a1", "work/api": "a2" },
});

test("repositories_group_under_two_accounts", async () => {
  await open(snapshot([], two()), ["me/app", "work/api"]);
  expect(sidebar().getAllByRole("heading", { level: 3 }).map((h) => h.textContent)).toEqual(["me", "work"]);
});

test("one_account_shows_no_groups", async () => {
  await open(snapshot([]));
  expect(sidebar().queryAllByRole("heading", { level: 3 })).toEqual([]);
});

test("a_refused_account_offers_sign_in_again", async () => {
  const fake = fakeApi(snapshot([], two({ kind: "signIn" })));
  const again = vi.fn();
  render(<ApiContext.Provider value={fake.api}><MainWindow onSignInAgain={again} /></ApiContext.Provider>);
  await act(async () => {});
  expect(screen.getByText("work: sign in again")).toBeTruthy();
  await click("Sign in again");
  expect(again).toHaveBeenCalledWith("a2");
});

test("an_unchecked_account_is_not_reported_as_passing", async () => {
  await open(snapshot([], two({ kind: "signIn" })), ["me/app", "work/api"]);
  expect(screen.getByText("Some repositories are not being checked")).toBeTruthy();
  expect(screen.queryByText(/is passing or still running/)).toBeNull();
});

test("the_copy_button_says_it_is_copying_then_copied", async () => {
  const { api } = await open(snapshot([failed({ id: 7 })]));
  let finish!: () => void;
  api.copyError.mockImplementation(() => new Promise<void>((resolve) => { finish = resolve; }));
  const button = screen.getByRole("button", { name: /^Copy error for/ });
  await click(/^Copy error for/);
  await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: /^Copy error/ })));
  expect(button.textContent).toBe("Copying…");
  vi.useFakeTimers();
  await act(async () => finish());
  expect(button.textContent).toBe("✓ Copied");
  await act(async () => { vi.advanceTimersByTime(3000); });
  expect(button.textContent).toBe("Copy error ");
  vi.useRealTimers();
});

test("a_failed_copy_does_not_say_copied", async () => {
  const { api } = await open(snapshot([failed({ id: 7 })]));
  api.copyError.mockRejectedValue("The log is gone.");
  await click(/^Copy error for/);
  await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: /^Copy error/ })));
  expect(screen.getByRole("button", { name: /^Copy error for/ }).textContent).toBe("Copy error ");
  expect(screen.getByRole("alert").textContent).toContain("The log is gone.");
});

const BELL = "Tell me when CI on me/app main is done";

test("asks_to_be_told_when_a_run_ends", async () => {
  const fake = await open(snapshot([running({ id: 7 })]));
  await click(/^All activity/);
  expect(screen.getByRole("button", { name: BELL }).getAttribute("aria-pressed")).toBe("false");
  await click(BELL);
  expect(fake.api.ringWhenDone).toHaveBeenCalledWith("me/app", 7, true);
});

test("a_pressed_bell_turns_off", async () => {
  const fake = await open(snapshot([running({ id: 7 }, { belled: true })]));
  await click(/^All activity/);
  expect(screen.getByRole("button", { name: BELL }).getAttribute("aria-pressed")).toBe("true");
  await click(BELL);
  expect(fake.api.ringWhenDone).toHaveBeenCalledWith("me/app", 7, false);
});

test("finished_runs_have_no_bell", async () => {
  await open(snapshot([view(), failed({ branch: "dev" })]));
  await click(/^All activity/);
  expect(screen.queryByRole("button", { name: /^Tell me when/ })).toBeNull();
});

test("marks_a_run_that_takes_longer_than_usual", async () => {
  await open(snapshot([running({}, { slow: true }), running({ branch: "dev" })]));
  await click(/^All activity/);
  expect(screen.getAllByText("longer than usual")).toHaveLength(1);
});

test("the_bell_keeps_focus_while_it_works", async () => {
  const fake = await open(snapshot([running({ id: 7 })]));
  fake.api.ringWhenDone.mockImplementation(() => new Promise(() => {}));
  await click(/^All activity/);
  const bell = screen.getByRole("button", { name: BELL }) as HTMLButtonElement;
  bell.focus();
  await click(BELL);
  expect(bell.disabled).toBe(false);
  expect(bell.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(bell);
  await click(BELL);
  expect(fake.api.ringWhenDone).toHaveBeenCalledTimes(1);
});

test("a_refused_run_says_why_and_has_no_log", async () => {
  await open(snapshot([failed({ id: 1 }, { refused: "payment problem or spending limit" })]));
  expect(screen.getByText(/Did not start: payment problem or spending limit/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^(View logs|Copy error)/ })).toBeNull();
  expect(screen.getByRole("button", { name: /^Re-run failed jobs/ })).toBeTruthy();
  expect(screen.getByRole("button", { name: /^Dismiss/ })).toBeTruthy();
});

test("a_refused_run_without_a_reason", async () => {
  await open(snapshot([failed({ id: 1 }, { refused: "" })]));
  expect(screen.getByText(/Did not start ·/)).toBeTruthy();
});
