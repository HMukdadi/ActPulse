import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach } from "vitest";
import { ApiContext } from "./api";
import { MainWindow } from "./main-window/MainWindow";
import { fakeApi, snapshot } from "./test/fake";

afterEach(cleanup);

async function show(from: { from: string | null } | null, version = "0.11.0") {
  const fake = fakeApi(snapshot([]));
  fake.api.updatedFrom.mockResolvedValue(from);
  fake.api.appVersion.mockResolvedValue(version);
  render(<ApiContext.Provider value={fake.api}><MainWindow /></ApiContext.Provider>);
  await act(async () => {});
  return fake;
}

test("is_shown_once_after_an_update", async () => {
  const fake = await show({ from: "0.10.0" });
  expect(screen.getByRole("heading", { name: "What's new in 0.11.0" })).toBeTruthy();
  expect(screen.getByText(/^Merge when ready:/)).toBeTruthy();
  expect(screen.queryByText("What's new in 0.10.0")).toBeNull();
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "Got it" })));
  expect(fake.api.newsSeen).toHaveBeenCalledOnce();
  expect(screen.queryByText("What's new in 0.11.0")).toBeNull();
});

test("every_skipped_version_has_its_own_heading", async () => {
  await show({ from: "0.9.0" });
  expect(screen.getAllByRole("heading", { name: /^What's new in/ }).map((h) => h.textContent)).toEqual(["What's new in 0.11.0", "What's new in 0.10.0"]);
});

test("nothing_when_there_is_no_news", async () => {
  await show(null);
  expect(screen.queryByText(/^What's new/)).toBeNull();
  cleanup();
  // A version that says nothing.
  await show({ from: "0.11.0" }, "0.11.1");
  expect(screen.queryByRole("button", { name: "Got it" })).toBeNull();
});
