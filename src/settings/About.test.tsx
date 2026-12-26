import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach } from "vitest";
import { ApiContext } from "../api";
import { fakeApi, snapshot } from "../test/fake";
import { About } from "./About";

afterEach(cleanup);

async function show(fake = fakeApi(snapshot([]))) {
  render(<ApiContext.Provider value={fake.api}><About /></ApiContext.Provider>);
  await act(async () => {});
  return fake;
}
const press = async (name: string) => {
  await act(async () => fireEvent.click(screen.getByRole("button", { name })));
};

test("shows_the_version", async () => {
  await show();
  expect(screen.getByText("ActPulse version 1.2.3")).toBeTruthy();
});

test("says_when_old_notifications_cannot_be_clicked", async () => {
  const fake = fakeApi(snapshot([]));
  await show(fake);
  expect(screen.queryByText(/only while they are on screen/)).toBeNull();
  cleanup();
  fake.api.linksWork.mockResolvedValue(false);
  await show(fake);
  expect(screen.getByText(/only while they are on screen/)).toBeTruthy();
});

test("says_when_there_is_nothing_newer", async () => {
  await show();
  await press("Check for updates");
  expect(screen.getByText("You have the latest version.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Update and restart" })).toBeNull();
});

test("installs_a_newer_version_only_when_asked", async () => {
  const fake = fakeApi(snapshot([]));
  fake.api.checkUpdate.mockResolvedValue("1.3.0");
  await show(fake);
  await press("Check for updates");
  expect(screen.getByText(/Version 1\.3\.0 is available\./)).toBeTruthy();
  expect(fake.api.installUpdate).not.toHaveBeenCalled();
  await press("Update and restart");
  expect(fake.api.installUpdate).toHaveBeenCalledOnce();
});

test("says_why_a_check_failed", async () => {
  const fake = fakeApi(snapshot([]));
  fake.api.checkUpdate.mockRejectedValue("Could not check for updates.");
  await show(fake);
  await press("Check for updates");
  expect(screen.getByRole("alert").textContent).toBe("Could not check for updates.");
});

test("says_it_is_busy_and_warns_before_restarting", async () => {
  const fake = fakeApi(snapshot([]));
  let answer = (_: string) => {};
  fake.api.checkUpdate.mockReturnValue(new Promise<string>((done) => { answer = done; }));
  fake.api.installUpdate.mockReturnValue(new Promise<void>(() => {}));
  await show(fake);
  await press("Check for updates");
  expect(screen.getByRole("button", { name: "Checking…" })).toBeTruthy();
  await act(async () => answer("1.3.0"));
  expect(screen.getByText("Version 1.3.0 is available. Unsaved settings are lost when it restarts.")).toBeTruthy();
  await press("Update and restart");
  expect(screen.getByRole("button", { name: "Downloading…" })).toBeTruthy();
});
