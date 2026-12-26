import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach } from "vitest";
import { ApiContext } from "./api";
import App from "./App";
import { Settings } from "./settings/Settings";
import { RunRow } from "./main-window/RunRow";
import { SignIn } from "./settings/SignIn";
import { failed, fakeApi, listing, preferences, running, snapshot, view } from "./test/fake";
import { TrayPopup } from "./tray/TrayPopup";
import { MainWindow } from "./main-window/MainWindow";
import type { ReactNode } from "react";

afterEach(cleanup);

const settingsProps = { onClose: () => {}, onChooseRepos: () => {}, onAddAccount: () => {}, onSignInAgain: () => {} };

async function show(ui: ReactNode, fake = fakeApi(snapshot([]))) {
  render(<ApiContext.Provider value={fake.api}>{ui}</ApiContext.Provider>);
  await act(async () => {});
  return fake;
}
const flipSwitch = async (name: string) => {
  await act(async () => fireEvent.click(screen.getByRole("switch", { name })));
};
const press = async (name: string | RegExp) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name })));
};
const tick = async (name: string | RegExp) => {
  await act(async () => fireEvent.click(screen.getByRole("checkbox", { name })));
};

test("tray_lists_needs_you_then_running", async () => {
  const fake = fakeApi(snapshot([running({ branch: "deploying" }), view({ branch: "fine" }), failed({ branch: "broken" })]));
  await show(<TrayPopup />, fake);
  const rows = screen.getAllByRole("listitem");
  expect(rows).toHaveLength(2);
  expect(rows[0].textContent).toContain("broken");
  expect(rows[1].textContent).toContain("deploying");
  await press(/^Open window/);
  expect(fake.api.showMain).toHaveBeenCalled();
});

test("the_tray_has_the_bell_too", async () => {
  const fake = fakeApi(snapshot([running({ id: 7 })]));
  await show(<TrayPopup />, fake);
  await press("Tell me when CI on me/app main is done");
  expect(fake.api.ringWhenDone).toHaveBeenCalledWith("me/app", 7, true);
});

test("adding_lists_the_gh_logins_and_takes_a_token", async () => {
  const fake = fakeApi(snapshot([], { connection: { kind: "signedOut" }, accounts: [] }));
  fake.api.ghLogins.mockResolvedValue(["me", "work"]);
  await show(<App />, fake);
  expect(screen.getByLabelText("Personal access token").getAttribute("type")).toBe("password");
  await press("Use work");
  expect(fake.api.addAccount).toHaveBeenCalledWith(null, "work");
  expect(screen.queryByRole("button", { name: "Back" })).toBeNull();
});

test("token_help_lists_permissions", async () => {
  await show(<SignIn />);
  expect(screen.getByText("Actions: Read and write")).toBeTruthy();
  expect(screen.getByText("Metadata: Read")).toBeTruthy();
});

test("token_field_is_cleared_after_submit", async () => {
  const fake = fakeApi(snapshot([]));
  fake.api.addAccount.mockRejectedValueOnce("GitHub did not accept that token.");
  await show(<SignIn />, fake);
  const field = screen.getByLabelText("Personal access token") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "github_pat_x" } });
  await press("Use this token");
  expect(fake.api.addAccount).toHaveBeenCalledWith("github_pat_x", null);
  expect(field.value).toBe("");
  expect(screen.getByRole("alert").textContent).toContain("did not accept");
});

test("signing_in_again_keeps_the_account", async () => {
  const fake = fakeApi(snapshot([]));
  await show(<SignIn again={{ id: "a2", name: "work", source: "token" }} />, fake);
  fireEvent.change(screen.getByLabelText("Personal access token"), { target: { value: "github_pat_y" } });
  await press("Use this token");
  expect(fake.api.signInAgain).toHaveBeenCalledWith("a2", "github_pat_y");
});

test("remove_asks_first_and_reloads", async () => {
  const fake = fakeApi(snapshot([]), preferences({ watched: ["me/app", "org/both"], owners: { "me/app": "a1", "org/both": "a1" } }));
  fake.api.listAccounts.mockResolvedValue([{ id: "a1", name: "me", source: "gh" }, { id: "a2", name: "work", source: "token" }]);
  fake.api.listRepos.mockResolvedValue(listing(["me/app"], ["org/both", "a1", "a2"]));
  await show(<Settings {...settingsProps} />, fake);
  await press("Remove me");
  expect(screen.getByText("Remove me? 1 repository only it can see will stop being watched.")).toBeTruthy();
  await press("Keep");
  expect(fake.api.removeAccount).not.toHaveBeenCalled();
  await press("Remove me");
  fake.api.getSettings.mockResolvedValue(preferences({ watched: ["org/both"], owners: { "org/both": "a2" } }));
  await press("Remove");
  expect(fake.api.removeAccount).toHaveBeenCalledWith("a1");
  expect(screen.getByText("Watching 1 repository")).toBeTruthy();
});

test("first_run_without_repos_opens_picker", async () => {
  await show(<App />, fakeApi(snapshot([], { connection: { kind: "noRepos" } }), preferences({ watched: [] })));
  expect(screen.getByRole("heading", { name: "Choose repositories" })).toBeTruthy();
});

test("picker_saves_watched_repos", async () => {
  const fake = fakeApi(snapshot([], { connection: { kind: "noRepos" } }), preferences({ watched: [], owners: {} }));
  await show(<App />, fake);
  await tick("me/api");
  await press("Save");
  expect(fake.api.saveSettings).toHaveBeenCalledWith(preferences({ watched: ["me/api"], owners: { "me/api": "a1" } }));
});

test("picker_groups_by_account_and_saves_the_choice", async () => {
  const fake = fakeApi(snapshot([], { connection: { kind: "noRepos" } }), preferences({ watched: [], owners: {} }));
  fake.api.listAccounts.mockResolvedValue([{ id: "a1", name: "me", source: "gh" }, { id: "a2", name: "work", source: "token" }]);
  fake.api.listRepos.mockResolvedValue(listing(["org/both", "a1", "a2"], ["work/b", "a2"]));
  await show(<App />, fake);
  expect(screen.getAllByRole("heading", { level: 3 }).map((h) => h.textContent)).toEqual(["me", "work"]);
  await tick("org/both");
  await act(async () => fireEvent.change(screen.getByLabelText("Account for org/both"), { target: { value: "a2" } }));
  await press("Save");
  expect(fake.api.saveSettings).toHaveBeenCalledWith(preferences({ watched: ["org/both"], owners: { "org/both": "a2" } }));
});

test("picker_names_an_account_that_could_not_list", async () => {
  const fake = fakeApi(snapshot([], { connection: { kind: "noRepos" } }), preferences({ watched: [] }));
  fake.api.listRepos.mockResolvedValue({ ...listing(["me/app"]), failed: [{ account: "work", message: "No connection to GitHub." }] });
  await show(<App />, fake);
  expect(screen.getByText("work: No connection to GitHub.")).toBeTruthy();
  expect(screen.getByRole("checkbox", { name: "me/app" })).toBeTruthy();
});

test("settings_save_mutes_quiet_hours_and_autostart", async () => {
  const fake = fakeApi(snapshot([view({ workflowId: 9, workflow: "Nightly" })]));
  await show(<Settings {...settingsProps} />, fake);
  await flipSwitch("Notify me about me/app");
  await flipSwitch("Notify me about Nightly in me/app");
  await flipSwitch("Pause notifications at night");
  fireEvent.change(screen.getByLabelText("From"), { target: { value: "23:00" } });
  await flipSwitch("Start with Windows");
  await press("Save");
  expect(fake.api.saveSettings).toHaveBeenCalledWith(preferences({
    mutes: { repos: ["me/app"], workflows: [9] }, quiet: { start: "23:00", end: "07:00" }, autostart: true,
  }));
});

test("settings_switches_show_what_notifies", async () => {
  const fake = fakeApi(
    snapshot([view({ workflowId: 9, workflow: "Nightly" })]),
    preferences({ mutes: { repos: ["me/app"], workflows: [] } }),
  );
  await show(<Settings {...settingsProps} />, fake);
  const repo = screen.getByRole("switch", { name: "Notify me about me/app" }) as HTMLInputElement;
  const workflow = screen.getByRole("switch", { name: "Notify me about Nightly in me/app" }) as HTMLInputElement;
  expect(repo.checked).toBe(false);
  expect(workflow.disabled).toBe(true);
  expect(screen.getByText("Watching 1 repository")).toBeTruthy();
});

test("picker_counts_selects_and_clears_what_is_shown", async () => {
  const fake = fakeApi(snapshot([], { connection: { kind: "noRepos" } }), preferences({ watched: [] }));
  await show(<App />, fake);
  expect(screen.getByText("0 of 2 selected")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Search your repositories"), { target: { value: "api" } });
  await press("Select all");
  expect(screen.getByText("1 of 2 selected")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Search your repositories"), { target: { value: "" } });
  await press("Select all");
  expect(screen.getByText("2 of 2 selected")).toBeTruthy();
  await press("Clear");
  expect(screen.getByText("0 of 2 selected")).toBeTruthy();
});

test("rerun_says_it_was_requested", async () => {
  await show(<App />, fakeApi(snapshot([failed()])));
  await press(/^Re-run failed jobs for/);
  expect(screen.getByText("Re-run requested.")).toBeTruthy();
});

test("settings_is_reachable_with_no_repositories", async () => {
  const fake = fakeApi(snapshot([], { connection: { kind: "noRepos" } }), preferences({ watched: [] }));
  fake.api.listRepos.mockResolvedValue(listing());
  await show(<App />, fake);
  expect(screen.queryByRole("button", { name: "Back" })).toBeNull();
  await press("Refresh list");
  expect(fake.api.listRepos).toHaveBeenCalledTimes(2);
  await press("Manage accounts");
  expect(screen.getByRole("heading", { name: "GitHub accounts" })).toBeTruthy();
  await press("Add account");
  expect(screen.getByRole("heading", { name: "Add account" })).toBeTruthy();
  await press("Back");
  expect(screen.getByRole("heading", { name: "Settings" })).toBeTruthy();
});

test("picker_opened_from_settings_has_back", async () => {
  await show(<App />, fakeApi(snapshot([])));
  await press("Settings");
  await press("Choose");
  await press("Back");
  expect(screen.getByRole("heading", { name: "Settings" })).toBeTruthy();
});

test("saving_settings_returns_to_the_main_screen", async () => {
  await show(<App />, fakeApi(snapshot([])));
  await press("Settings");
  await press("Save");
  expect(screen.queryByRole("heading", { name: "Settings" })).toBeNull();
  expect(screen.getByRole("button", { name: "Refresh" })).toBeTruthy();
});

test("a_failed_save_stays_on_settings_and_says_why", async () => {
  const fake = fakeApi(snapshot([]));
  fake.api.saveSettings.mockRejectedValueOnce("Could not write the settings.");
  await show(<App />, fake);
  await press("Settings");
  await press("Save");
  expect(screen.getByRole("heading", { name: "Settings" })).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("Could not write");
});

test("sign_in_lists_the_optional_permission", async () => {
  await show(<SignIn />, fakeApi(snapshot([])));
  expect(screen.getByText("Contents: Read (only to run workflows by hand)")).toBeTruthy();
  expect(screen.getByText("Pull requests: Read-only (to list pull requests)")).toBeTruthy();
});

test("settings_offer_system_light_and_dark", async () => {
  const fake = fakeApi(snapshot([]));
  await show(<Settings {...settingsProps} />, fake);
  const option = (name: string) => screen.getByRole("radio", { name }) as HTMLInputElement;
  expect(option("System default").checked).toBe(true);
  await act(async () => fireEvent.click(option("Light")));
  expect(option("Light").checked).toBe(true);
  await press("Save");
  expect(fake.api.saveSettings).toHaveBeenCalledWith(preferences({ theme: "light" }));
});

test("the_tray_names_a_limited_account", async () => {
  const until = new Date().toISOString();
  const fake = fakeApi(snapshot([], { accounts: [{ id: "a2", name: "work", problem: { kind: "rateLimited", until } }] }));
  await show(<TrayPopup />, fake);
  expect(screen.getByText(/^work: GitHub's request limit is reached/)).toBeTruthy();
});

const pair = [{ id: "a1", name: "me", source: "gh" as const }, { id: "a2", name: "work", source: "token" as const }];

test("picker_moves_a_repo_off_an_account_that_lost_it", async () => {
  const fake = fakeApi(snapshot([]), preferences({ watched: ["org/x"], owners: { "org/x": "a1" } }));
  fake.api.listAccounts.mockResolvedValue(pair);
  fake.api.listRepos.mockResolvedValue(listing(["org/x", "a2"]));
  await show(<App />, fake);
  await press("Settings");
  await press("Choose");
  await press("Save");
  expect(fake.api.saveSettings).toHaveBeenCalledWith(preferences({ watched: ["org/x"], owners: { "org/x": "a2" } }));
});

test("picker_offers_another_account_while_the_owner_cannot_be_asked", async () => {
  const fake = fakeApi(snapshot([]), preferences({ watched: ["org/x"], owners: { "org/x": "a1" } }));
  fake.api.listAccounts.mockResolvedValue(pair);
  fake.api.listRepos.mockResolvedValue({ ...listing(["org/x", "a2"]), failed: [{ account: "me", message: "No connection to GitHub." }] });
  await show(<App />, fake);
  await press("Settings");
  await press("Choose");
  const select = screen.getByLabelText("Account for org/x") as HTMLSelectElement;
  expect(select.value).toBe("a1");
  expect([...select.options].map((o) => o.textContent)).toEqual(["me", "work"]);
});

test("the_tray_says_not_watching_when_every_account_is_refused", async () => {
  const fake = fakeApi(snapshot([], { accounts: [{ id: "a1", name: "me", problem: { kind: "signIn" } }], owners: { "me/app": "a1" } }));
  await show(<TrayPopup />, fake);
  expect(screen.getByText("Not watching")).toBeTruthy();
  expect(screen.queryByText("Nothing needs you.")).toBeNull();
});

test("removing_an_account_keeps_a_switch_flipped_meanwhile", async () => {
  const fake = fakeApi(snapshot([]), preferences({ watched: ["org/x"] }));
  fake.api.listAccounts.mockResolvedValue(pair);
  fake.api.listRepos.mockResolvedValue(listing(["org/x", "a1"]));
  let done = () => {};
  fake.api.removeAccount.mockImplementation(() => new Promise<void>((resolve) => { done = () => resolve(); }));
  await show(<App />, fake);
  await press("Settings");
  await press("Remove work");
  await press("Remove");
  await act(async () => { fireEvent.click(screen.getByLabelText("Pause notifications at night")); });
  await act(async () => { done(); });
  expect((screen.getByLabelText("Pause notifications at night") as HTMLInputElement).checked).toBe(true);
});

test("a_rerun_timer_counts_from_when_it_started_again", async () => {
  const ago = (s: number) => new Date(Date.now() - s * 1000).toISOString();
  const view = running({ createdAt: ago(3600), startedAt: ago(65) });
  await show(<ul><RunRow view={view} repos={[view.run.repo]} now={Date.now()} /></ul>);
  expect(screen.getByText("1:05")).toBeTruthy();
});

test("the_tray_says_when_no_repositories_are_chosen", async () => {
  await show(<TrayPopup />, fakeApi(snapshot([], { connection: { kind: "noRepos" } })));
  expect(screen.getByText("No repositories chosen. Open the window to choose.")).toBeTruthy();
});

test("nothing_is_called_fine_while_a_repository_could_not_be_checked", async () => {
  const unchecked = () => fakeApi(snapshot([], { repoErrors: [{ repo: "me/app", message: "Not answering." }] }));
  await show(<TrayPopup />, unchecked());
  expect(screen.queryByText("Nothing needs you.")).toBeNull();
  expect(screen.getByText("Some repositories are not being checked. Open the window to see why.")).toBeTruthy();
  cleanup();
  await show(<MainWindow />, unchecked());
  expect(screen.queryByText("Nothing needs you")).toBeNull();
  expect(screen.getByText("Some repositories are not being checked")).toBeTruthy();
});
